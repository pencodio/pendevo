//! Reading the command line of the `pendevo` command (roadmap 22.2, 22.3).
//!
//! `exec` and the tool shortcuts (`php`, `composer`, `npm`, `node`) pass the rest of the
//! line through untouched: `pendevo php -v` gives `-v` to PHP. Options of the `pendevo`
//! command itself go before the command word (`pendevo --project shop php -v`), and for
//! `exec` also between `exec` and `--`.

use std::ffi::OsString;
use std::path::PathBuf;

use pendevo_core::catalog::ComponentKind;
use pendevo_core::command_pipe::protocol::{Action, ConfigChanges, CreateRequest, JsChoice};
use pendevo_core::runtime::exec::{ExecCommand, LooseBuilds, Tool};

/// How long start, stop, restart and poweroff wait for the outcome when `--timeout` is not
/// given, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 120;

/// How long `pendevo update` waits for the download, its check and the stop of everything
/// when no `--timeout` is given.
pub const DEFAULT_UPDATE_TIMEOUT_SECS: u64 = 600;

/// How many of the last log lines `pendevo logs` prints when `--tail` is not given.
pub const DEFAULT_TAIL: usize = 100;

/// How long create and config wait for downloads and a template's scaffolder when
/// `--timeout` is not given, in seconds (as long as New project lets a scaffolder run).
pub const DEFAULT_CREATE_TIMEOUT_SECS: u64 = 1200;

/// The options of `pendevo db` that take a value.
const DB_VALUE_OPTIONS: [&str; 7] = [
    "--timeout",
    "--instance",
    "--user",
    "--password",
    "--charset",
    "--collation",
    "--delete",
];

/// The options of `create`, `config` and `delete` that take a value.
const PROJECT_VALUE_OPTIONS: [&str; 16] = [
    "--timeout",
    "--template",
    "--name",
    "--folder",
    "--php",
    "--web-server",
    "--node",
    "--js",
    "--bun",
    "--domain",
    "--port",
    "--start-with",
    "--start-on-open",
    "--command",
    "--web-root",
    "--vite",
];

/// The options of `exec` and the tool shortcuts that take a value.
const EXEC_VALUE_OPTIONS: [&str; 4] = ["--project", "--php", "--node", "--bun"];

/// Returns whether an option takes a value, so the value is not read as the command word.
///
/// * `option` - the option as typed, without a value.
fn takes_value(option: &str) -> bool {
    option == "--tail"
        || option == "--host"
        || DB_VALUE_OPTIONS.contains(&option)
        || PROJECT_VALUE_OPTIONS.contains(&option)
        || EXEC_VALUE_OPTIONS.contains(&option)
}

/// What the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Projects, database instances, the Web proxy and Mailpit.
    List,
    /// One project's details; `None` is the project of the current folder.
    Describe { project: Option<String> },
    /// Start, stop or restart one name, the project of the current folder, or every project.
    Control {
        action: Action,
        name: Option<String>,
        all: bool,
    },
    /// Stop everything; the app stays open.
    Poweroff,
    /// Open a project in the browser; `None` is the project of the current folder.
    Launch { project: Option<String> },
    /// The last log lines of a project, an instance or a service, and with `follow` every new
    /// line; `None` is the project of the current folder.
    Logs {
        name: Option<String>,
        follow: bool,
        tail: usize,
    },
    /// Run a command in a project's environment; `project: None` is the project of the
    /// current folder, or no project (the Settings › Defaults builds) outside every project.
    Exec {
        project: Option<String>,
        /// `--php`, `--node`, `--bun`: run outside a project on these builds.
        builds: LooseBuilds,
        command: ExecCommand,
    },
    /// Add a folder or create a project from a template, or list the choices.
    Create(Box<CreateArgs>),
    /// Print a project's settings, or change them; `project: None` is the project of the
    /// current folder.
    Config {
        project: Option<String>,
        changes: ConfigChanges,
    },
    /// Delete a project from PenDevo (its code folder and databases stay).
    Delete { project: Option<String> },
    /// Share a running project on the internet (read only with `--yes`); `project: None` is
    /// the project of the current folder.
    Share {
        project: Option<String>,
        /// `--host`: a hostname on the connected Cloudflare account; `None` is a quick
        /// tunnel.
        hostname: Option<String>,
    },
    /// End a project's share; `project: None` is the project of the current folder.
    StopShare { project: Option<String> },
    /// A `pendevo db` command.
    Db(DbCommand),
    /// A `pendevo components` command.
    Components(ComponentsCommand),
    /// A `pendevo ext` command; `project: None` is the project of the current folder.
    Ext {
        project: Option<String>,
        action: ExtAction,
    },
    /// The command's version, and the running app's.
    Version,
    /// `pendevo update`: `check` asks GitHub for the newest release; `yes` installs it and
    /// restarts PenDevo; neither says what an update would stop (exit code 2).
    Update { check: bool, yes: bool },
    /// The help text: every command, or one command's when `topic` names it.
    Help { topic: Option<&'static str> },
}

impl Command {
    /// Returns the command's word, as typed and as it appears in `--json` output.
    pub fn word(&self) -> &'static str {
        match self {
            Command::List => "list",
            Command::Describe { .. } => "describe",
            Command::Control { action, .. } => action.word(),
            Command::Poweroff => "poweroff",
            Command::Launch { .. } => "launch",
            Command::Logs { .. } => "logs",
            Command::Exec { command, .. } => match command {
                ExecCommand::Tool { tool, .. } => tool.word(),
                ExecCommand::Program { .. } => "exec",
            },
            Command::Db(db) => db.word(),
            Command::Components(components) => components.word(),
            Command::Ext { action, .. } => action.word(),
            Command::Create(_) => "create",
            Command::Config { .. } => "config",
            Command::Delete { .. } => "delete",
            Command::Share { .. } => "share",
            Command::StopShare { .. } => "share --stop",
            Command::Version => "version",
            Command::Update { check: true, .. } => "update --check",
            Command::Update { .. } => "update",
            Command::Help { .. } => "help",
        }
    }
}

/// What `pendevo db` was asked to do. `instance: None` is the only database instance in the
/// Start with of the current folder's project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbCommand {
    /// The databases of one instance, or of every instance with databases.
    List { instance: Option<String> },
    /// Create a database, with a user when `user` is given.
    Create {
        database: String,
        instance: Option<String>,
        user: Option<String>,
        /// `None` with a user: PenDevo makes one.
        password: Option<String>,
        charset: Option<String>,
        collation: Option<String>,
        /// Write the connection lines into the project's `.env`.
        write_env: bool,
    },
    /// Back a database up, then drop it.
    Drop {
        database: String,
        instance: Option<String>,
    },
    /// Back a database up into PenDevo's backup folder.
    Backup {
        database: String,
        instance: Option<String>,
    },
    /// Import a dump into a database.
    Import {
        database: String,
        file: PathBuf,
        instance: Option<String>,
        backup_first: bool,
        drop_tables: bool,
        /// Skip the trial load of an import with `drop_tables`.
        quick: bool,
    },
    /// List the backups of an instance, or of one database; or delete one backup file.
    Backups {
        database: Option<String>,
        instance: Option<String>,
        /// The backup to delete (`--delete FILE --yes`): a file name or a path.
        delete: Option<String>,
    },
    /// Restore a backup into a database.
    Restore {
        database: String,
        /// `None` is `--latest`; otherwise a file name of `db backups` or a path.
        file: Option<String>,
        instance: Option<String>,
        /// Skip the trial load.
        quick: bool,
    },
    /// Back a database up and copy the backup to a file.
    Export {
        database: String,
        file: PathBuf,
        instance: Option<String>,
    },
}

impl DbCommand {
    /// Returns the command's words, as typed and as they appear in `--json` output.
    pub fn word(&self) -> &'static str {
        match self {
            DbCommand::List { .. } => "db list",
            DbCommand::Create { .. } => "db create",
            DbCommand::Drop { .. } => "db drop",
            DbCommand::Backup { .. } => "db backup",
            DbCommand::Import { .. } => "db import",
            DbCommand::Export { .. } => "db export",
            DbCommand::Backups { .. } => "db backups",
            DbCommand::Restore { .. } => "db restore",
        }
    }
}

/// What `pendevo components` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComponentsCommand {
    /// The installed builds and the versions to download, of one component or of all.
    List { kind: Option<ComponentKind> },
    /// Install a version, or the newest of a version line.
    Install {
        kind: ComponentKind,
        version: String,
    },
    /// Scan `<data>\bin` again.
    Rescan,
    /// Check for new versions of these components; empty checks every one.
    Refresh { kinds: Vec<ComponentKind> },
}

impl ComponentsCommand {
    /// Returns the command's words, as typed and as they appear in `--json` output.
    pub fn word(&self) -> &'static str {
        match self {
            ComponentsCommand::List { .. } => "components list",
            ComponentsCommand::Install { .. } => "components install",
            ComponentsCommand::Rescan => "components rescan",
            ComponentsCommand::Refresh { .. } => "components refresh",
        }
    }
}

/// What `pendevo ext` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtAction {
    /// The extensions of the project's PHP build, on or off.
    List,
    /// Turn an extension on (a PECL one PenDevo offers is downloaded first).
    Enable(String),
    /// Turn an extension off.
    Disable(String),
}

impl ExtAction {
    /// Returns the command's words, as typed and as they appear in `--json` output.
    pub fn word(&self) -> &'static str {
        match self {
            ExtAction::List => "ext list",
            ExtAction::Enable(_) => "ext enable",
            ExtAction::Disable(_) => "ext disable",
        }
    }
}

/// What `pendevo create` was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateArgs {
    /// `--list`: print the templates, builds and projects folder instead.
    pub list: bool,
    /// The choices; `folder` is as typed (read from the current folder), `current` is left
    /// for the command to fill in.
    pub request: CreateRequest,
}

/// A read command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub command: Command,
    /// One JSON document on stdout instead of text.
    pub json: bool,
    /// How long start, stop, restart and poweroff wait for the outcome.
    pub timeout_secs: u64,
}

/// A command line that cannot be read; the message says what is wrong and what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError {
    pub message: String,
    /// `--json` was seen, so the error is printed as JSON too.
    pub json: bool,
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// Reads the command line.
///
/// * `arguments` - the arguments after the program name.
///
/// Returns what the user asked for, or what is wrong with the command line.
pub fn parse(arguments: &[String]) -> Result<Invocation, UsageError> {
    if let Some(index) = command_word_index(arguments) {
        let word = arguments[index].to_lowercase();
        if word == "exec" || Tool::from_word(&word).is_some() {
            return parse_exec(arguments, index);
        }
        if word == "db" {
            return parse_db(arguments, index);
        }
        if matches!(word.as_str(), "components" | "component") {
            return parse_components(arguments, index);
        }
        if matches!(word.as_str(), "ext" | "extension" | "extensions") {
            return parse_ext(arguments, index);
        }
        if matches!(word.as_str(), "create" | "config" | "delete") {
            return parse_project_command(arguments, index);
        }
        if word == "share" {
            return parse_share(arguments, index);
        }
        if word == "update" {
            return parse_update(arguments, index);
        }
    }
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help` to see the commands."),
        json,
    };

    let mut words: Vec<&str> = Vec::new();
    let mut all = false;
    let mut help = false;
    let mut timeout: Option<u64> = None;
    let mut follow = false;
    let mut tail: Option<usize> = None;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        let timeout_text = if argument == "--timeout" {
            match arguments.get(index) {
                Some(value) => {
                    index += 1;
                    Some(value.as_str())
                }
                None => {
                    return Err(usage(
                        "--timeout needs a number of seconds, such as --timeout 60.".to_owned(),
                    ));
                }
            }
        } else {
            argument.strip_prefix("--timeout=")
        };
        let tail_text = if argument == "--tail" {
            match arguments.get(index) {
                Some(value) => {
                    index += 1;
                    Some(value.as_str())
                }
                None => {
                    return Err(usage(
                        "--tail needs a number of lines, such as --tail 50.".to_owned(),
                    ));
                }
            }
        } else {
            argument.strip_prefix("--tail=")
        };
        if let Some(text) = tail_text {
            match text.parse::<usize>() {
                Ok(lines) => tail = Some(lines),
                Err(_) => {
                    return Err(usage(format!(
                        "--tail needs a whole number of lines, not \"{text}\"."
                    )));
                }
            }
            continue;
        }
        if let Some(text) = timeout_text {
            match text.parse::<u64>() {
                Ok(seconds) if seconds > 0 => timeout = Some(seconds),
                _ => {
                    return Err(usage(format!(
                        "--timeout needs a whole number of seconds above 0, not \"{text}\"."
                    )));
                }
            }
            continue;
        }
        match argument {
            "--json" => {}
            "--all" => all = true,
            "-f" | "--follow" => follow = true,
            "-h" | "--help" | "/?" => help = true,
            _ if argument == "--project" || argument.starts_with("--project=") => {
                return Err(usage(
                    "--project works only with exec, php, composer, npm and node; other \
                     commands take the project name itself, such as `pendevo describe shop`."
                        .to_owned(),
                ));
            }
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument}.")));
            }
            _ => words.push(argument),
        }
    }

    let Some((first, rest)) = words.split_first() else {
        return Ok(Invocation {
            command: Command::Help { topic: None },
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    };
    // `pendevo help db create`: a db or components command's help takes two words.
    if first.eq_ignore_ascii_case("help")
        && let [group, sub] = rest
        && let Some(group) = crate::output::help_topic(group)
        && matches!(group, "db" | "components")
    {
        return match crate::output::help_topic(&format!("{group} {sub}")) {
            Some(topic) => Ok(Invocation {
                command: Command::Help { topic: Some(topic) },
                json,
                timeout_secs: DEFAULT_TIMEOUT_SECS,
            }),
            None => Err(usage(format!("There is no command \"{group} {sub}\"."))),
        };
    }
    let name = match rest {
        [] => None,
        [name] => Some((*name).to_owned()),
        [_, extra, ..] => {
            return Err(usage(format!(
                "`pendevo {first}` takes at most one name; \"{extra}\" is one too many."
            )));
        }
    };
    let no_name = |command: Command| match &name {
        Some(name) => Err(usage(format!(
            "`pendevo {first}` takes no name, but got \"{name}\"."
        ))),
        None => Ok(command),
    };
    let command = match first.to_lowercase().as_str() {
        "help" => match &name {
            Some(word) => match crate::output::help_topic(word) {
                Some(topic) => Command::Help { topic: Some(topic) },
                None => {
                    return Err(usage(format!("There is no command \"{word}\".")));
                }
            },
            None => Command::Help { topic: None },
        },
        _ if help => Command::Help {
            topic: crate::output::help_topic(first),
        },
        "list" | "ls" => no_name(Command::List)?,
        "describe" | "desc" => Command::Describe { project: name },
        "start" => control(Action::Start, name, all, json)?,
        "stop" => control(Action::Stop, name, all, json)?,
        "restart" => control(Action::Restart, name, all, json)?,
        "poweroff" => no_name(Command::Poweroff)?,
        "launch" => Command::Launch { project: name },
        "logs" | "log" => Command::Logs {
            name,
            follow,
            tail: tail.unwrap_or(DEFAULT_TAIL),
        },
        "version" => no_name(Command::Version)?,
        _ => return Err(usage(format!("Unknown command \"{first}\"."))),
    };
    if matches!(command, Command::Help { .. }) {
        return Ok(Invocation {
            command,
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    }
    let is_logs = matches!(command, Command::Logs { .. });
    if (follow || tail.is_some()) && !is_logs {
        return Err(usage(format!(
            "-f and --tail work only with logs, not with {first}."
        )));
    }
    let is_control = matches!(command, Command::Control { .. });
    if all && !is_control {
        return Err(usage(format!(
            "--all works only with start, stop and restart, not with {first}."
        )));
    }
    if timeout.is_some() && !is_control && command != Command::Poweroff {
        return Err(usage(format!(
            "--timeout works only with start, stop, restart and poweroff, not with {first}."
        )));
    }
    Ok(Invocation {
        command,
        json,
        timeout_secs: timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
    })
}

/// Returns where the command word is: the first argument that is not an option or the value
/// of one.
///
/// * `arguments` - the arguments after the program name.
fn command_word_index(arguments: &[String]) -> Option<usize> {
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        if takes_value(argument) {
            index += 2;
            continue;
        }
        if !argument.starts_with('-') && argument != "/?" {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Reads `exec` and the tool shortcuts. The options before the command word, and for `exec`
/// those between `exec` and `--` (or the first word), belong to the `pendevo` command;
/// everything after is the command to run, passed through untouched.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the exec command, help, or what is wrong with the command line.
fn parse_exec(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
    let word = arguments[word_index].to_lowercase();
    let tool = Tool::from_word(&word);
    // The pendevo command's own options: before the word, and after `exec` up to the command.
    let mut end = word_index;
    let mut command_start = word_index + 1;
    if tool.is_none() {
        let mut index = word_index + 1;
        while index < arguments.len() {
            let argument = arguments[index].as_str();
            if argument == "--" {
                command_start = index + 1;
                break;
            }
            if EXEC_VALUE_OPTIONS.contains(&argument) {
                index += 2;
                continue;
            }
            if !argument.starts_with('-') {
                command_start = index;
                break;
            }
            index += 1;
        }
        if index >= arguments.len() {
            command_start = arguments.len();
        }
        end = command_start;
    }
    let own: Vec<&String> = arguments[..end]
        .iter()
        .enumerate()
        .filter(|(index, argument)| *index != word_index && argument.as_str() != "--")
        .map(|(_, argument)| argument)
        .collect();
    let json = own.iter().any(|argument| argument.as_str() == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help` to see the commands."),
        json,
    };

    let mut project: Option<String> = None;
    let mut builds = LooseBuilds::default();
    let mut help = false;
    let mut index = 0;
    while index < own.len() {
        let argument = own[index].as_str();
        index += 1;
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if EXEC_VALUE_OPTIONS.contains(&name) => (name, Some(value)),
            _ => (argument, None),
        };
        if EXEC_VALUE_OPTIONS.contains(&name) {
            let value = match inline {
                Some(value) => Some(value),
                None => {
                    let next = own.get(index).map(|value| value.as_str());
                    if next.is_some() {
                        index += 1;
                    }
                    next
                }
            };
            let example = match name {
                "--project" => "a project name, such as --project shop",
                "--php" => "a PHP version, such as --php 8.3",
                "--node" => "a Node.js version, such as --node 22",
                _ => "a Bun version, such as --bun 1.3",
            };
            let Some(value) = value.filter(|value| !value.is_empty()) else {
                return Err(usage(format!("{name} needs {example}.")));
            };
            let slot = match name {
                "--project" => &mut project,
                "--php" => &mut builds.php,
                "--node" => &mut builds.node,
                _ => &mut builds.bun,
            };
            *slot = Some(value.to_owned());
            continue;
        }
        match argument {
            "--json" => {}
            "-h" | "--help" | "/?" => help = true,
            _ => {
                return Err(usage(format!(
                    "Unknown option {argument} for {word}. Options of the command to run go \
                     after it, such as `pendevo exec -- php -v`."
                )));
            }
        }
    }
    if help {
        return Ok(Invocation {
            command: Command::Help {
                topic: crate::output::help_topic(&word),
            },
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    }
    let rest: Vec<OsString> = arguments[command_start..]
        .iter()
        .map(OsString::from)
        .collect();
    let command = match tool {
        Some(tool) => ExecCommand::Tool {
            tool,
            arguments: rest,
        },
        None => {
            let Some((program, program_arguments)) = rest.split_first() else {
                return Err(usage(
                    "`pendevo exec` needs a command, such as `pendevo exec -- php artisan \
                     migrate`."
                        .to_owned(),
                ));
            };
            ExecCommand::Program {
                program: program.clone(),
                arguments: program_arguments.to_vec(),
            }
        }
    };
    if project.is_some() && !builds.is_empty() {
        return Err(usage(
            "--php, --node and --bun run the command outside a project, so they do not go with \
             --project. Leave out one or the other."
                .to_owned(),
        ));
    }
    Ok(Invocation {
        command: Command::Exec {
            project,
            builds,
            command,
        },
        json,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    })
}

/// The options of `pendevo db` read so far.
#[derive(Debug, Default)]
struct DbOptions {
    instance: Option<String>,
    user: Option<String>,
    password: Option<String>,
    charset: Option<String>,
    collation: Option<String>,
    yes: bool,
    no_backup: bool,
    drop_tables: bool,
    latest: bool,
    quick: bool,
    write_env: bool,
    delete: Option<String>,
    help: bool,
    timeout: Option<u64>,
}

/// Reads `pendevo db <command> ...`. Options may come before `db`, between `db` and the
/// command, or after it.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where `db` is.
///
/// Returns the db command, its help, or what is wrong with the command line.
fn parse_db(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String, topic: &str| UsageError {
        message: format!("{message} Run `pendevo help {topic}` to see its options."),
        json,
    };
    let mut options = DbOptions::default();
    let mut words: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (argument, None),
        };
        if DB_VALUE_OPTIONS.contains(&name) {
            let value = match inline {
                Some(value) => value.to_owned(),
                None => match arguments.get(index) {
                    Some(value) => {
                        index += 1;
                        value.clone()
                    }
                    None => {
                        return Err(usage(format!("{name} needs a value."), "db"));
                    }
                },
            };
            if value.is_empty() {
                return Err(usage(format!("{name} needs a value."), "db"));
            }
            match name {
                "--timeout" => match value.parse::<u64>() {
                    Ok(seconds) if seconds > 0 => options.timeout = Some(seconds),
                    _ => {
                        return Err(usage(
                            format!(
                                "--timeout needs a whole number of seconds above 0, not \
                                 \"{value}\"."
                            ),
                            "db",
                        ));
                    }
                },
                "--instance" => options.instance = Some(value),
                "--user" => options.user = Some(value),
                "--password" => options.password = Some(value),
                "--charset" => options.charset = Some(value),
                "--delete" => options.delete = Some(value),
                _ => options.collation = Some(value),
            }
            continue;
        }
        match argument {
            "--json" => {}
            "--yes" | "-y" => options.yes = true,
            "--no-backup" => options.no_backup = true,
            "--drop-tables" => options.drop_tables = true,
            "--latest" => options.latest = true,
            "--quick" => options.quick = true,
            "--write-env" => options.write_env = true,
            "-h" | "--help" | "/?" => options.help = true,
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument} for db."), "db"));
            }
            _ => words.push(argument),
        }
    }
    let help = |topic: Option<&'static str>| Invocation {
        command: Command::Help { topic },
        json,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    };
    let Some((sub, rest)) = words.split_first() else {
        return Ok(help(crate::output::help_topic("db")));
    };
    let Some(topic) = crate::output::help_topic(&format!("db {sub}")) else {
        return Err(usage(format!("There is no command \"db {sub}\"."), "db"));
    };
    if options.help {
        return Ok(help(Some(topic)));
    }
    let names = |count: usize, shape: &str| -> Result<Vec<String>, UsageError> {
        if rest.len() == count {
            return Ok(rest.iter().map(|word| (*word).to_owned()).collect());
        }
        let message = if rest.len() < count {
            format!("`pendevo {topic}` needs {shape}.")
        } else {
            format!(
                "`pendevo {topic}` takes {shape}; \"{}\" is one too many.",
                rest[count]
            )
        };
        Err(usage(message, topic))
    };
    let mut allowed: Vec<&str> = vec!["--instance", "--timeout"];
    let command = match topic {
        "db list" => {
            let instance = match rest {
                [] => options.instance.clone(),
                [name] if options.instance.is_none() => Some((*name).to_owned()),
                [_] => {
                    return Err(usage(
                        "Name the instance once: as a word or with --instance.".to_owned(),
                        topic,
                    ));
                }
                [_, extra, ..] => {
                    return Err(usage(
                        format!(
                            "`pendevo db list` takes one instance; \"{extra}\" is one too many."
                        ),
                        topic,
                    ));
                }
            };
            allowed.retain(|option| *option == "--instance");
            DbCommand::List { instance }
        }
        "db create" => {
            let name = names(1, "a database name")?;
            allowed.extend([
                "--user",
                "--password",
                "--charset",
                "--collation",
                "--write-env",
            ]);
            if options.password.is_some() && options.user.is_none() {
                return Err(usage(
                    "--password goes with --user: `pendevo db create shop --user shop \
                     --password SECRET`."
                        .to_owned(),
                    topic,
                ));
            }
            DbCommand::Create {
                database: name[0].clone(),
                instance: options.instance.clone(),
                user: options.user.clone(),
                password: options.password.clone(),
                charset: options.charset.clone(),
                collation: options.collation.clone(),
                write_env: options.write_env,
            }
        }
        "db drop" => {
            let name = names(1, "a database name")?;
            allowed.push("--yes");
            if !options.yes {
                return Err(usage(
                    format!(
                        "`pendevo db drop {}` deletes the database (PenDevo backs it up \
                         first). Add --yes to do it: `pendevo db drop {} --yes`.",
                        name[0], name[0]
                    ),
                    topic,
                ));
            }
            DbCommand::Drop {
                database: name[0].clone(),
                instance: options.instance.clone(),
            }
        }
        "db backup" => {
            let name = names(1, "a database name")?;
            DbCommand::Backup {
                database: name[0].clone(),
                instance: options.instance.clone(),
            }
        }
        "db import" => {
            let words = names(2, "a database name and a file")?;
            allowed.extend(["--no-backup", "--drop-tables"]);
            if options.drop_tables {
                allowed.extend(["--yes", "--quick"]);
                if !options.yes {
                    return Err(usage(
                        format!(
                            "`pendevo db import {0} {1} --drop-tables` deletes every table in \
                             {0} before the import. Add --yes to do it: `pendevo db import {0} \
                             {1} --drop-tables --yes`.",
                            words[0], words[1]
                        ),
                        topic,
                    ));
                }
            } else if options.quick {
                return Err(usage(
                    "--quick goes with --drop-tables: it skips the trial load of an import that \
                     empties the database first."
                        .to_owned(),
                    topic,
                ));
            }
            DbCommand::Import {
                database: words[0].clone(),
                file: PathBuf::from(&words[1]),
                instance: options.instance.clone(),
                backup_first: !options.no_backup,
                drop_tables: options.drop_tables,
                quick: options.quick,
            }
        }
        "db backups" => {
            let database = match rest {
                [] => None,
                [name] => Some((*name).to_owned()),
                [_, extra, ..] => {
                    return Err(usage(
                        format!(
                            "`pendevo db backups` takes one database; \"{extra}\" is one too many."
                        ),
                        topic,
                    ));
                }
            };
            allowed.push("--delete");
            if let Some(file) = &options.delete {
                allowed.push("--yes");
                if !options.yes {
                    return Err(usage(
                        format!(
                            "`pendevo db backups --delete {file}` deletes the backup file. Add \
                             --yes to do it: `pendevo db backups --delete {file} --yes`."
                        ),
                        topic,
                    ));
                }
            } else {
                allowed.retain(|option| *option != "--timeout");
            }
            DbCommand::Backups {
                database,
                instance: options.instance.clone(),
                delete: options.delete.clone(),
            }
        }
        "db restore" => {
            let (database, file) = match (rest, options.latest) {
                ([name], true) => ((*name).to_owned(), None),
                ([name, file], false) => ((*name).to_owned(), Some((*file).to_owned())),
                ([_, _], true) => {
                    return Err(usage(
                        "Give a backup file or --latest, not both.".to_owned(),
                        topic,
                    ));
                }
                ([_], false) => {
                    return Err(usage(
                        "Say which backup to restore: a file name of `pendevo db backups`, a \
                         path, or --latest."
                            .to_owned(),
                        topic,
                    ));
                }
                ([], _) => {
                    return Err(usage(
                        "`pendevo db restore` needs a database name and a backup (or --latest)."
                            .to_owned(),
                        topic,
                    ));
                }
                ([_, _, extra, ..], _) => {
                    return Err(usage(
                        format!(
                            "`pendevo db restore` takes a database and a backup; \"{extra}\" is \
                             one too many."
                        ),
                        topic,
                    ));
                }
            };
            allowed.extend(["--yes", "--quick", "--latest"]);
            if !options.yes {
                let which = file.as_deref().unwrap_or("--latest");
                return Err(usage(
                    format!(
                        "`pendevo db restore {database} {which}` replaces everything in \
                         {database} (PenDevo backs it up first). Add --yes to do it: \
                         `pendevo db restore {database} {which} --yes`."
                    ),
                    topic,
                ));
            }
            DbCommand::Restore {
                database,
                file,
                instance: options.instance.clone(),
                quick: options.quick,
            }
        }
        _ => {
            let words = names(2, "a database name and a file")?;
            DbCommand::Export {
                database: words[0].clone(),
                file: PathBuf::from(&words[1]),
                instance: options.instance.clone(),
            }
        }
    };
    let given = [
        ("--instance", options.instance.is_some()),
        ("--timeout", options.timeout.is_some()),
        ("--user", options.user.is_some()),
        ("--password", options.password.is_some()),
        ("--charset", options.charset.is_some()),
        ("--collation", options.collation.is_some()),
        ("--yes", options.yes),
        ("--no-backup", options.no_backup),
        ("--drop-tables", options.drop_tables),
        ("--latest", options.latest),
        ("--quick", options.quick),
        ("--write-env", options.write_env),
        ("--delete", options.delete.is_some()),
    ];
    for (option, is_given) in given {
        if is_given && !allowed.contains(&option) {
            return Err(usage(
                format!("{option} does not go with `pendevo {topic}`."),
                topic,
            ));
        }
    }
    Ok(Invocation {
        command: Command::Db(command),
        json,
        timeout_secs: options.timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
    })
}

/// How long `pendevo components refresh` and `rescan` wait when `--timeout` is not given, in
/// seconds.
pub const DEFAULT_REFRESH_TIMEOUT_SECS: u64 = 120;

/// Reads a component word, or says which words there are.
///
/// * `word` - what was typed.
fn component_kind(word: &str) -> Result<ComponentKind, String> {
    ComponentKind::from_word(word).ok_or_else(|| {
        let words: Vec<&str> = ComponentKind::ALL
            .iter()
            .map(|kind| kind.folder_name())
            .collect();
        format!(
            "There is no component \"{word}\". The components are {}.",
            words.join(", ")
        )
    })
}

/// Reads the options of `components` and `ext`: `--timeout`, `--project` (ext only),
/// `--json` and `--help`, before or after the command word, and the other words.
struct GroupOptions<'a> {
    words: Vec<&'a str>,
    timeout: Option<u64>,
    project: Option<String>,
    help: bool,
}

/// Reads the options of a command group such as `components` or `ext`.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the group word is.
/// * `group` - `components` or `ext`, for messages.
/// * `usage` - makes a usage error.
///
/// Returns the options and words, or what is wrong.
fn group_options<'a>(
    arguments: &'a [String],
    word_index: usize,
    group: &str,
    usage: &dyn Fn(String) -> UsageError,
) -> Result<GroupOptions<'a>, UsageError> {
    let mut options = GroupOptions {
        words: Vec::new(),
        timeout: None,
        project: None,
        help: false,
    };
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (argument, None),
        };
        if name == "--timeout" || (name == "--project" && group == "ext") {
            let value = match inline {
                Some(value) => value.to_owned(),
                None => match arguments.get(index) {
                    Some(value) => {
                        index += 1;
                        value.clone()
                    }
                    None => return Err(usage(format!("{name} needs a value."))),
                },
            };
            if name == "--project" {
                options.project = Some(value);
                continue;
            }
            match value.parse::<u64>() {
                Ok(seconds) if seconds > 0 => options.timeout = Some(seconds),
                _ => {
                    return Err(usage(format!(
                        "--timeout needs a whole number of seconds above 0, not \"{value}\"."
                    )));
                }
            }
            continue;
        }
        match argument {
            "--json" => {}
            "-h" | "--help" | "/?" => options.help = true,
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument} for {group}.")));
            }
            _ => options.words.push(argument),
        }
    }
    Ok(options)
}

/// Reads `pendevo components <command> ...`.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where `components` is.
///
/// Returns the command, its help, or what is wrong with the command line.
fn parse_components(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage_in = |message: String, topic: &str| UsageError {
        message: format!("{message} Run `pendevo help {topic}` to see its options."),
        json,
    };
    let group_usage = |message: String| usage_in(message, "components");
    let options = group_options(arguments, word_index, "components", &group_usage)?;
    let help = |topic: Option<&'static str>| Invocation {
        command: Command::Help { topic },
        json,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    };
    let Some((sub, rest)) = options.words.split_first() else {
        return Ok(help(crate::output::help_topic("components")));
    };
    let Some(topic) = crate::output::help_topic(&format!("components {sub}")) else {
        return Err(group_usage(format!(
            "There is no command \"components {sub}\"."
        )));
    };
    if options.help {
        return Ok(help(Some(topic)));
    }
    let usage = |message: String| usage_in(message, topic);
    let command = match topic {
        "components list" => {
            let kind = match rest {
                [] => None,
                [word] => Some(component_kind(word).map_err(usage)?),
                [_, extra, ..] => {
                    return Err(usage(format!(
                        "`pendevo components list` takes one component; \"{extra}\" is one \
                         too many."
                    )));
                }
            };
            if options.timeout.is_some() {
                return Err(usage(
                    "--timeout does not go with `pendevo components list`.".to_owned(),
                ));
            }
            ComponentsCommand::List { kind }
        }
        "components install" => match rest {
            [word, version] => ComponentsCommand::Install {
                kind: component_kind(word).map_err(usage)?,
                version: (*version).to_owned(),
            },
            [_, _, extra, ..] => {
                return Err(usage(format!(
                    "`pendevo components install` takes a component and a version; \"{extra}\" \
                     is one too many."
                )));
            }
            _ => {
                return Err(usage(
                    "`pendevo components install` needs a component and a version, such as \
                     `pendevo components install node 24`."
                        .to_owned(),
                ));
            }
        },
        "components rescan" => {
            if let Some(extra) = rest.first() {
                return Err(usage(format!(
                    "`pendevo components rescan` takes no name, but got \"{extra}\"."
                )));
            }
            ComponentsCommand::Rescan
        }
        _ => {
            let mut kinds = Vec::new();
            for word in rest {
                let kind = component_kind(word).map_err(usage)?;
                if !pendevo_core::catalog::refresh::REFRESHED_KINDS.contains(&kind) {
                    return Err(usage(format!(
                        "{} versions come from PenDevo's built-in list, not from an official \
                         source, so there is nothing to check; update PenDevo for newer ones. \
                         pendevo components refresh takes {}.",
                        kind.display_name(),
                        pendevo_core::command_pipe::components::refreshed_words()
                    )));
                }
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
            ComponentsCommand::Refresh { kinds }
        }
    };
    let default_timeout = match command {
        ComponentsCommand::Install { .. } => DEFAULT_CREATE_TIMEOUT_SECS,
        _ => DEFAULT_REFRESH_TIMEOUT_SECS,
    };
    Ok(Invocation {
        command: Command::Components(command),
        json,
        timeout_secs: options.timeout.unwrap_or(default_timeout),
    })
}

/// Reads `pendevo ext list|enable|disable [name]`.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where `ext` is.
///
/// Returns the command, its help, or what is wrong with the command line.
fn parse_ext(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help ext` to see its options."),
        json,
    };
    let options = group_options(arguments, word_index, "ext", &usage)?;
    if options.help {
        return Ok(Invocation {
            command: Command::Help { topic: Some("ext") },
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    }
    let action = match options.words.as_slice() {
        [] | ["list" | "ls"] => ExtAction::List,
        ["enable" | "on", name] => ExtAction::Enable((*name).to_owned()),
        ["disable" | "off", name] => ExtAction::Disable((*name).to_owned()),
        ["enable" | "on" | "disable" | "off"] => {
            return Err(usage(
                "Name the extension, such as `pendevo ext enable intl`.".to_owned(),
            ));
        }
        ["list" | "ls", extra, ..] => {
            return Err(usage(format!(
                "`pendevo ext list` takes no name, but got \"{extra}\"; give the project with \
                 --project."
            )));
        }
        [_, _, extra, ..] if matches!(options.words[0], "enable" | "on" | "disable" | "off") => {
            return Err(usage(format!(
                "`pendevo ext {}` takes one extension; \"{extra}\" is one too many.",
                options.words[0]
            )));
        }
        [other, ..] => {
            return Err(usage(format!(
                "There is no command \"ext {other}\"; it takes list, enable or disable."
            )));
        }
    };
    if options.timeout.is_some() && action == ExtAction::List {
        return Err(usage(
            "--timeout does not go with `pendevo ext list`.".to_owned(),
        ));
    }
    Ok(Invocation {
        command: Command::Ext {
            project: options.project,
            action,
        },
        json,
        timeout_secs: options.timeout.unwrap_or(DEFAULT_CREATE_TIMEOUT_SECS),
    })
}

/// Builds a start, stop or restart, which takes a name or `--all` but not both.
///
/// * `action` - start, stop or restart.
/// * `name` - the name given, if any.
/// * `all` - `--all` was given.
/// * `json` - `--json` was given.
///
/// Returns the command, or the usage error of a name together with `--all`.
fn control(
    action: Action,
    name: Option<String>,
    all: bool,
    json: bool,
) -> Result<Command, UsageError> {
    if all && let Some(name) = &name {
        return Err(UsageError {
            message: format!(
                "Give a name or --all, not both (got \"{name}\" and --all). Run `pendevo help` \
                 to see the commands."
            ),
            json,
        });
    }
    Ok(Command::Control { action, name, all })
}

/// Reads `pendevo update`, `pendevo update --check` and `pendevo update --yes`. Options may
/// come before or after the command word. Without `--check` or `--yes` nothing happens: the
/// command says what an update would stop (exit code 2).
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the command, its help, or what is wrong with the command line.
fn parse_update(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help update` to see its options."),
        json,
    };
    let mut check = false;
    let mut yes = false;
    let mut help = false;
    let mut timeout: Option<u64> = None;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (argument, None),
        };
        if name == "--timeout" {
            let value = match inline {
                Some(value) => value.to_owned(),
                None => match arguments.get(index) {
                    Some(value) => {
                        index += 1;
                        value.clone()
                    }
                    None => return Err(usage("--timeout needs a value.".to_owned())),
                },
            };
            match value.parse::<u64>() {
                Ok(seconds) if seconds > 0 => timeout = Some(seconds),
                _ => {
                    return Err(usage(format!(
                        "--timeout needs a whole number of seconds above 0, not \"{value}\"."
                    )));
                }
            }
            continue;
        }
        match argument {
            "--json" => {}
            "--yes" | "-y" => yes = true,
            "--check" => check = true,
            "-h" | "--help" | "/?" => help = true,
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument} for update.")));
            }
            _ => {
                return Err(usage(format!(
                    "`pendevo update` takes no name; \"{argument}\" is one too many."
                )));
            }
        }
    }
    if help {
        return Ok(Invocation {
            command: Command::Help {
                topic: Some("update"),
            },
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    }
    if check && yes {
        return Err(usage(
            "--check and --yes do not go together: --yes checks first when needed.".to_owned(),
        ));
    }
    Ok(Invocation {
        command: Command::Update { check, yes },
        json,
        timeout_secs: timeout.unwrap_or(DEFAULT_UPDATE_TIMEOUT_SECS),
    })
}

/// Reads `pendevo share` and `pendevo share --stop`. Options may come before or after the
/// command word. A share without `--yes` is refused (exit code 2): a shared project is open
/// to anyone with its URL, so an AI tool must not share one the user did not ask to share.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the command, its help, or what is wrong with the command line.
fn parse_share(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help share` to see its options."),
        json,
    };
    let mut words: Vec<&str> = Vec::new();
    let mut hostname: Option<String> = None;
    let mut timeout: Option<u64> = None;
    let mut yes = false;
    let mut stop = false;
    let mut help = false;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (argument, None),
        };
        if name == "--host" || name == "--timeout" {
            let value = match inline {
                Some(value) => value.to_owned(),
                None => match arguments.get(index) {
                    Some(value) => {
                        index += 1;
                        value.clone()
                    }
                    None => return Err(usage(format!("{name} needs a value."))),
                },
            };
            if name == "--host" {
                if value.trim().is_empty() {
                    return Err(usage(
                        "--host needs a hostname, such as --host shop.example.com.".to_owned(),
                    ));
                }
                hostname = Some(value.trim().to_owned());
            } else {
                match value.parse::<u64>() {
                    Ok(seconds) if seconds > 0 => timeout = Some(seconds),
                    _ => {
                        return Err(usage(format!(
                            "--timeout needs a whole number of seconds above 0, not \"{value}\"."
                        )));
                    }
                }
            }
            continue;
        }
        match argument {
            "--json" => {}
            "--yes" | "-y" => yes = true,
            "--stop" => stop = true,
            "-h" | "--help" | "/?" => help = true,
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument} for share.")));
            }
            _ => words.push(argument),
        }
    }
    if help {
        return Ok(Invocation {
            command: Command::Help {
                topic: Some("share"),
            },
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    }
    let project = match words.as_slice() {
        [] => None,
        [name] => Some((*name).to_owned()),
        [_, extra, ..] => {
            return Err(usage(format!(
                "`pendevo share` takes at most one project name; \"{extra}\" is one too many."
            )));
        }
    };
    let named = match &project {
        Some(name) => format!(" {name}"),
        None => String::new(),
    };
    let command = if stop {
        if hostname.is_some() {
            return Err(usage(
                "--host does not go with --stop: `pendevo share --stop` ends the share at any \
                 address."
                    .to_owned(),
            ));
        }
        Command::StopShare { project }
    } else {
        if !yes {
            let what = match &project {
                Some(name) => name.clone(),
                None => "the project of this folder".to_owned(),
            };
            let host = match &hostname {
                Some(host) => format!(" --host {host}"),
                None => String::new(),
            };
            return Err(usage(format!(
                "Nothing was shared. `pendevo share{named}{host}` would make {what} open to \
                 anyone on the internet who has the URL: its pages, forms and admin. Run it \
                 again with --yes only when the user asked to share it: \
                 `pendevo share{named}{host} --yes`."
            )));
        }
        Command::Share { project, hostname }
    };
    Ok(Invocation {
        command,
        json,
        timeout_secs: timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
    })
}

/// Reads `pendevo create`, `pendevo config` and `pendevo delete`. Options may come before or after the
/// command word.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the command, its help, or what is wrong with the command line.
fn parse_project_command(
    arguments: &[String],
    word_index: usize,
) -> Result<Invocation, UsageError> {
    let word: &'static str = match arguments[word_index].to_lowercase().as_str() {
        "create" => "create",
        "config" => "config",
        _ => "delete",
    };
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help {word}` to see its options."),
        json,
    };
    let mut values: Vec<(&'static str, String)> = Vec::new();
    let mut words: Vec<&str> = Vec::new();
    let mut yes = false;
    let mut dry_run = false;
    let mut write_env = false;
    let mut list = false;
    let mut help = false;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (argument, None),
        };
        if let Some(option) = PROJECT_VALUE_OPTIONS.iter().find(|option| **option == name) {
            let mut value = match inline {
                Some(value) => value.to_owned(),
                None => match arguments.get(index) {
                    Some(value) => {
                        index += 1;
                        value.clone()
                    }
                    None => return Err(usage(format!("{option} needs a value."))),
                },
            };
            // `--js bun 1.3`: the version may follow as its own word.
            if *option == "--js"
                && inline.is_none()
                && !value.contains('@')
                && let Some(next) = arguments.get(index)
                && next.starts_with(|character: char| character.is_ascii_digit())
            {
                value = format!("{value}@{next}");
                index += 1;
            }
            if values.iter().any(|(given, _)| given == option) {
                return Err(usage(format!("{option} is given twice.")));
            }
            values.push((option, value));
            continue;
        }
        match argument {
            "--json" => {}
            "--yes" | "-y" => yes = true,
            "--dry-run" => dry_run = true,
            "--write-env" => write_env = true,
            "--list" => list = true,
            "-h" | "--help" | "/?" => help = true,
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument} for {word}.")));
            }
            _ => words.push(argument),
        }
    }
    if help {
        return Ok(Invocation {
            command: Command::Help { topic: Some(word) },
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    }
    let allowed: &[&str] = match word {
        "create" => &PROJECT_VALUE_OPTIONS,
        "config" => &[
            "--timeout",
            "--php",
            "--node",
            "--bun",
            "--web-server",
            "--domain",
            "--port",
            "--start-with",
            "--start-on-open",
            "--command",
        ],
        _ => &["--timeout"],
    };
    for (option, _) in &values {
        if !allowed.contains(option) {
            return Err(usage(format!(
                "{option} does not go with `pendevo {word}`."
            )));
        }
    }
    let flag_owner = [
        ("--yes", yes, "delete"),
        ("--dry-run", dry_run, "create"),
        ("--write-env", write_env, "create"),
        ("--list", list, "create"),
    ];
    for (flag, given, owner) in flag_owner {
        if given && owner != word {
            return Err(usage(format!("{flag} does not go with `pendevo {word}`.")));
        }
    }
    let value = |option: &str| {
        values
            .iter()
            .find(|(given, _)| *given == option)
            .map(|(_, value)| value.clone())
    };
    let timeout = match value("--timeout") {
        Some(text) => match text.parse::<u64>() {
            Ok(seconds) if seconds > 0 => Some(seconds),
            _ => {
                return Err(usage(format!(
                    "--timeout needs a whole number of seconds above 0, not \"{text}\"."
                )));
            }
        },
        None => None,
    };
    let port = match value("--port") {
        Some(text) => match text.parse::<u16>() {
            Ok(port) if port > 0 => Some(port),
            _ => {
                return Err(usage(format!(
                    "--port needs a port from 1 to 65535, not \"{text}\"."
                )));
            }
        },
        None => None,
    };
    let start_with = value("--start-with").map(|text| {
        if text.trim().is_empty() || text.trim().eq_ignore_ascii_case("none") {
            Vec::new()
        } else {
            text.split(',')
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty())
                .collect()
        }
    });
    if let Some(typed) = value("--web-server") {
        pendevo_core::command_pipe::projects::parse_web_server(&typed).map_err(usage)?;
    }
    for option in ["--php", "--node", "--bun", "--domain", "--name", "--folder"] {
        if value(option).is_some_and(|text| text.trim().is_empty()) {
            return Err(usage(format!("{option} needs a value.")));
        }
    }
    let project = match words.as_slice() {
        [] => None,
        [name] if word != "create" => Some((*name).to_owned()),
        [name] => {
            return Err(usage(format!(
                "`pendevo create` takes no name word; give the name with --name {name}."
            )));
        }
        [_, extra, ..] => {
            return Err(usage(format!(
                "`pendevo {word}` takes at most one project; \"{extra}\" is one too many."
            )));
        }
    };
    let command = match word {
        "create" => {
            if list
                && (values.iter().any(|(option, _)| *option != "--timeout") || dry_run || write_env)
            {
                return Err(usage(
                    "--list prints the choices only; leave out the other options.".to_owned(),
                ));
            }
            let template = value("--template");
            if let Some(typed) = &template
                && pendevo_core::templates::choices::template_from_word(typed).is_none()
            {
                let words: Vec<&str> = pendevo_core::templates::choices::TEMPLATES
                    .iter()
                    .map(|template| pendevo_core::templates::choices::template_word(*template))
                    .collect();
                return Err(usage(format!(
                    "There is no template \"{typed}\". The templates are {}.",
                    words.join(", ")
                )));
            }
            let js = match value("--js") {
                Some(typed) => {
                    let (engine, version) = match typed.split_once('@') {
                        Some((engine, version)) => (engine.to_owned(), Some(version.to_owned())),
                        None => (typed.clone(), None),
                    };
                    let engine = engine.trim().to_lowercase();
                    if engine != "node" && engine != "bun" {
                        return Err(usage(format!(
                            "--js takes node or bun, with a version if you like: --js bun 1.3, \
                             not \"{typed}\"."
                        )));
                    }
                    Some(JsChoice {
                        engine,
                        version: version.filter(|version| !version.trim().is_empty()),
                    })
                }
                None => None,
            };
            if let Some(vite) = value("--vite")
                && !matches!(vite.to_lowercase().as_str(), "react" | "vue")
            {
                return Err(usage(format!("--vite takes react or vue, not \"{vite}\".")));
            }
            Command::Create(Box::new(CreateArgs {
                list,
                request: CreateRequest {
                    current: None,
                    folder: value("--folder").map(PathBuf::from),
                    template,
                    name: value("--name"),
                    php: value("--php"),
                    web_server: value("--web-server"),
                    node: value("--node"),
                    js,
                    bun: value("--bun"),
                    domain: value("--domain"),
                    port,
                    start_with,
                    command: value("--command"),
                    web_root: value("--web-root"),
                    vite: value("--vite"),
                    dry_run,
                    write_env,
                    timeout_secs: timeout.unwrap_or(DEFAULT_CREATE_TIMEOUT_SECS),
                },
            }))
        }
        "config" => {
            let start_on_open = match value("--start-on-open") {
                Some(text) => match text.to_lowercase().as_str() {
                    "on" | "true" | "yes" | "1" => Some(true),
                    "off" | "false" | "no" | "0" => Some(false),
                    _ => {
                        return Err(usage(format!(
                            "--start-on-open takes on or off, not \"{text}\"."
                        )));
                    }
                },
                None => None,
            };
            Command::Config {
                project,
                changes: ConfigChanges {
                    php: value("--php"),
                    node: value("--node"),
                    bun: value("--bun"),
                    web_server: value("--web-server"),
                    domain: value("--domain"),
                    port,
                    start_with,
                    start_on_open,
                    command: value("--command"),
                },
            }
        }
        _ => {
            if !yes {
                let shown = project.unwrap_or_default();
                let named = if shown.is_empty() {
                    String::new()
                } else {
                    format!(" {shown}")
                };
                return Err(usage(format!(
                    "`pendevo delete{named}` removes the project from PenDevo: its settings, \
                     generated config, logs and proxy route (its code folder and databases are \
                     kept). Add --yes to do it: `pendevo delete{named} --yes`."
                )));
            }
            Command::Delete { project }
        }
    };
    let default_timeout = if word == "delete" {
        DEFAULT_TIMEOUT_SECS
    } else {
        DEFAULT_CREATE_TIMEOUT_SECS
    };
    Ok(Invocation {
        command,
        json,
        timeout_secs: timeout.unwrap_or(default_timeout),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Invocation, UsageError> {
        let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse(&arguments)
    }

    #[test]
    fn update_reads_check_yes_and_a_timeout() {
        assert_eq!(
            read("update").unwrap().command,
            Command::Update {
                check: false,
                yes: false
            }
        );
        let check = read("--json update --check").unwrap();
        assert_eq!(
            check.command,
            Command::Update {
                check: true,
                yes: false
            }
        );
        assert!(check.json);
        assert_eq!(check.command.word(), "update --check");
        let install = read("update -y --timeout 900").unwrap();
        assert_eq!(
            install.command,
            Command::Update {
                check: false,
                yes: true
            }
        );
        assert_eq!(install.timeout_secs, 900);
        assert_eq!(
            read("update").unwrap().timeout_secs,
            DEFAULT_UPDATE_TIMEOUT_SECS
        );
        assert_eq!(
            read("update --help").unwrap().command,
            Command::Help {
                topic: Some("update")
            }
        );
        for (line, expected) in [
            ("update --check --yes", "do not go together"),
            ("update 0.3.0", "takes no name"),
            ("update --force", "Unknown option --force"),
            ("update --timeout 0", "above 0"),
        ] {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
        }
    }

    #[test]
    fn share_needs_yes_and_stop_does_not() {
        assert_eq!(
            read("share shop --yes").unwrap().command,
            Command::Share {
                project: Some("shop".to_owned()),
                hostname: None
            }
        );
        let named = read("--json share --host shop.example.com -y --timeout 30").unwrap();
        assert_eq!(
            named.command,
            Command::Share {
                project: None,
                hostname: Some("shop.example.com".to_owned())
            }
        );
        assert!(named.json);
        assert_eq!(named.timeout_secs, 30);
        assert_eq!(named.command.word(), "share");
        assert_eq!(
            read("share --stop").unwrap().command,
            Command::StopShare { project: None }
        );
        let stop = read("share --stop shop --json").unwrap();
        assert_eq!(
            stop.command,
            Command::StopShare {
                project: Some("shop".to_owned())
            }
        );
        assert_eq!(stop.command.word(), "share --stop");
        assert_eq!(
            read("share --help").unwrap().command,
            Command::Help {
                topic: Some("share")
            }
        );
        assert_eq!(
            read("help share").unwrap().command,
            Command::Help {
                topic: Some("share")
            }
        );

        let refused = read("share shop --json").unwrap_err();
        assert!(refused.json);
        for part in [
            "Nothing was shared",
            "open to anyone on the internet who has the URL",
            "only when the user asked to share it",
            "`pendevo share shop --yes`",
        ] {
            assert!(
                refused.message.contains(part),
                "{part}: {}",
                refused.message
            );
        }
        let named = read("share --host a.example.com").unwrap_err();
        assert!(
            named
                .message
                .contains("`pendevo share --host a.example.com --yes`"),
            "{}",
            named.message
        );
        for (line, part) in [
            (
                "share --stop --host a.example.com",
                "--host does not go with --stop",
            ),
            ("share shop blog --yes", "\"blog\" is one too many"),
            ("share --yes --host", "--host needs a value"),
            ("share --yes --public", "Unknown option --public"),
            ("share --yes --timeout 0", "above 0"),
        ] {
            let error = read(line).unwrap_err();
            assert!(error.message.contains(part), "{line}: {}", error.message);
        }
    }

    #[test]
    fn components_commands_are_read() {
        use pendevo_core::catalog::ComponentKind;
        let command = |line: &str| read(line).unwrap().command;
        assert_eq!(
            command("components list"),
            Command::Components(ComponentsCommand::List { kind: None })
        );
        assert_eq!(
            command("components list Node.js --json"),
            Command::Components(ComponentsCommand::List {
                kind: Some(ComponentKind::Node)
            })
        );
        assert_eq!(
            command("components install php 8.4"),
            Command::Components(ComponentsCommand::Install {
                kind: ComponentKind::Php,
                version: "8.4".to_owned()
            })
        );
        assert_eq!(
            command("--json components rescan"),
            Command::Components(ComponentsCommand::Rescan)
        );
        assert_eq!(
            command("components refresh node php node"),
            Command::Components(ComponentsCommand::Refresh {
                kinds: vec![ComponentKind::Node, ComponentKind::Php]
            })
        );
        let refresh = read("components refresh --timeout 30").unwrap();
        assert_eq!(refresh.timeout_secs, 30);
        assert_eq!(
            read("components refresh").unwrap().timeout_secs,
            DEFAULT_REFRESH_TIMEOUT_SECS
        );
        let help = |topic: &'static str| Command::Help { topic: Some(topic) };
        assert_eq!(command("components"), help("components"));
        assert_eq!(
            command("components install --help"),
            help("components install")
        );
        assert_eq!(
            command("help components refresh"),
            help("components refresh")
        );
    }

    #[test]
    fn a_wrong_components_command_says_what_is_wrong() {
        let cases = [
            ("components dance", "no command \"components dance\""),
            ("components list caddy", "no component \"caddy\""),
            ("components install php", "needs a component and a version"),
            ("components install php 8.4 8.3", "\"8.3\" is one too many"),
            ("components refresh nginx", "built-in list"),
            ("components rescan php", "takes no name"),
            ("components list --timeout 5", "does not go with"),
            ("components list --force", "Unknown option --force"),
        ];
        for (line, expected) in cases {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
        }
    }

    #[test]
    fn ext_commands_are_read() {
        let command = |line: &str| read(line).unwrap().command;
        assert_eq!(
            command("ext"),
            Command::Ext {
                project: None,
                action: ExtAction::List
            }
        );
        assert_eq!(
            command("ext enable intl --project shop"),
            Command::Ext {
                project: Some("shop".to_owned()),
                action: ExtAction::Enable("intl".to_owned())
            }
        );
        assert_eq!(
            command("ext disable xdebug"),
            Command::Ext {
                project: None,
                action: ExtAction::Disable("xdebug".to_owned())
            }
        );
        assert_eq!(command("ext --help"), Command::Help { topic: Some("ext") });
        for (line, expected) in [
            ("ext enable", "Name the extension"),
            ("ext enable intl gd", "\"gd\" is one too many"),
            ("ext turn intl", "no command \"ext turn\""),
            ("ext list --timeout 5", "does not go with"),
        ] {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
        }
    }

    #[test]
    fn no_command_is_help() {
        let general = Command::Help { topic: None };
        assert_eq!(read("").unwrap().command, general);
        assert_eq!(read("--json").unwrap().command, general);
        assert!(read("--json").unwrap().json);
        assert_eq!(read("help").unwrap().command, general);
    }

    #[test]
    fn help_takes_a_command_before_or_after() {
        let topic = |word: &'static str| Command::Help { topic: Some(word) };
        assert_eq!(read("start --help").unwrap().command, topic("start"));
        assert_eq!(read("help start").unwrap().command, topic("start"));
        assert_eq!(read("help LS").unwrap().command, topic("list"));
        assert_eq!(read("logs -h").unwrap().command, topic("logs"));
        assert_eq!(read("help composer").unwrap().command, topic("composer"));
        assert_eq!(read("help ai").unwrap().command, topic("ai"));
        // Help of the pendevo command itself, not the tool's: before the tool word only.
        assert_eq!(read("--help php").unwrap().command, topic("php"));
        let error = read("help dance").unwrap_err();
        assert!(
            error.message.contains("no command \"dance\""),
            "{}",
            error.message
        );
        assert!(error.message.contains("pendevo help"), "{}", error.message);
    }

    #[test]
    fn names_flags_and_timeouts_are_read_in_any_order() {
        let invocation = read("start shop --json --timeout 30").unwrap();
        assert_eq!(
            invocation.command,
            Command::Control {
                action: Action::Start,
                name: Some("shop".to_owned()),
                all: false
            }
        );
        assert!(invocation.json);
        assert_eq!(invocation.timeout_secs, 30);

        let invocation = read("--timeout=5 stop --all").unwrap();
        assert_eq!(
            invocation.command,
            Command::Control {
                action: Action::Stop,
                name: None,
                all: true
            }
        );
        assert_eq!(invocation.timeout_secs, 5);
        assert!(!invocation.json);

        assert_eq!(read("restart").unwrap().timeout_secs, DEFAULT_TIMEOUT_SECS);
        assert_eq!(
            read("describe").unwrap().command,
            Command::Describe { project: None }
        );
        assert_eq!(
            read("LAUNCH blog").unwrap().command,
            Command::Launch {
                project: Some("blog".to_owned())
            }
        );
        assert_eq!(read("poweroff --timeout 10").unwrap().timeout_secs, 10);
    }

    #[test]
    fn a_wrong_command_line_says_what_is_wrong() {
        let cases = [
            ("dance", "Unknown command \"dance\""),
            ("start --force", "Unknown option --force"),
            ("start shop blog", "\"blog\" is one too many"),
            ("start shop --all", "not both"),
            ("list shop", "takes no name"),
            ("list --all", "--all works only with"),
            ("describe --timeout 5", "--timeout works only with"),
            ("start --timeout", "needs a number of seconds"),
            ("start --timeout soon", "not \"soon\""),
            ("start --timeout 0", "above 0"),
        ];
        for (line, expected) in cases {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
            assert!(
                error.message.contains("pendevo help"),
                "{line}: {}",
                error.message
            );
        }
        assert!(read("dance --json").unwrap_err().json);
    }

    fn strings(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn arguments_after_a_tool_pass_through_untouched() {
        let invocation = read("php -v --json --help --project x").unwrap();
        assert_eq!(
            invocation.command,
            Command::Exec {
                project: None,
                builds: LooseBuilds::default(),
                command: ExecCommand::Tool {
                    tool: Tool::Php,
                    arguments: strings(&["-v", "--json", "--help", "--project", "x"]),
                },
            }
        );
        assert!(
            !invocation.json,
            "--json after the tool belongs to the tool"
        );
        assert_eq!(invocation.command.word(), "php");

        let invocation = read("--json --project shop Composer install -- --no-dev").unwrap();
        assert!(invocation.json);
        assert_eq!(
            invocation.command,
            Command::Exec {
                project: Some("shop".to_owned()),
                builds: LooseBuilds::default(),
                command: ExecCommand::Tool {
                    tool: Tool::Composer,
                    arguments: strings(&["install", "--", "--no-dev"]),
                },
            }
        );
        assert_eq!(
            read("--project=blog npm").unwrap().command,
            Command::Exec {
                project: Some("blog".to_owned()),
                builds: LooseBuilds::default(),
                command: ExecCommand::Tool {
                    tool: Tool::Npm,
                    arguments: Vec::new(),
                },
            }
        );
    }

    #[test]
    fn exec_takes_its_own_options_up_to_the_command() {
        let program = |words: &[&str]| ExecCommand::Program {
            program: OsString::from(words[0]),
            arguments: strings(&words[1..]),
        };
        assert_eq!(
            read("exec -- php artisan migrate --force").unwrap().command,
            Command::Exec {
                project: None,
                builds: LooseBuilds::default(),
                command: program(&["php", "artisan", "migrate", "--force"]),
            }
        );
        let invocation = read("exec --project shop --json git status -- -s").unwrap();
        assert!(invocation.json);
        assert_eq!(
            invocation.command,
            Command::Exec {
                project: Some("shop".to_owned()),
                builds: LooseBuilds::default(),
                command: program(&["git", "status", "--", "-s"]),
            }
        );
        assert_eq!(invocation.command.word(), "exec");
        // `--` before a command that starts with a dash.
        assert_eq!(
            read("exec -- -weird").unwrap().command,
            Command::Exec {
                project: None,
                builds: LooseBuilds::default(),
                command: program(&["-weird"]),
            }
        );
        assert_eq!(
            read("exec --help").unwrap().command,
            Command::Help {
                topic: Some("exec")
            }
        );
    }

    #[test]
    fn logs_read_follow_and_tail() {
        assert_eq!(
            read("logs").unwrap().command,
            Command::Logs {
                name: None,
                follow: false,
                tail: DEFAULT_TAIL,
            }
        );
        assert_eq!(
            read("logs -f --tail 20 mysql-8.4").unwrap().command,
            Command::Logs {
                name: Some("mysql-8.4".to_owned()),
                follow: true,
                tail: 20,
            }
        );
        assert_eq!(
            read("logs proxy --follow --tail=0").unwrap().command,
            Command::Logs {
                name: Some("proxy".to_owned()),
                follow: true,
                tail: 0,
            }
        );
    }

    #[test]
    fn a_wrong_exec_or_logs_line_says_what_is_wrong() {
        let cases = [
            ("exec", "needs a command"),
            ("exec --project", "needs a project name"),
            ("exec --force -- php -v", "Unknown option --force for exec"),
            ("--timeout 5 php -v", "Unknown option --timeout for php"),
            ("describe --project shop", "--project works only with exec"),
            ("list -f", "-f and --tail work only with logs"),
            ("start --tail 5", "-f and --tail work only with logs"),
            ("logs --tail", "needs a number of lines"),
            ("logs --tail many", "not \"many\""),
        ];
        for (line, expected) in cases {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
        }
        assert!(read("--json exec").unwrap_err().json);
    }

    #[test]
    fn db_commands_read_their_names_files_and_options() {
        assert_eq!(
            read("db list").unwrap().command,
            Command::Db(DbCommand::List { instance: None })
        );
        assert_eq!(
            read("db ls mysql-8.4 --json").unwrap().command,
            Command::Db(DbCommand::List {
                instance: Some("mysql-8.4".to_owned())
            })
        );
        let invocation =
            read("db create shop --user shop --password=s3cret --instance mariadb-11 --timeout 30")
                .unwrap();
        assert_eq!(
            invocation.command,
            Command::Db(DbCommand::Create {
                database: "shop".to_owned(),
                instance: Some("mariadb-11".to_owned()),
                user: Some("shop".to_owned()),
                password: Some("s3cret".to_owned()),
                charset: None,
                collation: None,
                write_env: false,
            })
        );
        assert_eq!(invocation.timeout_secs, 30);
        assert_eq!(invocation.command.word(), "db create");
        assert_eq!(
            read("--json db create blog --charset latin1 --collation latin1_bin")
                .unwrap()
                .command,
            Command::Db(DbCommand::Create {
                database: "blog".to_owned(),
                instance: None,
                user: None,
                password: None,
                charset: Some("latin1".to_owned()),
                collation: Some("latin1_bin".to_owned()),
                write_env: false,
            })
        );
        let Command::Db(DbCommand::Create { write_env, .. }) =
            read("db create shop --write-env").unwrap().command
        else {
            panic!("not db create");
        };
        assert!(write_env);
        assert!(
            read("db drop shop --yes --write-env")
                .unwrap_err()
                .message
                .contains("--write-env does not go with")
        );
        assert_eq!(
            read("db drop shop --yes").unwrap().command,
            Command::Db(DbCommand::Drop {
                database: "shop".to_owned(),
                instance: None
            })
        );
        assert_eq!(
            read("db import shop dumps\\shop.sql.gz --no-backup --drop-tables --yes --quick")
                .unwrap()
                .command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("dumps\\shop.sql.gz"),
                instance: None,
                backup_first: false,
                drop_tables: true,
                quick: true,
            })
        );
        assert_eq!(
            read("db import shop shop.sql").unwrap().command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("shop.sql"),
                instance: None,
                backup_first: true,
                drop_tables: false,
                quick: false,
            })
        );
        assert_eq!(
            read("db backups shop --instance mysql-8.4 --json")
                .unwrap()
                .command,
            Command::Db(DbCommand::Backups {
                database: Some("shop".to_owned()),
                instance: Some("mysql-8.4".to_owned()),
                delete: None,
            })
        );
        assert_eq!(
            read("db backups --delete shop-2026-12-05-0930-manual.sql.gz --yes")
                .unwrap()
                .command,
            Command::Db(DbCommand::Backups {
                database: None,
                instance: None,
                delete: Some("shop-2026-12-05-0930-manual.sql.gz".to_owned()),
            })
        );
        assert_eq!(
            read("db restore shop --latest --yes --quick")
                .unwrap()
                .command,
            Command::Db(DbCommand::Restore {
                database: "shop".to_owned(),
                file: None,
                instance: None,
                quick: true,
            })
        );
        let invocation = read("db restore shop D:\\dumps\\shop.sql.gz -y --timeout 600").unwrap();
        assert_eq!(
            invocation.command,
            Command::Db(DbCommand::Restore {
                database: "shop".to_owned(),
                file: Some("D:\\dumps\\shop.sql.gz".to_owned()),
                instance: None,
                quick: false,
            })
        );
        assert_eq!(invocation.timeout_secs, 600);
        assert_eq!(
            read("db export shop D:\\shop.sql.gz -y --instance pg")
                .unwrap_err()
                .message,
            "--yes does not go with `pendevo db export`. Run `pendevo help db export` to see \
             its options."
        );
        assert_eq!(read("db backup shop").unwrap().command.word(), "db backup");
    }

    #[test]
    fn db_help_takes_the_db_command() {
        let topic = |word: &'static str| Command::Help { topic: Some(word) };
        assert_eq!(read("db").unwrap().command, topic("db"));
        assert_eq!(read("db --help").unwrap().command, topic("db"));
        assert_eq!(
            read("db create --help").unwrap().command,
            topic("db create")
        );
        assert_eq!(read("help db import").unwrap().command, topic("db import"));
        assert_eq!(read("help db").unwrap().command, topic("db"));
        assert!(
            read("help db dance")
                .unwrap_err()
                .message
                .contains("no command \"db dance\"")
        );
    }

    #[test]
    fn a_wrong_db_line_says_what_is_wrong() {
        let cases = [
            ("db dance", "There is no command \"db dance\""),
            ("db create", "needs a database name"),
            ("db create a b", "\"b\" is one too many"),
            ("db import shop", "needs a database name and a file"),
            (
                "db drop shop",
                "Add --yes to do it: `pendevo db drop shop --yes`",
            ),
            (
                "db restore shop --latest",
                "Add --yes to do it: `pendevo db restore shop --latest --yes`",
            ),
            ("db restore shop --yes", "Say which backup to restore"),
            ("db restore shop a.sql.gz --latest --yes", "not both"),
            (
                "db import shop a.sql --drop-tables",
                "Add --yes to do it: `pendevo db import shop a.sql --drop-tables --yes`",
            ),
            (
                "db import shop a.sql --quick",
                "--quick goes with --drop-tables",
            ),
            (
                "db backups --delete a.sql.gz",
                "Add --yes to do it: `pendevo db backups --delete a.sql.gz --yes`",
            ),
            (
                "db backups shop --yes",
                "--yes does not go with `pendevo db backups`",
            ),
            ("db backups a b", "\"b\" is one too many"),
            ("db create shop --password x", "--password goes with --user"),
            (
                "db backup shop --user x",
                "--user does not go with `pendevo db backup`",
            ),
            (
                "db list --timeout 5",
                "--timeout does not go with `pendevo db list`",
            ),
            ("db list a --instance b", "Name the instance once"),
            ("db create shop --instance", "--instance needs a value"),
            ("db backup shop --force", "Unknown option --force for db"),
            ("db backup shop --timeout 0", "above 0"),
        ];
        for (line, expected) in cases {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
            assert!(
                error.message.contains("pendevo help"),
                "{line}: {}",
                error.message
            );
        }
        assert!(read("db drop shop --json").unwrap_err().json);
    }

    #[test]
    fn create_reads_the_new_project_choices() {
        let Command::Create(create) = read(
            "create --template laravel --name shop --php 8.3 --web-server nginx@1.28 \
             --start-with mariadb,redis --port 8085 --dry-run",
        )
        .unwrap()
        .command
        else {
            panic!("not create");
        };
        let request = &create.request;
        assert!(!create.list);
        assert_eq!(request.template.as_deref(), Some("laravel"));
        assert_eq!(request.name.as_deref(), Some("shop"));
        assert_eq!(request.php.as_deref(), Some("8.3"));
        assert_eq!(request.web_server.as_deref(), Some("nginx@1.28"));
        assert_eq!(
            request.start_with,
            Some(vec!["mariadb".to_owned(), "redis".to_owned()])
        );
        assert_eq!(request.port, Some(8085));
        assert!(request.dry_run);
        assert_eq!(request.timeout_secs, DEFAULT_CREATE_TIMEOUT_SECS);

        // --js with the version as its own word, or after @; --start-with none.
        for line in [
            "create --js bun 1.3 --start-with none",
            "create --js=bun@1.3 --start-with=none",
        ] {
            let Command::Create(create) = read(line).unwrap().command else {
                panic!("not create");
            };
            assert_eq!(
                create.request.js,
                Some(JsChoice {
                    engine: "bun".to_owned(),
                    version: Some("1.3".to_owned()),
                }),
                "{line}"
            );
            assert_eq!(create.request.start_with, Some(Vec::new()), "{line}");
        }
        let Command::Create(create) = read("create --list --json").unwrap().command else {
            panic!("not create");
        };
        assert!(create.list);
        let Command::Create(create) = read("--folder site create").unwrap().command else {
            panic!("not create");
        };
        assert_eq!(create.request.folder, Some(PathBuf::from("site")));
        assert_eq!(
            read("create --help").unwrap().command,
            Command::Help {
                topic: Some("create")
            }
        );
    }

    #[test]
    fn config_and_delete_read_a_project_and_changes() {
        assert_eq!(
            read("config").unwrap().command,
            Command::Config {
                project: None,
                changes: ConfigChanges::default(),
            }
        );
        let Command::Config { project, changes } =
            read("config shop --php 8.4 --start-on-open off --node none --timeout 60")
                .unwrap()
                .command
        else {
            panic!("not config");
        };
        assert_eq!(project.as_deref(), Some("shop"));
        assert_eq!(changes.php.as_deref(), Some("8.4"));
        assert_eq!(changes.node.as_deref(), Some("none"));
        assert_eq!(changes.start_on_open, Some(false));
        assert_eq!(
            read("config shop --php 8.4 --timeout 60")
                .unwrap()
                .timeout_secs,
            60
        );
        assert_eq!(
            read("delete shop --yes").unwrap().command,
            Command::Delete {
                project: Some("shop".to_owned())
            }
        );
        assert_eq!(
            read("delete -y").unwrap().command,
            Command::Delete { project: None }
        );
    }

    #[test]
    fn tools_read_loose_builds_and_new_shortcuts() {
        let Command::Exec {
            project,
            builds,
            command,
        } = read("--php 8.3 --node=22 npx -y cowsay hi")
            .unwrap()
            .command
        else {
            panic!("not exec");
        };
        assert_eq!(project, None);
        assert_eq!(builds.php.as_deref(), Some("8.3"));
        assert_eq!(builds.node.as_deref(), Some("22"));
        assert_eq!(
            command,
            ExecCommand::Tool {
                tool: Tool::Npx,
                arguments: strings(&["-y", "cowsay", "hi"]),
            }
        );
        let Command::Exec {
            builds, command, ..
        } = read("exec --bun 1.3 -- bunx --version").unwrap().command
        else {
            panic!("not exec");
        };
        assert_eq!(builds.bun.as_deref(), Some("1.3"));
        assert_eq!(
            command,
            ExecCommand::Program {
                program: "bunx".into(),
                arguments: strings(&["--version"]),
            }
        );
        let Command::Exec { command, .. } = read("bun run dev").unwrap().command else {
            panic!("not exec");
        };
        assert_eq!(
            command,
            ExecCommand::Tool {
                tool: Tool::Bun,
                arguments: strings(&["run", "dev"]),
            }
        );
    }

    #[test]
    fn a_wrong_create_config_or_delete_line_says_what_is_wrong() {
        let cases = [
            (
                "delete shop",
                "Add --yes to do it: `pendevo delete shop --yes`",
            ),
            (
                "create --template drupal",
                "There is no template \"drupal\"",
            ),
            ("create --js deno", "--js takes node or bun"),
            ("create --vite svelte", "--vite takes react or vue"),
            ("create shop", "give the name with --name shop"),
            ("create --list --php 8.3", "--list prints the choices only"),
            ("create --yes", "--yes does not go with `pendevo create`"),
            (
                "config --template laravel",
                "--template does not go with `pendevo config`",
            ),
            (
                "config --dry-run",
                "--dry-run does not go with `pendevo config`",
            ),
            (
                "config --start-on-open maybe",
                "--start-on-open takes on or off",
            ),
            ("config --port 0", "--port needs a port from 1 to 65535"),
            ("config --web-server iis", "iis"),
            ("config a b", "\"b\" is one too many"),
            ("config --php", "--php needs a value"),
            ("config --php 8.3 --php 8.4", "--php is given twice"),
            (
                "delete --php 8.3 --yes",
                "--php does not go with `pendevo delete`",
            ),
            ("create --force", "Unknown option --force for create"),
        ];
        for (line, expected) in cases {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
            assert!(
                error.message.contains("pendevo help"),
                "{line}: {}",
                error.message
            );
        }
        let error = read("--project shop --php 8.3 php -v").unwrap_err();
        assert!(
            error.message.contains("do not go with"),
            "{}",
            error.message
        );
    }
}
