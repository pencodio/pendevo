//! Reading the command line of the `pendevo` command (roadmap 22.2, 22.3).
//!
//! `exec` and the tool shortcuts (`php`, `composer`, `npm`, `node`) pass the rest of the
//! line through untouched: `pendevo php -v` gives `-v` to PHP. Options of the `pendevo`
//! command itself go before the command word (`pendevo --project shop php -v`), and for
//! `exec` also between `exec` and `--`.

use std::ffi::OsString;
use std::path::PathBuf;

use pendevo_core::command_pipe::protocol::Action;
use pendevo_core::runtime::exec::{ExecCommand, Tool};

/// How long start, stop, restart and poweroff wait for the outcome when `--timeout` is not
/// given, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 120;

/// How many of the last log lines `pendevo logs` prints when `--tail` is not given.
pub const DEFAULT_TAIL: usize = 100;

/// The options that take a value, so the value is not read as the command word.
const VALUE_OPTIONS: [&str; 9] = [
    "--timeout",
    "--project",
    "--tail",
    "--instance",
    "--user",
    "--password",
    "--charset",
    "--collation",
    "--delete",
];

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
    /// current folder.
    Exec {
        project: Option<String>,
        command: ExecCommand,
    },
    /// A `pendevo db` command.
    Db(DbCommand),
    /// The command's version, and the running app's.
    Version,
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
            Command::Version => "version",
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
    // `pendevo help db create`: a db command's help takes two words.
    if first.eq_ignore_ascii_case("help")
        && let [group, sub] = rest
        && group.eq_ignore_ascii_case("db")
    {
        return match crate::output::help_topic(&format!("db {sub}")) {
            Some(topic) => Ok(Invocation {
                command: Command::Help { topic: Some(topic) },
                json,
                timeout_secs: DEFAULT_TIMEOUT_SECS,
            }),
            None => Err(usage(format!("There is no command \"db {sub}\"."))),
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
        if VALUE_OPTIONS.contains(&argument) {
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
            if argument == "--project" {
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
    let mut help = false;
    let mut index = 0;
    while index < own.len() {
        let argument = own[index].as_str();
        index += 1;
        let value = if argument == "--project" {
            match own.get(index) {
                Some(value) => {
                    index += 1;
                    Some(value.as_str())
                }
                None => {
                    return Err(usage(
                        "--project needs a project name, such as --project shop.".to_owned(),
                    ));
                }
            }
        } else {
            argument.strip_prefix("--project=")
        };
        if let Some(name) = value {
            if name.is_empty() {
                return Err(usage(
                    "--project needs a project name, such as --project shop.".to_owned(),
                ));
            }
            project = Some(name.to_owned());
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
    Ok(Invocation {
        command: Command::Exec { project, command },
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
        let takes_value = VALUE_OPTIONS.contains(&name) && name != "--project" && name != "--tail";
        if takes_value {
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
            allowed.extend(["--user", "--password", "--charset", "--collation"]);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Invocation, UsageError> {
        let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse(&arguments)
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
                command: program(&["php", "artisan", "migrate", "--force"]),
            }
        );
        let invocation = read("exec --project shop --json git status -- -s").unwrap();
        assert!(invocation.json);
        assert_eq!(
            invocation.command,
            Command::Exec {
                project: Some("shop".to_owned()),
                command: program(&["git", "status", "--", "-s"]),
            }
        );
        assert_eq!(invocation.command.word(), "exec");
        // `--` before a command that starts with a dash.
        assert_eq!(
            read("exec -- -weird").unwrap().command,
            Command::Exec {
                project: None,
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
            })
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
}
