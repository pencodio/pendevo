//! Services left from the last session (spec: "Crash safety and orphan recovery"): found at
//! launch from `run\processes.json`, then re-attached or stopped as the user chooses. What
//! starts with PenDevo waits for that choice.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::Core;
use crate::api::{Leftover, NoticeAction, NoticeLevel};
use crate::leftovers::{self, Owner, Record};
use crate::platform::windows::{
    ProcessEntry, is_in_a_job, process_identity, process_list, tcp_listeners, terminate_process,
};
use crate::project::ProjectId;
use crate::runtime::external::tree_to_stop;

/// How long Stop waits for an ended process to be gone.
const END_WAIT: Duration = Duration::from_secs(5);

/// Ends a process and every process below it, and waits a moment until the root is gone.
///
/// * `pid` - the root process.
pub(super) fn end_tree(pid: u32) {
    let processes = process_list().unwrap_or_default();
    for target in tree_to_stop(pid, &processes) {
        let _ = terminate_process(target, 1);
    }
    let deadline = Instant::now() + END_WAIT;
    while process_identity(pid).is_ok() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Returns the name the dialog shows for a recorded service.
///
/// * `owner` - the service.
pub(super) fn owner_label(owner: &Owner) -> String {
    match owner {
        Owner::Process { project, process } => format!("{project}: {process}"),
        Owner::Instance { name } => name.clone(),
        Owner::Proxy => "Web proxy".to_owned(),
        Owner::Mailpit => "Mailpit".to_owned(),
    }
}

impl Core {
    /// Reads the records of the last session and keeps those whose process still runs.
    /// Returns whether any was found; then start-on-open waits for the user's choice.
    pub(super) fn find_leftovers(&mut self) -> bool {
        self.leftovers = leftovers::find(&self.paths.run());
        !self.leftovers.is_empty()
    }

    /// Builds the dialog's list of services left from the last session.
    pub(super) fn leftover_views(&self) -> Vec<Leftover> {
        let mut views = Vec::new();
        for record in &self.leftovers {
            views.push(Leftover {
                label: owner_label(&record.owner),
                pid: record.pid,
                program: record.program.clone(),
            });
        }
        views
    }

    /// Re-attach: PenDevo supervises the services left from the last session again. Those
    /// that cannot be taken over are ended. Then whatever starts with PenDevo starts.
    pub(super) fn reattach_leftovers(&mut self) {
        let records = std::mem::take(&mut self.leftovers);
        if records.is_empty() {
            return;
        }
        self.records_stale = true;
        let mut failures = Vec::new();
        let mut projects: Vec<(String, Vec<(String, u32)>)> = Vec::new();
        for record in &records {
            let result = match &record.owner {
                Owner::Process { project, process } => {
                    let position = projects.iter().position(|(name, _)| name == project);
                    match position {
                        Some(index) => projects[index].1.push((process.clone(), record.pid)),
                        None => {
                            projects.push((project.clone(), vec![(process.clone(), record.pid)]))
                        }
                    }
                    Ok(())
                }
                Owner::Instance { name } => self.reattach_instance(name, record.pid),
                Owner::Proxy => self.reattach_proxy(record.pid),
                Owner::Mailpit => self.reattach_mailpit(record.pid),
            };
            if let Err(message) = result {
                end_tree(record.pid);
                failures.push(format!("{}: {message}", owner_label(&record.owner)));
            }
        }
        for (project, pids) in projects {
            let result = match ProjectId::new(&project) {
                Ok(id) => self.reattach_project(&id, &pids),
                Err(error) => Err(error.to_string()),
            };
            if let Err(message) = result {
                for (_, pid) in &pids {
                    end_tree(*pid);
                }
                failures.push(format!("{project}: {message}"));
            }
        }
        if failures.is_empty() {
            self.notify(
                NoticeLevel::Success,
                "Services from the last session are supervised again.".to_owned(),
            );
        } else {
            self.notify(
                NoticeLevel::Warning,
                format!(
                    "Some services could not be re-attached and were stopped. {}",
                    failures.join(" ")
                ),
            );
        }
        self.start_on_open();
    }

    /// Stop: ends the services left from the last session; MySQL shuts down gracefully.
    /// Then whatever starts with PenDevo starts.
    pub(super) fn stop_leftovers(&mut self) {
        let records: Vec<Record> = std::mem::take(&mut self.leftovers);
        if records.is_empty() {
            return;
        }
        self.records_stale = true;
        for record in &records {
            if let Owner::Instance { name } = &record.owner
                && self.instance_is_mysql(name)
                && self.reattach_instance(name, record.pid).is_ok()
            {
                self.stop_instance(name);
                continue;
            }
            end_tree(record.pid);
        }
        self.notify(
            NoticeLevel::Success,
            "Services from the last session were stopped.".to_owned(),
        );
        self.start_on_open();
    }
}

/// A process from `<data>\bin` that PenDevo does not supervise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stray {
    pub pid: u32,
    pub program: PathBuf,
}

/// Finds the port in a "port N is in use" message.
///
/// * `text` - the message.
///
/// Returns the port, or `None` when the message is about something else.
pub(super) fn busy_port(text: &str) -> Option<u16> {
    let start = text.find("port ")? + "port ".len();
    let rest = &text[start..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || !rest[digits.len()..].starts_with(" is in use") {
        return None;
    }
    digits.parse().ok()
}

impl Core {
    /// Returns every process that belongs to a service PenDevo supervises now: the
    /// recorded service processes, Adminer, and every process below them.
    ///
    /// * `processes` - the process list.
    pub(super) fn supervised_pids(&self, processes: &[ProcessEntry]) -> HashSet<u32> {
        let mut roots = Vec::new();
        for (_, pid) in &self.recorded {
            roots.push(*pid);
        }
        if let Some(pid) = self.adminer.pid() {
            roots.push(pid);
        }
        let mut pids = HashSet::new();
        for root in roots {
            for pid in tree_to_stop(root, processes) {
                pids.insert(pid);
            }
        }
        pids
    }

    /// Returns a process as a stray when it runs from `<data>\bin` and PenDevo does not
    /// supervise it.
    ///
    /// * `pid` - the process.
    /// * `supervised` - from [`Core::supervised_pids`].
    pub(super) fn stray(&self, pid: u32, supervised: &HashSet<u32>) -> Option<Stray> {
        if supervised.contains(&pid) {
            return None;
        }
        let identity = process_identity(pid).ok()?;
        if !leftovers::is_under(&identity.program, &self.paths.bin()) {
            return None;
        }
        Some(Stray {
            pid,
            program: identity.program,
        })
    }

    /// Turns "port N is in use" into "left over from a previous PenDevo session" with a
    /// Stop button, when the port's owner is a stray from `<data>\bin`.
    ///
    /// * `text` - an error message.
    ///
    /// Returns the message and button to show instead, or `None` to show it as it is.
    pub(super) fn explain_busy_port(&self, text: &str) -> Option<(String, NoticeAction)> {
        let port = busy_port(text)?;
        let mut owner = None;
        for listener in tcp_listeners().ok()? {
            if listener.port == port {
                owner = Some(listener.pid);
            }
        }
        let processes = process_list().ok()?;
        let stray = self.stray(owner?, &self.supervised_pids(&processes))?;
        let image = stray
            .program
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let from = format!("port {port} is in use");
        let to = format!(
            "port {port} is in use by {image} (PID {}), left over from a previous PenDevo session",
            stray.pid
        );
        Some((
            text.replacen(&from, &to, 1),
            NoticeAction::StopLeftover(stray.pid),
        ))
    }

    /// Ends a process from `<data>\bin` that PenDevo does not supervise, and the processes
    /// below it (Stop on a "left over" toast).
    ///
    /// * `pid` - the process.
    pub(super) fn stop_stray(&mut self, pid: u32) {
        let processes = process_list().unwrap_or_default();
        let Some(stray) = self.stray(pid, &self.supervised_pids(&processes)) else {
            self.notify(
                NoticeLevel::Info,
                format!("PID {pid} is not a left-over PenDevo process any more."),
            );
            return;
        };
        end_tree(stray.pid);
        self.notify(
            NoticeLevel::Success,
            format!(
                "{} (PID {}) stopped. Start the service again.",
                stray.program.display(),
                stray.pid
            ),
        );
    }
}

impl Core {
    /// Clean up orphans: lists every process running from `<data>\bin` that no job owns
    /// and PenDevo does not supervise, for the dialog.
    pub(super) fn find_orphans(&mut self) {
        let processes = process_list().unwrap_or_default();
        let supervised = self.supervised_pids(&processes);
        let own = std::process::id();
        let mut orphans = Vec::new();
        for entry in &processes {
            if entry.pid == own || entry.pid == 0 {
                continue;
            }
            let Some(stray) = self.stray(entry.pid, &supervised) else {
                continue;
            };
            // Terminals and their dev servers run in a job of their own.
            if is_in_a_job(stray.pid).unwrap_or(true) {
                continue;
            }
            orphans.push(Leftover {
                label: entry.image.clone(),
                pid: stray.pid,
                program: stray.program,
            });
        }
        orphans.sort_by(|first, second| first.label.cmp(&second.label));
        self.orphans = Some(orphans);
    }

    /// Ends the orphans the dialog listed, with the processes below them, and looks again.
    pub(super) fn stop_orphans(&mut self) {
        let listed = self.orphans.take().unwrap_or_default();
        let processes = process_list().unwrap_or_default();
        let supervised = self.supervised_pids(&processes);
        let mut stopped = 0;
        for orphan in &listed {
            // Only a process that is still the same stray is ended.
            if let Some(stray) = self.stray(orphan.pid, &supervised)
                && stray.program == orphan.program
            {
                end_tree(stray.pid);
                stopped += 1;
            }
        }
        self.notify(
            NoticeLevel::Success,
            format!("Stopped {stopped} orphan process(es)."),
        );
        self.find_orphans();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busy_port_is_read_from_the_message() {
        assert_eq!(
            busy_port("MySQL 8.4 (mysql-8.4) crashed: port 3307 is in use. See x.log."),
            Some(3307)
        );
        assert_eq!(busy_port("port 80 is in use"), Some(80));
        assert_eq!(busy_port("Pick another port or leave it on Auto."), None);
        assert_eq!(busy_port("port 80 is free"), None);
    }
}
