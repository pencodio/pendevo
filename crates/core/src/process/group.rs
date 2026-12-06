//! Several supervised processes that act as one service (roadmap 36.9): the php-cgi
//! workers of a PHP 5.6 or 7.0 project, one process per worker on its own port. Every other
//! service is a group of one. Each member keeps its own job, state and automatic restarts;
//! the group starts, stops and restarts them together and reports one state for all.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::power::Clock;
use crate::process::state::{Illegal, ServiceState, StateKind};
use crate::process::supervisor::{Service, ServiceSpec, ServiceStatus};

/// One service of a project: a single process, or one php-cgi per worker.
pub struct ServiceGroup {
    members: Vec<Arc<Service>>,
}

impl std::fmt::Debug for ServiceGroup {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServiceGroup")
            .field("members", &self.members.len())
            .field("status", &self.status())
            .finish()
    }
}

impl ServiceGroup {
    /// Makes a group of one service.
    ///
    /// * `service` - the service.
    ///
    /// Returns the group, shared like a service.
    pub fn single(service: Arc<Service>) -> Arc<ServiceGroup> {
        Arc::new(ServiceGroup {
            members: vec![service],
        })
    }

    /// Makes a group of several services that run together.
    ///
    /// * `members` - the services, at least one; the first one's spec and PID stand for
    ///   the group.
    ///
    /// Returns the group, or `None` for an empty list.
    pub fn new(members: Vec<Arc<Service>>) -> Option<Arc<ServiceGroup>> {
        if members.is_empty() {
            return None;
        }
        Some(Arc::new(ServiceGroup { members }))
    }

    /// Makes the php-cgi workers of one project (PHP 5.6 and 7.0): one service per spec,
    /// sharing a start gate so they start one at a time.
    ///
    /// * `workers` - each worker's spec (with its own port) and its label for the log
    ///   notes, such as "php-cgi :9102".
    /// * `clock` - the clock for start timeouts and the retry budget.
    ///
    /// Returns the group, or `None` for an empty list.
    pub fn of_workers(
        workers: Vec<(ServiceSpec, String)>,
        clock: &Arc<dyn Clock>,
    ) -> Option<Arc<ServiceGroup>> {
        let gate = Arc::new(Mutex::new(()));
        let mut members = Vec::new();
        for (spec, label) in workers {
            members.push(Service::new_worker(
                spec,
                label,
                Arc::clone(&gate),
                Arc::clone(clock),
            ));
        }
        ServiceGroup::new(members)
    }

    /// Returns the services of the group, in port order.
    pub fn members(&self) -> &[Arc<Service>] {
        &self.members
    }

    /// Returns what the first member runs (its log file is the group's log).
    pub fn spec(&self) -> &ServiceSpec {
        self.members[0].spec()
    }

    /// Returns whether two groups run the same processes: as many members, each with the
    /// same spec.
    ///
    /// * `other` - the other group.
    pub fn runs_the_same_as(&self, other: &ServiceGroup) -> bool {
        self.members.len() == other.members.len()
            && self
                .members
                .iter()
                .zip(&other.members)
                .all(|(mine, theirs)| mine.spec() == theirs.spec())
    }

    /// Returns how many processes the members' process trees hold together, or `None` when
    /// none runs.
    pub fn process_count(&self) -> Option<u32> {
        let mut total = None;
        for member in &self.members {
            if let Some(count) = member.process_count() {
                total = Some(total.unwrap_or(0) + count);
            }
        }
        total
    }

    /// Returns the PIDs of the members' current processes, in member order (`None` for a
    /// member without one).
    pub fn pids(&self) -> Vec<Option<u32>> {
        self.members
            .iter()
            .map(|member| member.status().pid)
            .collect()
    }

    /// Returns one state for the whole group: a crashed member makes the group Crashed, then
    /// Stopping, Starting and Running in that order; Running and Stopped only when every
    /// member is. The generation changes whenever a member's does; the PID is the first
    /// member's.
    pub fn status(&self) -> ServiceStatus {
        let statuses: Vec<ServiceStatus> =
            self.members.iter().map(|member| member.status()).collect();
        combine(&statuses)
    }

    /// Starts every member and waits until each is Running or has failed (php-cgi workers
    /// take turns through their start gate). When one fails, the others are stopped again, so
    /// a project never runs on part of its workers.
    ///
    /// Returns the group's status, or the failed member's status (with its reason, such as
    /// a port in use) when one failed; `Illegal` when a member is being stopped.
    pub fn start(&self) -> Result<ServiceStatus, Illegal> {
        let results = self.each(|member| member.start());
        let mut failed: Option<ServiceStatus> = None;
        for result in &results {
            match result {
                Err(illegal) => return Err(illegal.clone()),
                Ok(status) => {
                    if status.state.kind() != StateKind::Running && failed.is_none() {
                        failed = Some(status.clone());
                    }
                }
            }
        }
        let Some(failed) = failed else {
            return Ok(self.status());
        };
        if self.members.len() > 1 {
            // A member that crashed for good keeps showing why; the rest stop.
            self.each(|member| {
                let keeps_its_error = matches!(
                    member.status().state,
                    ServiceState::Crashed {
                        will_restart: false,
                        ..
                    }
                );
                if !keeps_its_error {
                    let _ = member.stop();
                }
            });
        }
        Ok(failed)
    }

    /// Stops every member at once and waits until all have exited and their ports are free.
    ///
    /// Returns the status afterwards. Stopping never conflicts, so it never fails.
    pub fn stop(&self) -> Result<ServiceStatus, Illegal> {
        self.each(|member| member.stop());
        Ok(self.status())
    }

    /// Restarts every member at once.
    ///
    /// Returns the status afterwards, or `Illegal` while a member is still starting.
    pub fn restart(&self) -> Result<ServiceStatus, Illegal> {
        let results = self.each(|member| member.restart());
        for result in results {
            result?;
        }
        Ok(self.status())
    }

    /// Waits while another thread stops the group.
    ///
    /// * `timeout` - the longest wait for each member.
    ///
    /// Returns the status afterwards.
    pub fn wait_while_stopping(&self, timeout: Duration) -> ServiceStatus {
        self.each(|member| member.wait_while_stopping(timeout));
        self.status()
    }

    /// Takes over the first member's process left from an earlier PenDevo session.
    ///
    /// * `pid` - its PID.
    ///
    /// Returns the member's status, or why it could not be taken over.
    pub fn adopt(&self, pid: u32) -> io::Result<ServiceStatus> {
        self.adopt_member(0, pid)
    }

    /// Takes over one member's process left from an earlier PenDevo session (Re-attach).
    ///
    /// * `index` - the member, in port order.
    /// * `pid` - its PID.
    ///
    /// Returns the member's status, or why it could not be taken over.
    pub fn adopt_member(&self, index: usize, pid: u32) -> io::Result<ServiceStatus> {
        let Some(member) = self.members.get(index) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no member {index}"),
            ));
        };
        member.adopt(pid)
    }

    /// Runs a command on every member at once, each on its own thread, and returns the
    /// results in member order. A group of one runs it on the calling thread.
    ///
    /// * `command` - what to do with one member.
    fn each<T: Send>(&self, command: impl Fn(&Arc<Service>) -> T + Sync) -> Vec<T> {
        each_of(&self.members, &command)
    }
}

/// Runs a command on several services at once, each on its own thread, and returns the
/// results in order. A single service runs it on the calling thread.
///
/// * `members` - the services.
/// * `command` - what to do with one service.
fn each_of<T: Send>(
    members: &[Arc<Service>],
    command: &(dyn Fn(&Arc<Service>) -> T + Sync),
) -> Vec<T> {
    if members.len() <= 1 {
        return members.iter().map(command).collect();
    }
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for member in members {
            handles.push(scope.spawn(move || command(member)));
        }
        let mut results = Vec::new();
        for handle in handles {
            match handle.join() {
                Ok(result) => results.push(result),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        results
    })
}

/// Combines the statuses of a group's members into one (see [`ServiceGroup::status`]).
///
/// * `statuses` - the members' statuses, at least one.
///
/// Returns the group's status.
fn combine(statuses: &[ServiceStatus]) -> ServiceStatus {
    let first = &statuses[0];
    if statuses.len() == 1 {
        return first.clone();
    }
    let generation = statuses.iter().map(|status| status.generation).sum();
    let kinds: Vec<StateKind> = statuses.iter().map(|status| status.state.kind()).collect();
    let state = if let Some(crashed) = statuses
        .iter()
        .find(|status| status.state.kind() == StateKind::Crashed)
    {
        crashed.state.clone()
    } else if let Some(stopping) = statuses
        .iter()
        .find(|status| status.state.kind() == StateKind::Stopping)
    {
        stopping.state.clone()
    } else if kinds.iter().all(|kind| *kind == StateKind::Running) {
        ServiceState::Running
    } else if kinds.iter().all(|kind| *kind == StateKind::Stopped) {
        ServiceState::Stopped
    } else {
        ServiceState::Starting
    };
    ServiceStatus {
        state,
        generation,
        pid: first.pid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::state::CrashReason;

    fn status(state: ServiceState, generation: u64, pid: Option<u32>) -> ServiceStatus {
        ServiceStatus {
            state,
            generation,
            pid,
        }
    }

    fn crashed(will_restart: bool) -> ServiceState {
        ServiceState::Crashed {
            reason: CrashReason::UnexpectedExit,
            exit_code: Some(1),
            log_tail: Vec::new(),
            will_restart,
        }
    }

    #[test]
    fn a_group_of_one_reports_its_member() {
        let only = status(ServiceState::Stopping { then_start: true }, 3, Some(7));
        assert_eq!(combine(std::slice::from_ref(&only)), only);
    }

    #[test]
    fn the_worst_member_state_wins() {
        let running = |pid| status(ServiceState::Running, 1, Some(pid));
        let all_running = combine(&[running(10), running(11), running(12)]);
        assert_eq!(all_running.state, ServiceState::Running);
        assert_eq!(all_running.pid, Some(10));
        assert_eq!(all_running.generation, 3);

        let one_crashed = combine(&[
            running(10),
            status(crashed(true), 1, Some(11)),
            status(ServiceState::Starting, 2, Some(12)),
        ]);
        assert_eq!(one_crashed.state, crashed(true));
        assert_eq!(one_crashed.generation, 4);

        let restarting = combine(&[running(10), status(ServiceState::Starting, 2, None)]);
        assert_eq!(restarting.state, ServiceState::Starting);

        let stopping = combine(&[
            status(ServiceState::Stopping { then_start: false }, 1, Some(10)),
            status(ServiceState::Stopped, 1, None),
        ]);
        assert_eq!(stopping.state.kind(), StateKind::Stopping);

        let stopped = combine(&[
            status(ServiceState::Stopped, 1, None),
            status(ServiceState::Stopped, 1, None),
        ]);
        assert_eq!(stopped.state, ServiceState::Stopped);

        let part_up = combine(&[running(10), status(ServiceState::Stopped, 1, None)]);
        assert_eq!(part_up.state, ServiceState::Starting);
    }
}
