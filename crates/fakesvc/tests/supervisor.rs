//! Supervisor tests with `fakesvc` (spec: "Testing strategy", milestone 2: double start, stop
//! during start, crash loop stops after 3).

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

mod common;

use std::net::TcpListener;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::{
    args, assert_all_exit, base_environment, fakesvc, open_processes, temp_dir, wait_for_pids,
};
use pendevo_core::platform::windows::{CommandLine, process_is_running};
use pendevo_core::ports::{self, Port};
use pendevo_core::power::{Clock, SleepAwareClock};
use pendevo_core::process::state::{CrashReason, Illegal, ServiceState, StateKind};
use pendevo_core::process::supervisor::{GracefulStop, Service, ServiceSpec, ServiceStatus};

/// Returns a free port that no other test of this run gets.
///
/// The port comes from a block outside the TCP dynamic port range. A port from that range
/// (one bound to port 0 and let go) can be taken again at any moment: by the local end of a
/// connection another test makes, or by another test that binds port 0. The service would
/// then find its port busy and fail to start.
fn free_port() -> Port {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let block = test_port_block();
    let size = block.end - block.start;
    // Two test runs at once start at different places in the block.
    let offset = std::process::id().wrapping_mul(7919) % size;
    loop {
        let index = NEXT.fetch_add(1, Ordering::SeqCst);
        assert!(index < size, "no free test port left");
        let port = Port(u16::try_from(block.start + (offset + index) % size).unwrap());
        if ports::is_free(port) {
            return port;
        }
    }
}

/// Returns the block of ports the tests use: the first one of a few that lies outside the
/// TCP dynamic port range of this computer.
fn test_port_block() -> Range<u32> {
    static BLOCK: OnceLock<Range<u32>> = OnceLock::new();
    BLOCK
        .get_or_init(|| {
            let dynamic = dynamic_port_range();
            [
                20_000..30_000,
                30_000..40_000,
                40_000..49_000,
                2_000..12_000,
            ]
            .into_iter()
            .find(|block| block.end <= dynamic.start || block.start >= dynamic.end)
            .expect("every test port block lies in the dynamic port range")
        })
        .clone()
}

/// Returns the TCP dynamic port range, read from `netsh`, or the Windows default when it
/// cannot be read.
fn dynamic_port_range() -> Range<u32> {
    let default = 49_152..65_536;
    let Ok(output) = std::process::Command::new("netsh")
        .args(["int", "ipv4", "show", "dynamicport", "tcp"])
        .output()
    else {
        return default;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let numbers: Vec<u32> = text
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter_map(|(_, value)| value.trim().parse().ok())
        .collect();
    match numbers.as_slice() {
        [start, count] => *start..start + count,
        _ => default,
    }
}

/// A fakesvc service that listens on `port` with the extra flags.
fn spec(folder: &Path, port: Port, flags: &[&str], auto_restart: bool) -> ServiceSpec {
    let port_text = port.0.to_string();
    let mut all_flags = vec!["--listen", port_text.as_str()];
    all_flags.extend_from_slice(flags);
    ServiceSpec {
        name: "fakesvc".to_owned(),
        program: fakesvc(),
        command_line: CommandLine::Arguments(args(&all_flags)),
        working_dir: folder.to_path_buf(),
        environment: base_environment(&[]),
        log_file: folder.join("logs").join("fakesvc.log"),
        ports: vec![port],
        ipv6_optional: false,
        ready_port: Some(port),
        start_timeout: Duration::from_secs(10),
        auto_restart,
        slow_start: false,
        graceful_stop: None,
        terminal: None,
    }
}

fn service(spec: ServiceSpec) -> Arc<Service> {
    Service::new(spec, Arc::new(SleepAwareClock::new()))
}

/// Waits until the service's status matches.
fn wait_for_status(
    service: &Service,
    timeout: Duration,
    check: fn(&ServiceStatus) -> bool,
) -> ServiceStatus {
    let started = Instant::now();
    loop {
        let status = service.status();
        if check(&status) {
            return status;
        }
        assert!(
            started.elapsed() < timeout,
            "status not reached within {timeout:?}: {status:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_until_gone(pid: u32) {
    let started = Instant::now();
    while process_is_running(pid).unwrap() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "PID {pid} still running"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn start_runs_and_stop_frees_the_port() {
    let folder = temp_dir("start-stop");
    let port = free_port();
    let service = service(spec(&folder, port, &[], false));

    let status = service.start().unwrap();
    assert_eq!(status.state, ServiceState::Running);
    assert_eq!(status.generation, 1);
    let process = open_processes(&[status.pid.unwrap()]);
    assert!(ports::accepts_connections(port, Duration::from_secs(1)));

    let status = service.stop().unwrap();
    assert_eq!(status.state, ServiceState::Stopped);
    assert_all_exit(&process, Duration::ZERO);
    assert!(ports::is_free(port));
}

#[test]
fn double_start_spawns_one_process() {
    let folder = temp_dir("double-start");
    let port = free_port();
    let service = service(spec(&folder, port, &["--listen-delay", "300"], false));

    let first = Arc::clone(&service);
    let second = Arc::clone(&service);
    let first_thread = std::thread::spawn(move || first.start());
    let second_thread = std::thread::spawn(move || second.start());
    first_thread.join().unwrap().unwrap();
    second_thread.join().unwrap().unwrap();

    let status = wait_for_status(&service, Duration::from_secs(10), |status| {
        status.state == ServiceState::Running
    });
    assert_eq!(
        status.generation, 1,
        "the second start must not spawn again"
    );
    service.stop().unwrap();
}

#[test]
fn stop_during_start_stops_and_never_runs() {
    let folder = temp_dir("stop-during-start");
    let port = free_port();
    // The ready port never opens and the clock stands still, so the start waits until the
    // stop, however slow the machine is.
    let mut spec = spec(&folder, port, &[], false);
    spec.ready_port = Some(free_port());
    let clock = Arc::new(ManualClock {
        now_ms: AtomicU64::new(0),
        resumes: AtomicU64::new(0),
        resume_reads: AtomicU64::new(0),
        resume_seen: AtomicBool::new(false),
    });
    let service = Service::new(spec, clock as Arc<dyn Clock>);

    let starter = Arc::clone(&service);
    let start_thread = std::thread::spawn(move || starter.start());
    let status = wait_for_status(&service, Duration::from_secs(5), |status| {
        status.pid.is_some()
    });
    let process = open_processes(&[status.pid.unwrap()]);
    assert_eq!(status.state, ServiceState::Starting);

    assert_eq!(
        service.restart().unwrap_err(),
        Illegal {
            state: StateKind::Starting,
            event: "restart"
        }
    );
    let status = service.stop().unwrap();
    assert_eq!(status.state, ServiceState::Stopped);
    assert_all_exit(&process, Duration::ZERO);

    let after_start = start_thread.join().unwrap().unwrap();
    assert_eq!(after_start.state, ServiceState::Stopped);
    assert_eq!(after_start.generation, 1);
}

#[test]
fn crash_loop_stops_after_three_automatic_restarts() {
    let folder = temp_dir("crash-loop");
    let port = free_port();
    let service = service(spec(&folder, port, &["--crash-on-start"], true));

    service.start().unwrap();
    let status = wait_for_status(&service, Duration::from_secs(20), |status| {
        matches!(
            status.state,
            ServiceState::Crashed {
                will_restart: false,
                ..
            }
        )
    });
    // One start by the user plus three automatic restarts.
    assert_eq!(status.generation, 4);
    match &status.state {
        ServiceState::Crashed {
            reason,
            exit_code,
            log_tail,
            ..
        } => {
            assert_eq!(reason, &CrashReason::ExitedDuringStart);
            assert_eq!(*exit_code, Some(3));
            assert!(
                log_tail
                    .iter()
                    .any(|line| line.contains("crashing on start")),
                "{log_tail:?}"
            );
            assert!(log_tail.len() <= 20);
        }
        other => panic!("expected Crashed, got {other:?}"),
    }

    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(service.status().generation, 4, "no fifth start");
    assert_eq!(service.stop().unwrap().state, ServiceState::Stopped);
}

#[test]
fn unexpected_exit_without_auto_restart_stays_crashed() {
    let folder = temp_dir("unexpected-exit");
    let port = free_port();
    let service = service(spec(
        &folder,
        port,
        &["--exit-after", "500", "--code", "7"],
        false,
    ));

    assert_eq!(service.start().unwrap().state, ServiceState::Running);
    let status = wait_for_status(&service, Duration::from_secs(10), |status| {
        status.state.kind() == StateKind::Crashed
    });
    match status.state {
        ServiceState::Crashed {
            reason,
            exit_code,
            will_restart,
            ..
        } => {
            assert_eq!(reason, CrashReason::UnexpectedExit);
            assert_eq!(exit_code, Some(7));
            assert!(!will_restart);
        }
        other => panic!("expected Crashed, got {other:?}"),
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(service.status().generation, 1);
}

#[test]
fn restart_replaces_the_process() {
    let folder = temp_dir("restart");
    let port = free_port();
    let service = service(spec(&folder, port, &[], false));

    let first = service.start().unwrap();
    let first_pid = first.pid.unwrap();
    let first_process = open_processes(&[first_pid]);
    let second = service.restart().unwrap();
    assert_eq!(second.state, ServiceState::Running);
    assert_eq!(second.generation, 2);
    assert_ne!(second.pid.unwrap(), first_pid);
    assert_all_exit(&first_process, Duration::ZERO);

    // The old process's exit report must not touch the new one.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(service.status().state, ServiceState::Running);
    service.stop().unwrap();
}

#[test]
fn a_port_that_never_opens_is_a_timeout_and_the_process_is_killed() {
    let folder = temp_dir("timeout");
    let port = free_port();
    let mut spec = spec(&folder, port, &["--listen-delay", "30000"], false);
    spec.start_timeout = Duration::from_millis(700);
    let service = service(spec);

    let status = service.start().unwrap();
    assert_eq!(
        status.state,
        ServiceState::Crashed {
            reason: CrashReason::DidNotOpenPort { port },
            exit_code: None,
            log_tail: Vec::new(),
            will_restart: false,
        }
    );
    // The service still holds the crashed process's handle, so its PID cannot be reused yet.
    wait_until_gone(status.pid.unwrap());
}

#[test]
fn a_busy_port_fails_the_start_and_names_the_port() {
    let folder = temp_dir("busy-port");
    let holder = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = Port(holder.local_addr().unwrap().port());
    let service = service(spec(&folder, port, &[], true));

    let status = service.start().unwrap();
    match status.state {
        ServiceState::Crashed {
            reason,
            will_restart,
            ..
        } => {
            assert_eq!(reason, CrashReason::PortBusy { port });
            assert_eq!(reason.to_string(), format!("port {} is in use", port.0));
            assert!(!will_restart);
        }
        other => panic!("expected Crashed, got {other:?}"),
    }
    assert_eq!(status.pid, None, "nothing was started");
}

#[test]
fn a_port_still_held_after_the_kill_stops_the_restart() {
    let folder = temp_dir("port-held");
    let port = free_port();
    let second_port = free_port();
    let mut spec = spec(&folder, port, &[], false);
    spec.ports.push(second_port);
    let service = service(spec);
    assert_eq!(service.start().unwrap().state, ServiceState::Running);

    // Another program takes one of the service's ports while it runs and keeps it after the
    // kill. The stop waits for it (about 5 s), then the start refuses to run on a busy port.
    let _holder = TcpListener::bind(("127.0.0.1", second_port.0)).unwrap();
    let started = Instant::now();
    let status = service.restart().unwrap();
    assert!(
        started.elapsed() >= Duration::from_secs(4),
        "the stop did not wait for the port"
    );
    match status.state {
        ServiceState::Crashed { reason, .. } => {
            assert_eq!(reason, CrashReason::PortBusy { port: second_port })
        }
        other => panic!("expected Crashed, got {other:?}"),
    }
}

#[test]
fn stop_kills_grandchildren() {
    let folder = temp_dir("grandchildren");
    let port = free_port();
    let pid_file = folder.join("pids.txt");
    let pid_text = pid_file.to_string_lossy().into_owned();
    let service = service(spec(
        &folder,
        port,
        &["--children", "2", "--pid-file", &pid_text],
        false,
    ));

    service.start().unwrap();
    let pids = wait_for_pids(&pid_file, 3, Duration::from_secs(10));
    let processes = open_processes(&pids);
    assert_eq!(service.stop().unwrap().state, ServiceState::Stopped);
    // The job reports itself empty a moment before Windows marks the last process as exited,
    // so a short wait is allowed here.
    assert_all_exit(&processes, Duration::from_secs(5));
}

#[test]
fn a_missing_program_is_a_spawn_failure_naming_the_file() {
    let folder = temp_dir("missing-program");
    let port = free_port();
    let mut spec = spec(&folder, port, &[], true);
    spec.program = folder.join("no-such-program.exe");
    let service = service(spec);

    let status = service.start().unwrap();
    match status.state {
        ServiceState::Crashed {
            reason: CrashReason::SpawnFailed { message },
            will_restart,
            ..
        } => {
            assert!(message.contains("no-such-program.exe"), "{message}");
            assert!(!will_restart);
        }
        other => panic!("expected a spawn failure, got {other:?}"),
    }
}

#[test]
fn a_service_without_a_port_runs_once_started() {
    let folder = temp_dir("no-port");
    let mut spec = spec(&folder, free_port(), &[], false);
    spec.command_line = CommandLine::Arguments(args(&["--print-forever", "--interval", "50"]));
    spec.ports = Vec::new();
    spec.ready_port = None;
    let service = service(spec);

    assert_eq!(service.start().unwrap().state, ServiceState::Running);
    assert_eq!(service.stop().unwrap().state, ServiceState::Stopped);
}

/// A clock the test moves by hand, whose resume count it can raise. It notes how often the
/// supervisor read the resume count and whether it has read the raised one.
struct ManualClock {
    now_ms: AtomicU64,
    resumes: AtomicU64,
    resume_reads: AtomicU64,
    resume_seen: AtomicBool,
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_millis(self.now_ms.load(Ordering::SeqCst))
    }

    fn resume_count(&self) -> u64 {
        let resumes = self.resumes.load(Ordering::SeqCst);
        if resumes > 0 {
            self.resume_seen.store(true, Ordering::SeqCst);
        }
        self.resume_reads.fetch_add(1, Ordering::SeqCst);
        resumes
    }
}

/// Waits until a condition holds, for at most 10 s.
fn wait_until(what: &str, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_resume_gives_a_start_its_full_timeout_again() {
    let folder = temp_dir("resume");
    let port = free_port();
    // The ready port opens when the test says so; the clock moves only when the test moves it.
    let ready = free_port();
    let mut spec = spec(&folder, port, &[], false);
    spec.ready_port = Some(ready);
    spec.start_timeout = Duration::from_secs(2);
    let clock = Arc::new(ManualClock {
        now_ms: AtomicU64::new(0),
        resumes: AtomicU64::new(0),
        resume_reads: AtomicU64::new(0),
        resume_seen: AtomicBool::new(false),
    });
    let service = Service::new(spec, Arc::clone(&clock) as Arc<dyn Clock>);

    let starter = Arc::clone(&service);
    let start_thread = std::thread::spawn(move || starter.start());
    // The wait for the ready port has begun once it read the resume count twice.
    wait_until("the wait for the ready port did not begin", || {
        clock.resume_reads.load(Ordering::SeqCst) >= 2
    });
    clock.now_ms.store(1_800, Ordering::SeqCst);
    clock.resumes.fetch_add(1, Ordering::SeqCst);
    wait_until("the resume was not noticed", || {
        clock.resume_seen.load(Ordering::SeqCst)
    });
    // Past the first 2 s timeout, within the one the resume began at 1.8 s.
    clock.now_ms.store(3_000, Ordering::SeqCst);
    let _listener = TcpListener::bind(("127.0.0.1", ready.0)).unwrap();
    let status = start_thread.join().unwrap().unwrap();
    assert_eq!(status.state, ServiceState::Running);
    service.stop().unwrap();
}

/// A graceful stop command for a fakesvc started with `--stop-file <path>`.
fn touch_command(stop_file: &Path, wait: Duration) -> GracefulStop {
    GracefulStop {
        program: fakesvc(),
        command_line: CommandLine::Arguments(args(&["--touch", stop_file.to_str().unwrap()])),
        environment: base_environment(&[]),
        wait,
    }
}

#[test]
fn a_graceful_stop_lets_the_service_exit_by_itself() {
    let folder = temp_dir("graceful");
    let port = free_port();
    let stop_file = folder.join("stop.flag");
    let mut spec = spec(
        &folder,
        port,
        &["--stop-file", stop_file.to_str().unwrap()],
        false,
    );
    spec.graceful_stop = Some(touch_command(&stop_file, Duration::from_secs(10)));
    let log_file = spec.log_file.clone();
    let service = service(spec);

    assert_eq!(service.start().unwrap().state, ServiceState::Running);
    // fakesvc plus the conhost.exe Windows attaches to every console program.
    let count = service.process_count().unwrap();
    assert!((1..=2).contains(&count), "{count}");
    let started = Instant::now();
    assert_eq!(service.stop().unwrap().state, ServiceState::Stopped);
    assert!(started.elapsed() < Duration::from_secs(5));
    let log = std::fs::read_to_string(&log_file).unwrap();
    assert!(log.contains("stopping gracefully"), "{log}");
    assert!(ports::is_free(port));
    assert_eq!(service.process_count(), None);
}

#[test]
fn a_failing_graceful_stop_falls_back_to_the_kill_at_once() {
    let folder = temp_dir("graceful-fails");
    let port = free_port();
    let mut spec = spec(&folder, port, &[], false);
    let mut graceful = touch_command(
        &folder.join("no-such-folder").join("stop.flag"),
        Duration::from_secs(30),
    );
    graceful.wait = Duration::from_secs(30);
    spec.graceful_stop = Some(graceful);
    let service = service(spec);

    assert_eq!(service.start().unwrap().state, ServiceState::Running);
    let started = Instant::now();
    assert_eq!(service.stop().unwrap().state, ServiceState::Stopped);
    // The command failed, so the 30 s wait was skipped.
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert!(ports::is_free(port));
}

#[test]
fn a_patient_stop_during_start_retries_the_graceful_stop_until_the_service_takes_it() {
    let folder = temp_dir("patient-stop-during-start");
    let port = free_port();
    // The stop command can only write its file once this folder exists, like mysqladmin
    // that cannot connect while MySQL is still starting.
    let later = folder.join("later");
    let stop_file = later.join("stop.flag");
    let mut spec = spec(
        &folder,
        port,
        &[
            "--listen-delay",
            "1500",
            "--stop-file",
            stop_file.to_str().unwrap(),
        ],
        false,
    );
    spec.graceful_stop = Some(touch_command(&stop_file, Duration::from_secs(10)));
    let log_file = spec.log_file.clone();
    let service = service(spec);

    let starter = Arc::clone(&service);
    let start_thread = std::thread::spawn(move || starter.start());
    let status = wait_for_status(&service, Duration::from_secs(5), |status| {
        status.pid.is_some()
    });
    assert_eq!(status.state, ServiceState::Starting);
    let maker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        std::fs::create_dir_all(&later).unwrap();
    });
    let started = Instant::now();
    assert_eq!(
        service.stop_patiently().unwrap().state,
        ServiceState::Stopped
    );
    // Stopped gracefully once the command worked, well before the 10 s wait.
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "{:?}",
        started.elapsed()
    );
    let log = std::fs::read_to_string(&log_file).unwrap();
    assert!(log.contains("stopping gracefully"), "{log}");
    assert!(ports::is_free(port));
    // The start gave up as soon as the stop began; it never reached Running.
    let after_start = start_thread.join().unwrap().unwrap();
    assert!(
        matches!(
            after_start.state.kind(),
            StateKind::Stopping | StateKind::Stopped
        ),
        "{after_start:?}"
    );
    maker.join().unwrap();
}

#[test]
fn a_patient_stop_whose_graceful_stop_keeps_failing_kills_after_the_wait() {
    let folder = temp_dir("patient-stop-fails");
    let port = free_port();
    let mut spec = spec(&folder, port, &[], false);
    spec.graceful_stop = Some(touch_command(
        &folder.join("no-such-folder").join("stop.flag"),
        Duration::from_secs(2),
    ));
    let service = service(spec);

    assert_eq!(service.start().unwrap().state, ServiceState::Running);
    let started = Instant::now();
    assert_eq!(
        service.stop_patiently().unwrap().state,
        ServiceState::Stopped
    );
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_secs(2), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
    assert!(ports::is_free(port));
}

#[test]
fn adopt_takes_over_a_running_tree_and_stop_ends_it() {
    let folder = temp_dir("adopt");
    let port = free_port();
    let pid_file = folder.join("pids.txt");
    let flags = ["--children", "1", "--pid-file", pid_file.to_str().unwrap()];
    let spec = spec(&folder, port, &flags, false);
    // A process from an "earlier session": started outside any kill-on-close job.
    let lasting = pendevo_core::platform::windows::Job::new_lasting().unwrap();
    let request = pendevo_core::platform::windows::SpawnRequest {
        program: spec.program.clone(),
        command_line: spec.command_line.clone(),
        working_dir: folder,
        environment: spec.environment.clone(),
        output_log: Some(spec.log_file.clone()),
        job: &lasting,
        window: pendevo_core::platform::windows::Window::Hidden,
    };
    std::fs::create_dir_all(spec.log_file.parent().unwrap()).unwrap();
    let root = pendevo_core::platform::windows::spawn(&request).unwrap();
    let pids = wait_for_pids(&pid_file, 2, Duration::from_secs(10));
    assert!(ports::accepts_connections(port, Duration::from_secs(10)));
    let processes = open_processes(&pids);
    drop(lasting);

    let service = service(spec);
    let status = service.adopt(root.pid()).unwrap();
    assert_eq!(status.state, ServiceState::Running);
    assert_eq!(status.pid, Some(root.pid()));
    assert_eq!(status.generation, 1);
    // The child (and the console host Windows gives each console program) joined the job.
    assert!(service.process_count().unwrap() >= 2);
    assert!(service.adopt(root.pid()).is_err(), "already running");

    let status = service.stop().unwrap();
    assert_eq!(status.state, ServiceState::Stopped);
    assert_all_exit(&processes, Duration::from_secs(5));
    assert!(ports::is_free(port));
}

#[test]
fn an_adopted_process_that_exits_is_a_crash() {
    let folder = temp_dir("adopt-crash");
    let port = free_port();
    let spec = spec(&folder, port, &[], false);
    let lasting = pendevo_core::platform::windows::Job::new_lasting().unwrap();
    let request = pendevo_core::platform::windows::SpawnRequest {
        program: spec.program.clone(),
        command_line: spec.command_line.clone(),
        working_dir: folder.clone(),
        environment: spec.environment.clone(),
        output_log: Some(folder.join("out.log")),
        job: &lasting,
        window: pendevo_core::platform::windows::Window::Hidden,
    };
    let root = pendevo_core::platform::windows::spawn(&request).unwrap();
    assert!(ports::accepts_connections(port, Duration::from_secs(10)));
    let service = service(spec);
    service.adopt(root.pid()).unwrap();
    lasting.terminate(5).unwrap();
    let status = wait_for_status(&service, Duration::from_secs(5), |status| {
        status.state.kind() == StateKind::Crashed
    });
    assert!(matches!(
        status.state,
        ServiceState::Crashed {
            exit_code: Some(5),
            ..
        }
    ));
    assert!(
        service.adopt(std::process::id() + 1_000_000).is_err(),
        "no such process"
    );
}

/// Returns a clock that moves only when the test moves it.
fn manual_clock() -> Arc<ManualClock> {
    Arc::new(ManualClock {
        now_ms: AtomicU64::new(0),
        resumes: AtomicU64::new(0),
        resume_reads: AtomicU64::new(0),
        resume_seen: AtomicBool::new(false),
    })
}

/// A database server as PenDevo runs it (roadmap 36.10): a slow start of 20 minutes, its
/// ready port opened by the test.
///
/// * `folder` - the test folder.
/// * `flags` - extra fakesvc flags.
///
/// Returns the spec and the ready port.
fn slow_spec(folder: &Path, flags: &[&str]) -> (ServiceSpec, Port) {
    let ready = free_port();
    let mut spec = spec(folder, free_port(), flags, false);
    spec.ready_port = Some(ready);
    spec.start_timeout = Duration::from_secs(20 * 60);
    spec.slow_start = true;
    (spec, ready)
}

/// Starts a service on its own thread and waits until the wait for its ready port has begun.
fn start_and_wait_for_the_port_wait(
    service: &Arc<Service>,
    clock: &ManualClock,
) -> std::thread::JoinHandle<Result<ServiceStatus, Illegal>> {
    clock.resume_reads.store(0, Ordering::SeqCst);
    let starter = Arc::clone(service);
    let start_thread = std::thread::spawn(move || starter.start());
    wait_until("the wait for the ready port did not begin", || {
        clock.resume_reads.load(Ordering::SeqCst) >= 2
    });
    start_thread
}

#[test]
fn a_slow_start_stays_starting_while_the_process_is_alive() {
    let folder = temp_dir("slow-start-alive");
    let (spec, ready) = slow_spec(&folder, &[]);
    let clock = manual_clock();
    let service = Service::new(spec, Arc::clone(&clock) as Arc<dyn Clock>);
    let start_thread = start_and_wait_for_the_port_wait(&service, &clock);
    let pid = service.status().pid.unwrap();

    // Past the 40 s that killed a busy MySQL before, and almost at the limit.
    for seconds in [41, 10 * 60, 20 * 60 - 1] {
        clock.now_ms.store(seconds * 1000, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(400));
        let status = service.status();
        assert_eq!(status.state, ServiceState::Starting, "after {seconds} s");
        assert!(process_is_running(pid).unwrap());
    }
    let _listener = TcpListener::bind(("127.0.0.1", ready.0)).unwrap();
    let status = start_thread.join().unwrap().unwrap();
    assert_eq!(status.state, ServiceState::Running);
    assert!(!service.start_timed_out());
    service.stop().unwrap();
}

#[test]
fn a_slow_start_that_runs_out_of_time_is_stopped_not_crashed() {
    let folder = temp_dir("slow-start-limit");
    let (spec, _ready) = slow_spec(&folder, &[]);
    let clock = manual_clock();
    let service = Service::new(spec, Arc::clone(&clock) as Arc<dyn Clock>);
    let start_thread = start_and_wait_for_the_port_wait(&service, &clock);
    let pid = service.status().pid.unwrap();
    let process = open_processes(&[pid]);

    clock.now_ms.store(20 * 60 * 1000, Ordering::SeqCst);
    let status = start_thread.join().unwrap().unwrap();
    assert_eq!(status.state, ServiceState::Stopped);
    assert!(service.start_timed_out());
    assert_all_exit(&process, Duration::ZERO);
    // A new start forgets the time-out.
    let start_thread = start_and_wait_for_the_port_wait(&service, &clock);
    assert!(!service.start_timed_out());
    service.stop().unwrap();
    assert_eq!(
        start_thread.join().unwrap().unwrap().state,
        ServiceState::Stopped
    );
}

#[test]
fn a_slow_start_whose_process_ends_is_a_crash() {
    let folder = temp_dir("slow-start-exit");
    let stop_file = folder.join("exit.flag");
    let (spec, _ready) = slow_spec(&folder, &["--stop-file", stop_file.to_str().unwrap()]);
    let clock = manual_clock();
    let service = Service::new(spec, Arc::clone(&clock) as Arc<dyn Clock>);
    let start_thread = start_and_wait_for_the_port_wait(&service, &clock);

    clock.now_ms.store(5 * 60 * 1000, Ordering::SeqCst);
    std::fs::write(&stop_file, "").unwrap();
    let status = start_thread.join().unwrap().unwrap();
    assert!(
        matches!(
            status.state,
            ServiceState::Crashed {
                reason: CrashReason::ExitedDuringStart,
                ..
            }
        ),
        "{status:?}"
    );
    assert!(!service.start_timed_out());
}

#[test]
fn stop_works_at_any_moment_of_a_long_start_and_leaves_no_process() {
    use pendevo_core::runtime::slow_start::StartControl;

    let folder = temp_dir("slow-start-stop");
    let (spec, _ready) = slow_spec(&folder, &["--children", "2"]);
    let clock = manual_clock();
    let service = Service::new(spec, Arc::clone(&clock) as Arc<dyn Clock>);
    let control = StartControl::new();
    assert!(control.begin(&service));
    let start_thread = start_and_wait_for_the_port_wait(&service, &clock);
    let pid = service.status().pid.unwrap();
    let process = open_processes(&[pid]);

    clock.now_ms.store(12 * 60 * 1000, Ordering::SeqCst);
    let asked = Instant::now();
    control.ask_stop();
    assert!(
        asked.elapsed() < Duration::from_secs(10),
        "the stop took too long"
    );
    let status = start_thread.join().unwrap().unwrap();
    assert_eq!(status.state, ServiceState::Stopped);
    assert!(
        !service.start_timed_out(),
        "a stop by the user is no time-out"
    );
    assert_all_exit(&process, Duration::ZERO);
    // A start that has not begun yet does not begin after Stop.
    assert!(!control.begin(&service));
    control.reset();
    assert!(control.begin(&service));
}

/// Item 4 of roadmap 36.10: one service that is slow to start never holds back another one.
#[test]
fn a_slow_start_never_holds_back_another_service() {
    let folder = temp_dir("slow-start-other");
    let (spec_slow, _ready) = slow_spec(&folder.join("slow"), &[]);
    let clock = manual_clock();
    let slow = Service::new(spec_slow, Arc::clone(&clock) as Arc<dyn Clock>);
    let slow_thread = start_and_wait_for_the_port_wait(&slow, &clock);

    let port = free_port();
    let fast = service(spec(
        &folder.join("fast"),
        port,
        &["--listen-delay", "300"],
        false,
    ));
    let starter = Arc::clone(&fast);
    let fast_thread = std::thread::spawn(move || starter.start());
    let started = Instant::now();
    let status = wait_for_status(&fast, Duration::from_secs(10), |status| {
        status.state == ServiceState::Running
    });
    // Running as soon as its port opened: 300 ms plus a poll, not after the slow one.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(status.state, ServiceState::Running);
    fast_thread.join().unwrap().unwrap();
    // Reading the slow one's state never waits either.
    let read = Instant::now();
    assert_eq!(slow.status().state, ServiceState::Starting);
    assert!(read.elapsed() < Duration::from_millis(200));

    fast.stop().unwrap();
    slow.stop().unwrap();
    assert_eq!(
        slow_thread.join().unwrap().unwrap().state,
        ServiceState::Stopped
    );
}

/// A Redis-like start (roadmap 36.11): the port opens at once, but the server does not answer
/// `PING` yet, as Redis does while it loads a big dump.
fn loading_redis(
    folder: &Path,
) -> (
    Arc<Service>,
    Arc<ManualClock>,
    pendevo_core::paths::Paths,
    pendevo_core::databases::instance::Instance,
) {
    use pendevo_core::databases::instance::{Engine, Instance};

    let port = free_port();
    let mut spec = spec(folder, port, &[], false);
    spec.start_timeout = Duration::from_secs(20 * 60);
    spec.slow_start = true;
    let clock = manual_clock();
    let service = Service::new(spec, Arc::clone(&clock) as Arc<dyn Clock>);
    let instance = Instance {
        pinned_build: None,
        name: "redis-loading".to_owned(),
        engine: Engine::Redis,
        version: "8.2.1".to_owned(),
        port,
        start_on_open: false,
        initialized: true,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    (
        service,
        clock,
        pendevo_core::paths::Paths::at(folder),
        instance,
    )
}

#[test]
fn a_redis_that_loads_its_data_stops_at_the_limit_or_on_stop() {
    use pendevo_core::runtime::RunError;
    use pendevo_core::runtime::redis::start_redis;
    use pendevo_core::runtime::slow_start::StartControl;

    // Stop while Redis loads: no process is left, and it is no error.
    let folder = temp_dir("redis-loading-stop");
    let (service, clock, paths, instance) = loading_redis(&folder);
    let control = StartControl::new();
    let starter = Arc::clone(&service);
    let start_control = Arc::clone(&control);
    let start_clock = Arc::clone(&clock);
    let start_thread = std::thread::spawn(move || {
        start_redis(
            &paths,
            &instance,
            &starter,
            &start_control,
            &*start_clock,
            false,
        )
    });
    wait_until("the port did not open", || {
        service.status().state == ServiceState::Running
    });
    let process = open_processes(&[service.status().pid.unwrap()]);
    clock.now_ms.store(12 * 60 * 1000, Ordering::SeqCst);
    control.ask_stop();
    let result = start_thread.join().unwrap();
    assert!(
        matches!(result, Err(RunError::StoppedDuringStart { .. })),
        "{result:?}"
    );
    assert_all_exit(&process, Duration::from_secs(5));
    assert_eq!(service.status().state, ServiceState::Stopped);

    // Still loading at 20 minutes: stopped, with the reason, never "crashed".
    let folder = temp_dir("redis-loading-limit");
    let (service, clock, paths, instance) = loading_redis(&folder);
    let control = StartControl::new();
    let starter = Arc::clone(&service);
    let start_clock = Arc::clone(&clock);
    let start_thread = std::thread::spawn(move || {
        start_redis(&paths, &instance, &starter, &control, &*start_clock, false)
    });
    wait_until("the port did not open", || {
        service.status().state == ServiceState::Running
    });
    let process = open_processes(&[service.status().pid.unwrap()]);
    clock.now_ms.store(20 * 60 * 1000, Ordering::SeqCst);
    let error = start_thread.join().unwrap().unwrap_err().to_string();
    assert!(
        error.contains("took longer than 20 minutes to start"),
        "{error}"
    );
    assert!(!error.contains("crash"), "{error}");
    assert_all_exit(&process, Duration::from_secs(5));
    assert_eq!(service.status().state, ServiceState::Stopped);
}
