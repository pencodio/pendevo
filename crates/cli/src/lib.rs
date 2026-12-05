//! The `pendevo` command (roadmap milestone 22): lists, describes, starts and stops PenDevo's
//! projects, databases and services from a terminal or an AI tool, by talking to the running
//! app over the command pipe. This crate only reads the command line and prints; every
//! Windows call and process is in `pendevo-core`.
//!
//! Rules for AI use: a command never asks a question, the exit code says whether it worked
//! (see [`exit`]), every error says what to do next, and `--json` prints one JSON document on
//! stdout.

pub mod args;
pub mod output;

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use pendevo_core::command_pipe::client::{ClientError, connect_to};
use pendevo_core::command_pipe::launcher::{
    ReadyError, app_candidates, app_log, find_app, last_lines_of, open_in_tray, wait_until_ready,
};
use pendevo_core::command_pipe::protocol::{
    Answer, FailureKind, Hello, PROTOCOL, Request, Target, TargetKind,
};
use serde_json::{Value, json};

use crate::args::{Command, Invocation};

/// The exit codes, as `pendevo help` lists them.
pub mod exit {
    /// Done.
    pub const OK: u8 = 0;
    /// It did not work: a target did not reach the state asked for, or PenDevo refused.
    pub const FAILED: u8 = 1;
    /// The command line is wrong.
    pub const USAGE: u8 = 2;
    /// PenDevo cannot be reached: not opened, still loading, closing or another version.
    pub const UNREACHABLE: u8 = 3;
    /// No project, instance or service has the name, or the folder is not in a project.
    pub const NOT_FOUND: u8 = 4;
}

/// How long the command waits for an app it opened to load.
pub const READY_WAIT: Duration = Duration::from_secs(120);

/// How many lines of the app's own log a failed open prints.
const APP_LOG_LINES: usize = 10;

/// Where the command runs: the pipe to talk to, the current folder, and where to look for
/// the app.
#[derive(Debug, Clone)]
pub struct Setup {
    /// The command pipe's name, or why it is not known.
    pub pipe: Result<String, String>,
    /// The current folder, for commands without a name.
    pub folder: Option<PathBuf>,
    /// The command's own exe, next to which the app is looked for; `None` never opens the
    /// app (tests).
    pub command_exe: Option<PathBuf>,
    /// How long to wait for an opened app to load.
    pub ready_wait: Duration,
}

impl Setup {
    /// Returns the setup of a real run: the current user's pipe, the current folder and this
    /// exe.
    pub fn from_system() -> Setup {
        Setup {
            pipe: pendevo_core::command_pipe::pipe_name()
                .map_err(|error| format!("Cannot find PenDevo's command pipe: {error}.")),
            folder: std::env::current_dir().ok(),
            command_exe: std::env::current_exe().ok(),
            ready_wait: READY_WAIT,
        }
    }
}

/// What a command produced when it worked.
#[derive(Debug)]
struct Done {
    /// The text for people.
    text: String,
    /// The result for `--json`.
    result: Value,
}

/// Why a command did not work.
#[derive(Debug)]
struct Failed {
    /// The exit code.
    code: u8,
    /// A short word for `--json`: `usage`, `not_running`, `not_found`, `failed`, ...
    kind: &'static str,
    /// What went wrong and what to do next.
    message: String,
    /// Text for people that says it all already (a control outcome); printed instead of
    /// the message.
    text: Option<String>,
    /// The result for `--json`, when there is one (a control outcome).
    result: Option<Value>,
}

impl Failed {
    /// Makes a failure without a result.
    ///
    /// * `code` - the exit code.
    /// * `kind` - the short word for `--json`.
    /// * `message` - what went wrong and what to do next.
    fn new(code: u8, kind: &'static str, message: impl Into<String>) -> Failed {
        Failed {
            code,
            kind,
            message: message.into(),
            text: None,
            result: None,
        }
    }
}

/// Runs the command.
///
/// * `arguments` - the arguments after the program name.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `out` - stdout: the output, or the one JSON document.
/// * `err` - stderr: errors and progress for people.
///
/// Returns the exit code.
pub fn run(arguments: &[String], setup: &Setup, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let invocation = match args::parse(arguments) {
        Ok(invocation) => invocation,
        Err(usage) => {
            let failed = Failed::new(exit::USAGE, "usage", usage.message);
            return report(None, usage.json, Err(failed), out, err);
        }
    };
    let outcome = execute(&invocation, setup, err);
    report(
        Some(invocation.command.word()),
        invocation.json,
        outcome,
        out,
        err,
    )
}

/// Prints what a command produced and returns its exit code.
///
/// * `command` - the command's word, when the command line was read.
/// * `json` - print one JSON document.
/// * `outcome` - what the command produced.
/// * `out` - stdout.
/// * `err` - stderr.
fn report(
    command: Option<&str>,
    json: bool,
    outcome: Result<Done, Failed>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    // Write errors (a closed pipe after `| head`) cannot be reported anywhere.
    match outcome {
        Ok(done) => {
            if json {
                let document = json!({
                    "ok": true,
                    "command": command,
                    "exit_code": exit::OK,
                    "result": done.result,
                });
                let _ = writeln!(out, "{}", pretty(&document));
            } else {
                let _ = write!(out, "{}", done.text);
            }
            exit::OK
        }
        Err(failed) => {
            if json {
                let mut document = json!({
                    "ok": false,
                    "command": command,
                    "exit_code": failed.code,
                    "error": { "kind": failed.kind, "message": failed.message },
                });
                if let Some(result) = failed.result {
                    document["result"] = result;
                }
                let _ = writeln!(out, "{}", pretty(&document));
            } else if let Some(text) = &failed.text {
                let _ = write!(out, "{text}");
            } else {
                let _ = writeln!(err, "Error: {}", failed.message);
            }
            failed.code
        }
    }
}

/// Returns a JSON document as indented text.
///
/// * `value` - the document.
fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// Turns a value into JSON.
///
/// * `value` - the value.
fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Carries out a read command line.
///
/// * `invocation` - the command line.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
fn execute(invocation: &Invocation, setup: &Setup, err: &mut dyn Write) -> Result<Done, Failed> {
    let json = invocation.json;
    match &invocation.command {
        Command::Help => Ok(Done {
            text: output::HELP.to_owned(),
            result: json!({ "text": output::HELP }),
        }),
        Command::Version => {
            let app = running_app(setup);
            Ok(Done {
                text: output::version(app.as_ref()),
                result: json!({
                    "command_version": env!("CARGO_PKG_VERSION"),
                    "protocol": PROTOCOL,
                    "app": app.as_ref().map(to_json),
                }),
            })
        }
        Command::List => {
            ensure_app(setup, json, err)?;
            let Answer::List(list) = ask(setup, &Request::List)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::list(&list),
                result: to_json(&list),
            })
        }
        Command::Describe { project } => {
            ensure_app(setup, json, err)?;
            let project = project_or_folder(setup, project.as_deref())?;
            let Answer::Project(details) = ask(setup, &Request::Describe { project })? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::describe(&details),
                result: to_json(&details),
            })
        }
        Command::Launch { project } => {
            ensure_app(setup, json, err)?;
            let project = project_or_folder(setup, project.as_deref())?;
            let Answer::Launched { url } = ask(setup, &Request::Launch { project })? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: format!("Opened {url}\n"),
                result: json!({ "url": url }),
            })
        }
        Command::Control { action, name, all } => {
            ensure_app(setup, json, err)?;
            let target = if *all {
                Target::AllProjects
            } else {
                match name {
                    Some(name) => Target::Named {
                        name: name.clone(),
                        kind: None,
                    },
                    None => Target::Named {
                        name: project_or_folder(setup, None)?,
                        kind: Some(TargetKind::Project),
                    },
                }
            };
            if !json {
                let what = match &target {
                    Target::Named { name, .. } => name.clone(),
                    Target::AllProjects => "every project".to_owned(),
                };
                let verb = match action {
                    pendevo_core::command_pipe::protocol::Action::Start => "Starting",
                    pendevo_core::command_pipe::protocol::Action::Stop => "Stopping",
                    pendevo_core::command_pipe::protocol::Action::Restart => "Restarting",
                };
                let _ = writeln!(
                    err,
                    "{verb} {what} (waiting up to {} s)...",
                    invocation.timeout_secs
                );
            }
            let request = Request::Control {
                action: *action,
                target,
                timeout_secs: invocation.timeout_secs,
            };
            control_answer(ask(setup, &request)?)
        }
        Command::Poweroff => {
            ensure_app(setup, json, err)?;
            if !json {
                let _ = writeln!(
                    err,
                    "Stopping everything (waiting up to {} s)...",
                    invocation.timeout_secs
                );
            }
            let request = Request::Poweroff {
                timeout_secs: invocation.timeout_secs,
            };
            control_answer(ask(setup, &request)?)
        }
    }
}

/// Turns the answer of a start, stop, restart or poweroff into the command's outcome: a
/// failure when any target did not reach the state asked for.
///
/// * `answer` - the answer.
fn control_answer(answer: Answer) -> Result<Done, Failed> {
    let Answer::Control(outcome) = answer else {
        return Err(unexpected());
    };
    let text = output::outcome(&outcome);
    let result = to_json(&outcome);
    if outcome.all_ok() {
        return Ok(Done { text, result });
    }
    let messages: Vec<&str> = outcome
        .targets
        .iter()
        .filter(|target| !target.ok)
        .map(|target| target.message.as_str())
        .collect();
    Err(Failed {
        code: exit::FAILED,
        kind: "failed",
        message: messages.join(" "),
        text: Some(text),
        result: Some(result),
    })
}

/// Returns the failure of an answer of the wrong type.
fn unexpected() -> Failed {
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
fn pipe(setup: &Setup) -> Result<&str, Failed> {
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
fn ask(setup: &Setup, request: &Request) -> Result<Answer, Failed> {
    connect_to(pipe(setup)?)
        .and_then(|mut connection| connection.send(request))
        .map_err(client_failure)
}

/// Returns the running app's hello, without opening the app.
///
/// * `setup` - the setup.
fn running_app(setup: &Setup) -> Option<Hello> {
    match ask(setup, &Request::Hello) {
        Ok(Answer::Hello(hello)) => Some(hello),
        _ => None,
    }
}

/// Turns a client error into a failure with its exit code.
///
/// * `error` - the error.
fn client_failure(error: ClientError) -> Failed {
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
        ClientError::Failure(failure) => {
            let (code, kind) = match failure.kind {
                FailureKind::NotFound => (exit::NOT_FOUND, "not_found"),
                FailureKind::Refused => (exit::FAILED, "refused"),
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
fn project_or_folder(setup: &Setup, name: Option<&str>) -> Result<String, Failed> {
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
fn ensure_app(setup: &Setup, json: bool, err: &mut dyn Write) -> Result<(), Failed> {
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
