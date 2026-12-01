//! Services left from the last session (spec: "Crash safety and orphan recovery"): found at
//! launch from `run\processes.json`, then re-attached or stopped as the user chooses. What
//! starts with PenDevo waits for that choice.

use std::time::{Duration, Instant};

use super::Core;
use crate::api::{Leftover, NoticeLevel};
use crate::leftovers::{self, Owner, Record};
use crate::platform::windows::{process_identity, process_list, terminate_process};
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
