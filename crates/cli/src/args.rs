//! Reading the command line of the `pendevo` command (roadmap 22.2).

use pendevo_core::command_pipe::protocol::Action;

/// How long start, stop, restart and poweroff wait for the outcome when `--timeout` is not
/// given, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 120;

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
    /// The command's version, and the running app's.
    Version,
    /// The help text.
    Help,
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
            Command::Version => "version",
            Command::Help => "help",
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
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help` to see the commands."),
        json,
    };

    let mut words: Vec<&str> = Vec::new();
    let mut all = false;
    let mut help = false;
    let mut timeout: Option<u64> = None;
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
            "-h" | "--help" | "/?" => help = true,
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument}.")));
            }
            _ => words.push(argument),
        }
    }

    let Some((first, rest)) = words.split_first() else {
        return Ok(Invocation {
            command: Command::Help,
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
        "help" => Command::Help,
        _ if help => Command::Help,
        "list" | "ls" => no_name(Command::List)?,
        "describe" | "desc" => Command::Describe { project: name },
        "start" => control(Action::Start, name, all, json)?,
        "stop" => control(Action::Stop, name, all, json)?,
        "restart" => control(Action::Restart, name, all, json)?,
        "poweroff" => no_name(Command::Poweroff)?,
        "launch" => Command::Launch { project: name },
        "version" => no_name(Command::Version)?,
        _ => return Err(usage(format!("Unknown command \"{first}\"."))),
    };
    if command == Command::Help {
        return Ok(Invocation {
            command,
            json,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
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
        assert_eq!(read("").unwrap().command, Command::Help);
        assert_eq!(read("--json").unwrap().command, Command::Help);
        assert!(read("--json").unwrap().json);
        assert_eq!(read("start --help").unwrap().command, Command::Help);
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
}
