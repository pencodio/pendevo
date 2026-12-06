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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::platform::windows::{self, ChildProcess, CommandLine, Job, SpawnRequest, Window};
use crate::ports::{self, Port};
use crate::power::Clock;
use crate::process::state::{
    AUTO_RESTART_LIMIT, Action, CrashReason, Event, Illegal, ServiceMachine, ServiceState,
    StateKind, Transition,
};
use crate::runtime::external::tree_to_stop;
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
/// How often the exit file of a terminal window is read.
const EXIT_FILE_POLL: Duration = Duration::from_millis(500);
/// Exit code given to processes killed through their job.
const KILLED_EXIT_CODE: u32 = 1;
/// How long a graceful stop command itself may run.
const GRACEFUL_COMMAND_WAIT: Duration = Duration::from_secs(30);
/// Pause between two tries of a graceful stop command during a patient stop.
const GRACEFUL_RETRY_PAUSE: Duration = Duration::from_millis(500);

/// Everything needed to run one service.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// When set, a port that another program holds on [::1] only does not block a start or a
    /// stop: the service listens on 127.0.0.1 alone then (the Web proxy).
    pub ipv6_optional: bool,
    /// The port that must accept a connection before the service counts as Running. `None`
    /// for services without a port (a queue worker): they are Running once started.
    pub ready_port: Option<Port>,
    /// How long the ready port may take to answer (php-cgi about 10 s, a database 20 minutes,
    /// Node 120 s by default).
    pub start_timeout: Duration,
    /// A server that may take long to start, such as a database that recovers after a crash
    /// or loads a big buffer pool (roadmap 36.10). While its process is alive it stays
    /// Starting for the whole `start_timeout`; when that runs out it is stopped (Stopped, not
    /// Crashed) and [`Service::start_timed_out`] says so. A process that ends is Crashed as
    /// usual.
    pub slow_start: bool,
    /// Whether the service restarts by itself after a crash (only php-cgi).
    pub auto_restart: bool,
    /// How to ask the service to stop before its job is terminated (MySQL: `mysqladmin
    /// shutdown`). `None` terminates the job straight away.
    pub graceful_stop: Option<GracefulStop>,
    /// Set when the process runs in its own console window (Behaviour → Terminal window).
    pub terminal: Option<TerminalRun>,
}

/// How a process runs in its own console window (spec: "Run in a terminal window"). The
/// program is the shell; the log file is not written, the output goes to the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalRun {
    /// The file the shell writes the command's exit code to when the command ends.
    pub exit_file: PathBuf,
    /// The shell stays open after the command ends ("Keep the window open").
    pub keep_open: bool,
    /// The window title, "PenDevo · <project> · <process>".
    pub title: String,
    /// The shell's name, "pwsh 7", "PowerShell 5.1" or "cmd".
    pub shell: String,
}

/// A command that asks a service to shut down cleanly (spec: "Graceful first, then kill").
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// The generation of a slow start that ran out of time and was stopped.
    timed_out: Option<u64>,
}

/// Writes a state change to PenDevo's log with the service, its PID and, for a crash, the
/// reason.
///
/// * `name` - the service, such as "php-cgi 8.4 (shop-api)".
/// * `inner` - the service's state after the transition.
/// * `transition` - what changed.
fn log_transition(name: &str, inner: &Inner, transition: &Transition) {
    if transition.from == transition.to {
        return;
    }
    let pid = match &inner.process {
        Some(process) => process.child.pid().to_string(),
        None => "-".to_owned(),
    };
    let (from, to) = (transition.from, transition.to);
    match inner.machine.state() {
        ServiceState::Crashed { reason, .. } => {
            tracing::error!("{name}: {from:?} -> {to:?}, pid {pid}, error: {reason}");
        }
        _ => tracing::info!("{name}: {from:?} -> {to:?}, pid {pid}"),
    }
}

/// Slow work that a transition asks for, done outside the lock.
#[derive(Debug)]
enum Work {
    /// Clean up an old process tree, if any, then spawn the given generation. A php-cgi
    /// worker first waits for its group's start gate.
    CleanUpThenSpawn {
        generation: u64,
        leftover: Option<Arc<LiveProcess>>,
    },
    /// Wait until the ready port answers or the start timeout passes.
    WaitUntilReady { generation: u64 },
    /// Ask the process to stop when it has a graceful stop command, then kill it, wait for
    /// the exit and the ports, and report it.
    FinishStop {
        generation: u64,
        process: Option<Arc<LiveProcess>>,
        /// Retry a failing graceful stop command until it works or its wait has passed.
        patient: bool,
    },
    /// Report that the automatic restart after a crash may begin.
    AutoRestart { generation: u64 },
}

/// One supervised service.
pub struct Service {
    spec: ServiceSpec,
    clock: Arc<dyn Clock>,
    inner: Mutex<Inner>,
    /// The next Stopped -> Starting is not logged: the log already says "Initializing ->
    /// Starting" for it (see [`Service::start_after_initializing`]).
    quiet_start: AtomicBool,
    /// Set for one php-cgi of several (PHP 5.6 and 7.0), such as "php-cgi :9102": an exit
    /// while it runs is noted in its log, and a clean exit starts it again at once.
    worker_label: Option<String>,
    /// Shared by the php-cgi workers of one project: one of them starts at a time, as PHP
    /// 5.6 php-cgi processes that start at the same moment can crash (access violation)
    /// while they set up the OPcache memory they share.
    start_gate: Option<Arc<Mutex<()>>>,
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
                timed_out: None,
            }),
            quiet_start: AtomicBool::new(false),
            worker_label: None,
            start_gate: None,
        })
    }

    /// Creates a stopped php-cgi worker: one of several php-cgi processes that serve a
    /// project together (PHP 5.6 and 7.0, whose php-cgi ignores `PHP_FCGI_CHILDREN` on
    /// Windows). A worker that exits with code 0 while it runs (after
    /// `PHP_FCGI_MAX_REQUESTS`) starts again at once, outside the restart limit; a crash
    /// follows the usual rules. Each exit is noted in the shared log.
    ///
    /// * `spec` - what to run, with the worker's own port.
    /// * `label` - names the worker in the notes, such as "php-cgi :9102".
    /// * `start_gate` - shared by the project's workers, so one starts at a time.
    /// * `clock` - the clock used for start timeouts and the retry budget.
    ///
    /// Returns the service, shared so its exit watchers can report to it.
    pub fn new_worker(
        spec: ServiceSpec,
        label: String,
        start_gate: Arc<Mutex<()>>,
        clock: Arc<dyn Clock>,
    ) -> Arc<Service> {
        let machine = ServiceMachine::new(spec.auto_restart).restarting_after_clean_exit();
        Arc::new(Service {
            spec,
            clock,
            inner: Mutex::new(Inner {
                machine,
                process: None,
                timed_out: None,
            }),
            quiet_start: AtomicBool::new(false),
            worker_label: Some(label),
            start_gate: Some(start_gate),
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

    /// Returns whether the newest start of a slow-starting service ran out of time and was
    /// stopped by PenDevo (see [`ServiceSpec::slow_start`]).
    pub fn start_timed_out(&self) -> bool {
        let inner = lock(&self.inner);
        inner.timed_out == Some(inner.machine.generation())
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

    /// Starts the service right after its data folder was made, like [`Service::start`]. The
    /// log already has "Initializing -> Starting" for this start, so the Stopped -> Starting
    /// line is left out.
    ///
    /// Returns the status afterwards, or `Illegal` when the service is being stopped.
    pub fn start_after_initializing(self: &Arc<Self>) -> Result<ServiceStatus, Illegal> {
        self.quiet_start.store(true, Ordering::SeqCst);
        let result = self.command(Event::Start);
        self.quiet_start.store(false, Ordering::SeqCst);
        result
    }

    /// Stops the service and waits until its process has exited and its ports are free.
    ///
    /// Returns the status afterwards. Stopping never conflicts, so it never fails.
    pub fn stop(self: &Arc<Self>) -> Result<ServiceStatus, Illegal> {
        self.command(Event::Stop)
    }

    /// Waits while another thread stops the service, so the caller returns only once the
    /// process has exited (a [`Service::stop`] during a stop returns at once).
    ///
    /// * `timeout` - the longest wait.
    ///
    /// Returns the status afterwards.
    pub fn wait_while_stopping(&self, timeout: Duration) -> ServiceStatus {
        let started = std::time::Instant::now();
        loop {
            let status = self.status();
            if status.state.kind() != StateKind::Stopping || started.elapsed() >= timeout {
                return status;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Stops a service that may still be starting, as the app's exit does: a graceful stop
    /// command that fails (the server does not take connections yet) is tried again until
    /// it works or the graceful wait has passed, and only then is the job terminated. A
    /// service without a graceful stop is terminated at once, as with [`Service::stop`].
    ///
    /// Returns the status afterwards. Stopping never conflicts, so it never fails.
    pub fn stop_patiently(self: &Arc<Self>) -> Result<ServiceStatus, Illegal> {
        let work = {
            let mut inner = lock(&self.inner);
            let transition = inner.machine.apply(Event::Stop, self.clock.now())?;
            self.carry_out(&mut inner, &transition)
        };
        let work = match work {
            Some(Work::FinishStop {
                generation,
                process,
                ..
            }) => Some(Work::FinishStop {
                generation,
                process,
                patient: true,
            }),
            other => other,
        };
        self.run(work);
        Ok(self.status())
    }

    /// Stops the service and starts it again; no other command can run in between.
    ///
    /// Returns the status afterwards, or `Illegal` while the service is still Starting.
    pub fn restart(self: &Arc<Self>) -> Result<ServiceStatus, Illegal> {
        self.command(Event::Restart)
    }

    /// Takes over a running process left from an earlier PenDevo session (Re-attach): the
    /// process and its children move into a new job, and the service watches its exit as if
    /// it had started it. Logs keep working because the process writes to its log file.
    ///
    /// * `pid` - the main process; the caller has checked it is the one that was recorded.
    ///
    /// Returns the status afterwards (Running), or an error when the process has ended, cannot
    /// be added to a job, or the service is not stopped.
    pub fn adopt(self: &Arc<Self>, pid: u32) -> io::Result<ServiceStatus> {
        let Some(child) = windows::open_process(pid)? else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("process {pid} has ended"),
            ));
        };
        let job = Job::new()?;
        // The main process first: children it starts from now on join the job by themselves.
        job.add_process(pid)?;
        let processes = windows::process_list().unwrap_or_default();
        for descendant in tree_to_stop(pid, &processes) {
            if descendant != pid {
                // A child that ended in the meantime needs no job.
                let _ = job.add_process(descendant);
            }
        }
        let mut inner = lock(&self.inner);
        let transition = inner
            .machine
            .apply(Event::Adopt, self.clock.now())
            .map_err(|illegal| io::Error::other(illegal.to_string()))?;
        log_transition(&self.spec.name, &inner, &transition);
        let process = Arc::new(LiveProcess {
            generation: inner.machine.generation(),
            job,
            child,
        });
        inner.process = Some(Arc::clone(&process));
        drop(inner);
        self.watch(process);
        Ok(self.status())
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
        let logged_already = transition.from == StateKind::Stopped
            && transition.to == StateKind::Starting
            && self.quiet_start.swap(false, Ordering::SeqCst);
        if !logged_already {
            log_transition(&self.spec.name, inner, transition);
        }
        let crashed_now =
            transition.to == StateKind::Crashed && transition.from != StateKind::Crashed;
        let keeps_window = matches!(&self.spec.terminal, Some(terminal) if terminal.keep_open);
        // A window kept open on its error is closed by Stop, like a running one.
        let stopped_after_crash =
            transition.from == StateKind::Crashed && transition.to == StateKind::Stopped;
        if keeps_window
            && stopped_after_crash
            && let Some(process) = inner.process.take()
        {
            process.kill();
        }
        // A window kept open shows the error, so it is not closed on a crash.
        if crashed_now && !keeps_window {
            // The main process may be gone while its children still hold ports or files.
            if let Some(process) = &inner.process {
                process.kill();
            }
        }
        match transition.action {
            Action::None => None,
            Action::Spawn { generation } => match inner.process.take() {
                None if self.start_gate.is_none() => self.spawn_locked(inner, generation),
                leftover => Some(Work::CleanUpThenSpawn {
                    generation,
                    leftover,
                }),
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
                    patient: false,
                })
            }
            Action::AutoRestart { generation } => Some(Work::AutoRestart { generation }),
        }
    }

    /// Does slow work outside the lock until no more follows.
    fn run(self: &Arc<Self>, first: Option<Work>) {
        let mut next = first;
        // Held from a worker's spawn until its port answers or the start has failed.
        let mut gate = None;
        while let Some(work) = next {
            next = match work {
                Work::CleanUpThenSpawn {
                    generation,
                    leftover,
                } => {
                    if gate.is_none()
                        && let Some(start_gate) = &self.start_gate
                    {
                        gate = Some(lock(start_gate));
                    }
                    if let Some(leftover) = &leftover {
                        self.release(Some(leftover));
                    }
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
                Work::WaitUntilReady { generation } => {
                    let after = self.wait_until_ready(generation);
                    gate = None;
                    after
                }
                Work::FinishStop {
                    generation,
                    process,
                    patient,
                } => {
                    if let Some(process) = process.as_deref() {
                        self.stop_gracefully(process, patient);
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
    ///
    /// * `process` - the process to stop.
    /// * `patient` - when set, a failing command is run again until it works, the process
    ///   has exited or the graceful wait has passed; otherwise a failing command ends the
    ///   graceful stop at once.
    fn stop_gracefully(&self, process: &LiveProcess, patient: bool) {
        let Some(graceful) = &self.spec.graceful_stop else {
            return;
        };
        let deadline = std::time::Instant::now() + graceful.wait;
        loop {
            if let Ok(Some(_)) = process.child.wait(Some(Duration::ZERO)) {
                return;
            }
            if self.run_graceful_command(graceful) {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                let wait = if patient { left } else { graceful.wait };
                let _ = process.child.wait(Some(wait));
                return;
            }
            if !patient || std::time::Instant::now() >= deadline {
                return;
            }
            // The process may still be starting; the command is tried again shortly, and
            // the wait also ends early when the process exits by itself.
            let _ = process.child.wait(Some(GRACEFUL_RETRY_PAUSE));
        }
    }

    /// Runs the graceful stop command once.
    ///
    /// * `graceful` - the command.
    ///
    /// Returns whether it ran and ended with exit code 0.
    fn run_graceful_command(&self, graceful: &GracefulStop) -> bool {
        let Ok(job) = Job::new() else {
            return false;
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
            return false;
        };
        matches!(command.wait(Some(GRACEFUL_COMMAND_WAIT)), Ok(Some(0)))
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
        if self.spec.ipv6_optional {
            let _ = ports::wait_until_free_on_ipv4(&self.spec.ports, PORT_RELEASE_WAIT);
        } else {
            let _ = ports::wait_until_free(&self.spec.ports, PORT_RELEASE_WAIT);
        }
    }

    /// Checks the ports and spawns the process. The caller holds the lock.
    ///
    /// * `generation` - the generation the new process belongs to.
    ///
    /// Returns the work that follows (waiting for the ready port), if any.
    fn spawn_locked(self: &Arc<Self>, inner: &mut Inner, generation: u64) -> Option<Work> {
        for port in &self.spec.ports {
            let free = if self.spec.ipv6_optional {
                ports::is_free_on_ipv4(*port)
            } else {
                ports::is_free(*port)
            };
            if !free {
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
        if matches!(&self.spec.terminal, Some(terminal) if terminal.keep_open) {
            self.watch_exit_file(generation);
        }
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
        let (output_log, window) = match &self.spec.terminal {
            Some(terminal) => {
                // An exit file of an earlier run must not be read as this run's.
                match std::fs::remove_file(&terminal.exit_file) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                (None, Window::NewConsole)
            }
            None => (Some(self.spec.log_file.clone()), Window::Hidden),
        };
        let request = SpawnRequest {
            program: self.spec.program.clone(),
            command_line: self.spec.command_line.clone(),
            working_dir: self.spec.working_dir.clone(),
            environment: self.spec.environment.clone(),
            output_log,
            job: &job,
            window,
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
        if let Some(terminal) = &self.spec.terminal {
            self.on_window_closed(process, &terminal.exit_file);
            return;
        }
        let log_tail = read_log_tail(&self.spec.log_file, CRASH_LOG_LINES);
        let mut note = None;
        let work = {
            let mut inner = lock(&self.inner);
            let was_up = inner.machine.generation() == process.generation
                && matches!(
                    inner.machine.state().kind(),
                    StateKind::Starting | StateKind::Running
                );
            let event = Event::Exited {
                generation: process.generation,
                exit_code,
                log_tail,
            };
            let work = self.report(&mut inner, event);
            if was_up && let Some(label) = &self.worker_label {
                note = Some(worker_exit_note(label, exit_code, inner.machine.state()));
            }
            work
        };
        if let Some(note) = note {
            append_note(&self.spec.log_file, &note);
        }
        // An automatic restart runs on this thread; the new process gets its own watcher.
        self.run(work);
    }

    /// Runs on the watcher thread when the shell of a terminal window has exited: the user
    /// closed the window, or the command ended and the window closed with it. A command that
    /// failed is a crash; anything else is a stop.
    ///
    /// * `process` - the shell's process.
    /// * `exit_file` - where the shell wrote the command's exit code.
    fn on_window_closed(self: &Arc<Self>, process: &LiveProcess, exit_file: &Path) {
        let failed_code = read_exit_file(exit_file).filter(|code| *code != 0);
        let work = {
            let mut inner = lock(&self.inner);
            if inner.machine.generation() != process.generation {
                return;
            }
            let kind = inner.machine.state().kind();
            match (kind, failed_code) {
                (StateKind::Starting | StateKind::Running, Some(code)) => {
                    let event = Event::Exited {
                        generation: process.generation,
                        exit_code: Some(code),
                        log_tail: Vec::new(),
                    };
                    self.report(&mut inner, event)
                }
                // Starting or Running without a failed command, or a window that stayed
                // open on its error and was closed now.
                (StateKind::Starting | StateKind::Running | StateKind::Crashed, _) => {
                    self.report(&mut inner, Event::Stop)
                }
                (StateKind::Stopped | StateKind::Stopping, _) => None,
            }
        };
        self.run(work);
    }

    /// Starts the thread that reads the exit file of a window that stays open, so a failed
    /// command shows as Crashed while its window still shows the error.
    ///
    /// * `generation` - the process the file belongs to.
    fn watch_exit_file(self: &Arc<Self>, generation: u64) {
        let service = Arc::clone(self);
        std::thread::spawn(move || service.poll_exit_file(generation));
    }

    /// Reads the exit file until the command ended or the service left Starting and Running.
    fn poll_exit_file(self: &Arc<Self>, generation: u64) {
        let Some(terminal) = &self.spec.terminal else {
            return;
        };
        loop {
            std::thread::sleep(EXIT_FILE_POLL);
            if !self.is_up(generation) {
                return;
            }
            let Some(code) = read_exit_file(&terminal.exit_file) else {
                continue;
            };
            // A command that ended cleanly leaves the window open at its prompt; the service
            // stops when the user closes it.
            if code == 0 {
                return;
            }
            let work = {
                let mut inner = lock(&self.inner);
                if inner.machine.generation() != generation {
                    return;
                }
                let event = Event::Exited {
                    generation,
                    exit_code: Some(code),
                    log_tail: Vec::new(),
                };
                self.report(&mut inner, event)
            };
            self.run(work);
            return;
        }
    }

    /// Returns whether the service is Starting or Running the given generation.
    fn is_up(&self, generation: u64) -> bool {
        let inner = lock(&self.inner);
        let kind = inner.machine.state().kind();
        inner.machine.generation() == generation
            && (kind == StateKind::Starting || kind == StateKind::Running)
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
                if self.spec.slow_start {
                    return self.stop_slow_start(&mut inner, generation);
                }
                return self.report(&mut inner, Event::StartTimedOut { generation, port });
            }
            std::thread::sleep(READY_POLL_INTERVAL);
        }
    }

    /// Stops a slow start whose time ran out while its process was still alive: it ends
    /// Stopped, and [`Service::start_timed_out`] says why. The caller holds the lock.
    ///
    /// * `inner` - the service's state.
    /// * `generation` - the start that ran out of time.
    ///
    /// Returns the stop's slow work, or `None` when the start has ended meanwhile.
    fn stop_slow_start(self: &Arc<Self>, inner: &mut Inner, generation: u64) -> Option<Work> {
        let still_starting = inner.machine.state() == &ServiceState::Starting
            && inner.machine.generation() == generation;
        if !still_starting {
            return None;
        }
        tracing::warn!(
            "{}: still starting after {}; PenDevo stops it",
            self.spec.name,
            long_duration(self.spec.start_timeout)
        );
        inner.timed_out = Some(generation);
        self.report(inner, Event::Stop)
    }

    /// Returns whether the service is still Starting the given generation.
    fn is_starting(&self, generation: u64) -> bool {
        let inner = lock(&self.inner);
        inner.machine.state() == &ServiceState::Starting && inner.machine.generation() == generation
    }
}

/// Returns a duration for PenDevo's log: "20 minutes", "90 s".
///
/// * `duration` - the duration.
pub fn long_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 120 && seconds.is_multiple_of(60) {
        return format!("{} minutes", seconds / 60);
    }
    format!("{seconds} s")
}

/// Returns the line PenDevo writes in a php-cgi worker's log when the worker exits on its
/// own.
///
/// * `label` - the worker, such as "php-cgi :9102".
/// * `exit_code` - its exit code, when known.
/// * `state` - the worker's state after the exit.
fn worker_exit_note(label: &str, exit_code: Option<u32>, state: &ServiceState) -> String {
    let code = match exit_code {
        Some(code) => format!(" (exit code {code})"),
        None => String::new(),
    };
    match state {
        ServiceState::Starting => format!("PenDevo: {label} ended{code}; starting it again."),
        ServiceState::Crashed {
            will_restart: true, ..
        } => format!("PenDevo: {label} stopped unexpectedly{code}; starting it again."),
        _ => format!(
            "PenDevo: {label} stopped unexpectedly{code} and is not started again (it stopped {AUTO_RESTART_LIMIT} times within a minute). Restart the project."
        ),
    }
}

/// Appends one line to a log file. A log that cannot be written loses the line.
///
/// * `path` - the log file.
/// * `line` - the text, without a line break.
fn append_note(path: &Path, line: &str) {
    use std::io::Write;
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(format!("{line}\r\n").as_bytes()));
    if let Err(error) = written {
        tracing::warn!("Cannot write to {}: {error}", path.display());
    }
}

/// Reads the exit code a terminal window's shell wrote. PowerShell may write a byte order
/// mark, and a negative code (an NTSTATUS) is read as its unsigned value.
///
/// * `path` - the exit file.
///
/// Returns the code, or `None` when the file is missing or holds no number.
fn read_exit_file(path: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim_start_matches('\u{feff}').trim();
    let code: i64 = text.parse().ok()?;
    if let Ok(code) = u32::try_from(code) {
        return Some(code);
    }
    i32::try_from(code).ok().map(i32::cast_unsigned)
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

    #[test]
    fn a_worker_exit_is_noted_plainly() {
        assert_eq!(
            worker_exit_note("php-cgi :9102", Some(0), &ServiceState::Starting),
            "PenDevo: php-cgi :9102 ended (exit code 0); starting it again."
        );
        let crashed = |will_restart| ServiceState::Crashed {
            reason: CrashReason::UnexpectedExit,
            exit_code: Some(1),
            log_tail: Vec::new(),
            will_restart,
        };
        assert_eq!(
            worker_exit_note("php-cgi :9102", Some(1), &crashed(true)),
            "PenDevo: php-cgi :9102 stopped unexpectedly (exit code 1); starting it again."
        );
        assert!(
            worker_exit_note("php-cgi :9102", None, &crashed(false)).ends_with(
                "is not started again (it stopped 3 times within a minute). Restart the project."
            )
        );
    }
}
