//! One PenDevo per Windows session (spec: "only one PenDevo instance runs at a time"): a named
//! mutex. A second start from the same folder shows the first window; a copy in another
//! folder asks first, because both would fight over port 80 and the project ports.

use std::path::{Path, PathBuf};

use crate::paths::Paths;
use crate::platform::windows::{
    NamedMutex, ask_ok_cancel, bring_window_to_front, find_app_window, named_mutex,
};

/// The mutex every PenDevo of this Windows session shares.
const MUTEX_NAME: &str = "Local\\PenDevo";

/// The file in the user's temp folder where the running PenDevo writes its process ID and
/// root folder, so a second start can name it.
const RECORD_FILE: &str = "pendevo-instance.txt";

/// Held by the running PenDevo for as long as it runs.
#[derive(Debug)]
pub struct InstanceLock {
    _mutex: NamedMutex,
}

/// The PenDevo that already runs, as it recorded itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    /// Its root folder (where `data\\` lives).
    pub root: PathBuf,
}

/// The result of [`claim`].
#[derive(Debug)]
pub enum Claim {
    /// This is the only PenDevo: keep the lock while the app runs.
    First(InstanceLock),
    /// Another PenDevo runs; `None` when it left no readable record.
    Taken(Option<Running>),
}

/// Claims the single-instance lock and records this process for a later second start.
///
/// * `paths` - the app folders.
///
/// Returns the claim, or the OS error (the caller then runs without the lock).
pub fn claim(paths: &Paths) -> std::io::Result<Claim> {
    claim_named(MUTEX_NAME, &std::env::temp_dir().join(RECORD_FILE), paths)
}

/// [`claim`] with its own mutex name and record file, so tests never meet a real PenDevo.
///
/// * `name` - the mutex name.
/// * `record` - the record file.
/// * `paths` - the app folders.
fn claim_named(name: &str, record: &Path, paths: &Paths) -> std::io::Result<Claim> {
    let (mutex, created) = named_mutex(name)?;
    if !created {
        return Ok(Claim::Taken(read_record(record)));
    }
    let text = format!("{}\n{}", std::process::id(), paths.root().display());
    std::fs::write(record, text)?;
    Ok(Claim::First(InstanceLock { _mutex: mutex }))
}

/// Reads the record file of the running PenDevo.
fn read_record(record: &Path) -> Option<Running> {
    let text = std::fs::read_to_string(record).ok()?;
    let mut lines = text.lines();
    let pid = lines.next()?.trim().parse::<u32>().ok()?;
    let root = PathBuf::from(lines.next()?.trim());
    Some(Running { pid, root })
}

/// Returns whether two root folders are the same, ignoring case and a trailing backslash as
/// Windows does.
///
/// * `first` - one folder.
/// * `second` - the other.
pub fn same_folder(first: &Path, second: &Path) -> bool {
    normalized(first) == normalized(second)
}

/// Returns a folder path in lowercase with backslashes and no trailing backslash.
fn normalized(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Handles a second start: from the same folder the running window comes to the front;
/// from another folder the user is told which PenDevo runs and may show it.
///
/// * `paths` - the folders of this (second) copy.
/// * `running` - the PenDevo that runs, when known.
pub fn handle_second_start(paths: &Paths, running: Option<&Running>) {
    let Some(running) = running else {
        let text = "PenDevo is already running. Only one PenDevo can run at a time.";
        let _ = ask_ok_cancel("PenDevo", text, false);
        return;
    };
    if same_folder(&running.root, paths.root()) {
        show_running(running.pid);
        return;
    }
    let text = format!(
        "PenDevo is already running from {}.\n\nOnly one PenDevo can run at a time. Close \
         it first to use this copy ({}).\n\nPress OK to show the running PenDevo.",
        running.root.display(),
        paths.root().display()
    );
    if ask_ok_cancel("PenDevo", &text, true) {
        show_running(running.pid);
    }
}

/// Shows the running PenDevo's window, also when it is hidden in the tray.
///
/// * `pid` - the running PenDevo.
fn show_running(pid: u32) {
    match find_app_window(pid, "PenDevo") {
        Some(window) => window.show(),
        None => {
            bring_window_to_front(&[pid]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_claim_fails_from_any_folder_until_the_first_ends() {
        let base = std::env::temp_dir().join(format!("pendevo-instance-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let name = format!("Local\\PenDevo-test-{}", std::process::id());
        let record = base.join("record.txt");
        let first_paths = Paths::at(&base.join("first"));
        let first = claim_named(&name, &record, &first_paths).unwrap();
        assert!(matches!(first, Claim::First(_)));
        let other = Paths::at(&base.join("other"));
        match claim_named(&name, &record, &other).unwrap() {
            Claim::Taken(Some(running)) => {
                assert_eq!(running.pid, std::process::id());
                assert!(same_folder(&running.root, first_paths.root()));
            }
            found => panic!("expected the first PenDevo, got {found:?}"),
        }
        drop(first);
        assert!(matches!(
            claim_named(&name, &record, &other).unwrap(),
            Claim::First(_)
        ));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn folders_compare_like_windows() {
        assert!(same_folder(
            Path::new("d:\\pendevo"),
            Path::new("D:\\PenDevo\\")
        ));
        assert!(same_folder(
            Path::new("D:/PenDevo"),
            Path::new("d:\\pendevo")
        ));
        assert!(!same_folder(
            Path::new("D:\\PenDevo"),
            Path::new("E:\\PenDevo")
        ));
    }
}
