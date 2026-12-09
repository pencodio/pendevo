//! `pendevo update` on the app's side (roadmap 27.3): what PenDevo knows about its own
//! updates, Check for updates, and Update and restart, each through the same commands the
//! Settings page and the update dialog send.

use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, Snapshot, TaskKind, TaskState, UpdateFailure, UpdateStage};
use crate::command_pipe::protocol::{
    Failure, FailureKind, Progress, UpdateOffer, UpdateRollback, UpdateStatus,
};
use crate::command_pipe::server::closing_failure;

/// How often a request looks at the engine's snapshot.
const POLL: Duration = Duration::from_millis(150);

/// How long a request waits for the engine to take its command.
const START_WAIT: Duration = Duration::from_secs(10);

/// How often a download's progress line is sent at most.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

/// Returns what PenDevo knows about its own updates.
///
/// * `snapshot` - the engine's latest snapshot.
pub(super) fn update_status(snapshot: &Snapshot) -> UpdateStatus {
    let view = &snapshot.update;
    let available = view.available.as_ref().map(offer);
    let (stage, failure) = match view.install.as_ref().map(|install| &install.stage) {
        None => (None, None),
        Some(UpdateStage::Downloading { .. }) => (Some("downloading"), None),
        Some(UpdateStage::Checking) => (Some("checking"), None),
        Some(UpdateStage::Stopping) => (Some("stopping"), None),
        Some(UpdateStage::Restarting) => (Some("restarting"), None),
        Some(UpdateStage::Failed(failure)) => (Some("failed"), Some(failure_text(failure))),
    };
    UpdateStatus {
        current: view.current.clone(),
        available,
        skipped: view.skipped.clone(),
        skipped_release: view.skipped_release.as_ref().map(offer),
        last_check_ms: view.last_check_ms,
        up_to_date_checked_ms: view.up_to_date_checked_ms,
        check_error: view.error.clone(),
        would_stop: would_stop(snapshot),
        stage: stage.map(str::to_owned),
        failure,
        rolled_back: view.rolled_back.as_ref().map(|rolled| UpdateRollback {
            failed: rolled.failed.clone(),
            restored: rolled.restored.clone(),
            reason: rolled.reason.clone(),
        }),
    }
}

/// Returns a release as `pendevo update` shows it.
///
/// * `release` - the release a check found.
fn offer(release: &crate::update::check::AvailableUpdate) -> UpdateOffer {
    UpdateOffer {
        version: release.version.clone(),
        published: release.published.clone(),
        file: release.manifest.file.clone(),
        size: release.manifest.size,
        page: release.page.clone(),
    }
}

/// Returns a failed update's reason as one text.
///
/// * `failure` - how the update failed.
pub(super) fn failure_text(failure: &UpdateFailure) -> String {
    match failure {
        UpdateFailure::Mismatch { expected, found } => format!(
            "The download does not match the release manifest (expected {expected}, found {found}). It may have been damaged on the way, or changed; it was deleted."
        ),
        UpdateFailure::Download(message) => format!("The download failed: {message}"),
        UpdateFailure::CannotInstall(message) => message.clone(),
    }
}

/// Returns what an update stops now and starts again after the restart, as the update dialog
/// lists it: the Web proxy, the running projects, database instances and Mailpit, and the
/// running tasks, which are cancelled.
///
/// * `snapshot` - the engine's latest snapshot.
fn would_stop(snapshot: &Snapshot) -> Vec<String> {
    let mut items = Vec::new();
    if snapshot.proxy.state.is_up() {
        match snapshot.proxy.port {
            Some(port) => items.push(format!("Web proxy (port {})", port.0)),
            None => items.push("Web proxy".to_owned()),
        }
    }
    for view in &snapshot.projects {
        if matches!(
            view.status,
            crate::api::ProjectStatus::Starting
                | crate::api::ProjectStatus::Running
                | crate::api::ProjectStatus::Stopping
        ) {
            items.push(view.project.name.to_string());
        }
    }
    for view in &snapshot.instances {
        if view.state.is_up() {
            items.push(format!(
                "{} (port {})",
                view.instance.name, view.instance.port.0
            ));
        }
    }
    if snapshot.mailpit.state.is_up() {
        items.push("Mailpit".to_owned());
    }
    for task in &snapshot.tasks {
        if task.state == TaskState::Running {
            items.push(format!(
                "{} (cancelled, not started again)",
                crate::engine::task_title(&task.kind)
            ));
        }
    }
    items
}

/// Check for updates, as the button in Settings › General › Updates does, and waits for the
/// answer. A check that runs already is waited for instead.
///
/// * `core` - the handle to the engine.
/// * `timeout` - how long to wait.
/// * `keep_skipped` - a release the user skipped stays skipped (`pendevo update --yes`
///   without a version, roadmap 42.6); the button shows it again.
///
/// Returns what PenDevo knows after the check (`check_error` when it failed), or why the
/// check did not end.
pub(super) fn check_for_updates(
    core: &CoreHandle,
    timeout: Duration,
    keep_skipped: bool,
) -> Result<UpdateStatus, Failure> {
    let is_check = |kind: &TaskKind| *kind == TaskKind::CheckForUpdates;
    let snapshot = core.snapshot();
    let skipped_before = snapshot.update.skipped.clone();
    let running = snapshot
        .tasks
        .iter()
        .find(|task| is_check(&task.kind) && task.state == TaskState::Running)
        .map(|task| task.id);
    let known: Vec<u64> = snapshot
        .tasks
        .iter()
        .filter(|task| is_check(&task.kind))
        .map(|task| task.id)
        .collect();
    if running.is_none() {
        core.send(Command::CheckForUpdates);
    }
    let started = Instant::now();
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        let task = snapshot.tasks.iter().find(|task| match running {
            Some(id) => task.id == id,
            None => is_check(&task.kind) && !known.contains(&task.id),
        });
        match task {
            Some(task) if task.state == TaskState::Cancelled => {
                return Err(Failure::new(
                    FailureKind::Failed,
                    "The check for updates was cancelled in PenDevo. Run the command again.",
                ));
            }
            Some(task) if task.state != TaskState::Running => {
                let status = update_status(&snapshot);
                return Ok(match skipped_before.filter(|_| keep_skipped) {
                    Some(skipped) => skip_again(core, status, skipped),
                    None => status,
                });
            }
            Some(_) => {}
            None if started.elapsed() >= START_WAIT => {
                return Err(Failure::new(
                    FailureKind::Failed,
                    "PenDevo did not start the check for updates. Run the command again.",
                ));
            }
            None => {}
        }
        if started.elapsed() >= timeout || crate::command_pipe::client_gone() {
            return Err(Failure::new(
                FailureKind::StillRunning,
                format!(
                    "GitHub has not answered within {} s; PenDevo goes on with the check. Run the command again in a moment.",
                    timeout.as_secs()
                ),
            ));
        }
    }
}

/// Skips a release again that the check showed again because the user had skipped it
/// (roadmap 42.6): the check found that very version, so it is hidden once more and the
/// status names it as the skipped release, not as the one to install.
///
/// * `core` - the handle to the engine.
/// * `status` - what PenDevo knows after the check.
/// * `skipped` - the version the user had skipped before the check.
///
/// Returns the status with the release moved to `skipped_release`.
fn skip_again(core: &CoreHandle, mut status: UpdateStatus, skipped: String) -> UpdateStatus {
    let shown_again = status
        .available
        .as_ref()
        .is_some_and(|release| release.version == skipped);
    if !shown_again {
        return status;
    }
    core.send(Command::SkipUpdate(skipped.clone()));
    status.skipped_release = status.available.take();
    status.skipped = Some(skipped);
    status
}

/// Update and restart, as the update dialog does: downloads the release zip (progress lines),
/// checks it, stops everything and replaces the files. Answers once PenDevo restarts; the
/// client then waits for the new version.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `version` - the version to install: the one the last check found.
/// * `timeout` - how long the download, the check and the stop may take.
/// * `progress` - where progress lines go.
///
/// Returns what PenDevo knows as it restarts, or why the update did not run.
pub(super) fn install_update(
    core: &CoreHandle,
    snapshot: &Snapshot,
    version: &str,
    timeout: Duration,
    progress: &mut dyn FnMut(Progress),
) -> Result<UpdateStatus, Failure> {
    let view = &snapshot.update;
    if let Some(install) = &view.install
        && !matches!(install.stage, UpdateStage::Failed(_))
    {
        return Err(Failure::new(
            FailureKind::Refused,
            format!(
                "An update to PenDevo {} runs already; PenDevo restarts once it is done.",
                install.version
            ),
        ));
    }
    // A release the user skipped is installed only when the command names it (roadmap 42.6).
    let Some(release) = view
        .available
        .as_ref()
        .or(view.skipped_release.as_ref())
        .filter(|release| release.version == version)
    else {
        return Err(Failure::new(
            FailureKind::Refused,
            format!(
                "PenDevo {version} is not the newer release the last check found. Run pendevo update --check first."
            ),
        ));
    };
    let file = release.manifest.file.clone();
    if view.install.is_some() {
        // The failure of an earlier try is forgotten first, so only this try's end is read.
        core.send(Command::DismissUpdateFailure);
    }
    core.send(Command::InstallUpdate(version.to_owned()));
    let started = Instant::now();
    let mut seen = false;
    let mut last_step = String::new();
    let mut last_progress: Option<Instant> = None;
    let mut send = |step: String, done: u64, total: Option<u64>, force: bool| {
        let due = last_progress.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY);
        if force || due {
            progress(Progress {
                step,
                done_bytes: done,
                total_bytes: total,
                source: None,
            });
            last_progress = Some(Instant::now());
        }
    };
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        let stage = snapshot
            .update
            .install
            .as_ref()
            .filter(|install| install.version == version)
            .map(|install| install.stage.clone());
        let step = match &stage {
            None if seen => {
                return Err(Failure::new(
                    FailureKind::Failed,
                    "The update was cancelled in PenDevo. Nothing was changed.",
                ));
            }
            None if started.elapsed() >= START_WAIT => {
                return Err(Failure::new(
                    FailureKind::Failed,
                    "PenDevo did not start the update. Run the command again.",
                ));
            }
            None => continue,
            Some(UpdateStage::Failed(failure)) => {
                if !seen && started.elapsed() < START_WAIT {
                    // An earlier failure, not forgotten yet.
                    continue;
                }
                return Err(Failure::new(
                    FailureKind::Failed,
                    format!(
                        "{} Nothing was changed: PenDevo and everything it runs stay as they are.",
                        failure_text(failure)
                    ),
                ));
            }
            Some(UpdateStage::Restarting) => return Ok(update_status(&snapshot)),
            Some(UpdateStage::Downloading { done, total, .. }) => {
                seen = true;
                send(format!("Downloading {file}"), *done, Some(*total), false);
                "downloading".to_owned()
            }
            Some(UpdateStage::Checking) => {
                seen = true;
                "Checking the size and SHA-256 against the release manifest".to_owned()
            }
            Some(UpdateStage::Stopping) => {
                seen = true;
                "Stopping projects, databases and services".to_owned()
            }
        };
        if step != "downloading" && step != last_step {
            send(step.clone(), 0, None, true);
        }
        last_step = step;
        if started.elapsed() >= timeout || crate::command_pipe::client_gone() {
            return Err(Failure::new(
                FailureKind::StillRunning,
                format!(
                    "The update is still running after {} s; PenDevo goes on with it and restarts once it is done. Run pendevo version in a moment, or give a longer --timeout.",
                    timeout.as_secs()
                ),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{RolledBack, UpdateInstall, UpdateView};
    use crate::update::check::AvailableUpdate;
    use crate::update::manifest::ReleaseManifest;
    use std::sync::{Arc, RwLock};

    fn release() -> AvailableUpdate {
        AvailableUpdate {
            version: "0.3.0".to_owned(),
            notes: String::new(),
            published: "2026-12-04".to_owned(),
            page: "https://github.com/pencodio/pendevo/releases/tag/v0.3.0".to_owned(),
            zip_url: String::new(),
            manifest: ReleaseManifest {
                version: "0.3.0".to_owned(),
                file: "pendevo-0.3.0-windows-x64.zip".to_owned(),
                size: 18_000_000,
                sha256: "0".repeat(64),
            },
        }
    }

    /// Makes a handle whose snapshot the test sets, and the receiver of its commands.
    fn handle(
        snapshot: Snapshot,
    ) -> (
        CoreHandle,
        Arc<RwLock<Arc<Snapshot>>>,
        std::sync::mpsc::Receiver<Command>,
    ) {
        let slot = Arc::new(RwLock::new(Arc::new(snapshot)));
        let (sender, receiver) = std::sync::mpsc::channel();
        (CoreHandle::new(sender, Arc::clone(&slot)), slot, receiver)
    }

    #[test]
    fn the_status_names_the_release_the_stage_and_a_rollback() {
        let snapshot = Snapshot {
            update: UpdateView {
                current: "0.2.0".to_owned(),
                available: Some(release()),
                install: Some(UpdateInstall {
                    version: "0.3.0".to_owned(),
                    stage: UpdateStage::Failed(UpdateFailure::CannotInstall(
                        "read only".to_owned(),
                    )),
                }),
                rolled_back: Some(RolledBack {
                    failed: "0.2.5".to_owned(),
                    restored: "0.2.0".to_owned(),
                    reason: "ended".to_owned(),
                }),
                ..UpdateView::default()
            },
            ..Snapshot::default()
        };
        let status = update_status(&snapshot);
        assert_eq!(status.current, "0.2.0");
        assert_eq!(status.available.unwrap().size, 18_000_000);
        assert_eq!(status.stage.as_deref(), Some("failed"));
        assert_eq!(status.failure.as_deref(), Some("read only"));
        assert_eq!(status.rolled_back.unwrap().failed, "0.2.5");
        assert!(status.would_stop.is_empty());
    }

    #[test]
    fn an_update_is_answered_when_pendevo_restarts_and_a_failure_says_nothing_changed() {
        let mut snapshot = Snapshot::default();
        snapshot.update.available = Some(release());
        let (core, slot, receiver) = handle(snapshot.clone());
        // Not the release the check found.
        let refused = install_update(
            &core,
            &snapshot,
            "0.4.0",
            Duration::from_secs(5),
            &mut |_| {},
        );
        assert_eq!(refused.unwrap_err().kind, FailureKind::Refused);

        let mut restarting = snapshot.clone();
        restarting.update.install = Some(UpdateInstall {
            version: "0.3.0".to_owned(),
            stage: UpdateStage::Restarting,
        });
        let writer = Arc::clone(&slot);
        let changer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let mut downloading = (*writer.read().unwrap()).as_ref().clone();
            downloading.update.install = Some(UpdateInstall {
                version: "0.3.0".to_owned(),
                stage: UpdateStage::Downloading {
                    task: 1,
                    done: 5,
                    total: 10,
                },
            });
            *writer.write().unwrap() = Arc::new(downloading);
            std::thread::sleep(Duration::from_millis(400));
            *writer.write().unwrap() = Arc::new(restarting);
        });
        let mut lines = Vec::new();
        let status = install_update(
            &core,
            &snapshot,
            "0.3.0",
            Duration::from_secs(10),
            &mut |line| {
                lines.push(line.step);
            },
        )
        .unwrap();
        changer.join().unwrap();
        assert_eq!(status.stage.as_deref(), Some("restarting"));
        assert!(
            matches!(receiver.try_recv(), Ok(Command::InstallUpdate(version)) if version == "0.3.0")
        );
        assert_eq!(
            lines.first().map(String::as_str),
            Some("Downloading pendevo-0.3.0-windows-x64.zip")
        );

        let mut failed = snapshot.clone();
        failed.update.install = Some(UpdateInstall {
            version: "0.3.0".to_owned(),
            stage: UpdateStage::Downloading {
                task: 2,
                done: 0,
                total: 10,
            },
        });
        *slot.write().unwrap() = Arc::new(failed.clone());
        let writer = Arc::clone(&slot);
        let changer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            let mut now = failed;
            now.update.install = Some(UpdateInstall {
                version: "0.3.0".to_owned(),
                stage: UpdateStage::Failed(UpdateFailure::Download("offline".to_owned())),
            });
            *writer.write().unwrap() = Arc::new(now);
        });
        let error = install_update(
            &core,
            &snapshot,
            "0.3.0",
            Duration::from_secs(10),
            &mut |_| {},
        )
        .unwrap_err();
        changer.join().unwrap();
        assert!(error.message.contains("offline"), "{}", error.message);
        assert!(
            error.message.contains("Nothing was changed"),
            "{}",
            error.message
        );
    }
}

#[cfg(test)]
mod skipped_tests {
    use super::*;
    use crate::api::UpdateInstall;
    use crate::update::check::AvailableUpdate;
    use crate::update::manifest::ReleaseManifest;
    use std::sync::{Arc, RwLock};

    fn release() -> AvailableUpdate {
        AvailableUpdate {
            version: "0.3.0".to_owned(),
            notes: String::new(),
            published: "2026-12-04".to_owned(),
            page: String::new(),
            zip_url: String::new(),
            manifest: ReleaseManifest {
                version: "0.3.0".to_owned(),
                file: "pendevo-0.3.0-windows-x64.zip".to_owned(),
                size: 18_000_000,
                sha256: "0".repeat(64),
            },
        }
    }

    /// The check `pendevo update --yes` runs found the very version the user skipped: it is
    /// skipped again and named as the skipped release, not as the one to install (42.6).
    #[test]
    fn a_skipped_release_found_again_stays_skipped() {
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (sender, receiver) = std::sync::mpsc::channel();
        let core = CoreHandle::new(sender, slot);
        let found = UpdateStatus {
            available: Some(offer(&release())),
            ..UpdateStatus::default()
        };
        let status = skip_again(&core, found.clone(), "0.3.0".to_owned());
        assert_eq!(status.available, None);
        assert_eq!(status.skipped.as_deref(), Some("0.3.0"));
        assert_eq!(
            status.skipped_release.map(|release| release.version),
            Some("0.3.0".to_owned())
        );
        assert!(
            matches!(receiver.try_recv(), Ok(Command::SkipUpdate(version)) if version == "0.3.0")
        );
        // A newer release than the skipped one is offered as it is.
        let status = skip_again(&core, found, "0.2.5".to_owned());
        assert_eq!(
            status.available.map(|release| release.version),
            Some("0.3.0".to_owned())
        );
        assert!(receiver.try_recv().is_err());
    }

    /// `pendevo update --yes 0.3.0` installs a release the user skipped: the request names it.
    #[test]
    fn a_named_skipped_release_is_installed() {
        let mut snapshot = Snapshot::default();
        snapshot.update.skipped = Some("0.3.0".to_owned());
        snapshot.update.skipped_release = Some(release());
        assert_eq!(
            update_status(&snapshot)
                .skipped_release
                .map(|release| release.file),
            Some("pendevo-0.3.0-windows-x64.zip".to_owned())
        );
        let mut restarting = snapshot.clone();
        restarting.update.install = Some(UpdateInstall {
            version: "0.3.0".to_owned(),
            stage: UpdateStage::Restarting,
        });
        let slot = Arc::new(RwLock::new(Arc::new(restarting)));
        let (sender, receiver) = std::sync::mpsc::channel();
        let core = CoreHandle::new(sender, slot);
        let status = install_update(
            &core,
            &snapshot,
            "0.3.0",
            Duration::from_secs(5),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(status.stage.as_deref(), Some("restarting"));
        assert!(
            matches!(receiver.try_recv(), Ok(Command::InstallUpdate(version)) if version == "0.3.0")
        );
    }
}
