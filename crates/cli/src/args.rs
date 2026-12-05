//! Reading the command line of the `pendevo` command (roadmap 22.2, 22.3).
//!
//! `exec` and the tool shortcuts (`php`, `composer`, `npm`, `node`) pass the rest of the
//! line through untouched: `pendevo php -v` gives `-v` to PHP. Options of the `pendevo`
//! command itself go before the command word (`pendevo --project shop php -v`), and for
//! `exec` also between `exec` and `--`.

use std::ffi::OsString;

use pendevo_core::command_pipe::protocol::Action;
use pendevo_core::runtime::exec::{ExecCommand, Tool};

/// How long start, stop, restart and poweroff wait for the outcome when `--timeout` is not
/// given, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 120;

/// How many of the last log lines `pendevo logs` prints when `--tail` is not given.
pub const DEFAULT_TAIL: usize = 100;

/// The options that take a value, so the value is not read as the command word.
const VALUE_OPTIONS: [&str; 3] = ["--timeout", "--project", "--tail"];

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
            Command::Version => "version",
            Command::Help { .. } => "help",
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
}
