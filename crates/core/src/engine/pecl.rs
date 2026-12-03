//! PECL extensions in a PHP build (milestone 15): Install downloads one of the pinned builds on a
//! worker thread as a task; Remove deletes it and turns it off in the projects that had it on.

use std::sync::atomic::Ordering;

use super::{Core, Event};
use crate::api::{InstalledComponent, NoticeLevel, TaskKind, TaskState};
use crate::catalog::ComponentKind;
use crate::catalog::pecl::{build_for, install, remove};
use crate::project::{self, Runtime};

impl Core {
    /// Returns the Components row of a PHP build.
    ///
    /// * `php` - the PHP build id.
    fn php_row(&self, php: &str) -> Option<InstalledComponent> {
        self.installed
            .iter()
            .find(|row| row.kind == ComponentKind::Php && row.id.as_deref() == Some(php))
            .cloned()
    }

    /// Returns the indexes of the projects that run on a PHP build.
    ///
    /// * `row` - the PHP build.
    fn projects_on_build(&self, row: &InstalledComponent) -> Vec<usize> {
        let mut found = Vec::new();
        for (index, entry) in self.projects.iter().enumerate() {
            let Runtime::Php(php) = &entry.project.runtime else {
                continue;
            };
            if row.id.as_deref() == Some(php.php.as_str()) || row.version == php.php {
                found.push(index);
            }
        }
        found
    }

    /// Starts the download of a PECL extension into a PHP build.
    ///
    /// * `php` - the PHP build id.
    /// * `extension` - the extension name.
    pub(super) fn install_pecl_extension(&mut self, php: &str, extension: &str) {
        let Some(row) = self.php_row(php) else {
            return;
        };
        let Some(build) = build_for(extension, &row.version) else {
            self.notify(
                NoticeLevel::Error,
                format!("PenDevo has no {extension} build for PHP {}.", row.version),
            );
            return;
        };
        let kind = TaskKind::PeclExtension {
            php: php.to_owned(),
            extension: extension.to_owned(),
        };
        let already = self
            .tasks
            .iter()
            .any(|entry| entry.task.state == TaskState::Running && entry.task.kind == kind);
        if already {
            return;
        }
        let step = format!("Downloading {extension} {}", build.version);
        let (id, cancel) = self.add_task(kind, &step);
        let downloader = self.downloader.clone();
        let downloads = self.paths.downloads();
        let events = self.events.clone();
        let php_dir = row.folder.clone();
        let php_label = format!("PHP {}", row.version);
        std::thread::spawn(move || {
            let progress_events = events.clone();
            let mut progress = |done: u64, total: Option<u64>| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: step.clone(),
                    done,
                    total,
                });
            };
            let result = install(
                &downloader,
                &build,
                &php_dir,
                &downloads,
                id,
                &mut progress,
                &cancel,
            );
            let outcome = match result {
                Ok(_) => Ok(format!(
                    "{} {} is installed in {php_label}. Turn it on in a project's PHP tab.",
                    build.extension, build.version
                )),
                Err(_) if cancel.load(Ordering::SeqCst) => Err(TaskState::Cancelled),
                Err(error) => Err(TaskState::Failed {
                    message: error.to_string(),
                }),
            };
            let _ = events.send(Event::PeclInstalled {
                id,
                result: outcome,
            });
        });
    }

    /// Ends a PECL install: the Components scan picks the new DLL up.
    ///
    /// * `id` - the task.
    /// * `result` - the message to show, or how the install failed.
    pub(super) fn on_pecl_installed(&mut self, id: u64, result: Result<String, TaskState>) {
        match result {
            Ok(message) => {
                self.finish_task_quietly(id, TaskState::Done);
                self.rescan_installed();
                self.notify(NoticeLevel::Success, message);
            }
            Err(TaskState::Cancelled) => self.finish_task_quietly(id, TaskState::Cancelled),
            Err(state) => {
                let message = match &state {
                    TaskState::Failed { message } => message.clone(),
                    _ => "unknown error".to_owned(),
                };
                self.finish_task_quietly(id, state);
                self.notify(NoticeLevel::Error, format!("Cannot install: {message}"));
            }
        }
    }

    /// Deletes a PECL extension from a PHP build. A running project that has it on holds the
    /// DLL open, so it must stop first; stopped projects that had it on get it turned off.
    ///
    /// * `php` - the PHP build id.
    /// * `extension` - the extension name.
    pub(super) fn remove_pecl_extension(&mut self, php: &str, extension: &str) {
        let Some(row) = self.php_row(php) else {
            return;
        };
        let users = self.projects_on_build(&row);
        let mut running = Vec::new();
        for index in &users {
            let entry = &self.projects[*index];
            let on =
                crate::services::php_cgi::extension_is_on(extension, &entry.project.php.extensions);
            if on && (entry.is_up() || entry.is_busy()) {
                running.push(entry.project.name.to_string());
            }
        }
        if !running.is_empty() {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{extension} is loaded by {}. Stop it first.",
                    running.join(", ")
                ),
            );
            return;
        }
        if let Err(error) = remove(&row.folder, extension) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        for index in users {
            let mut changed = self.projects[index].project.clone();
            if changed.php.extensions.remove(extension).is_none() {
                continue;
            }
            match project::save(self.paths.data(), &changed) {
                Ok(()) => self.projects[index].project = changed,
                Err(error) => self.notify(NoticeLevel::Error, error.to_string()),
            }
        }
        self.dirty = true;
        self.rescan_installed();
        self.notify(
            NoticeLevel::Success,
            format!("{extension} is removed from PHP {}.", row.version),
        );
    }
}
