//! Keeps `run\processes.json` up to date (spec: "Persist a runtime file on every start and
//! stop"): each running service process with its owner, PID, creation time and program.

use crate::api::{InstanceView, ProcessKind, ProjectView, SharedService};
use crate::leftovers::{self, Owner, Record};
use crate::platform::windows::process_identity;

use super::Core;

impl Core {
    /// Rewrites the record file when the set of running service processes changed. Records
    /// from the last session that wait for the user's choice are kept in it.
    ///
    /// * `projects` - the project views about to be published.
    /// * `instances` - the instance views.
    /// * `proxy` - the Web proxy view.
    /// * `mailpit` - the Mailpit view.
    pub(super) fn record_processes(
        &mut self,
        projects: &[ProjectView],
        instances: &[InstanceView],
        proxy: &SharedService,
        mailpit: &SharedService,
    ) {
        let mut running: Vec<(Owner, u32)> = Vec::new();
        for view in projects {
            for process in &view.processes {
                if process.kind == ProcessKind::Install || !process.state.is_up() {
                    continue;
                }
                if let Some(pid) = process.pid {
                    let owner = Owner::Process {
                        project: view.project.name.as_str().to_owned(),
                        process: process.key.clone(),
                    };
                    running.push((owner, pid));
                }
                // The other php-cgi workers of PHP 5.6 and 7.0, one process each.
                if process.kind == ProcessKind::FastCgi {
                    for (member, pid) in self.worker_pids(view).into_iter().skip(1) {
                        let owner = Owner::Process {
                            project: view.project.name.as_str().to_owned(),
                            process: super::projects::worker_key(&process.key, member),
                        };
                        running.push((owner, pid));
                    }
                }
            }
        }
        for view in instances {
            if let (true, Some(pid)) = (view.state.is_up(), view.pid) {
                let owner = Owner::Instance {
                    name: view.name().to_owned(),
                };
                running.push((owner, pid));
            }
        }
        if let (true, Some(pid)) = (proxy.state.is_up(), proxy.pid) {
            running.push((Owner::Proxy, pid));
        }
        if let (true, Some(pid)) = (mailpit.state.is_up(), mailpit.pid) {
            running.push((Owner::Mailpit, pid));
        }
        running.sort();
        if running == self.recorded && !self.records_stale {
            return;
        }
        let mut records: Vec<Record> = self.leftovers.clone();
        for (owner, pid) in &running {
            // A process that ended a moment ago has no identity and needs no record.
            if let Ok(identity) = process_identity(*pid) {
                records.push(Record {
                    owner: owner.clone(),
                    pid: *pid,
                    created: identity.created,
                    program: identity.program,
                });
            }
        }
        match leftovers::save(&self.paths.run(), &records) {
            Ok(()) => {
                self.recorded = running;
                self.records_stale = false;
            }
            Err(error) => tracing::warn!("Cannot write the process records: {error}"),
        }
    }

    /// Returns the place and PID of each php-cgi process of a PHP project that runs one
    /// php-cgi per worker (PHP 5.6 and 7.0); a single php-cgi gives one entry.
    ///
    /// * `view` - the project's view.
    fn worker_pids(&self, view: &ProjectView) -> Vec<(usize, u32)> {
        let Some(entry) = self
            .projects
            .iter()
            .find(|entry| entry.project.name == view.project.name)
        else {
            return Vec::new();
        };
        entry.worker_pids()
    }
}
