//! Opening PenDevo for the `pendevo` command (roadmap 22.2): find `pendevo.exe`, start it
//! hidden in the tray on its own, and wait until it has loaded.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::command_pipe::client::{ClientError, connect_to};
use crate::command_pipe::protocol::{Answer, Hello, Request};
use crate::platform::windows::{ChildProcess, start_on_its_own};

/// The app's file name.
pub const APP_FILE: &str = "pendevo.exe";

/// The argument that opens the app hidden in the tray.
pub const TRAY_ARGUMENT: &str = "--tray";

/// How often the wait asks the app whether it has loaded.
const POLL: Duration = Duration::from_millis(200);

/// Returns where the app may be, the most likely place first: next to the command.
///
/// Places that are the command itself are left out, so a copy of the command named
/// `pendevo.exe` never starts itself.
///
/// * `command` - the running command's own exe (`pendevo-cli.exe`).
pub fn app_candidates(command: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(folder) = command.parent() {
        candidates.push(folder.join(APP_FILE));
    }
    candidates.retain(|candidate| !same_file_name(candidate, command));
    candidates
}

/// Finds the app.
///
/// * `command` - the running command's own exe.
///
/// Returns the first candidate that exists, or `None`.
pub fn find_app(command: &Path) -> Option<PathBuf> {
    app_candidates(command)
        .into_iter()
        .find(|candidate| candidate.is_file())
}

/// Returns PenDevo's folders as the app next to the command finds them, so a command that
/// needs no running app (`pendevo exec`) reads the same data folder: `PENDEVO_HOME`, else the
/// app's folder when writable, else `%LOCALAPPDATA%\PenDevo`. When no app is found, the
/// command's own folder stands in for it.
///
/// * `command` - the running command's own exe.
///
/// Returns the folders, or an error when no usable folder was found.
pub fn app_paths(command: &Path) -> std::io::Result<crate::paths::Paths> {
    let app_folder = match find_app(command) {
        Some(app) => app.parent().map(Path::to_path_buf),
        None => command.parent().map(Path::to_path_buf),
    };
    crate::paths::Paths::resolve_for(app_folder.as_deref())
}

/// Returns whether two paths name the same file, compared as Windows compares paths.
///
/// * `first` - one path.
/// * `second` - the other path.
fn same_file_name(first: &Path, second: &Path) -> bool {
    let comparable = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
    comparable(first) == comparable(second)
}

/// Starts the app hidden in the tray, on its own: it keeps running after the command ends.
///
/// * `app` - the app's exe.
///
/// Returns the app's process, or the OS error that stopped it.
pub fn open_in_tray(app: &Path) -> std::io::Result<ChildProcess> {
    start_on_its_own(app, &[OsString::from(TRAY_ARGUMENT)])
}

/// Why the app did not become ready.
#[derive(Debug)]
pub enum ReadyError {
    /// The app that was started ended before it answered.
    Exited { code: u32 },
    /// The app could not load its projects and services.
    LoadFailed(String),
    /// The app did not answer, or did not finish loading, in time.
    TimedOut { loading: bool },
    /// The pipe broke, or the app speaks another protocol.
    Client(ClientError),
}

/// Waits until the app answers on the pipe and has loaded.
///
/// * `pipe` - the pipe name.
/// * `started` - the app process the command started, so its early end is noticed; `None`
///   for an app that already ran.
/// * `wait` - the longest wait.
///
/// Returns the app's hello, or why it is not ready.
pub fn wait_until_ready(
    pipe: &str,
    started: Option<&ChildProcess>,
    wait: Duration,
) -> Result<Hello, ReadyError> {
    let began = Instant::now();
    let mut answered = false;
    loop {
        match connect_to(pipe).and_then(|mut connection| connection.send(&Request::Hello)) {
            Ok(Answer::Hello(hello)) => {
                answered = true;
                if let Some(failed) = &hello.load_failed {
                    return Err(ReadyError::LoadFailed(failed.clone()));
                }
                if hello.loaded {
                    return Ok(hello);
                }
            }
            Ok(_) => {
                return Err(ReadyError::Client(ClientError::Protocol(
                    "PenDevo did not answer the hello.".to_owned(),
                )));
            }
            Err(ClientError::NotRunning) => {
                if let Some(process) = started
                    && let Ok(Some(code)) = process.wait(Some(Duration::ZERO))
                {
                    return Err(ReadyError::Exited { code });
                }
            }
            Err(error) => return Err(ReadyError::Client(error)),
        }
        if began.elapsed() >= wait {
            return Err(ReadyError::TimedOut { loading: answered });
        }
        std::thread::sleep(POLL);
    }
}

/// Returns where an app keeps its own log: `<root>\\data\\logs\\pendevo.log` next to the exe,
/// or under `%LOCALAPPDATA%\\PenDevo` when the app's folder is not writable.
///
/// * `app` - the app's exe.
pub fn app_log(app: &Path) -> PathBuf {
    let beside = app
        .parent()
        .map(|folder| crate::paths::Paths::at(folder).app_log());
    if let Some(path) = &beside
        && path.is_file()
    {
        return path.clone();
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let fallback = crate::paths::Paths::at(&PathBuf::from(local).join("PenDevo")).app_log();
        if fallback.is_file() {
            return fallback;
        }
    }
    beside.unwrap_or_else(|| PathBuf::from(APP_FILE))
}

/// Reads the last lines of a log file.
///
/// * `path` - the file.
/// * `count` - how many lines.
///
/// Returns the lines, oldest first; none when the file cannot be read.
pub fn last_lines_of(path: &Path, count: usize) -> Vec<String> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let skip = lines.len().saturating_sub(count);
    lines[skip..]
        .iter()
        .map(|line| (*line).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_is_looked_for_next_to_the_command_but_never_as_the_command_itself() {
        let command = Path::new("D:\\PenDevo\\pendevo-cli.exe");
        assert_eq!(
            app_candidates(command),
            [PathBuf::from("D:\\PenDevo\\pendevo.exe")]
        );
        // A copy of the command named pendevo.exe (the PATH copy of 22.4).
        let copy = Path::new("D:\\PenDevo\\data\\path\\pendevo\\PenDevo.exe");
        assert!(app_candidates(copy).is_empty());
    }

    #[test]
    fn last_lines_skip_blank_lines() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-launcher-lines-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("pendevo.log");
        std::fs::write(&path, "one\ntwo\n\nthree\n").unwrap();
        assert_eq!(last_lines_of(&path, 2), ["two", "three"]);
        assert!(last_lines_of(&folder.join("missing.log"), 5).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_missing_app_is_not_waited_for_forever() {
        let pipe = format!("\\\\.\\pipe\\PenDevo-test-ready-{}", std::process::id());
        let error = wait_until_ready(&pipe, None, Duration::from_millis(300)).unwrap_err();
        assert!(matches!(error, ReadyError::TimedOut { loading: false }));
    }
}
