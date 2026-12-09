//! Reading `pendevo exec` and the tool shortcuts (`php`, `composer`, `npm`, `node`, ...).

use std::ffi::OsString;

use pendevo_core::runtime::exec::{ExecCommand, LooseBuilds, Tool};

use super::{Command, DEFAULT_TIMEOUT_SECS, EXEC_VALUE_OPTIONS, Invocation, UsageError};

/// Reads `exec` and the tool shortcuts. The options before the command word, and for `exec`
/// those between `exec` and `--` (or the first word), belong to the `pendevo` command;
/// everything after is the command to run, passed through untouched.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the exec command, help, or what is wrong with the command line.
pub(super) fn parse_exec(
    arguments: &[String],
    word_index: usize,
) -> Result<Invocation, UsageError> {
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
    let topic = crate::help::help_topic(&word).unwrap_or("exec");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help {topic}` to see its options."),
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
                topic: crate::help::help_topic(&word),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::test_support::{read, strings};
    use crate::args::*;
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
}
