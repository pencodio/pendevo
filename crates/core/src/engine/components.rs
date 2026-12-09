//! Components in the engine (spec: "Components"): installs and the catalog refresh run as
//! tasks on worker threads; removal is quick and runs on the command thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::start_times::{Stage, StartReporter, StartTimes};
use super::{Core, Event, TASK_KEEP, folder_size};
use crate::api::{
    Components, InstalledComponent, NoticeLevel, SourceCheck, SourceState, Task, TaskKind,
    TaskState, VersionCheck,
};
use crate::builds::detect::SystemDetector;
use crate::builds::manifest::Source;
use crate::builds::resolve::{
    PinnedBuild, describe_pin, find_by_folder, id_for_pin, is_build_id, resolve,
};
use crate::builds::scan::{ScanReport, clean_temporary_folders, scan_reporting};
use crate::catalog::install::{Step, install_replacing, is_installed, remove_folder};
use crate::catalog::refresh::{REFRESHED_KINDS, RefreshReport, SourceOutcome, refresh_kinds};
use crate::catalog::xdebug::installed_dll;
use crate::catalog::{
    Catalog, ComponentKind, Release, cache_after_refresh, compare_versions, read_cache, save_cache,
};
use crate::project::ProjectId;

/// How many ended creates, and how many ended imports, the snapshot keeps after their task
/// has left it.
const ENDED_TASKS_KEPT: usize = 8;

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

/// Names a task for PenDevo's log, such as "Create project shop" or "Install PHP 8.4.15".
///
/// * `kind` - what the task does.
pub(crate) fn task_title(kind: &TaskKind) -> String {
    match kind {
        TaskKind::Install {
            kind,
            version,
            arch,
        } => format!("Install {}", install_name(*kind, version, *arch)),
        TaskKind::CreateProject { name } => format!("Create project {name}"),
        TaskKind::Backup { instance, database } => {
            format!("Backup of {database} on {instance}")
        }
        TaskKind::DropDatabase { instance, database } => {
            format!("Drop of {database} on {instance}")
        }
        TaskKind::Import {
            instance, database, ..
        } => format!("Import into {database} on {instance}"),
        TaskKind::RefreshCatalog => "Check for new versions".to_owned(),
        TaskKind::CheckForUpdates => "Check for updates".to_owned(),
        TaskKind::DownloadUpdate { version } => format!("Download of PenDevo {version}"),
        TaskKind::Xdebug { php, .. } => format!("Xdebug download for PHP {php}"),
        TaskKind::PeclExtension { php, extension } => {
            format!("PECL extension {extension} for PHP {php}")
        }
        TaskKind::ConnectCloudflare => "Connect Cloudflare".to_owned(),
    }
}

/// Names a component download: "PHP 8.4.15", or "PHP 8.4.15 (x86)" for an x86 build.
///
/// * `kind` - the component.
/// * `version` - its version.
/// * `arch` - the processor of the build.
fn install_name(kind: ComponentKind, version: &str, arch: crate::builds::Arch) -> String {
    match arch {
        crate::builds::Arch::X64 => format!("{} {version}", kind.display_name()),
        crate::builds::Arch::X86 => format!("{} {version} (x86)", kind.display_name()),
    }
}

/// Writes "<task> cancelled" to PenDevo's log when a running task ends as cancelled.
///
/// * `task` - the task before it ends.
/// * `state` - how it ends.
fn log_if_cancelled(task: &Task, state: &TaskState) {
    if task.state == TaskState::Running && *state == TaskState::Cancelled {
        tracing::info!("{} cancelled", task_title(&task.kind));
    }
}

/// Returns how an install task ended. The installer tells a Cancel from a failure by the error
/// it returns, so the cancel flag is not read again: a Cancel pressed after a failure leaves it
/// a failure.
///
/// * `result` - what the install returned.
fn install_end_state<T>(result: Result<T, crate::catalog::install::InstallError>) -> TaskState {
    match result {
        Ok(_) => TaskState::Done,
        Err(error) if error.is_cancelled() => TaskState::Cancelled,
        Err(error) => TaskState::Failed {
            message: error.to_string(),
        },
    }
}

/// Turns an install step into the task's step text and byte counts.
///
/// * `step` - what the installer does now.
fn describe(step: Step) -> (String, u64, Option<u64>) {
    match step {
        Step::Waiting => (
            "Waiting for another download of this build".to_owned(),
            0,
            None,
        ),
        Step::Downloading { done, total } => ("Downloading".to_owned(), done, total),
        Step::Verifying => ("Checking SHA-256".to_owned(), 0, None),
        Step::Unpacking { done, total } => {
            ("Unpacking".to_owned(), done as u64, Some(total as u64))
        }
        Step::Checking => ("Checking".to_owned(), 0, None),
    }
}

/// Returns the id to pin instead of a build id that no folder holds any more: the build in
/// the folder remembered for it, when that folder holds the same version under a new id.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - the build id pinned now.
/// * `remembered` - what was remembered of its build, if anything.
///
/// Returns the new id, or `None` to keep the pin.
fn missing_pin_found_again(
    bin: &Path,
    kind: ComponentKind,
    pin: &str,
    remembered: Option<&PinnedBuild>,
) -> Option<String> {
    if !is_build_id(kind, pin) || resolve(bin, kind, pin).is_some() {
        return None;
    }
    let found = find_by_folder(bin, kind, remembered?)?;
    if found == pin { None } else { Some(found) }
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
    /// * `arch` - the processor of the build, when the catalog has more than one.
    pub(super) fn install(
        &mut self,
        kind: ComponentKind,
        version: &str,
        arch: crate::builds::Arch,
    ) {
        self.install_build(kind, version, arch, None);
    }

    /// Installs Nginx for the Web proxy (0.1), marked so the proxy starts once it is done.
    ///
    /// * `version` - an Nginx version from the catalog.
    /// * `arch` - the processor of the build.
    pub(super) fn install_proxy(&mut self, version: &str, arch: crate::builds::Arch) {
        if let Some(id) = self.install_build(ComponentKind::Nginx, version, arch, None) {
            self.proxy_install = Some(id);
        }
    }

    /// Downloads and installs a component version on a worker thread, possibly to replace an
    /// installed build. The old build is not touched: the caller deletes it once the task
    /// ends as Done.
    ///
    /// * `kind` - the component.
    /// * `version` - a version from the catalog.
    /// * `arch` - the processor of the build, when the catalog has more than one.
    /// * `replaces` - the folder of the build the new one replaces, if any.
    ///
    /// Returns the task's id, or `None` when no install started.
    pub(super) fn install_build(
        &mut self,
        kind: ComponentKind,
        version: &str,
        arch: crate::builds::Arch,
        replaces: Option<PathBuf>,
    ) -> Option<u64> {
        let Some(release) = self.catalog.find_build(kind, version, arch).cloned() else {
            self.notify(
                NoticeLevel::Error,
                format!("{kind} {version} is not in the catalog. Check for new versions first."),
            );
            return None;
        };
        let task_kind = TaskKind::Install {
            kind,
            version: version.to_owned(),
            arch: release.arch,
        };
        let already_running = self
            .tasks
            .iter()
            .any(|entry| entry.task.state == TaskState::Running && entry.task.kind == task_kind);
        if already_running {
            return None;
        }
        let (id, cancel) = self.add_task(task_kind, "Downloading");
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
            let result = install_replacing(
                &downloader,
                &release,
                &bin,
                &downloads,
                replaces.as_deref(),
                &mut progress,
                &cancel,
            );
            let state = install_end_state(result);
            let _ = events.send(Event::TaskFinished { id, state });
        });
        Some(id)
    }

    /// Asks a running task to stop.
    ///
    /// * `id` - the task.
    pub(super) fn cancel_task(&mut self, id: u64) {
        let mut xdebug = None;
        if let Some(entry) = self.task_mut(id) {
            entry.cancel.store(true, Ordering::SeqCst);
            if entry.task.state == TaskState::Running
                && let TaskKind::Xdebug {
                    projects, php_dir, ..
                } = &entry.task.kind
            {
                xdebug = Some((projects.clone(), php_dir.clone()));
            }
        }
        // The waiting projects get their switch off at once, not when the download ends, so
        // a Start or Save before that does not download it again.
        if let Some((projects, php_dir)) = xdebug {
            self.switch_off_after_cancel(id, &projects, &php_dir);
        }
    }

    /// Sets a task's cancel flag, and nothing else.
    ///
    /// * `id` - the task.
    pub(super) fn raise_cancel_flag(&mut self, id: u64) {
        if let Some(entry) = self.task_mut(id) {
            entry.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Asks every running task to stop, for the closing of PenDevo.
    ///
    /// Returns how many tasks were running.
    pub(super) fn cancel_all_tasks(&mut self) -> usize {
        let mut count = 0;
        for entry in &self.tasks {
            if entry.task.state == TaskState::Running {
                entry.cancel.store(true, Ordering::SeqCst);
                count += 1;
            }
        }
        count
    }

    /// Returns whether a task still runs (it has not reported its end yet).
    pub(super) fn has_running_tasks(&self) -> bool {
        self.tasks
            .iter()
            .any(|entry| entry.task.state == TaskState::Running)
    }

    /// Returns whether Cancel was asked for a task.
    ///
    /// * `id` - the task.
    pub(super) fn is_cancel_asked(&self, id: u64) -> bool {
        self.tasks
            .iter()
            .any(|entry| entry.task.id == id && entry.cancel.load(Ordering::SeqCst))
    }

    /// Ends a task without a toast; the caller shows its own message.
    ///
    /// * `id` - the task.
    /// * `state` - how it ended.
    pub(super) fn finish_task_quietly(&mut self, id: u64, state: TaskState) {
        let mut ended = None;
        if let Some(entry) = self.task_mut(id) {
            log_if_cancelled(&entry.task, &state);
            entry.task.state = state;
            entry.finished = Some(Instant::now());
            ended = Some(entry.task.clone());
        }
        if let Some(task) = ended {
            self.keep_ended(task);
        }
        self.dirty = true;
    }

    /// Keeps a project create or an import that ended, after its task leaves the snapshot, so
    /// the dialog that started it still reads how it ended (see [`Snapshot::ended_creates`]
    /// and [`Snapshot::ended_imports`]). Other tasks are not kept.
    ///
    /// * `task` - the task that ended.
    fn keep_ended(&mut self, task: Task) {
        if task.state == TaskState::Running {
            return;
        }
        let kept = match task.kind {
            TaskKind::CreateProject { .. } => &mut self.ended_creates,
            TaskKind::Import { .. } => &mut self.ended_imports,
            _ => return,
        };
        kept.retain(|known| known.id != task.id);
        kept.push(task);
        if kept.len() > ENDED_TASKS_KEPT {
            kept.remove(0);
        }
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
        let proxy_install_ended = self.proxy_install == Some(id) && state != TaskState::Running;
        if proxy_install_ended {
            self.proxy_install = None;
        }
        let Some(entry) = self.task_mut(id) else {
            return;
        };
        log_if_cancelled(&entry.task, &state);
        entry.task.state = state.clone();
        entry.finished = Some(Instant::now());
        let ended = entry.task.clone();
        let kind = entry.task.kind.clone();
        let what = match &kind {
            TaskKind::Install {
                kind,
                version,
                arch,
            } => install_name(*kind, version, *arch),
            TaskKind::DropDatabase { database, .. } => format!("Dropping {database}"),
            TaskKind::Backup { database, .. } => format!("The backup of {database}"),
            TaskKind::Import { database, .. } => format!("The import into {database}"),
            _ => "The task".to_owned(),
        };
        self.keep_ended(ended);
        if matches!(kind, TaskKind::DropDatabase { .. }) && state != TaskState::Running {
            self.forget_drop(id);
        }
        if let TaskKind::Backup { instance, .. }
        | TaskKind::DropDatabase { instance, .. }
        | TaskKind::Import { instance, .. } = &kind
        {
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
                self.on_adminer_installed(id, installed);
            }
        }
        if let TaskKind::Install { kind, version, .. } = &kind
            && matches!(state, TaskState::Cancelled | TaskState::Failed { .. })
        {
            self.drop_instances_waiting_for(*kind, version);
            if *kind == ComponentKind::Mongosh {
                self.stop_waiting_for_mongosh(&state);
            }
        }
        match state {
            TaskState::Done => {
                self.rescan_installed();
                if matches!(kind, TaskKind::Install { .. }) {
                    self.notify(NoticeLevel::Success, format!("{what} installed."));
                }
                self.start_waiting_instances();
                if proxy_install_ended {
                    self.start_proxy_after_install();
                }
            }
            TaskState::Failed { message } => {
                self.notify(NoticeLevel::Error, format!("{what} failed. {message}"));
            }
            TaskState::Cancelled | TaskState::Running => {}
        }
    }

    /// Removes the instances that waited for an install that was cancelled or failed (the
    /// first-run box adds MySQL's instance with its download). They never started, so they
    /// have no data folder; Retry adds them again. Nothing is removed while another download
    /// of the same version still runs.
    ///
    /// * `kind` - the component of the install that ended.
    /// * `version` - its version.
    fn drop_instances_waiting_for(&mut self, kind: ComponentKind, version: &str) {
        let still_installing = self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running
                && matches!(&entry.task.kind, TaskKind::Install { kind: task_kind, version: task_version, .. }
                    if *task_kind == kind && task_version == version)
        });
        if still_installing {
            return;
        }
        let mut names: Vec<String> = Vec::new();
        for entry in &self.instances {
            let instance = &entry.instance;
            if self.waiting_for_install.contains(&instance.name)
                && instance.engine.component() == kind
                && instance.version == version
                && !instance.initialized
            {
                names.push(instance.name.clone());
            }
        }
        if names.is_empty() {
            return;
        }
        self.instances
            .retain(|entry| !names.contains(&entry.instance.name));
        self.waiting_for_install
            .retain(|name| !names.contains(name));
        self.save_instances();
        self.rescan_installed();
        self.dirty = true;
        for name in names {
            tracing::info!("Removed instance {name}: the install it waited for did not finish");
        }
    }

    /// Ends the wait of the MongoDB instances that waited for MongoDB Shell when its install
    /// failed or was cancelled: they stay stopped, and a project that waits for one of them
    /// reads why.
    ///
    /// * `state` - how the install ended.
    fn stop_waiting_for_mongosh(&mut self, state: &TaskState) {
        let still_installing = self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running
                && matches!(
                    &entry.task.kind,
                    TaskKind::Install {
                        kind: ComponentKind::Mongosh,
                        ..
                    }
                )
        });
        if still_installing {
            return;
        }
        let reason = match state {
            TaskState::Failed { message } => {
                format!("MongoDB Shell (mongosh) could not be installed: {message}")
            }
            _ => "the MongoDB Shell (mongosh) download was cancelled".to_owned(),
        };
        let mut names = Vec::new();
        for entry in &mut self.instances {
            let name = entry.instance.name.clone();
            if entry.instance.engine == crate::databases::instance::Engine::Mongodb
                && self.waiting_for_install.contains(&name)
            {
                entry.last_start_error = Some(format!("{name} did not start: {reason}."));
                names.push(name);
            }
        }
        self.waiting_for_install
            .retain(|name| !names.contains(name));
    }

    /// Starts instances that were added while their version was still downloading.
    fn start_waiting_instances(&mut self) {
        let bin = self.paths.bin();
        let mut ready = Vec::new();
        let mut needs_shell = Vec::new();
        for entry in &self.instances {
            let instance = &entry.instance;
            let waiting = self.waiting_for_install.contains(&instance.name);
            if !waiting || !is_installed(&bin, instance.engine.component(), &instance.version) {
                continue;
            }
            if self.missing_mongosh(instance).is_none() {
                ready.push(instance.name.clone());
            } else {
                needs_shell.push(instance.name.clone());
            }
        }
        self.waiting_for_install
            .retain(|name| !ready.contains(name));
        for name in ready {
            self.start_instance(&name);
        }
        // A MongoDB instance added with its download gets MongoDB Shell next; it is still
        // the user's Add instance.
        for name in needs_shell {
            self.install_mongosh_for(&name);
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

    /// Deletes a build folder, unless a project, an instance or the Web proxy uses it.
    ///
    /// * `kind` - the component.
    /// * `folder` - the folder name in `<data>\\bin\\<component>`.
    pub(super) fn remove_component(&mut self, kind: ComponentKind, folder: &str) {
        let Some(row) = self
            .installed
            .iter()
            .find(|row| row.kind == kind && row.folder_name == folder)
            .cloned()
        else {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{folder} is not in the {} folder any more.",
                    kind.display_name()
                ),
            );
            return;
        };
        if row.is_used() {
            let mut names = row.used_by_projects.clone();
            names.extend(row.used_by_instances.clone());
            if row.used_by_proxy {
                names.push("the Web proxy".to_owned());
            }
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{folder} is used by {}. Switch them to another build first.",
                    names.join(", ")
                ),
            );
            return;
        }
        if let Some(task) = self.task_on_php_build(&row) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{folder} cannot be removed while {task} runs. Wait for it to end or cancel it, then try again."
                ),
            );
            return;
        }
        if self.adminer_runs_on(&row) {
            self.stop_adminer();
        }
        if let Some(id) = &row.id {
            self.release_path_slots_of(id);
        }
        match remove_folder(&row.folder) {
            Ok(()) => {
                self.rescan_installed();
                self.notify(NoticeLevel::Success, format!("{folder} removed."));
            }
            Err(error) => self.notify(NoticeLevel::Error, error.to_string()),
        }
    }

    /// Names the running Xdebug download or PECL install that writes into a PHP build, for the
    /// refusal of its removal: removing the build under it would leave a lone `ext` folder.
    ///
    /// * `row` - the build.
    ///
    /// Returns "the Xdebug download" or "the redis install", or `None` when none runs.
    fn task_on_php_build(&self, row: &InstalledComponent) -> Option<String> {
        if row.kind != ComponentKind::Php {
            return None;
        }
        self.tasks.iter().find_map(|entry| {
            if entry.task.state != TaskState::Running {
                return None;
            }
            match &entry.task.kind {
                TaskKind::Xdebug { php_dir, .. } if *php_dir == row.folder => {
                    Some("the Xdebug download".to_owned())
                }
                TaskKind::PeclExtension { php, extension }
                    if row.id.as_deref() == Some(php.as_str()) =>
                {
                    Some(format!("the {extension} install"))
                }
                _ => None,
            }
        })
    }

    /// Deletes the Xdebug DLL from every PHP build of a series, unless a project of that
    /// series has Xdebug on.
    ///
    /// * `series` - the PHP series, such as "8.4".
    pub(super) fn remove_xdebug(&mut self, series: &str) {
        let rows: Vec<InstalledComponent> = self
            .installed
            .iter()
            .filter(|row| {
                row.kind == ComponentKind::Php
                    && row.xdebug.is_some()
                    && crate::builds::series(&row.version) == series
            })
            .cloned()
            .collect();
        let mut users: Vec<String> = Vec::new();
        for entry in &self.projects {
            let project = &entry.project;
            let crate::project::Runtime::Php(php) = &project.runtime else {
                continue;
            };
            if !project.xdebug {
                continue;
            }
            let uses_series = rows
                .iter()
                .any(|row| row.id.as_deref() == Some(php.php.as_str()) || row.version == php.php);
            if uses_series {
                users.push(project.name.to_string());
            }
        }
        if !users.is_empty() {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "Xdebug is on in {}. Turn it off there first.",
                    users.join(", ")
                ),
            );
            return;
        }
        for row in &rows {
            let Some(dll) = installed_dll(&row.folder) else {
                continue;
            };
            if let Err(error) = std::fs::remove_file(&dll) {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot delete {}: {error}", dll.display()),
                );
                self.rescan_installed();
                return;
            }
        }
        self.rescan_installed();
        self.notify(
            NoticeLevel::Success,
            format!("Xdebug removed from PHP {series}."),
        );
    }

    /// Reads the official version lists of some components on a worker thread, every source
    /// at the same time; the snapshot shows each source as it finishes (roadmap 22.8a).
    ///
    /// * `kinds` - the components to check; empty checks every one PenDevo refreshes.
    pub(super) fn refresh_catalog(&mut self, kinds: &[ComponentKind]) {
        if self.refreshing {
            return;
        }
        let kinds: Vec<ComponentKind> = if kinds.is_empty() {
            REFRESHED_KINDS.to_vec()
        } else {
            REFRESHED_KINDS
                .iter()
                .copied()
                .filter(|kind| kinds.contains(kind))
                .collect()
        };
        if kinds.is_empty() {
            return;
        }
        self.refreshing = true;
        self.check_before = self.version_check.sources.clone();
        self.version_check.run += 1;
        let run = self.version_check.run;
        for kind in &kinds {
            let checking = SourceCheck {
                kind: *kind,
                run,
                state: SourceState::Checking,
            };
            match self
                .version_check
                .sources
                .iter_mut()
                .find(|source| source.kind == *kind)
            {
                Some(source) => *source = checking,
                None => self.version_check.sources.push(checking),
            }
        }
        self.version_check.running.clone_from(&kinds);
        self.dirty = true;
        let (id, cancel) = self.add_task(TaskKind::RefreshCatalog, "Checking for new versions");
        let downloader = self.downloader.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let checked_at = now_unix();
            let mut on_source = |outcome: &SourceOutcome| {
                let _ = events.send(Event::CatalogSourceChecked {
                    id,
                    outcome: outcome.clone(),
                });
            };
            let report = refresh_kinds(&downloader, &kinds, checked_at, &cancel, &mut on_source);
            let _ = events.send(Event::CatalogRefreshed {
                id,
                report,
                checked_at,
            });
        });
    }

    /// Shows one source of a running check as done: the versions it lists that PenDevo did
    /// not list before, or why it could not be read.
    ///
    /// * `id` - the check's task.
    /// * `outcome` - what the source gave.
    pub(super) fn on_catalog_source_checked(&mut self, id: u64, outcome: &SourceOutcome) {
        if self.is_cancel_asked(id) {
            return;
        }
        let millis = u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX);
        let state = match &outcome.result {
            Ok(releases) => {
                let (new_versions, newest) = new_versions(&self.catalog, releases);
                SourceState::Done {
                    new_versions,
                    newest,
                    millis,
                }
            }
            Err(error) => SourceState::Failed {
                reason: error.message.clone(),
                offline: error.offline,
                millis,
            },
        };
        let run = self.version_check.run;
        if let Some(source) = self
            .version_check
            .sources
            .iter_mut()
            .find(|source| source.kind == outcome.kind && source.run == run)
        {
            source.state = state;
            self.dirty = true;
        }
    }

    /// Applies a finished catalog refresh: merges and saves the new releases.
    ///
    /// * `id` - the refresh task.
    /// * `report` - what the sources returned.
    /// * `checked_at` - when the refresh ran, Unix seconds.
    pub(super) fn on_catalog_refreshed(&mut self, id: u64, report: RefreshReport, checked_at: u64) {
        self.refreshing = false;
        let asked = std::mem::take(&mut self.version_check.running);
        self.dirty = true;
        // A Cancel that came after the worker's last check still keeps the saved list.
        if report.cancelled || self.is_cancel_asked(id) {
            // Nothing found before the Cancel is kept; the saved version list stays as it was,
            // and so do the tabs.
            self.version_check.sources = std::mem::take(&mut self.check_before);
            self.finish_task_quietly(id, TaskState::Cancelled);
            return;
        }
        // A source whose event did not arrive yet is shown from the report.
        for outcome in &report.sources {
            self.on_catalog_source_checked(id, outcome);
        }
        let found = report.releases();
        let mut catalog = self.catalog.clone();
        catalog.merge(found.clone());
        // Only what the official sources returned is saved; a source that failed, or was not
        // asked, keeps its releases from the last refresh.
        let read = report.read_kinds();
        let cached = cache_after_refresh(found, &read, read_cache(self.paths.data()));
        // Only a check of every source counts as "checked"; one of a few kinds keeps the time.
        let every_source = REFRESHED_KINDS.iter().all(|kind| asked.contains(kind));
        let saved_at = if every_source {
            Some(checked_at)
        } else {
            self.catalog.checked_at()
        };
        if let Err(error) = save_cache(self.paths.data(), &cached, saved_at) {
            self.notify(NoticeLevel::Error, error.to_string());
        }
        self.catalog = Catalog::load(self.paths.data()).unwrap_or(catalog);
        let (level, text) = check_summary(&self.version_check, &asked);
        self.notify(level, text);
        self.on_task_finished(id, TaskState::Done);
    }

    /// Lists the build folders with their size and users. Run after an install, a removal,
    /// or a change to projects or instances. Folders that could not be used before are only
    /// run again when they changed; see [`Core::rescan_builds`].
    pub(super) fn rescan_installed(&mut self) {
        self.rescan_builds(false);
    }

    /// Scans `bin` (design updates E), pins projects and instances to build ids, and lists
    /// the builds for the Components screen.
    ///
    /// * `redetect` - Rescan: run the folders without a manifest again even when they did
    ///   not change (a Visual C++ runtime may have been installed since).
    pub(super) fn rescan_builds(&mut self, redetect: bool) {
        self.rescan_builds_timed(
            redetect,
            &mut StartTimes::default(),
            &mut StartReporter::quiet(),
        );
    }

    /// Does [`Core::rescan_builds`] and adds the time of each part to the start's times.
    ///
    /// * `redetect` - run the folders without a manifest again even when they did not change.
    /// * `times` - the start's times.
    /// * `reporter` - tells the window which part runs; when the window closes during the
    ///   start, the scan stops and nothing after it runs.
    fn rescan_builds_timed(
        &mut self,
        redetect: bool,
        times: &mut StartTimes,
        reporter: &mut StartReporter,
    ) {
        let mark = Instant::now();
        let bin = self.paths.bin();
        let detector = SystemDetector {
            work_dir: self.paths.run().join("detect"),
        };
        let mut on_folder = |done: usize, total: usize| reporter.folder(done, total);
        let report = scan_reporting(&bin, &detector, now_unix(), redetect, &mut on_folder);
        times.folders = report.folders;
        times.detected = report.detected;
        times.add(Stage::BinScan, mark.elapsed());
        if report.stopped {
            return;
        }
        for error in &report.errors {
            self.notify(NoticeLevel::Warning, error.clone());
        }
        let mark = Instant::now();
        reporter.stage(Stage::Repin);
        self.repin_builds();
        times.add(Stage::Repin, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Components);
        self.installed = self.build_rows(&report);
        let mut runtimes = Vec::new();
        for runtime in crate::builds::vcruntime::VcRuntime::ALL {
            for arch in [crate::builds::Arch::X64, crate::builds::Arch::X86] {
                if crate::builds::vcruntime::is_installed(runtime, arch) {
                    runtimes.push((runtime, arch));
                }
            }
        }
        self.vc_runtimes = runtimes;
        self.dirty = true;
        self.count_folder_sizes();
        times.add(Stage::Components, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::PathSlots);
        self.check_path_slots();
        times.add(Stage::PathSlots, mark.elapsed());
        self.scans += 1;
    }

    /// Returns the size counted last time for a component folder, or 0 before the first count.
    ///
    /// * `folder` - the component's folder.
    fn known_size(&self, folder: &Path) -> u64 {
        self.installed
            .iter()
            .find(|row| row.folder == folder)
            .map_or(0, |row| row.size_bytes)
    }

    /// Counts the sizes of the component folders and the database data folders on a worker
    /// thread. Walking gigabytes of files can take seconds, so PenDevo opens without waiting
    /// for it; the sizes arrive as [`Event::FolderSizes`].
    pub(super) fn count_folder_sizes(&self) {
        let mut folders: Vec<PathBuf> = Vec::new();
        for row in &self.installed {
            folders.push(row.folder.clone());
        }
        for entry in &self.instances {
            folders.push(entry.instance.data_folder(self.paths.data()));
        }
        let events = self.events.clone();
        let spawned = std::thread::Builder::new()
            .name("pendevo-folder-sizes".to_owned())
            .spawn(move || {
                let mut sizes = Vec::new();
                for folder in folders {
                    let size = folder_size(&folder);
                    sizes.push((folder, size));
                }
                let _ = events.send(Event::FolderSizes { sizes });
            });
        if let Err(error) = spawned {
            tracing::warn!("cannot count folder sizes: {error}");
        }
    }

    /// Puts counted folder sizes on the Components and Databases screens.
    ///
    /// * `sizes` - each folder with its size in bytes.
    pub(super) fn on_folder_sizes(&mut self, sizes: &[(PathBuf, u64)]) {
        for (folder, size) in sizes {
            for row in &mut self.installed {
                if row.folder == *folder {
                    row.size_bytes = *size;
                }
            }
            let data = self.paths.data().to_path_buf();
            for entry in &mut self.instances {
                if entry.instance.data_folder(&data) == *folder {
                    entry.set_disk_bytes(*size);
                }
            }
        }
        self.dirty = true;
    }

    /// Runs at start: removes unfinished installs, then scans `bin`.
    ///
    /// * `times` - the start's times; the parts of the scan are added to them.
    /// * `reporter` - tells the window which part runs.
    pub(super) fn scan_at_start(&mut self, times: &mut StartTimes, reporter: &mut StartReporter) {
        let mark = Instant::now();
        reporter.stage(Stage::BinScan);
        clean_temporary_folders(&self.paths.bin());
        times.add(Stage::BinScan, mark.elapsed());
        self.rescan_builds_timed(false, times, reporter);
    }

    /// Rewrites version pins of projects, instances and the builds Settings names (from older
    /// PenDevo versions, or made before their component was installed) to the id of the build
    /// they resolve to.
    ///
    /// A pin whose build id no folder holds any more is pinned again to the build in the
    /// folder it remembers, when that folder holds the same version under a new id. What each
    /// pin's build is (version and folder name) is remembered next to it.
    fn repin_builds(&mut self) {
        let bin = self.paths.bin();
        let mut lookup = |kind: ComponentKind, pin: &str| -> Option<String> {
            if is_build_id(kind, pin) {
                return None;
            }
            id_for_pin(&bin, kind, pin)
        };
        let mut describe = |kind: ComponentKind, pin: &str| describe_pin(&bin, kind, pin);
        let mut failed: Vec<String> = Vec::new();
        for entry in &mut self.projects {
            if entry.is_busy() {
                continue;
            }
            let mut project = entry.project.clone();
            let remembered = project.pinned_builds.clone();
            let mut find_again = |kind: ComponentKind, pin: &str| -> Option<String> {
                if !is_build_id(kind, pin) {
                    return id_for_pin(&bin, kind, pin);
                }
                missing_pin_found_again(&bin, kind, pin, remembered.get(pin))
            };
            let repinned = project.repin(&mut find_again);
            let remembered_now = project.remember_builds(&mut describe);
            if !repinned && !remembered_now {
                continue;
            }
            match crate::project::save(self.paths.data(), &project) {
                Ok(()) => entry.project = project,
                Err(error) => failed.push(error.to_string()),
            }
        }
        let mut instances_changed = false;
        for entry in &mut self.instances {
            let instance = &mut entry.instance;
            let kind = instance.engine.component();
            let new_pin = if is_build_id(kind, &instance.version) {
                missing_pin_found_again(
                    &bin,
                    kind,
                    &instance.version,
                    instance.pinned_build.as_ref(),
                )
            } else {
                id_for_pin(&bin, kind, &instance.version)
            };
            if let Some(id) = new_pin {
                instance.version = id;
                instances_changed = true;
            }
            if let Some(known) = describe(kind, &instance.version)
                && instance.pinned_build.as_ref() != Some(&known)
            {
                instance.pinned_build = Some(known);
                instances_changed = true;
            }
        }
        if instances_changed {
            self.save_instances();
        }
        // New project defaults and the proxy's Nginx saved as a version by an older PenDevo.
        let mut settings = self.settings.clone();
        let mut settings_changed = settings.repin(&mut lookup);
        if let Some(pin) = settings.proxy.nginx.clone() {
            if let Some(id) = missing_pin_found_again(
                &bin,
                ComponentKind::Nginx,
                &pin,
                settings.proxy.nginx_build.as_ref(),
            ) {
                settings.proxy.nginx = Some(id);
                settings_changed = true;
            }
            let pin = settings.proxy.nginx.clone().unwrap_or_default();
            if let Some(known) = describe(ComponentKind::Nginx, &pin)
                && settings.proxy.nginx_build.as_ref() != Some(&known)
            {
                settings.proxy.nginx_build = Some(known);
                settings_changed = true;
            }
        } else if settings.proxy.nginx_build.is_some() {
            settings.proxy.nginx_build = None;
            settings_changed = true;
        }
        if settings_changed {
            match settings.save(self.paths.data()) {
                Ok(()) => self.settings = settings,
                Err(error) => failed.push(error.to_string()),
            }
        }
        for message in failed {
            self.notify(NoticeLevel::Error, message);
        }
    }

    /// Turns a scan into the rows of the Components screen.
    ///
    /// * `report` - what the scan found.
    fn build_rows(&self, report: &ScanReport) -> Vec<InstalledComponent> {
        let proxy_build = self.proxy_build_id();
        let mut rows = Vec::new();
        for found in &report.builds {
            let id = found.id().map(str::to_owned);
            let mut used_by_projects = Vec::new();
            let mut used_by_instances = Vec::new();
            if let Some(id) = &id {
                for entry in &self.projects {
                    let uses = entry
                        .project
                        .components()
                        .iter()
                        .any(|(kind, pin)| *kind == found.kind && pin == id);
                    if uses {
                        used_by_projects.push(entry.project.name.as_str().to_owned());
                    }
                }
                for entry in &self.instances {
                    let instance = &entry.instance;
                    if instance.engine.component() == found.kind && instance.version == *id {
                        used_by_instances.push(instance.name.clone());
                    }
                }
            }
            let xdebug = if found.kind == ComponentKind::Php {
                installed_dll(&found.folder).and_then(|dll| {
                    let name = dll.file_name()?.to_string_lossy().into_owned();
                    crate::builds::names::xdebug_from_file_name(&name).map(|(version, _)| version)
                })
            } else {
                None
            };
            let mut php_extensions = Vec::new();
            let mut pecl_offers = Vec::new();
            if found.kind == ComponentKind::Php {
                for name in crate::services::php_cgi::switchable_extensions(&found.folder) {
                    php_extensions.push(crate::api::PhpExtension {
                        on_by_default: crate::services::php_cgi::extension_on_by_default(&name),
                        pecl: crate::catalog::pecl::is_pecl(&name),
                        name,
                    });
                }
                let version = found.detection.version.clone().unwrap_or_default();
                for (name, description) in crate::catalog::pecl::EXTENSIONS {
                    if php_extensions
                        .iter()
                        .any(|extension| extension.name == name)
                    {
                        continue;
                    }
                    if let Some(build) = crate::catalog::pecl::build_for(name, &version) {
                        pecl_offers.push(crate::api::PeclOffer {
                            name: name.to_owned(),
                            version: build.version.to_owned(),
                            description: description.to_owned(),
                            size_bytes: build.size_bytes,
                        });
                    }
                }
            }
            let added_by_hand = match &found.manifest {
                Some(manifest) => manifest.source == Source::Hand,
                None => true,
            };
            rows.push(InstalledComponent {
                kind: found.kind,
                used_by_proxy: id.is_some() && id == proxy_build,
                used_by_adminer: false,
                on_terminal_path: false,
                id,
                folder_name: found.folder_name.clone(),
                folder: found.folder.clone(),
                version: found.detection.version.clone().unwrap_or_default(),
                build: crate::builds::manifest::build_label(
                    found.detection.build.as_deref(),
                    found.detection.arch,
                ),
                added_by_hand,
                health: found.detection.health.clone(),
                folder_name_says: found.folder_name_says.clone(),
                xdebug,
                php_extensions,
                pecl_offers,
                corepack: found.kind == ComponentKind::Node
                    && crate::node::has_corepack(&found.folder),
                size_bytes: self.known_size(&found.folder),
                used_by_projects,
                used_by_instances,
            });
        }
        rows
    }

    /// Returns the id of the Nginx build the running Web proxy uses.
    fn proxy_build_id(&self) -> Option<String> {
        let pin = self.proxy.running_nginx()?;
        id_for_pin(&self.paths.bin(), ComponentKind::Nginx, pin)
    }

    /// Installs the builds a project pins that are missing (design updates D.4). Each missing
    /// build is installed again at its version; every project pinned to it is pinned to that
    /// version now, and the scan after the install pins them to the new build's id. A build of
    /// that version that is already there is pinned at once, with no download.
    ///
    /// * `name` - the project.
    pub(super) fn install_missing_builds(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.projects[index].is_busy() {
            return;
        }
        let project = self.projects[index].project.clone();
        let bin = self.paths.bin();
        let mut repins: Vec<(ComponentKind, String, String)> = Vec::new();
        let mut installs: Vec<(ComponentKind, String)> = Vec::new();
        for (kind, pin) in project.components() {
            if pin.is_empty() || resolve(&bin, kind, &pin).is_some() {
                continue;
            }
            let version = if is_build_id(kind, &pin) {
                project
                    .pinned_builds
                    .get(&pin)
                    .map(|pinned| pinned.version.clone())
                    .unwrap_or_default()
            } else {
                pin.clone()
            };
            if version.is_empty() {
                self.notify(
                    NoticeLevel::Error,
                    format!(
                        "The {} build of {} is missing and its version is not known. Choose another build on the Runtime tab.",
                        kind.display_name(),
                        project.name.as_str()
                    ),
                );
                return;
            }
            if let Some(build) = resolve(&bin, kind, &version)
                && build.main_file_exists()
            {
                repins.push((kind, pin, build.manifest.id));
                continue;
            }
            if self.catalog.find(kind, &version).is_none() {
                self.notify(
                    NoticeLevel::Error,
                    format!(
                        "{} {version} is not in the catalog. Install another {} build in Components, then choose it on the Runtime tab.",
                        kind.display_name(),
                        kind.display_name()
                    ),
                );
                return;
            }
            repins.push((kind, pin, version.clone()));
            installs.push((kind, version));
        }
        if repins.is_empty() {
            return;
        }
        let mut failed: Vec<String> = Vec::new();
        for entry in &mut self.projects {
            if entry.is_busy() {
                continue;
            }
            let mut changed = entry.project.clone();
            let mut new_pin = |kind: ComponentKind, pin: &str| -> Option<String> {
                repins
                    .iter()
                    .find(|(repin_kind, old, _)| *repin_kind == kind && old == pin)
                    .map(|(_, _, new)| new.clone())
            };
            if !changed.repin(&mut new_pin) {
                continue;
            }
            match crate::project::save(self.paths.data(), &changed) {
                Ok(()) => entry.project = changed,
                Err(error) => failed.push(error.to_string()),
            }
        }
        for message in failed {
            self.notify(NoticeLevel::Error, message);
        }
        for (kind, version) in installs {
            self.install(kind, &version, crate::builds::Arch::X64);
        }
        self.rescan_installed();
    }

    /// Lists what projects, instances and the Web proxy remember of the builds they pin.
    fn pinned_builds(&self) -> Vec<(ComponentKind, String, PinnedBuild)> {
        let mut list = Vec::new();
        for entry in &self.projects {
            let project = &entry.project;
            for (kind, pin) in project.components() {
                if let Some(pinned) = project.pinned_builds.get(&pin) {
                    list.push((kind, pin, pinned.clone()));
                }
            }
        }
        for entry in &self.instances {
            let instance = &entry.instance;
            if let Some(pinned) = &instance.pinned_build {
                list.push((
                    instance.engine.component(),
                    instance.version.clone(),
                    pinned.clone(),
                ));
            }
        }
        if let (Some(pin), Some(pinned)) =
            (&self.settings.proxy.nginx, &self.settings.proxy.nginx_build)
        {
            list.push((ComponentKind::Nginx, pin.clone(), pinned.clone()));
        }
        list
    }

    /// Builds the Components view.
    pub(super) fn components_view(&self) -> Components {
        let mut installed = self.installed.clone();
        for row in &mut installed {
            row.used_by_adminer = self.adminer_runs_on(row);
            row.on_terminal_path = row.id.as_ref().is_some_and(|id| {
                self.settings
                    .terminal_path
                    .values()
                    .any(|chosen| chosen == id)
            });
        }
        Components {
            installed,
            catalog: self.catalog.all().to_vec(),
            checked_at: self.catalog.checked_at(),
            refreshing: self.refreshing,
            vc_runtimes: self.vc_runtimes.clone(),
            bin: self.paths.bin(),
            scanning: false,
            scans: self.scans,
            check: self.version_check.clone(),
            pinned: self.pinned_builds(),
        }
    }
}

/// Returns the versions a source lists that a catalog does not, newest first, and the newest
/// version it lists.
///
/// * `catalog` - the catalog before the check.
/// * `releases` - what the source gave.
pub(super) fn new_versions(
    catalog: &Catalog,
    releases: &[Release],
) -> (Vec<String>, Option<String>) {
    let mut new: Vec<String> = Vec::new();
    let mut newest: Option<String> = None;
    for release in releases {
        if catalog.find(release.kind, &release.version).is_none() && !new.contains(&release.version)
        {
            new.push(release.version.clone());
        }
        let newer = newest.as_ref().is_none_or(|known| {
            compare_versions(&release.version, known) == std::cmp::Ordering::Greater
        });
        if newer {
            newest = Some(release.version.clone());
        }
    }
    new.sort_by(|first, second| compare_versions(second, first));
    (new, newest)
}

/// Returns the notice at the end of Check for new versions: "Checked 14 sources: 5 new
/// versions." or, when a source failed, a warning naming it.
///
/// * `check` - the sources' results.
/// * `asked` - the sources the check read.
pub(super) fn check_summary(
    check: &VersionCheck,
    asked: &[ComponentKind],
) -> (NoticeLevel, String) {
    let mut new = 0;
    let mut failed: Vec<&str> = Vec::new();
    for kind in asked {
        match check.source(*kind).map(|source| &source.state) {
            Some(SourceState::Done { new_versions, .. }) => new += new_versions.len(),
            Some(SourceState::Failed { .. }) => failed.push(kind.display_name()),
            _ => {}
        }
    }
    let sources = if asked.len() == 1 {
        format!("{} versions", asked[0].display_name())
    } else {
        format!("{} sources", asked.len())
    };
    let found = match new {
        0 => "no new versions".to_owned(),
        1 => "1 new version".to_owned(),
        count => format!("{count} new versions"),
    };
    if failed.is_empty() {
        (NoticeLevel::Success, format!("Checked {sources}: {found}."))
    } else {
        (
            NoticeLevel::Warning,
            format!(
                "Checked {sources}: {found}; could not check {}. Open its tab to see why and \
                 try again.",
                failed.join(", ")
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::refresh::SourceError;

    /// Returns a core on an empty data folder, and the folder to remove afterwards.
    fn test_core(name: &str) -> (Core, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("pendevo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        (core, root)
    }

    /// Puts the core in a running check of these sources, as `refresh_catalog` does without
    /// reading anything; returns the task.
    fn start_check(core: &mut Core, kinds: &[ComponentKind]) -> u64 {
        core.refreshing = true;
        core.check_before = core.version_check.sources.clone();
        core.version_check.run += 1;
        let run = core.version_check.run;
        core.version_check
            .sources
            .retain(|source| !kinds.contains(&source.kind));
        for kind in kinds {
            core.version_check.sources.push(SourceCheck {
                kind: *kind,
                run,
                state: SourceState::Checking,
            });
        }
        core.version_check.running = kinds.to_vec();
        core.add_task(TaskKind::RefreshCatalog, "Checking for new versions")
            .0
    }

    #[test]
    fn a_check_shows_each_source_and_ends_with_one_notice() {
        let (mut core, root) = test_core("check-sources");
        let checked_before = core.catalog.checked_at();
        let id = start_check(&mut core, &[ComponentKind::Php, ComponentKind::Node]);
        let mut found = core.catalog.releases(ComponentKind::Php)[0].clone();
        found.version = "99.0.0".to_owned();
        let php = SourceOutcome {
            kind: ComponentKind::Php,
            elapsed: std::time::Duration::from_millis(800),
            result: Ok(vec![found]),
        };
        core.on_catalog_source_checked(id, &php);
        let node_state = core.version_check.source(ComponentKind::Node).unwrap();
        assert_eq!(node_state.state, SourceState::Checking);
        assert_eq!(core.version_check.progress(), (1, 2));
        let node = SourceOutcome {
            kind: ComponentKind::Node,
            elapsed: std::time::Duration::from_millis(30_000),
            result: Err(SourceError {
                message: "Cannot download https://nodejs.org/dist/index.json".to_owned(),
                offline: true,
            }),
        };
        let report = RefreshReport {
            sources: vec![php, node],
            cancelled: false,
        };
        core.on_catalog_refreshed(id, report, 1_796_083_200);
        match &core.version_check.source(ComponentKind::Php).unwrap().state {
            SourceState::Done {
                new_versions,
                millis,
                ..
            } => {
                assert_eq!(new_versions, &vec!["99.0.0".to_owned()]);
                assert_eq!(*millis, 800);
            }
            other => panic!("PHP shows {other:?}"),
        }
        assert!(matches!(
            core.version_check
                .source(ComponentKind::Node)
                .unwrap()
                .state,
            SourceState::Failed { offline: true, .. }
        ));
        assert!(core.version_check.running.is_empty());
        assert!(core.catalog.find(ComponentKind::Php, "99.0.0").is_some());
        // A check of two sources does not count as a check of the whole list.
        assert_eq!(core.catalog.checked_at(), checked_before);
        let notices: Vec<&crate::api::Notice> = core
            .notices
            .iter()
            .filter(|notice| notice.text.starts_with("Checked"))
            .collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].level, NoticeLevel::Warning);
        assert_eq!(
            notices[0].text,
            "Checked 2 sources: 1 new version; could not check Node.js. Open its tab to see \
             why and try again."
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cancelled_check_puts_the_tabs_back() {
        let (mut core, root) = test_core("check-cancel");
        core.version_check.sources = vec![SourceCheck {
            kind: ComponentKind::Node,
            run: 0,
            state: SourceState::Done {
                new_versions: vec!["24.1.0".to_owned()],
                newest: Some("24.1.0".to_owned()),
                millis: 900,
            },
        }];
        let before = core.version_check.sources.clone();
        let id = start_check(&mut core, &[ComponentKind::Node]);
        core.on_catalog_refreshed(
            id,
            RefreshReport {
                sources: Vec::new(),
                cancelled: true,
            },
            1_796_083_200,
        );
        assert_eq!(core.version_check.sources, before);
        assert!(core.version_check.running.is_empty());
        assert!(!core.refreshing);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_summary_counts_new_versions_of_every_source() {
        let check = VersionCheck {
            run: 1,
            running: Vec::new(),
            sources: vec![
                SourceCheck {
                    kind: ComponentKind::Node,
                    run: 1,
                    state: SourceState::Done {
                        new_versions: vec!["24.2.0".to_owned(), "22.9.1".to_owned()],
                        newest: Some("24.2.0".to_owned()),
                        millis: 1,
                    },
                },
                SourceCheck {
                    kind: ComponentKind::Php,
                    run: 1,
                    state: SourceState::Done {
                        new_versions: Vec::new(),
                        newest: Some("8.5.1".to_owned()),
                        millis: 1,
                    },
                },
            ],
        };
        assert_eq!(
            check_summary(&check, &[ComponentKind::Node, ComponentKind::Php]),
            (
                NoticeLevel::Success,
                "Checked 2 sources: 2 new versions.".to_owned()
            )
        );
        assert_eq!(
            check_summary(&check, &[ComponentKind::Php]),
            (
                NoticeLevel::Success,
                "Checked PHP versions: no new versions.".to_owned()
            )
        );
    }

    /// A Cancel of Check for new versions that comes after the worker's last check keeps the
    /// saved version list and ends the task as Cancelled.
    #[test]
    fn a_late_cancel_of_the_version_check_saves_nothing() {
        let root =
            std::env::temp_dir().join(format!("pendevo-refresh-late-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let before = core.catalog.all().len();
        let mut found = core.catalog.all().to_vec();
        let mut new = found[0].clone();
        new.version = "99.0.0".to_owned();
        found.push(new);
        let (id, _) = core.add_task(TaskKind::RefreshCatalog, "Checking for new versions");
        core.refreshing = true;
        core.cancel_task(id);
        let report = RefreshReport {
            sources: vec![SourceOutcome {
                kind: ComponentKind::Php,
                elapsed: std::time::Duration::ZERO,
                result: Ok(found),
            }],
            cancelled: false,
        };
        core.on_catalog_refreshed(id, report, 1);
        let state = &core
            .tasks
            .iter()
            .find(|entry| entry.task.id == id)
            .unwrap()
            .task
            .state;
        assert_eq!(*state, TaskState::Cancelled);
        assert_eq!(core.catalog.all().len(), before);
        assert!(!core.refreshing);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Check for new versions saves only what the official sources returned, not the built-in
    /// or extra entries.
    #[test]
    fn the_version_check_saves_only_what_it_found() {
        let root =
            std::env::temp_dir().join(format!("pendevo-refresh-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut found = core.catalog.releases(ComponentKind::Php)[0].clone();
        found.version = "99.0.0".to_owned();
        let (id, _) = core.add_task(TaskKind::RefreshCatalog, "Checking for new versions");
        core.refreshing = true;
        let report = RefreshReport {
            sources: vec![SourceOutcome {
                kind: ComponentKind::Php,
                elapsed: std::time::Duration::ZERO,
                result: Ok(vec![found]),
            }],
            cancelled: false,
        };
        core.on_catalog_refreshed(id, report, 1);
        let saved = read_cache(core.paths.data());
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].version, "99.0.0");
        assert!(core.catalog.find(ComponentKind::Php, "99.0.0").is_some());
        assert!(!core.catalog.releases(ComponentKind::Nginx).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Loads an engine on an empty test folder.
    fn empty_core(name: &str) -> (PathBuf, Core) {
        let root = std::env::temp_dir().join(format!("pendevo-pins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        (root, Core::load(paths, slot, std::sync::Arc::new(|| {})).0)
    }

    /// Pins a PHP project to two builds and saves it as an older PenDevo did (nothing
    /// remembered next to the pins).
    fn old_project(core: &mut Core, php: &str, nginx: &str) {
        let mut project = crate::project::tests::php_project("shop", 8081, 9104);
        if let crate::project::Runtime::Php(runtime) = &mut project.runtime {
            runtime.php = php.to_owned();
            runtime.web_server.version = nginx.to_owned();
        }
        crate::project::save(core.paths.data(), &project).unwrap();
        core.projects
            .push(super::super::projects::ProjectEntry::new(project));
    }

    /// An older project learns the version and folder of its builds at the next scan; when
    /// the build's manifest and builds.json are both gone and the folder gets a new id, the
    /// project is pinned to it again by folder name; when the folder is gone, the project
    /// still names its version.
    #[test]
    fn projects_remember_their_builds_and_find_them_again() {
        use crate::builds::manifest::{read_manifest, write_manifest};
        use crate::builds::resolve::fake_build;

        let (root, mut core) = empty_core("remember");
        let bin = core.paths.bin();
        let php = fake_build(
            &bin,
            ComponentKind::Php,
            "php-8.4.15-nts-Win32-vs17-x64",
            "8.4.15",
        );
        let nginx = fake_build(&bin, ComponentKind::Nginx, "nginx-1.30.8", "1.30.8");
        old_project(&mut core, &php.manifest.id, &nginx.manifest.id);
        core.rescan_builds(false);
        let (saved, _) = crate::project::load_all(core.paths.data());
        let remembered = saved[0].pinned_builds.get(&php.manifest.id).unwrap();
        assert_eq!(remembered.version, "8.4.15");
        assert_eq!(remembered.folder, "php-8.4.15-nts-Win32-vs17-x64");

        // The manifest and builds.json are deleted; the folder is recognised under a new id.
        let mut manifest = read_manifest(&php.folder).unwrap();
        std::fs::remove_file(crate::builds::registry::registry_path(&bin)).unwrap();
        manifest.id = "php-12345678".to_owned();
        write_manifest(&php.folder, &manifest).unwrap();
        core.rescan_builds(false);
        let project = &core.projects[0].project;
        assert_eq!(project.components()[0].1, "php-12345678");
        assert!(project.pinned_builds.contains_key("php-12345678"));
        assert!(!project.pinned_builds.contains_key(&php.manifest.id));

        // The folder is deleted: the project names the version it misses.
        std::fs::remove_dir_all(&php.folder).unwrap();
        core.rescan_builds(false);
        let view = core.components_view();
        let missing =
            crate::api::missing_builds(&view.installed, &view.catalog, &core.projects[0].project);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].label(), "PHP 8.4.15");
        assert_eq!(missing[0].folder, "php-8.4.15-nts-Win32-vs17-x64");
        assert_eq!(
            view.version_of(ComponentKind::Php, "php-12345678"),
            "8.4.15"
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Install on a missing build uses an installed build of the same version without a
    /// download, and refuses a version the catalog does not have.
    #[test]
    fn install_missing_builds_repins_or_says_why_not() {
        use crate::builds::resolve::fake_build;

        let (root, mut core) = empty_core("install-missing");
        let bin = core.paths.bin();
        let nginx = fake_build(&bin, ComponentKind::Nginx, "nginx-1.30.8", "1.30.8");
        old_project(&mut core, "php-0badc0de", &nginx.manifest.id);
        core.projects[0].project.pinned_builds.insert(
            "php-0badc0de".to_owned(),
            PinnedBuild {
                version: "1.2.3".to_owned(),
                folder: "php-1.2.3".to_owned(),
            },
        );
        let name = core.projects[0].project.name.clone();
        core.install_missing_builds(&name);
        assert!(
            core.notices
                .last()
                .is_some_and(|notice| notice.text.contains("PHP 1.2.3 is not in the catalog")),
        );
        assert_eq!(core.projects[0].project.components()[0].1, "php-0badc0de");

        core.projects[0]
            .project
            .pinned_builds
            .get_mut("php-0badc0de")
            .unwrap()
            .version = "8.4.15".to_owned();
        let other = fake_build(&bin, ComponentKind::Php, "php84-custom", "8.4.15");
        core.install_missing_builds(&name);
        assert_eq!(
            core.projects[0].project.components()[0].1,
            other.manifest.id
        );
        assert!(core.tasks.is_empty(), "nothing was downloaded");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A real install failure stays Failed even when Cancel was pressed after it; only the
    /// installer's own Cancelled error ends the task as Cancelled.
    #[test]
    fn an_install_failure_is_not_reported_as_cancelled() {
        use crate::catalog::install::InstallError;
        let failed = install_end_state::<()>(Err(InstallError::Unpack {
            archive: PathBuf::from("php.zip"),
            message: "bad header".to_owned(),
        }));
        assert!(matches!(failed, TaskState::Failed { .. }), "{failed:?}");
        let cancelled = install_end_state::<()>(Err(InstallError::Cancelled));
        assert_eq!(cancelled, TaskState::Cancelled);
        let downloaded = install_end_state::<()>(Err(InstallError::Download(
            crate::catalog::download::DownloadError::Cancelled,
        )));
        assert_eq!(downloaded, TaskState::Cancelled);
        assert_eq!(install_end_state(Ok(())), TaskState::Done);
    }

    #[test]
    fn a_cancelled_task_is_named_for_the_log() {
        let create = TaskKind::CreateProject {
            name: "joomla".to_owned(),
        };
        assert_eq!(task_title(&create), "Create project joomla");
        let install = TaskKind::Install {
            kind: ComponentKind::Php,
            version: "8.4.15".to_owned(),
            arch: crate::builds::Arch::X64,
        };
        assert_eq!(task_title(&install), "Install PHP 8.4.15");
        let x86 = TaskKind::Install {
            kind: ComponentKind::Php,
            version: "8.4.15".to_owned(),
            arch: crate::builds::Arch::X86,
        };
        assert_eq!(task_title(&x86), "Install PHP 8.4.15 (x86)");
        assert_eq!(
            task_title(&TaskKind::RefreshCatalog),
            "Check for new versions"
        );
    }
}
