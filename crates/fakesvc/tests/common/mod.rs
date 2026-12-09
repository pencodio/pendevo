//! Helpers shared by the integration tests.

#![allow(
    dead_code,
    reason = "each test file uses only part of the shared helpers"
)]

use std::ffi::OsString;

use pendevo_core::platform::windows::{ChildProcess, open_process};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Path of the `fakesvc` binary.
///
/// These tests live in the `fakesvc` crate so that Cargo builds the current `fakesvc.exe`
/// before running them; `cargo test --workspace` alone does not rebuild another crate's binary.
pub fn fakesvc() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fakesvc"))
}

/// A fresh, empty folder for one test under Cargo's target temp folder.
pub fn temp_dir(test_name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{test_name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp dir");
    path
}

/// The minimal environment a Windows program needs, plus the given variables.
pub fn base_environment(extra: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    let mut environment = Vec::new();
    for name in ["SystemRoot", "SystemDrive", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    for (name, value) in extra {
        environment.push((OsString::from(name), OsString::from(value)));
    }
    environment
}

/// Converts string arguments for `CommandLine::Arguments`.
pub fn args(list: &[&str]) -> Vec<OsString> {
    let mut arguments = Vec::new();
    for argument in list {
        arguments.push(OsString::from(argument));
    }
    arguments
}

/// Waits until a pid file holds `count` PIDs and returns them.
pub fn wait_for_pids(path: &Path, count: usize, timeout: Duration) -> Vec<u32> {
    let started = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            let mut pids = Vec::new();
            for line in text.lines() {
                if let Ok(pid) = line.trim().parse::<u32>() {
                    pids.push(pid);
                }
            }
            if pids.len() >= count {
                return pids;
            }
        }
        assert!(
            started.elapsed() < timeout,
            "{} did not get {count} PIDs within {timeout:?}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until a file contains `needle` and returns the file's text.
pub fn wait_for_text(path: &Path, needle: &str, timeout: Duration) -> String {
    let started = Instant::now();
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.contains(needle) {
            return text;
        }
        assert!(
            started.elapsed() < timeout,
            "{} did not contain {needle:?} within {timeout:?}; it has:\n{text}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Opens a handle to each process, so a later check is not fooled by Windows giving a PID to
/// a new process (tests running in parallel start many processes).
pub fn open_processes(pids: &[u32]) -> Vec<ChildProcess> {
    let mut processes = Vec::new();
    for pid in pids {
        let process = open_process(*pid)
            .expect("open process")
            .unwrap_or_else(|| panic!("PID {pid} is not running"));
        processes.push(process);
    }
    processes
}

/// Asserts that every process exits within the timeout.
pub fn assert_all_exit(processes: &[ChildProcess], timeout: Duration) {
    for process in processes {
        let exit = process.wait(Some(timeout)).expect("wait for process");
        assert!(
            exit.is_some(),
            "PID {} still running after {timeout:?}",
            process.pid()
        );
    }
}
