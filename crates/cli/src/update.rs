//! `pendevo update`, and `pendevo version` with the update it reports.

use std::io::Write;
use std::time::Duration;

use pendevo_core::command_pipe::launcher::app_paths;
use pendevo_core::command_pipe::protocol::{Answer, Hello, PROTOCOL, Request, UpdateStatus};
use pendevo_core::paths::Paths;
use pendevo_core::update::check::{AvailableUpdate, UpdateState};
use serde_json::json;

use crate::args::Invocation;
use crate::launch::{ask, ask_with_progress, ensure_app, running_app, unexpected};
use crate::{Done, Failed, Setup, exit, output, to_json};

/// How long `pendevo update` waits for the restarted PenDevo beyond the new version's start
/// limit: the end of the stop, and the start of the old version after a rollback.
const RESTART_EXTRA_WAIT: Duration = Duration::from_secs(90);

/// How often `pendevo update` asks whether the restarted PenDevo answers.
const RESTART_POLL: Duration = Duration::from_millis(500);

/// Returns the newer release the last update check found, read from PenDevo's data folder
/// (also when PenDevo does not run); `None` when there is none, it was skipped, or the folder
/// is not known.
///
/// * `setup` - the setup.
/// * `app` - the running app's hello, whose folder is the data folder's.
pub(crate) fn known_update(setup: &Setup, app: Option<&Hello>) -> Option<AvailableUpdate> {
    let paths = match (app, &setup.app_paths, &setup.command_exe) {
        (Some(hello), _, _) => Paths::at(&hello.root),
        (None, Some(paths), _) => paths.clone(),
        (None, None, Some(command_exe)) => app_paths(command_exe).ok()?,
        (None, None, None) => return None,
    };
    UpdateState::load(paths.data(), pendevo_core::VERSION)
        .shown()
        .cloned()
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
        return Ok(Done {
            text: output::update_check(&status),
            result: to_json(&status),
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
            text: output::update_check(&status),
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
    let newer = known_update(setup, app.as_ref());
    Done {
        text: output::version(app.as_ref(), newer.as_ref()),
        result: json!({
            "command_version": pendevo_core::VERSION,
            "protocol": PROTOCOL,
            "app": app.as_ref().map(to_json),
            "update_available": newer.as_ref().map(|release| json!({
                "version": release.version,
                "published": release.published,
                "page": release.page,
            })),
        }),
    }
}
