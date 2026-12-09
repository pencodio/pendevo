//! Milestone 1: `platform::windows` with Job Objects and the `CreateProcessW` wrapper,
//! tested against `fakesvc`.
//!
//! Done when: grandchildren die on stop, and killing the test runner leaves no child process.

#![cfg(windows)]
// Test code: failing loudly is the point.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

mod common;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::{
    args, assert_all_exit, base_environment, fakesvc, open_processes, temp_dir, wait_for_pids,
    wait_for_text,
};
use pendevo_core::platform::windows::{
    ChildProcess, CommandLine, Job, SpawnRequest, Window, process_identity, process_is_running,
    spawn,
};

const TIMEOUT: Duration = Duration::from_secs(10);

/// Starts fakesvc hidden in `job`, writing to `<dir>\\out.log`.
fn start_fakesvc(job: &Job, dir: &Path, flags: &[&str]) -> ChildProcess {
    let request = SpawnRequest {
        program: fakesvc(),
        command_line: CommandLine::Arguments(args(flags)),
        working_dir: dir.to_path_buf(),
        environment: base_environment(&[]),
        output_log: Some(dir.join("out.log")),
        job,
        window: Window::Hidden,
    };
    spawn(&request).expect("spawn fakesvc")
}

#[test]
fn stdout_and_stderr_go_to_the_log_file() {
    let dir = temp_dir("log");
    let job = Job::new().unwrap();
    let child = start_fakesvc(&job, &dir, &["--print", "3", "--exit-after", "0"]);
    assert_eq!(child.wait(Some(TIMEOUT)).unwrap(), Some(0));
    let log = std::fs::read_to_string(dir.join("out.log")).unwrap();
    for line in ["out 1", "out 3", "err 1", "err 3"] {
        assert!(log.contains(line), "missing {line:?} in log:\n{log}");
    }
}

#[test]
fn log_file_is_appended_not_replaced() {
    let dir = temp_dir("append");
    std::fs::write(dir.join("out.log"), "earlier run\n").unwrap();
    let job = Job::new().unwrap();
    let child = start_fakesvc(&job, &dir, &["--print", "1", "--exit-after", "0"]);
    child.wait(Some(TIMEOUT)).unwrap();
    let log = std::fs::read_to_string(dir.join("out.log")).unwrap();
    assert!(log.starts_with("earlier run\n"), "log was replaced:\n{log}");
    assert!(log.contains("out 1"));
}

#[test]
fn exit_code_is_reported() {
    let dir = temp_dir("exit-code");
    let job = Job::new().unwrap();
    let child = start_fakesvc(&job, &dir, &["--exit-after", "50", "--code", "7"]);
    assert_eq!(child.wait(Some(TIMEOUT)).unwrap(), Some(7));

    let crashed = start_fakesvc(&job, &dir, &["--crash-on-start"]);
    assert_eq!(crashed.wait(Some(TIMEOUT)).unwrap(), Some(3));
}

#[test]
fn wait_times_out_while_running() {
    let dir = temp_dir("wait-timeout");
    let job = Job::new().unwrap();
    let child = start_fakesvc(&job, &dir, &[]);
    assert_eq!(child.wait(Some(Duration::from_millis(100))).unwrap(), None);
    job.terminate(1).unwrap();
    assert_eq!(child.wait(Some(TIMEOUT)).unwrap(), Some(1));
}

#[test]
fn environment_is_exactly_what_was_given() {
    let dir = temp_dir("env");
    let job = Job::new().unwrap();
    let request = SpawnRequest {
        program: fakesvc(),
        command_line: CommandLine::Arguments(args(&[
            "--print-env",
            "PENDEVO_TEST",
            "--print-env",
            "PATH",
            "--exit-after",
            "0",
        ])),
        working_dir: dir.clone(),
        environment: base_environment(&[("PENDEVO_TEST", "xin chào")]),
        output_log: Some(dir.join("out.log")),
        job: &job,
        window: Window::Hidden,
    };
    let child = spawn(&request).unwrap();
    child.wait(Some(TIMEOUT)).unwrap();
    let log = std::fs::read_to_string(dir.join("out.log")).unwrap();
    assert!(log.contains("PENDEVO_TEST=xin chào"), "log:\n{log}");
    // PATH is in the test runner's environment but was not given, so the child must not have it.
    assert!(log.contains("PATH=<unset>"), "log:\n{log}");
}

#[test]
fn arguments_reach_the_child_unchanged() {
    let dir = temp_dir("args");
    let job = Job::new().unwrap();
    let tricky = [
        "plain",
        "with space",
        r#"say "hi""#,
        r"trailing\",
        "",
        "xin chào",
    ];
    let mut flags = vec!["--echo-args"];
    flags.extend(tricky);
    let child = start_fakesvc(&job, &dir, &flags);
    child.wait(Some(TIMEOUT)).unwrap();
    let log = std::fs::read_to_string(dir.join("out.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines, tricky, "log:\n{log}");
}

#[test]
fn raw_command_line_runs_through_cmd() {
    let dir = temp_dir("cmd");
    let job = Job::new().unwrap();
    let system_root = std::env::var_os("SystemRoot").unwrap();
    let request = SpawnRequest {
        program: PathBuf::from(system_root).join(r"System32\cmd.exe"),
        command_line: CommandLine::Raw(OsString::from(
            r#"/D /S /C "echo hello from cmd & exit 4""#,
        )),
        working_dir: dir.clone(),
        environment: base_environment(&[]),
        output_log: Some(dir.join("out.log")),
        job: &job,
        window: Window::Hidden,
    };
    let child = spawn(&request).unwrap();
    assert_eq!(child.wait(Some(TIMEOUT)).unwrap(), Some(4));
    wait_for_text(&dir.join("out.log"), "hello from cmd", TIMEOUT);
}

#[test]
fn missing_program_is_an_error() {
    let dir = temp_dir("missing");
    let job = Job::new().unwrap();
    let request = SpawnRequest {
        program: dir.join("does-not-exist.exe"),
        command_line: CommandLine::Arguments(Vec::new()),
        working_dir: dir.clone(),
        environment: base_environment(&[]),
        output_log: Some(dir.join("out.log")),
        job: &job,
        window: Window::Hidden,
    };
    assert!(spawn(&request).is_err());
}

#[test]
fn grandchildren_die_when_the_job_is_terminated() {
    let dir = temp_dir("terminate");
    let job = Job::new().unwrap();
    let _child = start_fakesvc(&job, &dir, &["--children", "3", "--pid-file", "pids.txt"]);
    let pids = wait_for_pids(&dir.join("pids.txt"), 4, TIMEOUT);
    let processes = open_processes(&pids);
    for pid in &pids {
        assert!(
            process_is_running(*pid).unwrap(),
            "PID {pid} should be running"
        );
    }
    // fakesvc, its 3 children, and the hidden console host (conhost.exe) Windows starts for
    // a console program, which also joins the job.
    assert!(job.active_process_count().unwrap() >= 4);

    job.terminate(1).unwrap();
    assert!(job.wait_until_empty(TIMEOUT).unwrap());
    assert_all_exit(&processes, TIMEOUT);
}

#[test]
fn grandchildren_die_when_the_job_handle_closes() {
    let dir = temp_dir("close");
    let job = Job::new().unwrap();
    let _child = start_fakesvc(&job, &dir, &["--children", "2", "--pid-file", "pids.txt"]);
    let pids = wait_for_pids(&dir.join("pids.txt"), 3, TIMEOUT);
    let processes = open_processes(&pids);
    drop(job);
    assert_all_exit(&processes, TIMEOUT);
}

/// Simulates PenDevo being killed: a `fakesvc --supervise` process creates a job and starts
/// a tree in it, then the test kills the supervisor. Kill-on-close must take the tree down.
/// This also proves the job handle was not inherited: a child holding a copy would keep the
/// job open and the tree alive.
#[test]
fn killing_the_supervisor_leaves_no_child() {
    let dir = temp_dir("supervisor");
    let pid_file = dir.join("pids.txt");
    let mut supervisor = Command::new(fakesvc())
        .current_dir(&dir)
        .arg("--supervise")
        .arg("--children")
        .arg("2")
        .arg("--pid-file")
        .arg(&pid_file)
        .spawn()
        .unwrap();
    let pids = wait_for_pids(&pid_file, 3, TIMEOUT);
    let processes = open_processes(&pids);
    for pid in &pids {
        assert!(
            process_is_running(*pid).unwrap(),
            "PID {pid} should be running"
        );
    }

    supervisor.kill().unwrap();
    supervisor.wait().unwrap();
    assert_all_exit(&processes, TIMEOUT);
}

#[test]
fn separate_jobs_are_independent() {
    let dir = temp_dir("independent");
    let first_job = Job::new().unwrap();
    let second_job = Job::new().unwrap();
    let first = start_fakesvc(&first_job, &dir, &[]);
    let second = start_fakesvc(&second_job, &dir, &[]);

    first_job.terminate(1).unwrap();
    assert_eq!(first.wait(Some(TIMEOUT)).unwrap(), Some(1));
    assert!(
        process_is_running(second.pid()).unwrap(),
        "the other job's process was killed"
    );
    second_job.terminate(1).unwrap();
}

#[test]
fn a_running_tree_moves_into_a_new_job_and_keeps_its_identity() {
    let dir = temp_dir("adopt");
    let pid_file = dir.join("pids.txt");
    // A job without kill-on-close stands in for a process left from an earlier session.
    let lasting = Job::new_lasting().unwrap();
    let root = start_fakesvc(
        &lasting,
        &dir,
        &["--children", "2", "--pid-file", &pid_file.to_string_lossy()],
    );
    let pids = wait_for_pids(&pid_file, 3, TIMEOUT);
    let processes = open_processes(&pids);

    let identity = process_identity(root.pid()).unwrap();
    assert!(identity.created > 0);
    assert_eq!(
        identity.program.file_name().unwrap().to_ascii_lowercase(),
        fakesvc().file_name().unwrap().to_ascii_lowercase()
    );
    assert_eq!(process_identity(root.pid()).unwrap(), identity, "stable");

    let adopted = Job::new().unwrap();
    for pid in &pids {
        adopted.add_process(*pid).unwrap();
    }
    assert_eq!(adopted.active_process_count().unwrap(), 3);
    drop(lasting);
    // Closing the new job kills the whole tree, as for a process PenDevo started.
    drop(adopted);
    assert_all_exit(&processes, TIMEOUT);
}
