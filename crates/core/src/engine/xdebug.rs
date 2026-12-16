//! The Xdebug switch of the PHP tab (spec: "Xdebug per project"): downloads the matching
//! DLL once per PHP version when it is missing, then saves the project, which restarts it
//! when it runs. Other projects on the same PHP version are not affected.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::{Core, Event};
use crate::api::{NoticeLevel, TaskKind, TaskState};
use crate::builds::version_of_pin;
use crate::catalog::ComponentKind;
use crate::catalog::install::component_dir;
use crate::catalog::xdebug::{XdebugError, download, installed_dll};
use crate::project::{self, ProjectId, Runtime};

impl Core {
    /// Turns Xdebug on or off for one project.
    ///
    /// * `name` - the project.
    /// * `on` - the new state of the switch.
    pub(super) fn set_xdebug(&mut self, name: &ProjectId, on: bool) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let Runtime::Php(php) = &self.projects[index].project.runtime else {
            return;
        };
        let bin = self.paths.bin();
        let php_version = version_of_pin(&bin, ComponentKind::Php, &php.php);
        let php_dir = component_dir(&bin, ComponentKind::Php, &php.php);
        if on && installed_dll(&php_dir).is_none() {
            self.download_xdebug(name, &php_version, php_dir);
            return;
        }
        self.apply_xdebug(name, on);
    }

    /// Starts the Xdebug download for a project that has Xdebug on while its PHP build has no
    /// DLL yet, for example after the project was moved to another PHP version. Its
    /// `php.ini` only gets the Xdebug lines once the DLL is there.
    ///
    /// * `name` - the project.
    pub(super) fn ensure_xdebug_dll(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let project = &self.projects[index].project;
        if !project.xdebug {
            return;
        }
        let Runtime::Php(php) = &project.runtime else {
            return;
        };
        let bin = self.paths.bin();
        let php_dir = component_dir(&bin, ComponentKind::Php, &php.php);
        if installed_dll(&php_dir).is_some() {
            return;
        }
        let php_version = version_of_pin(&bin, ComponentKind::Php, &php.php);
        self.download_xdebug(name, &php_version, php_dir);
    }

    /// Saves the switch; a running project restarts with the new `php.ini`.
    fn apply_xdebug(&mut self, name: &ProjectId, on: bool) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let mut changed = self.projects[index].project.clone();
        if changed.xdebug == on {
            return;
        }
        changed.xdebug = on;
        self.save_project(*crate::api::Save::new(changed, None));
    }

    /// Downloads the Xdebug DLL for a PHP build on a worker thread, as a task. When a download
    /// for the same build already runs, the project waits for that one instead.
    ///
    /// * `name` - the project that asks for it.
    /// * `php_version` - the PHP version.
    /// * `php_dir` - the PHP build folder.
    fn download_xdebug(&mut self, name: &ProjectId, php_version: &str, php_dir: PathBuf) {
        let Some((id, cancel)) = self.add_xdebug_task(name, php_version, &php_dir) else {
            return;
        };
        let downloader = self.downloader.clone();
        let downloads = self.paths.downloads();
        let events = self.events.clone();
        let php = php_version.to_owned();
        std::thread::spawn(move || {
            let progress_events = events.clone();
            let mut progress = |done: u64, total: Option<u64>| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: "Downloading Xdebug".to_owned(),
                    done,
                    total,
                });
            };
            let result = download(
                &downloader,
                &php,
                &php_dir,
                &downloads,
                id,
                &mut progress,
                &cancel,
            );
            let _ = events.send(Event::XdebugDownloaded {
                id,
                result: download_end(result),
            });
        });
    }

    /// Adds a project to the running Xdebug download of a PHP build, or adds a new task for
    /// it. A download that was asked to cancel is not joined.
    ///
    /// * `name` - the project.
    /// * `php_version` - the PHP version.
    /// * `php_dir` - the PHP build folder.
    ///
    /// Returns the new task's id and cancel flag, or `None` when the project joined a running
    /// download.
    fn add_xdebug_task(
        &mut self,
        name: &ProjectId,
        php_version: &str,
        php_dir: &Path,
    ) -> Option<(u64, Arc<AtomicBool>)> {
        let running = self.tasks.iter().position(|entry| {
            entry.task.state == TaskState::Running
                && !self.is_cancel_asked(entry.task.id)
                && matches!(&entry.task.kind, TaskKind::Xdebug { php_dir: folder, .. } if folder == php_dir)
        });
        if let Some(position) = running {
            if let TaskKind::Xdebug { projects, .. } = &mut self.tasks[position].task.kind
                && !projects.contains(name)
            {
                projects.push(name.clone());
                self.dirty = true;
            }
            return None;
        }
        Some(self.add_task(
            TaskKind::Xdebug {
                php: php_version.to_owned(),
                php_dir: php_dir.to_path_buf(),
                projects: vec![name.clone()],
            },
            "Downloading Xdebug",
        ))
    }

    /// Turns Xdebug on in the waiting projects once its DLL is in place, turns their switch
    /// off after a Cancel, or says why it could not be downloaded.
    ///
    /// * `id` - the task.
    /// * `result` - how the download ended.
    pub(super) fn on_xdebug_downloaded(&mut self, id: u64, result: Result<(), TaskState>) {
        let (projects, php_dir) = match self.tasks.iter().find(|entry| entry.task.id == id) {
            Some(entry) => match &entry.task.kind {
                TaskKind::Xdebug {
                    projects, php_dir, ..
                } => (projects.clone(), php_dir.clone()),
                _ => return,
            },
            None => return,
        };
        match result {
            Ok(()) => {
                // A Cancel that came after the worker's last check: the DLL is in place, so the
                // download is done, but no project is switched on.
                let late_cancel = self.is_cancel_asked(id);
                self.finish_task_quietly(id, TaskState::Done);
                self.rescan_installed();
                if late_cancel {
                    self.switch_off_after_cancel(id, &projects, &php_dir);
                    return;
                }
                for name in &projects {
                    let Some(index) = self.project_index(name) else {
                        continue;
                    };
                    if self.projects[index].is_busy() {
                        // A Save or restart now would be refused or lost: it is applied once
                        // the start or stop has ended.
                        self.projects[index].xdebug_pending = Some(php_dir.clone());
                        continue;
                    }
                    self.switch_xdebug_on(name, &php_dir);
                }
            }
            Err(TaskState::Cancelled) => {
                self.finish_task_quietly(id, TaskState::Cancelled);
                self.switch_off_after_cancel(id, &projects, &php_dir);
            }
            Err(state) => {
                let message = match &state {
                    TaskState::Failed { message } => message.clone(),
                    _ => "unknown error".to_owned(),
                };
                self.finish_task_quietly(id, state);
                for name in &projects {
                    // From the switch, the project was never saved with Xdebug on. After a PHP
                    // change or at start, the switch is already on and stays on.
                    let switch_is_on = self
                        .project_index(name)
                        .map(|index| self.projects[index].project.xdebug)
                        .unwrap_or(false);
                    let text = if switch_is_on {
                        format!(
                            "Cannot download Xdebug: {message} {name} runs without Xdebug; the download is tried again on its next start."
                        )
                    } else {
                        format!("Cannot download Xdebug: {message} Xdebug stays off.")
                    };
                    self.notify(NoticeLevel::Error, text);
                }
            }
        }
    }

    /// Turns Xdebug on in a project that waited for the DLL of a PHP build, or restarts it when
    /// the switch was on already (the PHP version changed), so the new `php.ini` loads it.
    ///
    /// * `name` - the project; it is neither starting nor stopping.
    /// * `php_dir` - the PHP build folder the DLL was downloaded into.
    fn switch_xdebug_on(&mut self, name: &ProjectId, php_dir: &Path) {
        if !self.uses_php_build(name, php_dir) || installed_dll(php_dir).is_none() {
            return;
        }
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.closing.is_some() {
            // While PenDevo closes, nothing restarts: the switch is only saved, so the next
            // start loads Xdebug.
            if !self.projects[index].project.xdebug {
                let mut changed = self.projects[index].project.clone();
                changed.xdebug = true;
                if let Err(error) = project::save(self.paths.data(), &changed) {
                    self.notify(NoticeLevel::Error, error.to_string());
                    return;
                }
                self.projects[index].project = changed;
                self.dirty = true;
            }
            return;
        }
        if !self.projects[index].project.xdebug {
            self.apply_xdebug(name, true);
        } else if self.projects[index].is_up() {
            self.restart_project(name);
        }
    }

    /// Applies an Xdebug download that ended while the project was starting or stopping, once
    /// it is neither.
    ///
    /// * `name` - the project.
    pub(super) fn apply_pending_xdebug(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.projects[index].is_busy() {
            return;
        }
        let Some(php_dir) = self.projects[index].xdebug_pending.take() else {
            return;
        };
        self.switch_xdebug_on(name, &php_dir);
    }

    /// Turns the Xdebug switch off in the projects that waited for a cancelled download, so
    /// nothing starts the download again until the user turns it on. Their `php.ini` has no
    /// Xdebug yet, so a running project needs no restart. While PenDevo closes, the switches
    /// stay as the user left them.
    ///
    /// * `id` - the task.
    /// * `projects` - the projects that waited for it.
    /// * `php_dir` - the PHP build folder of the download.
    pub(super) fn switch_off_after_cancel(
        &mut self,
        id: u64,
        projects: &[ProjectId],
        php_dir: &Path,
    ) {
        if self.closing.is_some() {
            return;
        }
        for name in projects {
            if !self.uses_php_build(name, php_dir) || self.waits_in_another_download(id, name) {
                continue;
            }
            let Some(index) = self.project_index(name) else {
                continue;
            };
            if !self.projects[index].project.xdebug {
                continue;
            }
            let mut changed = self.projects[index].project.clone();
            changed.xdebug = false;
            if let Err(error) = project::save(self.paths.data(), &changed) {
                self.notify(NoticeLevel::Error, error.to_string());
                continue;
            }
            self.projects[index].project = changed;
            self.dirty = true;
            self.notify(
                NoticeLevel::Info,
                format!(
                    "Xdebug download cancelled: Xdebug is off for {name}. Turn it on again to download it."
                ),
            );
        }
    }

    /// Cancel in a project's PHP tab: the project stops waiting for the Xdebug download and its
    /// switch goes off at once. The download itself is cancelled only when no other project
    /// waits for it any more.
    ///
    /// * `name` - the project.
    pub(super) fn cancel_xdebug_for(&mut self, name: &ProjectId) {
        let mut left = Vec::new();
        for entry in &mut self.tasks {
            if entry.task.state != TaskState::Running {
                continue;
            }
            if let TaskKind::Xdebug {
                projects, php_dir, ..
            } = &mut entry.task.kind
                && projects.contains(name)
            {
                projects.retain(|waiting| waiting != name);
                left.push((entry.task.id, php_dir.clone(), projects.is_empty()));
            }
        }
        for (id, php_dir, nobody_waits) in left {
            if nobody_waits {
                self.raise_cancel_flag(id);
            }
            self.switch_off_after_cancel(id, std::slice::from_ref(name), &php_dir);
        }
        self.dirty = true;
    }

    /// Returns whether a project still runs on a PHP build.
    ///
    /// * `name` - the project.
    /// * `php_dir` - the PHP build folder.
    fn uses_php_build(&self, name: &ProjectId, php_dir: &Path) -> bool {
        let Some(index) = self.project_index(name) else {
            return false;
        };
        let Runtime::Php(php) = &self.projects[index].project.runtime else {
            return false;
        };
        component_dir(&self.paths.bin(), ComponentKind::Php, &php.php) == php_dir
    }

    /// Returns whether a project also waits for another running Xdebug download.
    ///
    /// * `id` - the task to leave out.
    /// * `name` - the project.
    fn waits_in_another_download(&self, id: u64, name: &ProjectId) -> bool {
        self.tasks.iter().any(|entry| {
            entry.task.id != id
                && entry.task.state == TaskState::Running
                && matches!(&entry.task.kind, TaskKind::Xdebug { projects, .. } if projects.contains(name))
        })
    }
}

/// Returns how an Xdebug download ended. The download tells a Cancel from a failure by the
/// error it returns, so the cancel flag is not read again: a Cancel pressed after a failure
/// leaves it a failure.
///
/// * `result` - what the download returned.
fn download_end<T>(result: Result<T, XdebugError>) -> Result<(), TaskState> {
    match result {
        Ok(_) => Ok(()),
        Err(error) if error.is_cancelled() => Err(TaskState::Cancelled),
        Err(error) => Err(TaskState::Failed {
            message: error.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{CreateProject, RuntimeRequest};
    use crate::paths::Paths;
    use crate::project::Template;
    use crate::settings::WebServerKind;

    /// Loads an engine on an empty test folder with PHP 8.4.15 (twice, as two builds) and
    /// Nginx marked as installed.
    fn test_core(name: &str) -> (PathBuf, Core) {
        let root =
            std::env::temp_dir().join(format!("pendevo-xdebug-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        for (kind, folder, version) in [
            (ComponentKind::Php, "8.4.15", "8.4.15"),
            (ComponentKind::Php, "8.4.15-b", "8.4.15"),
            (ComponentKind::Nginx, "1.30.8", "1.30.8"),
        ] {
            crate::builds::resolve::fake_build(&paths.bin(), kind, folder, version);
        }
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let repaint: super::super::Repaint = std::sync::Arc::new(|| {});
        (root, Core::load(paths, slot, repaint).0)
    }

    /// Creates a blank PHP project and waits for it.
    fn add_project(core: &mut Core, root: &Path, name: &str) -> ProjectId {
        core.create_project(CreateProject {
            start_with: Vec::new(),
            web_root: None,
            name: name.to_owned(),
            folder: root.join("www").join(name),
            domain: format!("{name}.localhost"),
            aliases: Vec::new(),
            template: Template::Blank,
            runtime: RuntimeRequest::Php {
                php: "8.4.15".to_owned(),
                web_server: WebServerKind::Nginx,
                web_server_version: "1.30.8".to_owned(),
                node: None,
            },
            commands: None,
            vite: crate::templates::ViteFlavour::React,
            port: None,
            open_terminal: false,
        });
        loop {
            let event = core
                .events_in
                .recv_timeout(std::time::Duration::from_secs(20))
                .expect("the creation did not end");
            let done = matches!(event, Event::ProjectCreated { .. });
            core.on_event(event);
            if done {
                break;
            }
        }
        ProjectId::new(name).unwrap()
    }

    /// Saves a project with its Xdebug switch on, as a start or save that needs the DLL does.
    fn switch_on_without_dll(core: &mut Core, name: &ProjectId) {
        let index = core.project_index(name).unwrap();
        let mut changed = core.projects[index].project.clone();
        changed.xdebug = true;
        project::save(core.paths.data(), &changed).unwrap();
        core.projects[index].project = changed;
    }

    fn php_dir(core: &Core) -> PathBuf {
        component_dir(&core.paths.bin(), ComponentKind::Php, "8.4.15")
    }

    fn saved_xdebug(core: &Core, name: &ProjectId) -> bool {
        project::load_all(core.paths.data())
            .0
            .into_iter()
            .find(|project| &project.name == name)
            .unwrap()
            .xdebug
    }

    fn task_state(core: &Core, id: u64) -> TaskState {
        core.tasks
            .iter()
            .find(|entry| entry.task.id == id)
            .unwrap()
            .task
            .state
            .clone()
    }

    fn put_dll(php_dir: &Path) {
        let ext = php_dir.join("ext");
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join("php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll"), "x").unwrap();
    }

    /// A second project joins the running download of its PHP build; a Cancel turns the
    /// switch off in every waiting project that had it on, so no start or save downloads again.
    #[test]
    fn a_cancelled_download_turns_the_waiting_switches_off() {
        let (root, mut core) = test_core("cancel");
        let shop = add_project(&mut core, &root, "shop");
        let blog = add_project(&mut core, &root, "blog");
        switch_on_without_dll(&mut core, &shop);
        let php_dir = php_dir(&core);
        let (id, _) = core.add_xdebug_task(&shop, "8.4.15", &php_dir).unwrap();
        assert!(core.add_xdebug_task(&blog, "8.4.15", &php_dir).is_none());
        assert!(core.add_xdebug_task(&blog, "8.4.15", &php_dir).is_none());
        let waiting = match &core.tasks.last().unwrap().task.kind {
            TaskKind::Xdebug { projects, .. } => projects.clone(),
            _ => Vec::new(),
        };
        assert_eq!(waiting, vec![shop.clone(), blog.clone()]);

        core.on_xdebug_downloaded(id, Err(TaskState::Cancelled));
        assert_eq!(task_state(&core, id), TaskState::Cancelled);
        assert!(!saved_xdebug(&core, &shop));
        assert!(!saved_xdebug(&core, &blog));
        let index = core.project_index(&shop).unwrap();
        assert!(!core.projects[index].project.xdebug);
        let tasks_before = core.tasks.len();
        core.ensure_xdebug_dll(&shop);
        assert_eq!(core.tasks.len(), tasks_before, "the download started again");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// When the download ends, every waiting project gets Xdebug on.
    #[test]
    fn a_done_download_switches_every_waiting_project_on() {
        let (root, mut core) = test_core("done");
        let shop = add_project(&mut core, &root, "shop");
        let blog = add_project(&mut core, &root, "blog");
        let php_dir = php_dir(&core);
        let (id, _) = core.add_xdebug_task(&shop, "8.4.15", &php_dir).unwrap();
        assert!(core.add_xdebug_task(&blog, "8.4.15", &php_dir).is_none());
        put_dll(&php_dir);
        core.on_xdebug_downloaded(id, Ok(()));
        assert_eq!(task_state(&core, id), TaskState::Done);
        assert!(saved_xdebug(&core, &shop));
        assert!(saved_xdebug(&core, &blog));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A Cancel that comes after the worker's last check does not switch Xdebug on.
    #[test]
    fn a_late_cancel_does_not_switch_xdebug_on() {
        let (root, mut core) = test_core("late");
        let shop = add_project(&mut core, &root, "shop");
        let php_dir = php_dir(&core);
        let (id, _) = core.add_xdebug_task(&shop, "8.4.15", &php_dir).unwrap();
        put_dll(&php_dir);
        core.cancel_task(id);
        core.on_xdebug_downloaded(id, Ok(()));
        assert_eq!(task_state(&core, id), TaskState::Done);
        assert!(!saved_xdebug(&core, &shop));
        let index = core.project_index(&shop).unwrap();
        assert!(!core.projects[index].project.xdebug);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Cancel turns the waiting switches off at once, so a Start or Save before the download
    /// has ended does not start it again.
    #[test]
    fn a_cancel_turns_the_switch_off_before_the_download_ends() {
        let (root, mut core) = test_core("cancel-at-once");
        let shop = add_project(&mut core, &root, "shop");
        switch_on_without_dll(&mut core, &shop);
        let php_dir = php_dir(&core);
        let (id, _) = core.add_xdebug_task(&shop, "8.4.15", &php_dir).unwrap();
        core.cancel_task(id);
        assert_eq!(task_state(&core, id), TaskState::Running);
        assert!(!saved_xdebug(&core, &shop));
        let tasks_before = core.tasks.len();
        core.ensure_xdebug_dll(&shop);
        assert_eq!(core.tasks.len(), tasks_before, "the download started again");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Cancel in one project's PHP tab leaves the other project's download running; the
    /// download stops once no project waits for it.
    #[test]
    fn a_cancel_in_one_project_keeps_the_download_for_the_other() {
        let (root, mut core) = test_core("cancel-one");
        let shop = add_project(&mut core, &root, "shop");
        let blog = add_project(&mut core, &root, "blog");
        switch_on_without_dll(&mut core, &shop);
        switch_on_without_dll(&mut core, &blog);
        let php_dir = php_dir(&core);
        let (id, _) = core.add_xdebug_task(&shop, "8.4.15", &php_dir).unwrap();
        assert!(core.add_xdebug_task(&blog, "8.4.15", &php_dir).is_none());

        core.cancel_xdebug_for(&blog);
        assert!(!core.is_cancel_asked(id));
        assert!(!saved_xdebug(&core, &blog));
        assert!(saved_xdebug(&core, &shop));
        let waiting = match &core.tasks.last().unwrap().task.kind {
            TaskKind::Xdebug { projects, .. } => projects.clone(),
            _ => Vec::new(),
        };
        assert_eq!(waiting, vec![shop.clone()]);

        core.cancel_xdebug_for(&shop);
        assert!(core.is_cancel_asked(id));
        assert!(!saved_xdebug(&core, &shop));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A PHP build that an Xdebug download or a PECL install writes into cannot be removed
    /// until that task has ended.
    #[test]
    fn a_php_build_is_not_removed_while_a_download_writes_into_it() {
        let (root, mut core) = test_core("remove-busy");
        let shop = add_project(&mut core, &root, "shop");
        // The second build: no project uses it, so only the task can hold its removal.
        let php_dir = component_dir(&core.paths.bin(), ComponentKind::Php, "8.4.15-b");
        assert_ne!(php_dir, self::php_dir(&core));
        core.rescan_installed();
        let row = core
            .installed
            .iter()
            .find(|row| row.folder == php_dir)
            .cloned()
            .unwrap();
        let (id, _) = core.add_xdebug_task(&shop, "8.4.15", &php_dir).unwrap();
        core.remove_component(ComponentKind::Php, &row.folder_name);
        assert!(
            php_dir.is_dir(),
            "the build went while Xdebug downloaded into it"
        );
        assert!(
            core.notices
                .iter()
                .any(|notice| notice.text.contains("while the Xdebug download runs"))
        );
        core.finish_task_quietly(id, TaskState::Cancelled);

        let (pecl, _) = core.add_task(
            TaskKind::PeclExtension {
                php: row.id.clone().unwrap(),
                extension: "redis".to_owned(),
            },
            "Downloading redis",
        );
        core.remove_component(ComponentKind::Php, &row.folder_name);
        assert!(
            php_dir.is_dir(),
            "the build went while redis installed into it"
        );
        let said = core
            .notices
            .iter()
            .any(|notice| notice.text.contains("while the redis install runs"));
        assert!(said);
        core.finish_task_quietly(pecl, TaskState::Cancelled);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A download that ends while its project starts or stops is not lost and asks for no
    /// Save: the switch goes on once the start or stop has ended.
    #[test]
    fn a_download_that_ends_while_the_project_is_busy_is_applied_afterwards() {
        let (root, mut core) = test_core("busy");
        let shop = add_project(&mut core, &root, "shop");
        let blog = add_project(&mut core, &root, "blog");
        let php_dir = php_dir(&core);
        let (id, _) = core.add_xdebug_task(&shop, "8.4.15", &php_dir).unwrap();
        assert!(core.add_xdebug_task(&blog, "8.4.15", &php_dir).is_none());
        let shop_index = core.project_index(&shop).unwrap();
        let blog_index = core.project_index(&blog).unwrap();
        core.projects[shop_index].set_busy_for_test(false);
        core.projects[blog_index].set_busy_for_test(true);
        put_dll(&php_dir);
        core.on_xdebug_downloaded(id, Ok(()));
        assert!(!saved_xdebug(&core, &shop));
        assert!(!saved_xdebug(&core, &blog));
        let asked_for_save = core
            .notices
            .iter()
            .any(|notice| notice.text.contains("Save again"));
        assert!(!asked_for_save, "a Save the user never pressed was refused");

        core.on_project_stopped(&shop, false);
        assert!(saved_xdebug(&core, &shop));
        core.on_project_started(
            &blog,
            Err(super::super::projects::StartFailure {
                message: "port in use".to_owned(),
                install_exit: None,
            }),
        );
        assert!(saved_xdebug(&core, &blog));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A download that failed stays a failure even when Cancel was pressed after it; only the
    /// download's own Cancelled error reads as a Cancel.
    #[test]
    fn a_failed_download_stays_failed_after_a_late_cancel() {
        let failed = download_end::<()>(Err(XdebugError::NoBuild {
            php: "8.4".to_owned(),
            arch: "x64",
        }));
        assert!(
            matches!(failed, Err(TaskState::Failed { .. })),
            "{failed:?}"
        );
        let cancelled = download_end::<()>(Err(XdebugError::Download(
            crate::catalog::download::DownloadError::Cancelled,
        )));
        assert_eq!(cancelled, Err(TaskState::Cancelled));
        assert_eq!(download_end(Ok(())), Ok(()));
    }

    /// While PenDevo closes, a download that ends only saves the switch: no project is saved
    /// through a restart and nothing asks for a Save.
    #[test]
    fn a_download_that_ends_while_closing_only_saves_the_switch() {
        let (root, mut core) = test_core("closing");
        let shop = add_project(&mut core, &root, "shop");
        let blog = add_project(&mut core, &root, "blog");
        let php_dir = php_dir(&core);
        put_dll(&php_dir);
        core.closing = Some(crate::api::Closing::default());
        // A project still marked as starting would be restarted, or asked to Save again.
        let blog_index = core.project_index(&blog).unwrap();
        core.projects[blog_index].set_busy_for_test(true);
        core.switch_xdebug_on(&blog, &php_dir);
        core.switch_xdebug_on(&shop, &php_dir);
        assert!(saved_xdebug(&core, &shop));
        assert!(saved_xdebug(&core, &blog));
        let shop_index = core.project_index(&shop).unwrap();
        assert!(!core.projects[shop_index].is_busy());
        assert!(core.projects[blog_index].is_busy());
        let asked_for_save = core
            .notices
            .iter()
            .any(|notice| notice.text.contains("Save again"));
        assert!(!asked_for_save);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two PHP builds with the same version each get their own download.
    #[test]
    fn two_builds_of_one_version_each_get_a_download() {
        let (root, mut core) = test_core("builds");
        let shop = add_project(&mut core, &root, "shop");
        let first = php_dir(&core);
        let second = component_dir(&core.paths.bin(), ComponentKind::Php, "8.4.15-b");
        assert_ne!(first, second);
        assert!(core.add_xdebug_task(&shop, "8.4.15", &first).is_some());
        assert!(core.add_xdebug_task(&shop, "8.4.15", &second).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}
