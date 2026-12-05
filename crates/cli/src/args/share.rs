//! Reading `pendevo share`.

use super::{Command, DEFAULT_TIMEOUT_SECS, Invocation, UsageError};

/// Reads `pendevo share` and `pendevo share --stop`. Options may come before or after the
/// command word. A share without `--yes` is refused (exit code 2): a shared project is open
/// to anyone with its URL, so an AI tool must not share one the user did not ask to share.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the command, its help, or what is wrong with the command line.
pub(super) fn parse_share(
    arguments: &[String],
    word_index: usize,
) -> Result<Invocation, UsageError> {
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

#[cfg(test)]
mod tests {
    use crate::args::test_support::read;
    use crate::args::*;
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
}
