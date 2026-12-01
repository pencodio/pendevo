//! Components in the engine (spec: "Components"): installs and the catalog refresh run as
//! tasks on worker threads; removal is quick and runs on the command thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::{Core, Event, TASK_KEEP, folder_size};
use crate::api::{Components, InstalledComponent, NoticeLevel, Task, TaskKind, TaskState};
use crate::catalog::install::{
    Step, component_dir, install, installed_versions, is_installed, remove,
};
use crate::catalog::refresh::{RefreshReport, refresh};
use crate::catalog::{Catalog, ComponentKind, save_cache};
use crate::databases::instance::instances_using;
use crate::project::projects_using;

/// A task and what the engine needs to manage it.
pub(super) struct TaskEntry {
    pub task: Task,
    cancel: Arc<AtomicBool>,
    /// When it ended; finished tasks leave the snapshot after a few seconds.
    finished: Option<Instant>,
}

/// Returns the time in seconds since 1970.
fn now_unix() -> u64 {
    super::now_ms() / 1000
}

/// Turns an install step into the task's step text and byte counts.
///
/// * `step` - what the installer does now.
fn describe(step: Step) -> (String, u64, Option<u64>) {
    match step {
        Step::Downloading { done, total } => ("Downloading".to_owned(), done, total),
        Step::Verifying => ("Checking SHA-256".to_owned(), 0, None),
        Step::Unpacking { done, total } => {
            ("Unpacking".to_owned(), done as u64, Some(total as u64))
        }
        Step::Checking => ("Checking".to_owned(), 0, None),
    }
}

impl Core {
    /// Adds a running task and returns its id and cancel flag.
    ///
    /// * `kind` - what the task does.
    /// * `step` - its first step text.
    pub(super) fn add_task(&mut self, kind: TaskKind, step: &str) -> (u64, Arc<AtomicBool>) {
        let id = self.next_id;
        self.next_id += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.tasks.push(TaskEntry {
            task: Task {
                id,
                kind,
                step: step.to_owned(),
                done_bytes: 0,
                total_bytes: None,
                state: TaskState::Running,
            },
            cancel: Arc::clone(&cancel),
            finished: None,
        });
        (id, cancel)
    }

    /// Finds a task.
    ///
    /// * `id` - its id.
    fn task_mut(&mut self, id: u64) -> Option<&mut TaskEntry> {
        self.tasks.iter_mut().find(|entry| entry.task.id == id)
    }

    /// Downloads and installs a component version on a worker thread.
    ///
    /// * `kind` - the component.
    /// * `version` - a version from the catalog.
    pub(super) fn install(&mut self, kind: ComponentKind, version: &str) {
        let already_running = self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running
                && entry.task.kind
                    == TaskKind::Install {
                        kind,
                        version: version.to_owned(),
                    }
        });
        if already_running {
            return;
        }
        let Some(release) = self.catalog.find(kind, version).cloned() else {
            self.notify(
                NoticeLevel::Error,
                format!("{kind} {version} is not in the catalog. Check for new versions first."),
            );
            return;
        };
        let (id, cancel) = self.add_task(
            TaskKind::Install {
                kind,
                version: version.to_owned(),
            },
            "Downloading",
        );
        let downloader = self.downloader.clone();
        let bin = self.paths.bin();
        let downloads = self.paths.downloads();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let progress_events = events.clone();
            let mut progress = |step: Step| {
                let (step, done, total) = describe(step);
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step,
                    done,
                    total,
                });
            };
            let result = install(
                &downloader,
                &release,
                &bin,
                &downloads,
                &mut progress,
                &cancel,
            );
            let state = match result {
                Ok(_) => TaskState::Done,
                Err(_) if cancel.load(Ordering::SeqCst) => TaskState::Cancelled,
                Err(error) => TaskState::Failed {
                    message: error.to_string(),
                },
            };
            let _ = events.send(Event::TaskFinished { id, state });
        });
    }

    /// Asks a running task to stop.
    ///
    /// * `id` - the task.
    pub(super) fn cancel_task(&mut self, id: u64) {
        if let Some(entry) = self.task_mut(id) {
            entry.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Ends a task without a toast; the caller shows its own message.
    ///
    /// * `id` - the task.
    /// * `state` - how it ended.
    pub(super) fn finish_task_quietly(&mut self, id: u64, state: TaskState) {
        if let Some(entry) = self.task_mut(id) {
            entry.task.state = state;
            entry.finished = Some(Instant::now());
        }
        self.dirty = true;
    }

    /// Applies a progress report of a task.
    ///
    /// * `id` - the task.
    /// * `step` - what it does now.
    /// * `done` - bytes (or files) done.
    /// * `total` - the total, when known.
    pub(super) fn on_task_progress(
        &mut self,
        id: u64,
        step: String,
        done: u64,
        total: Option<u64>,
    ) {
        if let Some(entry) = self.task_mut(id) {
            entry.task.step = step;
            entry.task.done_bytes = done;
            entry.task.total_bytes = total;
        }
    }

    /// Applies the end of a task.
    ///
    /// * `id` - the task.
    /// * `state` - how it ended.
    pub(super) fn on_task_finished(&mut self, id: u64, state: TaskState) {
        let Some(entry) = self.task_mut(id) else {
            return;
        };
        entry.task.state = state.clone();
        entry.finished = Some(Instant::now());
        let kind = entry.task.kind.clone();
        let what = match &kind {
            TaskKind::Install { kind, version } => format!("{} {version}", kind.display_name()),
            TaskKind::Backup { database, .. } => format!("The backup of {database}"),
            TaskKind::Import { database, .. } => format!("The import into {database}"),
            _ => "The task".to_owned(),
        };
        if let TaskKind::Backup { instance, .. } | TaskKind::Import { instance, .. } = &kind {
            let instance = instance.clone();
            self.refresh_backups(&instance);
            self.read_databases(&instance);
        }
        if let TaskKind::Install {
            kind: ComponentKind::Adminer,
            ..
        } = &kind
        {
            let installed = state == TaskState::Done;
            if state != TaskState::Running {
                self.on_adminer_installed(installed);
            }
        }
        match state {
            TaskState::Done => {
                self.rescan_installed();
                if matches!(kind, TaskKind::Install { .. }) {
                    self.notify(NoticeLevel::Success, format!("{what} installed."));
                }
                self.start_waiting_instances();
            }
            TaskState::Failed { message } => {
                self.notify(NoticeLevel::Error, format!("{what} failed. {message}"));
            }
            TaskState::Cancelled | TaskState::Running => {}
        }
    }

    /// Starts instances that were added while their version was still downloading.
    fn start_waiting_instances(&mut self) {
        let bin = self.paths.bin();
        let mut ready = Vec::new();
        for entry in &self.instances {
            let instance = &entry.instance;
            let waiting = self.waiting_for_install.contains(&instance.name);
            if waiting && is_installed(&bin, instance.engine.component(), &instance.version) {
                ready.push(instance.name.clone());
            }
        }
        self.waiting_for_install
            .retain(|name| !ready.contains(name));
        for name in ready {
            self.start_instance(&name);
        }
    }

    /// Drops tasks that ended a few seconds ago.
    pub(super) fn forget_old_tasks(&mut self) {
        let before = self.tasks.len();
        self.tasks.retain(|entry| match entry.finished {
            Some(at) => at.elapsed() < TASK_KEEP,
            None => true,
        });
        if self.tasks.len() != before {
            self.dirty = true;
        }
    }

    /// Removes an installed version, unless a project or instance uses it.
    ///
    /// * `kind` - the component.
    /// * `version` - the version.
    pub(super) fn remove_component(&mut self, kind: ComponentKind, version: &str) {
        let mut projects = Vec::new();
        for entry in &self.projects {
            projects.push(entry.project.clone());
        }
        let mut instances = Vec::new();
        for entry in &self.instances {
            instances.push(entry.instance.clone());
        }
        let used_by_projects = projects_using(&projects, kind, version);
        let used_by_instances = instances_using(&instances, kind, version);
        if !used_by_projects.is_empty() || !used_by_instances.is_empty() {
            let mut names = Vec::new();
            for name in used_by_projects {
                names.push(name.as_str().to_owned());
            }
            names.extend(used_by_instances);
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{} {version} is used by {}. Switch them to another version first.",
                    kind.display_name(),
                    names.join(", ")
                ),
            );
            return;
        }
        match remove(&self.paths.bin(), kind, version) {
            Ok(()) => {
                self.rescan_installed();
                self.notify(
                    NoticeLevel::Success,
                    format!("{} {version} removed.", kind.display_name()),
                );
            }
            Err(error) => self.notify(NoticeLevel::Error, error.to_string()),
        }
    }

    /// Reads the official version lists on a worker thread.
    pub(super) fn refresh_catalog(&mut self) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        let (id, _) = self.add_task(TaskKind::RefreshCatalog, "Checking for new versions");
        let downloader = self.downloader.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let checked_at = now_unix();
            let report = refresh(&downloader, checked_at);
            let _ = events.send(Event::CatalogRefreshed {
                id,
                report,
                checked_at,
            });
        });
    }

    /// Applies a finished catalog refresh: merges and saves the new releases.
    ///
    /// * `id` - the refresh task.
    /// * `report` - what the sources returned.
    /// * `checked_at` - when the refresh ran, Unix seconds.
    pub(super) fn on_catalog_refreshed(&mut self, id: u64, report: RefreshReport, checked_at: u64) {
        self.refreshing = false;
        let mut catalog = self.catalog.clone();
        catalog.merge(report.releases);
        if let Err(error) = save_cache(self.paths.data(), catalog.all(), checked_at) {
            self.notify(NoticeLevel::Error, error.to_string());
        }
        self.catalog = Catalog::load(self.paths.data()).unwrap_or(catalog);
        for (kind, reason) in report.failures {
            self.notify(
                NoticeLevel::Warning,
                format!("Could not check {} versions: {reason}", kind.display_name()),
            );
        }
        self.on_task_finished(id, TaskState::Done);
    }

    /// Lists installed component versions with their size and users. Run after an install,
    /// a removal, or a change to projects or instances.
    pub(super) fn rescan_installed(&mut self) {
        let bin = self.paths.bin();
        let mut projects = Vec::new();
        for entry in &self.projects {
            projects.push(entry.project.clone());
        }
        let mut instances = Vec::new();
        for entry in &self.instances {
            instances.push(entry.instance.clone());
        }
        let mut installed = Vec::new();
        for kind in ComponentKind::ALL {
            for version in installed_versions(&bin, kind) {
                let mut used_by_projects = Vec::new();
                for name in projects_using(&projects, kind, &version) {
                    used_by_projects.push(name.as_str().to_owned());
                }
                installed.push(InstalledComponent {
                    kind,
                    size_bytes: folder_size(&component_dir(&bin, kind, &version)),
                    used_by_projects,
                    used_by_instances: instances_using(&instances, kind, &version),
                    version,
                });
            }
        }
        self.installed = installed;
        self.dirty = true;
    }

    /// Builds the Components view.
    pub(super) fn components_view(&self) -> Components {
        Components {
            installed: self.installed.clone(),
            catalog: self.catalog.all().to_vec(),
            checked_at: self.catalog.checked_at(),
            refreshing: self.refreshing,
        }
    }
}
