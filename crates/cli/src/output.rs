//! What the `pendevo` command prints for people (roadmap 22.2, 22.3): short aligned tables and
//! plain text, no colours.

use pendevo_core::command_pipe::protocol::{
    BackupList, ControlOutcome, CreateChoices, CreatePlan, DatabaseList, DatabaseTaskOutcome,
    Hello, List, LogEntry, NewDatabase, ProjectConfig, ProjectDetails, TargetKind,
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

/// Returns a size in bytes as people read it: `512 B`, `12 KB`, `1.5 MB`, `2.0 GB`.
///
/// * `bytes` - the size.
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    // Tenths of the unit, in whole numbers, so no float is needed.
    let mut tenths = bytes.saturating_mul(10) / 1024;
    let mut unit = 0;
    while tenths >= 10 * 1024 && unit + 1 < UNITS.len() {
        tenths /= 1024;
        unit += 1;
    }
    if tenths >= 100 {
        format!("{} {}", tenths / 10, UNITS[unit])
    } else {
        format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit])
    }
}

/// Returns the text of `pendevo db list`: each instance, then its databases or why there is
/// no list.
///
/// * `list` - the list answer.
pub fn database_list(list: &DatabaseList) -> String {
    if list.instances.is_empty() {
        return "No MySQL, MariaDB, PostgreSQL or MongoDB instances yet. Add one on PenDevo's \
                Databases page.\n"
            .to_owned();
    }
    let mut text = String::new();
    for (index, instance) in list.instances.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        text.push_str(&format!(
            "{} ({} {}, port {}): {}\n",
            instance.name,
            instance.engine,
            instance.version,
            instance.port,
            status_text(&instance.status)
        ));
        if let Some(note) = &instance.note {
            text.push_str(note);
            text.push('\n');
        } else if instance.databases.is_empty() {
            text.push_str("No databases yet. Create one with `pendevo db create NAME`.\n");
        } else {
            let rows: Vec<Vec<String>> = instance
                .databases
                .iter()
                .map(|database| vec![database.name.clone(), size_text(database.size_bytes)])
                .collect();
            text.push_str(&table(&["DATABASE", "SIZE"], &rows));
        }
    }
    text
}

/// Returns the text of `pendevo db create`: what was done, how to connect, and the `.env`
/// lines of Copy .env.
///
/// * `created` - the new database.
pub fn new_database(created: &NewDatabase) -> String {
    let mut text = format!("{}\n\n", created.message);
    text.push_str(&pairs(&[
        (
            "Instance",
            format!("{} ({})", created.instance, created.engine),
        ),
        ("Host", created.host.clone()),
        ("Port", created.port.to_string()),
        ("Database", created.database.clone()),
        ("User", or_dash(created.user.clone())),
        ("Password", or_dash(created.password.clone())),
        ("URL", created.url.clone()),
    ]));
    text.push_str("\n.env lines (as Copy .env gives them):\n");
    text.push_str(&created.env_lines);
    if !created.env_lines.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Returns the text of `pendevo db drop`, `backup`, `import`, `export` and `restore`: what
/// was done, the warnings, and the commands that undo it.
///
/// * `outcome` - what was done.
pub fn database_task(outcome: &DatabaseTaskOutcome) -> String {
    let mut text = format!("{}\n", outcome.message);
    for warning in &outcome.warnings {
        text.push_str(&format!("Warning: {warning}\n"));
    }
    for (index, command) in outcome.undo.iter().enumerate() {
        let lead = if index == 0 { "To undo:" } else { "        " };
        text.push_str(&format!("{lead} {command}\n"));
    }
    text
}

/// Returns a backup's kind as `pendevo db backups` shows it.
///
/// * `kind` - the kind from the JSON: `manual`, `before_drop`, `before_import` or
///   `before_restore`.
fn backup_kind(kind: Option<&str>) -> &'static str {
    match kind {
        Some("manual") => "Manual",
        Some("before_drop") => "Before drop",
        Some("before_import") => "Before import",
        Some("before_restore") => "Before restore",
        _ => "-",
    }
}

/// Returns the text of `pendevo db backups`: the folder, then one row per backup, newest
/// first.
///
/// * `list` - the backups.
pub fn backups(list: &BackupList) -> String {
    let mut text = format!(
        "Backups of {} ({}) in {}\n",
        list.database.as_deref().unwrap_or("every database"),
        list.instance,
        list.folder.display()
    );
    if list.backups.is_empty() {
        let what = list.database.as_deref().unwrap_or("any database");
        text.push_str(&format!(
            "No backups of {what} yet. Make one with `pendevo db backup NAME`.\n"
        ));
        return text;
    }
    let all = list.database.is_none();
    let rows: Vec<Vec<String>> = list
        .backups
        .iter()
        .map(|backup| {
            let mut row = Vec::new();
            if all {
                row.push(backup.database.clone());
            }
            row.push(backup.time.clone());
            row.push(backup_kind(backup.kind.as_deref()).to_owned());
            row.push(size_text(backup.size_bytes));
            row.push(backup.path.display().to_string());
            row
        })
        .collect();
    let headers: &[&str] = if all {
        &["DATABASE", "TIME", "KIND", "SIZE", "PATH"]
    } else {
        &["TIME", "KIND", "SIZE", "PATH"]
    };
    text.push_str(&table(headers, &rows));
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
/// Returns a choice with where it came from: `8.4.15  (--php)`.
///
/// * `value` - the value as shown.
/// * `from` - where it came from.
fn with_from(value: &str, from: &str) -> String {
    let value = if value.is_empty() { "-" } else { value };
    format!("{value}  ({from})")
}

/// Returns the text of `pendevo create`: each choice with where it came from, the
/// warnings, what was done and what to run next.
///
/// * `plan` - the answer.
pub fn created(plan: &CreatePlan) -> String {
    let mut rows: Vec<(&str, String)> = vec![
        ("Name", with_from(&plan.name.value, &plan.name.from)),
        (
            "Folder",
            with_from(&plan.folder.value.display().to_string(), &plan.folder.from),
        ),
        (
            "Template",
            with_from(&plan.template.value, &plan.template.from),
        ),
    ];
    let holds = match plan.folder_kind.as_str() {
        "php" => "PHP code".to_owned(),
        "node" | "bun" => match &plan.framework {
            Some(framework) => format!("a {framework} app"),
            None => "a JavaScript app".to_owned(),
        },
        "static" => "static HTML".to_owned(),
        _ => "nothing yet (the template creates the files)".to_owned(),
    };
    rows.push(("Folder has", holds));
    rows.push((
        "Runtime",
        with_from(&plan.runtime.value, &plan.runtime.from),
    ));
    let mut build_rows: Vec<(String, String)> = Vec::new();
    for build in &plan.builds {
        let mut from = build.from.clone();
        if build.download {
            match build.size_bytes {
                Some(size) => from.push_str(&format!(", download {}", size_text(size))),
                None => from.push_str(", download"),
            }
        }
        build_rows.push((build.component.clone(), with_from(&build.version, &from)));
    }
    for (component, text) in &build_rows {
        rows.push((component.as_str(), text.clone()));
    }
    rows.push(("Domain", with_from(&plan.domain.value, &plan.domain.from)));
    rows.push(("URL", plan.url.clone()));
    let port = match plan.port.value {
        Some(port) => port.to_string(),
        None => "auto".to_owned(),
    };
    rows.push(("Port", with_from(&port, &plan.port.from)));
    let root = if plan.web_root.value.is_empty() {
        "the folder itself".to_owned()
    } else {
        plan.web_root.value.clone()
    };
    rows.push(("Web root", with_from(&root, &plan.web_root.from)));
    rows.push((
        "Install",
        if plan.install.is_empty() {
            "-".to_owned()
        } else {
            plan.install.join("\n")
        },
    ));
    rows.push((
        "Processes",
        with_from(&plan.processes.value.join("\n"), &plan.processes.from),
    ));
    rows.push((
        "Start with",
        with_from(&plan.start_with.value.join(", "), &plan.start_with.from),
    ));
    let mut text = pairs(&rows);
    for warning in &plan.warnings {
        text.push_str(&format!("Warning: {warning}\n"));
    }
    text.push('\n');
    text.push_str(&plan.message);
    text.push('\n');
    if !plan.next.is_empty() {
        text.push_str(&format!("Next: {}\n", plan.next.join(", then ")));
    }
    text
}

/// Returns the text of `pendevo create --list`.
///
/// * `choices` - the answer.
pub fn create_choices(choices: &CreateChoices) -> String {
    let templates: Vec<Vec<String>> = choices
        .templates
        .iter()
        .map(|template| {
            vec![
                template.word.clone(),
                template.label.clone(),
                match template.runtime.as_str() {
                    "php" => "PHP".to_owned(),
                    "js" => "Node.js or Bun".to_owned(),
                    _ => "PHP, Node.js or Bun".to_owned(),
                },
            ]
        })
        .collect();
    let mut text = String::from("Templates (--template)\n");
    text.push_str(&table(&["WORD", "TEMPLATE", "RUNS ON"], &templates));
    text.push_str("\nBuilds\n");
    let builds: Vec<Vec<String>> = choices
        .builds
        .iter()
        .map(|build| {
            let list = |versions: &[String]| {
                if versions.is_empty() {
                    "-".to_owned()
                } else {
                    versions.join(", ")
                }
            };
            vec![
                build.component.clone(),
                build.default.clone().unwrap_or_else(|| "-".to_owned()),
                list(&build.installed),
                list(&build.downloadable),
            ]
        })
        .collect();
    text.push_str(&table(
        &["COMPONENT", "DEFAULT", "INSTALLED", "DOWNLOAD"],
        &builds,
    ));
    text.push_str(&format!(
        "\nProjects folder  {}\n",
        choices.projects_folder.display()
    ));
    text.push_str(&format!(
        "Instances        {}\n",
        if choices.instances.is_empty() {
            "-".to_owned()
        } else {
            choices.instances.join(", ")
        }
    ));
    text
}

/// Returns the text of `pendevo config`.
///
/// * `config` - the answer.
pub fn config(config: &ProjectConfig) -> String {
    let mut text = String::new();
    if let Some(message) = &config.message {
        text.push_str(message);
        text.push_str("\n\n");
    }
    let mut rows: Vec<(&str, String)> = vec![
        ("Project", config.name.clone()),
        ("Status", status_text(&config.status)),
        ("Folder", config.folder.display().to_string()),
        (
            "Web root",
            if config.web_root.is_empty() {
                "the folder itself".to_owned()
            } else {
                config.web_root.clone()
            },
        ),
        ("Runtime", config.runtime.clone()),
    ];
    let builds: Vec<String> = config
        .builds
        .iter()
        .map(|build| {
            let missing = if build.folder.is_none() {
                " (not installed)"
            } else {
                ""
            };
            format!("{} {}{missing}", build.component, build.version)
        })
        .collect();
    rows.push(("Builds", builds.join("\n")));
    if let Some(server) = &config.web_server {
        rows.push(("Web server", server.clone()));
    }
    rows.push(("Domain", config.domain.clone()));
    if !config.aliases.is_empty() {
        rows.push(("Aliases", config.aliases.join(", ")));
    }
    rows.push(("URL", config.url.clone()));
    rows.push(("Port", config.port.to_string()));
    rows.push((
        "Start with",
        if config.start_with.is_empty() {
            "-".to_owned()
        } else {
            config.start_with.join(", ")
        },
    ));
    rows.push((
        "Start on open",
        if config.start_on_open { "on" } else { "off" }.to_owned(),
    ));
    rows.push((
        "Install",
        if config.install.is_empty() {
            "-".to_owned()
        } else {
            config.install.join("\n")
        },
    ));
    rows.push((
        "Processes",
        if config.processes.is_empty() {
            "-".to_owned()
        } else {
            config.processes.join("\n")
        },
    ));
    text.push_str(&pairs(&rows));
    text
}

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
  create                Add the current folder as a project, or create one from a
                        template (--template); --dry-run shows the choices first
  config [project]      Print a project's settings, or change its PHP, Node.js,
                        Bun, web server, domain, port, Start with or command
  delete [project]      Delete a project from PenDevo (--yes); its code folder and
                        databases are kept
  exec -- <command>     Run a command in the project's environment, as in its terminal
  php ...               Run the project's PHP, Composer, npm, npx, Node.js, Bun or
  composer ...          bunx; everything after the tool goes to it unchanged
  npm ... npx ...       (pendevo php -v, pendevo composer install, pendevo npm run
  node ...              build). Outside a project: the Settings > Defaults builds,
  bun ... bunx ...      or --php, --node, --bun VERSION
  db <command>          Databases: list, create, drop, backup, backups, restore,
                        import and export on the MySQL, MariaDB, PostgreSQL and
                        MongoDB instances
                        (pendevo help db)
  version               This command's version, and the running PenDevo's
  help [command]        This text, or one command's

  Without a name, a command acts on the project of the current folder
  (the project folder itself or any folder inside it).

Options:
  --all                 start, stop, restart: every project
  --timeout SECS        start, stop, restart, poweroff: how long to wait (default 120)
  -f, --follow          logs: keep printing new lines until Ctrl+C
  --tail N              logs: how many of the last lines to print first (default 100)
  --project NAME        exec and the tools: the project to run in, put before the
                        tool (pendevo --project shop php -v) or after exec
  --php, --node, --bun VERSION
                        exec and the tools: run outside a project on these builds
                        (8.3 is the newest installed 8.3.x)
  --instance NAME       db: the database instance (default: the only one in the
                        Start with of the current folder's project)
  --yes                 delete, db drop, db restore, db import --drop-tables,
                        db backups --delete: do it (nothing is changed without it)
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
stop on Ctrl+C, and end with the command's own exit code. Outside every project
they run in the current folder on the Settings > Defaults builds.

A framework without a template (Astro, SvelteKit, Remix, Symfony, ...):
scaffold it with its own tool, then add the folder:
  pendevo npm create astro@latest blog     (or pendevo composer create-project
  cd blog                                   symfony/skeleton shop)
  pendevo create --dry-run                 check the choices, then
  pendevo create

Exit codes:
  0  Done
  1  It did not work: a project did not start or stop in time, crashed, or
     PenDevo does not do this for it. The output says why and what to do.
  2  The command line is wrong
  3  PenDevo cannot be reached: it could not be opened, is still loading,
     is closing, or is another version
  4  Not found: no project, database or service has that name, the
     current folder is not inside a project, or a version is neither
     installed nor in PenDevo's catalog (the output names the nearest)
  exec and the tools end with the command's own exit code once it has
  started; before that, pendevo's own codes above apply and it prints
  Error: and what went wrong

Examples (in a project folder):
  pendevo start                  Start this project and wait until it runs
  pendevo describe --json        Its URLs, ports, builds and database logins
  pendevo logs --tail 50         Its last 50 log lines
  pendevo php artisan migrate    Run artisan on the project's PHP
  pendevo db create shop --user shop   A database and a user, with .env lines
  pendevo config --php 8.3       Switch this project to the newest PHP 8.3
  pendevo stop --all             Stop every project
  pendevo create --dry-run       (in a folder that is not a project yet) what
                                 adding it would choose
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
        "npx" => "npx",
        "node" => "node",
        "bun" => "bun",
        "bunx" => "bunx",
        "create" | "new" => "create",
        "config" => "config",
        "delete" => "delete",
        "version" => "version",
        "help" => "help",
        "db" | "database" | "databases" => "db",
        "db list" | "db ls" => "db list",
        "db create" => "db create",
        "db drop" => "db drop",
        "db backup" => "db backup",
        "db import" => "db import",
        "db export" => "db export",
        "db backups" => "db backups",
        "db restore" => "db restore",
        _ => return None,
    };
    Some(topic)
}

/// Returns the template words `--template` takes, for the create help.
fn template_words() -> String {
    let words: Vec<&str> = pendevo_core::templates::choices::TEMPLATES
        .iter()
        .map(|template| pendevo_core::templates::choices::template_word(*template))
        .collect();
    words.join(", ")
}

/// The --json result of start, stop, restart and poweroff, and what a failure holds.
const CONTROL_RESULT: &str = "\
--json result: {\"action\", \"targets\": [{\"name\", \"kind\" (project, instance, service),
  \"ok\", \"status\", \"message\", \"url\", \"direct_url\", \"url_note\",
  \"log_lines\": [{\"time_ms\", \"source\", \"text\"}]}]}
Exit code 1 when a target did not get there: its message says why and what to do,
and log_lines holds the last lines of a crash.
";

/// How a db command picks its instance, for the db help texts.
const DB_TARGET: &str =
    "  --instance I     the instance; without it, the only MySQL, MariaDB, PostgreSQL
                   or MongoDB instance in the Start with of the current folder's
                   project (pendevo db list shows the instances)
  --timeout SECS   how long to wait (default 120); the work goes on in PenDevo
                   after that, and the exit code is 1
";

/// The --json result of db drop, backup, import, export and restore.
const DB_TASK_RESULT: &str = "\
--json result: {\"action\", \"instance\", \"database\", \"message\", \"backup\", \"file\",
  \"undo\", \"warnings\"}
backup is the backup PenDevo made; file is the file imported, exported or
restored; undo lists the commands that undo a drop, an import or a restore;
warnings name running projects that start with the instance.
";

/// What PenDevo does before it replaces or drops a database, for the help of db drop,
/// restore and import (roadmap 22.7a).
const DB_SAFETY: &str = "\
Before anything is changed, PenDevo checks the free disk space and the file
(a whole gzip, the right engine's dump), backs the database up and reads the
backup back whole, and loads the file into a temporary <name>__restore_check
database (not with --quick). A load that fails puts the backup back. The last 5
safety backups of each database are kept (pendevo db backups lists them).
AI tools: run this only when the user asked for it.
";

/// The help of `pendevo db` itself.
const DB_HELP: &str = "\
pendevo db: the databases of PenDevo's MySQL, MariaDB, PostgreSQL and MongoDB
instances. Each command does what the Databases page does and waits until it is
done. Redis and Meilisearch have no databases here.

Usage: pendevo db <command> [arguments] [options]
       pendevo help db <command>

Commands:
  list [instance]          Databases of each instance, with their size
  create <name>            Create a database (and a user); print the connection
                           details and .env lines
  drop <name> --yes        Back a database up, then drop it
  backup <name>            Back a database up; print the backup file
  backups [name]           PenDevo's backups: time, kind, size and path;
                           --delete FILE --yes deletes one
  restore <name> --latest|<file> --yes
                           Replace a database with a backup (a safety
                           backup is made first)
  import <name> <file>     Import a dump (a backup is made first)
  export <name> <file>     Write a backup of a database to a file

  Without --instance, the commands use the only database instance in the
  Start with of the current folder's project.

  AI tools: restore, drop, or import with --drop-tables only when the user
  asked for it. Each needs --yes, and PenDevo backs the database up first.

  Database versions: an instance moves to a newer build of the same version
  line (MySQL 8.4.3 to 8.4.6) in its Config on PenDevo's Databases page. To
  another line (8.0 to 8.4), add a new instance of that version, then export
  each database from the old one and import it into the new one.

Examples (in a project folder):
  pendevo db create shop --user shop
  pendevo db import shop dumps\\shop.sql.gz --drop-tables --yes
  pendevo db restore shop --latest --yes
  pendevo db export shop shop.sql.gz
";

/// Returns the character sets offered with their default collations, for the help.
fn charset_choices() -> String {
    let sets: Vec<&str> = pendevo_core::databases::create::CHARSETS
        .iter()
        .map(|(name, _)| *name)
        .collect();
    format!("{} (default utf8mb4)", sets.join(" or "))
}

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
        "create" => format!(
            "\
pendevo create: add a folder as a project (Existing folder), or create a new
project from a template, with the choices of PenDevo's New project. The command
is the user's action: builds it needs that are not installed are downloaded
first, as in New project.

Usage: pendevo create [--dry-run] [options]
       pendevo create --list [--json]
  Without --template: the current folder (or --folder) as it is. PHP code
  (composer.json or .php files) runs on PHP; a package.json app on Node.js (Bun
  with a Bun lockfile) with its dev or start script; HTML files are served as
  static files. A Python, Go, Ruby, Rust, Java or .NET folder is refused (exit 1),
  and so is a package.json without a dev or start script unless --command is
  given. An unknown framework is created with a warning: the app must listen on
  the port in the PORT variable.
  --template T      {templates}; the folder
                    (default <projects folder>\\<name>) must be empty or new
  --name N          the project name (default: from the folder's name)
  --folder F        the project folder, full or from the current folder
  --php V           PHP version: 8.3 is the newest 8.3.x installed, else the
                    newest 8.3.x in the catalog (downloaded); default: Settings
                    > Defaults, else the newest
  --web-server K    apache (default) or nginx, with a version: nginx@1.28
  --node V          Node.js: of a PHP project (none for none), or of a Node.js
                    project
  --js node|bun [V] run on Node.js or Bun, with a version: --js bun 1.3
  --bun V           run on Bun of this version
  --domain D        the domain (default <name>.<suffix>)
  --port P          the backend or app port (default: a free one)
  --start-with A,B  database instances started with it (none for none);
                    Joomla, WordPress and Laravel get the first MySQL or MariaDB
  --command C       the app's start command; {{port}} is replaced with its port
  --web-root R      the served folder inside the project folder (public)
  --vite react|vue  the Vite template's framework (default react)
  --dry-run         print the choices and where each came from; create nothing
  --list            the templates, the builds (installed, to download, default)
                    and the projects folder
  --timeout SECS    how long to wait for downloads and the template (default
                    {create_timeout})

A version that is neither installed nor in the catalog is refused (exit 4) with
the nearest versions PenDevo has. AI tools: use an installed build the repo
allows first, then one to download; adding a build by hand (the steps are in
the message) needs the user's yes.

A framework without a template (Astro, SvelteKit, Remix, Symfony, ...):
scaffold it with its own tool in a new folder, then run pendevo create in it:
  pendevo npm create astro@latest blog
  pendevo npx sv create app
  pendevo composer create-project symfony/skeleton shop

--json result: {{\"created\", \"name\", \"folder\", \"template\", \"runtime\",
  \"domain\", \"port\", \"web_root\", \"processes\", \"start_with\" (each {{\"value\",
  \"from\"}}: from is --php, default, folder, template, ...), \"folder_kind\" (php,
  node, bun, static, new), \"framework\", \"builds\": [{{\"component\", \"version\",
  \"download\", \"size_bytes\", \"from\"}}], \"url\", \"install\", \"warnings\",
  \"message\", \"next\"}}
With --list: {{\"templates\": [{{\"word\", \"label\", \"runtime\"}}], \"projects_folder\",
  \"builds\": [{{\"component\", \"installed\", \"downloadable\", \"default\"}}],
  \"instances\"}}

Examples:
  pendevo create --dry-run
  pendevo create --php 8.3 --web-server nginx
  pendevo create --template laravel --name shop --start-with mariadb-11.8
  pendevo create --command \"node server.js\"
",
            templates = template_words(),
            create_timeout = crate::args::DEFAULT_CREATE_TIMEOUT_SECS
        ),
        "config" => format!(
            "\
pendevo config: print a project's settings, or change them as Save in PenDevo
does. An installed build switches at once and a running project restarts only
what changed; a build in the catalog is downloaded first; a version that is
neither installed nor in the catalog is refused (exit 4) with the nearest ones.

Usage: pendevo config [project] [options] [--json]
  Without a project: the project of the current folder. Without options: print.
  --php V              PHP version (8.3 is the newest 8.3.x)
  --node V             Node.js: of a PHP project (none for none), or switch a
                       Node.js or Bun project to Node.js
  --bun V              switch a Node.js or Bun project to Bun
  --web-server K[@V]   apache or nginx, with a version: nginx@1.28
  --domain D           the domain
  --port P             the backend or app port
  --start-with A,B     the database instances it starts with (none for none)
  --start-on-open on|off  start it when PenDevo opens
  --command C          the app's start command ({{port}} is its port; empty
                       removes it)
  --timeout SECS       how long to wait for downloads and the restart (default
                       {create_timeout})

Database versions: a database instance moves to a newer build of the same
version line (MySQL 8.4.3 to 8.4.6) in its Config on PenDevo's Databases page.
To another line (8.0 to 8.4), add a new instance of that version, then
pendevo db export from the old one and pendevo db import into the new one.

--json result: {{\"name\", \"status\", \"folder\", \"web_root\", \"runtime\",
  \"builds\": [{{\"component\", \"version\", \"folder\"}}], \"web_server\", \"domain\",
  \"aliases\", \"url\", \"port\", \"start_with\", \"start_on_open\", \"install\",
  \"processes\", \"changed\", \"message\"}}

Examples:
  pendevo config
  pendevo config --php 8.3
  pendevo config shop --web-server nginx --port 8085 --json
",
            create_timeout = crate::args::DEFAULT_CREATE_TIMEOUT_SECS
        ),
        "delete" => "\
pendevo delete: delete a project as Delete in PenDevo does: a running project is
stopped first, then its settings, generated config, logs and proxy route are
removed. Its code folder and its databases are kept.

Usage: pendevo delete [project] --yes [--timeout SECS] [--json]
  Without a project: the project of the current folder.
  --yes            needed: without it nothing is deleted and the exit code is 2
  AI tools: delete only when the user asked for it.

--json result: {\"project\", \"message\"}

Example:
  pendevo delete shop --yes
"
        .to_owned(),
        "exec" => "\
pendevo exec: run a command in a project's environment, as in its terminal: its
PHP, Node.js and Composer first on PATH, PHPRC, and the variables of its
Environment tab. Needs no running PenDevo.

Usage: pendevo exec [--project NAME | --php V --node V --bun V] [--] <command>
                    [arguments]
  Without --project: the project of the current folder. The command runs in the
  current folder when it is inside the project, otherwise in the project folder.
  Outside every project, or with --php, --node or --bun (8.3 is the newest
  installed 8.3.x), it runs in the current folder on those builds or the
  Settings > Defaults ones, with PenDevo's terminal php.ini.
  It reads the console's input, stops on Ctrl+C, and pendevo ends with its exit
  code. --json only changes pendevo's own errors.

Examples:
  pendevo exec -- php artisan migrate --force
  pendevo exec --project shop -- composer install
  pendevo exec --php 8.3 -- php -v
  pendevo exec -- git status
"
        .to_owned(),
        "php" | "composer" | "npm" | "npx" | "node" | "bun" | "bunx" => "\
pendevo php, composer, npm, npx, node, bun, bunx: run the project's PHP,
Composer, npm, npx, Node.js or Bun (bunx is bun x). Everything after the tool
goes to it unchanged, so pendevo php --help shows PHP's own help. Works like
exec: the project of the current folder, its environment, and the tool's own
exit code. Outside every project, or with --php, --node or --bun before the
tool, it runs on those builds or the Settings > Defaults ones, in the current
folder. Needs no running PenDevo.

Usage: pendevo [--project NAME | --php V | --node V | --bun V] <tool> [arguments]

Examples:
  pendevo php -v
  pendevo composer require laravel/sanctum
  pendevo --project shop npm run build
  pendevo --node 22 npx create-next-app@latest web
  pendevo npm create astro@latest blog
"
        .to_owned(),
        "db" => DB_HELP.to_owned(),
        "db list" => "\
pendevo db list: the databases of each MySQL, MariaDB, PostgreSQL and MongoDB
instance, with their size. A stopped instance is listed with how to start it.

Usage: pendevo db list [instance] [--json]
  Without an instance: every instance that has databases.

--json result: {\"instances\": [{\"name\", \"engine\", \"version\", \"port\", \"status\",
  \"databases\": [{\"name\", \"size_bytes\"}], \"note\"}]}
note says why an instance has no list (stopped, crashed) and what to do.

Examples:
  pendevo db list
  pendevo db list mysql-8.4 --json
"
        .to_owned(),
        "db create" => format!(
            "\
pendevo db create: create a database, with a user that gets it when --user is
given, and print how to connect: host, port, database, user, password, URL and
the .env lines of Copy .env.

Usage: pendevo db create <name> [--instance I] [--user U [--password P]]
                         [--charset C] [--collation C] [--timeout SECS] [--json]
  --user U         a new user with all privileges on the database (read and
                   write on MongoDB, which offers users only with authentication)
  --password P     its password; without it PenDevo makes one
  --charset C      MySQL and MariaDB: {}
  --collation C    MySQL and MariaDB: a collation of that set (default
                   utf8mb4_unicode_ci); PostgreSQL and MongoDB take neither
  Without --user the details are those of the user Copy .env picks.
{DB_TARGET}
--json result: {{\"instance\", \"engine\", \"host\", \"port\", \"database\", \"user\",
  \"password\", \"url\", \"env_lines\", \"message\"}}

Examples:
  pendevo db create shop
  pendevo db create shop --user shop --json
  pendevo db create blog --instance mariadb-11.8 --charset latin1
",
            charset_choices()
        ),
        "db drop" => format!(
            "\
pendevo db drop: back a database up, then drop it, as Drop in PenDevo does. The
backup goes to <data>\\backups\\<instance>; the output names it and the commands
that bring the database back.

Usage: pendevo db drop <name> --yes [--instance I] [--timeout SECS] [--json]
  --yes            needed: without it nothing is dropped and the exit code is 2
{DB_TARGET}
Before the drop, PenDevo checks the free disk space, and the backup must read
back whole. AI tools: drop only when the user asked for it.

{DB_TASK_RESULT}
Example:
  pendevo db drop shop --yes
"
        ),
        "db backup" => format!(
            "\
pendevo db backup: back a database up into <data>\\backups\\<instance>, as Backup
in PenDevo does, and print the backup file.

Usage: pendevo db backup <name> [--instance I] [--timeout SECS] [--json]
{DB_TARGET}
{DB_TASK_RESULT}
Example:
  pendevo db backup shop
"
        ),
        "db import" => format!(
            "\
pendevo db import: import a dump into a database, as Import in PenDevo does:
PenDevo backs the database up first. MySQL, MariaDB and PostgreSQL take .sql,
.sql.gz or .zip; MongoDB takes .archive.gz, .archive or a zipped mongodump.

Usage: pendevo db import <name> <file> [--instance I] [--no-backup]
                         [--drop-tables --yes [--quick]] [--timeout SECS] [--json]
  --no-backup      skip the backup made first
  --drop-tables    empty the database before the import (collections on
                   MongoDB); needs --yes
  --quick          with --drop-tables: skip the trial load
{DB_TARGET}
  The database must exist: pendevo db create makes it.

With --drop-tables:
{DB_SAFETY}
{DB_TASK_RESULT}
Examples:
  pendevo db import shop dumps\\shop.sql.gz
  pendevo db import shop shop.sql --drop-tables --yes --timeout 600
"
        ),
        "db backups" => format!(
            "\
pendevo db backups: PenDevo's backups of an instance's databases, newest first:
when each was made, its kind (Manual, Before drop, Before import, Before
restore), its size and path. The instance need not run.

Usage: pendevo db backups [name] [--instance I] [--json]
       pendevo db backups --delete FILE --yes [--instance I] [--json]
  name             only this database's backups
  --delete FILE    delete one backup: a file name from the list, or its path;
                   needs --yes
{DB_TARGET}
PenDevo keeps the last 5 safety backups (Before drop, import and restore) of
each database and removes older ones; manual backups stay until deleted.

--json result: {{\"instance\", \"engine\", \"folder\", \"database\",
  \"backups\": [{{\"database\", \"kind\", \"time\", \"made_ms\", \"size_bytes\",
  \"file\", \"path\"}}]}}
kind is manual, before_drop, before_import, before_restore or null.
With --delete: {{\"instance\", \"path\", \"message\"}}

Examples:
  pendevo db backups
  pendevo db backups shop --json
  pendevo db backups --delete shop-2026-12-05-0930-manual.sql.gz --yes
"
        ),
        "db restore" => format!(
            "\
pendevo db restore: replace everything in a database with a backup, as Restore
on PenDevo's Backups card does.

Usage: pendevo db restore <name> (--latest | <file>) --yes [--quick]
                          [--instance I] [--timeout SECS] [--json]
  --latest         the newest backup of the database
  <file>           a file name from pendevo db backups, or a dump's path
  --yes            needed: without it nothing is restored and the exit code is 2
  --quick          skip the trial load into a temporary database
{DB_TARGET}
{DB_SAFETY}The backup made first cannot be skipped; the output names it, with the
command that undoes the restore.

{DB_TASK_RESULT}
Examples:
  pendevo db restore shop --latest --yes
  pendevo db restore shop shop-2026-12-05-0930-manual.sql.gz --yes
"
        ),
        "db export" => format!(
            "\
pendevo db export: back a database up, as Backup does, and copy the backup to a
file: a gzip-compressed SQL dump (.sql.gz), or a mongodump archive (.archive.gz)
on MongoDB. The file must not exist yet; PenDevo keeps its own backup too.

Usage: pendevo db export <name> <file> [--instance I] [--timeout SECS] [--json]
{DB_TARGET}
{DB_TASK_RESULT}
Example:
  pendevo db export shop D:\\dumps\\shop.sql.gz
"
        ),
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

    #[test]
    fn sizes_read_as_people_read_them() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(1023), "1023 B");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(20 * 1024), "20 KB");
        assert_eq!(size_text(5 * 1024 * 1024 + 300 * 1024), "5.2 MB");
        assert_eq!(size_text(3 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn the_database_list_shows_each_instance_and_its_databases() {
        use pendevo_core::command_pipe::protocol::{DatabaseEntry, InstanceDatabases};
        let list = DatabaseList {
            instances: vec![
                InstanceDatabases {
                    name: "mysql-8.4".to_owned(),
                    engine: "MySQL".to_owned(),
                    version: "8.4.7".to_owned(),
                    port: 3307,
                    status: "running".to_owned(),
                    databases: vec![
                        DatabaseEntry {
                            name: "shop".to_owned(),
                            size_bytes: 2 * 1024 * 1024,
                        },
                        DatabaseEntry {
                            name: "blog_test".to_owned(),
                            size_bytes: 16 * 1024,
                        },
                    ],
                    note: None,
                },
                InstanceDatabases {
                    name: "pg-18".to_owned(),
                    engine: "PostgreSQL".to_owned(),
                    version: "18.1".to_owned(),
                    port: 5433,
                    status: "stopped".to_owned(),
                    databases: Vec::new(),
                    note: Some(
                        "pg-18 is stopped. Run `pendevo start pg-18`, then run the command again."
                            .to_owned(),
                    ),
                },
            ],
        };
        assert_eq!(
            database_list(&list),
            "mysql-8.4 (MySQL 8.4.7, port 3307): running\n\
             DATABASE   SIZE\n\
             shop       2.0 MB\n\
             blog_test  16 KB\n\
             \n\
             pg-18 (PostgreSQL 18.1, port 5433): stopped\n\
             pg-18 is stopped. Run `pendevo start pg-18`, then run the command again.\n"
        );
        assert!(database_list(&DatabaseList::default()).starts_with("No MySQL"));
    }

    #[test]
    fn a_new_database_shows_its_login_and_env_lines() {
        let created = NewDatabase {
            instance: "mysql-8.4".to_owned(),
            engine: "MySQL".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: 3307,
            database: "shop".to_owned(),
            user: Some("shop".to_owned()),
            password: Some("Xy12".to_owned()),
            url: "mysql://shop:Xy12@127.0.0.1:3307/shop".to_owned(),
            env_lines: "DB_HOST=127.0.0.1\nDB_PORT=3307\n".to_owned(),
            message: "Created database shop and user shop on mysql-8.4.".to_owned(),
        };
        assert_eq!(
            new_database(&created),
            "Created database shop and user shop on mysql-8.4.\n\
             \n\
             Instance  mysql-8.4 (MySQL)\n\
             Host      127.0.0.1\n\
             Port      3307\n\
             Database  shop\n\
             User      shop\n\
             Password  Xy12\n\
             URL       mysql://shop:Xy12@127.0.0.1:3307/shop\n\
             \n\
             .env lines (as Copy .env gives them):\n\
             DB_HOST=127.0.0.1\n\
             DB_PORT=3307\n"
        );
    }

    #[test]
    fn backups_and_undo_lines_are_printed() {
        use pendevo_core::command_pipe::protocol::BackupEntry;
        let entry = |database: &str, kind: Option<&str>, file: &str| BackupEntry {
            database: database.to_owned(),
            kind: kind.map(str::to_owned),
            time: "2026-12-05 09:30".to_owned(),
            made_ms: 0,
            size_bytes: 2048,
            file: file.to_owned(),
            path: PathBuf::from(format!("D:\\data\\backups\\mariadb-11\\{file}")),
        };
        let list = BackupList {
            instance: "mariadb-11".to_owned(),
            engine: "MariaDB".to_owned(),
            folder: PathBuf::from("D:\\data\\backups\\mariadb-11"),
            database: Some("shop".to_owned()),
            backups: vec![
                entry(
                    "shop",
                    Some("before_restore"),
                    "shop-2026-12-05-0930-before-restore.sql.gz",
                ),
                entry("shop", None, "shop-2026-12-05-0930.sql.gz"),
            ],
        };
        assert_eq!(
            backups(&list),
            "Backups of shop (mariadb-11) in D:\\data\\backups\\mariadb-11\n\
             TIME              KIND            SIZE    PATH\n\
             2026-12-05 09:30  Before restore  2.0 KB  D:\\data\\backups\\mariadb-11\\shop-2026-12-05-0930-before-restore.sql.gz\n\
             2026-12-05 09:30  -               2.0 KB  D:\\data\\backups\\mariadb-11\\shop-2026-12-05-0930.sql.gz\n"
        );
        let empty = BackupList {
            database: None,
            backups: Vec::new(),
            ..list
        };
        assert!(backups(&empty).ends_with(
            "No backups of any database yet. Make one with `pendevo db backup NAME`.\n"
        ));
        let outcome = DatabaseTaskOutcome {
            action: "drop".to_owned(),
            instance: "mariadb-11".to_owned(),
            database: "shop".to_owned(),
            message: "Dropped shop from mariadb-11.".to_owned(),
            backup: None,
            file: None,
            undo: vec![
                "pendevo db create shop --instance mariadb-11".to_owned(),
                "pendevo db restore shop a.sql.gz --yes --instance mariadb-11".to_owned(),
            ],
            warnings: vec!["shop-site is running.".to_owned()],
        };
        assert_eq!(
            database_task(&outcome),
            "Dropped shop from mariadb-11.\n\
             Warning: shop-site is running.\n\
             To undo: pendevo db create shop --instance mariadb-11\n\
             \x20        pendevo db restore shop a.sql.gz --yes --instance mariadb-11\n"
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
