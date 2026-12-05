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
pub mod help_json;
pub mod output;

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use pendevo_core::command_pipe::client::{ClientError, connect_to};
use pendevo_core::command_pipe::launcher::{
    ReadyError, app_candidates, app_log, app_paths, find_app, last_lines_of, open_in_tray,
    wait_until_ready,
};
use pendevo_core::command_pipe::protocol::{
    Answer, CatalogCheck, DatabaseTarget, ExtensionChange, FailureKind, Hello, LogEntry, PROTOCOL,
    Progress, Request, RestoreSource, SourceLine, Target, TargetKind, UpdateStatus,
};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{ConsoleOutput, exit_on_ctrl_c};
use pendevo_core::runtime::exec::{self, ExecCommand, ExecError, LooseBuilds};
use pendevo_core::update::check::{AvailableUpdate, UpdateState};
use serde_json::{Value, json};

use crate::args::{Command, ComponentsCommand, DbCommand, ExtAction, Invocation};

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

/// How many lines of the app's own log a failed open prints.
const APP_LOG_LINES: usize = 10;

/// How long `pendevo update` waits for the restarted PenDevo beyond the new version's start
/// limit: the end of the stop, and the start of the old version after a rollback.
const RESTART_EXTRA_WAIT: Duration = Duration::from_secs(90);

/// How often `pendevo update` asks whether the restarted PenDevo answers.
const RESTART_POLL: Duration = Duration::from_millis(500);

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
                Some(topic) => (
                    output::command_help(topic),
                    help_json::topic_document(topic),
                ),
                None => (output::HELP.to_owned(), help_json::document()),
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

/// Carries out `pendevo components list`, `install` and `rescan` (`refresh` prints as it
/// goes, see [`refresh`]).
///
/// * `invocation` - the command line.
/// * `components` - the components command.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
fn run_components(
    invocation: &Invocation,
    components: &ComponentsCommand,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    match components {
        ComponentsCommand::List { kind } => {
            let Answer::Components(list) = ask(setup, &Request::ComponentList { kind: *kind })?
            else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::components(&list, kind.is_some()),
                result: to_json(&list),
            })
        }
        ComponentsCommand::Install { kind, version } => {
            if !json {
                let _ = writeln!(
                    err,
                    "Installing {} {version} (waiting up to {} s)...",
                    kind.display_name(),
                    invocation.timeout_secs
                );
            }
            let request = Request::InstallComponent {
                kind: *kind,
                version: version.clone(),
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::ComponentInstalled(installed) =
                ask_with_progress(setup, &request, json, err)?
            else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::installed_build(&installed),
                result: to_json(&installed),
            })
        }
        ComponentsCommand::Rescan => {
            let request = Request::RescanComponents {
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::Rescanned(outcome) = ask(setup, &request)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::rescanned(&outcome),
                result: to_json(&outcome),
            })
        }
        // `run` carries refresh out itself: it prints each source as it is read.
        ComponentsCommand::Refresh { .. } => Err(Failed::new(
            exit::FAILED,
            "failed",
            "components refresh runs in `run`; this is a bug in the pendevo command.",
        )),
    }
}

/// Returns a source of a check as `--json` gives it, with `seconds` instead of
/// milliseconds.
///
/// * `line` - the source.
fn source_json(line: &SourceLine) -> Value {
    json!({
        "kind": line.kind,
        "name": line.name,
        "status": line.status,
        "seconds": seconds(line.millis),
        "new_versions": line.new_versions,
        "newest": line.newest,
        "error": line.error.as_ref().map(to_json),
    })
}

/// Returns milliseconds as seconds with one decimal, for `--json`.
///
/// * `millis` - the time.
fn seconds(millis: u64) -> f64 {
    (millis / 100) as f64 / 10.0
}

/// Carries out `pendevo components refresh`: prints each source on stdout as soon as it is
/// read (not with `--json`), and returns the summary, or a failure when a source could not
/// be read.
///
/// * `invocation` - the command line.
/// * `kinds` - the components; empty checks every one.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `out` - stdout, for the source lines.
/// * `err` - stderr, for progress lines.
fn refresh(
    invocation: &Invocation,
    kinds: &[pendevo_core::catalog::ComponentKind],
    setup: &Setup,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let request = Request::RefreshCatalog {
        kinds: kinds.to_vec(),
        timeout_secs: invocation.timeout_secs,
    };
    let mut print = |progress: &Progress| {
        if json {
            return;
        }
        let _ = writeln!(out, "{}", progress.step);
    };
    let answer = connect_to(pipe(setup)?)
        .and_then(|mut connection| connection.send_with_progress(&request, &mut print))
        .map_err(client_failure)?;
    let Answer::CatalogChecked(check) = answer else {
        return Err(unexpected());
    };
    check_outcome(&check)
}

/// Turns the end of a check into the command's outcome: the summary line and the `--json`
/// result, and exit code 1 when a source could not be read.
///
/// * `check` - the end of the check.
fn check_outcome(check: &CatalogCheck) -> Result<Done, Failed> {
    let text = output::check_summary(check);
    let sources: Vec<Value> = check.sources.iter().map(source_json).collect();
    let result = json!({
        "sources": sources,
        "seconds": seconds(check.millis),
        "new_versions": check.new_versions,
        "failed": check.failed,
    });
    let failures: Vec<&SourceLine> = check
        .sources
        .iter()
        .filter(|line| line.error.is_some())
        .collect();
    if failures.is_empty() {
        return Ok(Done { text, result });
    }
    let all_offline = failures.iter().all(|line| {
        line.error
            .as_ref()
            .is_some_and(|error| error.kind == "offline")
    });
    let messages: Vec<String> = failures
        .iter()
        .map(|line| {
            let reason = line
                .error
                .as_ref()
                .map(|error| error.message.clone())
                .unwrap_or_default();
            format!("{}: {reason}", line.name)
        })
        .collect();
    Err(Failed {
        code: exit::FAILED,
        kind: if all_offline {
            "offline"
        } else {
            "source_failed"
        },
        message: format!(
            "Could not check {} of the sources; the others were saved. {}",
            failures.len(),
            messages.join(" ")
        ),
        text: Some(text),
        result: Some(result),
    })
}

/// Carries out a `pendevo db` command: sends its request and waits for the answer, which
/// comes once the work is done or the time is up.
///
/// * `invocation` - the command line.
/// * `db` - the db command.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
fn run_db(
    invocation: &Invocation,
    db: &DbCommand,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let timeout_secs = invocation.timeout_secs;
    let (request, progress) = match db {
        DbCommand::List { instance } => (
            Request::DatabaseList {
                instance: instance.clone(),
            },
            None,
        ),
        DbCommand::Create {
            database,
            instance,
            user,
            password,
            charset,
            collation,
            write_env,
        } => {
            let mut target = database_target(setup, database, instance.as_deref())?;
            if *write_env && target.project.is_none() {
                target.project = Some(project_or_folder(setup, None).map_err(|failed| {
                    if failed.kind != "not_found" {
                        return failed;
                    }
                    Failed::new(
                        exit::NOT_FOUND,
                        "not_found",
                        "--write-env writes the .env of the project of the current folder, and \
                         no PenDevo project holds this folder. Run the command in the project \
                         folder, or leave out --write-env and copy the lines it prints."
                            .to_owned(),
                    )
                })?);
            }
            (
                Request::CreateDatabase {
                    target,
                    charset: charset.clone(),
                    collation: collation.clone(),
                    user: user.clone(),
                    password: password.clone(),
                    write_env: *write_env,
                    timeout_secs,
                },
                Some(format!("Creating database {database}")),
            )
        }
        DbCommand::Drop { database, instance } => (
            Request::DropDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                timeout_secs,
            },
            Some(format!("Backing up and dropping {database}")),
        ),
        DbCommand::Backup { database, instance } => (
            Request::BackupDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                timeout_secs,
            },
            Some(format!("Backing up {database}")),
        ),
        DbCommand::Import {
            database,
            file,
            instance,
            backup_first,
            drop_tables,
            quick,
        } => (
            Request::ImportDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                file: full_path(setup, file)?,
                backup_first: *backup_first,
                drop_tables: *drop_tables,
                quick: *quick,
                timeout_secs,
            },
            Some(format!("Importing into {database}")),
        ),
        DbCommand::Backups {
            database,
            instance,
            delete,
        } => {
            let chosen = database_target(setup, "", instance.as_deref())?;
            match delete {
                Some(file) => (
                    Request::DeleteBackup {
                        instance: chosen.instance,
                        project: chosen.project,
                        file: file.clone(),
                        path: full_path(setup, std::path::Path::new(file))?,
                        timeout_secs,
                    },
                    None,
                ),
                None => (
                    Request::DatabaseBackups {
                        instance: chosen.instance,
                        project: chosen.project,
                        database: database.clone(),
                    },
                    None,
                ),
            }
        }
        DbCommand::Restore {
            database,
            file,
            instance,
            quick,
        } => {
            let source = match file {
                Some(file) => RestoreSource::File {
                    typed: file.clone(),
                    path: full_path(setup, std::path::Path::new(file))?,
                },
                None => RestoreSource::Latest,
            };
            (
                Request::RestoreDatabase {
                    target: database_target(setup, database, instance.as_deref())?,
                    source,
                    quick: *quick,
                    timeout_secs,
                },
                Some(format!("Checking the backup and restoring {database}")),
            )
        }
        DbCommand::Export {
            database,
            file,
            instance,
        } => (
            Request::ExportDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                file: full_path(setup, file)?,
                timeout_secs,
            },
            Some(format!("Exporting {database}")),
        ),
    };
    if let Some(progress) = progress
        && !json
    {
        let _ = writeln!(err, "{progress} (waiting up to {timeout_secs} s)...");
    }
    match ask(setup, &request)? {
        Answer::Databases(list) => Ok(Done {
            text: output::database_list(&list),
            result: to_json(&list),
        }),
        Answer::DatabaseCreated(created) => Ok(Done {
            text: output::new_database(&created),
            result: to_json(&created),
        }),
        Answer::DatabaseTask(outcome) => Ok(Done {
            text: output::database_task(&outcome),
            result: to_json(&outcome),
        }),
        Answer::Backups(list) => Ok(Done {
            text: output::backups(&list),
            result: to_json(&list),
        }),
        Answer::BackupDeleted(deleted) => Ok(Done {
            text: format!("{}\n", deleted.message),
            result: to_json(&deleted),
        }),
        _ => Err(unexpected()),
    }
}

/// Returns the database a db command acts on. Without an instance, the project of the
/// current folder is sent along, so PenDevo picks the only database instance in its Start
/// with.
///
/// * `setup` - the setup.
/// * `database` - the database.
/// * `instance` - the instance given with `--instance`, if any.
fn database_target(
    setup: &Setup,
    database: &str,
    instance: Option<&str>,
) -> Result<DatabaseTarget, Failed> {
    if let Some(instance) = instance {
        return Ok(DatabaseTarget {
            database: database.to_owned(),
            instance: Some(instance.to_owned()),
            project: None,
        });
    }
    let project = project_or_folder(setup, None).map_err(|failed| {
        if failed.kind != "not_found" {
            return failed;
        }
        let folder = setup
            .folder
            .as_ref()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default();
        Failed::new(
            exit::NOT_FOUND,
            "not_found",
            format!(
                "No PenDevo project holds {folder}, so pendevo cannot pick the database \
                 instance. Name it with --instance NAME (`pendevo db list` shows them)."
            ),
        )
    })?;
    Ok(DatabaseTarget {
        database: database.to_owned(),
        instance: None,
        project: Some(project),
    })
}

/// Returns a file path as a full path: a relative one is read from the current folder.
///
/// * `setup` - the setup, with the current folder.
/// * `file` - the path typed.
fn full_path(setup: &Setup, file: &std::path::Path) -> Result<PathBuf, Failed> {
    if file.is_absolute() {
        return Ok(file.to_path_buf());
    }
    match &setup.folder {
        Some(folder) => Ok(folder.join(file)),
        None => Err(Failed::new(
            exit::FAILED,
            "failed",
            format!(
                "Cannot read the current folder, so {} cannot be found. Give the file's full \
                 path.",
                file.display()
            ),
        )),
    }
}

/// Builds the log request of `pendevo logs`.
///
/// * `setup` - the setup.
/// * `name` - the project, instance or service named, or `None` for the project of the
///   current folder.
/// * `tail` - how many of the last lines to send first.
/// * `follow` - send every new line after them.
///
/// Returns the request, or the failure of a folder outside every project.
fn logs_request(
    setup: &Setup,
    name: Option<&str>,
    tail: usize,
    follow: bool,
) -> Result<Request, Failed> {
    let (name, kind) = match name {
        Some(name) => (name.to_owned(), None),
        None => (project_or_folder(setup, None)?, Some(TargetKind::Project)),
    };
    Ok(Request::Logs {
        name,
        kind,
        tail,
        follow,
    })
}

/// Carries out `pendevo logs -f`: prints the last lines, then each new line as it comes,
/// until PenDevo ends the follow or the user presses Ctrl+C (exit code 0). With `--json`
/// each line is one JSON object on a line of its own.
///
/// * `invocation` - the command line.
/// * `name` - the project, instance or service named, if any.
/// * `tail` - how many of the last lines to print first.
/// * `setup` - the setup.
/// * `out` - stdout, for the log lines.
/// * `err` - stderr, for progress lines.
///
/// Returns when the follow has ended, or the failure.
fn follow_logs(
    invocation: &Invocation,
    name: Option<&str>,
    tail: usize,
    setup: &Setup,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let request = logs_request(setup, name, tail, true)?;
    let mut connection = connect_to(pipe(setup)?).map_err(client_failure)?;
    let Answer::Logs(first) = connection.send(&request).map_err(client_failure)? else {
        return Err(unexpected());
    };
    // Ctrl+C is how a follow ends: it is not a failure.
    let _ = exit_on_ctrl_c(0);
    let target = match &request {
        Request::Logs { name, .. } => name.clone(),
        _ => String::new(),
    };
    if !json {
        let _ = writeln!(err, "Following the logs of {target}. Press Ctrl+C to stop.");
    }
    let mut width = 0;
    for line in &first.lines {
        if !print_followed(out, line, json, &mut width) {
            return Ok(());
        }
    }
    loop {
        match connection.next_log_line() {
            Ok(Some(line)) => {
                if !print_followed(out, &line, json, &mut width) {
                    return Ok(());
                }
            }
            Ok(None) => {
                if !json {
                    let _ = writeln!(
                        err,
                        "PenDevo ended the follow: it is closing, or {target} was removed."
                    );
                }
                return Ok(());
            }
            Err(error) => return Err(client_failure(error)),
        }
    }
}

/// Prints one followed log line at once: as text aligned after the widest log name so far,
/// or as one JSON object on its own line.
///
/// * `out` - stdout.
/// * `line` - the line.
/// * `json` - print JSON.
/// * `width` - the widest log name so far; updated.
///
/// Returns `false` when stdout is closed (the reader has gone), so the follow ends.
fn print_followed(out: &mut dyn Write, line: &LogEntry, json: bool, width: &mut usize) -> bool {
    let text = if json {
        format!("{}\n", to_json(line))
    } else {
        *width = (*width).max(line.source.chars().count());
        output::log_line(line, *width)
    };
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .is_ok()
}

/// Carries out `pendevo exec` and the tool shortcuts: finds the project in the data folder,
/// prepares the command with the project's environment and runs it in this console.
///
/// * `setup` - the setup.
/// * `project` - the project named with `--project`, if any.
/// * `command` - what to run.
///
/// Returns the command's exit code, or the failure that kept it from running.
fn run_exec(
    setup: &Setup,
    project: Option<&str>,
    builds: &LooseBuilds,
    command: &ExecCommand,
) -> Result<u32, Failed> {
    let paths = match &setup.app_paths {
        Some(paths) => paths.clone(),
        None => {
            let Some(command_exe) = &setup.command_exe else {
                return Err(Failed::new(
                    exit::FAILED,
                    "failed",
                    "Cannot find PenDevo's data folder. Run the pendevo command that came with \
                     PenDevo.",
                ));
            };
            app_paths(command_exe).map_err(|error| {
                Failed::new(
                    exit::FAILED,
                    "failed",
                    format!(
                        "Cannot find PenDevo's data folder: {error}. Run the pendevo command \
                         that came with PenDevo."
                    ),
                )
            })?
        }
    };
    let folder = setup.folder.as_deref();
    let prepared = if builds.is_empty() {
        match exec::prepare_from_data(&paths, project, folder, command) {
            // Outside every project: the Settings › Defaults builds (roadmap 22.8).
            Err(ExecError::ProjectNotFound(_)) if project.is_none() => {
                exec::prepare_outside_from_data(&paths, builds, folder, command)
            }
            other => other,
        }
    } else {
        exec::prepare_outside_from_data(&paths, builds, folder, command)
    }
    .map_err(exec_failure)?;
    exec::run(&prepared, ConsoleOutput::Inherit).map_err(|error| {
        Failed::new(
            exit::FAILED,
            "failed",
            format!(
                "Cannot start {}: {error}. Check that the build is complete, or run Rescan on \
                 PenDevo's Components page.",
                prepared.program.display()
            ),
        )
    })
}

/// Turns an exec error into a failure with its exit code.
///
/// * `error` - the error.
fn exec_failure(error: ExecError) -> Failed {
    let (code, kind) = match &error {
        ExecError::ProjectNotFound(_) => (exit::NOT_FOUND, "not_found"),
        ExecError::NoBuild(_) => (exit::FAILED, "no_build"),
        ExecError::ProgramNotFound(_) => (exit::FAILED, "program_not_found"),
        ExecError::Failed(_) => (exit::FAILED, "failed"),
    };
    Failed::new(code, kind, error.to_string())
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

/// Sends one request to the running app and prints its progress lines (downloads) on stderr
/// while waiting for the answer.
///
/// * `setup` - the setup.
/// * `request` - the request.
/// * `json` - `--json` was given, so no progress lines are printed.
/// * `err` - stderr, for progress lines.
///
/// Returns the answer, or the failure with its exit code.
fn ask_with_progress(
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
                output::size_text(done),
                output::size_text(total),
                done.saturating_mul(100) / total
            ),
            (done, _) => format!(": {}", output::size_text(done)),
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
                FailureKind::Failed => (exit::FAILED, "failed"),
                FailureKind::SourceFailed => (exit::FAILED, "source_failed"),
                FailureKind::Offline => (exit::FAILED, "offline"),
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

/// Returns the newer release the last update check found, read from PenDevo's data folder
/// (also when PenDevo does not run); `None` when there is none, it was skipped, or the folder
/// is not known.
///
/// * `setup` - the setup.
/// * `app` - the running app's hello, whose folder is the data folder's.
fn known_update(setup: &Setup, app: Option<&Hello>) -> Option<AvailableUpdate> {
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
fn update(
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
