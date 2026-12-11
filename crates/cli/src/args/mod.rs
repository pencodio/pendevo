//! Reading the command line of the `pendevo` command (roadmap 22.2, 22.3).
//!
//! `exec` and the tool shortcuts (`php`, `composer`, `npm`, `node`) pass the rest of the
//! line through untouched: `pendevo php -v` gives `-v` to PHP. Options of the `pendevo`
//! command itself go before the command word (`pendevo --project shop php -v`), and for
//! `exec` also between `exec` and `--`.

mod components;
mod db;
mod exec;
#[cfg(test)]
mod help_match;
mod project;
mod share;
#[cfg(test)]
mod test_support;
mod update;

use std::path::PathBuf;

use pendevo_core::catalog::ComponentKind;
use pendevo_core::command_pipe::MAX_TIMEOUT_SECS;
use pendevo_core::command_pipe::protocol::{Action, ConfigChanges, CreateRequest};
use pendevo_core::runtime::exec::{ExecCommand, LooseBuilds, Tool};

use components::{parse_components, parse_ext};
use db::parse_db;
use exec::parse_exec;
use project::parse_project_command;
use share::parse_share;
use update::parse_update;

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
const PROJECT_VALUE_OPTIONS: [&str; 17] = [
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
    "--url-rewriting",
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

/// Splits `--name=value` into the option and its value; any other argument comes back
/// whole, with no value.
///
/// * `argument` - the argument as typed.
fn split_option(argument: &str) -> (&str, Option<&str>) {
    match argument.split_once('=') {
        Some((name, value)) if name.starts_with("--") => (name, Some(value)),
        _ => (argument, None),
    }
}

/// Returns the value of an option that takes one: the part after `=`, or else the next
/// argument, which is then used up.
///
/// * `arguments` - the arguments after the program name.
/// * `index` - where the next argument is; moved past the value when it is read from there.
/// * `inline` - the value given after `=`, if any.
///
/// Returns the value, or `None` when the option is the last argument.
fn option_value(arguments: &[String], index: &mut usize, inline: Option<&str>) -> Option<String> {
    if let Some(value) = inline {
        return Some(value.to_owned());
    }
    let value = arguments.get(*index)?;
    *index += 1;
    Some(value.clone())
}

/// Reads the value of `--timeout`: a whole number of seconds above 0 and at most
/// [`MAX_TIMEOUT_SECS`] (24 hours).
///
/// * `text` - the value as typed.
///
/// Returns the seconds, or the message that says what is wrong.
fn timeout_seconds(text: &str) -> Result<u64, String> {
    match text.parse::<u64>() {
        Ok(seconds) if seconds > MAX_TIMEOUT_SECS => Err(format!(
            "--timeout can be at most {MAX_TIMEOUT_SECS} seconds (24 hours), not \"{text}\"."
        )),
        Ok(seconds) if seconds > 0 => Ok(seconds),
        Err(error) if *error.kind() == std::num::IntErrorKind::PosOverflow => Err(format!(
            "--timeout can be at most {MAX_TIMEOUT_SECS} seconds (24 hours), not \"{text}\"."
        )),
        _ => Err(format!(
            "--timeout needs a whole number of seconds above 0, not \"{text}\"."
        )),
    }
}

/// What the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Projects, database instances, the Web proxy and Mailpit.
    List,
    /// One project's details; `None` is the project of the current folder.
    Describe {
        project: Option<String>,
        /// `--show-secrets`: print the database passwords instead of hiding them.
        show_secrets: bool,
    },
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
    /// Print live reload's state for a PHP project, or turn it on or off (roadmap 43.6);
    /// `project: None` is the project of the current folder.
    Live {
        /// `Some(true)` for `on`, `Some(false)` for `off`, `None` only prints.
        on: Option<bool>,
        project: Option<String>,
    },
    /// The parked folders, with the projects each gives (roadmap 39.2).
    Parked,
    /// Park a folder: each of its subfolders becomes a project; `None` is the current
    /// folder.
    Park { folder: Option<String> },
    /// Stop parking a folder; `None` is the current folder.
    Unpark { folder: Option<String> },
    /// Delete a project from PenDevo; in a parked folder its code folder goes to the Recycle
    /// Bin, or with `permanent` is deleted for good (roadmap 39.6). Databases stay.
    Delete {
        project: Option<String>,
        permanent: bool,
    },
    /// Share a running project on the internet (read only with `--yes`); `project: None` is
    /// the project of the current folder.
    Share {
        project: Option<String>,
        /// `--host`: a hostname on the connected Cloudflare account; `None` is the default
        /// hostname on the connected domain, else a quick tunnel.
        hostname: Option<String>,
        /// `--quick`: a quick tunnel even while Cloudflare is connected.
        quick: bool,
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
    /// restarts PenDevo; neither says what an update would stop (exit code 2). `version`
    /// (only with `yes`) names the release to install, which may be one the user skipped.
    Update {
        check: bool,
        yes: bool,
        version: Option<String>,
    },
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
            Command::Live { .. } => "live",
            Command::Delete { .. } => "delete",
            Command::Parked => "parked",
            Command::Park { .. } => "park",
            Command::Unpark { .. } => "unpark",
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
        /// `--show-secrets`: print the password instead of hiding it.
        show_secrets: bool,
        /// `--no-user`: no user, where by default one named after the database is made, as
        /// Create database in the app does (roadmap 42.7).
        no_user: bool,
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
        /// The user the dump runs as (`--user`); `None` takes the only user of the database.
        user: Option<String>,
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
        /// The user the backup runs as (`--user`); `None` takes the only user of the database.
        user: Option<String>,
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
    let mut show_secrets = false;
    let mut yes = false;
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
            timeout = Some(timeout_seconds(text).map_err(usage)?);
            continue;
        }
        match argument {
            "--json" => {}
            "--all" => all = true,
            "--show-secrets" => show_secrets = true,
            "--yes" | "-y" => yes = true,
            "-f" | "--follow" => follow = true,
            "-h" | "--help" | "/?" => help = true,
            _ if argument == "--project" || argument.starts_with("--project=") => {
                return Err(usage(
                    "--project works only with exec, the tools (php, composer, npm, npx, node, \
                     bun, bunx) and ext; other commands take the project name itself, such as \
                     `pendevo describe shop`."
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
        && let Some(group) = crate::help::help_topic(group)
        && matches!(group, "db" | "components")
    {
        return match crate::help::help_topic(&format!("{group} {sub}")) {
            Some(topic) => Ok(Invocation {
                command: Command::Help { topic: Some(topic) },
                json,
                timeout_secs: DEFAULT_TIMEOUT_SECS,
            }),
            None => Err(usage(format!("There is no command \"{group} {sub}\"."))),
        };
    }
    let is_live = first.eq_ignore_ascii_case("live");
    let name = match rest {
        [] => None,
        [name] => Some((*name).to_owned()),
        // `pendevo live on shop` takes the switch and the project.
        [_, _, ..] if is_live => None,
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
            Some(word) => match crate::help::help_topic(word) {
                Some(topic) => Command::Help { topic: Some(topic) },
                None => {
                    return Err(usage(format!("There is no command \"{word}\".")));
                }
            },
            None => Command::Help { topic: None },
        },
        _ if help => Command::Help {
            topic: crate::help::help_topic(first),
        },
        "list" | "ls" => no_name(Command::List)?,
        "describe" | "desc" => Command::Describe {
            project: name,
            show_secrets,
        },
        "start" => control(Action::Start, name, all, json)?,
        "stop" => control(Action::Stop, name, all, json)?,
        "restart" => control(Action::Restart, name, all, json)?,
        "poweroff" => {
            let command = no_name(Command::Poweroff)?;
            if !yes {
                return Err(usage(
                    "`pendevo poweroff` stops every project, database instance and service; \
                     PenDevo stays open in the tray. Add --yes to do it: \
                     `pendevo poweroff --yes`."
                        .to_owned(),
                ));
            }
            command
        }
        "launch" => Command::Launch { project: name },
        "live" => parse_live(rest).map_err(usage)?,
        "logs" | "log" => Command::Logs {
            name,
            follow,
            tail: tail.unwrap_or(DEFAULT_TAIL),
        },
        "version" => no_name(Command::Version)?,
        "parked" => no_name(Command::Parked)?,
        "park" => Command::Park { folder: name },
        "unpark" => Command::Unpark { folder: name },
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
    if show_secrets && !matches!(command, Command::Describe { .. }) {
        return Err(usage(format!(
            "--show-secrets works only with describe and db create, not with {first}."
        )));
    }
    if yes && command != Command::Poweroff {
        return Err(usage(format!(
            "--yes does not go with `pendevo {first}`: nothing it does needs a confirmation."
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
            "--timeout does not go with `pendevo {first}`: it does not wait."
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

/// How long `pendevo components refresh` and `rescan` wait when `--timeout` is not given, in
/// seconds.
pub const DEFAULT_REFRESH_TIMEOUT_SECS: u64 = 120;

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

/// Reads the words after `pendevo live`: an optional `on` or `off`, then an optional project.
///
/// * `words` - the words after the command word.
///
/// Returns the command, or what is wrong with the words.
fn parse_live(words: &[&str]) -> Result<Command, String> {
    let switch_of = |word: &str| match word.to_lowercase().as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    match words {
        [] => Ok(Command::Live {
            on: None,
            project: None,
        }),
        [word] => match switch_of(word) {
            Some(on) => Ok(Command::Live {
                on: Some(on),
                project: None,
            }),
            None => Ok(Command::Live {
                on: None,
                project: Some((*word).to_owned()),
            }),
        },
        [word, project] => match switch_of(word) {
            Some(on) => Ok(Command::Live {
                on: Some(on),
                project: Some((*project).to_owned()),
            }),
            None => Err(format!(
                "`pendevo live` takes on or off first, then the project: `pendevo live on \
                 {project}`, not \"{word}\"."
            )),
        },
        [_, _, extra, ..] => Err(format!(
            "`pendevo live` takes at most on or off and one project; \"{extra}\" is one too \
             many."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_support::read;

    /// `pendevo live [on|off] [project]` (roadmap 43.6, design updates BX 11).
    #[test]
    fn live_reads_the_switch_and_the_project() {
        let live = |line: &str| read(line).unwrap().command;
        assert_eq!(
            live("live"),
            Command::Live {
                on: None,
                project: None
            }
        );
        assert_eq!(
            live("live blog"),
            Command::Live {
                on: None,
                project: Some("blog".to_owned())
            }
        );
        assert_eq!(
            live("live on"),
            Command::Live {
                on: Some(true),
                project: None
            }
        );
        assert_eq!(
            live("live OFF blog --json"),
            Command::Live {
                on: Some(false),
                project: Some("blog".to_owned())
            }
        );
        assert_eq!(
            live("live --help"),
            Command::Help {
                topic: Some("live")
            }
        );
        // The switch comes first, and nothing else goes with the command.
        let wrong = read("live blog on").unwrap_err();
        assert!(wrong.message.contains("on or off first"), "{wrong}");
        let many = read("live on blog extra").unwrap_err();
        assert!(many.message.contains("\"extra\" is one too many"), "{many}");
        for line in ["live on --timeout 5", "live --yes", "live --all"] {
            assert!(read(line).is_err(), "{line}");
        }
        assert_eq!(read("live").unwrap().command.word(), "live");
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
            Command::Describe {
                project: None,
                show_secrets: false
            }
        );
        assert_eq!(
            read("describe shop --show-secrets --json").unwrap().command,
            Command::Describe {
                project: Some("shop".to_owned()),
                show_secrets: true
            }
        );
        assert_eq!(
            read("LAUNCH blog").unwrap().command,
            Command::Launch {
                project: Some("blog".to_owned())
            }
        );
        assert_eq!(
            read("poweroff --yes --timeout 10").unwrap().timeout_secs,
            10
        );
        assert_eq!(
            read("start --timeout 86400").unwrap().timeout_secs,
            MAX_TIMEOUT_SECS
        );
    }

    /// `pendevo poweroff` stops everything, so it needs --yes like delete and share; --yes
    /// goes with no other command of this parser (roadmap 42.6).
    #[test]
    fn poweroff_needs_yes() {
        assert_eq!(read("poweroff --yes").unwrap().command, Command::Poweroff);
        assert_eq!(read("-y poweroff").unwrap().command, Command::Poweroff);
        let refused = read("poweroff").unwrap_err();
        assert!(
            refused
                .message
                .contains("Add --yes to do it: `pendevo poweroff --yes`."),
            "{}",
            refused.message
        );
        assert!(read("poweroff --json").unwrap_err().json);
        assert_eq!(
            read("poweroff --help").unwrap().command,
            Command::Help {
                topic: Some("poweroff")
            }
        );
        let other = read("list --yes").unwrap_err();
        assert!(
            other
                .message
                .contains("--yes does not go with `pendevo list`"),
            "{}",
            other.message
        );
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
            (
                "describe --timeout 5",
                "--timeout does not go with `pendevo describe`",
            ),
            ("list --show-secrets", "--show-secrets works only with"),
            ("start --timeout", "needs a number of seconds"),
            ("start --timeout soon", "not \"soon\""),
            ("start --timeout 0", "above 0"),
            ("start --timeout 86401", "at most 86400 seconds (24 hours)"),
            (
                "start --timeout 18446744073709551615",
                "at most 86400 seconds",
            ),
            (
                "start --timeout 99999999999999999999999",
                "at most 86400 seconds",
            ),
            ("db backup shop --timeout 86401", "at most 86400 seconds"),
            ("share shop --yes --timeout 86401", "at most 86400 seconds"),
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
}
