//! Programs that run to their end: dependency installs, `mysqld --initialize-insecure`, the
//! `mysql` client, `nginx -t` and `nginx -s reload`. Each runs in its own Job Object with its
//! output appended to a log file, like a service.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::platform::windows::{
    ChildProcess, CommandLine, Job, SpawnRequest, Window, spawn, spawn_with_input,
};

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
    let job = new_job(command)?;
    let child = spawn(&request(command, &job)).map_err(|source| spawn_error(command, source))?;
    wait_for(command, &job, &child, cancel)
}

/// Runs a command whose stdin is written by `feed` on a thread of its own, and waits for it.
/// `feed` gets the pipe's write end; the command's input ends when `feed` returns (it drops
/// the pipe). A write fails once the command has exited or was stopped, so `feed` should
/// return on the first write error.
///
/// * `command` - what to run.
/// * `cancel` - set to `true` to stop it early.
/// * `feed` - writes the input.
///
/// Returns the exit code.
pub fn run_with_input(
    command: &OneShot,
    cancel: Option<&AtomicBool>,
    feed: Box<dyn FnOnce(std::fs::File) + Send>,
) -> Result<u32, OneShotError> {
    let job = new_job(command)?;
    run_in_job_with_input(command, &job, cancel, feed)
}

/// Runs a command like [`run_with_input`] in a job that holds this one process: the command
/// cannot start any program of its own (a client reading a dump from someone else).
///
/// * `command` - what to run.
/// * `cancel` - set to `true` to stop it early.
/// * `feed` - writes the input.
///
/// Returns the exit code.
pub fn run_alone_with_input(
    command: &OneShot,
    cancel: Option<&AtomicBool>,
    feed: Box<dyn FnOnce(std::fs::File) + Send>,
) -> Result<u32, OneShotError> {
    if let Some(folder) = command.log_file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let job = Job::new_single_process().map_err(|source| spawn_error(command, source))?;
    run_in_job_with_input(command, &job, cancel, feed)
}

/// Starts a command in a job with its input written by `feed`, and waits for it.
///
/// * `command` - what to run.
/// * `job` - the job it runs in.
/// * `cancel` - set to `true` to stop it early.
/// * `feed` - writes the input.
///
/// Returns the exit code.
fn run_in_job_with_input(
    command: &OneShot,
    job: &Job,
    cancel: Option<&AtomicBool>,
    feed: Box<dyn FnOnce(std::fs::File) + Send>,
) -> Result<u32, OneShotError> {
    let (child, input) =
        spawn_with_input(&request(command, job)).map_err(|source| spawn_error(command, source))?;
    let feeder = std::thread::spawn(move || feed(input));
    let result = wait_for(command, job, &child, cancel);
    // The command has ended, so a write still in progress fails and the thread returns.
    let _ = feeder.join();
    result
}

/// Makes the error of a command that could not be started.
///
/// * `command` - the command.
/// * `source` - the OS error.
fn spawn_error(command: &OneShot, source: std::io::Error) -> OneShotError {
    OneShotError::Spawn {
        program: command.program.clone(),
        source,
    }
}

/// Makes the job object the command runs in, and the folder of its log.
///
/// * `command` - the command.
///
/// Returns the job, or the error when it cannot be made.
fn new_job(command: &OneShot) -> Result<Job, OneShotError> {
    if let Some(folder) = command.log_file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    Job::new().map_err(|source| spawn_error(command, source))
}

/// Returns the spawn request of the command: hidden, in the job, with its output in its log.
///
/// * `command` - the command.
/// * `job` - the job it runs in.
fn request<'a>(command: &OneShot, job: &'a Job) -> SpawnRequest<'a> {
    SpawnRequest {
        program: command.program.clone(),
        command_line: command.command_line.clone(),
        working_dir: command.working_dir.clone(),
        environment: command.environment.clone(),
        output_log: Some(command.log_file.clone()),
        job,
        window: Window::Hidden,
    }
}

/// Waits until the command exits, is cancelled or runs out of time.
fn wait_for(
    command: &OneShot,
    job: &Job,
    child: &ChildProcess,
    cancel: Option<&AtomicBool>,
) -> Result<u32, OneShotError> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_log(name: &str) -> PathBuf {
        let log =
            std::env::temp_dir().join(format!("pendevo-oneshot-{name}-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&log);
        log
    }

    fn findstr(log: &Path) -> OneShot {
        let system_root =
            std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from("C:\\Windows"));
        OneShot {
            program: PathBuf::from(system_root)
                .join("System32")
                .join("findstr.exe"),
            command_line: CommandLine::Raw(OsString::from("/R \"^\"")),
            working_dir: std::env::temp_dir(),
            environment: std::env::vars_os().collect(),
            log_file: log.to_path_buf(),
            timeout: Duration::from_secs(30),
        }
    }

    #[test]
    fn a_command_reads_what_the_feeder_writes() {
        use std::io::Write;
        let log = temp_log("input");
        let feed = Box::new(|mut pipe: std::fs::File| {
            let _ = pipe.write_all(b"first line\r\nsecond line\r\n");
        });
        assert_eq!(run_with_input(&findstr(&log), None, feed).unwrap(), 0);
        let output = std::fs::read_to_string(&log).unwrap();
        assert_eq!(output, "first line\r\nsecond line\r\n");
        let _ = std::fs::remove_file(&log);
    }

    /// A command run alone reads its input, but a program it starts is refused.
    #[test]
    fn a_command_run_alone_cannot_start_a_program() {
        use std::io::Write;
        let log = temp_log("alone");
        let feed = Box::new(|mut pipe: std::fs::File| {
            let _ = pipe.write_all(b"only line\r\n");
        });
        assert_eq!(run_alone_with_input(&findstr(&log), None, feed).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "only line\r\n");
        let _ = std::fs::remove_file(&log);

        let marker = std::env::temp_dir().join(format!(
            "pendevo-oneshot-alone-marker-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir(&marker);
        let command = OneShot {
            program: cmd_exe(),
            command_line: CommandLine::Raw(OsString::from("/D /Q")),
            working_dir: std::env::temp_dir(),
            environment: std::env::vars_os().collect(),
            log_file: log.clone(),
            timeout: Duration::from_secs(30),
        };
        // The child makes the marker folder itself; a redirect would be made by the parent.
        let line = format!(
            "\"{}\" /D /C mkdir \"{}\"\r\nexit 0\r\n",
            cmd_exe().display(),
            marker.display()
        );
        let feed = Box::new(move |mut pipe: std::fs::File| {
            let _ = pipe.write_all(line.as_bytes());
        });
        let result = run_alone_with_input(&command, None, feed);
        let output = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(result.is_ok(), "{result:?} {output}");
        assert!(!marker.exists(), "a child process ran: {output}");
        let _ = std::fs::remove_file(&log);
    }

    #[test]
    fn a_cancelled_command_also_stops_its_feeder() {
        let log = temp_log("cancel");
        let cancel = AtomicBool::new(true);
        // The feeder writes until a write fails, which happens once the command is stopped.
        let feed = Box::new(|mut pipe: std::fs::File| {
            use std::io::Write;
            while pipe.write_all(b"more input\r\n").is_ok() {}
        });
        let started = Instant::now();
        let result = run_with_input(&findstr(&log), Some(&cancel), feed);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(matches!(result, Err(OneShotError::Cancelled)));
        let _ = std::fs::remove_file(&log);
    }
}
