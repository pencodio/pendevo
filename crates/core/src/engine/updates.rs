//! PenDevo's own updates (roadmap 27.2, 27.3): the daily automatic check, Check for updates in
//! Settings › General › Updates, Skip this version, and Update and restart: the download and
//! its check, the stop of everything that runs, the swap of the files, and what the new
//! version (or the old one after a rollback) takes over once it has loaded.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::{Core, Event, now_ms};
use crate::VERSION;
use crate::api::{
    RolledBack, TaskKind, TaskState, UpdateFailure, UpdateInstall, UpdateStage, UpdateView,
};
use crate::catalog::download::Downloader;
use crate::update::check::{self, AvailableUpdate, CheckError};
use crate::update::install::{self, PrepareError};
use crate::update::restart::{self, ResumeList};

/// How long an update waits for everything to stop before it replaces the files anyway; what
/// still runs then ends with the old PenDevo, as with Close anyway.
const STOP_LIMIT: Duration = Duration::from_secs(120);

/// An update that runs: Update and restart was confirmed for a version.
#[derive(Debug, Clone)]
pub(super) struct UpdateRun {
    /// The version being installed.
    version: String,
    /// The step it is at, or how it failed.
    stage: UpdateStage,
    /// The folder with the new files, once the download passed its check.
    staged: Option<PathBuf>,
    /// What ran when the stop began, to start again after the restart.
    resume: ResumeList,
    /// When the stop began.
    stopping_since: Option<Instant>,
}

impl UpdateRun {
    /// Makes an update that failed before anything was changed.
    ///
    /// * `version` - the version that was to be installed.
    /// * `failure` - why it failed.
    fn failed(version: &str, failure: UpdateFailure) -> UpdateRun {
        UpdateRun {
            version: version.to_owned(),
            stage: UpdateStage::Failed(failure),
            staged: None,
            resume: ResumeList::default(),
            stopping_since: None,
        }
    }
}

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
        let install = self.update_run.as_ref().map(|run| {
            let mut stage = run.stage.clone();
            if let UpdateStage::Downloading { task, done, total } = &mut stage
                && let Some(entry) = self.tasks.iter().find(|entry| entry.task.id == *task)
            {
                *done = entry.task.done_bytes;
                if let Some(size) = entry.task.total_bytes {
                    *total = size;
                }
            }
            UpdateInstall {
                version: run.version.clone(),
                stage,
            }
        });
        UpdateView {
            current: VERSION.to_owned(),
            last_check_ms: self.update.last_check_ms,
            available: self.update.shown().cloned(),
            skipped: self.update.skipped_version.clone(),
            skipped_release: self
                .update
                .available
                .as_ref()
                .filter(|_| self.update.shown().is_none())
                .cloned(),
            error: self.update_error.clone(),
            install,
            rolled_back: self.update_rolled_back.clone(),
            restart: self.update_restart,
            release_date: crate::update::age::release_date().map(str::to_owned),
            old_notice_hidden_until_ms: self.update.old_notice_hidden_until_ms,
            up_to_date_checked_ms: self.update.up_to_date_checked_ms(),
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
                match &found {
                    Some(update) => tracing::info!("PenDevo {} is available", update.version),
                    None => self.update.note_up_to_date(VERSION, now_ms()),
                }
                self.update.available = found;
                self.update.retry_at_ms = None;
                self.update_error = None;
                self.save_update_state();
            }
            Err(CheckError::Cancelled) => {}
            Err(error) => {
                if by_user {
                    tracing::warn!("Check for updates failed: {error}");
                    self.update_error = Some(error.to_string());
                } else {
                    tracing::info!("The daily update check failed: {error}");
                }
                // The automatic check tries again in an hour, not a day (owner, 2026-12-05).
                self.update.note_failed_check(now_ms());
                self.save_update_state();
            }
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

    /// Hide for 30 days on the old build notice (1.1q): the notice stays away for 30 days,
    /// also across starts.
    pub(super) fn hide_old_build_notice(&mut self) {
        self.update.old_notice_hidden_until_ms =
            Some(now_ms().saturating_add(crate::update::age::HIDE_FOR_MS));
        self.save_update_state();
        self.dirty = true;
    }

    /// Update and restart, confirmed for a version (4.2): checks that PenDevo can replace its
    /// files, then downloads the release zip as a task with a Cancel. A click while an update
    /// runs is ignored; after a failure it starts again (Try again).
    ///
    /// * `version` - the version the user confirmed.
    pub(super) fn install_update(&mut self, version: &str) {
        if let Some(run) = &self.update_run
            && !matches!(run.stage, UpdateStage::Failed(_))
        {
            return;
        }
        let Some(update) = self
            .update
            .available
            .as_ref()
            .filter(|update| update.version == version)
            .cloned()
        else {
            return;
        };
        self.dirty = true;
        let Some(app) = self.update_app.clone() else {
            self.update_run = Some(UpdateRun::failed(
                version,
                UpdateFailure::CannotInstall(
                    "Only the PenDevo app updates itself; this PenDevo was not started from pendevo.exe."
                        .to_owned(),
                ),
            ));
            return;
        };
        if let Err(message) = install::check_replaceable(&app) {
            tracing::warn!("Update to PenDevo {version}: {message}");
            self.update_run = Some(UpdateRun::failed(
                version,
                UpdateFailure::CannotInstall(message),
            ));
            return;
        }
        let (id, cancel) = self.add_task(
            TaskKind::DownloadUpdate {
                version: version.to_owned(),
            },
            "Downloading",
        );
        self.update_run = Some(UpdateRun {
            version: version.to_owned(),
            stage: UpdateStage::Downloading {
                task: id,
                done: 0,
                total: update.manifest.size,
            },
            staged: None,
            resume: ResumeList::default(),
            stopping_since: None,
        });
        tracing::info!(
            "Update to PenDevo {version}: downloading {}",
            update.zip_url
        );
        let downloader = self.downloader.clone();
        let events = self.events.clone();
        let data = self.paths.data().to_path_buf();
        std::thread::spawn(move || {
            let progress_events = events.clone();
            let mut progress = |done: u64, total: Option<u64>| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: "Downloading".to_owned(),
                    done,
                    total,
                });
            };
            let checking_events = events.clone();
            let mut checking = || {
                let _ = checking_events.send(Event::UpdateChecking { id });
            };
            let result = install::download_and_stage(
                &downloader,
                &update,
                &data,
                &mut progress,
                &cancel,
                &mut checking,
            );
            let _ = events.send(Event::UpdatePrepared { id, result });
        });
    }

    /// Returns the update that runs, when its download is the given task.
    ///
    /// * `id` - the download's task.
    fn update_of_task(&mut self, id: u64) -> Option<&mut UpdateRun> {
        self.update_run.as_mut().filter(|run| match run.stage {
            UpdateStage::Downloading { task, .. } => task == id,
            UpdateStage::Checking => true,
            _ => false,
        })
    }

    /// The download is complete: its check starts (4.2b, the second step).
    ///
    /// * `id` - the download's task.
    pub(super) fn on_update_checking(&mut self, id: u64) {
        if let Some(run) = self.update_of_task(id) {
            run.stage = UpdateStage::Checking;
            self.dirty = true;
        }
    }

    /// The download was checked: on success everything is stopped next; a download that does
    /// not match the manifest, failed, or cannot be installed changes nothing (4.2c, 4.2d).
    /// A Cancel ends the update quietly.
    ///
    /// * `id` - the download's task.
    /// * `result` - the folder with the new files, or why not.
    pub(super) fn on_update_prepared(&mut self, id: u64, result: Result<PathBuf, PrepareError>) {
        if self.update_of_task(id).is_none() {
            return;
        }
        self.dirty = true;
        if self.is_cancel_asked(id) || result == Err(PrepareError::Cancelled) {
            self.finish_task_quietly(id, TaskState::Cancelled);
            self.update_run = None;
            return;
        }
        let failure = match result {
            Ok(staged) => {
                self.finish_task_quietly(id, TaskState::Done);
                self.stop_for_update(staged);
                return;
            }
            Err(PrepareError::Mismatch { expected, found }) => {
                UpdateFailure::Mismatch { expected, found }
            }
            Err(PrepareError::Download(message)) => UpdateFailure::Download(message),
            Err(PrepareError::CannotInstall(message)) => UpdateFailure::CannotInstall(message),
            Err(PrepareError::Cancelled) => return,
        };
        let message = failure_text(&failure);
        tracing::warn!("Update failed: {message}");
        self.finish_task_quietly(id, TaskState::Failed { message });
        if let Some(run) = &mut self.update_run {
            run.stage = UpdateStage::Failed(failure);
        }
    }

    /// Notes what runs now and stops everything, as quitting does (decision 4): the projects,
    /// the database instances, Mailpit, the Web proxy; running tasks are cancelled.
    ///
    /// * `staged` - the folder with the new files.
    fn stop_for_update(&mut self, staged: PathBuf) {
        let resume = self.resume_list();
        let Some(run) = &mut self.update_run else {
            return;
        };
        tracing::info!(
            "Update to PenDevo {}: the download passed its check; stopping what runs",
            run.version
        );
        run.stage = UpdateStage::Stopping;
        run.staged = Some(staged);
        run.resume = resume;
        run.stopping_since = Some(Instant::now());
        self.stop_all_for_exit();
    }

    /// Returns what runs now: the Web proxy, Mailpit, the database instances and the projects.
    fn resume_list(&self) -> ResumeList {
        ResumeList {
            proxy: self.proxy.is_up(),
            mailpit: self.mailpit.is_up(),
            instances: self
                .instances
                .iter()
                .filter(|entry| entry.is_up())
                .map(|entry| entry.instance.name.clone())
                .collect(),
            projects: self
                .projects
                .iter()
                .filter(|entry| entry.is_up())
                .map(|entry| entry.project.name.as_str().to_owned())
                .collect(),
        }
    }

    /// Replaces the files once everything has stopped (or after [`STOP_LIMIT`]): the window
    /// then closes and the new version starts. When the files cannot be replaced, nothing was
    /// changed and what ran is started again. Called on every tick of the engine.
    pub(super) fn continue_update(&mut self) {
        let Some(run) = &self.update_run else {
            return;
        };
        if run.stage != UpdateStage::Stopping {
            return;
        }
        let stopped = self.closing.as_ref().is_some_and(|closing| closing.done);
        let late = run
            .stopping_since
            .is_some_and(|since| since.elapsed() >= STOP_LIMIT);
        if !stopped && !late {
            return;
        }
        if !stopped {
            tracing::warn!(
                "Update: not everything stopped within {} s; the files are replaced anyway and what still runs ends with this PenDevo",
                STOP_LIMIT.as_secs()
            );
        }
        let version = run.version.clone();
        let resume = run.resume.clone();
        let staged = run.staged.clone().unwrap_or_default();
        let app_dir = self
            .update_app
            .as_ref()
            .and_then(|app| app.parent())
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let swapped = restart::swap(
            self.paths.data(),
            &app_dir,
            &staged,
            VERSION,
            &version,
            &resume,
        );
        self.dirty = true;
        match swapped {
            Ok(()) => {
                if let Some(run) = &mut self.update_run {
                    run.stage = UpdateStage::Restarting;
                }
                self.update_restart = true;
            }
            Err(message) => {
                tracing::warn!("Update to PenDevo {version}: {message}");
                if let Some(run) = &mut self.update_run {
                    run.stage = UpdateStage::Failed(UpdateFailure::CannotInstall(message));
                }
                // Nothing was changed: PenDevo goes on and starts again what ran.
                self.closing = None;
                self.closing_waits_for_tasks = false;
                self.sync_dns();
                self.start_resumed(&resume);
            }
        }
    }

    /// Close of a failed update's dialog: the failure is forgotten, so Update and restart
    /// shows the confirmation again.
    pub(super) fn dismiss_update_failure(&mut self) {
        if self
            .update_run
            .as_ref()
            .is_some_and(|run| matches!(run.stage, UpdateStage::Failed(_)))
        {
            self.update_run = None;
            self.dirty = true;
        }
    }

    /// Takes over from an update once the engine has loaded: an update to this version is
    /// noted as done (the old version's watch sees it) and its old files are deleted on a
    /// worker; after a rollback, the notice is kept to show once. What ran before is started
    /// with the rest of the start (`start_on_open`).
    pub(super) fn take_over_after_update(&mut self) {
        let after = restart::after_load(self.paths.data(), VERSION);
        self.update_resume = after.resume;
        if let Some(record) = after.rolled_back {
            self.update_rolled_back = Some(RolledBack {
                failed: record.failed,
                restored: record.restored,
                reason: record.reason,
            });
            self.dirty = true;
        }
        let Some(app_dir) = self
            .update_app
            .as_ref()
            .and_then(|app| app.parent())
            .map(std::path::Path::to_path_buf)
        else {
            return;
        };
        if after.clean_up || restart::has_old_files(&app_dir) {
            let data = self.paths.data().to_path_buf();
            std::thread::spawn(move || restart::remove_old_files_patiently(&data, &app_dir));
        }
    }

    /// Starts again what ran before an update or a rollback; what runs already or is gone is
    /// left out.
    ///
    /// * `resume` - what ran.
    pub(super) fn start_resumed(&mut self, resume: &ResumeList) {
        if resume.is_empty() {
            return;
        }
        tracing::info!(
            "Starting again what ran before the update: {}",
            resume_text(resume)
        );
        let instances: Vec<String> = resume
            .instances
            .iter()
            .filter(|name| {
                self.instances
                    .iter()
                    .any(|entry| entry.instance.name == **name && !entry.is_up())
            })
            .cloned()
            .collect();
        let projects: Vec<crate::project::ProjectId> = self
            .projects
            .iter()
            .filter(|entry| {
                resume
                    .projects
                    .contains(&entry.project.name.as_str().to_owned())
                    && !entry.is_up()
            })
            .map(|entry| entry.project.name.clone())
            .collect();
        self.queue_starts(resume.proxy, resume.mailpit, instances, projects);
    }
}

/// Returns a failed update's reason as one line, for the log and the task.
///
/// * `failure` - how the update failed.
fn failure_text(failure: &UpdateFailure) -> String {
    match failure {
        UpdateFailure::Mismatch { expected, found } => {
            format!(
                "the download does not match the release manifest (expected {expected}, found {found})"
            )
        }
        UpdateFailure::Download(message) | UpdateFailure::CannotInstall(message) => message.clone(),
    }
}

/// Returns what ran as one line for the log: `Web proxy, shop, mysql-8.4`.
///
/// * `resume` - what ran.
fn resume_text(resume: &ResumeList) -> String {
    let mut names: Vec<String> = Vec::new();
    if resume.proxy {
        names.push("Web proxy".to_owned());
    }
    if resume.mailpit {
        names.push("Mailpit".to_owned());
    }
    names.extend(resume.instances.iter().cloned());
    names.extend(resume.projects.iter().cloned());
    names.join(", ")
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
        // pendevo update --yes 9.9.9 can still install it (roadmap 42.6).
        assert_eq!(view.skipped_release.unwrap().version, "9.9.9");
        // The automatic check keeps a skipped version hidden.
        core.on_update_checked(None, Ok(Some(update("9.9.9"))));
        assert_eq!(core.update_view().available, None);
        // The user's own check shows it again.
        core.check_for_updates();
        let id = core.tasks.last().unwrap().task.id;
        core.on_update_checked(Some(id), Ok(Some(update("9.9.9"))));
        assert_eq!(core.update_view().available.unwrap().version, "9.9.9");
        assert_eq!(core.update_view().skipped, None);
        assert_eq!(core.update_view().skipped_release, None);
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
    #[test]
    fn a_failed_automatic_check_tries_again_in_an_hour() {
        let (root, mut core) = test_core("retry");
        core.on_update_checked(None, Err(CheckError::RateLimited));
        let retry = core.update.retry_at_ms.unwrap();
        assert!(retry > now_ms() + check::RETRY_AFTER_FAILURE_MS - 5_000);
        let saved = check::UpdateState::load(core.paths.data(), VERSION);
        assert_eq!(saved.retry_at_ms, Some(retry));
        core.on_update_checked(None, Ok(None));
        assert_eq!(core.update.retry_at_ms, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_check_that_finds_nothing_newer_is_kept_for_the_old_build_notice() {
        let (root, mut core) = test_core("newest");
        assert_eq!(core.update_view().up_to_date_checked_ms, None);
        // A failed check and one that finds a newer release do not count.
        core.on_update_checked(None, Err(CheckError::RateLimited));
        core.on_update_checked(None, Ok(Some(update("9.9.9"))));
        assert_eq!(core.update_view().up_to_date_checked_ms, None);
        // The automatic check found nothing newer: noted, and kept for the next start.
        core.on_update_checked(None, Ok(None));
        let checked = core.update_view().up_to_date_checked_ms.unwrap();
        assert!(checked + 5_000 > now_ms());
        let saved = check::UpdateState::load(core.paths.data(), VERSION);
        assert_eq!(saved.up_to_date_checked_ms(), Some(checked));
        // The user's check counts too.
        core.update.up_to_date = None;
        core.check_for_updates();
        let id = core.tasks.last().unwrap().task.id;
        core.on_update_checked(Some(id), Ok(None));
        assert!(core.update_view().up_to_date_checked_ms.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Makes an app folder with old files for the update tests, and the staged new files.
    ///
    /// * `root` - the test folder.
    ///
    /// Returns the app's exe and the staging folder.
    fn app_and_staging(root: &std::path::Path) -> (PathBuf, PathBuf) {
        let app_dir = root.join("app");
        let staging = root.join("staging");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&staging).unwrap();
        for name in install::APP_FILES {
            std::fs::write(app_dir.join(name), "old").unwrap();
            std::fs::write(staging.join(name), "new").unwrap();
        }
        (app_dir.join(install::APP_FILE), staging)
    }

    #[test]
    fn an_update_without_the_app_or_with_a_bad_download_changes_nothing() {
        let (root, mut core) = test_core("install-fail");
        core.on_update_checked(None, Ok(Some(update("9.9.9"))));
        // Not the app's engine.
        core.install_update("9.9.9");
        let stage = core.update_view().install.unwrap().stage;
        assert!(
            matches!(stage, UpdateStage::Failed(UpdateFailure::CannotInstall(_))),
            "{stage:?}"
        );
        core.dismiss_update_failure();
        assert_eq!(core.update_view().install, None);

        let (app, _) = app_and_staging(&root);
        core.update_app = Some(app.clone());
        // Another version than the one found is ignored.
        core.install_update("9.9.8");
        assert_eq!(core.update_view().install, None);
        core.install_update("9.9.9");
        let id = core.tasks.last().unwrap().task.id;
        assert_eq!(
            core.tasks.last().unwrap().task.kind,
            TaskKind::DownloadUpdate {
                version: "9.9.9".to_owned()
            }
        );
        assert!(matches!(
            core.update_view().install.unwrap().stage,
            UpdateStage::Downloading { task, .. } if task == id
        ));
        core.on_update_checking(id);
        assert_eq!(
            core.update_view().install.unwrap().stage,
            UpdateStage::Checking
        );
        core.on_update_prepared(
            id,
            Err(PrepareError::Mismatch {
                expected: "a".to_owned(),
                found: "b".to_owned(),
            }),
        );
        assert!(matches!(
            core.update_view().install.unwrap().stage,
            UpdateStage::Failed(UpdateFailure::Mismatch { .. })
        ));
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "old");
        assert!(core.closing.is_none(), "nothing was stopped");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_checked_update_stops_everything_then_swaps_the_files_and_restarts() {
        let (root, mut core) = test_core("install-ok");
        core.on_update_checked(None, Ok(Some(update("9.9.9"))));
        let (app, staging) = app_and_staging(&root);
        core.update_app = Some(app.clone());
        core.install_update("9.9.9");
        let id = core.tasks.last().unwrap().task.id;
        core.on_update_prepared(id, Ok(staging));
        assert_eq!(
            core.update_view().install.unwrap().stage,
            UpdateStage::Stopping
        );
        assert!(core.closing.is_some(), "everything stops, as for quitting");
        // Not stopped yet: nothing is replaced.
        core.continue_update();
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "old");
        if let Some(closing) = &mut core.closing {
            closing.done = true;
        }
        core.continue_update();
        let view = core.update_view();
        assert_eq!(view.install.unwrap().stage, UpdateStage::Restarting);
        assert!(view.restart);
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "new");
        let pending = restart::read_pending(core.paths.data()).unwrap();
        assert_eq!(
            (pending.from.as_str(), pending.to.as_str()),
            (VERSION, "9.9.9")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_rollback_is_shown_and_what_ran_is_taken_over() {
        let (root, mut core) = test_core("rolled-back");
        let record = restart::RollbackRecord {
            failed: "9.9.9".to_owned(),
            restored: VERSION.to_owned(),
            reason: "PenDevo 9.9.9 ended with exit code 13".to_owned(),
            resume: ResumeList {
                projects: vec!["shop".to_owned()],
                ..ResumeList::default()
            },
        };
        crate::settings::write_json(&restart::rolled_back_path(core.paths.data()), &record)
            .unwrap();
        core.take_over_after_update();
        let shown = core.update_view().rolled_back.unwrap();
        assert_eq!(shown.failed, "9.9.9");
        assert_eq!(core.update_resume.projects, ["shop"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
