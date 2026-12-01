//! Copy diagnostics (spec: Settings → Network and logs): plain text for a bug report.
//! Passwords, environment values and database names are left out.

use crate::catalog::ComponentKind;
use std::path::Path;

use crate::api::{NoticeLevel, ProcessState, ProjectView, SharedService, Snapshot};
use crate::project::Runtime;

/// How many error lines of PenDevo's log the report ends with.
const ERROR_LINES: usize = 50;
/// How much of the end of PenDevo's log is read for them.
const LOG_BYTES: u64 = 512 * 1024;
/// How much of the end of a log file [`tail_lines`] reads.
const TAIL_BYTES: u64 = 64 * 1024;

/// What the report needs besides the snapshot.
#[derive(Debug, Clone)]
pub struct Machine {
    /// Such as "Windows 11 Pro 24H2 (build 26100.4061)".
    pub windows: String,
    /// The display scaling in percent, when the window knows it.
    pub scaling_percent: Option<u32>,
}

/// Builds the report.
///
/// * `snapshot` - the engine's current state.
/// * `machine` - the Windows version and the display scaling.
/// * `log_errors` - the last error lines of PenDevo's log.
///
/// Returns the text.
pub fn report(snapshot: &Snapshot, machine: &Machine, log_errors: &[String]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    lines.push(format!(
        "PenDevo {} ({build} build)",
        env!("CARGO_PKG_VERSION")
    ));
    lines.push(format!("Windows: {}", machine.windows));
    match machine.scaling_percent {
        Some(percent) => lines.push(format!("Display scaling: {percent}%")),
        None => lines.push("Display scaling: unknown".to_owned()),
    }

    lines.push(String::new());
    lines.push("Folders".to_owned());
    let folders = &snapshot.folders;
    lines.push(format!("  Root: {}", folders.root.display()));
    let mut data = format!("  Data: {}", folders.data.display());
    if folders.is_fallback {
        data.push_str(" (fallback: the root folder is not writable)");
    }
    lines.push(data);
    lines.push(format!("  Projects: {}", folders.projects.display()));
    for warning in &folders.warnings {
        lines.push(format!("  Warning: {warning}"));
    }

    lines.push(String::new());
    lines.push("Installed components".to_owned());
    if snapshot.components.installed.is_empty() {
        lines.push("  (none)".to_owned());
    }
    for component in &snapshot.components.installed {
        lines.push(format!(
            "  {} {} ({})",
            component.kind, component.version, component.folder_name
        ));
    }

    lines.push(String::new());
    lines.push("Projects".to_owned());
    if snapshot.projects.is_empty() {
        lines.push("  (none)".to_owned());
    }
    for project in &snapshot.projects {
        project_lines(&mut lines, project, &snapshot.components);
    }

    lines.push(String::new());
    lines.push("Database instances".to_owned());
    if snapshot.instances.is_empty() {
        lines.push("  (none)".to_owned());
    }
    for instance in &snapshot.instances {
        let data = &instance.instance;
        lines.push(format!(
            "  {}: {:?} {} · port {} · {}{}",
            data.name,
            data.engine,
            data.version,
            data.port,
            state_text(&instance.state),
            pid_text(instance.pid)
        ));
    }

    lines.push(String::new());
    lines.push("Shared services".to_owned());
    lines.push(shared_line("Web proxy", &snapshot.proxy));
    lines.push(shared_line("Mailpit", &snapshot.mailpit));

    lines.push(String::new());
    lines.push("Proxy routes".to_owned());
    let mut any_route = false;
    for project in &snapshot.projects {
        let data = &project.project;
        let mut domains = vec![data.domain.clone()];
        domains.extend(data.aliases.iter().cloned());
        lines.push(format!(
            "  {} -> 127.0.0.1:{}",
            domains.join(", "),
            data.backend_port()
        ));
        any_route = true;
    }
    if !any_route {
        lines.push("  (none)".to_owned());
    }

    lines.push(String::new());
    lines.push("Recent errors".to_owned());
    let mut any_error = false;
    for notice in &snapshot.notices {
        if notice.level == NoticeLevel::Error {
            lines.push(format!("  {}", notice.text.replace("{ago}", "recently")));
            any_error = true;
        }
    }
    for line in log_errors {
        lines.push(format!("  {line}"));
        any_error = true;
    }
    if !any_error {
        lines.push("  (none)".to_owned());
    }
    let mut text = lines.join("\r\n");
    text.push_str("\r\n");
    text
}

/// Adds a project and its processes.
fn project_lines(lines: &mut Vec<String>, view: &ProjectView, components: &crate::api::Components) {
    let project = &view.project;
    let runtime = match &project.runtime {
        Runtime::Php(php) => {
            let server = match php.web_server.kind {
                crate::settings::WebServerKind::Apache => ComponentKind::Apache,
                crate::settings::WebServerKind::Nginx => ComponentKind::Nginx,
            };
            format!(
                "PHP {} · {:?} {}",
                components.version_of(ComponentKind::Php, &php.php),
                php.web_server.kind,
                components.version_of(server, &php.web_server.version)
            )
        }
        Runtime::Js(js) => {
            let kind = match js.engine {
                crate::project::JsEngine::Node => ComponentKind::Node,
                crate::project::JsEngine::Bun => ComponentKind::Bun,
            };
            format!(
                "{:?} {}",
                js.engine,
                components.version_of(kind, &js.version)
            )
        }
    };
    lines.push(format!(
        "  {} ({runtime}) · {:?} · {}",
        project.name,
        view.status,
        project.folder.display()
    ));
    for process in &view.processes {
        let mut line = format!("    {}: {}", process.label, state_text(&process.state));
        if let Some(port) = process.port {
            line.push_str(&format!(" · port {port}"));
        }
        line.push_str(&pid_text(process.pid));
        if process.terminal_window.is_some() {
            line.push_str(" · terminal window");
        }
        lines.push(line);
    }
    if let Some(error) = &view.error {
        lines.push(format!("    Error: {error}"));
    }
}

/// Describes a shared service in one line.
fn shared_line(name: &str, service: &SharedService) -> String {
    let mut line = format!("  {name}: {}", state_text(&service.state));
    if let Some(version) = &service.version {
        line.push_str(&format!(" · version {version}"));
    }
    if let Some(port) = service.port {
        line.push_str(&format!(" · port {port}"));
    }
    if let Some(port) = service.ui_port {
        line.push_str(&format!(" · web {port}"));
    }
    line.push_str(&pid_text(service.pid));
    line
}

/// Returns " · PID n", or nothing.
fn pid_text(pid: Option<u32>) -> String {
    match pid {
        Some(pid) => format!(" · PID {pid}"),
        None => String::new(),
    }
}

/// Describes a process state in a few words.
fn state_text(state: &ProcessState) -> String {
    match state {
        ProcessState::Stopped => "stopped".to_owned(),
        ProcessState::Waiting { on } => format!("waiting for {on}"),
        ProcessState::Starting => "starting".to_owned(),
        ProcessState::Running => "running".to_owned(),
        ProcessState::Stopping => "stopping".to_owned(),
        ProcessState::Crashed {
            reason, exit_code, ..
        } => match exit_code {
            Some(code) => format!("crashed ({reason}, exit code {code})"),
            None => format!("crashed ({reason})"),
        },
        ProcessState::Done { .. } => "done".to_owned(),
        ProcessState::Failed { exit_code } => format!("failed (exit code {exit_code})"),
        ProcessState::Skipped => "skipped".to_owned(),
    }
}

/// Builds the report a toast's Copy button puts on the clipboard: the message, when it
/// happened, the end of the related log and the full diagnostics report.
///
/// * `message` - the toast's message.
/// * `when` - when it happened, as the UI shows it.
/// * `log` - the related log file and its last lines, when there is one.
/// * `diagnostics` - the report of [`report`].
///
/// Returns the text to paste into a bug report.
pub fn notice_report(
    message: &str,
    when: &str,
    log: Option<(&Path, &[String])>,
    diagnostics: &str,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push("PenDevo message".to_owned());
    lines.push(format!("  {message}"));
    lines.push(format!("  At: {when}"));
    if let Some((path, tail)) = log {
        lines.push(String::new());
        lines.push(format!("Last {} lines of {}", tail.len(), path.display()));
        if tail.is_empty() {
            lines.push("  (empty)".to_owned());
        }
        for line in tail {
            lines.push(format!("  {line}"));
        }
    }
    lines.push(String::new());
    lines.push(diagnostics.to_owned());
    lines.join("\n")
}

/// Reads the last lines of a log file.
///
/// * `path` - the log file.
/// * `count` - how many lines at most.
///
/// Returns the lines, oldest first; none when the file cannot be read.
pub fn tail_lines(path: &Path, count: usize) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let start = length.saturating_sub(TAIL_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut all: Vec<String> = text
        .lines()
        .map(|line| line.trim_end().to_owned())
        .collect();
    // Reading from the middle of the file can cut the first line.
    if start > 0 && !all.is_empty() {
        all.remove(0);
    }
    let skip = all.len().saturating_sub(count);
    all.split_off(skip)
}

/// Reads the last error lines of PenDevo's log: lines that mention an error or a panic.
///
/// * `path` - the log file.
///
/// Returns up to 50 lines, oldest first; none when the file is missing.
pub fn log_errors(path: &Path) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let start = length.saturating_sub(LOG_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut found: Vec<String> = Vec::new();
    for line in text.lines() {
        let lower = line.to_lowercase();
        if lower.contains("error") || lower.contains("panic") {
            found.push(line.trim_end().to_owned());
        }
    }
    let skip = found.len().saturating_sub(ERROR_LINES);
    found.split_off(skip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_report_holds_the_message_the_log_end_and_the_diagnostics() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-notice-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let log = folder.join("app.log");
        let text: String = (1..=60)
            .map(|number| format!("line {number}\r\n"))
            .collect();
        std::fs::write(&log, text).unwrap();

        let tail = tail_lines(&log, 40);
        assert_eq!(tail.len(), 40);
        assert_eq!(tail.first().map(String::as_str), Some("line 21"));
        assert_eq!(tail.last().map(String::as_str), Some("line 60"));
        assert!(tail_lines(&folder.join("missing.log"), 40).is_empty());

        let report = notice_report(
            "vite exited during start",
            "20:53 (2 minutes ago)",
            Some((log.as_path(), tail.as_slice())),
            "PenDevo 0.1.0 (release build)",
        );
        assert!(report.starts_with("PenDevo message\n  vite exited during start\n  At: 20:53"));
        assert!(report.contains(&format!("Last 40 lines of {}", log.display())));
        assert!(report.contains("  line 60\n"));
        assert!(report.ends_with("PenDevo 0.1.0 (release build)"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_report_lists_folders_and_leaves_out_secrets() {
        let mut snapshot = Snapshot::default();
        snapshot.folders.root = "D:\\PenDevo".into();
        snapshot.folders.warnings = vec!["The data folder is inside OneDrive.".to_owned()];
        let machine = Machine {
            windows: "Windows 11 Pro 24H2 (build 26100.1)".to_owned(),
            scaling_percent: Some(125),
        };
        let text = report(&snapshot, &machine, &["ERROR something broke".to_owned()]);
        assert!(text.starts_with("PenDevo "));
        assert!(text.contains("Display scaling: 125%"));
        assert!(text.contains("Root: D:\\PenDevo"));
        assert!(text.contains("Warning: The data folder is inside OneDrive."));
        assert!(text.contains("  ERROR something broke"));
        assert!(!text.to_lowercase().contains("password"));
    }

    #[test]
    fn only_the_last_error_lines_are_kept() {
        let folder = std::env::temp_dir().join(format!("pendevo-diag-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let log = folder.join("pendevo.log");
        let mut text = String::new();
        for number in 0..80 {
            text.push_str(&format!("INFO line {number}\nERROR line {number}\n"));
        }
        std::fs::write(&log, text).unwrap();
        let lines = log_errors(&log);
        assert_eq!(lines.len(), 50);
        assert_eq!(lines[49], "ERROR line 79");
        assert!(log_errors(&folder.join("missing.log")).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
