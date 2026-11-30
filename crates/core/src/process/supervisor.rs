//! Runs services: one lock, one Job Object and one exit watcher per service (spec:
//! "Architecture principles", "Service state machine and concurrency rules", "Stop, restart
//! and auto-restart").
//!
//! Every command and every watcher report goes through the service's own `Mutex`. Only the
//! short spawn step runs under it; waiting for a port, for an exit or for ports to be released
//! runs outside, while the state (Starting, Stopping) keeps conflicting commands out.
//!
//! The commands block until the work they started is done (the service is Running, Stopped or
//! Crashed), so the caller runs them on a worker thread, never on the UI thread.

use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::platform::windows::{self, ChildProcess, CommandLine, Job, SpawnRequest, Window};
use crate::ports::{self, Port};
use crate::power::Clock;
use crate::process::state::{
    Action, CrashReason, Event, Illegal, ServiceMachine, ServiceState, StateKind, Transition,
};
use crate::sync::lock;

/// How many log lines are attached to a crash.
const CRASH_LOG_LINES: usize = 20;
/// How much of the end of a log file is read to find those lines.
const CRASH_LOG_BYTES: u64 = 64 * 1024;
/// How long to wait for a killed process tree to exit.
const EXIT_WAIT: Duration = Duration::from_secs(10);
/// How long to wait for a stopped service's ports to be free again.
const PORT_RELEASE_WAIT: Duration = Duration::from_secs(5);
/// Pause between two checks of the ready port.
const READY_POLL_INTERVAL: Duration = Duration::from_millis(100);
/// How long one connection attempt to the ready port may take.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
/// Exit code given to processes killed through their job.
const KILLED_EXIT_CODE: u32 = 1;
/// How long a graceful stop command itself may run.
const GRACEFUL_COMMAND_WAIT: Duration = Duration::from_secs(30);

/// Everything needed to run one service.
#[derive(Debug, Clone)]
pub struct ServiceSpec {
    /// Shown in messages, for example "php-cgi 8.4 (shop-api)".
    pub name: String,
    pub program: PathBuf,
    pub command_line: CommandLine,
    pub working_dir: PathBuf,
    /// The complete environment of the process.
    pub environment: Vec<(OsString, OsString)>,
    /// stdout and stderr are appended to this file.
    pub log_file: PathBuf,
    /// Every port the service listens on. Each must be free before a start, and a stop waits
    /// until all of them are free again.
    pub ports: Vec<Port>,
    /// The port that must accept a connection before the service counts as Running. `None`
    /// for services without a port (a queue worker): they are Running once started.
    pub ready_port: Option<Port>,
    /// How long the ready port may take to answer (php-cgi about 10 s, MySQL 40 s, Node 60 s).
    pub start_timeout: Duration,
    /// Whether the service restarts by itself after a crash (only php-cgi).
    pub auto_restart: bool,
    /// How to ask the service to stop before its job is terminated (MySQL: `mysqladmin
    /// shutdown`). `None` terminates the job straight away.
    pub graceful_stop: Option<GracefulStop>,
}

/// A command that asks a service to shut down cleanly (spec: "Graceful first, then kill").
#[derive(Debug, Clone)]
pub struct GracefulStop {
    pub program: PathBuf,
    pub command_line: CommandLine,
    /// The complete environment of the command.
    pub environment: Vec<(OsString, OsString)>,
    /// How long the service may take to exit after the command succeeded. The job is
    /// terminated when this passes, or at once when the command fails.
    pub wait: Duration,
}

/// What the UI shows for one service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceStatus {
    pub state: ServiceState,
    pub generation: u64,
    /// The PID of the current (or, after a crash, the last) process.
    pub pid: Option<u32>,
}

/// One started process with the job that holds its whole tree.
#[derive(Debug)]
struct LiveProcess {
    generation: u64,
    job: Job,
    child: ChildProcess,
}

impl LiveProcess {
    /// Kills the whole process tree. Errors are ignored: the only one possible is a job that
    /// is already empty or closed, and the waits that follow check the result.
    fn kill(&self) {
        let _ = self.job.terminate(KILLED_EXIT_CODE);
    }
}

/// The part of a service that its lock protects.
#[derive(Debug)]
struct Inner {
    machine: ServiceMachine,
    /// The newest process. Kept after a crash so its leftovers can be cleaned up before the
    /// next start.
    process: Option<Arc<LiveProcess>>,
}

/// Slow work that a transition asks for, done outside the lock.
#[derive(Debug)]
enum Work {
    /// Clean up an old process tree, then spawn the given generation.
    CleanUpThenSpawn {
        generation: u64,
        leftover: Arc<LiveProcess>,
    },
    /// Wait until the ready port answers or the start timeout passes.
    WaitUntilReady { generation: u64 },
    /// Ask the process to stop when it has a graceful stop command, then kill it, wait for
    /// the exit and the ports, and report it.
    FinishStop {
        generation: u64,
        process: Option<Arc<LiveProcess>>,
    },
    /// Report that the automatic restart after a crash may begin.
    AutoRestart { generation: u64 },
}

/// One supervised service.
pub struct Service {
    spec: ServiceSpec,
    clock: Arc<dyn Clock>,
    inner: Mutex<Inner>,
}

impl Service {
    /// Creates a stopped service.
    ///
    /// * `spec` - what to run.
    /// * `clock` - the clock used for start timeouts and the retry budget.
    ///
    /// Returns the service, shared so its exit watchers can report to it.
    pub fn new(spec: ServiceSpec, clock: Arc<dyn Clock>) -> Arc<Service> {
        let machine = ServiceMachine::new(spec.auto_restart);
        Arc::new(Service {
            spec,
            clock,
            inner: Mutex::new(Inner {
                machine,
                process: None,
            }),
        })
    }

    /// Returns what the service runs.
    pub fn spec(&self) -> &ServiceSpec {
        &self.spec
    }

    /// Returns how many processes the current process tree holds (the main process, its
    /// workers, their children and the `conhost.exe` of each console program), or `None`
    /// when no process runs.
    pub fn process_count(&self) -> Option<u32> {
        let inner = lock(&self.inner);
        let process = inner.process.as_ref()?;
        if let Ok(Some(_)) = process.child.wait(Some(Duration::ZERO)) {
            return None;
        }
        process.job.active_process_count().ok()
    }

    /// Returns the current state, generation and PID.
    pub fn status(&self) -> ServiceStatus {
        let inner = lock(&self.inner);
        let mut pid = None;
        if let Some(process) = &inner.process {
            pid = Some(process.child.pid());
        }
        ServiceStatus {
            state: inner.machine.state().clone(),
            generation: inner.machine.generation(),
            pid,
        }
    }

    /// Starts the service and waits until it is Running or Crashed. Starting a service that
    /// is already Starting or Running does nothing.
    ///
    /// Returns the status afterwards, or `Illegal` when the service is being stopped.
    pub fn start(self: &Arc<Self>) -> Result<ServiceStatus, Illegal> {
        self.command(Event::Start)
    }

    /// Stops the service and waits until its process has exited and its ports are free.
    ///
    /// Returns the status afterwards. Stopping never conflicts, so it never fails.
    pub fn stop(self: &Arc<Self>) -> Result<ServiceStatus, Illegal> {
        self.command(Event::Stop)
    }

    /// Stops the service and starts it again; no other command can run in between.
    ///
    /// Returns the status afterwards, or `Illegal` while the service is still Starting.
    pub fn restart(self: &Arc<Self>) -> Result<ServiceStatus, Illegal> {
        self.command(Event::Restart)
    }

    /// Applies a user command and does the work it starts.
    fn command(self: &Arc<Self>, event: Event) -> Result<ServiceStatus, Illegal> {
        let work = {
            let mut inner = lock(&self.inner);
            let transition = inner.machine.apply(event, self.clock.now())?;
            self.carry_out(&mut inner, &transition)
        };
        self.run(work);
        Ok(self.status())
    }

    /// Applies a report from the supervisor itself. The caller holds the lock.
    fn report(self: &Arc<Self>, inner: &mut Inner, event: Event) -> Option<Work> {
        match inner.machine.apply(event, self.clock.now()) {
            Ok(transition) => self.carry_out(inner, &transition),
            // Only user commands can be rejected; a stale report is a no-op, not an error.
            Err(_) => None,
        }
    }

    /// Does the quick part of a transition under the lock and returns the slow part.
    fn carry_out(self: &Arc<Self>, inner: &mut Inner, transition: &Transition) -> Option<Work> {
        let crashed_now =
            transition.to == StateKind::Crashed && transition.from != StateKind::Crashed;
        if crashed_now {
            // The main process may be gone while its children still hold ports or files.
            if let Some(process) = &inner.process {
                process.kill();
            }
        }
        match transition.action {
            Action::None => None,
            Action::Spawn { generation } => match inner.process.take() {
                Some(leftover) => Some(Work::CleanUpThenSpawn {
                    generation,
                    leftover,
                }),
                None => self.spawn_locked(inner, generation),
            },
            Action::Stop { generation } => {
                let process = inner.process.take();
                // With a graceful stop the kill comes later, outside the lock.
                if self.spec.graceful_stop.is_none()
                    && let Some(process) = &process
                {
                    process.kill();
                }
                Some(Work::FinishStop {
                    generation,
                    process,
                })
            }
            Action::AutoRestart { generation } => Some(Work::AutoRestart { generation }),
        }
    }

    /// Does slow work outside the lock until no more follows.
    fn run(self: &Arc<Self>, first: Option<Work>) {
        let mut next = first;
        while let Some(work) = next {
            next = match work {
                Work::CleanUpThenSpawn {
                    generation,
                    leftover,
                } => {
                    self.release(Some(&leftover));
                    let mut inner = lock(&self.inner);
                    // A Stop may have arrived while the old tree was being cleaned up.
                    let still_wanted = inner.machine.state() == &ServiceState::Starting
                        && inner.machine.generation() == generation;
                    if still_wanted {
                        self.spawn_locked(&mut inner, generation)
                    } else {
                        None
                    }
                }
                Work::WaitUntilReady { generation } => self.wait_until_ready(generation),
                Work::FinishStop {
                    generation,
                    process,
                } => {
                    if let Some(process) = process.as_deref() {
                        self.stop_gracefully(process);
                    }
                    self.release(process.as_deref());
                    let mut inner = lock(&self.inner);
                    // For a restart this spawns the new process under the same lock.
                    self.report(&mut inner, Event::StopFinished { generation })
                }
                Work::AutoRestart { generation } => {
                    let mut inner = lock(&self.inner);
                    self.report(&mut inner, Event::AutoRestart { generation })
                }
            };
        }
    }

    /// Runs the graceful stop command, if the service has one, and waits for the process to
    /// exit. Does nothing for a process that has already exited.
    fn stop_gracefully(&self, process: &LiveProcess) {
        let Some(graceful) = &self.spec.graceful_stop else {
            return;
        };
        if let Ok(Some(_)) = process.child.wait(Some(Duration::ZERO)) {
            return;
        }
        let Ok(job) = Job::new() else {
            return;
        };
        let request = SpawnRequest {
            program: graceful.program.clone(),
            command_line: graceful.command_line.clone(),
            working_dir: self.spec.working_dir.clone(),
            environment: graceful.environment.clone(),
            output_log: Some(self.spec.log_file.clone()),
            job: &job,
            window: Window::Hidden,
        };
        let Ok(command) = windows::spawn(&request) else {
            return;
        };
        let succeeded = matches!(command.wait(Some(GRACEFUL_COMMAND_WAIT)), Ok(Some(0)));
        if succeeded {
            let _ = process.child.wait(Some(graceful.wait));
        }
    }

    /// Kills a process tree, waits for it to exit and for the service's ports to be free.
    ///
    /// * `process` - the tree to clean up, or `None` to only wait for the ports.
    fn release(&self, process: Option<&LiveProcess>) {
        if let Some(process) = process {
            process.kill();
            let _ = process.child.wait(Some(EXIT_WAIT));
            let _ = process.job.wait_until_empty(EXIT_WAIT);
        }
        // A port that stays busy is reported by the next start ("port N is in use").
        let _ = ports::wait_until_free(&self.spec.ports, PORT_RELEASE_WAIT);
    }

    /// Checks the ports and spawns the process. The caller holds the lock.
    ///
    /// * `generation` - the generation the new process belongs to.
    ///
    /// Returns the work that follows (waiting for the ready port), if any.
    fn spawn_locked(self: &Arc<Self>, inner: &mut Inner, generation: u64) -> Option<Work> {
        for port in &self.spec.ports {
            if !ports::is_free(*port) {
                let reason = CrashReason::PortBusy { port: *port };
                return self.report(inner, Event::SpawnFailed { generation, reason });
            }
        }
        let process = match self.spawn_process(generation) {
            Ok(process) => Arc::new(process),
            Err(error) => {
                let message = format!("Cannot start {}: {error}", self.spec.program.display());
                let reason = CrashReason::SpawnFailed { message };
                return self.report(inner, Event::SpawnFailed { generation, reason });
            }
        };
        inner.process = Some(Arc::clone(&process));
        self.watch(process);
        match self.spec.ready_port {
            Some(_) => Some(Work::WaitUntilReady { generation }),
            None => self.report(inner, Event::Ready { generation }),
        }
    }

    /// Creates the job and starts the program inside it.
    fn spawn_process(&self, generation: u64) -> io::Result<LiveProcess> {
        if let Some(folder) = self.spec.log_file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let job = Job::new()?;
        let request = SpawnRequest {
            program: self.spec.program.clone(),
            command_line: self.spec.command_line.clone(),
            working_dir: self.spec.working_dir.clone(),
            environment: self.spec.environment.clone(),
            output_log: Some(self.spec.log_file.clone()),
            job: &job,
            window: Window::Hidden,
        };
        let child = windows::spawn(&request)?;
        drop(request);
        Ok(LiveProcess {
            generation,
            job,
            child,
        })
    }

    /// Starts the exit watcher: one thread that blocks on the process handle and reports the
    /// exit as soon as it happens.
    fn watch(self: &Arc<Self>, process: Arc<LiveProcess>) {
        let service = Arc::clone(self);
        std::thread::spawn(move || service.on_exit(&process));
    }

    /// Runs on the watcher thread when the process has exited.
    fn on_exit(self: &Arc<Self>, process: &LiveProcess) {
        // A failed wait leaves the exit code unknown; the exit itself is still reported.
        let exit_code = process.child.wait(None).unwrap_or_default();
        let log_tail = read_log_tail(&self.spec.log_file, CRASH_LOG_LINES);
        let work = {
            let mut inner = lock(&self.inner);
            let event = Event::Exited {
                generation: process.generation,
                exit_code,
                log_tail,
            };
            self.report(&mut inner, event)
        };
        // An automatic restart runs on this thread; the new process gets its own watcher.
        self.run(work);
    }

    /// Waits until the ready port answers, the start times out, or the service leaves
    /// Starting (it crashed or was stopped).
    ///
    /// The timeout is measured on the service's clock, which stands still while the PC
    /// sleeps; after a resume the start gets its full timeout again.
    fn wait_until_ready(self: &Arc<Self>, generation: u64) -> Option<Work> {
        let port = self.spec.ready_port?;
        let mut started = self.clock.now();
        let mut resumes = self.clock.resume_count();
        loop {
            if !self.is_starting(generation) {
                return None;
            }
            if ports::accepts_connections(port, CONNECT_TIMEOUT) {
                let mut inner = lock(&self.inner);
                return self.report(&mut inner, Event::Ready { generation });
            }
            let resume_count = self.clock.resume_count();
            if resume_count != resumes {
                resumes = resume_count;
                started = self.clock.now();
            }
            if self.clock.now().saturating_sub(started) >= self.spec.start_timeout {
                let mut inner = lock(&self.inner);
                return self.report(&mut inner, Event::StartTimedOut { generation, port });
            }
            std::thread::sleep(READY_POLL_INTERVAL);
        }
    }

    /// Returns whether the service is still Starting the given generation.
    fn is_starting(&self, generation: u64) -> bool {
        let inner = lock(&self.inner);
        inner.machine.state() == &ServiceState::Starting && inner.machine.generation() == generation
    }
}

/// Reads the last lines of a log file. A missing or unreadable file gives no lines.
///
/// * `path` - the log file.
/// * `count` - how many lines to return at most.
///
/// Returns the lines, oldest first.
fn read_log_tail(path: &Path, count: usize) -> Vec<String> {
    let mut bytes = Vec::new();
    let mut started_mid_file = false;
    if let Ok(mut file) = std::fs::File::open(path) {
        let length = match file.metadata() {
            Ok(metadata) => metadata.len(),
            Err(_) => 0,
        };
        let start = length.saturating_sub(CRASH_LOG_BYTES);
        started_mid_file = start > 0;
        if file.seek(SeekFrom::Start(start)).is_err() {
            return Vec::new();
        }
        if file.read_to_end(&mut bytes).is_err() {
            return Vec::new();
        }
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        lines.push(line.trim_end_matches('\r').to_owned());
    }
    // The first line is cut in half when reading started in the middle of the file.
    if started_mid_file && !lines.is_empty() {
        lines.remove(0);
    }
    let skip = lines.len().saturating_sub(count);
    lines.split_off(skip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_tail_keeps_the_last_lines() {
        let folder = std::env::temp_dir().join(format!("pendevo-log-tail-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("service.log");
        let mut text = String::new();
        for number in 1..=30 {
            text.push_str(&format!("line {number}\r\n"));
        }
        std::fs::write(&path, text).unwrap();
        let tail = read_log_tail(&path, 3);
        assert_eq!(tail, vec!["line 28", "line 29", "line 30"]);
        assert!(read_log_tail(&folder.join("missing.log"), 3).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
