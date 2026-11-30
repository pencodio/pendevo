//! Keeps log files from filling the disk (spec: "Rotate while running").
//!
//! - At start, a file over the limit is moved to `<name>.1.<ext>` (the old `.1` becomes `.2`;
//!   two old files are kept).
//! - While running, the [`LogWatcher`] checks sizes every 5 s. Files written by a process
//!   that keeps them open get a copy-truncate: copied to `.1`, then emptied; the process
//!   writes in append mode, so it continues at the new end. Nginx files are renamed instead
//!   and Nginx is told to reopen them (`nginx -s reopen`).
//! - Apache rotates its own logs through `rotatelogs.exe`, so they are not watched.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::sync::lock;

/// How many rotated files are kept next to the current one.
pub const KEEP_OLD_FILES: u32 = 2;

/// How often the watcher checks file sizes.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(5);

/// Returns the name of an old file: `app.log` with number 1 is `app.1.log`.
///
/// * `path` - the current log file.
/// * `number` - 1 for the newest old file.
pub fn rotated_path(path: &Path, number: u32) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match path.extension() {
        Some(extension) => format!("{stem}.{number}.{}", extension.to_string_lossy()),
        None => format!("{stem}.{number}"),
    };
    path.with_file_name(name)
}

/// Moves `.1` to `.2` and so on, dropping the oldest, so `.1` is free.
fn shift_old_files(path: &Path) -> io::Result<()> {
    let oldest = rotated_path(path, KEEP_OLD_FILES);
    if oldest.exists() {
        std::fs::remove_file(&oldest)?;
    }
    let mut number = KEEP_OLD_FILES;
    while number > 1 {
        let newer = rotated_path(path, number - 1);
        if newer.exists() {
            std::fs::rename(&newer, rotated_path(path, number))?;
        }
        number -= 1;
    }
    Ok(())
}

/// Returns the size of a file, or 0 when it does not exist.
fn size_of(path: &Path) -> u64 {
    match std::fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(_) => 0,
    }
}

/// Rotates a file that no process has open, by renaming it. Used at start.
///
/// * `path` - the log file.
/// * `limit` - the size limit in bytes.
///
/// Returns `true` when the file was over the limit and was rotated.
pub fn rotate_if_over(path: &Path, limit: u64) -> io::Result<bool> {
    if size_of(path) <= limit {
        return Ok(false);
    }
    shift_old_files(path)?;
    std::fs::rename(path, rotated_path(path, 1))?;
    Ok(true)
}

/// Rotates a file a running process writes to: copies it to `.1`, then empties it. A few
/// lines written during the copy can be lost.
///
/// * `path` - the log file.
pub fn copy_truncate(path: &Path) -> io::Result<()> {
    shift_old_files(path)?;
    std::fs::copy(path, rotated_path(path, 1))?;
    let file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.set_len(0)?;
    Ok(())
}

/// How a watched file is rotated.
pub enum Rotation {
    /// Copy, then empty the file (app processes, php-cgi, MySQL, Redis, Mailpit).
    CopyTruncate,
    /// Rename the file, then call the function, which tells the writer to reopen its files
    /// (`nginx -s reopen`). Falls back to copy-truncate when the rename fails.
    RenameThenReopen(Arc<dyn Fn() + Send + Sync>),
}

impl std::fmt::Debug for Rotation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Rotation::CopyTruncate => write!(formatter, "CopyTruncate"),
            Rotation::RenameThenReopen(_) => write!(formatter, "RenameThenReopen"),
        }
    }
}

/// Rotates one file the way it asks for, if it is over the limit.
///
/// * `path` - the log file.
/// * `rotation` - how.
/// * `limit` - the size limit in bytes.
///
/// Returns `true` when the file was rotated.
pub fn rotate_running(path: &Path, rotation: &Rotation, limit: u64) -> io::Result<bool> {
    if size_of(path) <= limit {
        return Ok(false);
    }
    match rotation {
        Rotation::CopyTruncate => copy_truncate(path)?,
        Rotation::RenameThenReopen(reopen) => {
            shift_old_files(path)?;
            if std::fs::rename(path, rotated_path(path, 1)).is_ok() {
                reopen();
            } else {
                copy_truncate(path)?;
            }
        }
    }
    Ok(true)
}

/// Checks a set of log files every few seconds and rotates those over the limit. Stops
/// when dropped.
#[derive(Debug)]
pub struct LogWatcher {
    files: Arc<Mutex<BTreeMap<PathBuf, Rotation>>>,
    limit: Arc<Mutex<u64>>,
    stop: Arc<AtomicBool>,
}

impl LogWatcher {
    /// Starts the watcher thread.
    ///
    /// * `limit` - the size limit in bytes (Settings → "Max size of one log file").
    ///
    /// Returns the watcher.
    pub fn start(limit: u64) -> LogWatcher {
        let watcher = LogWatcher {
            files: Arc::new(Mutex::new(BTreeMap::new())),
            limit: Arc::new(Mutex::new(limit)),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let files = Arc::clone(&watcher.files);
        let limit = Arc::clone(&watcher.limit);
        let stop = Arc::clone(&watcher.stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let mut slept = Duration::ZERO;
                while slept < CHECK_INTERVAL && !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(200));
                    slept += Duration::from_millis(200);
                }
                check(&files, *lock(&limit));
            }
        });
        watcher
    }

    /// Adds a file, or changes how it is rotated.
    ///
    /// * `path` - the log file.
    /// * `rotation` - how to rotate it.
    pub fn watch(&self, path: &Path, rotation: Rotation) {
        lock(&self.files).insert(path.to_path_buf(), rotation);
    }

    /// Stops watching a file (its process stopped).
    ///
    /// * `path` - the log file.
    pub fn unwatch(&self, path: &Path) {
        lock(&self.files).remove(path);
    }

    /// Changes the size limit.
    ///
    /// * `limit` - the new limit in bytes.
    pub fn set_limit(&self, limit: u64) {
        *lock(&self.limit) = limit;
    }

    /// Checks every file now instead of waiting for the next round.
    pub fn check_now(&self) {
        check(&self.files, *lock(&self.limit));
    }
}

impl Drop for LogWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// One round of checks. Errors are ignored: a file that cannot be rotated now (an editor
/// holds it) is tried again in the next round.
fn check(files: &Mutex<BTreeMap<PathBuf, Rotation>>, limit: u64) {
    let mut due = Vec::new();
    {
        let files = lock(files);
        for (path, rotation) in files.iter() {
            if size_of(path) > limit {
                let copy = match rotation {
                    Rotation::CopyTruncate => Rotation::CopyTruncate,
                    Rotation::RenameThenReopen(reopen) => {
                        Rotation::RenameThenReopen(Arc::clone(reopen))
                    }
                };
                due.push((path.clone(), copy));
            }
        }
    }
    // Rotation copies files, so it runs without holding the lock.
    for (path, rotation) in due {
        let _ = rotate_running(&path, &rotation, limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::AtomicU32;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-rotate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn rotated_names_keep_the_extension() {
        assert_eq!(
            rotated_path(Path::new("D:\\logs\\app.log"), 1),
            Path::new("D:\\logs\\app.1.log")
        );
        assert_eq!(
            rotated_path(Path::new("D:\\logs\\console"), 2),
            Path::new("D:\\logs\\console.2")
        );
    }

    #[test]
    fn rotation_at_start_keeps_two_old_files() {
        let folder = folder("start");
        let path = folder.join("app.log");
        for round in 1..=3 {
            std::fs::write(&path, format!("round {round} {}", "x".repeat(100))).unwrap();
            assert!(rotate_if_over(&path, 50).unwrap());
        }
        assert!(!path.exists());
        let newest = std::fs::read_to_string(rotated_path(&path, 1)).unwrap();
        let older = std::fs::read_to_string(rotated_path(&path, 2)).unwrap();
        assert!(newest.starts_with("round 3"));
        assert!(older.starts_with("round 2"));
        assert!(!rotated_path(&path, 3).exists());
        std::fs::write(&path, "small").unwrap();
        assert!(!rotate_if_over(&path, 50).unwrap());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn copy_truncate_lets_an_open_appending_writer_continue() {
        let folder = folder("truncate");
        let path = folder.join("app.log");
        let mut writer = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        writer.write_all("before\n".repeat(20).as_bytes()).unwrap();
        assert!(rotate_running(&path, &Rotation::CopyTruncate, 50).unwrap());
        writer.write_all(b"after\n").unwrap();
        drop(writer);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after\n");
        assert!(
            std::fs::read_to_string(rotated_path(&path, 1))
                .unwrap()
                .starts_with("before")
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_watcher_renames_and_asks_for_a_reopen() {
        let folder = folder("watcher");
        let path = folder.join("access.log");
        std::fs::write(&path, "x".repeat(200)).unwrap();
        let reopened = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&reopened);
        let watcher = LogWatcher::start(100);
        watcher.watch(
            &path,
            Rotation::RenameThenReopen(Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            })),
        );
        watcher.check_now();
        assert_eq!(reopened.load(Ordering::SeqCst), 1);
        assert!(!path.exists());
        assert!(rotated_path(&path, 1).exists());
        watcher.unwatch(&path);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
