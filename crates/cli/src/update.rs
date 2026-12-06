//! `pendevo update`, and `pendevo version` with the update it reports.

use std::io::Write;
use std::time::Duration;

use pendevo_core::command_pipe::launcher::app_paths;
use pendevo_core::command_pipe::protocol::{Answer, Hello, PROTOCOL, Request, UpdateStatus};
use pendevo_core::paths::Paths;
use pendevo_core::update::age::{BuildAge, checked_up_to_date, release_date};
use pendevo_core::update::check::UpdateState;
use serde_json::json;

use crate::args::Invocation;
use crate::launch::{ask, ask_with_progress, ensure_app, running_app, unexpected};
use crate::{Done, Failed, Setup, exit, output, to_json};

/// How long `pendevo update` waits for the restarted PenDevo beyond the new version's start
/// limit: the end of the stop, and the start of the old version after a rollback.
const RESTART_EXTRA_WAIT: Duration = Duration::from_secs(90);

/// How often `pendevo update` asks whether the restarted PenDevo answers.
const RESTART_POLL: Duration = Duration::from_millis(500);

/// Returns what the update check keeps, read from PenDevo's data folder (also when PenDevo
/// does not run); `None` when the folder is not known.
///
/// * `setup` - the setup.
/// * `app` - the running app's hello, whose folder is the data folder's.
fn known_state(setup: &Setup, app: Option<&Hello>) -> Option<UpdateState> {
    let paths = match (app, &setup.app_paths, &setup.command_exe) {
        (Some(hello), _, _) => Paths::at(&hello.root),
        (None, Some(paths), _) => paths.clone(),
        (None, None, Some(command_exe)) => app_paths(command_exe).ok()?,
        (None, None, None) => return None,
    };
    Some(UpdateState::load(paths.data(), pendevo_core::VERSION))
}

/// Asks the running app what it knows about its own updates.
///
/// * `setup` - the setup.
///
/// Returns the status, or the failure with its exit code.
fn update_status(setup: &Setup) -> Result<UpdateStatus, Failed> {
    match ask(setup, &Request::UpdateStatus)? {
        Answer::Update(status) => Ok(status),
        _ => Err(unexpected()),
    }
}

/// Carries out `pendevo update`: `--check` checks for updates; `--yes` installs the newer
/// release (checking first when the app knows none) and waits for the restarted PenDevo;
/// without either, nothing happens and the command says what an update would stop (exit
/// code 2), because an update stops every project and database for a moment.
///
/// * `invocation` - the command line.
/// * `check` - `--check` was given.
/// * `yes` - `--yes` was given.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
///
/// Returns what the command produced, or the failure with its exit code.
pub(crate) fn update(
    invocation: &Invocation,
    check: bool,
    yes: bool,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let timeout_secs = invocation.timeout_secs;
    let checked = |err: &mut dyn Write| -> Result<UpdateStatus, Failed> {
        if !json {
            let _ = writeln!(err, "Checking for updates...");
        }
        match ask(setup, &Request::CheckForUpdates { timeout_secs })? {
            Answer::Update(status) => Ok(status),
            _ => Err(unexpected()),
        }
    };
    if check {
        let status = checked(err)?;
        if let Some(error) = &status.check_error {
            return Err(Failed {
                code: exit::FAILED,
                kind: "failed",
                message: format!("The check for updates failed: {error}"),
                text: None,
                result: Some(to_json(&status)),
            });
        }
        let age = build_age();
        let up_to_date =
            checked_up_to_date(status.up_to_date_checked_ms, pendevo_core::clock::now_ms());
        let mut result = to_json(&status);
        add_age(&mut result, age.as_ref(), up_to_date);
        return Ok(Done {
            text: output::update_check(&status, age.as_ref(), up_to_date),
            result,
        });
    }
    let mut status = update_status(setup)?;
    if yes && status.available.is_none() {
        status = checked(err)?;
        if let Some(error) = &status.check_error {
            return Err(Failed::new(
                exit::FAILED,
                "failed",
                format!("The check for updates failed: {error}"),
            ));
        }
    }
    let Some(release) = status.available.clone() else {
        return Ok(Done {
            text: output::update_check(&status, None, false),
            result: to_json(&status),
        });
    };
    if !yes {
        return Err(Failed {
            code: exit::USAGE,
            kind: "usage",
            message: output::update_plan(&status, &release),
            text: None,
            result: Some(to_json(&status)),
        });
    }
    let before = running_app(setup).ok_or_else(unexpected)?;
    if !json {
        let _ = writeln!(
            err,
            "Updating PenDevo {} to {} (waiting up to {timeout_secs} s)...",
            status.current, release.version
        );
    }
    let request = Request::InstallUpdate {
        version: release.version.clone(),
        timeout_secs,
    };
    let Answer::Update(_) = ask_with_progress(setup, &request, json, err)? else {
        return Err(unexpected());
    };
    if !json {
        let _ = writeln!(err, "  Restarting PenDevo...");
    }
    let hello = wait_for_restart(setup, before.pid)?;
    let after = update_status(setup).unwrap_or_default();
    if hello.version == release.version {
        return Ok(Done {
            text: format!(
                "PenDevo was updated from {} to {} and started again what ran before.\n",
                status.current, hello.version
            ),
            result: json!({
                "from": status.current,
                "version": hello.version,
                "pid": hello.pid,
            }),
        });
    }
    let reason = after
        .rolled_back
        .as_ref()
        .map(|rolled| rolled.reason.clone())
        .unwrap_or_else(|| "the new version did not finish starting.".to_owned());
    Err(Failed {
        code: exit::FAILED,
        kind: "rolled_back",
        message: format!(
            "PenDevo {} did not start, so PenDevo went back to {} by itself and started again what ran before. Why: {reason} The log is in PenDevo's data\\logs folder.",
            release.version, hello.version
        ),
        text: None,
        result: Some(to_json(&after)),
    })
}

/// Waits for the PenDevo that runs after an update: the new version, or the old one again
/// after a rollback; either is a process other than the one that took the update.
///
/// * `setup` - the setup.
/// * `old_pid` - the process that took the update.
///
/// Returns the hello of the PenDevo that runs and has loaded, or why none came.
fn wait_for_restart(setup: &Setup, old_pid: u32) -> Result<Hello, Failed> {
    // The stop may still run, then the new version gets up to START_LIMIT, then a rollback
    // starts the old version again.
    let limit = pendevo_core::update::restart::START_LIMIT + RESTART_EXTRA_WAIT;
    let started = std::time::Instant::now();
    loop {
        if let Some(hello) = running_app(setup)
            && hello.pid != old_pid
            && hello.loaded
        {
            return Ok(hello);
        }
        if started.elapsed() >= limit {
            return Err(Failed::new(
                exit::FAILED,
                "failed",
                format!(
                    "PenDevo did not start again within {} s after the update. Open PenDevo; it goes back to the version before by itself when the new one cannot start.",
                    limit.as_secs()
                ),
            ));
        }
        std::thread::sleep(RESTART_POLL);
    }
}

/// Returns the command's version and the running app's, with the newer release the last
/// update check found.
///
/// * `setup` - the pipe, the current folder and where the app is.
pub(crate) fn run_version(setup: &Setup) -> Done {
    let app = running_app(setup);
    let state = known_state(setup, app.as_ref());
    let newer = state.as_ref().and_then(|state| state.shown().cloned());
    let up_to_date_checked_ms = state.as_ref().and_then(UpdateState::up_to_date_checked_ms);
    let now_ms = pendevo_core::clock::now_ms();
    let up_to_date = checked_up_to_date(up_to_date_checked_ms, now_ms);
    let age = build_age();
    let asks_to_update = age
        .as_ref()
        .filter(|age| age.asks_to_update(newer.is_some(), up_to_date_checked_ms, now_ms));
    let mut result = json!({
        "command_version": pendevo_core::VERSION,
        "protocol": PROTOCOL,
        "app": app.as_ref().map(to_json),
        "update_available": newer.as_ref().map(|release| json!({
            "version": release.version,
            "published": release.published,
            "page": release.page,
        })),
    });
    add_age(&mut result, age.as_ref(), up_to_date);
    Done {
        text: output::version(app.as_ref(), newer.as_ref(), asks_to_update),
        result,
    }
}

/// Returns how old this PenDevo is today (roadmap 36.4); `None` in a build without a release
/// day.
fn build_age() -> Option<BuildAge> {
    BuildAge::at(release_date(), pendevo_core::clock::now_ms())
}

/// Adds `release_date` (`YYYY-MM-DD` or null), `old` (more than six months since that
/// day, the plain age) and `up_to_date_checked` (a check found this PenDevo to be the
/// newest release in the last 30 days) to a `--json` result object.
///
/// * `result` - the result object.
/// * `age` - how old this PenDevo is; `None` in a build without a release day.
/// * `up_to_date` - a check found this PenDevo to be the newest in the last 30 days.
pub(crate) fn add_age(result: &mut serde_json::Value, age: Option<&BuildAge>, up_to_date: bool) {
    if let Some(object) = result.as_object_mut() {
        object.insert(
            "release_date".to_owned(),
            json!(age.map(|age| age.release_date.clone())),
        );
        object.insert("old".to_owned(), json!(age.is_some_and(|age| age.old)));
        object.insert("up_to_date_checked".to_owned(), json!(up_to_date));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milliseconds since 1970 at noon UTC on 3 Nov 2026 (five months after 3 Jun 2026).
    const FIVE_MONTHS: u64 = 1_793_707_200_000;

    /// Milliseconds since 1970 at noon UTC on 3 Jan 2027 (seven months after 3 Jun 2026).
    const SEVEN_MONTHS: u64 = 1_798_977_600_000;

    #[test]
    fn version_json_has_the_release_day_and_the_old_flag() {
        let released = Some("2026-06-03");
        let mut result = json!({ "command_version": "0.2.0" });
        add_age(
            &mut result,
            BuildAge::at(released, FIVE_MONTHS).as_ref(),
            false,
        );
        assert_eq!(
            result,
            json!({
                "command_version": "0.2.0",
                "release_date": "2026-06-03",
                "old": false,
                "up_to_date_checked": false,
            })
        );
        add_age(
            &mut result,
            BuildAge::at(released, SEVEN_MONTHS).as_ref(),
            false,
        );
        assert_eq!(result["old"], true);
        // "old" stays the plain age when a check found this PenDevo to be the newest.
        add_age(
            &mut result,
            BuildAge::at(released, SEVEN_MONTHS).as_ref(),
            true,
        );
        assert_eq!(result["old"], true);
        assert_eq!(result["up_to_date_checked"], true);
        // A build without a release day: null and never old.
        add_age(&mut result, None, false);
        assert_eq!(result["release_date"], serde_json::Value::Null);
        assert_eq!(result["old"], false);
    }

    #[test]
    fn version_and_update_check_mention_the_age() {
        let released = Some("2026-06-03");
        let young = BuildAge::at(released, FIVE_MONTHS);
        let old = BuildAge::at(released, SEVEN_MONTHS);
        let old_age = old.clone().unwrap();
        let day = 24 * 60 * 60 * 1000;
        // Old, and nothing known: version asks to check.
        assert!(old_age.asks_to_update(false, None, SEVEN_MONTHS));
        let text = output::version(None, None, None);
        assert!(!text.contains("from 3 Jun 2026"), "{text}");
        let text = output::version(None, None, Some(&old_age));
        assert!(
            text.contains("This PenDevo is from 3 Jun 2026, over 6 months old. pendevo update --check looks for a newer one."),
            "{text}"
        );
        let status = UpdateStatus {
            current: "0.2.0".to_owned(),
            ..UpdateStatus::default()
        };
        let text = output::update_check(&status, young.as_ref(), false);
        assert!(
            text.ends_with("This PenDevo is from 3 Jun 2026.\n"),
            "{text}"
        );
        let text = output::update_check(&status, old.as_ref(), false);
        assert!(
            text.ends_with("This PenDevo is from 3 Jun 2026, over 6 months old.\n"),
            "{text}"
        );
        // The check just found nothing newer: no "over 6 months old".
        let text = output::update_check(&status, old.as_ref(), true);
        assert!(
            text.ends_with("This PenDevo is from 3 Jun 2026.\n"),
            "{text}"
        );
        // A check found the newest 10 days ago: version does not ask; 31 days ago it does.
        assert!(!old_age.asks_to_update(false, Some(SEVEN_MONTHS - 10 * day), SEVEN_MONTHS));
        assert!(old_age.asks_to_update(false, Some(SEVEN_MONTHS - 31 * day), SEVEN_MONTHS));
        // A newer release is known: the version text names it instead.
        assert!(!old_age.asks_to_update(true, None, SEVEN_MONTHS));
    }
}
