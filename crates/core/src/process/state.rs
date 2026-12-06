//! The service state machine (spec: "Service state machine and concurrency rules" and
//! "Stop, restart and auto-restart").
//!
//! [`ServiceMachine::apply`] is the only place where a service's state changes. It does no
//! I/O: it returns the [`Action`] the supervisor has to carry out next, so every transition
//! can be tested without starting a process.

use std::collections::VecDeque;
use std::fmt;
use std::time::Duration;

use crate::ports::Port;

/// How many automatic restarts a service gets within [`AUTO_RESTART_WINDOW`].
pub const AUTO_RESTART_LIMIT: usize = 3;

/// The window in which automatic restarts are counted.
pub const AUTO_RESTART_WINDOW: Duration = Duration::from_secs(60);

/// Why a service is `Crashed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrashReason {
    /// The process exited before its port answered.
    ExitedDuringStart,
    /// The process exited while `Running` and nobody asked it to stop.
    UnexpectedExit,
    /// The process stayed alive, but its port did not answer within the start timeout.
    DidNotOpenPort { port: Port },
    /// One of the service's ports was taken when it was about to start.
    PortBusy { port: Port },
    /// Windows could not start the program.
    SpawnFailed { message: String },
}

impl fmt::Display for CrashReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CrashReason::ExitedDuringStart => write!(formatter, "exited during start"),
            CrashReason::UnexpectedExit => write!(formatter, "stopped unexpectedly"),
            CrashReason::DidNotOpenPort { port } => {
                write!(formatter, "did not open port {port}")
            }
            CrashReason::PortBusy { port } => write!(formatter, "port {port} is in use"),
            CrashReason::SpawnFailed { message } => write!(formatter, "{message}"),
        }
    }
}

/// The state of one service. Only the transitions in the spec's diagram are possible, plus
/// two that the diagram leaves out (see [`ServiceMachine::apply`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    Stopped,
    Starting,
    Running,
    /// The process is being stopped. `then_start` is set by a restart: the service starts
    /// again as soon as the old process has exited and its ports are free.
    Stopping {
        then_start: bool,
    },
    Crashed {
        reason: CrashReason,
        /// The exit code, when the process exited (not for a timeout or a failed spawn).
        exit_code: Option<u32>,
        /// The last lines of the service's log, shown next to the error.
        log_tail: Vec<String>,
        /// An automatic restart follows (php-cgi, within the retry budget).
        will_restart: bool,
    },
}

/// A state without its data, for messages and quick comparisons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
}

impl fmt::Display for StateKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            StateKind::Stopped => "stopped",
            StateKind::Starting => "starting",
            StateKind::Running => "running",
            StateKind::Stopping => "stopping",
            StateKind::Crashed => "crashed",
        };
        write!(formatter, "{text}")
    }
}

impl ServiceState {
    /// Returns the state without its data.
    pub fn kind(&self) -> StateKind {
        match self {
            ServiceState::Stopped => StateKind::Stopped,
            ServiceState::Starting => StateKind::Starting,
            ServiceState::Running => StateKind::Running,
            ServiceState::Stopping { .. } => StateKind::Stopping,
            ServiceState::Crashed { .. } => StateKind::Crashed,
        }
    }
}

/// Something that happened to a service: a user command, or a report from the supervisor.
///
/// Reports carry the generation of the process they are about. A report for an older
/// generation is ignored, so an old process can never change the state of its replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The user pressed Start.
    Start,
    /// The user pressed Stop.
    Stop,
    /// The user pressed Restart.
    Restart,
    /// The process could not be started.
    SpawnFailed {
        generation: u64,
        reason: CrashReason,
    },
    /// The process is alive and its port accepts connections.
    Ready { generation: u64 },
    /// The port did not answer within the start timeout.
    StartTimedOut { generation: u64, port: Port },
    /// The process exited.
    Exited {
        generation: u64,
        exit_code: Option<u32>,
        log_tail: Vec<String>,
    },
    /// After a stop: the process has exited and its ports are free.
    StopFinished { generation: u64 },
    /// After a crash: the leftovers are gone and the automatic restart may begin.
    AutoRestart { generation: u64 },
    /// The user re-attached a process left from an earlier PenDevo session: it runs
    /// already, so the service is Running with a new generation and nothing to spawn.
    Adopt,
}

impl Event {
    /// Returns a short name for messages ("start", "restart", ...).
    fn name(&self) -> &'static str {
        match self {
            Event::Start => "start",
            Event::Stop => "stop",
            Event::Restart => "restart",
            Event::SpawnFailed { .. } => "spawn failed",
            Event::Ready { .. } => "ready",
            Event::StartTimedOut { .. } => "start timed out",
            Event::Exited { .. } => "exited",
            Event::StopFinished { .. } => "stop finished",
            Event::AutoRestart { .. } => "automatic restart",
            Event::Adopt => "re-attach",
        }
    }
}

/// What the supervisor has to do after a transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Nothing.
    None,
    /// Start a new process for this generation.
    Spawn { generation: u64 },
    /// Kill the process tree, wait for the exit and the ports, then report `StopFinished`.
    Stop { generation: u64 },
    /// Clean up after the crash, then report `AutoRestart`.
    AutoRestart { generation: u64 },
}

/// The result of one accepted event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub from: StateKind,
    pub to: StateKind,
    pub action: Action,
}

/// A command that conflicts with the current state, such as Restart while Starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Illegal {
    pub state: StateKind,
    pub event: &'static str,
}

impl fmt::Display for Illegal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Cannot {} while the service is {}. Wait until it has finished, then try again.",
            self.event, self.state
        )
    }
}

impl std::error::Error for Illegal {}

/// The state of one service plus what is needed to decide its next state.
#[derive(Debug, Clone)]
pub struct ServiceMachine {
    state: ServiceState,
    /// Counts spawns. Reports for any other generation are stale.
    generation: u64,
    /// Whether this service restarts by itself after a crash (php-cgi yes, MySQL and app
    /// processes no).
    auto_restart: bool,
    /// When the recent automatic restarts happened, oldest first.
    auto_restarts: VecDeque<Duration>,
    /// A process that exits with code 0 while it runs starts again at once, outside the
    /// restart limit: a php-cgi worker of PHP 5.6 or 7.0 ends by itself after
    /// `PHP_FCGI_MAX_REQUESTS` requests.
    restart_after_clean_exit: bool,
}

impl ServiceMachine {
    /// Creates a stopped service.
    ///
    /// * `auto_restart` - whether the service restarts by itself after a crash.
    ///
    /// Returns the new state machine.
    pub fn new(auto_restart: bool) -> ServiceMachine {
        ServiceMachine {
            state: ServiceState::Stopped,
            generation: 0,
            auto_restart,
            auto_restarts: VecDeque::new(),
            restart_after_clean_exit: false,
        }
    }

    /// Makes a process that exits with code 0 while it runs start again at once, without
    /// counting against the restart limit (one php-cgi per worker).
    ///
    /// Returns the changed state machine.
    pub fn restarting_after_clean_exit(mut self) -> ServiceMachine {
        self.restart_after_clean_exit = true;
        self
    }

    /// Returns the current state.
    pub fn state(&self) -> &ServiceState {
        &self.state
    }

    /// Returns the generation of the newest process (0 before the first start).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Applies one event. This is the only function that changes the state.
    ///
    /// A repeated command is a no-op (Start while Running, Stop while Stopped). A conflicting
    /// command is rejected (Restart while Starting). Reports never fail: a stale one is a
    /// no-op.
    ///
    /// Two transitions are added to the spec's diagram: Starting to Stopping (the user stops a
    /// service that is still starting) and Crashed to Stopped (the user stops a crashed
    /// service so it no longer shows as crashed).
    ///
    /// * `event` - what happened.
    /// * `now` - the current time of the supervisor's clock, used for the retry budget.
    ///
    /// Returns the transition with the action to carry out, or `Illegal` for a conflicting
    /// command.
    pub fn apply(&mut self, event: Event, now: Duration) -> Result<Transition, Illegal> {
        let from = self.state.kind();
        let event_name = event.name();
        let action = match event {
            Event::Start => self.on_start(event_name)?,
            Event::Stop => self.on_stop(),
            Event::Restart => self.on_restart(event_name)?,
            Event::SpawnFailed { generation, reason } => self.on_spawn_failed(generation, reason),
            Event::Ready { generation } => self.on_ready(generation),
            Event::StartTimedOut { generation, port } => {
                self.on_start_timed_out(generation, port, now)
            }
            Event::Exited {
                generation,
                exit_code,
                log_tail,
            } => self.on_exited(generation, exit_code, log_tail, now),
            Event::StopFinished { generation } => self.on_stop_finished(generation),
            Event::AutoRestart { generation } => self.on_auto_restart(generation, now),
            Event::Adopt => self.on_adopt(event_name)?,
        };
        Ok(Transition {
            from,
            to: self.state.kind(),
            action,
        })
    }

    /// Makes the error of an event the current state does not take.
    ///
    /// * `event_name` - the event, for the message.
    fn illegal(&self, event_name: &'static str) -> Illegal {
        Illegal {
            state: self.state.kind(),
            event: event_name,
        }
    }

    /// Enters Starting with a new generation. Every spawn goes through here.
    fn begin_start(&mut self) -> Action {
        self.generation += 1;
        self.state = ServiceState::Starting;
        Action::Spawn {
            generation: self.generation,
        }
    }

    /// Takes over a process that already runs: Stopped or Crashed becomes Running.
    ///
    /// * `event_name` - the event, for the error.
    ///
    /// Returns what to do, or an error in a state that has a process already.
    fn on_adopt(&mut self, event_name: &'static str) -> Result<Action, Illegal> {
        match &self.state {
            ServiceState::Stopped | ServiceState::Crashed { .. } => {
                self.generation += 1;
                self.state = ServiceState::Running;
                Ok(Action::None)
            }
            ServiceState::Starting | ServiceState::Running | ServiceState::Stopping { .. } => {
                Err(self.illegal(event_name))
            }
        }
    }

    /// Handles Start: spawns from Stopped or Crashed; does nothing while it starts or runs.
    ///
    /// * `event_name` - the event, for the error.
    ///
    /// Returns what to do, or an error while it stops.
    fn on_start(&mut self, event_name: &'static str) -> Result<Action, Illegal> {
        match &self.state {
            ServiceState::Stopped | ServiceState::Crashed { .. } => Ok(self.begin_start()),
            ServiceState::Starting | ServiceState::Running => Ok(Action::None),
            // A restart is already on its way to Starting.
            ServiceState::Stopping { then_start: true } => Ok(Action::None),
            ServiceState::Stopping { then_start: false } => Err(self.illegal(event_name)),
        }
    }

    /// Handles Stop: records the stop before anything is killed, so the exit reads as stopped.
    ///
    /// Returns what to do.
    fn on_stop(&mut self) -> Action {
        match &self.state {
            ServiceState::Stopped => Action::None,
            ServiceState::Starting | ServiceState::Running => {
                // The stop intent is recorded before anything is killed, so the exit that
                // follows is read as "stopped", never as "crashed".
                self.state = ServiceState::Stopping { then_start: false };
                Action::Stop {
                    generation: self.generation,
                }
            }
            ServiceState::Stopping { .. } => {
                // A Stop during a restart cancels the start that would follow.
                self.state = ServiceState::Stopping { then_start: false };
                Action::None
            }
            ServiceState::Crashed { .. } => {
                // The process is already gone and its job was killed when it crashed.
                self.state = ServiceState::Stopped;
                Action::None
            }
        }
    }

    /// Handles Restart: stops a running process and starts it again once it has exited.
    ///
    /// * `event_name` - the event, for the error.
    ///
    /// Returns what to do, or an error while it starts or stops for good.
    fn on_restart(&mut self, event_name: &'static str) -> Result<Action, Illegal> {
        match &self.state {
            ServiceState::Stopped | ServiceState::Crashed { .. } => Ok(self.begin_start()),
            ServiceState::Starting => Err(self.illegal(event_name)),
            ServiceState::Running => {
                self.state = ServiceState::Stopping { then_start: true };
                Ok(Action::Stop {
                    generation: self.generation,
                })
            }
            ServiceState::Stopping { then_start: true } => Ok(Action::None),
            ServiceState::Stopping { then_start: false } => Err(self.illegal(event_name)),
        }
    }

    /// Handles a process that could not be started: Crashed, without an automatic restart.
    ///
    /// * `generation` - the start it belongs to; an older one is ignored.
    /// * `reason` - why it failed.
    ///
    /// Returns what to do.
    fn on_spawn_failed(&mut self, generation: u64, reason: CrashReason) -> Action {
        if generation != self.generation {
            return Action::None;
        }
        match &self.state {
            // A spawn that failed once fails again, so it never restarts by itself.
            ServiceState::Starting => {
                self.state = ServiceState::Crashed {
                    reason,
                    exit_code: None,
                    log_tail: Vec::new(),
                    will_restart: false,
                };
                Action::None
            }
            ServiceState::Stopped
            | ServiceState::Running
            | ServiceState::Stopping { .. }
            | ServiceState::Crashed { .. } => Action::None,
        }
    }

    /// Handles the process answering on its port: Starting becomes Running.
    ///
    /// * `generation` - the start it belongs to; an older one is ignored.
    ///
    /// Returns what to do.
    fn on_ready(&mut self, generation: u64) -> Action {
        if generation != self.generation {
            return Action::None;
        }
        match &self.state {
            ServiceState::Starting => {
                self.state = ServiceState::Running;
                Action::None
            }
            ServiceState::Stopped
            | ServiceState::Running
            | ServiceState::Stopping { .. }
            | ServiceState::Crashed { .. } => Action::None,
        }
    }

    /// Handles a start that did not open its port in time: Crashed.
    ///
    /// * `generation` - the start it belongs to; an older one is ignored.
    /// * `port` - the port it should have opened.
    /// * `now` - the time now, for the automatic restart limit.
    ///
    /// Returns what to do.
    fn on_start_timed_out(&mut self, generation: u64, port: Port, now: Duration) -> Action {
        if generation != self.generation {
            return Action::None;
        }
        match &self.state {
            ServiceState::Starting => {
                self.crash(CrashReason::DidNotOpenPort { port }, None, Vec::new(), now)
            }
            ServiceState::Stopped
            | ServiceState::Running
            | ServiceState::Stopping { .. }
            | ServiceState::Crashed { .. } => Action::None,
        }
    }

    /// Handles the process exiting: a crash while it starts or runs, the end of a stop
    /// otherwise.
    ///
    /// * `generation` - the start it belongs to; an older one is ignored.
    /// * `exit_code` - its exit code, if known.
    /// * `log_tail` - the last log lines, for the crash message.
    /// * `now` - the time now, for the automatic restart limit.
    ///
    /// Returns what to do.
    fn on_exited(
        &mut self,
        generation: u64,
        exit_code: Option<u32>,
        log_tail: Vec<String>,
        now: Duration,
    ) -> Action {
        if generation != self.generation {
            return Action::None;
        }
        match &self.state {
            ServiceState::Starting => {
                self.crash(CrashReason::ExitedDuringStart, exit_code, log_tail, now)
            }
            ServiceState::Running if self.restart_after_clean_exit && exit_code == Some(0) => {
                self.begin_start()
            }
            ServiceState::Running => {
                self.crash(CrashReason::UnexpectedExit, exit_code, log_tail, now)
            }
            // Expected: the stop waits for this exit itself and then reports StopFinished.
            ServiceState::Stopping { .. } => Action::None,
            ServiceState::Stopped | ServiceState::Crashed { .. } => Action::None,
        }
    }

    /// Handles the end of a stop: Stopped, or the start of a restart.
    ///
    /// * `generation` - the start it belongs to; an older one is ignored.
    ///
    /// Returns what to do.
    fn on_stop_finished(&mut self, generation: u64) -> Action {
        if generation != self.generation {
            return Action::None;
        }
        match &self.state {
            // The old process has exited and its ports are free, so the restart can begin.
            ServiceState::Stopping { then_start: true } => self.begin_start(),
            ServiceState::Stopping { then_start: false } => {
                self.state = ServiceState::Stopped;
                Action::None
            }
            ServiceState::Stopped
            | ServiceState::Starting
            | ServiceState::Running
            | ServiceState::Crashed { .. } => Action::None,
        }
    }

    /// Handles the timer of an automatic restart after a crash.
    ///
    /// * `generation` - the start it belongs to; an older one is ignored.
    /// * `now` - the time now, counted against the restart limit.
    ///
    /// Returns what to do.
    fn on_auto_restart(&mut self, generation: u64, now: Duration) -> Action {
        if generation != self.generation {
            return Action::None;
        }
        match &self.state {
            ServiceState::Crashed {
                will_restart: true, ..
            } => {
                self.auto_restarts.push_back(now);
                self.begin_start()
            }
            // The user stopped or restarted the service in the meantime.
            ServiceState::Crashed {
                will_restart: false,
                ..
            }
            | ServiceState::Stopped
            | ServiceState::Starting
            | ServiceState::Running
            | ServiceState::Stopping { .. } => Action::None,
        }
    }

    /// Enters Crashed and decides whether an automatic restart follows.
    fn crash(
        &mut self,
        reason: CrashReason,
        exit_code: Option<u32>,
        log_tail: Vec<String>,
        now: Duration,
    ) -> Action {
        // Forget restarts that are older than the window.
        while let Some(oldest) = self.auto_restarts.front() {
            if now.saturating_sub(*oldest) >= AUTO_RESTART_WINDOW {
                self.auto_restarts.pop_front();
            } else {
                break;
            }
        }
        let will_restart = self.auto_restart && self.auto_restarts.len() < AUTO_RESTART_LIMIT;
        self.state = ServiceState::Crashed {
            reason,
            exit_code,
            log_tail,
            will_restart,
        };
        if will_restart {
            Action::AutoRestart {
                generation: self.generation,
            }
        } else {
            Action::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Duration = Duration::ZERO;
    const PORT: Port = Port(9100);

    fn exited(generation: u64, exit_code: u32) -> Event {
        Event::Exited {
            generation,
            exit_code: Some(exit_code),
            log_tail: vec!["last line".to_owned()],
        }
    }

    fn crashed(reason: CrashReason, exit_code: Option<u32>, will_restart: bool) -> ServiceState {
        let mut log_tail = Vec::new();
        if exit_code.is_some() {
            log_tail.push("last line".to_owned());
        }
        ServiceState::Crashed {
            reason,
            exit_code,
            log_tail,
            will_restart,
        }
    }

    /// A machine that has been started once and is now Starting (generation 1).
    fn starting(auto_restart: bool) -> ServiceMachine {
        let mut machine = ServiceMachine::new(auto_restart);
        machine.apply(Event::Start, T0).unwrap();
        machine
    }

    fn running(auto_restart: bool) -> ServiceMachine {
        let mut machine = starting(auto_restart);
        machine.apply(Event::Ready { generation: 1 }, T0).unwrap();
        assert_eq!(machine.state(), &ServiceState::Running);
        machine
    }

    fn stopping(then_start: bool) -> ServiceMachine {
        let mut machine = running(false);
        let event = if then_start {
            Event::Restart
        } else {
            Event::Stop
        };
        machine.apply(event, T0).unwrap();
        assert_eq!(machine.state(), &ServiceState::Stopping { then_start });
        machine
    }

    fn crashed_machine(auto_restart: bool) -> ServiceMachine {
        let mut machine = running(auto_restart);
        machine.apply(exited(1, 7), T0).unwrap();
        machine
    }

    fn assert_transition(transition: &Transition, from: StateKind, to: StateKind, action: Action) {
        assert_eq!(transition.from, from);
        assert_eq!(transition.to, to);
        assert_eq!(transition.action, action);
    }

    // Stopped

    #[test]
    fn stopped_start_spawns_generation_one() {
        let mut machine = ServiceMachine::new(false);
        let transition = machine.apply(Event::Start, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Stopped,
            StateKind::Starting,
            Action::Spawn { generation: 1 },
        );
        assert_eq!(machine.generation(), 1);
    }

    #[test]
    fn stopped_stop_is_a_no_op() {
        let mut machine = ServiceMachine::new(false);
        let transition = machine.apply(Event::Stop, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Stopped,
            StateKind::Stopped,
            Action::None,
        );
    }

    #[test]
    fn stopped_restart_starts() {
        let mut machine = ServiceMachine::new(false);
        let transition = machine.apply(Event::Restart, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Stopped,
            StateKind::Starting,
            Action::Spawn { generation: 1 },
        );
    }

    #[test]
    fn stopped_ignores_reports() {
        let mut machine = ServiceMachine::new(true);
        let reports = vec![
            Event::Ready { generation: 0 },
            Event::StartTimedOut {
                generation: 0,
                port: PORT,
            },
            exited(0, 1),
            Event::StopFinished { generation: 0 },
            Event::AutoRestart { generation: 0 },
            Event::SpawnFailed {
                generation: 0,
                reason: CrashReason::PortBusy { port: PORT },
            },
        ];
        for report in reports {
            let transition = machine.apply(report, T0).unwrap();
            assert_transition(
                &transition,
                StateKind::Stopped,
                StateKind::Stopped,
                Action::None,
            );
        }
    }

    // Starting

    #[test]
    fn starting_start_is_a_no_op() {
        let mut machine = starting(false);
        let transition = machine.apply(Event::Start, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Starting,
            Action::None,
        );
        assert_eq!(machine.generation(), 1);
    }

    #[test]
    fn starting_restart_is_rejected() {
        let mut machine = starting(false);
        let error = machine.apply(Event::Restart, T0).unwrap_err();
        assert_eq!(
            error,
            Illegal {
                state: StateKind::Starting,
                event: "restart"
            }
        );
        assert_eq!(machine.state(), &ServiceState::Starting);
    }

    #[test]
    fn starting_stop_stops_the_process() {
        let mut machine = starting(false);
        let transition = machine.apply(Event::Stop, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Stopping,
            Action::Stop { generation: 1 },
        );
        assert_eq!(
            machine.state(),
            &ServiceState::Stopping { then_start: false }
        );
    }

    #[test]
    fn starting_ready_becomes_running() {
        let mut machine = starting(false);
        let transition = machine.apply(Event::Ready { generation: 1 }, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Running,
            Action::None,
        );
    }

    #[test]
    fn starting_exit_is_a_crash_during_start() {
        let mut machine = starting(false);
        let transition = machine.apply(exited(1, 3), T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Crashed,
            Action::None,
        );
        assert_eq!(
            machine.state(),
            &crashed(CrashReason::ExitedDuringStart, Some(3), false)
        );
    }

    #[test]
    fn starting_timeout_is_a_crash_with_the_port() {
        let mut machine = starting(false);
        let transition = machine
            .apply(
                Event::StartTimedOut {
                    generation: 1,
                    port: PORT,
                },
                T0,
            )
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Crashed,
            Action::None,
        );
        assert_eq!(
            machine.state(),
            &crashed(CrashReason::DidNotOpenPort { port: PORT }, None, false)
        );
    }

    #[test]
    fn starting_spawn_failure_never_restarts() {
        let mut machine = starting(true);
        let reason = CrashReason::SpawnFailed {
            message: "missing".to_owned(),
        };
        let transition = machine
            .apply(
                Event::SpawnFailed {
                    generation: 1,
                    reason: reason.clone(),
                },
                T0,
            )
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Crashed,
            Action::None,
        );
        assert_eq!(machine.state(), &crashed(reason, None, false));
    }

    #[test]
    fn starting_ignores_stop_finished_and_auto_restart() {
        let mut machine = starting(true);
        for report in [
            Event::StopFinished { generation: 1 },
            Event::AutoRestart { generation: 1 },
        ] {
            let transition = machine.apply(report, T0).unwrap();
            assert_transition(
                &transition,
                StateKind::Starting,
                StateKind::Starting,
                Action::None,
            );
        }
    }

    // Running

    #[test]
    fn running_start_is_a_no_op() {
        let mut machine = running(false);
        let transition = machine.apply(Event::Start, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Running,
            StateKind::Running,
            Action::None,
        );
    }

    #[test]
    fn running_stop_records_the_intent_before_the_kill() {
        let mut machine = running(false);
        let transition = machine.apply(Event::Stop, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Running,
            StateKind::Stopping,
            Action::Stop { generation: 1 },
        );
        // The exit caused by the kill is not a crash.
        let transition = machine.apply(exited(1, 1), T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Stopping,
            StateKind::Stopping,
            Action::None,
        );
    }

    #[test]
    fn running_restart_stops_then_starts() {
        let mut machine = running(false);
        let transition = machine.apply(Event::Restart, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Running,
            StateKind::Stopping,
            Action::Stop { generation: 1 },
        );
        let transition = machine
            .apply(Event::StopFinished { generation: 1 }, T0)
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Stopping,
            StateKind::Starting,
            Action::Spawn { generation: 2 },
        );
    }

    #[test]
    fn running_unexpected_exit_is_a_crash() {
        let mut machine = running(false);
        let transition = machine.apply(exited(1, 7), T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Running,
            StateKind::Crashed,
            Action::None,
        );
        assert_eq!(
            machine.state(),
            &crashed(CrashReason::UnexpectedExit, Some(7), false)
        );
    }

    #[test]
    fn running_ignores_ready_and_timeout() {
        let mut machine = running(false);
        let reports = [
            Event::Ready { generation: 1 },
            Event::StartTimedOut {
                generation: 1,
                port: PORT,
            },
        ];
        for report in reports {
            let transition = machine.apply(report, T0).unwrap();
            assert_transition(
                &transition,
                StateKind::Running,
                StateKind::Running,
                Action::None,
            );
        }
    }

    // Stopping

    #[test]
    fn stopping_stop_finished_becomes_stopped() {
        let mut machine = stopping(false);
        let transition = machine
            .apply(Event::StopFinished { generation: 1 }, T0)
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Stopping,
            StateKind::Stopped,
            Action::None,
        );
    }

    #[test]
    fn stopping_repeated_stop_is_a_no_op() {
        let mut machine = stopping(false);
        let transition = machine.apply(Event::Stop, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Stopping,
            StateKind::Stopping,
            Action::None,
        );
    }

    #[test]
    fn stopping_start_and_restart_are_rejected() {
        let mut machine = stopping(false);
        assert_eq!(
            machine.apply(Event::Start, T0).unwrap_err(),
            Illegal {
                state: StateKind::Stopping,
                event: "start"
            }
        );
        assert_eq!(
            machine.apply(Event::Restart, T0).unwrap_err(),
            Illegal {
                state: StateKind::Stopping,
                event: "restart"
            }
        );
    }

    #[test]
    fn restarting_repeated_start_and_restart_are_no_ops() {
        let mut machine = stopping(true);
        for command in [Event::Start, Event::Restart] {
            let transition = machine.apply(command, T0).unwrap();
            assert_transition(
                &transition,
                StateKind::Stopping,
                StateKind::Stopping,
                Action::None,
            );
        }
        assert_eq!(
            machine.state(),
            &ServiceState::Stopping { then_start: true }
        );
    }

    #[test]
    fn stop_during_restart_cancels_the_start() {
        let mut machine = stopping(true);
        machine.apply(Event::Stop, T0).unwrap();
        let transition = machine
            .apply(Event::StopFinished { generation: 1 }, T0)
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Stopping,
            StateKind::Stopped,
            Action::None,
        );
        assert_eq!(machine.generation(), 1);
    }

    // Crashed

    #[test]
    fn crashed_start_and_restart_start_again() {
        for command in [Event::Start, Event::Restart] {
            let mut machine = crashed_machine(false);
            let transition = machine.apply(command, T0).unwrap();
            assert_transition(
                &transition,
                StateKind::Crashed,
                StateKind::Starting,
                Action::Spawn { generation: 2 },
            );
        }
    }

    #[test]
    fn adopt_makes_a_stopped_or_crashed_service_running_without_a_spawn() {
        let mut machine = ServiceMachine::new(false);
        let transition = machine.apply(Event::Adopt, T0).unwrap();
        assert_eq!(transition.to, StateKind::Running);
        assert_eq!(transition.action, Action::None);
        assert_eq!(machine.generation(), 1);
        // The adopted process is watched like a spawned one: its exit is a crash.
        machine
            .apply(
                Event::Exited {
                    generation: 1,
                    exit_code: Some(1),
                    log_tail: Vec::new(),
                },
                T0,
            )
            .unwrap();
        assert_eq!(machine.state().kind(), StateKind::Crashed);
        machine.apply(Event::Adopt, T0).unwrap();
        assert_eq!(machine.generation(), 2);
        assert!(machine.apply(Event::Adopt, T0).is_err(), "already running");
    }

    #[test]
    fn crashed_stop_becomes_stopped() {
        let mut machine = crashed_machine(false);
        let transition = machine.apply(Event::Stop, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Crashed,
            StateKind::Stopped,
            Action::None,
        );
    }

    #[test]
    fn crashed_without_auto_restart_ignores_auto_restart() {
        let mut machine = crashed_machine(false);
        let transition = machine
            .apply(Event::AutoRestart { generation: 1 }, T0)
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Crashed,
            StateKind::Crashed,
            Action::None,
        );
    }

    // Generation counter

    #[test]
    fn reports_from_an_old_generation_are_ignored() {
        let mut machine = running(false);
        machine.apply(Event::Restart, T0).unwrap();
        machine
            .apply(Event::StopFinished { generation: 1 }, T0)
            .unwrap();
        machine.apply(Event::Ready { generation: 2 }, T0).unwrap();
        // The first process's exit arrives late: the new process keeps running.
        let transition = machine.apply(exited(1, 1), T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Running,
            StateKind::Running,
            Action::None,
        );
        let transition = machine
            .apply(Event::StopFinished { generation: 1 }, T0)
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Running,
            StateKind::Running,
            Action::None,
        );
    }

    #[test]
    fn an_old_ready_report_cannot_make_a_new_start_running() {
        let mut machine = crashed_machine(false);
        machine.apply(Event::Start, T0).unwrap();
        let transition = machine.apply(Event::Ready { generation: 1 }, T0).unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Starting,
            Action::None,
        );
    }

    // Retry budget

    #[test]
    fn auto_restart_stops_after_three_in_a_minute() {
        let mut machine = starting(true);
        let mut now = T0;
        for restart in 1..=AUTO_RESTART_LIMIT as u64 {
            let transition = machine.apply(exited(restart, 3), now).unwrap();
            assert_eq!(
                transition.action,
                Action::AutoRestart {
                    generation: restart
                }
            );
            let transition = machine
                .apply(
                    Event::AutoRestart {
                        generation: restart,
                    },
                    now,
                )
                .unwrap();
            assert_eq!(
                transition.action,
                Action::Spawn {
                    generation: restart + 1
                }
            );
            now += Duration::from_secs(5);
        }
        let transition = machine.apply(exited(4, 3), now).unwrap();
        assert_transition(
            &transition,
            StateKind::Starting,
            StateKind::Crashed,
            Action::None,
        );
        assert_eq!(
            machine.state(),
            &crashed(CrashReason::ExitedDuringStart, Some(3), false)
        );
    }

    #[test]
    fn the_budget_refills_after_the_window() {
        let mut machine = running(true);
        let mut now = T0;
        for restart in 1..=AUTO_RESTART_LIMIT as u64 {
            machine.apply(exited(restart, 3), now).unwrap();
            machine
                .apply(
                    Event::AutoRestart {
                        generation: restart,
                    },
                    now,
                )
                .unwrap();
        }
        now += AUTO_RESTART_WINDOW;
        let transition = machine.apply(exited(4, 3), now).unwrap();
        assert_eq!(transition.action, Action::AutoRestart { generation: 4 });
    }

    #[test]
    fn stop_while_waiting_for_an_auto_restart_wins() {
        let mut machine = running(true);
        machine.apply(exited(1, 3), T0).unwrap();
        machine.apply(Event::Stop, T0).unwrap();
        let transition = machine
            .apply(Event::AutoRestart { generation: 1 }, T0)
            .unwrap();
        assert_transition(
            &transition,
            StateKind::Stopped,
            StateKind::Stopped,
            Action::None,
        );
    }

    #[test]
    fn a_timeout_also_uses_the_retry_budget() {
        let mut machine = starting(true);
        let transition = machine
            .apply(
                Event::StartTimedOut {
                    generation: 1,
                    port: PORT,
                },
                T0,
            )
            .unwrap();
        assert_eq!(transition.action, Action::AutoRestart { generation: 1 });
    }

    #[test]
    fn a_worker_that_ends_cleanly_starts_again_outside_the_budget() {
        let mut machine = ServiceMachine::new(true).restarting_after_clean_exit();
        machine.apply(Event::Start, T0).unwrap();
        for generation in 1..=10 {
            machine.apply(Event::Ready { generation }, T0).unwrap();
            let transition = machine.apply(exited(generation, 0), T0).unwrap();
            assert_transition(
                &transition,
                StateKind::Running,
                StateKind::Starting,
                Action::Spawn {
                    generation: generation + 1,
                },
            );
        }
        // A real crash still counts: three restarts in a minute, then it stays down.
        for _ in 0..AUTO_RESTART_LIMIT {
            let generation = machine.generation();
            machine.apply(Event::Ready { generation }, T0).unwrap();
            machine.apply(exited(generation, 1), T0).unwrap();
            assert!(matches!(
                machine.state(),
                ServiceState::Crashed {
                    will_restart: true,
                    ..
                }
            ));
            machine
                .apply(Event::AutoRestart { generation }, T0)
                .unwrap();
        }
        let generation = machine.generation();
        machine.apply(Event::Ready { generation }, T0).unwrap();
        machine.apply(exited(generation, 1), T0).unwrap();
        assert!(matches!(
            machine.state(),
            ServiceState::Crashed {
                will_restart: false,
                ..
            }
        ));
    }

    #[test]
    fn a_clean_exit_is_a_crash_without_the_worker_rule() {
        let mut machine = running(true);
        machine.apply(exited(1, 0), T0).unwrap();
        assert!(matches!(
            machine.state(),
            ServiceState::Crashed {
                reason: CrashReason::UnexpectedExit,
                ..
            }
        ));
        // A worker that ends cleanly while it starts is a crash too.
        let mut machine = ServiceMachine::new(true).restarting_after_clean_exit();
        machine.apply(Event::Start, T0).unwrap();
        machine.apply(exited(1, 0), T0).unwrap();
        assert_eq!(machine.state().kind(), StateKind::Crashed);
    }
}
