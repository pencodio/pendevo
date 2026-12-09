//! Reading `pendevo update`.

use super::{
    Command, DEFAULT_TIMEOUT_SECS, DEFAULT_UPDATE_TIMEOUT_SECS, Invocation, UsageError,
    option_value, split_option, timeout_seconds,
};

/// Reads `pendevo update`, `pendevo update --check` and `pendevo update --yes [version]`.
/// Options may come before or after the command word. Without `--check` or `--yes` nothing
/// happens: the command says what an update would stop (exit code 2). A version goes only
/// with `--yes`; it is how a release the user skipped is installed (roadmap 42.6).
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the command, its help, or what is wrong with the command line.
pub(super) fn parse_update(
    arguments: &[String],
    word_index: usize,
) -> Result<Invocation, UsageError> {
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String| UsageError {
        message: format!("{message} Run `pendevo help update` to see its options."),
        json,
    };
    let mut check = false;
    let mut yes = false;
    let mut help = false;
    let mut timeout: Option<u64> = None;
    let mut version: Option<String> = None;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = split_option(argument);
        if name == "--timeout" {
            let Some(value) = option_value(arguments, &mut index, inline) else {
                return Err(usage("--timeout needs a value.".to_owned()));
            };
            timeout = Some(timeout_seconds(&value).map_err(usage)?);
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
            _ if version.is_none() => {
                version = Some(argument.trim_start_matches(['v', 'V']).to_owned());
            }
            _ => {
                return Err(usage(format!(
                    "`pendevo update` takes one version at most; \"{argument}\" is one too many."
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
    if let Some(version) = &version
        && !yes
    {
        return Err(usage(format!(
            "A version goes with --yes: `pendevo update --yes {version}` installs PenDevo {version}, also when it was skipped in Settings."
        )));
    }
    Ok(Invocation {
        command: Command::Update {
            check,
            yes,
            version,
        },
        json,
        timeout_secs: timeout.unwrap_or(DEFAULT_UPDATE_TIMEOUT_SECS),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::test_support::read;
    use crate::args::*;
    #[test]
    fn update_reads_check_yes_and_a_timeout() {
        assert_eq!(
            read("update").unwrap().command,
            Command::Update {
                check: false,
                yes: false,
                version: None
            }
        );
        let check = read("--json update --check").unwrap();
        assert_eq!(
            check.command,
            Command::Update {
                check: true,
                yes: false,
                version: None
            }
        );
        assert!(check.json);
        assert_eq!(check.command.word(), "update --check");
        let install = read("update -y --timeout 900").unwrap();
        assert_eq!(
            install.command,
            Command::Update {
                check: false,
                yes: true,
                version: None
            }
        );
        assert_eq!(install.timeout_secs, 900);
        // A named version, the way a skipped release is installed (roadmap 42.6).
        for line in ["update --yes 0.3.0", "update v0.3.0 -y"] {
            assert_eq!(
                read(line).unwrap().command,
                Command::Update {
                    check: false,
                    yes: true,
                    version: Some("0.3.0".to_owned())
                },
                "{line}"
            );
        }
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
            ("update 0.3.0", "A version goes with --yes"),
            ("update --yes 0.3.0 0.4.0", "one version at most"),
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
}
