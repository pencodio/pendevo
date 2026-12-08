//! What the start page (6.1, 6.1b, 6.1c) shows: a project's parts in start order, each with
//! its state, and the last log lines of the part that failed (design updates BL).

use serde::Serialize;

use crate::api::{
    InstanceStatus, LogFile, ProcessKind, ProcessState, ProjectStatus, ProjectView, Snapshot,
};
use crate::project::{JsEngine, Runtime};
use crate::settings::WebServerKind;

/// The most log lines the page shows for a failed part.
const LOG_LINES: usize = 8;

/// The longest log line the page shows, in characters.
const LOG_LINE_LIMIT: usize = 400;

/// Where a project's start stands, for the start page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeState {
    /// Something still starts (or a Crashed project is stopped before its new start).
    Starting,
    /// The project answers: the page loads its address again.
    Ready,
    /// A part did not start; nothing is tried again until Try again or a reload.
    Failed,
    /// Nothing runs and nothing starts: the start was not taken, or not asked yet.
    Stopped,
}

/// The state of one part on the start page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartState {
    /// Running (a green tick); the last row says Answers, an install step Done.
    Running,
    /// Starting (a spinner with its time).
    Starting,
    /// Waiting for the parts before it (a grey ring).
    Waiting,
    /// The part that did not start (a red cross).
    Failed,
    /// Stopped with the failure of a later part.
    Stopped,
    /// A linked instance that stops now and then starts again for this project (design
    /// updates BL 12): "Stopping, then starts".
    Stopping,
    /// After the part that failed.
    NotStarted,
}

/// One row of the start page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    /// Stable within the project: `instance:<name>`, the process key, or `open` for the last
    /// row ("Open https://<domain>"), whose text the page writes itself.
    pub key: String,
    /// The part's name, such as "MySQL 8.4", "PHP 8.4", "Nginx" or "Next.js dev server".
    pub name: String,
    /// Shown after the name in mono, such as the instance name `mysql84`.
    pub detail: Option<String>,
    pub state: PartState,
    /// For a Starting part whose start time is known (a linked instance): how long its start
    /// has run, in milliseconds, whoever began it (design updates BL 12).
    pub elapsed_ms: Option<u64>,
}

/// The answer of `/__pendevo/start` and `/__pendevo/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WakeStatus {
    /// The project's name.
    pub project: String,
    /// Its domain, for the title.
    pub domain: String,
    /// Its address, as Open in PenDevo opens it.
    pub url: String,
    pub state: WakeState,
    /// Linked instances, install steps, PHP, the web server, the app processes, and last the
    /// address answering.
    pub parts: Vec<Part>,
    /// The last log lines of the failed part; empty unless the start failed.
    pub log: Vec<String>,
}

/// Returns what the start page shows for a project.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `name` - the project's name.
///
/// Returns the status, or `None` when no project has the name.
pub fn wake_status(snapshot: &Snapshot, name: &str) -> Option<WakeStatus> {
    wake_status_at(snapshot, name, crate::clock::now_ms())
}

/// Returns what the start page shows for a project, at a given time.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `name` - the project's name.
/// * `now_ms` - the time now, milliseconds since 1970, for the instances' start times.
///
/// Returns the status, or `None` when no project has the name.
pub fn wake_status_at(snapshot: &Snapshot, name: &str, now_ms: u64) -> Option<WakeStatus> {
    let view = snapshot.projects.iter().find(|view| view.name() == name)?;
    let state = wake_state(view);
    let mut parts = Vec::new();
    // The log files of each part, by its place in `parts`.
    let mut logs: Vec<Vec<LogFile>> = Vec::new();
    for instance in &view.project.start_with {
        let Some(found) = snapshot
            .instances
            .iter()
            .find(|candidate| &candidate.instance.name == instance)
        else {
            continue;
        };
        let kind = found.instance.engine.component();
        let version = snapshot
            .components
            .version_of(kind, &found.instance.version);
        let part_state = if view.failed_link.as_deref() == Some(instance.as_str()) {
            PartState::Failed
        } else if found.queued {
            // Its turn in the start queue has not come: its start has not begun (40.4).
            PartState::Waiting
        } else {
            match found.status {
                InstanceStatus::Running => PartState::Running,
                InstanceStatus::Initializing
                | InstanceStatus::Starting
                | InstanceStatus::Restarting
                | InstanceStatus::Restoring => PartState::Starting,
                InstanceStatus::Stopping => PartState::Stopping,
                InstanceStatus::Stopped | InstanceStatus::Crashed => PartState::Waiting,
            }
        };
        // The time since that instance's start began, whoever began it.
        let elapsed_ms = match (part_state, found.started_ms) {
            (PartState::Starting, Some(since)) => Some(now_ms.saturating_sub(since)),
            _ => None,
        };
        parts.push(Part {
            key: format!("instance:{instance}"),
            name: format!(
                "{} {}",
                found.instance.engine.display_name(),
                crate::builds::series(&version)
            ),
            detail: Some(instance.clone()),
            state: part_state,
            elapsed_ms,
        });
        logs.push(found.logs.clone());
    }
    for process in &view.processes {
        let part_state = match &process.state {
            ProcessState::Skipped => continue,
            ProcessState::Running | ProcessState::Done { .. } => PartState::Running,
            ProcessState::Starting => PartState::Starting,
            ProcessState::Crashed { will_restart, .. } => {
                if *will_restart {
                    PartState::Starting
                } else {
                    PartState::Failed
                }
            }
            ProcessState::Failed { .. } => PartState::Failed,
            ProcessState::Waiting { .. } | ProcessState::Stopped | ProcessState::Stopping => {
                PartState::Waiting
            }
        };
        let (name, detail) = part_name(snapshot, view, process.kind, &process.key, &process.label);
        parts.push(Part {
            key: process.key.clone(),
            name,
            detail,
            state: part_state,
            elapsed_ms: None,
        });
        logs.push(process.logs.clone());
    }
    let others_run = parts.iter().all(|part| part.state == PartState::Running);
    parts.push(Part {
        key: "open".to_owned(),
        name: "Open".to_owned(),
        detail: None,
        state: if others_run && view.status == ProjectStatus::Starting {
            PartState::Starting
        } else {
            PartState::Waiting
        },
        elapsed_ms: None,
    });
    logs.push(Vec::new());
    let mut log = Vec::new();
    match state {
        WakeState::Ready => {
            for part in &mut parts {
                part.state = PartState::Running;
            }
        }
        WakeState::Stopped => {
            // A linked instance keeps its real state (design updates BL 12).
            for part in &mut parts {
                if !part.key.starts_with("instance:") && part.state != PartState::Running {
                    part.state = PartState::Waiting;
                }
            }
        }
        WakeState::Starting => {}
        WakeState::Failed => {
            let failed = match parts
                .iter()
                .position(|part| part.state == PartState::Failed)
            {
                Some(found) => found,
                None => parts
                    .iter()
                    .position(|part| part.state != PartState::Running)
                    .unwrap_or(parts.len() - 1),
            };
            for (position, part) in parts.iter_mut().enumerate() {
                part.elapsed_ms = None;
                if position == failed {
                    part.state = PartState::Failed;
                } else if position > failed {
                    part.state = PartState::NotStarted;
                } else if part.state != PartState::Running {
                    part.state = PartState::Stopped;
                }
            }
            log = last_lines(&logs[failed]);
            if log.is_empty()
                && let Some(error) = &view.error
            {
                log = error.lines().map(cut_line).collect();
            }
        }
    }
    Some(WakeStatus {
        project: view.name().to_owned(),
        domain: view.project.domain.clone(),
        url: snapshot
            .https
            .url(&view.project.domain, snapshot.settings.proxy.port)
            .trim_end_matches('/')
            .to_owned(),
        state,
        parts,
        log,
    })
}

/// Returns where a project's start stands.
///
/// * `view` - the project.
pub fn wake_state(view: &ProjectView) -> WakeState {
    match view.status {
        ProjectStatus::Running | ProjectStatus::InTerminal => WakeState::Ready,
        ProjectStatus::Starting | ProjectStatus::Stopping => WakeState::Starting,
        ProjectStatus::Crashed => WakeState::Failed,
        ProjectStatus::Stopped | ProjectStatus::NotSetUp => {
            if view.error.is_some() || view.failed_link.is_some() {
                WakeState::Failed
            } else {
                WakeState::Stopped
            }
        }
    }
}

/// Returns the name of a project's process on the start page, and the text shown after it.
///
/// * `snapshot` - for the PHP version.
/// * `view` - the project.
/// * `kind` - the process's kind.
/// * `key` - its key ("php-cgi", "nginx", "app", "queue").
/// * `label` - its label, such as "npm install" or "php artisan queue:work".
fn part_name(
    snapshot: &Snapshot,
    view: &ProjectView,
    kind: ProcessKind,
    key: &str,
    label: &str,
) -> (String, Option<String>) {
    match (kind, &view.project.runtime) {
        (ProcessKind::FastCgi, Runtime::Php(php)) => {
            let version = snapshot
                .components
                .version_of(crate::catalog::ComponentKind::Php, &php.php);
            (format!("PHP {}", crate::builds::series(&version)), None)
        }
        (ProcessKind::WebServer, Runtime::Php(php)) => {
            let name = match php.web_server.kind {
                WebServerKind::Nginx => "Nginx",
                WebServerKind::Apache => "Apache",
            };
            (name.to_owned(), None)
        }
        (ProcessKind::App, Runtime::Js(js)) if key == "app" => {
            let name = match (&view.framework, js.engine) {
                (Some(framework), _) => format!("{framework} dev server"),
                (None, JsEngine::Node) => "Node dev server".to_owned(),
                (None, JsEngine::Bun) => "Bun dev server".to_owned(),
            };
            (name, None)
        }
        (ProcessKind::Install, _) => (label.to_owned(), None),
        _ => (key.to_owned(), Some(label.to_owned())),
    }
}

/// Returns the newest lines of a part's log files, oldest first.
///
/// * `files` - the part's log files.
fn last_lines(files: &[LogFile]) -> Vec<String> {
    let mut lines: Vec<(u64, String)> = Vec::new();
    for file in files {
        let buffer = crate::sync::lock(&file.buffer);
        let all = buffer.lines();
        let skip = all.len().saturating_sub(LOG_LINES);
        for line in all.iter().skip(skip) {
            let text = line.line.text();
            if !text.trim().is_empty() {
                lines.push((line.time_ms, text));
            }
        }
    }
    lines.sort_by_key(|(time, _)| *time);
    let skip = lines.len().saturating_sub(LOG_LINES);
    lines
        .into_iter()
        .skip(skip)
        .map(|(_, text)| cut_line(&text))
        .collect()
}

/// Cuts a log line to [`LOG_LINE_LIMIT`] characters.
///
/// * `line` - the line.
fn cut_line(line: &str) -> String {
    if line.chars().count() <= LOG_LINE_LIMIT {
        return line.to_owned();
    }
    let mut cut: String = line.chars().take(LOG_LINE_LIMIT).collect();
    cut.push('…');
    cut
}
