//! Sharing a project on the internet from the `pendevo` command (roadmap 22.10): the same
//! Cloudflare tunnels as Share in the app, started and stopped with the app's own commands,
//! waiting until the public address answers or the share has ended. The command asks for
//! `--yes` before it sends a share; this side checks what the app's dialog checks, so every
//! refusal says what to do next.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::api::{
    Command, CoreHandle, NoticeLevel, ProjectStatus, ProjectView, ShareRequest, ShareState,
    Snapshot,
};
use crate::catalog::ComponentKind;
use crate::command_pipe::answers::{find_project, project_status_word, service_status_word};
use crate::command_pipe::protocol::{Failure, FailureKind, ShareOutcome, ShareStopped};
use crate::command_pipe::server::closing_failure;
use crate::wordpress::SiteAddress;

/// How often the snapshot is read while a share starts or stops.
const POLL: Duration = Duration::from_millis(200);

/// How long the app may take to take a share up (the share shows as starting) or refuse it.
const TAKE_UP_WAIT: Duration = Duration::from_secs(15);

/// Returns a refusal with what to do next.
///
/// * `message` - what is wrong and what to do.
fn refused(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Refused, message)
}

/// Returns a failure of work that ran.
///
/// * `message` - what went wrong and what to do.
fn failed(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Failed, message)
}

/// Returns the newest notice's id, so later notices can be told apart.
///
/// * `snapshot` - the snapshot.
fn newest_notice(snapshot: &Snapshot) -> u64 {
    snapshot
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0)
}

/// Returns the newest error notice after a mark, preferring one that names the project.
///
/// * `snapshot` - the snapshot.
/// * `mark` - the newest notice's id before the share was sent.
/// * `project` - the project's name.
///
/// Returns the notice's text, if an error came.
fn error_after(snapshot: &Snapshot, mark: u64, project: &str) -> Option<String> {
    let errors: Vec<&crate::api::Notice> = snapshot
        .notices
        .iter()
        .filter(|notice| notice.id > mark && notice.level == NoticeLevel::Error)
        .collect();
    let naming = errors
        .iter()
        .rev()
        .find(|notice| notice.text.contains(project));
    naming
        .or_else(|| errors.last())
        .map(|notice| notice.text.clone())
}

/// Returns whether cloudflared is installed and can run.
///
/// * `snapshot` - the installed components.
fn has_cloudflared(snapshot: &Snapshot) -> bool {
    snapshot
        .components
        .installed
        .iter()
        .any(|component| component.kind == ComponentKind::Cloudflared && component.is_usable())
}

/// Returns the command that installs cloudflared: with the newest version PenDevo offers, or
/// the list of versions when it offers none.
///
/// * `snapshot` - the components.
fn cloudflared_install_command(snapshot: &Snapshot) -> String {
    match snapshot
        .components
        .releases(ComponentKind::Cloudflared)
        .first()
    {
        Some(release) => format!("pendevo components install cloudflared {}", release.version),
        None => "pendevo components list cloudflared".to_owned(),
    }
}

/// Returns the share command as the user would type it again.
///
/// * `project` - the project.
/// * `hostname` - the hostname of a named share.
fn share_command(project: &str, hostname: Option<&str>) -> String {
    match hostname {
        Some(host) => format!("pendevo share {project} --host {host} --yes"),
        None => format!("pendevo share {project} --yes"),
    }
}

/// Checks what the Share dialog checks before it lets a share start: the project runs, the
/// Web proxy runs, cloudflared is installed, and for a hostname Cloudflare is connected.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `view` - the project.
/// * `hostname` - the hostname of a named share.
///
/// Returns the refusal that says what to do first, if any.
pub fn share_refusal(
    snapshot: &Snapshot,
    view: &ProjectView,
    hostname: Option<&str>,
) -> Option<Failure> {
    let name = view.name();
    let again = share_command(name, hostname);
    if view.status != ProjectStatus::Running {
        let status = project_status_word(view.status).replace('_', " ");
        return Some(refused(format!(
            "{name} is {status}; only a running project can be shared. Start it with \
             `pendevo start {name}`, then run `{again}` again."
        )));
    }
    match service_status_word(&snapshot.proxy) {
        "running" => {}
        "not_installed" => {
            return Some(refused(format!(
                "Sharing goes through the Web proxy, which is not installed. Install it on \
                 PenDevo's Components page, then run `{again}` again."
            )));
        }
        status => {
            return Some(refused(format!(
                "Sharing goes through the Web proxy, which is {}. Start it with `pendevo start \
                 proxy` (`pendevo logs proxy` shows why it stopped), then run `{again}` again.",
                status.replace('_', " ")
            )));
        }
    }
    if !has_cloudflared(snapshot) {
        return Some(refused(format!(
            "Sharing needs cloudflared, Cloudflare's tunnel program, which is not installed. \
             Install it with `{}`, then run `{again}` again.",
            cloudflared_install_command(snapshot)
        )));
    }
    if hostname.is_some() {
        let cloudflare = &snapshot.cloudflare;
        if cloudflare.task.is_some() {
            return Some(refused(format!(
                "PenDevo is connecting or disconnecting Cloudflare. Wait until it has finished, \
                 then run `{again}` again."
            )));
        }
        if !cloudflare.connected {
            return Some(refused(format!(
                "--host shares on your own domain through a Cloudflare account, and none is \
                 connected. Connect one in PenDevo's Settings › Web and domains, or leave \
                 --host out for a quick https://….trycloudflare.com address: \
                 `pendevo share {name} --yes`."
            )));
        }
    }
    None
}

/// Returns what visitors of a shared project would find broken, each with what to do, as the
/// Share dialog shows it.
///
/// * `snapshot` - the settings.
/// * `view` - the project.
pub fn share_warnings(snapshot: &Snapshot, view: &ProjectView) -> Vec<String> {
    let mut warnings = Vec::new();
    if view.vite_hot {
        warnings.push(
            "Vite's dev server is running (public/hot), so visitors get no CSS or JS. Run \
             `pendevo npm run build` and stop Vite (or delete public/hot) for visitors to see \
             the site as it is."
                .to_owned(),
        );
    }
    if let Some(SiteAddress::Fixed { .. }) = view.folder_info.wordpress {
        warnings.push(format!(
            "This WordPress site keeps its address in the database, so its links and redirects \
             point to {}.{} and visitors cannot follow them. In PenDevo, open Share for {} and \
             click Add the site address settings, so the site follows the address it is opened \
             at.",
            view.name(),
            snapshot.settings.proxy.domain_suffix,
            view.name()
        ));
    }
    warnings
}

/// Returns a share's kind word and hostname.
///
/// * `request` - what was asked for.
fn kind_of(request: &ShareRequest) -> (&'static str, Option<String>) {
    match request {
        ShareRequest::Quick => ("quick", None),
        ShareRequest::Named { hostname } => ("named", Some(hostname.clone())),
    }
}

/// Builds the answer of a live share.
///
/// * `snapshot` - the settings.
/// * `view` - the project.
/// * `url` - the public address.
/// * `request` - what the share is.
/// * `log` - the tunnel's log file.
/// * `already_shared` - it was live before the command came.
fn outcome(
    snapshot: &Snapshot,
    view: &ProjectView,
    url: &str,
    request: &ShareRequest,
    log: PathBuf,
    already_shared: bool,
) -> ShareOutcome {
    let name = view.name();
    let (kind, hostname) = kind_of(request);
    let message = if already_shared {
        format!("{name} was shared already at {url}. Anyone with this URL can open it.")
    } else {
        format!(
            "{name} is shared at {url}. Anyone with this URL can open it until the share \
             stops."
        )
    };
    ShareOutcome {
        project: name.to_owned(),
        url: url.to_owned(),
        kind: kind.to_owned(),
        hostname,
        already_shared,
        warnings: share_warnings(snapshot, view),
        log,
        message,
        stop: format!("pendevo share --stop {name}"),
    }
}

/// Returns whether a share is what was asked for: any share when no hostname is given, else
/// a named share at that hostname.
///
/// * `request` - the share there is.
/// * `hostname` - the hostname asked for.
fn same_share(request: &ShareRequest, hostname: Option<&str>) -> bool {
    match (request, hostname) {
        (_, None) => true,
        (ShareRequest::Named { hostname: current }, Some(wanted)) => {
            current.eq_ignore_ascii_case(wanted.trim().trim_end_matches('.'))
        }
        (ShareRequest::Quick, Some(_)) => false,
    }
}

/// Shares a running project and waits until its public address is live. A project that is
/// shared already keeps its share; one that is still starting is waited for.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the engine's latest snapshot.
/// * `project` - the project's name.
/// * `hostname` - a hostname for a named share; `None` is a quick tunnel.
/// * `timeout` - how long to wait for the public address.
///
/// Returns the live share, or why there is none. A share that is not live in time is stopped,
/// so nothing stays public behind a failed command.
pub(super) fn share_project(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    hostname: Option<&str>,
    timeout: Duration,
) -> Result<ShareOutcome, Failure> {
    let view = find_project(snapshot, project)?;
    let name = view.name().to_owned();
    let id = view.project.name.clone();
    let hostname = hostname.map(str::trim).filter(|host| !host.is_empty());
    let mut sent = false;
    if let Some(current) = &view.share {
        if !same_share(&current.request, hostname) {
            let at = current
                .url
                .clone()
                .unwrap_or_else(|| "a new address".to_owned());
            return Err(refused(format!(
                "{name} is shared already at {at}. To share it at another address, stop that \
                 share first with `pendevo share --stop {name}`, then run `{}`.",
                share_command(&name, hostname)
            )));
        }
        if current.state == ShareState::Live
            && let Some(url) = &current.url
        {
            return Ok(outcome(
                snapshot,
                view,
                url,
                &current.request,
                current.log.clone(),
                true,
            ));
        }
    } else {
        if let Some(refusal) = share_refusal(snapshot, view, hostname) {
            return Err(refusal);
        }
        sent = true;
    }

    let mark = newest_notice(snapshot);
    if sent {
        let request = match hostname {
            Some(host) => ShareRequest::Named {
                hostname: host.to_owned(),
            },
            None => ShareRequest::Quick,
        };
        core.send(Command::StartShare {
            project: id.clone(),
            request,
        });
    }
    let started = Instant::now();
    let deadline = started + timeout;
    let mut seen_log: Option<PathBuf> = None;
    loop {
        std::thread::sleep(POLL);
        let now = core.snapshot();
        if now.closing.is_some() {
            return Err(closing_failure());
        }
        let Ok(view) = find_project(&now, &name) else {
            return Err(failed(format!(
                "{name} was removed from PenDevo while it was being shared."
            )));
        };
        match &view.share {
            Some(share) => {
                seen_log = Some(share.log.clone());
                if share.state == ShareState::Live
                    && let Some(url) = &share.url
                {
                    return Ok(outcome(
                        &now,
                        view,
                        url,
                        &share.request,
                        share.log.clone(),
                        false,
                    ));
                }
            }
            None => {
                let ended = seen_log.is_some() || started.elapsed() >= TAKE_UP_WAIT;
                if let Some(reason) = error_after(&now, mark, &name) {
                    return Err(share_failed(&name, hostname, &reason, seen_log.as_ref()));
                }
                if ended {
                    let reason = if seen_log.is_some() {
                        "The tunnel ended before it had a public address."
                    } else {
                        "PenDevo did not take the share up."
                    };
                    return Err(share_failed(&name, hostname, reason, seen_log.as_ref()));
                }
            }
        }
        if Instant::now() >= deadline {
            core.send(Command::StopShare(id));
            let log = match &seen_log {
                Some(log) => format!(" The tunnel's log is {}.", log.display()),
                None => String::new(),
            };
            return Err(failed(format!(
                "{name} had no public address after {} s, so the share was stopped and nothing \
                 is public. Check the internet connection, then run `{} --timeout {}`.{log}",
                timeout.as_secs(),
                share_command(&name, hostname),
                timeout.as_secs().saturating_mul(2).max(60)
            )));
        }
    }
}

/// Returns the failure of a share that did not start, with what to do next.
///
/// * `project` - the project's name.
/// * `hostname` - the hostname of a named share.
/// * `reason` - why, as PenDevo said it.
/// * `log` - the tunnel's log file, when the share had one.
fn share_failed(
    project: &str,
    hostname: Option<&str>,
    reason: &str,
    log: Option<&PathBuf>,
) -> Failure {
    let log = match log {
        Some(log) => format!(" The tunnel's log is {}.", log.display()),
        None => String::new(),
    };
    let reason = reason.trim_end();
    let reason = if reason.ends_with('.') {
        reason.to_owned()
    } else {
        format!("{reason}.")
    };
    failed(format!(
        "{project} was not shared: {reason} Nothing is public. Fix that (check the internet \
         connection if it is a network error), then run `{}` again.{log}",
        share_command(project, hostname)
    ))
}

/// Ends a project's share and waits until it has ended; a project that is not shared is left
/// as it is.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the engine's latest snapshot.
/// * `project` - the project's name.
/// * `timeout` - how long to wait.
///
/// Returns what was stopped, or a failure when the share did not end in time.
pub(super) fn stop_share(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    timeout: Duration,
) -> Result<ShareStopped, Failure> {
    let view = find_project(snapshot, project)?;
    let name = view.name().to_owned();
    let Some(share) = &view.share else {
        return Ok(ShareStopped {
            project: name.clone(),
            was_shared: false,
            url: None,
            message: format!("{name} is not shared; nothing was stopped."),
        });
    };
    let url = share.url.clone();
    core.send(Command::StopShare(view.project.name.clone()));
    let deadline = Instant::now() + timeout;
    loop {
        std::thread::sleep(POLL);
        let now = core.snapshot();
        let still_shared = find_project(&now, &name).is_ok_and(|view| view.share.is_some());
        if !still_shared {
            let message = match &url {
                Some(url) => {
                    format!("{name} is no longer shared; {url} does not open it any more.")
                }
                None => format!("{name} is no longer shared."),
            };
            return Ok(ShareStopped {
                project: name,
                was_shared: true,
                url,
                message,
            });
        }
        if now.closing.is_some() {
            return Err(closing_failure());
        }
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "{name} is still shared after {} s. Run `pendevo share --stop {name}` again, or \
                 stop sharing it in PenDevo.",
                timeout.as_secs()
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_without_a_hostname_matches_any_share_and_a_hostname_only_its_own() {
        let named = ShareRequest::Named {
            hostname: "shop.example.com".to_owned(),
        };
        assert!(same_share(&ShareRequest::Quick, None));
        assert!(same_share(&named, None));
        assert!(same_share(&named, Some("Shop.Example.com.")));
        assert!(!same_share(&named, Some("blog.example.com")));
        assert!(!same_share(&ShareRequest::Quick, Some("shop.example.com")));
    }

    #[test]
    fn a_failed_share_says_nothing_is_public_and_how_to_try_again() {
        let failure = share_failed(
            "shop",
            None,
            "Sharing shop did not start. cloudflared could not reach Cloudflare",
            Some(&PathBuf::from("C:\\logs\\shop.log")),
        );
        assert_eq!(failure.kind, FailureKind::Failed);
        assert!(
            failure.message.contains("Nothing is public"),
            "{}",
            failure.message
        );
        assert!(
            failure
                .message
                .contains("Cloudflare. Nothing is public. Fix that"),
            "{}",
            failure.message
        );
        assert!(
            failure.message.contains("`pendevo share shop --yes` again"),
            "{}",
            failure.message
        );
        assert!(
            failure.message.ends_with("shop.log."),
            "{}",
            failure.message
        );
        assert_eq!(
            share_command("shop", Some("shop.example.com")),
            "pendevo share shop --host shop.example.com --yes"
        );
    }
}
