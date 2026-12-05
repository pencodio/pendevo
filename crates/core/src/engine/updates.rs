//! PenDevo's own update check (roadmap 27.2): the daily automatic check, Check for updates in
//! Settings › General › Updates, and Skip this version.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::{Core, Event, now_ms};
use crate::api::{NoticeLevel, OpenTarget, TaskKind, TaskState, UpdateView};
use crate::catalog::download::Downloader;
use crate::update::check::{self, AvailableUpdate, CheckError};

/// The running PenDevo's version.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long one request of the check may take in all before it gives up.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The automatic check waits this long after PenDevo starts, so it never slows the start.
pub(super) const AUTO_CHECK_DELAY: Duration = Duration::from_secs(60);

/// Runs the whole update check on the calling thread: the Releases API, then the manifest of a
/// newer release.
///
/// * `downloader` - the downloader, with the HTTP proxy of the settings.
/// * `cancel` - set by Cancel of the user's check; never set for the automatic one.
///
/// Returns the newer release, none, or why the check failed.
fn run_check(
    downloader: &Downloader,
    cancel: &AtomicBool,
) -> Result<Option<AvailableUpdate>, CheckError> {
    let mut fetch =
        |url: &str| downloader.get_text_unless_cancelled_within(url, cancel, REQUEST_TIMEOUT);
    check::check(&mut fetch, VERSION)
}

impl Core {
    /// Returns what the snapshot shows about updates.
    pub(super) fn update_view(&self) -> UpdateView {
        UpdateView {
            current: VERSION.to_owned(),
            last_check_ms: self.update.last_check_ms,
            available: self.update.shown().cloned(),
            skipped: self.update.skipped_version.clone(),
            error: self.update_error.clone(),
            install: None,
            rolled_back: None,
        }
    }

    /// Notes that a check starts now and keeps it in `update-check.json`, so the automatic
    /// check waits a day from here.
    fn note_update_check(&mut self) {
        self.update.last_check_ms = Some(now_ms());
        self.save_update_state();
    }

    /// Writes `update-check.json`; a failure is only logged (the check runs again sooner).
    fn save_update_state(&self) {
        if let Err(error) = self.update.save(self.paths.data()) {
            tracing::warn!("cannot save the update check: {error}");
        }
    }

    /// Returns whether the user's Check for updates runs now.
    fn user_check_runs(&self) -> bool {
        self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running && entry.task.kind == TaskKind::CheckForUpdates
        })
    }

    /// Starts the automatic check when it is due: allowed for this engine, on in Settings, a
    /// minute after the start, and a day after the last check. It runs quietly, with no task
    /// line; a failure is only logged.
    pub(super) fn check_for_updates_when_due(&mut self) {
        let allowed = self.update_auto
            && self.settings.check_for_updates_daily
            && !self.update_auto_running
            && self.closing.is_none();
        if !allowed || std::time::Instant::now() < self.update_auto_after {
            return;
        }
        if self.user_check_runs() || !self.update.is_due(now_ms()) {
            return;
        }
        self.note_update_check();
        self.update_auto_running = true;
        let downloader = self.downloader.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let never = AtomicBool::new(false);
            let result = run_check(&downloader, &never);
            let _ = events.send(Event::UpdateChecked { id: None, result });
        });
    }

    /// Check for updates (Settings › General › Updates): asks GitHub for the newest PenDevo
    /// release, as a task on a worker thread with a Cancel. Nothing is downloaded. A click
    /// while a check runs is ignored: the button shows the running check.
    pub(super) fn check_for_updates(&mut self) {
        if self.user_check_runs() {
            return;
        }
        let (id, cancel) = self.add_task(TaskKind::CheckForUpdates, "Checking for updates");
        self.update_error = None;
        self.note_update_check();
        self.dirty = true;
        let downloader = self.downloader.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = run_check(&downloader, &cancel);
            let _ = events.send(Event::UpdateChecked {
                id: Some(id),
                result,
            });
        });
    }

    /// Keeps what an update check found. The user's check shows a failure in Settings and
    /// shows a newer release even when its version was skipped before; the automatic check
    /// only logs a failure and keeps a skipped version hidden. A check whose Cancel was
    /// clicked ends quietly, whatever it found.
    ///
    /// * `id` - the user's check's task; `None` for the automatic check.
    /// * `result` - the newer release, none, or why the check failed.
    pub(super) fn on_update_checked(
        &mut self,
        id: Option<u64>,
        result: Result<Option<AvailableUpdate>, CheckError>,
    ) {
        match id {
            Some(id) => {
                if self.is_cancel_asked(id) {
                    self.finish_task_quietly(id, TaskState::Cancelled);
                    return;
                }
                self.finish_task_quietly(id, TaskState::Done);
            }
            None => self.update_auto_running = false,
        }
        let by_user = id.is_some();
        match result {
            Ok(found) => {
                if by_user
                    && let Some(update) = &found
                    && self.update.skipped_version.as_deref() == Some(update.version.as_str())
                {
                    self.update.skipped_version = None;
                }
                if let Some(update) = &found {
                    tracing::info!("PenDevo {} is available", update.version);
                }
                self.update.available = found;
                self.update_error = None;
                self.save_update_state();
            }
            Err(CheckError::Cancelled) => {}
            Err(error) if by_user => {
                tracing::warn!("Check for updates failed: {error}");
                self.update_error = Some(error.to_string());
            }
            Err(error) => tracing::info!("The daily update check failed: {error}"),
        }
        self.dirty = true;
    }

    /// Skip this version: the newer release is no longer shown until a newer one comes out
    /// or the user clicks Check for updates.
    ///
    /// * `version` - the version to skip.
    pub(super) fn skip_update(&mut self, version: &str) {
        self.update.skipped_version = Some(version.to_owned());
        self.save_update_state();
        self.dirty = true;
    }

    /// Update and restart. Until the update is installed from PenDevo itself (roadmap 27.3),
    /// this opens the release page in the browser.
    ///
    /// * `version` - the version the user confirmed.
    pub(super) fn install_update(&mut self, version: &str) {
        let Some(update) = self
            .update
            .available
            .as_ref()
            .filter(|update| update.version == version)
        else {
            return;
        };
        let page = update.page.clone();
        self.notify(
            NoticeLevel::Info,
            format!("The release page of PenDevo {version} is open in your browser."),
        );
        self.open(OpenTarget::Url(page));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Snapshot;
    use crate::update::manifest::ReleaseManifest;
    use std::path::PathBuf;
    use std::sync::Arc;

    /// Loads an engine on an empty test folder whose downloads all fail at once (a proxy
    /// that cannot be read), so no test reaches the network.
    fn test_core(name: &str) -> (PathBuf, Core) {
        let root =
            std::env::temp_dir().join(format!("pendevo-updates-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(Snapshot::default())));
        let repaint: super::super::Repaint = Arc::new(|| {});
        let mut core = Core::load(paths, slot, repaint).0;
        core.downloader = Downloader::with_proxy("http://bad proxy:80");
        (root, core)
    }

    fn update(version: &str) -> AvailableUpdate {
        AvailableUpdate {
            version: version.to_owned(),
            notes: "Fixes".to_owned(),
            published: "2026-12-04".to_owned(),
            page: format!("{}tag/v{version}", check::RELEASE_PAGES),
            zip_url: format!(
                "{}v{version}/pendevo-{version}-windows-x64.zip",
                check::RELEASE_DOWNLOADS
            ),
            manifest: ReleaseManifest {
                version: version.to_owned(),
                file: format!("pendevo-{version}-windows-x64.zip"),
                size: 19_293_798,
                sha256: "0".repeat(64),
            },
        }
    }

    #[test]
    fn check_for_updates_is_a_task_and_a_result_after_cancel_is_dropped() {
        let (root, mut core) = test_core("cancel");
        core.check_for_updates();
        core.check_for_updates();
        let checks: Vec<u64> = core
            .tasks
            .iter()
            .filter(|entry| entry.task.kind == TaskKind::CheckForUpdates)
            .map(|entry| entry.task.id)
            .collect();
        assert_eq!(checks.len(), 1, "a second click started another check");
        assert!(core.update.last_check_ms.is_some());
        let id = checks[0];
        core.cancel_task(id);
        // The answer arrives after the Cancel: nothing is kept.
        core.on_update_checked(Some(id), Ok(Some(update("9.9.9"))));
        let task = core.tasks.iter().find(|entry| entry.task.id == id).unwrap();
        assert_eq!(task.task.state, TaskState::Cancelled);
        assert_eq!(core.update_view().available, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_found_release_is_shown_kept_and_skipped() {
        let (root, mut core) = test_core("skip");
        core.on_update_checked(None, Ok(Some(update("9.9.9"))));
        assert_eq!(core.update_view().available.unwrap().version, "9.9.9");
        // Kept for the next start.
        let saved = check::UpdateState::load(core.paths.data(), VERSION);
        assert_eq!(saved.available.unwrap().version, "9.9.9");

        core.skip_update("9.9.9");
        let view = core.update_view();
        assert_eq!(view.available, None);
        assert_eq!(view.skipped.as_deref(), Some("9.9.9"));
        // The automatic check keeps a skipped version hidden.
        core.on_update_checked(None, Ok(Some(update("9.9.9"))));
        assert_eq!(core.update_view().available, None);
        // The user's own check shows it again.
        core.check_for_updates();
        let id = core.tasks.last().unwrap().task.id;
        core.on_update_checked(Some(id), Ok(Some(update("9.9.9"))));
        assert_eq!(core.update_view().available.unwrap().version, "9.9.9");
        assert_eq!(core.update_view().skipped, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_users_check_shows_a_failure() {
        let (root, mut core) = test_core("failure");
        core.on_update_checked(None, Err(CheckError::RateLimited));
        assert_eq!(core.update_view().error, None);
        core.check_for_updates();
        let id = core.tasks.last().unwrap().task.id;
        core.on_update_checked(Some(id), Err(CheckError::RateLimited));
        let error = core.update_view().error.unwrap();
        assert!(error.contains("limited"), "{error}");
        // Up to date clears the message and the release.
        core.on_update_checked(None, Ok(None));
        assert_eq!(core.update_view().error, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_automatic_check_runs_only_when_allowed_and_due() {
        let (root, mut core) = test_core("due");
        core.update_auto_after = std::time::Instant::now();
        // Not allowed for this engine: nothing starts.
        core.check_for_updates_when_due();
        assert!(!core.update_auto_running);
        core.update_auto = true;
        core.settings.check_for_updates_daily = false;
        core.check_for_updates_when_due();
        assert!(!core.update_auto_running);
        core.settings.check_for_updates_daily = true;
        core.update.last_check_ms = Some(now_ms());
        core.check_for_updates_when_due();
        assert!(!core.update_auto_running, "checked less than a day ago");
        core.update.last_check_ms = Some(now_ms() - check::CHECK_INTERVAL_MS);
        // The bad proxy makes the request fail at once; no network is used.
        core.check_for_updates_when_due();
        assert!(core.update_auto_running);
        assert!(core.update.last_check_ms.unwrap() + 1000 > now_ms());
        let _ = std::fs::remove_dir_all(&root);
    }
}
