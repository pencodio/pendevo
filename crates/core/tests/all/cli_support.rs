//! Helpers shared by the real tests that run the `pendevo` command (`real_cli`,
//! `real_update`): a test copy of PenDevo, running `pendevo-cli.exe` as a terminal would, and
//! finding or ending the PenDevo it opened.

#![allow(
    dead_code,
    reason = "each test file uses only part of the shared helpers"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use pendevo_core::command_pipe::client::{ClientError, connect_to};
use pendevo_core::command_pipe::pipe_name;
use pendevo_core::command_pipe::protocol::{Answer, Hello, Request};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{
    CommandLine, Job, SpawnRequest, Window, open_process, spawn, terminate_process,
};
use pendevo_core::ports::Port;
use pendevo_core::settings::{CloseAction, Settings};
use serde_json::Value;

/// Runs a test copy's `pendevo-cli.exe` as a terminal would, and ends the PenDevo it opened
/// when dropped: every run is in one job that kills what is left in it, and the app is also
/// ended by its process ID, in case it left the job.
pub struct Cli {
    exe: PathBuf,
    job: Job,
    /// The folder the output logs of the runs go to.
    log_folder: PathBuf,
    /// The opened app's process ID, once known; without it the app is found on the pipe.
    pub app_pid: Option<u32>,
    runs: AtomicU32,
}

/// What one run printed (stdout and stderr together) and its exit code.
pub struct Ran {
    pub code: u32,
    pub output: String,
}

impl Ran {
    /// Reads the output as the one JSON document of `--json`.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.output)
            .unwrap_or_else(|error| panic!("not one JSON document ({error}):\n{}", self.output))
    }
}

impl Cli {
    /// Returns the runner of the `pendevo-cli.exe` in a test copy's folder.
    ///
    /// * `app_root` - the test copy's folder; the run logs go there too.
    pub fn new(app_root: &Path) -> Cli {
        Cli {
            exe: app_root.join("pendevo-cli.exe"),
            job: Job::new().unwrap(),
            log_folder: app_root.to_path_buf(),
            app_pid: None,
            runs: AtomicU32::new(0),
        }
    }

    /// Runs the command in a folder and waits for it up to five minutes.
    ///
    /// * `arguments` - the arguments after the program name.
    /// * `folder` - the current folder.
    ///
    /// Returns the exit code and the output.
    pub fn run(&self, arguments: &[&str], folder: &Path) -> Ran {
        self.run_for(arguments, folder, Duration::from_secs(300))
    }

    /// Runs the command in a folder and waits for it as long as given.
    ///
    /// * `arguments` - the arguments after the program name.
    /// * `folder` - the current folder.
    /// * `wait` - how long it may take.
    ///
    /// Returns the exit code and the output.
    pub fn run_for(&self, arguments: &[&str], folder: &Path, wait: Duration) -> Ran {
        let run = self.runs.fetch_add(1, Ordering::SeqCst);
        let log = self.log_folder.join(format!("cli-run-{run}.log"));
        let _ = std::fs::remove_file(&log);
        let child = spawn(&SpawnRequest {
            program: self.exe.clone(),
            command_line: CommandLine::Arguments(arguments.iter().map(OsString::from).collect()),
            working_dir: folder.to_path_buf(),
            environment: terminal_environment(),
            output_log: Some(log.clone()),
            job: &self.job,
            window: Window::Hidden,
        })
        .unwrap();
        let code = child.wait(Some(wait)).unwrap().unwrap_or_else(|| {
            panic!(
                "pendevo {} did not end in {} s",
                arguments.join(" "),
                wait.as_secs()
            )
        });
        let output = std::fs::read_to_string(&log).unwrap_or_default();
        println!(
            "> pendevo {} (in {}, exit {code})\n{}",
            arguments.join(" "),
            folder.display(),
            output.trim_end()
        );
        Ran { code, output }
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let pid = self
            .app_pid
            .or_else(|| running_app().map(|hello| hello.pid));
        if let Some(pid) = pid {
            let _ = terminate_process(pid, 1);
            if let Ok(Some(process)) = open_process(pid) {
                let _ = process.wait(Some(Duration::from_secs(10)));
            }
        }
        let _ = self.job.terminate(1);
    }
}

/// The environment of a terminal: the variables Windows programs need, without
/// `PENDEVO_HOME`.
pub fn terminal_environment() -> Vec<(OsString, OsString)> {
    let mut environment = Vec::new();
    for name in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "ComSpec",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "USERNAME",
        "USERDOMAIN",
        "COMPUTERNAME",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    environment
}

/// Returns the hello of the PenDevo that serves this user's command pipe, if one does.
pub fn running_app() -> Option<Hello> {
    let pipe = pipe_name().ok()?;
    match connect_to(&pipe).and_then(|mut connection| connection.send(&Request::Hello)) {
        Ok(Answer::Hello(hello)) => Some(hello),
        _ => None,
    }
}

/// Stops the test when `PENDEVO_HOME` is set or a PenDevo already serves the command pipe:
/// the test opens its own PenDevo, and only one can run.
pub fn refuse_a_running_pendevo() {
    assert!(
        std::env::var_os("PENDEVO_HOME").is_none(),
        "PENDEVO_HOME is set: the app would use that data folder. Unset it to run this test."
    );
    match connect_to(&pipe_name().unwrap()) {
        Err(ClientError::NotRunning) => {}
        _ => panic!(
            "A PenDevo is running. Quit it (tray icon > Quit PenDevo) before running this \
             test: the test opens its own PenDevo, and only one can run."
        ),
    }
}

/// Empties a test copy's folder and makes its data folders again. A `bin` junction is
/// removed first, so removing the old copy never reaches the shared builds it points at.
///
/// * `root` - the test copy's folder.
///
/// Returns the copy's folders.
pub fn fresh_app_folder(root: &Path) -> Paths {
    let paths = Paths::at(root);
    if paths.bin().exists() {
        std::fs::remove_dir(paths.bin()).unwrap();
    }
    // The programs a failed test left running may take a moment to end and let go of files.
    let started = Instant::now();
    while root.exists() {
        match std::fs::remove_dir_all(root) {
            Ok(()) => break,
            Err(error) if started.elapsed() > Duration::from_secs(20) => {
                panic!("{} cannot be removed: {error}", root.display())
            }
            Err(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
    paths.create_folders().unwrap();
    paths
}

/// Returns the settings of a test copy: the Web proxy on the given ports, off the owner's,
/// nothing else started or restarted when the app opens, and closing the window quits.
///
/// * `proxy_port` - the Web proxy's HTTP port.
/// * `proxy_https_port` - its HTTPS port.
pub fn test_settings(proxy_port: u16, proxy_https_port: u16) -> Settings {
    let mut settings = Settings::default();
    settings.proxy.port = Port(proxy_port);
    settings.proxy.https_port = Port(proxy_https_port);
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.close_action = CloseAction::Quit;
    settings
}
