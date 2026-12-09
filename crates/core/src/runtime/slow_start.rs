//! Database servers that take long to start (roadmap 36.10): a heavy database can need
//! minutes for crash recovery or to load its buffer pool, and a cold hard disk slows every
//! start. MySQL, MariaDB, PostgreSQL and MongoDB, and since roadmap 36.11 Redis (a big dump to
//! load) and Meilisearch (a big index to open), wait as long as the server process is alive,
//! up to [`DATABASE_START_LIMIT`]; a start that runs out of time is stopped and says so,
//! never "crashed". Stop works at any moment of a start through [`StartControl`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::power::Clock;
use crate::process::state::{ServiceState, StateKind};
use crate::process::supervisor::{Service, ServiceStatus, long_duration};
use crate::runtime::RunError;
use crate::sync::lock;

/// How long a database server may take to start while its process is alive: from the spawn
/// until it accepts connections.
pub const DATABASE_START_LIMIT: Duration = Duration::from_secs(20 * 60);

/// How long a light server may take to open its port while its process is alive: the Web
/// proxy, Mailpit, and a project's php-cgi, web server and app (roadmap milestone 40). They
/// open it in a second or two, but on a slow hard disk that a database is reading at the same
/// time they can need minutes. A process that ends fails at once, as before.
pub const SERVER_START_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Lets Stop reach a database start that runs on another thread, which holds the server's
/// lock for the whole start. The start hands each new server process to it before the
/// supervisor runs it; Stop stops that process, and a start that has not begun yet does not
/// begin.
#[derive(Default)]
pub struct StartControl {
    /// Stop was asked for the current start.
    stop_asked: AtomicBool,
    /// The server process of the current start, once there is one.
    service: Mutex<Option<Arc<Service>>>,
}

impl std::fmt::Debug for StartControl {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StartControl")
            .field("stop_asked", &self.stop_asked())
            .finish()
    }
}

impl StartControl {
    /// Creates a control with no start under way.
    ///
    /// Returns the control, shared by the start and Stop.
    pub fn new() -> Arc<StartControl> {
        Arc::new(StartControl::default())
    }

    /// Forgets an earlier Stop; called before each new start.
    pub fn reset(&self) {
        self.stop_asked.store(false, Ordering::SeqCst);
    }

    /// Returns whether Stop was asked since the last [`StartControl::reset`].
    pub fn stop_asked(&self) -> bool {
        self.stop_asked.load(Ordering::SeqCst)
    }

    /// Records the server process a start is about to run.
    ///
    /// * `service` - the server.
    ///
    /// Returns `false` when Stop was asked already, so the start must not run it.
    pub fn begin(&self, service: &Arc<Service>) -> bool {
        *lock(&self.service) = Some(Arc::clone(service));
        !self.stop_asked()
    }

    /// Asks the current start to stop: its server process is stopped (graceful command,
    /// then the kill), and a start that has not begun its server yet does not begin it.
    /// Blocks until the process has exited.
    pub fn ask_stop(&self) {
        self.stop_asked.store(true, Ordering::SeqCst);
        self.stop_current();
    }

    /// Stops the current server process when it is starting or running. Stop calls it again
    /// until the start has ended, which catches a process spawned just after the first try.
    pub fn stop_current(&self) {
        let service = lock(&self.service).clone();
        let Some(service) = service else {
            return;
        };
        let kind = service.status().state.kind();
        if matches!(kind, StateKind::Starting | StateKind::Running) {
            let _ = service.stop();
        }
    }
}

/// Returns whether a start that began at `since` on `clock` has used up
/// [`DATABASE_START_LIMIT`].
///
/// * `clock` - the server's clock, which stands still while the PC sleeps.
/// * `since` - when the start began on that clock.
pub fn start_limit_passed(clock: &dyn Clock, since: Duration) -> bool {
    clock.now().saturating_sub(since) >= DATABASE_START_LIMIT
}

/// The reason a start that ran out of time gives: "took longer than 20 minutes to start, so
/// PenDevo stopped it".
pub fn took_too_long_reason() -> String {
    format!(
        "took longer than {} to start, so PenDevo stopped it",
        long_duration(DATABASE_START_LIMIT)
    )
}

/// How a database start ended, read from the server's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartEnd {
    /// It accepts connections.
    Ready,
    /// It ran out of time while its process was alive; it is stopped (or is to be stopped).
    TookTooLong,
    /// The user stopped it before it was ready.
    StoppedByUser,
    /// The process ended by itself: the reason, as the supervisor gives it.
    Crashed(String),
}

/// Works out how a database start ended.
///
/// * `state` - the server's state after the start and the readiness check.
/// * `timed_out` - the supervisor stopped it because its port did not open in time.
/// * `ready` - the readiness check (protocol greeting, `pg_isready`, `ping`) passed.
pub fn start_end(state: &ServiceState, timed_out: bool, ready: bool) -> StartEnd {
    match state {
        ServiceState::Running if ready => StartEnd::Ready,
        // Alive, but the readiness check ran out of time.
        ServiceState::Running | ServiceState::Starting => StartEnd::TookTooLong,
        ServiceState::Crashed { reason, .. } => StartEnd::Crashed(reason.to_string()),
        ServiceState::Stopped | ServiceState::Stopping { .. } if timed_out => StartEnd::TookTooLong,
        ServiceState::Stopped | ServiceState::Stopping { .. } => StartEnd::StoppedByUser,
    }
}

/// Turns the end of a database start into its result. A server that is alive but ran out of
/// time is stopped here.
///
/// * `service` - the server.
/// * `ready` - the readiness check passed.
/// * `label` - the server in messages, such as "MySQL 8.4.13 (mysql-8.4)".
/// * `log` - the log the message points to.
///
/// Returns the status once ready, or why it is not.
pub fn finish_start(
    service: &Arc<Service>,
    ready: bool,
    label: String,
    log: PathBuf,
) -> Result<ServiceStatus, RunError> {
    let status = service.status();
    match start_end(&status.state, service.start_timed_out(), ready) {
        StartEnd::Ready => Ok(status),
        StartEnd::TookTooLong => {
            if matches!(
                status.state.kind(),
                StateKind::Starting | StateKind::Running
            ) {
                tracing::warn!(
                    "{label}: not ready after {}; PenDevo stops it",
                    long_duration(DATABASE_START_LIMIT)
                );
                let _ = service.stop();
            }
            Err(RunError::ServiceFailed {
                service: label,
                reason: took_too_long_reason(),
                log,
                log_tail: Vec::new(),
            })
        }
        StartEnd::StoppedByUser => Err(RunError::StoppedDuringStart { service: label }),
        StartEnd::Crashed(reason) => Err(RunError::ServiceFailed {
            service: label,
            reason,
            log,
            log_tail: Vec::new(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::state::CrashReason;

    #[test]
    fn a_start_ends_ready_too_long_stopped_or_crashed() {
        assert_eq!(
            start_end(&ServiceState::Running, false, true),
            StartEnd::Ready
        );
        // Alive past the limit: the greeting never came.
        assert_eq!(
            start_end(&ServiceState::Running, false, false),
            StartEnd::TookTooLong
        );
        // The supervisor stopped it when its port did not open in time.
        assert_eq!(
            start_end(&ServiceState::Stopped, true, false),
            StartEnd::TookTooLong
        );
        // Stopped without a timeout: the user's Stop.
        assert_eq!(
            start_end(&ServiceState::Stopped, false, false),
            StartEnd::StoppedByUser
        );
        assert_eq!(
            start_end(&ServiceState::Stopping { then_start: false }, false, false),
            StartEnd::StoppedByUser
        );
        let crashed = ServiceState::Crashed {
            reason: CrashReason::ExitedDuringStart,
            exit_code: Some(1),
            log_tail: Vec::new(),
            will_restart: false,
        };
        assert_eq!(
            start_end(&crashed, false, false),
            StartEnd::Crashed("exited during start".to_owned())
        );
    }

    #[test]
    fn the_reason_names_the_limit_and_never_says_crashed() {
        let reason = took_too_long_reason();
        assert_eq!(
            reason,
            "took longer than 20 minutes to start, so PenDevo stopped it"
        );
        assert!(!reason.contains("crash"));
    }

    #[test]
    fn the_limit_follows_the_clock() {
        struct Fixed(Duration);
        impl Clock for Fixed {
            fn now(&self) -> Duration {
                self.0
            }
            fn resume_count(&self) -> u64 {
                0
            }
        }
        let since = Duration::from_secs(5);
        assert!(!start_limit_passed(
            &Fixed(since + Duration::from_secs(41)),
            since
        ));
        assert!(!start_limit_passed(
            &Fixed(since + DATABASE_START_LIMIT - Duration::from_secs(1)),
            since
        ));
        assert!(start_limit_passed(
            &Fixed(since + DATABASE_START_LIMIT),
            since
        ));
    }

    /// A clock that moves only when the test moves it, in whole seconds.
    struct HandClock(std::sync::atomic::AtomicU64);

    impl Clock for HandClock {
        fn now(&self) -> Duration {
            Duration::from_secs(self.0.load(Ordering::SeqCst))
        }
        fn resume_count(&self) -> u64 {
            0
        }
    }

    /// A light server as the proxy, Mailpit and a project's servers start it: a port to
    /// open within [`SERVER_START_LIMIT`]. The command never opens it.
    ///
    /// * `case` - names the log file.
    /// * `line` - the command `cmd.exe` runs.
    fn light_server(case: &str, line: &str, clock: &Arc<HandClock>) -> Arc<Service> {
        use crate::process::supervisor::ServiceSpec;
        use crate::runtime::oneshot::{cmd_arguments, cmd_exe};
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = crate::ports::Port(free.local_addr().unwrap().port());
        drop(free);
        let folder = std::env::temp_dir();
        let spec = ServiceSpec {
            name: format!("light server ({case})"),
            program: cmd_exe(),
            command_line: cmd_arguments(line),
            working_dir: folder.clone(),
            environment: std::env::vars_os().collect(),
            log_file: folder.join(format!("pendevo-light-{case}-{}.log", std::process::id())),
            ports: vec![port],
            ipv6_optional: false,
            ready_port: Some(port),
            start_timeout: SERVER_START_LIMIT,
            auto_restart: false,
            slow_start: false,
            graceful_stop: None,
            terminal: None,
        };
        Service::new(spec, Arc::clone(clock) as Arc<dyn Clock>)
    }

    /// Waits until a service is no longer Stopped (its start has spawned the process).
    fn wait_while_stopped(service: &Service) {
        for _ in 0..100 {
            if service.status().state.kind() != StateKind::Stopped {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_light_server_waits_while_alive_up_to_the_limit() {
        let clock = Arc::new(HandClock(std::sync::atomic::AtomicU64::new(0)));
        let service = light_server("alive", "ping -n 60 127.0.0.1 >nul", &clock);
        let starter = Arc::clone(&service);
        let start = std::thread::spawn(move || starter.start());
        wait_while_stopped(&service);

        // Well past the 10 and 15 s of before: still starting.
        clock.0.store(60, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(service.status().state.kind(), StateKind::Starting);
        clock
            .0
            .store(SERVER_START_LIMIT.as_secs() - 1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(service.status().state.kind(), StateKind::Starting);

        // At the limit the start fails: the port never opened.
        clock
            .0
            .store(SERVER_START_LIMIT.as_secs(), Ordering::SeqCst);
        let status = start.join().unwrap().unwrap();
        assert!(
            matches!(
                status.state,
                ServiceState::Crashed {
                    reason: CrashReason::DidNotOpenPort { .. },
                    ..
                }
            ),
            "{:?}",
            status.state
        );
        let _ = service.stop();
    }

    #[test]
    fn a_light_server_that_exits_fails_at_once() {
        let clock = Arc::new(HandClock(std::sync::atomic::AtomicU64::new(0)));
        let service = light_server("exits", "exit 3", &clock);
        let began = std::time::Instant::now();
        let status = service.start().unwrap();
        assert!(began.elapsed() < Duration::from_secs(10));
        match status.state {
            ServiceState::Crashed { exit_code, .. } => assert_eq!(exit_code, Some(3)),
            other => panic!("{other:?}"),
        }
    }
}
