//! Opening PenDevo for the `pendevo` command (roadmap 22.2): find `pendevo.exe`, start it
//! hidden in the tray on its own, and wait until it has loaded.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::command_pipe::client::{ClientError, connect_to};
use crate::command_pipe::protocol::{Answer, Hello, Request};
use crate::pendevo_command::{app_from_note, root_of_copy};
use crate::platform::windows::{ChildProcess, start_on_its_own};
use crate::update::restart::HANDED_OVER_EXIT_CODE;

/// The app's file name.
pub const APP_FILE: &str = "pendevo.exe";

/// The argument that opens the app hidden in the tray.
pub const TRAY_ARGUMENT: &str = "--tray";

/// How often the wait asks the app whether it has loaded.
const POLL: Duration = Duration::from_millis(200);

/// Returns where the app may be, the most likely place first: next to the command. For the
/// copy on the Terminal PATH (`<root>\data\path\pendevo\pendevo.exe`, roadmap 22.4) also the
/// app named in the note next to it, then `<root>\pendevo.exe`.
///
/// Places that are the command itself are left out, so a copy of the command named
/// `pendevo.exe` never starts itself.
///
/// * `command` - the running command's own exe (`pendevo-cli.exe`, or its copy on PATH).
pub fn app_candidates(command: &Path) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(folder) = command.parent() {
        candidates.push(folder.join(APP_FILE));
    }
    if let Some(root) = root_of_copy(command) {
        if let Some(app) = app_from_note(command) {
            candidates.push(app);
        }
        candidates.push(root.join(APP_FILE));
    }
    let mut kept: Vec<PathBuf> = Vec::new();
    for candidate in candidates {
        let repeated = kept.iter().any(|known| same_file_name(known, &candidate));
        if !repeated && !same_file_name(&candidate, command) {
            kept.push(candidate);
        }
    }
    kept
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
/// command's own folder stands in for it. The copy on the Terminal PATH lives inside the data
/// folder, so it uses that one.
///
/// * `command` - the running command's own exe.
///
/// Returns the folders, or an error when no usable folder was found.
pub fn app_paths(command: &Path) -> std::io::Result<crate::paths::Paths> {
    if let Some(root) = root_of_copy(command) {
        return Ok(crate::paths::Paths::at(&root));
    }
    let app_folder = match find_app(command) {
        Some(app) => app.parent().map(Path::to_path_buf),
        None => command.parent().map(Path::to_path_buf),
    };
    crate::paths::Paths::resolve_for(app_folder.as_deref())
}

/// Returns whether two paths name the same file or folder, compared as Windows compares
/// paths: in any case, with either slash, a trailing one or not.
///
/// * `first` - one path.
/// * `second` - the other path.
pub fn same_file_name(first: &Path, second: &Path) -> bool {
    let comparable = |path: &Path| {
        path.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    comparable(first) == comparable(second)
}

/// Returns whether this command runs as administrator. It then does not open PenDevo, which
/// is never meant to run elevated (roadmap 42.11). A token that cannot be read counts as not
/// elevated.
pub fn command_is_elevated() -> bool {
    crate::platform::windows::this_process_is_elevated().unwrap_or(false)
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

/// Waits until the app answers on the pipe and has loaded. An app that ends because it
/// handed its start over to another PenDevo (one that runs already, or the version an update
/// went back to; [`HANDED_OVER_EXIT_CODE`]) is not a failure: that PenDevo is waited for.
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
    let mut started = started;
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
                    "PenDevo did not answer the hello. Use the pendevo command that came with \
                     the running PenDevo."
                        .to_owned(),
                )));
            }
            Err(ClientError::NotRunning) => {
                if let Some(process) = started
                    && let Ok(Some(code)) = process.wait(Some(Duration::ZERO))
                {
                    if code != HANDED_OVER_EXIT_CODE {
                        return Err(ReadyError::Exited { code });
                    }
                    started = None;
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
        // A copy of the command named pendevo.exe, in a folder that is not the PATH copy's.
        let copy = Path::new("D:\\Tools\\PenDevo.exe");
        assert!(app_candidates(copy).is_empty());
    }

    #[test]
    fn the_copy_on_the_terminal_path_finds_the_app_and_its_data_folder() {
        let root =
            std::env::temp_dir().join(format!("pendevo-launcher-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        let folder = crate::pendevo_command::folder(&paths);
        std::fs::create_dir_all(&folder).unwrap();
        let source = root.join("pendevo-cli.exe");
        std::fs::write(&source, "cli").unwrap();
        // The app lives elsewhere, as when the data folder is in %LOCALAPPDATA%.
        let app = std::env::temp_dir()
            .join(format!("pendevo-launcher-app-{}", std::process::id()))
            .join("pendevo.exe");
        crate::pendevo_command::install(&source, &folder, &app).unwrap();
        let copy = crate::pendevo_command::copy_file(&paths);
        assert_eq!(app_candidates(&copy), [app, root.join(APP_FILE)]);
        assert_eq!(app_paths(&copy).unwrap(), paths);
        assert_eq!(find_app(&copy), None, "neither app exists");
        std::fs::write(root.join(APP_FILE), "app").unwrap();
        assert_eq!(find_app(&copy), Some(root.join(APP_FILE)));

        // Without the note, the root's app is next.
        let no_note = Path::new("Q:\\NoPenDevo\\data\\path\\pendevo\\pendevo.exe");
        assert_eq!(
            app_candidates(no_note),
            [PathBuf::from("Q:\\NoPenDevo\\pendevo.exe")]
        );
        let _ = std::fs::remove_dir_all(&root);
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
