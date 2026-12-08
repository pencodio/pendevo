//! Copy diagnostics and the toasts' reports (Settings › General, the links under Editor and logs).

use super::Core;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::api::{ClipboardText, NoticeAction, NoticeLevel, Snapshot};
use crate::diagnostics::{Machine, log_errors, notice_report, report, tail_lines};
use crate::platform::windows::windows_version;

/// How many lines of the related log a toast's report holds.
const NOTICE_LOG_LINES: usize = 40;

/// Finds the log file a toast is about: the main log of its service or process, or else a
/// log file under PenDevo's logs folder named in its message ("See …\\app.log.").
///
/// * `snapshot` - the latest snapshot.
/// * `logs_folder` - PenDevo's logs folder.
/// * `text` - the toast's message.
/// * `action` - the service or process the toast is about.
///
/// Returns the log file, or `None` when the toast is about no log.
fn notice_log(
    snapshot: &Snapshot,
    logs_folder: &Path,
    text: &str,
    action: Option<&NoticeAction>,
) -> Option<PathBuf> {
    let from_action = match action {
        Some(NoticeAction::Instance(name)) => snapshot
            .instances
            .iter()
            .find(|view| &view.instance.name == name)
            .and_then(|view| view.logs.first())
            .map(|log| log.path.clone()),
        Some(NoticeAction::Process { project, process }) => snapshot
            .projects
            .iter()
            .find(|view| &view.project.name == project)
            .and_then(|view| view.processes.iter().find(|item| &item.key == process))
            .and_then(|item| item.logs.first())
            .map(|log| log.path.clone()),
        Some(NoticeAction::Proxy) => {
            let logs = &snapshot.proxy.logs;
            logs.iter()
                .find(|log| log.label.contains("error"))
                .or_else(|| logs.first())
                .map(|log| log.path.clone())
        }
        Some(NoticeAction::Mailpit) => snapshot.mailpit.logs.first().map(|log| log.path.clone()),
        Some(
            NoticeAction::StopLeftover(_)
            | NoticeAction::ShowInFolder(_)
            | NoticeAction::CopyMeilisearchEnv(_)
            | NoticeAction::OpenHttpsSettings
            | NoticeAction::OpenTerminalPath,
        )
        | None => None,
    };
    if from_action.is_some() {
        return from_action;
    }
    text.split_whitespace()
        .map(|word| word.trim_end_matches(['.', ',', ')', ';']))
        .filter(|word| word.to_lowercase().ends_with(".log"))
        .map(PathBuf::from)
        .find(|path| path.starts_with(logs_folder) && path.is_file())
}

impl Core {
    /// Returns the latest snapshot, published first so it holds every change.
    fn latest_snapshot(&mut self) -> Arc<Snapshot> {
        self.publish();
        match self.slot.read() {
            Ok(guard) => Arc::clone(&guard),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        }
    }

    /// Hands a text to the UI to put on the clipboard.
    ///
    /// * `text` - the text.
    pub(super) fn put_on_clipboard(&mut self, text: String) {
        self.clipboard_id += 1;
        self.clipboard = Some(ClipboardText {
            id: self.clipboard_id,
            text,
        });
    }

    /// Builds the report of one toast and hands it to the UI: the message, the end of the
    /// related log and the diagnostics.
    ///
    /// * `text` - the toast's message as shown.
    /// * `when` - when it happened, as the UI shows it.
    /// * `action` - the service or process the toast is about.
    /// * `scaling_percent` - the display scaling the window sees.
    pub(super) fn copy_notice(
        &mut self,
        text: &str,
        when: &str,
        action: Option<&NoticeAction>,
        scaling_percent: Option<u32>,
    ) {
        let snapshot = self.latest_snapshot();
        let machine = Machine {
            windows: windows_version(),
            scaling_percent,
        };
        let diagnostics = report(&snapshot, &machine, &log_errors(&self.paths.app_log()));
        let log = notice_log(&snapshot, &self.paths.logs(), text, action);
        let tail = log
            .as_ref()
            .map(|path| tail_lines(path, NOTICE_LOG_LINES))
            .unwrap_or_default();
        let log_part = log.as_deref().map(|path| (path, tail.as_slice()));
        self.put_on_clipboard(notice_report(text, when, log_part, &diagnostics));
        self.notify(
            NoticeLevel::Success,
            "Copied the message, its log and diagnostics. Check the log lines before you share them.".to_owned(),
        );
    }

    /// Builds the diagnostics report from the latest snapshot and hands it to the UI.
    ///
    /// * `scaling_percent` - the display scaling the window sees.
    pub(super) fn copy_diagnostics(&mut self, scaling_percent: Option<u32>) {
        let snapshot = self.latest_snapshot();
        let machine = Machine {
            windows: windows_version(),
            scaling_percent,
        };
        let text = report(&snapshot, &machine, &log_errors(&self.paths.app_log()));
        self.put_on_clipboard(text);
        self.notify(
            NoticeLevel::Success,
            "Diagnostics copied to the clipboard. Passwords, environment values and database names are left out.".to_owned(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_without_a_service_finds_the_log_named_in_its_message() {
        let logs = std::env::temp_dir().join(format!("pendevo-notice-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&logs);
        let log = logs.join("projects").join("shop").join("app.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, "boom\n").unwrap();
        let snapshot = Snapshot::default();

        let text = format!("shop did not start. See {}.", log.display());
        assert_eq!(notice_log(&snapshot, &logs, &text, None), Some(log));
        // A path outside the logs folder is never read.
        let outside = "See C:\\Windows\\system.log.";
        assert_eq!(notice_log(&snapshot, &logs, outside, None), None);
        assert_eq!(notice_log(&snapshot, &logs, "Port 80 is busy.", None), None);
        let _ = std::fs::remove_dir_all(&logs);
    }
}
