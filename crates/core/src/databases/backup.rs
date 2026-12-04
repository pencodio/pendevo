//! Database backups (spec: "Backups"): `.sql.gz` files in
//! `<data>\backups\<instance>\<db>-<yyyy-mm-dd-hhmm>.sql.gz`, and `.archive.gz` files
//! (`mongodump --archive --gzip`) for MongoDB.
//!
//! The dump itself is made by the instance's `mysqldump` (see `runtime::mysql`); this module
//! names the files, compresses the dump and lists the backups of an instance.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use flate2::Compression;
use flate2::write::GzEncoder;

use crate::api::BackupInfo;
use crate::databases::instance::Engine;
use crate::platform::windows::LocalTime;

/// The file name ending of every backup.
pub const BACKUP_SUFFIX: &str = ".sql.gz";

/// The file name ending of every MongoDB backup.
pub const MONGODB_BACKUP_SUFFIX: &str = ".archive.gz";

/// Returns the file name ending of an engine's backups: `.archive.gz` for MongoDB,
/// `.sql.gz` for the others.
///
/// * `engine` - the engine.
pub fn backup_suffix(engine: Engine) -> &'static str {
    match engine {
        Engine::Mongodb => MONGODB_BACKUP_SUFFIX,
        Engine::Mysql | Engine::Mariadb | Engine::Postgresql | Engine::Redis => BACKUP_SUFFIX,
    }
}

/// How much of the dump is read and compressed at a time.
const CHUNK: usize = 1024 * 1024;

/// Returns the file name of a backup made at `time`: `<db>-<yyyy-mm-dd-hhmm>.sql.gz`.
///
/// * `database` - the database name.
/// * `time` - when the backup was made, local time.
pub fn backup_name(database: &str, time: &LocalTime) -> String {
    backup_name_with(database, time, BACKUP_SUFFIX)
}

/// Returns the file name of a backup made at `time` with the given ending:
/// `<db>-<yyyy-mm-dd-hhmm><suffix>`.
///
/// * `database` - the database name.
/// * `time` - when the backup was made, local time.
/// * `suffix` - the ending, from [`backup_suffix`].
pub fn backup_name_with(database: &str, time: &LocalTime, suffix: &str) -> String {
    format!(
        "{database}-{:04}-{:02}-{:02}-{:02}{:02}{suffix}",
        time.year, time.month, time.day, time.hour, time.minute
    )
}

/// Returns a path for a new backup in `folder` that does not exist yet, finished or still
/// being written (`.part`). A second backup in the same minute gets `-2`, `-3` and so on
/// before the ending.
///
/// * `folder` - `<data>\backups\<instance>`.
/// * `database` - the database name.
/// * `time` - when the backup is made, local time.
pub fn new_backup_path(folder: &Path, database: &str, time: &LocalTime) -> PathBuf {
    new_backup_path_with(folder, database, time, BACKUP_SUFFIX)
}

/// Returns a path for a new backup with the given ending, as [`new_backup_path`] does.
///
/// * `folder` - `<data>\backups\<instance>`.
/// * `database` - the database name.
/// * `time` - when the backup is made, local time.
/// * `suffix` - the ending, from [`backup_suffix`].
pub fn new_backup_path_with(
    folder: &Path,
    database: &str,
    time: &LocalTime,
    suffix: &str,
) -> PathBuf {
    let name = backup_name_with(database, time, suffix);
    let mut path = folder.join(&name);
    let stem = name.trim_end_matches(suffix).to_owned();
    let mut number = 2;
    while path.exists() || partial_path(&path).exists() {
        path = folder.join(format!("{stem}-{number}{suffix}"));
        number += 1;
    }
    path
}

/// Returns the database a backup file belongs to, or `None` when the name is not one of
/// PenDevo's backup names.
///
/// * `file_name` - the file name, such as `shop-2026-12-01-0930.sql.gz` or
///   `shop-2026-12-01-0930.archive.gz`.
pub fn database_of(file_name: &str) -> Option<String> {
    let stem = file_name
        .strip_suffix(BACKUP_SUFFIX)
        .or_else(|| file_name.strip_suffix(MONGODB_BACKUP_SUFFIX))?;
    for (position, character) in stem.char_indices() {
        if character != '-' || position == 0 {
            continue;
        }
        if is_date_part(&stem[position + 1..]) {
            return Some(stem[..position].to_owned());
        }
    }
    None
}

/// Checks the part after the database name: `yyyy-mm-dd-hhmm`, maybe followed by `-<number>`.
fn is_date_part(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let lengths_match = match parts.len() {
        4 => true,
        5 => !parts[4].is_empty(),
        _ => false,
    };
    if !lengths_match {
        return false;
    }
    let expected = [4, 2, 2, 4];
    for (part, length) in parts.iter().zip(expected) {
        if part.len() != length {
            return false;
        }
    }
    parts
        .iter()
        .all(|part| part.chars().all(|character| character.is_ascii_digit()))
}

/// Lists the backups in an instance's backup folder, newest first.
///
/// * `folder` - `<data>\backups\<instance>`.
///
/// Returns the backups; empty when the folder does not exist.
pub fn list_backups(folder: &Path) -> Vec<BackupInfo> {
    let mut backups = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return backups;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(database) = database_of(&name) else {
            continue;
        };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let made_ms = match metadata.modified() {
            Ok(time) => match time.duration_since(UNIX_EPOCH) {
                Ok(elapsed) => u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
                Err(_) => 0,
            },
            Err(_) => 0,
        };
        backups.push(BackupInfo {
            database,
            path: entry.path(),
            size_bytes: metadata.len(),
            made_ms,
        });
    }
    backups.sort_by(|first, second| {
        second
            .made_ms
            .cmp(&first.made_ms)
            .then_with(|| second.path.cmp(&first.path))
    });
    backups
}

/// Returns the `.part` file a backup is written to before it is complete.
///
/// * `target` - the backup file.
pub fn partial_path(target: &Path) -> PathBuf {
    let mut partial_name = target.as_os_str().to_owned();
    partial_name.push(".part");
    PathBuf::from(partial_name)
}

/// What stopped a compression.
#[derive(Debug, thiserror::Error)]
pub enum GzipError {
    #[error("Cancelled.")]
    Cancelled,
    #[error("Cannot compress {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Compresses a file into a `.gz` file. The result is written next to the target as
/// `.part` first and renamed when complete, so a backup file is never half written.
///
/// * `source` - the plain file.
/// * `target` - the `.gz` file to create.
/// * `cancel` - set to `true` to stop; the partial file is removed.
/// * `progress` - called with the bytes of `source` read so far.
pub fn gzip_file(
    source: &Path,
    target: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), GzipError> {
    let partial = partial_path(target);
    let result = compress(source, &partial, cancel, progress);
    if let Err(error) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    std::fs::rename(&partial, target).map_err(|error| GzipError::Io {
        path: target.to_path_buf(),
        source: error,
    })
}

fn compress(
    source: &Path,
    partial: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), GzipError> {
    let read_error = |error: std::io::Error| GzipError::Io {
        path: source.to_path_buf(),
        source: error,
    };
    let write_error = |error: std::io::Error| GzipError::Io {
        path: partial.to_path_buf(),
        source: error,
    };
    if let Some(folder) = partial.parent() {
        std::fs::create_dir_all(folder).map_err(write_error)?;
    }
    let mut input = std::fs::File::open(source).map_err(read_error)?;
    let output = std::fs::File::create(partial).map_err(write_error)?;
    let mut encoder = GzEncoder::new(std::io::BufWriter::new(output), Compression::default());
    let mut buffer = vec![0u8; CHUNK];
    let mut done: u64 = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(GzipError::Cancelled);
        }
        let count = input.read(&mut buffer).map_err(read_error)?;
        if count == 0 {
            break;
        }
        encoder.write_all(&buffer[..count]).map_err(write_error)?;
        done += count as u64;
        progress(done);
    }
    let mut writer = encoder.finish().map_err(write_error)?;
    writer.flush().map_err(write_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;

    fn time() -> LocalTime {
        LocalTime {
            year: 2026,
            month: 12,
            day: 1,
            hour: 9,
            minute: 5,
        }
    }

    fn temp_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_backup_is_named_after_the_database_and_the_minute() {
        assert_eq!(backup_name("shop", &time()), "shop-2026-12-01-0905.sql.gz");
    }

    #[test]
    fn the_database_is_read_back_from_a_backup_name() {
        assert_eq!(
            database_of("shop-2026-12-01-0905.sql.gz").as_deref(),
            Some("shop")
        );
        assert_eq!(
            database_of("shop-2026-12-01-0905-2.sql.gz").as_deref(),
            Some("shop")
        );
        assert_eq!(
            database_of("my-shop-2026-12-01-0905.sql.gz").as_deref(),
            Some("my-shop")
        );
        assert_eq!(database_of("shop.sql.gz"), None);
        assert_eq!(database_of("shop-2026-12-01.sql.gz"), None);
        assert_eq!(database_of("shop-2026-12-01-0905.sql"), None);
        assert_eq!(database_of("-2026-12-01-0905.sql.gz"), None);
    }

    #[test]
    fn mongodb_backups_are_archives_read_back_like_the_others() {
        assert_eq!(backup_suffix(Engine::Mongodb), ".archive.gz");
        assert_eq!(backup_suffix(Engine::Postgresql), ".sql.gz");
        assert_eq!(
            backup_name_with("shop", &time(), MONGODB_BACKUP_SUFFIX),
            "shop-2026-12-01-0905.archive.gz"
        );
        assert_eq!(
            database_of("shop-2026-12-01-0905-3.archive.gz").as_deref(),
            Some("shop")
        );
        assert_eq!(database_of("shop-2026-12-01-0905.archive"), None);
        let folder = temp_folder("archive");
        let first = new_backup_path_with(&folder, "shop", &time(), MONGODB_BACKUP_SUFFIX);
        std::fs::write(&first, b"x").unwrap();
        let second = new_backup_path_with(&folder, "shop", &time(), MONGODB_BACKUP_SUFFIX);
        assert_eq!(
            second.file_name().unwrap(),
            "shop-2026-12-01-0905-2.archive.gz"
        );
        assert_eq!(list_backups(&folder).len(), 1);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_second_backup_in_the_same_minute_gets_a_number() {
        let folder = temp_folder("numbered");
        let first = new_backup_path(&folder, "shop", &time());
        std::fs::write(&first, b"x").unwrap();
        let second = new_backup_path(&folder, "shop", &time());
        assert_eq!(second.file_name().unwrap(), "shop-2026-12-01-0905-2.sql.gz");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A backup still being written (its `.part`) holds its name, so a second backup of the
    /// same database in the same minute never writes into the same file.
    #[test]
    fn a_backup_being_written_keeps_its_name() {
        let folder = temp_folder("partial");
        let first = new_backup_path(&folder, "shop", &time());
        std::fs::write(partial_path(&first), b"x").unwrap();
        let second = new_backup_path(&folder, "shop", &time());
        assert_eq!(second.file_name().unwrap(), "shop-2026-12-01-0905-2.sql.gz");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn backups_are_listed_newest_first_and_other_files_are_skipped() {
        let folder = temp_folder("list");
        std::fs::write(folder.join("shop-2026-12-01-0905.sql.gz"), b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(folder.join("blog-2026-12-01-0910.sql.gz"), b"newer").unwrap();
        std::fs::write(folder.join("notes.txt"), b"x").unwrap();
        let backups = list_backups(&folder);
        let names: Vec<&str> = backups
            .iter()
            .map(|backup| backup.database.as_str())
            .collect();
        assert_eq!(names, ["blog", "shop"]);
        assert_eq!(backups[0].size_bytes, 5);
        assert!(list_backups(&folder.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_compressed_file_reads_back_the_same() {
        let folder = temp_folder("gzip");
        let source = folder.join("dump.sql");
        let text = "INSERT INTO t VALUES (1);\n".repeat(100_000);
        std::fs::write(&source, &text).unwrap();
        let target = folder.join("shop-2026-12-01-0905.sql.gz");
        let mut last = 0;
        gzip_file(&source, &target, &AtomicBool::new(false), &mut |done| {
            last = done
        })
        .unwrap();
        assert_eq!(last, text.len() as u64);
        let mut unpacked = String::new();
        GzDecoder::new(std::fs::File::open(&target).unwrap())
            .read_to_string(&mut unpacked)
            .unwrap();
        assert_eq!(unpacked, text);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_cancelled_compression_leaves_no_file() {
        let folder = temp_folder("cancel");
        let source = folder.join("dump.sql");
        std::fs::write(&source, b"SELECT 1;").unwrap();
        let target = folder.join("shop-2026-12-01-0905.sql.gz");
        let result = gzip_file(&source, &target, &AtomicBool::new(true), &mut |_| {});
        assert!(matches!(result, Err(GzipError::Cancelled)));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
