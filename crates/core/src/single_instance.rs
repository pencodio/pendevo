//! One PenDevo per Windows session (spec: "only one PenDevo instance runs at a time"): a named
//! mutex. A second start from the same folder shows the first window; a copy in another
//! folder asks first, because both would fight over port 80 and the project ports.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::paths::Paths;
use crate::platform::windows::{
    NamedMutex, ask_ok_cancel, bring_window_to_front, find_app_window, named_mutex,
};

/// The mutex every PenDevo of this Windows session shares.
const MUTEX_NAME: &str = "Local\\PenDevo";

/// The file in the user's temp folder where the running PenDevo writes its process ID and
/// root folder, so a second start can name it.
const RECORD_FILE: &str = "pendevo-instance.txt";

/// The word on the record's third line while the running PenDevo is closing.
const CLOSING: &str = "closing";

/// How often a second start checks whether a closing PenDevo has ended.
const CLOSING_POLL: Duration = Duration::from_millis(200);

/// Held by the running PenDevo for as long as it runs.
#[derive(Debug)]
pub struct InstanceLock {
    _mutex: NamedMutex,
    /// The record file this PenDevo wrote.
    record: PathBuf,
    /// What the record file says: process ID and root folder.
    text: String,
}

impl InstanceLock {
    /// Notes in the record that this PenDevo is closing (its window is gone and it stops its
    /// services), so a new start waits for it to end instead of showing it.
    pub fn mark_closing(&self) {
        let _ = std::fs::write(&self.record, format!("{}\n{CLOSING}", self.text));
    }
}

/// The PenDevo that already runs, as it recorded itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    /// Its root folder (where `data\\` lives).
    pub root: PathBuf,
    /// Whether it is closing: its window is gone and it ends once its services stopped.
    pub closing: bool,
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

/// [`claim`], but while the PenDevo that holds the lock is closing, waits for it to end and
/// claims the lock then.
///
/// * `paths` - the app folders.
/// * `wait` - the longest wait for a closing PenDevo.
///
/// Returns the claim; `Taken` with a closing PenDevo when it did not end in time.
pub fn claim_after_closing(paths: &Paths, wait: Duration) -> std::io::Result<Claim> {
    claim_waiting_named(
        MUTEX_NAME,
        &std::env::temp_dir().join(RECORD_FILE),
        paths,
        wait,
    )
}

/// [`claim_after_closing`] with its own mutex name and record file, for tests.
///
/// * `name` - the mutex name.
/// * `record` - the record file.
/// * `paths` - the app folders.
/// * `wait` - the longest wait for a closing PenDevo.
fn claim_waiting_named(
    name: &str,
    record: &Path,
    paths: &Paths,
    wait: Duration,
) -> std::io::Result<Claim> {
    let started = Instant::now();
    loop {
        let claim = claim_named(name, record, paths)?;
        let closing = matches!(&claim, Claim::Taken(Some(running)) if running.closing);
        if !closing || started.elapsed() >= wait {
            return Ok(claim);
        }
        std::thread::sleep(CLOSING_POLL);
    }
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
    std::fs::write(record, &text)?;
    Ok(Claim::First(InstanceLock {
        _mutex: mutex,
        record: record.to_path_buf(),
        text,
    }))
}

/// Reads the record file of the running PenDevo.
fn read_record(record: &Path) -> Option<Running> {
    let text = std::fs::read_to_string(record).ok()?;
    let mut lines = text.lines();
    let pid = lines.next()?.trim().parse::<u32>().ok()?;
    let root = PathBuf::from(lines.next()?.trim());
    let closing = lines.next().is_some_and(|line| line.trim() == CLOSING);
    Some(Running { pid, root, closing })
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
/// from another folder the user is told which PenDevo runs and may show it. A PenDevo that
/// is still closing after the wait of [`claim_after_closing`] is only named.
///
/// * `paths` - the folders of this (second) copy.
/// * `running` - the PenDevo that runs, when known.
pub fn handle_second_start(paths: &Paths, running: Option<&Running>) {
    let Some(running) = running else {
        let text = "PenDevo is already running. Only one PenDevo can run at a time.";
        let _ = ask_ok_cancel("PenDevo", text, false);
        return;
    };
    if running.closing {
        let text = "PenDevo is still closing and stopping its services. Open it again in a \
                    few seconds.";
        let _ = ask_ok_cancel("PenDevo", text, false);
        return;
    }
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
    fn a_start_waits_for_a_closing_pendevo_and_then_claims_the_lock() {
        let base = std::env::temp_dir().join(format!("pendevo-closing-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let name = format!("Local\\PenDevo-closing-test-{}", std::process::id());
        let record = base.join("record.txt");
        let first_paths = Paths::at(&base.join("first"));
        let Claim::First(first) = claim_named(&name, &record, &first_paths).unwrap() else {
            panic!("expected the first claim");
        };
        first.mark_closing();
        let ender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            drop(first);
        });
        let started = Instant::now();
        let claim =
            claim_waiting_named(&name, &record, &first_paths, Duration::from_secs(10)).unwrap();
        assert!(matches!(claim, Claim::First(_)), "{claim:?}");
        assert!(started.elapsed() >= Duration::from_millis(500));
        assert!(started.elapsed() < Duration::from_secs(5));
        ender.join().unwrap();
        drop(claim);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_running_pendevo_is_not_waited_for_and_a_closing_one_only_until_the_wait_ends() {
        let base = std::env::temp_dir().join(format!("pendevo-running-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let name = format!("Local\\PenDevo-running-test-{}", std::process::id());
        let record = base.join("record.txt");
        let paths = Paths::at(&base.join("first"));
        let Claim::First(first) = claim_named(&name, &record, &paths).unwrap() else {
            panic!("expected the first claim");
        };
        let started = Instant::now();
        match claim_waiting_named(&name, &record, &paths, Duration::from_secs(10)).unwrap() {
            Claim::Taken(Some(running)) => assert!(!running.closing),
            found => panic!("expected the running PenDevo, got {found:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(2));
        first.mark_closing();
        let started = Instant::now();
        match claim_waiting_named(&name, &record, &paths, Duration::from_millis(500)).unwrap() {
            Claim::Taken(Some(running)) => assert!(running.closing),
            found => panic!("expected the closing PenDevo, got {found:?}"),
        }
        assert!(started.elapsed() >= Duration::from_millis(500));
        drop(first);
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
