//! Terminals in the engine (spec: "Terminals and the activate command"): Open terminal here,
//! the activate scripts, and which shell Auto picks.

use std::time::Duration;

use super::Core;
use crate::api::{NoticeLevel, TerminalProcess};
use crate::catalog::ComponentKind;
use crate::catalog::install::component_dir;
use crate::platform::windows::{
    process_image_path, process_list, tcp_listeners, terminate_process,
};
use crate::ports::{Port, wait_until_free};
use crate::project::{JsEngine, ProjectId, Runtime};
use crate::runtime::env::Environment;
use crate::runtime::external::{Owner, find_on_port, find_wrong_port, tree_to_stop};
use crate::runtime::project::ProjectRunner;
use crate::runtime::terminal::{auto_shell, open_terminal, pick_shell, write_activate_scripts};

/// How long Stop… waits for the port to be free before the row is read again.
const STOP_WAIT: Duration = Duration::from_secs(3);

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
        if self.refuses_start_while_closing("A terminal") {
            return;
        }
        let Some(environment) = self.terminal_environment(name) else {
            return;
        };
        let Some(index) = self.project_index(name) else {
            return;
        };
        let (shell, note) = pick_shell(self.settings.terminal);
        let project = self.projects[index].project.clone();
        let shown = project.with_versions(&self.paths.bin());
        match open_terminal(&shell, &shown, &environment) {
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

    /// Looks for dev servers started from a terminal (spec: "Running in a terminal") and for
    /// processes from a project's terminal on the wrong port. Runs every 2 seconds and when
    /// the window gets focus; only reads the socket table and the process list.
    pub(super) fn scan_terminals(&mut self) {
        let watched = self.projects.iter().any(|entry| {
            matches!(entry.project.runtime, Runtime::Js(_)) && !entry.is_up() && !entry.is_busy()
        });
        let any_shown = self
            .projects
            .iter()
            .any(|entry| entry.terminal_process.is_some() || entry.wrong_port.is_some());
        if !watched && !any_shown {
            return;
        }
        let (Ok(listeners), Ok(processes)) = (tcp_listeners(), process_list()) else {
            return;
        };
        let bin = self.paths.bin();
        let mut all_ports: Vec<u16> = Vec::new();
        for reservation in self.reservations(None) {
            for port in reservation.ports {
                all_ports.push(port.0);
            }
        }
        let image_path = |pid: u32| process_image_path(pid).ok();
        let mut changed = false;
        for entry in &mut self.projects {
            entry
                .terminal_pids
                .retain(|pid| processes.iter().any(|process| process.pid == *pid));
            let mut found_process = None;
            let mut wrong_port = None;
            if let Runtime::Js(js) = &entry.project.runtime
                && !entry.is_up()
                && !entry.is_busy()
            {
                let kind = match js.engine {
                    JsEngine::Node => ComponentKind::Node,
                    JsEngine::Bun => ComponentKind::Bun,
                };
                let runtime = component_dir(&bin, kind, &js.version);
                let owner = Owner {
                    port: js.app_port.0,
                    folder: &entry.project.folder,
                    runtime: &runtime,
                    terminals: &entry.terminal_pids,
                };
                match find_on_port(&owner, &listeners, &processes, &image_path) {
                    Some(found) => {
                        found_process = Some(TerminalProcess {
                            image: found.image,
                            pid: found.pid,
                            port: Port(found.port),
                        });
                    }
                    None => {
                        let mut taken = all_ports.clone();
                        taken.retain(|port| *port != js.app_port.0);
                        wrong_port = find_wrong_port(&owner, &listeners, &processes, &taken)
                            .map(|found| Port(found.port));
                    }
                }
            }
            if entry.terminal_process != found_process || entry.wrong_port != wrong_port {
                entry.terminal_process = found_process;
                entry.wrong_port = wrong_port;
                changed = true;
            }
        }
        if changed {
            self.dirty = true;
        }
    }

    /// Ends a dev server that was started from a terminal, and the processes below it, after
    /// the user confirmed (Stop…). The terminal itself stays open.
    ///
    /// * `name` - the project.
    /// * `pid` - the listening process the row showed.
    pub(super) fn stop_terminal_process(&mut self, name: &ProjectId, pid: u32) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let Some(shown) = self.projects[index].terminal_process.clone() else {
            return;
        };
        // Only the process PenDevo identified and showed is ended.
        if shown.pid != pid {
            return;
        }
        let processes = process_list().unwrap_or_default();
        let mut first_error = None;
        for target in tree_to_stop(pid, &processes) {
            if let Err(error) = terminate_process(target, 1)
                && target == pid
            {
                first_error = Some(error);
            }
        }
        if let Some(error) = first_error {
            self.notify(
                NoticeLevel::Error,
                format!("Cannot stop {} (PID {pid}): {error}", shown.image),
            );
            return;
        }
        let _ = wait_until_free(&[shown.port], STOP_WAIT);
        self.notify(
            NoticeLevel::Success,
            format!(
                "{} (PID {pid}) stopped. The terminal stays open.",
                shown.image
            ),
        );
        self.scan_terminals();
    }
}
