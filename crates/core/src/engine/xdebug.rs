//! The Xdebug switch of the PHP tab (spec: "Xdebug per project"): downloads the matching
//! DLL once per PHP version when it is missing, then saves the project, which restarts it
//! when it runs. Other projects on the same PHP version are not affected.

use std::sync::atomic::Ordering;

use super::{Core, Event};
use crate::api::{NoticeLevel, TaskKind, TaskState};
use crate::builds::version_of_pin;
use crate::catalog::ComponentKind;
use crate::catalog::install::component_dir;
use crate::catalog::xdebug::{download, installed_dll};
use crate::project::{ProjectId, Runtime};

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
        self.save_project(changed);
    }

    /// Downloads the Xdebug DLL for a PHP version on a worker thread, as a task.
    fn download_xdebug(
        &mut self,
        name: &ProjectId,
        php_version: &str,
        php_dir: std::path::PathBuf,
    ) {
        let already = self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running
                && entry.task.kind
                    == TaskKind::Xdebug {
                        php: php_version.to_owned(),
                    }
        });
        if already {
            return;
        }
        let (id, cancel) = self.add_task(
            TaskKind::Xdebug {
                php: php_version.to_owned(),
            },
            "Downloading Xdebug",
        );
        let downloader = self.downloader.clone();
        let downloads = self.paths.downloads();
        let events = self.events.clone();
        let php = php_version.to_owned();
        let project = name.clone();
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
                &mut progress,
                &cancel,
            );
            let outcome = match result {
                Ok(_) => Ok(()),
                Err(_) if cancel.load(Ordering::SeqCst) => Err(TaskState::Cancelled),
                Err(error) => Err(TaskState::Failed {
                    message: error.to_string(),
                }),
            };
            let _ = events.send(Event::XdebugDownloaded {
                id,
                project,
                result: outcome,
            });
        });
    }

    /// Turns Xdebug on once its DLL is in place, or says why it could not be downloaded.
    ///
    /// * `id` - the task.
    /// * `name` - the project whose switch started the download.
    /// * `result` - how the download ended.
    pub(super) fn on_xdebug_downloaded(
        &mut self,
        id: u64,
        name: &ProjectId,
        result: Result<(), TaskState>,
    ) {
        match result {
            Ok(()) => {
                self.finish_task_quietly(id, TaskState::Done);
                self.rescan_installed();
                let Some(index) = self.project_index(name) else {
                    return;
                };
                if !self.projects[index].project.xdebug {
                    self.apply_xdebug(name, true);
                } else if self.projects[index].is_up() {
                    // The switch was already on (the PHP version changed): restart so the
                    // new php.ini loads the DLL.
                    self.restart_project(name);
                }
            }
            Err(TaskState::Cancelled) => self.finish_task_quietly(id, TaskState::Cancelled),
            Err(state) => {
                let message = match &state {
                    TaskState::Failed { message } => message.clone(),
                    _ => "unknown error".to_owned(),
                };
                self.finish_task_quietly(id, state);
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
