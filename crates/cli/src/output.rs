//! What the `pendevo` command prints for people (roadmap 22.2, 22.3): short aligned tables and
//! plain text, no colours.

use pendevo_core::command_pipe::protocol::{
    ControlOutcome, Hello, List, LogEntry, ProjectDetails, TargetKind,
};

/// Lays out rows under a header, each column as wide as its widest cell, two spaces apart.
/// Trailing spaces are left out.
///
/// * `header` - the column titles.
/// * `rows` - the cells; each row has as many cells as the header.
///
/// Returns the table, one line per row, each ending in a newline.
pub fn table(header: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = header.iter().map(|title| title.chars().count()).collect();
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            if let Some(width) = widths.get_mut(column) {
                *width = (*width).max(cell.chars().count());
            }
        }
    }
    let mut text = String::new();
    let header_cells: Vec<String> = header.iter().map(|title| (*title).to_owned()).collect();
    for row in std::iter::once(&header_cells).chain(rows) {
        let mut line = String::new();
        for (column, cell) in row.iter().enumerate() {
            if column > 0 {
                line.push_str("  ");
            }
            line.push_str(cell);
            let width = widths.get(column).copied().unwrap_or(0);
            let padding = width.saturating_sub(cell.chars().count());
            line.push_str(&" ".repeat(padding));
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

/// Lays out names and values: each name padded to the widest name.
///
/// * `pairs` - the names and values; a value with several lines continues under the first.
///
/// Returns the lines, each ending in a newline.
fn pairs(pairs: &[(&str, String)]) -> String {
    let width = pairs
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    for (name, value) in pairs {
        for (index, line) in value.lines().enumerate() {
            let label = if index == 0 { *name } else { "" };
            let padding = " ".repeat(width.saturating_sub(label.chars().count()));
            text.push_str(format!("{label}{padding}  {line}").trim_end());
            text.push('\n');
        }
    }
    text
}

/// Returns an optional value as text, or "-".
///
/// * `value` - the value.
fn or_dash(value: Option<String>) -> String {
    value.unwrap_or_else(|| "-".to_owned())
}

/// Turns a status word such as `not_set_up` into text: "not set up".
///
/// * `status` - the status word.
fn status_text(status: &str) -> String {
    status.replace('_', " ")
}

/// Returns the text of `pendevo list`.
///
/// * `list` - the list answer.
pub fn list(list: &List) -> String {
    let mut text = String::from("Projects\n");
    if list.projects.is_empty() {
        text.push_str("No projects yet. Add one in PenDevo.\n");
    } else {
        let rows: Vec<Vec<String>> = list
            .projects
            .iter()
            .map(|project| {
                vec![
                    project.name.clone(),
                    status_text(&project.status),
                    project.runtime.clone(),
                    project.url.clone(),
                    project.folder.display().to_string(),
                ]
            })
            .collect();
        text.push_str(&table(
            &["NAME", "STATUS", "RUNTIME", "URL", "FOLDER"],
            &rows,
        ));
    }

    text.push_str("\nDatabases\n");
    if list.instances.is_empty() {
        text.push_str("No database instances yet. Add one on PenDevo's Databases page.\n");
    } else {
        let rows: Vec<Vec<String>> = list
            .instances
            .iter()
            .map(|instance| {
                vec![
                    instance.name.clone(),
                    format!("{} {}", instance.engine, instance.version),
                    instance.port.to_string(),
                    status_text(&instance.status),
                    instance.url.clone(),
                ]
            })
            .collect();
        text.push_str(&table(&["NAME", "ENGINE", "PORT", "STATUS", "URL"], &rows));
    }

    text.push_str("\nServices\n");
    let rows: Vec<Vec<String>> = list
        .services
        .iter()
        .map(|service| {
            let port = match service.https_port {
                Some(https) => format!("{}, {https}", service.port),
                None => service.port.to_string(),
            };
            vec![
                service.name.clone(),
                or_dash(service.version.clone()),
                port,
                status_text(&service.status),
                or_dash(service.url.clone()),
            ]
        })
        .collect();
    text.push_str(&table(&["NAME", "VERSION", "PORT", "STATUS", "URL"], &rows));
    text
}

/// Returns the text of `pendevo describe`.
///
/// * `details` - the project's details.
pub fn describe(details: &ProjectDetails) -> String {
    let mut overview: Vec<(&str, String)> = vec![
        ("Project", details.name.clone()),
        ("Status", status_text(&details.status)),
    ];
    if let Some(error) = &details.error {
        overview.push(("Error", error.clone()));
    }
    overview.push(("Runtime", details.runtime.clone()));
    overview.push(("URLs", details.urls.join("\n")));
    overview.push(("Direct URL", details.direct_url.clone()));
    if let Some(note) = &details.url_note {
        overview.push(("Note", note.clone()));
    }
    if let Some(local) = &details.local_url {
        overview.push(("Local URL", local.clone()));
    }
    if let Some(share) = &details.share_url {
        overview.push(("Shared at", share.clone()));
    }
    overview.push(("Folder", details.folder.display().to_string()));
    overview.push(("Web root", details.web_root.display().to_string()));
    let ports: Vec<String> = details
        .ports
        .iter()
        .map(|port| format!("{} ({})", port.port, port.role))
        .collect();
    overview.push(("Ports", ports.join("\n")));
    overview.push((
        "Start with",
        if details.start_with.is_empty() {
            "-".to_owned()
        } else {
            details.start_with.join(", ")
        },
    ));
    overview.push(("Log folder", details.log_folder.display().to_string()));
    let mut text = pairs(&overview);

    text.push_str("\nBuilds\n");
    let rows: Vec<Vec<String>> = details
        .builds
        .iter()
        .map(|build| {
            vec![
                build.component.clone(),
                build.version.clone(),
                match &build.folder {
                    Some(folder) => folder.display().to_string(),
                    None => "not installed".to_owned(),
                },
            ]
        })
        .collect();
    text.push_str(&table(&["COMPONENT", "VERSION", "FOLDER"], &rows));

    if !details.databases.is_empty() {
        text.push_str("\nDatabases\n");
        for (index, database) in details.databases.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            let engine = match (&database.engine, &database.version) {
                (Some(engine), Some(version)) => format!("{engine} {version}"),
                (Some(engine), None) => engine.clone(),
                _ => "missing: no instance has this name".to_owned(),
            };
            let address = match database.port {
                Some(port) => format!("{}:{port}", database.host),
                None => "-".to_owned(),
            };
            let names = if database.databases.is_empty() {
                "-".to_owned()
            } else {
                database.databases.join(", ")
            };
            text.push_str(&pairs(&[
                ("Instance", database.instance.clone()),
                ("Engine", engine),
                ("Status", status_text(&database.status)),
                ("Host", address),
                ("User", or_dash(database.user.clone())),
                ("Password", or_dash(database.password.clone())),
                ("Databases", names),
                ("URL", or_dash(database.url.clone())),
            ]));
        }
    }

    if !details.logs.is_empty() {
        text.push_str("\nLogs\n");
        let rows: Vec<Vec<String>> = details
            .logs
            .iter()
            .map(|log| {
                vec![
                    log.process.clone(),
                    log.label.clone(),
                    log.path.display().to_string(),
                ]
            })
            .collect();
        text.push_str(&table(&["PROCESS", "LOG", "PATH"], &rows));
    }
    text
}

/// Returns the word for a kind of target.
///
/// * `kind` - the kind.
fn kind_word(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Project => "project",
        TargetKind::Instance => "database",
        TargetKind::Service => "service",
    }
}

/// Returns the text of a start, stop, restart or poweroff: a table of the targets, then what
/// went wrong with each failed one and its last log lines.
///
/// * `outcome` - the outcome.
pub fn outcome(outcome: &ControlOutcome) -> String {
    if outcome.targets.is_empty() {
        return if outcome.action == "poweroff" {
            "Nothing was running.\n".to_owned()
        } else {
            "There are no projects yet. Add one in PenDevo.\n".to_owned()
        };
    }
    let rows: Vec<Vec<String>> = outcome
        .targets
        .iter()
        .map(|target| {
            vec![
                target.name.clone(),
                kind_word(target.kind).to_owned(),
                status_text(&target.status),
                or_dash(target.url.clone()),
            ]
        })
        .collect();
    let mut text = table(&["NAME", "KIND", "STATUS", "URL"], &rows);
    for target in &outcome.targets {
        if target.ok {
            if let Some(note) = &target.url_note {
                text.push('\n');
                text.push_str(note);
                text.push('\n');
            }
            continue;
        }
        text.push('\n');
        text.push_str(&target.message);
        text.push('\n');
        if !target.log_lines.is_empty() {
            text.push_str(&format!("Last log lines of {}:\n", target.name));
            text.push_str(&log_lines(&target.log_lines));
        }
    }
    text
}

/// Returns log lines, each indented and led by the log it came from.
///
/// * `lines` - the lines, oldest first.
pub fn log_lines(lines: &[LogEntry]) -> String {
    let width = lines
        .iter()
        .map(|line| line.source.chars().count())
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    for line in lines {
        let padding = " ".repeat(width.saturating_sub(line.source.chars().count()));
        text.push_str(&format!("  {}{padding}  {}\n", line.source, line.text));
    }
    text
}

/// Returns one line of `pendevo logs`: the log it came from, padded to a width, then the text.
///
/// * `line` - the log line.
/// * `width` - the width of the log name column.
pub fn log_line(line: &LogEntry, width: usize) -> String {
    let padding = " ".repeat(width.saturating_sub(line.source.chars().count()));
    format!("{}{padding}  {}\n", line.source, line.text)
}

/// Returns the text of `pendevo logs` without `-f`: each line led by the log it came from,
/// aligned after the widest log name.
///
/// * `lines` - the lines, oldest first.
pub fn log_text(lines: &[LogEntry]) -> String {
    let width = lines
        .iter()
        .map(|line| line.source.chars().count())
        .max()
        .unwrap_or(0);
    lines.iter().map(|line| log_line(line, width)).collect()
}

/// Returns the text of `pendevo version`.
///
/// * `app` - the running app's hello, or `None` when it does not run.
pub fn version(app: Option<&Hello>) -> String {
    let mut text = format!(
        "pendevo command {} (protocol {})\n",
        env!("CARGO_PKG_VERSION"),
        pendevo_core::command_pipe::protocol::PROTOCOL
    );
    match app {
        Some(hello) => text.push_str(&format!(
            "PenDevo {} runs from {} (process {}{})\n",
            hello.version,
            hello.root.display(),
            hello.pid,
            if hello.loaded { "" } else { ", still loading" }
        )),
        None => text.push_str("PenDevo is not running.\n"),
    }
    text
}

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
                        and wait until it runs or fails
  stop [name]           Stop it and wait until it has stopped
  restart [name]        Restart it and wait until it runs again
  poweroff              Stop every project, database and service; PenDevo stays open
  launch [project]      Open a project in the browser
  logs [name]           The last log lines of a project, a database or a service
  exec -- <command>     Run a command in the project's environment, as in its terminal
  php ...               Run the project's PHP, Composer, npm or Node.js; everything
  composer ...          after the tool goes to it unchanged (pendevo php -v,
  npm ...               pendevo composer install, pendevo npm run build)
  node ...
  version               This command's version, and the running PenDevo's
  help [command]        This text, or one command's

  Without a name, a command acts on the project of the current folder
  (the project folder itself or any folder inside it).

Options:
  --all                 start, stop, restart: every project
  --timeout SECS        start, stop, restart, poweroff: how long to wait (default 120)
  -f, --follow          logs: keep printing new lines until Ctrl+C
  --tail N              logs: how many of the last lines to print first (default 100)
  --project NAME        exec, php, composer, npm, node: the project to run in, put
                        before the tool (pendevo --project shop php -v) or after exec
  --json                Print one JSON document on stdout instead of text

JSON (--json):
  {\"ok\": true, \"command\": \"start\", \"exit_code\": 0, \"result\": {...}}
  {\"ok\": false, \"command\", \"exit_code\", \"error\": {\"kind\", \"message\"}}
  start, stop, restart and poweroff add \"result\" to a failure too. logs -f --json
  prints one {\"time_ms\", \"source\", \"text\"} object per line. exec and the tools
  print the command's own output; --json only changes pendevo's own errors.
  pendevo help <command> shows a command's result.

When PenDevo is not running, the command opens it in the tray and waits until it
has loaded. Projects keep running after the command ends. No command ever asks
a question.

exec and the tools need no running PenDevo. They get the same PATH, PHPRC and
other variables as the project's terminal, run in the current folder when it is
inside the project (otherwise in the project folder), read the console's input,
stop on Ctrl+C, and end with the command's own exit code.

Exit codes:
  0  Done
  1  It did not work: a project did not start or stop in time, crashed, or
     PenDevo does not do this for it. The output says why and what to do.
  2  The command line is wrong
  3  PenDevo cannot be reached: it could not be opened, is still loading,
     is closing, or is another version
  4  Not found: no project, database or service has that name, or the
     current folder is not inside a project
  exec and the tools end with the command's own exit code once it has
  started; before that, pendevo's own codes above apply and it prints
  Error: and what went wrong

Examples (in a project folder):
  pendevo start                  Start this project and wait until it runs
  pendevo describe --json        Its URLs, ports, builds and database logins
  pendevo logs --tail 50         Its last 50 log lines
  pendevo php artisan migrate    Run artisan on the project's PHP
  pendevo stop --all             Stop every project
";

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
        "logs" | "log" => "logs",
        "exec" => "exec",
        "php" => "php",
        "composer" => "composer",
        "npm" => "npm",
        "node" => "node",
        "version" => "version",
        "help" => "help",
        _ => return None,
    };
    Some(topic)
}

/// The --json result of start, stop, restart and poweroff, and what a failure holds.
const CONTROL_RESULT: &str = "\
--json result: {\"action\", \"targets\": [{\"name\", \"kind\" (project, instance, service),
  \"ok\", \"status\", \"message\", \"url\", \"direct_url\", \"url_note\",
  \"log_lines\": [{\"time_ms\", \"source\", \"text\"}]}]}
Exit code 1 when a target did not get there: its message says why and what to do,
and log_lines holds the last lines of a crash.
";

/// Returns the help of one command: what it does, its options, its --json result and
/// examples.
///
/// * `topic` - the command's word, as [`help_topic`] returns it.
///
/// Returns the text; the general help for a word that is not a topic.
pub fn command_help(topic: &str) -> String {
    match topic {
        "list" => "\
pendevo list: projects, database instances, the Web proxy and Mailpit, with
status and URL.

Usage: pendevo list [--json]

--json result: {\"projects\": [{\"name\", \"status\", \"runtime\", \"url\", \"folder\"}],
  \"instances\": [{\"name\", \"engine\", \"version\", \"port\", \"status\", \"url\"}],
  \"services\": [{\"name\" (proxy, mailpit), \"status\", \"version\", \"port\",
  \"https_port\", \"url\"}]}
A status is running, starting, stopping, stopped or crashed; a project can also
be not_set_up or in_terminal, a service not_installed.

Examples:
  pendevo list
  pendevo list --json
"
        .to_owned(),
        "describe" => "\
pendevo describe: a project's URLs, ports, builds, linked databases with their
user and password, and log files.

Usage: pendevo describe [project] [--json]
  Without a project: the project of the current folder.

--json result: {\"name\", \"status\", \"error\", \"folder\", \"web_root\", \"runtime\",
  \"urls\", \"direct_url\", \"url_note\", \"local_url\", \"share_url\",
  \"ports\": [{\"role\", \"port\"}],
  \"builds\": [{\"component\", \"version\", \"folder\"}], \"start_with\",
  \"databases\": [{\"instance\", \"engine\", \"version\", \"status\", \"host\", \"port\",
  \"user\", \"password\", \"databases\", \"url\"}], \"log_folder\",
  \"logs\": [{\"process\", \"label\", \"path\"}]}
url_note says why the urls do not answer and what to open instead, when the Web
proxy is not installed or not running; otherwise it is null.

Examples:
  pendevo describe
  pendevo describe shop --json
"
        .to_owned(),
        "start" | "stop" | "restart" => control_help(topic),
        "poweroff" => format!(
            "\
pendevo poweroff: stop every project, database instance and service, and wait
until they have stopped. PenDevo stays open in the tray.

Usage: pendevo poweroff [--timeout SECS] [--json]
  --timeout SECS   how long to wait (default 120)

{CONTROL_RESULT}
Example:
  pendevo poweroff
"
        ),
        "launch" => "\
pendevo launch: open a project's address in the default browser.

Usage: pendevo launch [project] [--json]
  Without a project: the project of the current folder.

--json result: {\"url\"}

Examples:
  pendevo launch
  pendevo launch shop
"
        .to_owned(),
        "logs" => "\
pendevo logs: the last log lines of a project, a database instance or a service
(proxy, mailpit).

Usage: pendevo logs [name] [--tail N] [-f] [--json]
  Without a name: the project of the current folder.
  --tail N        how many of the last lines to print (default 100)
  -f, --follow    then keep printing new lines until Ctrl+C (exit code 0)

--json result: {\"lines\": [{\"time_ms\", \"source\", \"text\"}]}, oldest first.
With -f --json: one {\"time_ms\", \"source\", \"text\"} object per line instead.

Examples:
  pendevo logs --tail 20
  pendevo logs mysql-8.4 -f
"
        .to_owned(),
        "exec" => "\
pendevo exec: run a command in a project's environment, as in its terminal: its
PHP, Node.js and Composer first on PATH, PHPRC, and the variables of its
Environment tab. Needs no running PenDevo.

Usage: pendevo exec [--project NAME] [--] <command> [arguments]
  Without --project: the project of the current folder. The command runs in the
  current folder when it is inside the project, otherwise in the project folder.
  It reads the console's input, stops on Ctrl+C, and pendevo ends with its exit
  code. --json only changes pendevo's own errors.

Examples:
  pendevo exec -- php artisan migrate --force
  pendevo exec --project shop -- composer install
  pendevo exec -- git status
"
        .to_owned(),
        "php" | "composer" | "npm" | "node" => "\
pendevo php, composer, npm, node: run the project's PHP, Composer, npm or
Node.js. Everything after the tool goes to it unchanged, so pendevo php --help
shows PHP's own help. Works like exec: the project of the current folder, its
environment, and the tool's own exit code. Needs no running PenDevo.

Usage: pendevo [--project NAME] php|composer|npm|node [arguments]

Examples:
  pendevo php -v
  pendevo composer require laravel/sanctum
  pendevo --project shop npm run build
"
        .to_owned(),
        "version" => "\
pendevo version: this command's version, and the version, process ID and
folder of the running PenDevo. Does not open PenDevo.

Usage: pendevo version [--json]

--json result: {\"command_version\", \"protocol\", \"app\": {\"version\", \"pid\",
  \"root\", \"loaded\", \"load_failed\", \"protocol\"} or null when PenDevo is not running}
"
        .to_owned(),
        "help" => "\
pendevo help: every command, or one command's options, --json result and
examples.

Usage: pendevo help [command]
       pendevo <command> --help
"
        .to_owned(),
        _ => HELP.to_owned(),
    }
}

/// Returns the help of start, stop or restart.
///
/// * `word` - `start`, `stop` or `restart`.
fn control_help(word: &str) -> String {
    let (what, note) = match word {
        "start" => (
            "start a project, a database instance or a service, and wait until it\nruns or fails",
            "A project starts the instances in its Start with first, and the Web proxy\nwhen it is installed but stopped. Without the Web proxy the project still runs\non its own port: the output names that address (direct_url, url_note).\n",
        ),
        "stop" => (
            "stop a project, a database instance or a service, and wait until it\nhas stopped",
            "Stopping a project leaves its database instances running; pendevo poweroff\nstops everything.\n",
        ),
        _ => (
            "restart a project, a database instance or a service, and wait until it\nruns again",
            "A stopped one is started.\n",
        ),
    };
    format!(
        "\
pendevo {word}: {what}.

Usage: pendevo {word} [name | --all] [--timeout SECS] [--json]
  Without a name: the project of the current folder. A name can be a project, a
  database instance or a service (proxy, mailpit); pendevo list shows them.
  --all            every project
  --timeout SECS   how long to wait (default 120)
{note}
{CONTROL_RESULT}
Examples:
  pendevo {word}
  pendevo {word} shop --json
  pendevo {word} mysql-8.4 --timeout 300
  pendevo {word} --all
"
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pendevo_core::command_pipe::protocol::{
        BuildUse, InstanceSummary, LinkedDatabase, LogPath, PortUse, ProjectSummary,
        ServiceSummary, TargetOutcome,
    };

    use super::*;

    #[test]
    fn a_table_aligns_its_columns_without_trailing_spaces() {
        let rows = vec![
            vec!["shop".to_owned(), "running".to_owned(), "-".to_owned()],
            vec!["blog-admin".to_owned(), "stopped".to_owned(), String::new()],
        ];
        assert_eq!(
            table(&["NAME", "STATUS", "URL"], &rows),
            "NAME        STATUS   URL\n\
             shop        running  -\n\
             blog-admin  stopped\n"
        );
    }

    fn sample_list() -> List {
        List {
            projects: vec![ProjectSummary {
                name: "shop".to_owned(),
                status: "not_set_up".to_owned(),
                runtime: "php".to_owned(),
                url: "http://shop.localhost/".to_owned(),
                folder: PathBuf::from("D:\\www\\shop"),
            }],
            instances: vec![InstanceSummary {
                name: "mysql-8.4".to_owned(),
                engine: "MySQL".to_owned(),
                version: "8.4.3".to_owned(),
                port: 3306,
                status: "running".to_owned(),
                url: "mysql://root@127.0.0.1:3306".to_owned(),
            }],
            services: vec![
                ServiceSummary {
                    name: "proxy".to_owned(),
                    status: "running".to_owned(),
                    version: Some("1.30.8".to_owned()),
                    port: 80,
                    https_port: Some(443),
                    url: None,
                },
                ServiceSummary {
                    name: "mailpit".to_owned(),
                    status: "not_installed".to_owned(),
                    version: None,
                    port: 1025,
                    https_port: None,
                    url: None,
                },
            ],
        }
    }

    #[test]
    fn the_list_shows_projects_databases_and_services() {
        assert_eq!(
            list(&sample_list()),
            "Projects\n\
             NAME  STATUS      RUNTIME  URL                     FOLDER\n\
             shop  not set up  php      http://shop.localhost/  D:\\www\\shop\n\
             \n\
             Databases\n\
             NAME       ENGINE       PORT  STATUS   URL\n\
             mysql-8.4  MySQL 8.4.3  3306  running  mysql://root@127.0.0.1:3306\n\
             \n\
             Services\n\
             NAME     VERSION  PORT     STATUS         URL\n\
             proxy    1.30.8   80, 443  running        -\n\
             mailpit  -        1025     not installed  -\n"
        );
        let empty = List::default();
        let text = list(&empty);
        assert!(text.contains("No projects yet"), "{text}");
        assert!(text.contains("No database instances yet"), "{text}");
    }

    #[test]
    fn describe_shows_urls_ports_builds_databases_and_logs() {
        let details = ProjectDetails {
            name: "shop".to_owned(),
            status: "running".to_owned(),
            error: None,
            folder: PathBuf::from("D:\\www\\shop"),
            web_root: PathBuf::from("D:\\www\\shop\\public"),
            runtime: "php".to_owned(),
            urls: vec![
                "http://shop.localhost/".to_owned(),
                "http://admin.shop.localhost/".to_owned(),
            ],
            direct_url: "http://127.0.0.1:18080/".to_owned(),
            url_note: None,
            local_url: None,
            share_url: None,
            ports: vec![
                PortUse {
                    role: "web server".to_owned(),
                    port: 18080,
                },
                PortUse {
                    role: "php-cgi".to_owned(),
                    port: 19100,
                },
            ],
            builds: vec![
                BuildUse {
                    component: "PHP".to_owned(),
                    version: "8.4.28".to_owned(),
                    folder: Some(PathBuf::from("D:\\PenDevo\\data\\bin\\php\\8.4.28")),
                },
                BuildUse {
                    component: "Nginx".to_owned(),
                    version: "1.30.8".to_owned(),
                    folder: None,
                },
            ],
            start_with: vec!["mysql-8.4".to_owned()],
            databases: vec![LinkedDatabase {
                instance: "mysql-8.4".to_owned(),
                engine: Some("MySQL".to_owned()),
                version: Some("8.4.3".to_owned()),
                status: "running".to_owned(),
                host: "127.0.0.1".to_owned(),
                port: Some(3306),
                user: Some("root".to_owned()),
                password: Some("secret".to_owned()),
                databases: vec!["shop".to_owned()],
                url: Some("mysql://root:secret@127.0.0.1:3306".to_owned()),
            }],
            log_folder: PathBuf::from("D:\\PenDevo\\data\\logs\\shop"),
            logs: vec![LogPath {
                process: "nginx".to_owned(),
                label: "errors".to_owned(),
                path: PathBuf::from("D:\\PenDevo\\data\\logs\\shop\\nginx-error.log"),
            }],
        };
        assert_eq!(
            describe(&details),
            "Project     shop\n\
             Status      running\n\
             Runtime     php\n\
             URLs        http://shop.localhost/\n\
             \x20           http://admin.shop.localhost/\n\
             Direct URL  http://127.0.0.1:18080/\n\
             Folder      D:\\www\\shop\n\
             Web root    D:\\www\\shop\\public\n\
             Ports       18080 (web server)\n\
             \x20           19100 (php-cgi)\n\
             Start with  mysql-8.4\n\
             Log folder  D:\\PenDevo\\data\\logs\\shop\n\
             \n\
             Builds\n\
             COMPONENT  VERSION  FOLDER\n\
             PHP        8.4.28   D:\\PenDevo\\data\\bin\\php\\8.4.28\n\
             Nginx      1.30.8   not installed\n\
             \n\
             Databases\n\
             Instance   mysql-8.4\n\
             Engine     MySQL 8.4.3\n\
             Status     running\n\
             Host       127.0.0.1:3306\n\
             User       root\n\
             Password   secret\n\
             Databases  shop\n\
             URL        mysql://root:secret@127.0.0.1:3306\n\
             \n\
             Logs\n\
             PROCESS  LOG     PATH\n\
             nginx    errors  D:\\PenDevo\\data\\logs\\shop\\nginx-error.log\n"
        );
    }

    #[test]
    fn a_failed_start_shows_why_and_the_last_log_lines() {
        let outcome_answer = ControlOutcome {
            action: "start".to_owned(),
            targets: vec![TargetOutcome {
                name: "shop".to_owned(),
                kind: TargetKind::Project,
                ok: false,
                status: "crashed".to_owned(),
                message: "shop crashed. Fix it and run `pendevo start shop` again.".to_owned(),
                url: None,
                direct_url: None,
                url_note: None,
                log_lines: vec![
                    LogEntry {
                        time_ms: 1,
                        source: "nginx".to_owned(),
                        text: "bind() failed".to_owned(),
                    },
                    LogEntry {
                        time_ms: 2,
                        source: "php-cgi".to_owned(),
                        text: "ready".to_owned(),
                    },
                ],
            }],
        };
        assert_eq!(
            outcome(&outcome_answer),
            "NAME  KIND     STATUS   URL\n\
             shop  project  crashed  -\n\
             \n\
             shop crashed. Fix it and run `pendevo start shop` again.\n\
             Last log lines of shop:\n\
             \x20 nginx    bind() failed\n\
             \x20 php-cgi  ready\n"
        );
        let nothing = ControlOutcome {
            action: "poweroff".to_owned(),
            targets: Vec::new(),
        };
        assert_eq!(outcome(&nothing), "Nothing was running.\n");
    }

    #[test]
    fn a_started_project_without_the_proxy_says_which_address_answers() {
        let note = "http://shop.localhost/ needs the Web proxy, which is not installed; open \
                    http://127.0.0.1:18080/ instead, or install the Web proxy on PenDevo's \
                    Components page.";
        let started = ControlOutcome {
            action: "start".to_owned(),
            targets: vec![TargetOutcome {
                name: "shop".to_owned(),
                kind: TargetKind::Project,
                ok: true,
                status: "running".to_owned(),
                message: "shop is running.".to_owned(),
                url: Some("http://shop.localhost/".to_owned()),
                direct_url: Some("http://127.0.0.1:18080/".to_owned()),
                url_note: Some(note.to_owned()),
                log_lines: Vec::new(),
            }],
        };
        assert_eq!(
            outcome(&started),
            format!(
                "NAME  KIND     STATUS   URL\n\
                 shop  project  running  http://shop.localhost/\n\
                 \n\
                 {note}\n"
            )
        );
    }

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
            "php", "composer", "npm", "node", "version", "help",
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
            "list", "describe", "start", "stop", "restart", "poweroff", "launch", "logs",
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
}
