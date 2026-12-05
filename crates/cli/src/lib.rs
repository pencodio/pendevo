//! The `pendevo` command (roadmap milestone 22): lists, describes, starts and stops PenDevo's
//! projects, databases and services from a terminal or an AI tool, by talking to the running
//! app over the command pipe. This crate only reads the command line and prints; every
//! Windows call and process is in `pendevo-core`.
//!
//! `exec` and the `php`, `composer`, `npm` and `node` shortcuts need no running app: they read
//! the project from the data folder and run the command in this console with the project's
//! environment, and the command's exit code becomes this command's exit code.
//!
//! Rules for AI use: a command never asks a question, the exit code says whether it worked
//! (see [`exit`]), every error says what to do next, and `--json` prints one JSON document on
//! stdout (`logs -f --json` prints one JSON object per line).

pub mod args;
pub mod help;
pub mod help_json;
mod launch;
mod logs;
pub mod output;
mod run_components;
mod run_db;
mod update;

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use pendevo_core::command_pipe::protocol::{
    Answer, ExtensionChange, PROTOCOL, Request, Target, TargetKind,
};
use pendevo_core::paths::Paths;
use serde_json::{Value, json};

use crate::args::{Command, ComponentsCommand, ExtAction, Invocation};
use crate::launch::{
    ask, ask_with_progress, ensure_app, project_or_folder, running_app, unexpected,
};
use crate::logs::{follow_logs, logs_request, run_exec};
use crate::run_components::{refresh, run_components};
use crate::run_db::{full_path, run_db};
use crate::update::{known_update, update};

/// The exit codes, as `pendevo help` lists them. `exec` and the shortcuts end with the exit
/// code of the command they ran once it has started.
pub mod exit {
    /// Done.
    pub const OK: u32 = 0;
    /// It did not work: a target did not reach the state asked for, or PenDevo refused.
    pub const FAILED: u32 = 1;
    /// The command line is wrong.
    pub const USAGE: u32 = 2;
    /// PenDevo cannot be reached: not opened, still loading, closing or another version.
    pub const UNREACHABLE: u32 = 3;
    /// No project, instance or service has the name, or the folder is not in a project.
    pub const NOT_FOUND: u32 = 4;
}

/// How long the command waits for an app it opened to load.
pub const READY_WAIT: Duration = Duration::from_secs(120);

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
    /// PenDevo's folders, for `exec`, which reads the data folder without the app; `None`
    /// finds them as the app next to `command_exe` does.
    pub app_paths: Option<Paths>,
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
            app_paths: None,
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
    code: u32,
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
    fn new(code: u32, kind: &'static str, message: impl Into<String>) -> Failed {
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
pub fn run(arguments: &[String], setup: &Setup, out: &mut dyn Write, err: &mut dyn Write) -> u32 {
    let invocation = match args::parse(arguments) {
        Ok(invocation) => invocation,
        Err(usage) => {
            let failed = Failed::new(exit::USAGE, "usage", usage.message);
            return report(None, usage.json, false, Err(failed), out, err);
        }
    };
    let word = invocation.command.word();
    match &invocation.command {
        Command::Exec {
            project,
            builds,
            command,
        } => {
            return match run_exec(setup, project.as_deref(), builds, command) {
                Ok(code) => code,
                Err(failed) => report(Some(word), invocation.json, false, Err(failed), out, err),
            };
        }
        Command::Components(ComponentsCommand::Refresh { kinds }) => {
            let outcome = refresh(&invocation, kinds, setup, out, err);
            return report(Some(word), invocation.json, false, outcome, out, err);
        }
        Command::Logs {
            name,
            follow: true,
            tail,
        } => {
            return match follow_logs(&invocation, name.as_deref(), *tail, setup, out, err) {
                Ok(()) => exit::OK,
                Err(failed) => report(Some(word), invocation.json, true, Err(failed), out, err),
            };
        }
        _ => {}
    }
    let outcome = execute(&invocation, setup, err);
    // The help's JSON is printed on one line, so an AI tool reads the command map in fewer
    // tokens (roadmap 22.14).
    let one_line = matches!(invocation.command, Command::Help { .. });
    report(Some(word), invocation.json, one_line, outcome, out, err)
}

/// Prints what a command produced and returns its exit code.
///
/// * `command` - the command's word, when the command line was read.
/// * `json` - print one JSON document.
/// * `one_line` - print the JSON document on one line (`logs -f`, which prints JSON lines).
/// * `outcome` - what the command produced.
/// * `out` - stdout.
/// * `err` - stderr.
fn report(
    command: Option<&str>,
    json: bool,
    one_line: bool,
    outcome: Result<Done, Failed>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u32 {
    let pretty = |value: &Value| {
        if one_line {
            value.to_string()
        } else {
            pretty(value)
        }
    };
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
        Command::Help { topic } => {
            let (text, result) = match topic {
                Some(topic) => (help::command_help(topic), help_json::topic_document(topic)),
                None => (help::HELP.to_owned(), help_json::document()),
            };
            Ok(Done { result, text })
        }
        Command::Version => {
            let app = running_app(setup);
            let newer = known_update(setup, app.as_ref());
            Ok(Done {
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
            })
        }
        Command::Update { check, yes } => update(invocation, *check, *yes, setup, err),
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
        Command::Logs { name, tail, .. } => {
            ensure_app(setup, json, err)?;
            let request = logs_request(setup, name.as_deref(), *tail, false)?;
            let Answer::Logs(lines) = ask(setup, &request)? else {
                return Err(unexpected());
            };
            if lines.lines.is_empty() && !json {
                let _ = writeln!(err, "No log lines yet.");
            }
            Ok(Done {
                text: output::log_text(&lines.lines),
                result: to_json(&lines),
            })
        }
        Command::Db(db) => run_db(invocation, db, setup, err),
        Command::Components(components) => run_components(invocation, components, setup, err),
        Command::Ext { project, action } => {
            ensure_app(setup, json, err)?;
            let project = project_or_folder(setup, project.as_deref())?;
            let change = match action {
                ExtAction::List => None,
                ExtAction::Enable(name) => Some(ExtensionChange {
                    name: name.clone(),
                    on: true,
                }),
                ExtAction::Disable(name) => Some(ExtensionChange {
                    name: name.clone(),
                    on: false,
                }),
            };
            let request = Request::PhpExtensions {
                project,
                change,
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::Extensions(list) = ask_with_progress(setup, &request, json, err)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::extensions(&list),
                result: to_json(&list),
            })
        }
        Command::Create(create) => {
            ensure_app(setup, json, err)?;
            if create.list {
                let Answer::CreateChoices(choices) = ask(setup, &Request::CreateChoices)? else {
                    return Err(unexpected());
                };
                return Ok(Done {
                    text: output::create_choices(&choices),
                    result: to_json(&choices),
                });
            }
            let mut request = create.request.clone();
            request.current = setup.folder.clone();
            if let Some(folder) = &request.folder {
                request.folder = Some(full_path(setup, folder)?);
            }
            request.timeout_secs = invocation.timeout_secs;
            if !json && !request.dry_run {
                let _ = writeln!(
                    err,
                    "Creating the project (waiting up to {} s)...",
                    invocation.timeout_secs
                );
            }
            let answer =
                ask_with_progress(setup, &Request::CreateProject(Box::new(request)), json, err)?;
            let Answer::Created(plan) = answer else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::created(&plan),
                result: to_json(&plan),
            })
        }
        Command::Config { project, changes } => {
            ensure_app(setup, json, err)?;
            let project = project_or_folder(setup, project.as_deref())?;
            let request = Request::ProjectConfig {
                project,
                changes: changes.clone(),
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::Config(config) = ask_with_progress(setup, &request, json, err)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::config(&config),
                result: to_json(&config),
            })
        }
        Command::Delete { project } => {
            ensure_app(setup, json, err)?;
            let project = project_or_folder(setup, project.as_deref())?;
            let request = Request::DeleteProject {
                project,
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::ProjectDeleted { project, message } = ask(setup, &request)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: format!("{message}\n"),
                result: json!({ "project": project, "message": message }),
            })
        }
        Command::Share { project, hostname } => {
            ensure_app(setup, json, err)?;
            let project = project_or_folder(setup, project.as_deref())?;
            if !json {
                let _ = writeln!(
                    err,
                    "Sharing {project} (waiting up to {} s for the public address)...",
                    invocation.timeout_secs
                );
            }
            let request = Request::Share {
                project,
                hostname: hostname.clone(),
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::Shared(shared) = ask(setup, &request)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::shared(&shared),
                result: to_json(&shared),
            })
        }
        Command::StopShare { project } => {
            ensure_app(setup, json, err)?;
            let project = project_or_folder(setup, project.as_deref())?;
            let request = Request::StopShare {
                project,
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::ShareStopped(stopped) = ask(setup, &request)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: format!("{}\n", stopped.message),
                result: to_json(&stopped),
            })
        }
        // `run` carries these out itself: their output does not go through `report`.
        Command::Exec { .. } => Err(Failed::new(
            exit::FAILED,
            "failed",
            "exec runs in `run`; this is a bug in the pendevo command.",
        )),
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
