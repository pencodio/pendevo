//! Copy diagnostics and Check for updates (Settings › General, the links under Editor and logs).

use super::{Core, Event};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::api::{
    ClipboardText, NoticeAction, NoticeLevel, OpenTarget, Snapshot, TaskKind, TaskState,
};
use crate::catalog::compare_versions;
use crate::catalog::download::DownloadError;
use crate::diagnostics::{Machine, log_errors, notice_report, report, tail_lines};
use crate::platform::windows::windows_version;

/// The GitHub Releases API of the PenDevo repository.
const LATEST_RELEASE: &str = "https://api.github.com/repos/pencodio/pendevo/releases/latest";
/// Release pages that may be opened from the answer.
const RELEASE_PAGES: &str = "https://github.com/pencodio/pendevo/releases/";
/// How long Check for updates may take in all before it gives up.
const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// How many lines of the related log a toast's report holds.
const NOTICE_LOG_LINES: usize = 40;

/// A published release that is newer than this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NewRelease {
    pub version: String,
    pub page: String,
}

/// Reads the answer of the Releases API.
///
/// * `json` - the answer.
/// * `current` - this build's version.
///
/// Returns the newer release, `None` when this build is the newest, or why the answer is
/// not usable.
pub(super) fn newer_release(json: &str, current: &str) -> Result<Option<NewRelease>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("The answer is not JSON: {error}"))?;
    let Some(tag) = value.get("tag_name").and_then(|tag| tag.as_str()) else {
        return Err("The answer has no version.".to_owned());
    };
    let version = tag.trim_start_matches(['v', 'V']).to_owned();
    if compare_versions(&version, current) != std::cmp::Ordering::Greater {
        return Ok(None);
    }
    let page = match value.get("html_url").and_then(|url| url.as_str()) {
        Some(url) if url.starts_with(RELEASE_PAGES) => url.to_owned(),
        _ => format!("{RELEASE_PAGES}latest"),
    };
    Ok(Some(NewRelease { version, page }))
}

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
        Some(NoticeAction::StopLeftover(_) | NoticeAction::ShowInFolder(_)) | None => None,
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
    fn put_on_clipboard(&mut self, text: String) {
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

    /// Asks GitHub for the newest PenDevo release, as a task on a worker thread with a Cancel.
    /// Runs only when the user clicks Check for updates; nothing is downloaded. A click while
    /// a check runs is ignored: the link shows the running check.
    pub(super) fn check_for_updates(&mut self) {
        let running = self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running && entry.task.kind == TaskKind::CheckForUpdates
        });
        if running {
            return;
        }
        let (id, cancel) = self.add_task(TaskKind::CheckForUpdates, "Checking for updates");
        self.dirty = true;
        let downloader = self.downloader.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let answer = downloader.get_text_unless_cancelled_within(
                LATEST_RELEASE,
                &cancel,
                UPDATE_CHECK_TIMEOUT,
            );
            let result = match answer {
                Ok(json) => newer_release(&json, env!("CARGO_PKG_VERSION")),
                Err(DownloadError::Status { status: 404, .. }) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            let _ = events.send(Event::UpdateChecked { id, result });
        });
    }

    /// Tells the user what the update check found, and opens the release page of a newer
    /// release. A check whose Cancel was clicked ends quietly, whatever it found.
    ///
    /// * `id` - the check's task.
    /// * `result` - the newer release, none, or why the check failed.
    pub(super) fn on_update_checked(
        &mut self,
        id: u64,
        result: Result<Option<NewRelease>, String>,
    ) {
        if self.is_cancel_asked(id) {
            self.finish_task_quietly(id, TaskState::Cancelled);
            return;
        }
        self.finish_task_quietly(id, TaskState::Done);
        match result {
            Ok(Some(release)) => {
                self.notify(
                    NoticeLevel::Info,
                    format!(
                        "PenDevo {} is available. Its release page is open in your browser.",
                        release.version
                    ),
                );
                self.open(OpenTarget::Url(release.page));
            }
            Ok(None) => self.notify(
                NoticeLevel::Success,
                format!(
                    "PenDevo {} is the newest version.",
                    env!("CARGO_PKG_VERSION")
                ),
            ),
            Err(message) => self.notify(
                NoticeLevel::Error,
                format!("Cannot check for updates: {message}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads an engine on an empty test folder whose downloads all fail at once (a proxy
    /// that cannot be read), so no test reaches the network.
    fn test_core(name: &str) -> (PathBuf, Core) {
        let root =
            std::env::temp_dir().join(format!("pendevo-support-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(Snapshot::default())));
        let repaint: super::super::Repaint = Arc::new(|| {});
        let mut core = Core::load(paths, slot, repaint).0;
        core.downloader = crate::catalog::download::Downloader::with_proxy("http://bad proxy:80");
        (root, core)
    }

    #[test]
    fn check_for_updates_is_a_task_and_a_result_after_cancel_is_dropped() {
        let (root, mut core) = test_core("update-cancel");
        core.check_for_updates();
        core.check_for_updates();
        let checks: Vec<u64> = core
            .tasks
            .iter()
            .filter(|entry| entry.task.kind == TaskKind::CheckForUpdates)
            .map(|entry| entry.task.id)
            .collect();
        assert_eq!(checks.len(), 1, "a second click started another check");
        let id = checks[0];
        let notices = core.notices.len();
        core.cancel_task(id);
        // The answer arrives after the Cancel: no toast, no release page.
        let late = NewRelease {
            version: "9.9.9".to_owned(),
            page: format!("{RELEASE_PAGES}latest"),
        };
        core.on_update_checked(id, Ok(Some(late)));
        let task = core.tasks.iter().find(|entry| entry.task.id == id).unwrap();
        assert_eq!(task.task.state, TaskState::Cancelled);
        assert_eq!(core.notices.len(), notices);
        let _ = std::fs::remove_dir_all(&root);
    }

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

    #[test]
    fn only_a_newer_tag_is_reported() {
        let answer = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/pencodio/pendevo/releases/tag/v0.2.0"}"#;
        let release = newer_release(answer, "0.1.0").unwrap().unwrap();
        assert_eq!(release.version, "0.2.0");
        assert!(release.page.ends_with("/tag/v0.2.0"));
        assert_eq!(newer_release(answer, "0.2.0").unwrap(), None);
        assert_eq!(newer_release(answer, "0.10.0").unwrap(), None);

        // A page outside the repository is never opened.
        let odd = r#"{"tag_name":"9.0.0","html_url":"https://example.com/x"}"#;
        let release = newer_release(odd, "0.1.0").unwrap().unwrap();
        assert_eq!(
            release.page,
            "https://github.com/pencodio/pendevo/releases/latest"
        );
        assert!(newer_release("{}", "0.1.0").is_err());
    }
}
