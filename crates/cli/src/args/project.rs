//! Reading `pendevo create`, `config` and `delete`.

use std::path::PathBuf;

use pendevo_core::command_pipe::protocol::{ConfigChanges, CreateRequest, JsChoice};
use pendevo_core::project::UrlRewriting;

use super::{
    Command, CreateArgs, DEFAULT_CREATE_TIMEOUT_SECS, DEFAULT_TIMEOUT_SECS, Invocation,
    PROJECT_VALUE_OPTIONS, UsageError, option_value, split_option, timeout_seconds,
};

/// Reads `pendevo create`, `pendevo config` and `pendevo delete`. Options may come before or after the
/// command word.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where the command word is.
///
/// Returns the command, its help, or what is wrong with the command line.
pub(super) fn parse_project_command(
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
    let mut permanent = false;
    let mut dry_run = false;
    let mut write_env = false;
    let mut keep_site_address = false;
    let mut list = false;
    let mut help = false;
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = split_option(argument);
        if let Some(option) = PROJECT_VALUE_OPTIONS.iter().find(|option| **option == name) {
            let Some(mut value) = option_value(arguments, &mut index, inline) else {
                return Err(usage(format!("{option} needs a value.")));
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
            "--permanent" => permanent = true,
            "--dry-run" => dry_run = true,
            "--write-env" => write_env = true,
            "--keep-site-address" => keep_site_address = true,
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
        // URL rewriting is Auto for a new project and it does not start when PenDevo opens;
        // `pendevo config` changes both.
        "create" => &[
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
            "--command",
            "--web-root",
            "--vite",
        ],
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
            "--url-rewriting",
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
        ("--permanent", permanent, "delete"),
        ("--dry-run", dry_run, "create"),
        ("--write-env", write_env, "create"),
        ("--keep-site-address", keep_site_address, "config"),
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
        Some(text) => Some(timeout_seconds(&text).map_err(usage)?),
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
            if keep_site_address && value("--domain").is_none() {
                return Err(usage(
                    "--keep-site-address goes with --domain: it leaves wp-config.php of a \
                     WordPress site as it is when the domain changes."
                        .to_owned(),
                ));
            }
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
            let url_rewriting = match value("--url-rewriting") {
                Some(text) => match UrlRewriting::parse(&text) {
                    Some(setting) => Some(setting),
                    None => {
                        return Err(usage(format!(
                            "--url-rewriting takes auto, front-controller (or index-php) or \
                             files-only, not \"{text}\"."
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
                    url_rewriting,
                    keep_site_address,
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
                let permanent_word = if permanent { " --permanent" } else { "" };
                return Err(usage(format!(
                    "`pendevo delete{named}` removes the project from PenDevo: its settings, \
                     generated config, logs and proxy route. In a parked folder its code \
                     folder goes to the Recycle Bin (with --permanent: deleted for good); \
                     elsewhere it is kept. Databases are kept. Add --yes to do it: \
                     `pendevo delete{named}{permanent_word} --yes`."
                )));
            }
            Command::Delete { project, permanent }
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
    use crate::args::test_support::read;
    use crate::args::*;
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
        let Command::Config { changes, .. } = read("config shop --url-rewriting index-php")
            .unwrap()
            .command
        else {
            panic!("not config");
        };
        assert_eq!(changes.url_rewriting, Some(UrlRewriting::FrontController));
        let Command::Config { changes, .. } =
            read("config --url-rewriting=Files-Only").unwrap().command
        else {
            panic!("not config");
        };
        assert_eq!(changes.url_rewriting, Some(UrlRewriting::FilesOnly));
        // --keep-site-address leaves wp-config.php alone and goes only with --domain.
        let Command::Config { changes, .. } = read("config blog --domain news --keep-site-address")
            .unwrap()
            .command
        else {
            panic!("not config");
        };
        assert!(changes.keep_site_address);
        assert!(read("config blog --keep-site-address").is_err());
        assert!(read("create --keep-site-address").is_err());
        assert_eq!(
            read("config shop --php 8.4 --timeout 60")
                .unwrap()
                .timeout_secs,
            60
        );
        assert_eq!(
            read("delete shop --yes").unwrap().command,
            Command::Delete {
                project: Some("shop".to_owned()),
                permanent: false
            }
        );
        assert_eq!(
            read("delete -y").unwrap().command,
            Command::Delete {
                project: None,
                permanent: false
            }
        );
        assert_eq!(
            read("delete shop --permanent --yes").unwrap().command,
            Command::Delete {
                project: Some("shop".to_owned()),
                permanent: true
            }
        );
        let error = read("delete shop --permanent").unwrap_err();
        assert!(
            error
                .message
                .contains("`pendevo delete shop --permanent --yes`"),
            "{}",
            error.message
        );
        assert!(read("config shop --permanent").is_err());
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
            (
                "config --url-rewriting always",
                "--url-rewriting takes auto, front-controller (or index-php) or files-only",
            ),
            (
                "create --url-rewriting auto",
                "--url-rewriting does not go with `pendevo create`",
            ),
            // It was read and then ignored (roadmap 42.10).
            (
                "create --start-on-open on",
                "--start-on-open does not go with `pendevo create`",
            ),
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
