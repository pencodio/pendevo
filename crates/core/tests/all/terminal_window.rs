//! Run in a terminal window (spec milestone 7, step 7.7c4b): a shell in its own console
//! window, Crashed when the command fails, Stopped when the window closes. These tests open
//! real console windows for a moment, so they only run when asked:
//! `cargo test -p pendevo-core --test all terminal_window:: -- --ignored`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pendevo_core::platform::windows::CommandLine;
use pendevo_core::power::SleepAwareClock;
use pendevo_core::process::state::{ServiceState, StateKind};
use pendevo_core::process::supervisor::{Service, ServiceSpec, TerminalRun};
use pendevo_core::runtime::env::Environment;
use pendevo_core::runtime::terminal::{Shell, WindowRun, auto_shell, window_arguments};

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("pendevo-window-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn service(shell: &Shell, folder: &Path, line: &str, keep_open: bool) -> Arc<Service> {
    let exit_file = folder.join("app.exit");
    let run = WindowRun {
        title: "PenDevo · test · app",
        line,
        folder,
        exit_file: &exit_file,
        keep_open,
    };
    let command_line: CommandLine = window_arguments(shell, &run, &folder.join("app.cmd")).unwrap();
    let spec = ServiceSpec {
        name: "app (test)".to_owned(),
        program: shell.program.clone(),
        command_line,
        working_dir: folder.to_path_buf(),
        environment: Environment::from_system().to_list(),
        log_file: folder.join("app.log"),
        ports: Vec::new(),
        ipv6_optional: false,
        ready_port: None,
        start_timeout: Duration::from_secs(10),
        auto_restart: false,
        slow_start: false,
        graceful_stop: None,
        terminal: Some(TerminalRun {
            exit_file,
            keep_open,
            title: "PenDevo · test · app".to_owned(),
            shell: shell.label().to_owned(),
        }),
    };
    Service::new(spec, Arc::new(SleepAwareClock::new()))
}

fn wait_for(service: &Service, kind: StateKind) -> ServiceState {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let state = service.status().state;
        if state.kind() == kind {
            return state;
        }
        assert!(
            Instant::now() < deadline,
            "still {state:?}, wanted {kind:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn shells() -> Vec<Shell> {
    let mut list = vec![auto_shell()];
    let cmd =
        pendevo_core::runtime::terminal::pick_shell(pendevo_core::settings::TerminalChoice::Cmd).0;
    list.push(cmd);
    list
}

#[test]
#[ignore = "opens console windows"]
fn a_failing_command_crashes_and_a_clean_one_stops() {
    for shell in shells() {
        let folder = folder("exit");
        let failing = service(&shell, &folder, "cmd /d /c exit 3", false);
        failing.start().unwrap();
        match wait_for(&failing, StateKind::Crashed) {
            ServiceState::Crashed { exit_code, .. } => assert_eq!(exit_code, Some(3), "{shell:?}"),
            other => unreachable!("{other:?}"),
        }

        let clean = service(&shell, &folder, "cmd /d /c exit 0", false);
        clean.start().unwrap();
        // Running once started (no port), then Stopped when the window closes.
        wait_for(&clean, StateKind::Stopped);
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
#[ignore = "opens console windows"]
fn a_window_kept_open_shows_the_crash_until_stop_closes_it() {
    for shell in shells() {
        let folder = folder("keep");
        let failing = service(&shell, &folder, "cmd /d /c exit 5", true);
        failing.start().unwrap();
        match wait_for(&failing, StateKind::Crashed) {
            ServiceState::Crashed { exit_code, .. } => assert_eq!(exit_code, Some(5), "{shell:?}"),
            other => unreachable!("{other:?}"),
        }
        // The shell is still open on the error.
        assert!(failing.process_count().is_some(), "{shell:?}");
        failing.stop().unwrap();
        wait_for(&failing, StateKind::Stopped);
        std::thread::sleep(Duration::from_millis(500));
        assert!(failing.process_count().is_none(), "{shell:?}");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
