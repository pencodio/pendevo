//! Helpers shared by the integration tests.

#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Path of the `fakesvc` binary built in the same target profile folder as this test.
///
/// `cargo test --workspace` builds it before any test runs. Running only this crate's tests
/// needs `cargo build -p fakesvc` first. The test executable may sit a few folders below
/// the profile folder (`target\debug\deps\` or `target\debug\build\...\`), so the
/// folders above it are searched.
pub fn fakesvc() -> PathBuf {
    let test_exe = std::env::current_exe().expect("test executable path");
    for folder in test_exe.ancestors().skip(1) {
        let candidate = folder.join("fakesvc.exe");
        if candidate.is_file() {
            return candidate;
        }
    }
    panic!(
        "fakesvc.exe not found above {}: run cargo test --workspace, or cargo build -p fakesvc first",
        test_exe.display()
    );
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
