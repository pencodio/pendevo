//! Database backups (spec: "Backups"): `.sql.gz` files in
//! `<data>\backups\<instance>\<db>-<yyyy-mm-dd-hhmm>-<reason>.sql.gz`, `.archive.gz` files
//! (`mongodump --archive --gzip`) for MongoDB, and for Meilisearch dumps of the whole
//! instance, `dump-<yyyy-mm-dd-hhmm>-<reason>.dump`.
//!
//! The dump itself is made by the instance's `mysqldump` (see `runtime::mysql`); this module
//! names the files, compresses the dump and lists the backups of an instance.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use flate2::Compression;
use flate2::write::GzEncoder;

use crate::api::{BackupInfo, BackupReason};
use crate::databases::instance::Engine;
use crate::platform::windows::LocalTime;

/// The file name ending of every backup.
pub const BACKUP_SUFFIX: &str = ".sql.gz";

/// The file name ending of every MongoDB backup.
pub const MONGODB_BACKUP_SUFFIX: &str = ".archive.gz";

/// The file name ending of every Meilisearch backup (a Meilisearch dump).
pub const MEILISEARCH_BACKUP_SUFFIX: &str = ".dump";

/// The name a Meilisearch backup has in place of a database: the dump holds the whole
/// instance.
pub const MEILISEARCH_DUMP_NAME: &str = "dump";

/// What a Meilisearch Backup task names in place of a database ("Backing up all indexes on
/// meilisearch-1.59"): a dump holds the whole instance.
pub const MEILISEARCH_DUMP_SUBJECT: &str = "all indexes";

/// Returns the file name ending of an engine's backups: `.archive.gz` for MongoDB,
/// `.dump` for Meilisearch, `.sql.gz` for the others.
///
/// * `engine` - the engine.
pub fn backup_suffix(engine: Engine) -> &'static str {
    match engine {
        Engine::Mongodb => MONGODB_BACKUP_SUFFIX,
        Engine::Meilisearch => MEILISEARCH_BACKUP_SUFFIX,
        Engine::Mysql | Engine::Mariadb | Engine::Postgresql | Engine::Redis => BACKUP_SUFFIX,
    }
}

/// How much of the dump is read and compressed at a time.
const CHUNK: usize = 1024 * 1024;

/// Returns the file name of a backup made at `time`:
/// `<db>-<yyyy-mm-dd-hhmm>-<reason><suffix>`, such as `shop-2026-12-01-0930-manual.sql.gz`.
/// Backups made before the reason was recorded have no `-<reason>` part (design updates AJ).
///
/// * `database` - the database name.
/// * `time` - when the backup was made, local time.
/// * `reason` - why it was made.
/// * `suffix` - the ending, from [`backup_suffix`].
pub fn backup_name(database: &str, time: &LocalTime, reason: BackupReason, suffix: &str) -> String {
    format!(
        "{database}-{:04}-{:02}-{:02}-{:02}{:02}-{}{suffix}",
        time.year,
        time.month,
        time.day,
        time.hour,
        time.minute,
        reason.tag()
    )
}

/// Returns a path for a new backup in `folder` that does not exist yet, finished or still
/// being written (`.part`). A second backup in the same minute gets `-2`, `-3` and so on
/// before the ending.
///
/// * `folder` - `<data>\backups\<instance>`.
/// * `database` - the database name.
/// * `time` - when the backup is made, local time.
/// * `reason` - why it is made.
/// * `suffix` - the ending, from [`backup_suffix`].
pub fn new_backup_path(
    folder: &Path,
    database: &str,
    time: &LocalTime,
    reason: BackupReason,
    suffix: &str,
) -> PathBuf {
    let name = backup_name(database, time, reason, suffix);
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
/// * `file_name` - the file name, such as `shop-2026-12-01-0930-manual.sql.gz` or
///   `shop-2026-12-01-0930.archive.gz`.
pub fn database_of(file_name: &str) -> Option<String> {
    parse_backup_name(file_name).map(|(database, _)| database)
}

/// Reads the database and the reason back from a backup's file name.
///
/// * `file_name` - the file name.
///
/// Returns the database and the reason (`None` for a backup made before reasons were
/// recorded), or `None` when the name is not one of PenDevo's backup names.
pub fn parse_backup_name(file_name: &str) -> Option<(String, Option<BackupReason>)> {
    let stem = file_name
        .strip_suffix(BACKUP_SUFFIX)
        .or_else(|| file_name.strip_suffix(MONGODB_BACKUP_SUFFIX))
        .or_else(|| file_name.strip_suffix(MEILISEARCH_BACKUP_SUFFIX))?;
    for (position, character) in stem.char_indices() {
        if character != '-' || position == 0 {
            continue;
        }
        if let Some(reason) = read_after_name(&stem[position + 1..]) {
            return Some((stem[..position].to_owned(), reason));
        }
    }
    None
}

/// Returns when a backup was made, local time, as its file name says: `2026-12-01 09:30`.
///
/// * `file_name` - the backup's file name.
///
/// Returns the time, or `None` when the name is not one of PenDevo's backup names.
pub fn backup_time(file_name: &str) -> Option<String> {
    let (database, _) = parse_backup_name(file_name)?;
    let date = file_name.get(database.len() + 1..database.len() + 16)?;
    Some(format!(
        "{} {}:{}",
        &date[..10],
        &date[11..13],
        &date[13..15]
    ))
}

/// Reads the part after the database name: `yyyy-mm-dd-hhmm`, maybe followed by
/// `-<reason>`, maybe followed by `-<number>`.
///
/// * `text` - the part after the database name and its dash.
///
/// Returns the reason found (`Some(None)` when there is none), or `None` when the text does
/// not match.
fn read_after_name(text: &str) -> Option<Option<BackupReason>> {
    const DATE_LENGTH: usize = "yyyy-mm-dd-hhmm".len();
    let date = text.get(..DATE_LENGTH)?;
    if !is_date(date) {
        return None;
    }
    let mut rest = &text[DATE_LENGTH..];
    let mut reason = None;
    for known in BackupReason::ALL {
        let tag = format!("-{}", known.tag());
        if let Some(after) = rest.strip_prefix(tag.as_str())
            && (after.is_empty() || after.starts_with('-'))
        {
            reason = Some(known);
            rest = after;
            break;
        }
    }
    if rest.is_empty() {
        return Some(reason);
    }
    let number = rest.strip_prefix('-')?;
    let is_number =
        !number.is_empty() && number.chars().all(|character| character.is_ascii_digit());
    is_number.then_some(reason)
}

/// Checks a `yyyy-mm-dd-hhmm` date.
///
/// * `text` - the text to check.
fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 4 {
        return false;
    }
    let expected = [4, 2, 2, 4];
    parts.iter().zip(expected).all(|(part, length)| {
        part.len() == length && part.chars().all(|character| character.is_ascii_digit())
    })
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
        let Some((database, reason)) = parse_backup_name(&name) else {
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
            reason,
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

/// Compresses a dump into a `.gz` file next to it, reporting the bytes read.
///
/// * `source` - the dump.
/// * `partial` - the `.gz` file being written.
/// * `cancel` - stops the work when `true`.
/// * `progress` - called with the bytes read so far.
///
/// Returns the error when reading, writing or the cancel stopped it.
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

    fn manual_path(folder: &Path) -> PathBuf {
        new_backup_path(folder, "shop", &time(), BackupReason::Manual, BACKUP_SUFFIX)
    }

    fn temp_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_backup_is_named_after_the_database_the_minute_and_the_reason() {
        assert_eq!(
            backup_name("shop", &time(), BackupReason::Manual, BACKUP_SUFFIX),
            "shop-2026-12-01-0905-manual.sql.gz"
        );
        assert_eq!(
            backup_name("shop", &time(), BackupReason::BeforeDrop, BACKUP_SUFFIX),
            "shop-2026-12-01-0905-before-drop.sql.gz"
        );
    }

    /// Backups made before the reason was recorded keep being read, with no reason; new ones
    /// give theirs back, with or without a number.
    #[test]
    fn the_reason_is_read_back_and_old_names_have_none() {
        assert_eq!(
            parse_backup_name("shop-2026-12-01-0905.sql.gz"),
            Some(("shop".to_owned(), None))
        );
        assert_eq!(
            parse_backup_name("shop-2026-12-01-0905-2.sql.gz"),
            Some(("shop".to_owned(), None))
        );
        assert_eq!(
            parse_backup_name("my-shop-2026-12-01-0905-before-import.sql.gz"),
            Some(("my-shop".to_owned(), Some(BackupReason::BeforeImport)))
        );
        assert_eq!(
            parse_backup_name("shop-2026-12-01-0905-before-drop-3.archive.gz"),
            Some(("shop".to_owned(), Some(BackupReason::BeforeDrop)))
        );
        assert_eq!(
            parse_backup_name("shop-2026-12-01-0905-manual.sql.gz"),
            Some(("shop".to_owned(), Some(BackupReason::Manual)))
        );
        assert_eq!(parse_backup_name("shop-2026-12-01-0905-later.sql.gz"), None);
        assert_eq!(
            parse_backup_name("shop-2026-12-01-0905-manualx.sql.gz"),
            None
        );
        assert_eq!(
            parse_backup_name("shop-2026-12-01-0905-manual-.sql.gz"),
            None
        );
    }

    #[test]
    fn the_time_is_read_back_from_a_backup_name() {
        assert_eq!(
            backup_time("my-shop-2026-12-01-0905-before-import-2.sql.gz").as_deref(),
            Some("2026-12-01 09:05")
        );
        assert_eq!(backup_time("notes.sql.gz"), None);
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
            backup_name("shop", &time(), BackupReason::Manual, MONGODB_BACKUP_SUFFIX),
            "shop-2026-12-01-0905-manual.archive.gz"
        );
        assert_eq!(
            database_of("shop-2026-12-01-0905-3.archive.gz").as_deref(),
            Some("shop")
        );
        assert_eq!(database_of("shop-2026-12-01-0905.archive"), None);
        let folder = temp_folder("archive");
        let first = new_backup_path(
            &folder,
            "shop",
            &time(),
            BackupReason::Manual,
            MONGODB_BACKUP_SUFFIX,
        );
        std::fs::write(&first, b"x").unwrap();
        let second = new_backup_path(
            &folder,
            "shop",
            &time(),
            BackupReason::Manual,
            MONGODB_BACKUP_SUFFIX,
        );
        assert_eq!(
            second.file_name().unwrap(),
            "shop-2026-12-01-0905-manual-2.archive.gz"
        );
        assert_eq!(list_backups(&folder).len(), 1);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A Meilisearch dump is named `dump-<date>-<reason>.dump` and read back with its reason;
    /// the file Meilisearch itself names (`<yyyymmdd>-<hhmmssfff>.dump`) is not a backup.
    #[test]
    fn meilisearch_dumps_are_named_and_read_back_like_the_others() {
        assert_eq!(backup_suffix(Engine::Meilisearch), ".dump");
        assert_eq!(
            backup_name(
                MEILISEARCH_DUMP_NAME,
                &time(),
                BackupReason::BeforeRestore,
                MEILISEARCH_BACKUP_SUFFIX
            ),
            "dump-2026-12-01-0905-before-restore.dump"
        );
        assert_eq!(
            parse_backup_name("dump-2026-12-01-0905-manual-2.dump"),
            Some(("dump".to_owned(), Some(BackupReason::Manual)))
        );
        assert_eq!(
            parse_backup_name("dump-2026-12-01-0905-before-restore.dump"),
            Some(("dump".to_owned(), Some(BackupReason::BeforeRestore)))
        );
        assert_eq!(parse_backup_name("20261204-152135605.dump"), None);
        let folder = temp_folder("dump");
        std::fs::write(folder.join("20261204-152135605.dump"), b"x").unwrap();
        std::fs::write(folder.join("dump-2026-12-01-0905-manual.dump"), b"xy").unwrap();
        let backups = list_backups(&folder);
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].reason, Some(BackupReason::Manual));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_second_backup_in_the_same_minute_gets_a_number() {
        let folder = temp_folder("numbered");
        let first = manual_path(&folder);
        std::fs::write(&first, b"x").unwrap();
        let second = manual_path(&folder);
        assert_eq!(
            second.file_name().unwrap(),
            "shop-2026-12-01-0905-manual-2.sql.gz"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A backup still being written (its `.part`) holds its name, so a second backup of the
    /// same database in the same minute never writes into the same file.
    #[test]
    fn a_backup_being_written_keeps_its_name() {
        let folder = temp_folder("partial");
        let first = manual_path(&folder);
        std::fs::write(partial_path(&first), b"x").unwrap();
        let second = manual_path(&folder);
        assert_eq!(
            second.file_name().unwrap(),
            "shop-2026-12-01-0905-manual-2.sql.gz"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn backups_are_listed_newest_first_and_other_files_are_skipped() {
        let folder = temp_folder("list");
        std::fs::write(folder.join("shop-2026-12-01-0905.sql.gz"), b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            folder.join("blog-2026-12-01-0910-before-drop.sql.gz"),
            b"newer",
        )
        .unwrap();
        std::fs::write(folder.join("notes.txt"), b"x").unwrap();
        let backups = list_backups(&folder);
        let names: Vec<&str> = backups
            .iter()
            .map(|backup| backup.database.as_str())
            .collect();
        assert_eq!(names, ["blog", "shop"]);
        assert_eq!(backups[0].size_bytes, 5);
        assert_eq!(backups[0].reason, Some(BackupReason::BeforeDrop));
        assert_eq!(backups[1].reason, None);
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
