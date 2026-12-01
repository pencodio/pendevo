//! Terminals in the engine (spec: "Terminals and the activate command"): Open terminal here,
//! the activate scripts, and which shell Auto picks.

use super::Core;
use crate::api::NoticeLevel;
use crate::project::ProjectId;
use crate::runtime::env::Environment;
use crate::runtime::project::ProjectRunner;
use crate::runtime::terminal::{auto_shell, open_terminal, pick_shell, write_activate_scripts};

impl Core {
    /// Looks again at which shell Auto uses, for Settings and the ··· menu.
    pub(super) fn rescan_shell(&mut self) {
        let label = auto_shell().label().to_owned();
        if label != self.auto_terminal {
            self.auto_terminal = label;
            self.dirty = true;
        }
    }

    /// Builds a project's terminal environment and writes its activate scripts.
    ///
    /// * `name` - the project.
    ///
    /// Returns the environment, or `None` after a toast that says what is wrong.
    fn terminal_environment(&mut self, name: &ProjectId) -> Option<Environment> {
        let index = self.project_index(name)?;
        let project = self.projects[index].project.clone();
        let built = ProjectRunner::terminal_environment(&self.paths, &self.settings, &project)
            .and_then(|environment| {
                write_activate_scripts(&self.paths, &project, &environment)?;
                Ok(environment)
            });
        match built {
            Ok(environment) => Some(environment),
            Err(error) => {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot prepare a terminal for {name}. {error}"),
                );
                None
            }
        }
    }

    /// Opens a console in the project folder with the project's environment (Open terminal
    /// here). The shell follows Settings → Terminal.
    ///
    /// * `name` - the project.
    pub(super) fn open_project_terminal(&mut self, name: &ProjectId) {
        let Some(environment) = self.terminal_environment(name) else {
            return;
        };
        let Some(index) = self.project_index(name) else {
            return;
        };
        let (shell, note) = pick_shell(self.settings.terminal);
        let project = self.projects[index].project.clone();
        match open_terminal(&shell, &project, &environment) {
            Ok(pid) => {
                self.projects[index].terminal_pids.push(pid);
                if let Some(note) = note {
                    self.notify(NoticeLevel::Warning, note);
                }
            }
            Err(error) => self.notify(
                NoticeLevel::Error,
                format!("Cannot open {} for {name}: {error}", shell.label()),
            ),
        }
    }

    /// Writes a project's activate scripts again; the UI has copied the line that loads them.
    ///
    /// * `name` - the project.
    pub(super) fn write_activate(&mut self, name: &ProjectId) {
        if self.terminal_environment(name).is_some() {
            self.notify(
                NoticeLevel::Success,
                format!("Activate command for {name} copied. Paste it into any terminal."),
            );
        }
    }

    /// Rewrites the activate scripts after a runtime change, when they were written before,
    /// and reminds the user that open terminals keep the old versions.
    ///
    /// * `name` - the project.
    pub(super) fn refresh_activate(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let folder = crate::project::project_dir(self.paths.data(), name);
        let had_scripts = folder.join("activate.ps1").is_file();
        let had_terminals = !self.projects[index].terminal_pids.is_empty();
        if had_scripts {
            let _ = self.terminal_environment(name);
        }
        if had_terminals || had_scripts {
            self.notify(
                NoticeLevel::Info,
                format!(
                    "Terminals already open for {name} keep the old versions. Open a new one or load the activate command again."
                ),
            );
        }
    }
}
