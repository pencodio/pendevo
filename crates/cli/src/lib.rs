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
mod ctrl_c;
pub mod help;
pub mod help_json;
mod launch;
mod logs;
pub mod output;
mod run_components;
mod run_db;
mod run_projects;
mod secrets;
mod update;

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use pendevo_core::paths::Paths;
use serde_json::{Value, json};

use crate::args::{Command, ComponentsCommand, Invocation};
use crate::logs::{follow_logs, run_exec, run_logs};
use crate::run_components::{refresh, run_components, run_ext};
use crate::run_db::run_db;
use crate::run_projects::{
    run_config, run_control, run_create, run_delete, run_describe, run_launch, run_list, run_live,
    run_park, run_parked, run_poweroff, run_share, run_stop_share,
};
use crate::update::{run_version, update};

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
            return match run_exec(setup, project.as_deref(), builds, command, err) {
                Ok(code) => code,
                Err(failed) => report(Some(word), invocation.json, false, Err(failed), out, err),
            };
        }
        Command::Components(ComponentsCommand::Refresh { kinds }) => {
            ctrl_c::arm(&invocation.command);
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
            ascii_json(&value.to_string())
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
    ascii_json(&serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string()))
}

/// Returns JSON text with every character outside ASCII written as a `\uXXXX` escape, so the
/// output reads the same in every console code page: Windows PowerShell 5.1 decodes a
/// program's output with the console's code page, not UTF-8 (roadmap 42.12). JSON readers
/// turn the escapes back into the characters.
///
/// * `json` - JSON text, as serde_json writes it: other characters appear only inside strings.
pub(crate) fn ascii_json(json: &str) -> String {
    let mut text = String::with_capacity(json.len());
    for character in json.chars() {
        if character.is_ascii() {
            text.push(character);
            continue;
        }
        let mut units = [0u16; 2];
        for unit in character.encode_utf16(&mut units) {
            text.push_str(&format!("\\u{unit:04x}"));
        }
    }
    text
}

/// Turns a value into JSON.
///
/// * `value` - the value.
fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Carries out a read command line: hands it to the function of its command.
///
/// * `invocation` - the command line.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
fn execute(invocation: &Invocation, setup: &Setup, err: &mut dyn Write) -> Result<Done, Failed> {
    ctrl_c::arm(&invocation.command);
    match &invocation.command {
        Command::Help { topic } => Ok(run_help(*topic)),
        Command::Version => Ok(run_version(setup)),
        Command::Update {
            check,
            yes,
            version,
        } => update(invocation, *check, *yes, version.as_deref(), setup, err),
        Command::List => run_list(invocation, setup, err),
        Command::Describe {
            project,
            show_secrets,
        } => run_describe(invocation, project.as_deref(), *show_secrets, setup, err),
        Command::Launch { project } => run_launch(invocation, project.as_deref(), setup, err),
        Command::Control { action, name, all } => {
            run_control(invocation, *action, name.as_deref(), *all, setup, err)
        }
        Command::Logs { name, tail, .. } => {
            run_logs(invocation, name.as_deref(), *tail, setup, err)
        }
        Command::Db(db) => run_db(invocation, db, setup, err),
        Command::Components(components) => run_components(invocation, components, setup, err),
        Command::Ext { project, action } => {
            run_ext(invocation, project.as_deref(), action, setup, err)
        }
        Command::Create(create) => run_create(invocation, create, setup, err),
        Command::Config { project, changes } => {
            run_config(invocation, project.as_deref(), changes, setup, err)
        }
        Command::Live { on, project } => run_live(invocation, *on, project.as_deref(), setup, err),
        Command::Delete { project, permanent } => {
            run_delete(invocation, project.as_deref(), *permanent, setup, err)
        }
        Command::Parked => run_parked(invocation, setup, err),
        Command::Park { folder } => run_park(invocation, true, folder.as_deref(), setup, err),
        Command::Unpark { folder } => run_park(invocation, false, folder.as_deref(), setup, err),
        Command::Share {
            project,
            hostname,
            quick,
        } => run_share(
            invocation,
            project.as_deref(),
            hostname.as_deref(),
            *quick,
            setup,
            err,
        ),
        Command::StopShare { project } => {
            run_stop_share(invocation, project.as_deref(), setup, err)
        }
        // `run` carries these out itself: their output does not go through `report`.
        Command::Exec { .. } => Err(Failed::new(
            exit::FAILED,
            "failed",
            "exec runs in `run`; this is a bug in the pendevo command.",
        )),
        Command::Poweroff => run_poweroff(invocation, setup, err),
    }
}

/// Returns the help text and its `--json` document.
///
/// * `topic` - the command whose help is asked for, or `None` for the general help.
fn run_help(topic: Option<&str>) -> Done {
    let (text, result) = match topic {
        Some(topic) => (help::command_help(topic), help_json::topic_document(topic)),
        None => (help::HELP.to_owned(), help_json::document()),
    };
    Done { result, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--json` output is plain ASCII, so Windows PowerShell 5.1 reads it in any console code
    /// page, and JSON readers get the same text back (roadmap 42.12).
    #[test]
    fn json_output_is_ascii_and_reads_back_the_same() {
        let value =
            serde_json::json!({ "name": "caf\u{e9} \u{65e5}\u{672c} \u{1f600}", "path": "D:\\x" });
        let text = pretty(&value);
        assert!(text.is_ascii(), "{text}");
        assert!(text.contains("caf\\u00e9"), "{text}");
        assert!(text.contains("\\ud83d\\ude00"), "{text}");
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back, value);
        let line = ascii_json(&value.to_string());
        assert!(line.is_ascii(), "{line}");
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), value);
    }
}
