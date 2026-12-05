//! Reading the `pendevo components` and `pendevo ext` commands.

use pendevo_core::catalog::ComponentKind;

use super::{
    Command, ComponentsCommand, DEFAULT_CREATE_TIMEOUT_SECS, DEFAULT_REFRESH_TIMEOUT_SECS,
    DEFAULT_TIMEOUT_SECS, ExtAction, Invocation, UsageError,
};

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
pub(super) fn parse_components(
    arguments: &[String],
    word_index: usize,
) -> Result<Invocation, UsageError> {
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
        return Ok(help(crate::help::help_topic("components")));
    };
    let Some(topic) = crate::help::help_topic(&format!("components {sub}")) else {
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
pub(super) fn parse_ext(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::test_support::read;
    use crate::args::*;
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
}
