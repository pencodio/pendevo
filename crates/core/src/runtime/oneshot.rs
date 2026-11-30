//! Programs that run to their end: dependency installs, `mysqld --initialize-insecure`, the
//! `mysql` client, `nginx -t` and `nginx -s reload`. Each runs in its own Job Object with its
//! output appended to a log file, like a service.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};

/// How often a running command is checked for cancel and timeout.
const CHECK_INTERVAL: Duration = Duration::from_millis(200);

/// One command to run to its end.
#[derive(Debug, Clone)]
pub struct OneShot {
    pub program: PathBuf,
    pub command_line: CommandLine,
    pub working_dir: PathBuf,
    pub environment: Vec<(OsString, OsString)>,
    /// stdout and stderr are appended here.
    pub log_file: PathBuf,
    /// The command is stopped when it runs longer.
    pub timeout: Duration,
}

/// A command that could not finish.
#[derive(Debug, thiserror::Error)]
pub enum OneShotError {
    #[error("Cannot start {program}: {source}")]
    Spawn {
        program: PathBuf,
        source: std::io::Error,
    },
    #[error("{program} did not finish within {seconds} s and was stopped. See {log}.")]
    TimedOut {
        program: PathBuf,
        seconds: u64,
        log: PathBuf,
    },
    #[error("Cancelled.")]
    Cancelled,
}

/// Returns the full path of `cmd.exe`.
pub fn cmd_exe() -> PathBuf {
    let system_root =
        std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from("C:\\Windows"));
    PathBuf::from(system_root).join("System32").join("cmd.exe")
}

/// Returns the arguments that run a command line through `cmd.exe /D /S /C` (spec: "Shell
/// only when needed"). The line is passed as written, so its quotes are not escaped again.
///
/// * `line` - the command, for example `npm run dev -- -p 3000`.
pub fn cmd_arguments(line: &str) -> CommandLine {
    CommandLine::Raw(OsString::from(format!("/D /S /C \"{line}\"")))
}

/// Runs a command and waits for it.
///
/// * `command` - what to run.
/// * `cancel` - set to `true` to stop it early.
///
/// Returns the exit code.
pub fn run(command: &OneShot, cancel: Option<&AtomicBool>) -> Result<u32, OneShotError> {
    if let Some(folder) = command.log_file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let spawn_error = |source: std::io::Error| OneShotError::Spawn {
        program: command.program.clone(),
        source,
    };
    let job = Job::new().map_err(spawn_error)?;
    let request = SpawnRequest {
        program: command.program.clone(),
        command_line: command.command_line.clone(),
        working_dir: command.working_dir.clone(),
        environment: command.environment.clone(),
        output_log: Some(command.log_file.clone()),
        job: &job,
        window: Window::Hidden,
    };
    let child = spawn(&request).map_err(spawn_error)?;
    let started = Instant::now();
    loop {
        if let Ok(Some(code)) = child.wait(Some(CHECK_INTERVAL)) {
            // Children the command left behind (a dev server started by a script) go too.
            let _ = job.terminate(1);
            return Ok(code);
        }
        if let Some(cancel) = cancel
            && cancel.load(Ordering::SeqCst)
        {
            let _ = job.terminate(1);
            let _ = child.wait(Some(Duration::from_secs(10)));
            return Err(OneShotError::Cancelled);
        }
        if started.elapsed() >= command.timeout {
            let _ = job.terminate(1);
            let _ = child.wait(Some(Duration::from_secs(10)));
            return Err(OneShotError::TimedOut {
                program: command.program.clone(),
                seconds: command.timeout.as_secs(),
                log: command.log_file.clone(),
            });
        }
    }
}

/// Appends a heading line to a log file, so separate runs are easy to tell apart.
///
/// * `log_file` - the file.
/// * `text` - the heading.
pub fn write_heading(log_file: &Path, text: &str) {
    use std::io::Write;
    if let Some(folder) = log_file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_file)
    {
        let _ = writeln!(file, "── {text} ──");
    }
}
