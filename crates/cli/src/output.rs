//! What the `pendevo` command prints for people (roadmap 22.2, 22.3): short aligned tables and
//! plain text, no colours.

use pendevo_core::command_pipe::protocol::{
    BackupList, CatalogCheck, ComponentList, ControlOutcome, CreateChoices, CreatePlan,
    DatabaseList, DatabaseTaskOutcome, ExtensionList, Hello, InstalledBuild, List, LiveStatus,
    LogEntry, NewDatabase, ParkedList, ParkedUse, PlannedService, ProjectConfig, ProjectDetails,
    ProjectProblem, RescanOutcome, ShareOutcome, TargetKind, UpdateOffer, UpdateStatus,
    UrlRewritingUse, WatchScriptUse,
};
use pendevo_core::databases::safety::size_text;
use pendevo_core::update::age::BuildAge;
use pendevo_core::update::check::AvailableUpdate;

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
        // The public address shows only while a project is shared.
        let any_shared = list
            .projects
            .iter()
            .any(|project| project.share_url.is_some());
        let rows: Vec<Vec<String>> = list
            .projects
            .iter()
            .map(|project| {
                let mut row = vec![
                    project.name.clone(),
                    status_text(&project.status),
                    project.runtime.clone(),
                    project.url.clone(),
                ];
                if any_shared {
                    row.push(or_dash(project.share_url.clone()));
                }
                row.push(project.folder.display().to_string());
                row
            })
            .collect();
        let header: &[&str] = if any_shared {
            &["NAME", "STATUS", "RUNTIME", "URL", "SHARED AT", "FOLDER"]
        } else {
            &["NAME", "STATUS", "RUNTIME", "URL", "FOLDER"]
        };
        text.push_str(&table(header, &rows));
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

/// Returns the Parked line of `pendevo describe` (roadmap 39.2): the parked folder, and for a
/// project PenDevo added from it whether it is new and whether the owner changed it.
///
/// * `parked` - how the project stands to the parked folders.
fn parked_text(parked: &ParkedUse) -> String {
    let mut text = format!("in {}", parked.folder.display());
    if parked.found {
        text.push_str(", added by PenDevo from the folder");
        if parked.new {
            text.push_str(" (new)");
        }
        if !parked.changed {
            text.push_str("; never changed, so it goes away when its folder is deleted");
        }
        if let Some(naming) = &parked.naming {
            text.push_str(&format!("; {naming}"));
        }
    }
    text
}

/// Returns what `pendevo parked`, `park` and `unpark` print (roadmap 39.2): the message, then
/// each parked folder with its projects and the subfolders skipped.
///
/// * `list` - the parked folders.
pub fn parked(list: &ParkedList) -> String {
    let mut text = format!("{}\n", list.message);
    for folder in &list.folders {
        let mut title = folder.folder.display().to_string();
        if folder.projects_folder {
            title.push_str("  (projects folder)");
        }
        if !folder.reachable {
            title.push_str("  (cannot be reached now)");
        }
        text.push_str(&format!("\n{title}\n"));
        if folder.projects.is_empty() {
            text.push_str("  No projects.\n");
        } else {
            let names: Vec<String> = folder
                .projects
                .iter()
                .map(|project| {
                    if project.new {
                        format!("{} (new)", project.name)
                    } else {
                        project.name.clone()
                    }
                })
                .collect();
            text.push_str(&format!("  Projects: {}\n", names.join(", ")));
            for project in &folder.projects {
                if let Some(naming) = &project.naming {
                    text.push_str(&format!("  {naming}\n"));
                }
            }
        }
        for skipped in &folder.skipped {
            let name = skipped
                .folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| skipped.folder.display().to_string());
            text.push_str(&format!("  Skipped {name}: {}\n", skipped.reason));
        }
    }
    text
}

/// Returns the URL rewriting line of `pendevo describe`: "Send to index.php (Auto: Laravel
/// detected)", "Files only (set for this project)" or "Apache reads .htaccess".
///
/// * `rewriting` - the project's URL rewriting.
fn url_rewriting_text(rewriting: &UrlRewritingUse) -> String {
    let mode = match rewriting.mode.as_str() {
        "htaccess" => return rewriting.reason.clone(),
        "front-controller" => "Send to index.php",
        "files-only" => "Files only",
        other => other,
    };
    if rewriting.setting == "auto" {
        format!("{mode} (Auto: {})", rewriting.reason)
    } else {
        format!("{mode} ({})", rewriting.reason)
    }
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
    if let Some(parked) = &details.parked {
        overview.push(("Parked", parked_text(parked)));
    }
    overview.push(("Web root", details.web_root.display().to_string()));
    if let Some(rewriting) = &details.url_rewriting {
        overview.push(("URL rewriting", url_rewriting_text(rewriting)));
    }
    if let Some(on) = details.live_reload {
        overview.push(("Live reload", on_off(on).to_owned()));
    }
    if let Some(paths) = &details.live_skip_paths {
        overview.push(("No live reload", live_skip_paths_text(paths)));
    }
    for hint in &details.hints {
        overview.push(("Live reload hint", hint.clone()));
    }
    if let Some(script) = &details.watch_script {
        overview.push(("Watch script", watch_script_text(script)));
    }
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
    text.push_str(&needs_a_look(&details.problems));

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
            let mut lines = vec![
                ("Instance", database.instance.clone()),
                ("Engine", engine),
                ("Status", status_text(&database.status)),
                ("Host", address),
                ("User", or_dash(database.user.clone())),
                ("Password", or_dash(database.password.clone())),
                ("Databases", names),
                ("URL", or_dash(database.url.clone())),
            ];
            // Per database, the URL Copy URL gives (roadmap 42.7).
            if !database.logins.is_empty() {
                let width = database
                    .logins
                    .iter()
                    .map(|login| login.database.chars().count())
                    .max()
                    .unwrap_or(0);
                let per_database: Vec<String> = database
                    .logins
                    .iter()
                    .map(|login| format!("{:width$}  {}", login.database, login.url))
                    .collect();
                lines.push(("Copy URL", per_database.join("\n")));
            }
            text.push_str(&pairs(&lines));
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

/// Returns what needs a look in a project (roadmap 37): the problems under "Needs a look",
/// then the notes under "Good to know", each with what was found and its hint after "→".
/// Each part starts with an empty line.
///
/// * `problems` - the problems and notes, problems first.
///
/// Returns the text, or nothing when the list is empty.
pub fn needs_a_look(problems: &[ProjectProblem]) -> String {
    let mut text = String::new();
    for (heading, notes) in [("Needs a look", false), ("Good to know", true)] {
        let part: Vec<&ProjectProblem> = problems
            .iter()
            .filter(|problem| problem.is_note() == notes)
            .collect();
        if part.is_empty() {
            continue;
        }
        text.push('\n');
        text.push_str(heading);
        text.push('\n');
        for problem in part {
            text.push_str(&format!("  {}\n", problem.text));
            if !problem.found.is_empty() {
                text.push_str(&format!("    {}\n", problem.found));
            }
            if let Some(hint) = &problem.hint {
                text.push_str(&format!("    \u{2192} {hint}\n"));
            }
        }
    }
    text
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
/// lines of Copy › .env lines.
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
    text.push_str("\n.env lines (as Copy › .env lines gives them):\n");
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
        if target.skipped {
            text.push('\n');
            text.push_str(&target.message);
            text.push('\n');
            continue;
        }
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
        text.push_str(&needs_a_look(&target.problems));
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
/// * `newer` - the newer release the last update check found.
/// * `asks_to_update` - this PenDevo's age, given only when it asks to be updated: it is old,
///   no newer release is known and no check found it to be the newest lately (roadmap 36.4).
pub fn version(
    app: Option<&Hello>,
    newer: Option<&AvailableUpdate>,
    asks_to_update: Option<&BuildAge>,
) -> String {
    let mut text = format!(
        "pendevo command {} (protocol {})\n",
        pendevo_core::VERSION,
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
    if let Some(release) = newer {
        text.push_str(&format!(
            "PenDevo {} is available ({}): pendevo update shows what it would stop.\n",
            release.version, release.published
        ));
    }
    if let Some(age) = asks_to_update {
        text.push_str(&format!(
            "{} pendevo update --check looks for a newer one.\n",
            age.sentence(false)
        ));
    }
    text
}

/// Returns the text of `pendevo update --check`, and of `pendevo update` when there is no
/// newer release.
///
/// * `status` - what PenDevo knows about its updates.
/// * `age` - how old this PenDevo is, for the line about its release day (`--check` only).
/// * `up_to_date` - a check found this PenDevo to be the newest in the last 30 days; then an
///   old one is not called "over 6 months old", as there is nothing to update to.
pub fn update_check(status: &UpdateStatus, age: Option<&BuildAge>, up_to_date: bool) -> String {
    let mut text = match &status.available {
        Some(release) => format!(
            "PenDevo {} is available ({}, {}); this is {}.\nInstall it: pendevo update --yes (only when the user asked). Release notes: {}\n",
            release.version,
            release.published,
            size_text(release.size),
            status.current,
            release.page
        ),
        // A newer release the user skipped: this one is not called the newest (roadmap 42.9).
        None => match &status.skipped {
            Some(skipped) => format!(
                "PenDevo {} runs now. PenDevo {skipped} is newer, but it was skipped in \
                 Settings (Skip this version); install it only when the user asks for it: \
                 pendevo update --yes {skipped}.\n",
                status.current
            ),
            None => format!("PenDevo {} is the newest release.\n", status.current),
        },
    };
    if let Some(rolled) = &status.rolled_back {
        text.push_str(&format!(
            "The last update to {} did not start; PenDevo went back to {}: {}\n",
            rolled.failed, rolled.restored, rolled.reason
        ));
    }
    if let Some(age) = age {
        text.push_str(&age.sentence(up_to_date));
        text.push('\n');
    }
    text
}

/// Returns why `pendevo update --yes` without a version did not install the newer release:
/// the user skipped that version in Settings (roadmap 42.6).
///
/// * `skipped` - the release the user skipped.
pub fn update_skipped(skipped: &UpdateOffer) -> String {
    format!(
        "Nothing was changed. PenDevo {version} was skipped in Settings (Skip this version), so pendevo update --yes does not install it. To install it anyway, name it: pendevo update --yes {version} (only when the user asked for that version).",
        version = skipped.version
    )
}

/// Returns why `pendevo update --yes <version>` found nothing to install: that version is
/// not the newer release the check found, nor the one the user skipped.
///
/// * `status` - what PenDevo knows after the check.
/// * `version` - the version the command named.
pub fn update_not_named(status: &UpdateStatus, version: &str) -> String {
    let newest = status
        .available
        .as_ref()
        .or(status.skipped_release.as_ref());
    match newest {
        Some(release) => format!(
            "Nothing was changed. PenDevo {version} is not the newer release; the newest is {}: pendevo update --yes {} installs it.",
            release.version, release.version
        ),
        None if status.current == version => {
            format!("Nothing was changed. PenDevo {version} is the version that runs now.")
        }
        None => format!(
            "Nothing was changed. PenDevo {version} is not a newer release; PenDevo {} is the newest.",
            status.current
        ),
    }
}

/// Returns what `pendevo update` without `--yes` says: what the update installs and what
/// it would stop.
///
/// * `status` - what PenDevo knows about its updates.
/// * `release` - the newer release.
pub fn update_plan(status: &UpdateStatus, release: &UpdateOffer) -> String {
    let stopped = if status.would_stop.is_empty() {
        "Nothing runs now, so nothing would be stopped.".to_owned()
    } else {
        format!(
            "It would stop, and start again after the restart: {}.",
            status.would_stop.join(", ")
        )
    };
    format!(
        "Nothing was changed. pendevo update --yes would update PenDevo {} to {} ({}): download it, check it, stop everything and restart PenDevo. {stopped} Run it with --yes only when the user asked to update.",
        status.current,
        release.version,
        size_text(release.size)
    )
}

/// Returns the text of `pendevo components list`: per component, its installed builds,
/// then the versions to download. Without a component, older builds from the sources'
/// archives are counted instead of listed.
///
/// * `list` - the answer.
/// * `one` - one component was asked for.
pub fn components(list: &ComponentList, one: bool) -> String {
    let mut text = String::new();
    if list.components.is_empty() {
        return "Nothing installed and nothing to download.\n".to_owned();
    }
    for (index, component) in list.components.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        let source = if component.refreshed {
            format!(
                "versions from {}; pendevo components refresh {} checks for new ones",
                pendevo_core::catalog::refresh::source_site(
                    pendevo_core::catalog::ComponentKind::from_word(&component.kind)
                        .unwrap_or(pendevo_core::catalog::ComponentKind::Php)
                ),
                component.kind
            )
        } else {
            "versions from PenDevo's built-in list".to_owned()
        };
        text.push_str(&format!(
            "{} ({}): {source}\n",
            component.name, component.kind
        ));
        let mut rows: Vec<Vec<String>> = Vec::new();
        for build in &component.installed {
            let mut notes: Vec<String> = Vec::new();
            if let Some(problem) = &build.problem {
                notes.push(problem.clone());
            }
            if build.end_of_life {
                notes.push("end of life".to_owned());
            }
            if build.added_by_hand {
                notes.push("added by hand".to_owned());
            }
            if !build.used_by.is_empty() {
                notes.push(format!("used by {}", build.used_by.join(", ")));
            }
            notes.push(build.folder.display().to_string());
            rows.push(vec![
                if build.usable {
                    "installed"
                } else {
                    "attention"
                }
                .to_owned(),
                if build.version.is_empty() {
                    "?".to_owned()
                } else {
                    build.version.clone()
                },
                build.build.clone(),
                notes.join(", "),
            ]);
        }
        let mut older = 0;
        for release in &component.downloadable {
            if release.archived && !one {
                older += 1;
                continue;
            }
            let mut notes: Vec<String> = Vec::new();
            if let Some(note) = &release.note {
                notes.push(note.clone());
            } else if release.lts {
                notes.push("LTS".to_owned());
            }
            if release.end_of_life {
                notes.push("end of life".to_owned());
            }
            if release.archived {
                notes.push("older build".to_owned());
            }
            if let Some(size) = release.size_bytes {
                notes.push(size_text(size));
            }
            let build = if release.arch == "x86" && !release.build.contains("x86") {
                format!("{} x86", release.build)
            } else {
                release.build.clone()
            };
            rows.push(vec![
                "download".to_owned(),
                release.version.clone(),
                build,
                notes.join(", "),
            ]);
        }
        if rows.is_empty() {
            text.push_str("  nothing installed, nothing to download\n");
        } else {
            for line in table(&["", "VERSION", "BUILD", "NOTE"], &rows)
                .lines()
                .skip(1)
            {
                text.push_str("  ");
                text.push_str(line);
                text.push('\n');
            }
        }
        if older > 0 {
            text.push_str(&format!(
                "  and {older} older builds: pendevo components list {}\n",
                component.kind
            ));
        }
    }
    text
}

/// Returns the text of `pendevo components install`.
///
/// * `installed` - the answer.
pub fn installed_build(installed: &InstalledBuild) -> String {
    let mut text = format!("{}\n", installed.message);
    if let Some(folder) = &installed.folder {
        text.push_str(&format!("Folder    {}\n", folder.display()));
    }
    text.push_str(&format!("Build id  {}\n", installed.id));
    text
}

/// Returns the text of `pendevo components rescan`.
///
/// * `outcome` - the answer.
pub fn rescanned(outcome: &RescanOutcome) -> String {
    let mut text = format!("{}\n", outcome.message);
    if !outcome.attention.is_empty() {
        text.push_str("Need attention:\n");
        for line in &outcome.attention {
            text.push_str(&format!("  {line}\n"));
        }
    }
    text
}

/// Returns the last line of `pendevo components refresh`: `Checked 14 sources in 3.2 s: 5
/// new versions, 1 failed`.
///
/// * `check` - the answer.
pub fn check_summary(check: &CatalogCheck) -> String {
    let sources = if check.sources.len() == 1 {
        "1 source".to_owned()
    } else {
        format!("{} sources", check.sources.len())
    };
    let new = match check.new_versions {
        1 => "1 new version".to_owned(),
        count => format!("{count} new versions"),
    };
    let mut text = format!(
        "Checked {sources} in {:.1} s: {new}",
        check.millis as f64 / 1000.0
    );
    if check.failed > 0 {
        text.push_str(&format!(", {} failed", check.failed));
    }
    text.push('\n');
    text
}

/// Returns the text of `pendevo ext`: what was done, then the extensions in columns.
///
/// * `list` - the answer.
pub fn extensions(list: &ExtensionList) -> String {
    let mut text = String::new();
    if let Some(message) = &list.message {
        text.push_str(message);
        text.push_str("\n\n");
    }
    text.push_str(&format!(
        "PHP {} extensions of {}\n",
        list.php, list.project
    ));
    let rows: Vec<Vec<String>> = list
        .extensions
        .iter()
        .map(|extension| {
            let mut note = Vec::new();
            if extension.on != extension.on_by_default {
                note.push(if extension.on_by_default {
                    "turned off (on by default)"
                } else {
                    "turned on (off by default)"
                });
            }
            if extension.pecl {
                note.push("PECL");
            }
            vec![
                extension.name.clone(),
                if extension.on { "on" } else { "off" }.to_owned(),
                note.join(", "),
            ]
        })
        .collect();
    text.push_str(&table(&["NAME", "STATE", "NOTE"], &rows));
    if !list.pecl_offers.is_empty() {
        text.push_str("\nPECL extensions pendevo ext enable downloads into this PHP first:\n");
        let offers: Vec<Vec<String>> = list
            .pecl_offers
            .iter()
            .map(|offer| {
                vec![
                    offer.name.clone(),
                    offer.version.clone(),
                    size_text(offer.size_bytes),
                    offer.description.clone(),
                ]
            })
            .collect();
        text.push_str(&table(&["NAME", "VERSION", "SIZE", "WHAT"], &offers));
    }
    text
}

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
    if let Some(manager) = &plan.package_manager {
        rows.push(("Packages", with_from(&manager.value, &manager.from)));
    }
    if !plan.extensions.is_empty() {
        let lines: Vec<String> = plan
            .extensions
            .iter()
            .map(|extension| {
                with_from(
                    &format!("{}: {}", extension.name, extension.action),
                    &extension.from,
                )
            })
            .collect();
        rows.push(("Extensions", lines.join("\n")));
    }
    if !plan.services.is_empty() {
        let lines: Vec<String> = plan.services.iter().map(service_line).collect();
        rows.push(("Services", lines.join("\n")));
    }
    if let Some(env) = &plan.env {
        let made = if env.from_example {
            " from .env.example"
        } else {
            ""
        };
        let verb = if env.written { "wrote" } else { "writes" };
        let keys = if env.keys.is_empty() {
            "no keys".to_owned()
        } else {
            env.keys.join(", ")
        };
        let mut line = format!("{verb} {}{made}: {keys}", env.file.display());
        if let Some(backup) = &env.backup {
            line.push_str(&format!("\n(the old .env is kept as {})", backup.display()));
        }
        rows.push((".env", line));
    }
    let mut text = pairs(&rows);
    for note in &plan.notes {
        text.push_str(&format!("Note: {note}\n"));
    }
    for question in &plan.questions {
        text.push_str(&format!("Question: {question}\n"));
    }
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

/// Returns one service of a create: "MySQL 8.4.3: create mysql-8.4, download, database
/// shop  (.env.example DB_CONNECTION=mysql)".
///
/// * `service` - the planned service.
fn service_line(service: &PlannedService) -> String {
    let mut text = service.service.clone();
    if let Some(version) = &service.version {
        text.push_str(&format!(" {version}"));
    }
    text.push_str(&format!(": {}", service.action));
    if let Some(instance) = &service.instance {
        text.push_str(&format!(" {instance}"));
    }
    if service.download {
        text.push_str(", download");
    }
    if let Some(database) = &service.database {
        text.push_str(&format!(", database {database}"));
    }
    with_from(&text, &service.from)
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

/// Returns `on` or `off`.
///
/// * `on` - the switch.
fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// Returns the line that names a project's watch script (design updates BX 5).
///
/// * `script` - the script the project could run on start.
fn watch_script_text(script: &WatchScriptUse) -> String {
    let next = if script.has_node {
        "add it to On start so your CSS is built while the project runs"
    } else {
        "pick a Node.js version first, then add it to On start"
    };
    format!(
        "{} (package.json has a {} script; {next})",
        script.command, script.script
    )
}

/// Returns the paths with no live reload as one line: "/wp-admin, /wp-login.php", or "none"
/// (design updates BX 12).
///
/// * `paths` - the project's paths with no live reload.
fn live_skip_paths_text(paths: &[String]) -> String {
    if paths.is_empty() {
        "none".to_owned()
    } else {
        paths.join(", ")
    }
}

/// Returns the text of `pendevo live`: what was done and where live reload stands, the paths
/// with no live reload, then the hints and the watch script.
///
/// * `status` - the answer.
pub fn live(status: &LiveStatus) -> String {
    let mut text = format!("{}\n", status.message);
    text.push_str(&format!(
        "No live reload on: {}\n",
        live_skip_paths_text(&status.live_skip_paths)
    ));
    for hint in &status.hints {
        text.push_str(&format!("Hint: {hint}\n"));
    }
    if let Some(script) = &status.watch_script {
        text.push_str(&format!("Watch script: {}\n", watch_script_text(script)));
    }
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
    if let Some(setting) = &config.url_rewriting {
        rows.push(("URL rewriting", setting.clone()));
    }
    if let Some(on) = config.live_reload {
        rows.push(("Live reload", on_off(on).to_owned()));
    }
    if let Some(paths) = &config.live_skip_paths {
        rows.push(("No live reload", live_skip_paths_text(paths)));
    }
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

/// Returns the text of `pendevo share`: the public address, what visitors would find broken,
/// and how to stop the share.
///
/// * `shared` - the share.
pub fn shared(shared: &ShareOutcome) -> String {
    let mut text = format!("{}\n", shared.message);
    for warning in &shared.warnings {
        text.push_str(&format!("Warning: {warning}\n"));
    }
    text.push_str(&format!("Stop sharing: {}\n", shared.stop));
    text
}

/// Returns what a PenDevo the command opened set going (roadmap 42.11): what is set to start
/// when it opens and the projects that were running, or that services left from its last
/// session wait for a choice in its window.
///
/// * `opening` - what PenDevo set going.
///
/// Returns the text, or `None` when nothing starts with it.
pub fn opening(opening: &pendevo_core::api::Opening) -> Option<String> {
    if opening.leftovers > 0 {
        let services = if opening.leftovers == 1 {
            "1 service".to_owned()
        } else {
            format!("{} services", opening.leftovers)
        };
        return Some(format!(
            "PenDevo found {services} left running by its last session and starts nothing until \
             you choose Re-attach or Stop in its window (open it from the tray icon).\n"
        ));
    }
    let mut parts: Vec<String> = Vec::new();
    let groups = [
        ("", &opening.services),
        ("instances ", &opening.instances),
        ("projects ", &opening.projects),
        ("projects that were running ", &opening.were_running),
    ];
    for (label, names) in groups {
        if !names.is_empty() {
            parts.push(format!("{label}{}", names.join(", ")));
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("Starting with PenDevo: {}.\n", parts.join("; ")))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pendevo_core::command_pipe::protocol::{
        BuildUse, InstanceSummary, LinkedDatabase, LogPath, ParkedFolder, ParkedProject, PortUse,
        ProjectSummary, ServiceSummary, SkippedSubfolder, TargetOutcome,
    };

    use super::*;

    #[test]
    fn the_check_summary_counts_sources_and_failures() {
        use pendevo_core::command_pipe::protocol::{CatalogCheck, SourceLine};
        let line = |kind: &str| SourceLine {
            kind: kind.to_owned(),
            name: kind.to_owned(),
            status: "up_to_date".to_owned(),
            millis: 100,
            new_versions: Vec::new(),
            newest: None,
            error: None,
        };
        let check = CatalogCheck {
            sources: vec![line("node"), line("php"), line("mariadb")],
            millis: 3_140,
            new_versions: 2,
            failed: 1,
        };
        assert_eq!(
            check_summary(&check),
            "Checked 3 sources in 3.1 s: 2 new versions, 1 failed\n"
        );
        let one = CatalogCheck {
            sources: vec![line("node")],
            millis: 800,
            new_versions: 1,
            failed: 0,
        };
        assert_eq!(
            check_summary(&one),
            "Checked 1 source in 0.8 s: 1 new version\n"
        );
    }

    #[test]
    fn the_components_list_shows_builds_then_downloads() {
        use pendevo_core::command_pipe::protocol::{
            ComponentEntry, ComponentList, DownloadEntry, InstalledEntry,
        };
        let download = |version: &str, archived: bool| DownloadEntry {
            version: version.to_owned(),
            build: "x64".to_owned(),
            arch: "x64".to_owned(),
            lts: true,
            end_of_life: false,
            archived,
            size_bytes: Some(32 * 1024 * 1024),
            note: None,
        };
        let list = ComponentList {
            components: vec![ComponentEntry {
                kind: "node".to_owned(),
                name: "Node.js".to_owned(),
                refreshed: true,
                installed: vec![InstalledEntry {
                    version: "24.11.1".to_owned(),
                    build: "x64".to_owned(),
                    folder: PathBuf::from("D:\\data\\bin\\node\\node-v24.11.1-win-x64"),
                    id: Some("node-1234abcd".to_owned()),
                    usable: true,
                    problem: None,
                    added_by_hand: false,
                    end_of_life: false,
                    used_by: vec!["shop".to_owned()],
                }],
                downloadable: vec![download("24.12.0", false), download("16.20.2", true)],
            }],
            checked_at: None,
        };
        let text = components(&list, false);
        assert!(
            text.starts_with("Node.js (node): versions from nodejs.org"),
            "{text}"
        );
        assert!(text.contains("installed  24.11.1"), "{text}");
        assert!(text.contains("used by shop"), "{text}");
        assert!(text.contains("download   24.12.0"), "{text}");
        assert!(!text.contains("16.20.2"), "{text}");
        assert!(
            text.contains("and 1 older builds: pendevo components list node"),
            "{text}"
        );
        let one = components(&list, true);
        assert!(one.contains("16.20.2"), "{one}");
        assert!(one.contains("older build"), "{one}");
    }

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
                share_url: None,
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

        // A shared project adds the public address.
        let mut shared = sample_list();
        shared.projects[0].share_url = Some("https://calm-river.trycloudflare.com".to_owned());
        shared.projects.push(ProjectSummary {
            name: "blog".to_owned(),
            status: "stopped".to_owned(),
            runtime: "node".to_owned(),
            url: "http://blog.localhost/".to_owned(),
            folder: PathBuf::from("D:\\www\\blog"),
            share_url: None,
        });
        let text = list(&shared);
        assert!(
            text.starts_with(
                "Projects\n\
                 NAME  STATUS      RUNTIME  URL                     SHARED AT                             FOLDER\n\
                 shop  not set up  php      http://shop.localhost/  https://calm-river.trycloudflare.com  D:\\www\\shop\n\
                 blog  stopped     node     http://blog.localhost/  -                                     D:\\www\\blog\n"
            ),
            "{text}"
        );
    }

    /// `pendevo live` prints the sentence, the paths with no live reload (design updates
    /// BX 12), then each hint and the watch script.
    #[test]
    fn live_prints_the_sentence_the_hints_and_the_watch_script() {
        let mut status = LiveStatus {
            name: "blog".to_owned(),
            live_reload: true,
            live_skip_paths: vec!["/wp-admin".to_owned(), "/wp-login.php".to_owned()],
            state: "watching".to_owned(),
            connected: 1,
            hints: vec!["Autoptimize is installed. Turn it off while you work.".to_owned()],
            watch_script: Some(WatchScriptUse {
                script: "dev".to_owned(),
                command: "pnpm dev".to_owned(),
                has_node: false,
            }),
            message: "Live reload is on for blog: watching the folder, connected to a browser."
                .to_owned(),
        };
        assert_eq!(
            live(&status),
            "Live reload is on for blog: watching the folder, connected to a browser.\n\
             No live reload on: /wp-admin, /wp-login.php\n\
             Hint: Autoptimize is installed. Turn it off while you work.\n\
             Watch script: pnpm dev (package.json has a dev script; pick a Node.js version \
             first, then add it to On start)\n"
        );
        status.hints.clear();
        status.watch_script = None;
        status.live_skip_paths.clear();
        assert_eq!(
            live(&status),
            "Live reload is on for blog: watching the folder, connected to a browser.\n\
             No live reload on: none\n"
        );
    }

    #[test]
    fn a_share_prints_its_url_warnings_and_how_to_stop_it() {
        let outcome = ShareOutcome {
            project: "shop".to_owned(),
            url: "https://calm-river.trycloudflare.com".to_owned(),
            kind: "quick".to_owned(),
            hostname: None,
            already_shared: false,
            reachable: true,
            reason: None,
            warnings: vec!["Vite's dev server is running.".to_owned()],
            log: PathBuf::from("D:\\data\\logs\\share\\shop.log"),
            message: "shop is shared at https://calm-river.trycloudflare.com.".to_owned(),
            stop: "pendevo share --stop shop".to_owned(),
        };
        assert_eq!(
            shared(&outcome),
            "shop is shared at https://calm-river.trycloudflare.com.\n\
             Warning: Vite's dev server is running.\n\
             Stop sharing: pendevo share --stop shop\n"
        );
        let text = crate::help::command_help("share");
        for part in [
            "--yes",
            "--host NAME",
            "--stop",
            "AI tools: share only when the user asked",
        ] {
            assert!(text.contains(part), "{part}:\n{text}");
        }
    }

    #[test]
    fn describe_shows_urls_ports_builds_databases_and_logs() {
        let details = ProjectDetails {
            name: "shop".to_owned(),
            status: "running".to_owned(),
            error: None,
            problems: vec![
                ProjectProblem {
                    code: "php_version".to_owned(),
                    severity: "problem".to_owned(),
                    text: "PHP 8.4.28 does not fit composer.json".to_owned(),
                    found: "require.php ^8.5".to_owned(),
                    hint: Some("Pick a PHP that fits in Project settings".to_owned()),
                },
                ProjectProblem {
                    code: "config_database".to_owned(),
                    severity: "problem".to_owned(),
                    text: "The database shop_old is not on mysql-8.4".to_owned(),
                    found: "DB_DATABASE=shop_old; mysql-8.4 has shop".to_owned(),
                    hint: None,
                },
                ProjectProblem {
                    code: "node_modules_missing".to_owned(),
                    severity: "note".to_owned(),
                    text: "node_modules/ is missing; the packages are installed on the next start"
                        .to_owned(),
                    found: "package.json, no node_modules/".to_owned(),
                    hint: None,
                },
            ],
            folder: PathBuf::from("D:\\www\\shop"),
            parked: None,
            web_root: PathBuf::from("D:\\www\\shop\\public"),
            url_rewriting: Some(UrlRewritingUse {
                setting: "auto".to_owned(),
                mode: "front-controller".to_owned(),
                reason: "Laravel detected".to_owned(),
            }),
            live_reload: Some(true),
            live_skip_paths: Some(vec!["/admin".to_owned()]),
            hints: vec!["Autoptimize is installed. It may send its own copies.".to_owned()],
            watch_script: Some(WatchScriptUse {
                script: "watch".to_owned(),
                command: "npm run watch".to_owned(),
                has_node: true,
            }),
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
                logins: vec![pendevo_core::command_pipe::protocol::DatabaseLogin {
                    database: "shop".to_owned(),
                    user: Some("shop".to_owned()),
                    password: Some("s3cret".to_owned()),
                    url: "mysql://shop:s3cret@127.0.0.1:3306/shop".to_owned(),
                }],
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
            "Project           shop\n\
             Status            running\n\
             Runtime           php\n\
             URLs              http://shop.localhost/\n\
             \x20                 http://admin.shop.localhost/\n\
             Direct URL        http://127.0.0.1:18080/\n\
             Folder            D:\\www\\shop\n\
             Web root          D:\\www\\shop\\public\n\
             URL rewriting     Send to index.php (Auto: Laravel detected)\n\
             Live reload       on\n\
             No live reload    /admin\n\
             Live reload hint  Autoptimize is installed. It may send its own copies.\n\
             Watch script      npm run watch (package.json has a watch script; add it to On \
             start so your CSS is built while the project runs)\n\
             Ports             18080 (web server)\n\
             \x20                 19100 (php-cgi)\n\
             Start with        mysql-8.4\n\
             Log folder        D:\\PenDevo\\data\\logs\\shop\n\
             \n\
             Needs a look\n\
             \x20 PHP 8.4.28 does not fit composer.json\n\
             \x20   require.php ^8.5\n\
             \x20   \u{2192} Pick a PHP that fits in Project settings\n\
             \x20 The database shop_old is not on mysql-8.4\n\
             \x20   DB_DATABASE=shop_old; mysql-8.4 has shop\n\
             \n\
             Good to know\n\
             \x20 node_modules/ is missing; the packages are installed on the next start\n\
             \x20   package.json, no node_modules/\n\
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
             Copy URL   shop  mysql://shop:s3cret@127.0.0.1:3306/shop\n\
             \n\
             Logs\n\
             PROCESS  LOG     PATH\n\
             nginx    errors  D:\\PenDevo\\data\\logs\\shop\\nginx-error.log\n"
        );

        // The JSON shape: every field of a problem, hint null when there is none.
        let json = serde_json::to_value(&details).unwrap();
        assert_eq!(
            json["problems"][0],
            serde_json::json!({
                "code": "php_version",
                "severity": "problem",
                "text": "PHP 8.4.28 does not fit composer.json",
                "found": "require.php ^8.5",
                "hint": "Pick a PHP that fits in Project settings"
            })
        );
        assert_eq!(
            json["problems"][1]
                .as_object()
                .and_then(|problem| problem.get("hint")),
            Some(&serde_json::Value::Null)
        );
        assert_eq!(json["problems"][2]["severity"], "note");
        assert_eq!(
            json["url_rewriting"],
            serde_json::json!({
                "setting": "auto",
                "mode": "front-controller",
                "reason": "Laravel detected"
            })
        );

        // A fixed setting, and Apache, which follows .htaccess.
        for (setting, mode, reason, line) in [
            (
                "files-only",
                "files-only",
                "set for this project",
                "Files only (set for this project)",
            ),
            (
                "auto",
                "htaccess",
                "Apache reads .htaccess",
                "Apache reads .htaccess",
            ),
        ] {
            let rewriting = UrlRewritingUse {
                setting: setting.to_owned(),
                mode: mode.to_owned(),
                reason: reason.to_owned(),
            };
            assert_eq!(url_rewriting_text(&rewriting), line);
        }

        // Nothing needs a look: an empty array and no part in the text.
        let clean = ProjectDetails {
            problems: Vec::new(),
            hints: Vec::new(),
            watch_script: None,
            ..details
        };
        assert_eq!(
            serde_json::to_value(&clean).unwrap()["problems"],
            serde_json::json!([])
        );
        let text = describe(&clean);
        assert!(!text.contains("Needs a look"), "{text}");
        assert!(!text.contains("Good to know"), "{text}");
        assert!(!text.contains("Parked"), "{text}");
        assert_eq!(
            serde_json::to_value(&clean).unwrap()["parked"],
            serde_json::Value::Null
        );

        // A project PenDevo added from a parked folder (roadmap 39.2).
        let parked = ProjectDetails {
            parked: Some(ParkedUse {
                folder: PathBuf::from("D:\\www"),
                found: true,
                new: true,
                changed: false,
                naming: Some(r"Named api-2: api is used by D:\PenDevo\www\api".to_owned()),
            }),
            ..clean
        };
        let text = describe(&parked);
        assert!(
            text.contains(
                "Parked          in D:\\www, added by PenDevo from the folder (new); never \
                 changed, so it goes away when its folder is deleted; Named api-2: api is used by \
                 D:\\PenDevo\\www\\api\n"
            ),
            "{text}"
        );
        assert_eq!(
            serde_json::to_value(&parked).unwrap()["parked"],
            serde_json::json!({
                "folder": "D:\\www",
                "found": true,
                "new": true,
                "changed": false,
                "naming": r"Named api-2: api is used by D:\PenDevo\www\api"
            })
        );
    }

    #[test]
    fn parked_folders_list_their_projects_and_skipped_subfolders() {
        let list = ParkedList {
            folders: vec![
                ParkedFolder {
                    folder: PathBuf::from("D:\\PenDevo\\www"),
                    projects_folder: true,
                    reachable: true,
                    projects: vec![
                        ParkedProject {
                            name: "blog".to_owned(),
                            new: true,
                            naming: None,
                        },
                        ParkedProject {
                            name: "api-2".to_owned(),
                            new: false,
                            naming: Some(r"Named api-2: api is used by E:\clients\api".to_owned()),
                        },
                        ParkedProject {
                            name: "shop".to_owned(),
                            new: false,
                            naming: None,
                        },
                    ],
                    skipped: vec![SkippedSubfolder {
                        folder: PathBuf::from("D:\\PenDevo\\www\\py"),
                        reason: "PenDevo does not run this kind of project: Python \
                                 (requirements.txt)."
                            .to_owned(),
                    }],
                },
                ParkedFolder {
                    folder: PathBuf::from("E:\\clients"),
                    projects_folder: false,
                    reachable: false,
                    projects: Vec::new(),
                    skipped: Vec::new(),
                },
            ],
            changed: false,
            message: "2 folders are parked: each of their subfolders is a project.".to_owned(),
        };
        assert_eq!(
            parked(&list),
            "2 folders are parked: each of their subfolders is a project.\n\
             \n\
             D:\\PenDevo\\www  (projects folder)\n\
             \x20 Projects: blog (new), api-2, shop\n\
             \x20 Named api-2: api is used by E:\\clients\\api\n\
             \x20 Skipped py: PenDevo does not run this kind of project: Python \
             (requirements.txt).\n\
             \n\
             E:\\clients  (cannot be reached now)\n\
             \x20 No projects.\n"
        );
        let json = serde_json::to_value(&list).unwrap();
        assert_eq!(json["folders"][0]["projects"][0]["new"], true);
        assert_eq!(json["folders"][1]["reachable"], false);
    }

    #[test]
    fn a_project_with_only_notes_shows_good_to_know() {
        let notes = [ProjectProblem {
            code: "other_lockfile".to_owned(),
            severity: "note".to_owned(),
            text: "yarn.lock is there; the project uses npm".to_owned(),
            found: "yarn.lock, package-lock.json".to_owned(),
            hint: Some("Remove yarn.lock".to_owned()),
        }];
        assert_eq!(
            needs_a_look(&notes),
            "\n\
             Good to know\n\
             \x20 yarn.lock is there; the project uses npm\n\
             \x20   yarn.lock, package-lock.json\n\
             \x20   \u{2192} Remove yarn.lock\n"
        );
        assert_eq!(needs_a_look(&[]), "");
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
                problems: vec![ProjectProblem {
                    code: "vendor_missing".to_owned(),
                    severity: "problem".to_owned(),
                    text: "vendor/ is missing while composer.json is there".to_owned(),
                    found: "composer.json, no vendor/".to_owned(),
                    hint: Some("Run pendevo composer install".to_owned()),
                }],
                skipped: false,
                timed_out: false,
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
             \x20 php-cgi  ready\n\
             \n\
             Needs a look\n\
             \x20 vendor/ is missing while composer.json is there\n\
             \x20   composer.json, no vendor/\n\
             \x20   \u{2192} Run pendevo composer install\n"
        );
        let json = serde_json::to_value(&outcome_answer).unwrap();
        assert_eq!(json["targets"][0]["problems"][0]["code"], "vendor_missing");
        assert_eq!(
            json["targets"][0]["problems"][0]["hint"],
            "Run pendevo composer install"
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
                problems: Vec::new(),
                skipped: false,
                timed_out: false,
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
            env: None,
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
             .env lines (as Copy › .env lines gives them):\n\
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
}
