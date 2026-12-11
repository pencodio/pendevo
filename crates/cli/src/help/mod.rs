//! The help text of the `pendevo` command (roadmap 22.2, 22.3): the general help, the list of
//! topics, and one help per command, kept in one file per area. `help_json.rs` reads these
//! texts, so they are the one source of both the text and the JSON help.

mod app;
mod components;
mod db;
mod exec;
mod projects;

/// The help text: every command, the options, the JSON shape, the exit codes and examples.
/// `pendevo help <command>` shows [`command_help`].
pub const HELP: &str = "\
pendevo: manage PenDevo's projects from a terminal or an AI tool.

Usage: pendevo <command> [name] [options]
       pendevo help <command>    a command's options, --json result and examples

Commands:
  list                  Projects, databases, Web proxy and Mailpit, with status and URL
  describe [project]    A project's URLs, ports, builds, linked databases and log files
  start [name]          Start a project, a database or a service (proxy, mailpit),
                        and wait until it runs or fails; a project also until
                        its URL answers HTTP
  stop [name]           Stop it and wait until it has stopped
  restart [name]        Restart it and wait until it runs again
  poweroff              Stop every project, database and service (--yes); PenDevo
                        stays open, and so does a project started from a terminal
  launch [project]      Open a project in the browser
  live [on|off] [project]
                        Live reload of a PHP project: its open pages update by
                        themselves when its files change
  logs [name]           The last log lines of a project, a database or a service
  create                Add the current folder as a project, or create one from a
                        template (--template); --dry-run shows the choices first
  config [project]      Print a project's settings, or change its PHP, Node.js,
                        Bun, web server, domain, port, Start with or command
  delete [project]      Delete a project from PenDevo (--yes); databases are kept,
                        its code folder too (in a parked folder: to the Recycle Bin)
  parked                The parked folders: each of their subfolders is a project
  park [folder]         Park a folder (its subfolders become projects by themselves)
  unpark [folder]       Stop parking a folder; its projects stay
  share [project]       Share a running project on the internet and print its public
                        URL (--yes; only when the user asked); share --stop ends it
  exec -- <command>     Run a command in the project's environment, as in its terminal
  php ...               Run the project's PHP, Composer, npm, npx, Node.js, Bun or
  composer ...          bunx; everything after the tool goes to it unchanged
  npm ... npx ...       (pendevo php -v, pendevo composer install, pendevo npm run
  node ...              build). Outside a project: the Settings > New projects
  bun ... bunx ...      builds, or --php, --node, --bun VERSION
  db <command>          Databases: list, create, drop, backup, backups, restore,
                        import and export on the MySQL, MariaDB, PostgreSQL and
                        MongoDB instances
                        (pendevo help db)
  components <command>  Builds: list, install, rescan, refresh (check the official
                        sources for new versions) (pendevo help components)
  ext [list]            The project's PHP extensions; ext enable NAME and
  ext enable|disable N  ext disable NAME turn one on or off, as its PHP tab does
  version               This command's version, and the running PenDevo's; a
                        newer release when the last check found one
  update                Check for a newer PenDevo (--check), or install it and
                        restart PenDevo (--yes; only when the user asked)
  help [command]        This text, or one command's; help --json gives every
                        command's usage, options and result fields as one
                        short JSON document
  help ai               A short block of rules for an AI tool's instructions
                        (paste it into CLAUDE.md, AGENTS.md or the like)

  Without a name, a command acts on the project of the current folder
  (the project folder itself or any folder inside it).

Options:
  --all                 start, stop, restart: every project
  --timeout SECS        how long to wait, at most 86400 (24 h); the default is in
                        each command's help
  -f, --follow          logs: keep printing new lines until Ctrl+C
  --tail N              logs: how many of the last lines to print first, at most
                        5000 (default 100)
  --project NAME        exec, the tools and ext: the project, put before the tool
                        (pendevo --project shop php -v) or after exec
  --php, --node, --bun VERSION
                        exec and the tools: run outside a project on these builds
                        (8.3 is the newest installed 8.3.x)
  --instance NAME       db: the database instance (default: the only one in the
                        Start with of the current folder's project)
  -y, --yes             poweroff, delete, share, update, db drop, db restore, db
                        import (without --append), db backups --delete: do it
                        (nothing is changed, shared or installed without it)
  --json                Print one JSON document on stdout instead of text

JSON (--json):
  {\"ok\": true, \"command\": \"start\", \"exit_code\": 0, \"result\": {...}}
  {\"ok\": false, \"command\", \"exit_code\", \"error\": {\"kind\", \"message\"}}
  start, stop, restart and poweroff add \"result\" to a failure too. logs -f --json
  prints one {\"time_ms\", \"source\", \"text\"} object per line. exec and the tools
  print the command's own output; --json only changes pendevo's own errors.
  pendevo help <command> shows a command's result. The JSON is plain ASCII (other
  characters as \\uXXXX escapes), so Windows PowerShell 5.1 reads it in any code
  page. Relative paths (., .., D:x) are sent as full paths.

When PenDevo is not running, the command opens it in the tray and waits until it
has loaded, then says what starts with it (what is set to start when PenDevo
opens, and the projects that were running), or that services left from its last
session wait for Re-attach or Stop in its window. It never opens PenDevo from a
terminal run as administrator (exit 3, error kind elevated). Projects keep
running after the command ends. No command ever asks a question. When the
running PenDevo is another copy than the one the command came with, a note on
stderr says so; the command acts on the running copy.

exec and the tools need no running PenDevo; when one runs, they read its data
folder. They get the same PATH, PHPRC and other variables as the project's
terminal, run in the current folder when it is inside the project (otherwise in
the project folder), read the console's input, stop on Ctrl+C, and end with the
command's own exit code. Outside every project they run in the current folder
on the Settings > New projects builds. A batch tool (npm, composer) is refused in a
network folder (\\\\server\\share): map it to a drive letter first.

A framework without a template (Astro, SvelteKit, Remix, Symfony, ...):
scaffold it with its own tool, then add the folder:
  pendevo npm create astro@latest blog     (or pendevo composer create-project
  cd blog                                   symfony/skeleton shop)
  pendevo create --dry-run                 check the choices, then
  pendevo create

Exit codes:
  0  Done
  1  It did not work: a project did not start or stop in time, crashed,
     gave no HTTP answer in time, or PenDevo does not do this for it; error
     kind still_running: the wait ended, the work goes on in PenDevo
  2  The command line is wrong
  3  PenDevo cannot be reached: it could not be opened (or the terminal runs
     as administrator), is still loading, is closing, or is another version;
     error kind unreachable: it runs but did not answer on its pipe
  4  Not found: no project, database or service has that name, the
     current folder is not inside a project, or a version is neither
     installed nor offered by its official source (error kind not_found;
     the output names the nearest). When the source could not be read the
     exit code is 1 and the error kind is source_failed or offline
  exec and the tools end with the command's own exit code once it has
  started; before that, pendevo's own codes above apply and it prints
  Error: and what went wrong (a build that is not installed: 1, error
  kind no_build; a program not found on the PATH: 1, error kind
  program_not_found)

A version PenDevo does not list: components install, create and config check
that component's official source once before they give up. Then, in this order:
  1. use a build that is installed and that the repo allows
     (pendevo components list node)
  2. pendevo update --check: newer PenDevo releases bring new builds (ask the
     user before pendevo update --yes)
  3. only after asking the user: add the build by hand (unpack it into a
     folder of its own in <data>\\bin\\<component>, then pendevo components
     rescan)
  An error kind of offline or source_failed means the source could not be
  read: check the connection, or try again later.

AI tools: pendevo help ai prints the rules to follow (use --json, report
warnings, ask the user before share, update, db restore, db drop and delete), and
pendevo help --json gives every command in one JSON document.

Examples (in a project folder):
  pendevo start                  Start this project and wait until it answers
  pendevo describe --json        Its URLs, ports, builds and database logins
  pendevo logs --tail 50         Its last 50 log lines
  pendevo php artisan migrate    Run artisan on the project's PHP
  pendevo db create shop --write-env   A database and its user, in the .env
  pendevo config --php 8.3       Switch this project to the newest PHP 8.3
  pendevo stop --all             Stop every project
  pendevo create --dry-run       (in a folder that is not a project yet) what
                                 adding it would choose
";

/// Every help topic, in the order `pendevo help --json` lists them: each command, each db and
/// components command, and `ai`.
pub const TOPICS: [&str; 43] = [
    "list",
    "describe",
    "start",
    "stop",
    "restart",
    "poweroff",
    "launch",
    "live",
    "logs",
    "create",
    "config",
    "delete",
    "parked",
    "park",
    "unpark",
    "share",
    "exec",
    "php",
    "composer",
    "npm",
    "npx",
    "node",
    "bun",
    "bunx",
    "db",
    "db list",
    "db create",
    "db drop",
    "db backup",
    "db backups",
    "db restore",
    "db import",
    "db export",
    "components",
    "components list",
    "components install",
    "components rescan",
    "components refresh",
    "ext",
    "version",
    "update",
    "help",
    "ai",
];

/// Returns the help topic a word names: a command word as `help` takes it, with the short
/// forms (`ls`, `desc`, `log`) read as the full word.
///
/// * `word` - the word typed, in any case.
///
/// Returns the command's word, or `None` when no command has it.
pub fn help_topic(word: &str) -> Option<&'static str> {
    let topic = match word.to_lowercase().as_str() {
        "list" | "ls" => "list",
        "describe" | "desc" => "describe",
        "start" => "start",
        "stop" => "stop",
        "restart" => "restart",
        "poweroff" => "poweroff",
        "launch" => "launch",
        "live" => "live",
        "logs" | "log" => "logs",
        "exec" => "exec",
        "php" => "php",
        "composer" => "composer",
        "npm" => "npm",
        "npx" => "npx",
        "node" => "node",
        "bun" => "bun",
        "bunx" => "bunx",
        "create" | "new" => "create",
        "config" => "config",
        "delete" => "delete",
        "parked" => "parked",
        "park" => "park",
        "unpark" => "unpark",
        "share" => "share",
        "version" => "version",
        "update" | "upgrade" => "update",
        "help" => "help",
        "ai" => "ai",
        "db" | "database" | "databases" => "db",
        "db list" | "db ls" => "db list",
        "db create" => "db create",
        "db drop" => "db drop",
        "db backup" => "db backup",
        "db import" => "db import",
        "db export" => "db export",
        "db backups" => "db backups",
        "db restore" => "db restore",
        "components" | "component" => "components",
        "components list" | "components ls" => "components list",
        "components install" => "components install",
        "components rescan" => "components rescan",
        "components refresh" | "components check" => "components refresh",
        "ext" | "extension" | "extensions" => "ext",
        _ => return None,
    };
    Some(topic)
}

/// What `pendevo help ai` prints: the rules the Terminal PATH page's Copy AI rules copies too,
/// kept in the core so the two cannot differ.
pub const AI_HELP: &str = pendevo_core::pendevo_command::AI_RULES;

/// Returns the help of one command: what it does, its options, its --json result and
/// examples.
///
/// * `topic` - the command's word, as [`help_topic`] returns it.
///
/// Returns the text; the general help for a word that is not a topic.
pub fn command_help(topic: &str) -> String {
    projects::help(topic)
        .or_else(|| exec::help(topic))
        .or_else(|| db::help(topic))
        .or_else(|| components::help(topic))
        .or_else(|| app::help(topic))
        .unwrap_or_else(|| HELP.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_lists_every_command_and_exit_code() {
        for word in [
            "list",
            "describe",
            "start",
            "stop",
            "restart",
            "poweroff",
            "launch",
            "version",
            "--json",
            "--all",
            "--timeout",
            "logs",
            "--tail",
            "--follow",
            "exec",
            "--project",
            "php",
            "composer",
            "npm",
            "node",
            "share",
            "--stop",
        ] {
            assert!(HELP.contains(word), "{word}");
        }
        for code in ["  0  ", "  1  ", "  2  ", "  3  ", "  4  "] {
            assert!(HELP.contains(code), "{code}");
        }
    }

    #[test]
    fn every_command_has_its_own_help_with_usage_and_lines_that_fit() {
        let words = [
            "list", "describe", "start", "stop", "restart", "poweroff", "launch", "logs", "exec",
            "php", "composer", "npm", "node", "version", "help", "share",
        ];
        for word in words {
            assert_eq!(help_topic(word), Some(word));
            let text = command_help(word);
            assert!(
                text.starts_with(&format!("pendevo {word}"))
                    || word == "composer"
                    || word == "npm"
                    || word == "node",
                "{word}:\n{text}"
            );
            assert!(text.contains("Usage: pendevo"), "{word}:\n{text}");
            assert_ne!(text, HELP, "{word}");
        }
        for word in [
            "list", "describe", "start", "stop", "restart", "poweroff", "launch", "logs", "share",
        ] {
            assert!(command_help(word).contains("--json result"), "{word}");
        }
        assert_eq!(help_topic("LOG"), Some("logs"));
        assert_eq!(help_topic("dance"), None);
        for text in words
            .iter()
            .map(|word| command_help(word))
            .chain([HELP.to_owned()])
        {
            for line in text.lines() {
                assert!(line.chars().count() <= 90, "too long for a console: {line}");
            }
        }
    }

    #[test]
    fn help_ai_gives_the_rules_for_an_ai_tool() {
        assert_eq!(help_topic("AI"), Some("ai"));
        let text = command_help("ai");
        assert_eq!(text, AI_HELP);
        for rule in [
            "--json",
            "Exit codes",
            "pendevo share",
            "pendevo db restore",
            "pendevo db drop",
            "pendevo create --dry-run --json",
            "pendevo components list <kind> --json",
            "before `pendevo update --yes` or before adding a build by hand",
            "\"warnings\"",
        ] {
            assert!(text.contains(rule), "{rule} is missing:\n{text}");
        }
        for line in text.lines() {
            assert!(line.chars().count() <= 90, "too long for a console: {line}");
        }
        assert!(HELP.contains("help ai"));
        assert!(command_help("help").contains("pendevo help ai"));
    }

    #[test]
    fn create_help_says_to_check_versions_first_and_the_order_after_not_found() {
        let text = command_help("create");
        let check = text
            .find("check them first with pendevo components list <kind> --json")
            .expect(&text);
        let installed = text
            .find("an installed build that fits (the message names them)")
            .expect(&text);
        let update = text
            .find("update --check (newer PenDevo releases")
            .expect(&text);
        let by_hand = text
            .find("only after asking the user, adding")
            .expect(&text);
        assert!(
            check < installed && installed < update && update < by_hand,
            "{text}"
        );
        assert!(text.contains("pendevo create --dry-run --json"), "{text}");
        assert!(
            text.contains("ask the user before\npendevo update --yes"),
            "{text}"
        );
        for line in text
            .lines()
            .chain(command_help("components install").lines())
        {
            assert!(line.chars().count() <= 90, "too long for a console: {line}");
        }
    }

    #[test]
    fn start_waits_for_http_and_share_without_host_follows_the_app() {
        assert!(command_help("start").contains("HTTP answer"));
        assert!(command_help("restart").contains("HTTP answer"));
        assert!(command_help("share").contains("Without either, as Share in PenDevo"));
    }

    /// The points where the help and the code differed (roadmap 42.10).
    #[test]
    fn the_help_says_what_the_code_does() {
        use pendevo_core::api::InstanceStatus;
        let list = command_help("list").replace('\n', " ");
        for status in [
            InstanceStatus::Initializing,
            InstanceStatus::Starting,
            InstanceStatus::Restarting,
            InstanceStatus::Restoring,
            InstanceStatus::Running,
            InstanceStatus::Stopping,
            InstanceStatus::Stopped,
            InstanceStatus::Crashed,
        ] {
            let word = status.word().to_lowercase();
            assert!(list.contains(&word), "{word}: {list}");
        }
        let cap = pendevo_core::logs::tail::MAX_LINES.to_string();
        assert!(command_help("logs").contains(&format!("at most {cap}")));
        assert!(HELP.contains(&format!("{cap} (default 100)")));
        assert!(command_help("poweroff").contains("started from\na terminal is left running"));
        assert!(HELP.contains("a project started from a terminal"));
        assert!(command_help("create").contains("--template and no --folder, the template's"));
        let create = command_help("create")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            create.contains("a folder that is a project already"),
            "{create}"
        );
        assert!(
            command_help("update")
                .contains("otherwise it prints what the last check found (exit 0)")
        );
        for text in [
            command_help("exec"),
            command_help("php"),
            HELP.to_owned(),
            AI_HELP.to_owned(),
        ] {
            assert!(text.contains("no_build"), "{text}");
        }
        assert!(
            command_help("db restore").contains("mysqldump, mariadb-dump, pg_dump or mongodump")
        );
        assert!(command_help("config").contains("Refused on Apache"));
        assert!(command_help("help").contains("needs_yes is true when the first usage form"));
        assert!(command_help("components rescan").contains("--timeout SECS"));
        let backups = command_help("db backups");
        assert!(backups.contains("[--json]\n       pendevo db backups --delete FILE --yes [--instance I] [--timeout SECS]"));
        assert!(command_help("db list").contains("--instance I"));
    }

    /// Opening PenDevo from the command (roadmap 42.11).
    #[test]
    fn the_help_says_how_the_command_opens_pendevo() {
        let text = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        for part in [
            "then says what starts with it",
            "wait for Re-attach or Stop in its window",
            "never opens PenDevo from a terminal run as administrator (exit 3, error kind elevated)",
            "another copy than the one the command came with",
            "when one runs, they read its data folder",
            // Roadmap 42.12.
            "The JSON is plain ASCII (other characters as \\uXXXX escapes)",
            "Relative paths (., .., D:x) are sent as full paths.",
            "refused in a network folder (\\\\server\\share)",
        ] {
            assert!(text.contains(part), "{part}");
        }
        let rules = AI_HELP.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(rules.contains("error kind elevated"), "{rules}");
        assert!(
            rules.contains("the running PenDevo is another copy"),
            "{rules}"
        );
    }

    #[test]
    fn every_db_command_has_its_help() {
        assert!(HELP.contains("db <command>"));
        assert!(HELP.contains("--instance NAME"));
        for word in [
            "db",
            "db list",
            "db create",
            "db drop",
            "db backup",
            "db import",
            "db export",
            "db backups",
            "db restore",
        ] {
            assert_eq!(help_topic(word), Some(word));
            let text = command_help(word);
            assert!(
                text.starts_with(&format!("pendevo {word}:")),
                "{word}:\n{text}"
            );
            assert!(text.contains("Usage: pendevo"), "{word}:\n{text}");
            for line in text.lines() {
                assert!(line.chars().count() <= 90, "too long for a console: {line}");
                // Options are indented under their usage line.
                assert!(!line.starts_with("--instance"), "{word}: {line}");
            }
        }
        for word in [
            "db list",
            "db create",
            "db drop",
            "db backup",
            "db import",
            "db export",
            "db backups",
            "db restore",
        ] {
            assert!(command_help(word).contains("--json result"), "{word}");
        }
        assert!(command_help("db drop").contains("--yes"));
        for word in ["db drop", "db restore", "db import"] {
            assert!(
                command_help(word).contains("only when the user asked"),
                "{word}"
            );
        }
        assert!(command_help("db import").contains("\n  --instance I"));
        assert!(command_help("db create").contains("utf8mb4 or latin1"));
        assert_eq!(help_topic("db dance"), None);
    }
}
