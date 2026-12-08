//! Talking to the running app: the pipe, requests and answers, opening the app when it
//! does not run, and the failures of each.

use std::io::Write;
use std::time::Duration;

use pendevo_core::command_pipe::client::{ClientError, connect_to};
use pendevo_core::command_pipe::launcher::{
    ReadyError, app_candidates, app_log, find_app, last_lines_of, open_in_tray, wait_until_ready,
};
use pendevo_core::command_pipe::protocol::{Answer, FailureKind, Hello, Progress, Request};
use pendevo_core::databases::safety::size_text;

use crate::{Failed, Setup, exit};

/// How many lines of the app's own log a failed open prints.
const APP_LOG_LINES: usize = 10;

/// Returns the failure of an answer of the wrong type.
pub(crate) fn unexpected() -> Failed {
    Failed::new(
        exit::UNREACHABLE,
        "protocol",
        "PenDevo sent an answer of another type. Use the pendevo command that came with the \
         running PenDevo.",
    )
}

/// Returns the pipe name, or the failure that says why it is not known.
///
/// * `setup` - the setup.
pub(crate) fn pipe(setup: &Setup) -> Result<&str, Failed> {
    setup
        .pipe
        .as_deref()
        .map_err(|message| Failed::new(exit::UNREACHABLE, "unreachable", message.clone()))
}

/// Sends one request to the running app.
///
/// * `setup` - the setup.
/// * `request` - the request.
///
/// Returns the answer, or the failure with its exit code.
pub(crate) fn ask(setup: &Setup, request: &Request) -> Result<Answer, Failed> {
    connect_to(pipe(setup)?)
        .and_then(|mut connection| connection.send(request))
        .map_err(client_failure)
}

/// Sends one request to the running app and prints its progress lines (downloads) on stderr
/// while waiting for the answer.
///
/// * `setup` - the setup.
/// * `request` - the request.
/// * `json` - `--json` was given, so no progress lines are printed.
/// * `err` - stderr, for progress lines.
///
/// Returns the answer, or the failure with its exit code.
pub(crate) fn ask_with_progress(
    setup: &Setup,
    request: &Request,
    json: bool,
    err: &mut dyn Write,
) -> Result<Answer, Failed> {
    let mut print = |progress: &Progress| {
        if json {
            return;
        }
        let amount = match (progress.done_bytes, progress.total_bytes) {
            (0, _) => String::new(),
            (done, Some(total)) if total > 0 => format!(
                ": {} of {} ({}%)",
                size_text(done),
                size_text(total),
                done.saturating_mul(100) / total
            ),
            (done, _) => format!(": {}", size_text(done)),
        };
        let _ = writeln!(err, "  {}{amount}", progress.step);
    };
    connect_to(pipe(setup)?)
        .and_then(|mut connection| connection.send_with_progress(request, &mut print))
        .map_err(client_failure)
}

/// Returns the running app's hello, without opening the app.
///
/// * `setup` - the setup.
pub(crate) fn running_app(setup: &Setup) -> Option<Hello> {
    match ask(setup, &Request::Hello) {
        Ok(Answer::Hello(hello)) => Some(hello),
        _ => None,
    }
}

/// Turns a client error into a failure with its exit code.
///
/// * `error` - the error.
pub(crate) fn client_failure(error: ClientError) -> Failed {
    match error {
        ClientError::NotRunning => Failed::new(
            exit::UNREACHABLE,
            "not_running",
            "PenDevo is not running. Start PenDevo, then run the command again.",
        ),
        ClientError::Io(error) => Failed::new(
            exit::UNREACHABLE,
            "unreachable",
            format!(
                "Cannot talk to PenDevo: {error}. Run the command again; if it keeps failing, \
                 restart PenDevo."
            ),
        ),
        ClientError::Protocol(message) => Failed::new(exit::UNREACHABLE, "protocol", message),
        // Design updates BI.1: nothing was sent, and PenDevo is not started either.
        error @ ClientError::ForeignServer { .. } => {
            Failed::new(exit::UNREACHABLE, "unreachable", error.to_string())
        }
        ClientError::Failure(failure) => {
            let (code, kind) = match failure.kind {
                FailureKind::NotFound => (exit::NOT_FOUND, "not_found"),
                FailureKind::Refused => (exit::FAILED, "refused"),
                FailureKind::Failed => (exit::FAILED, "failed"),
                FailureKind::SourceFailed => (exit::FAILED, "source_failed"),
                FailureKind::Offline => (exit::FAILED, "offline"),
                FailureKind::RecycleBinRefused => (exit::FAILED, "recycle_bin_refused"),
                FailureKind::NotLoaded => (exit::UNREACHABLE, "not_loaded"),
                FailureKind::Closing => (exit::UNREACHABLE, "closing"),
                FailureKind::ProtocolMismatch | FailureKind::BadRequest => {
                    (exit::UNREACHABLE, "protocol")
                }
            };
            Failed::new(code, kind, failure.message)
        }
    }
}

/// Returns the project a command acts on: the name given, or the project of the current
/// folder.
///
/// * `setup` - the setup.
/// * `name` - the name given, if any.
pub(crate) fn project_or_folder(setup: &Setup, name: Option<&str>) -> Result<String, Failed> {
    if let Some(name) = name {
        return Ok(name.to_owned());
    }
    let Some(folder) = &setup.folder else {
        return Err(Failed::new(
            exit::FAILED,
            "failed",
            "Cannot read the current folder. Name the project instead (`pendevo list` shows \
             them).",
        ));
    };
    match ask(
        setup,
        &Request::FindProject {
            folder: folder.clone(),
        },
    )? {
        Answer::Found { project } => Ok(project),
        _ => Err(unexpected()),
    }
}

/// Makes sure the app runs and has loaded: opens it hidden in the tray when it is not
/// running, and waits for it.
///
/// * `setup` - the setup.
/// * `json` - `--json` was given, so no progress lines are printed.
/// * `err` - stderr, for progress lines.
pub(crate) fn ensure_app(setup: &Setup, json: bool, err: &mut dyn Write) -> Result<(), Failed> {
    let pipe = pipe(setup)?;
    match ask(setup, &Request::Hello) {
        Ok(Answer::Hello(hello)) if hello.loaded => return Ok(()),
        Ok(Answer::Hello(_)) => {
            return wait_until_ready(pipe, None, setup.ready_wait)
                .map(|_| ())
                .map_err(|error| ready_failure(error, None, setup.ready_wait));
        }
        Ok(_) => return Err(unexpected()),
        Err(failed) if failed.kind == "not_running" => {}
        Err(failed) => return Err(failed),
    }
    let Some(command_exe) = &setup.command_exe else {
        return Err(client_failure(ClientError::NotRunning));
    };
    let Some(app) = find_app(command_exe) else {
        let places: Vec<String> = app_candidates(command_exe)
            .iter()
            .map(|place| place.display().to_string())
            .collect();
        let looked = if places.is_empty() {
            String::new()
        } else {
            format!(" (looked for {})", places.join(", "))
        };
        return Err(Failed::new(
            exit::UNREACHABLE,
            "not_running",
            format!(
                "PenDevo is not running, and this command cannot find pendevo.exe{looked}. \
                 Start PenDevo, then run the command again."
            ),
        ));
    };
    if !json {
        let _ = writeln!(err, "PenDevo is not running; opening it in the tray...");
    }
    let process = open_in_tray(&app).map_err(|error| {
        Failed::new(
            exit::UNREACHABLE,
            "not_running",
            format!(
                "Cannot open {}: {error}. Start PenDevo yourself, then run the command again.",
                app.display()
            ),
        )
    })?;
    wait_until_ready(pipe, Some(&process), setup.ready_wait)
        .map(|_| ())
        .map_err(|error| ready_failure(error, Some(&app), setup.ready_wait))
}

/// Turns a failed wait for the app into a failure that says what to do, with the last lines
/// of the app's log when the command opened it.
///
/// * `error` - why the app is not ready.
/// * `app` - the app's exe, when the command opened it.
/// * `wait` - how long the command waited.
fn ready_failure(error: ReadyError, app: Option<&std::path::Path>, wait: Duration) -> Failed {
    let log_part = || match app {
        Some(app) => {
            let path = app_log(app);
            let lines = last_lines_of(&path, APP_LOG_LINES);
            if lines.is_empty() {
                format!(" Its log: {}.", path.display())
            } else {
                format!(
                    " The last lines of its log ({}):\n  {}",
                    path.display(),
                    lines.join("\n  ")
                )
            }
        }
        None => String::new(),
    };
    match error {
        ReadyError::Exited { code } => Failed::new(
            exit::UNREACHABLE,
            "not_running",
            format!(
                "PenDevo ended (exit code {code}) before it answered. If another PenDevo was \
                 closing, run the command again in a moment; otherwise start PenDevo yourself \
                 to see why.{}",
                log_part()
            ),
        ),
        ReadyError::LoadFailed(message) => Failed::new(
            exit::UNREACHABLE,
            "not_loaded",
            format!("PenDevo could not load: {message} Open PenDevo to see why."),
        ),
        ReadyError::TimedOut { loading: true } => Failed::new(
            exit::UNREACHABLE,
            "not_loaded",
            format!(
                "PenDevo is still loading after {} s. Run the command again in a moment.",
                wait.as_secs()
            ),
        ),
        ReadyError::TimedOut { loading: false } => Failed::new(
            exit::UNREACHABLE,
            "not_running",
            format!(
                "PenDevo did not answer within {} s. Open PenDevo to see why, then run the \
                 command again.{}",
                wait.as_secs(),
                log_part()
            ),
        ),
        ReadyError::Client(error) => client_failure(error),
    }
}
