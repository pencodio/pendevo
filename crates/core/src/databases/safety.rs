//! The safety layers of a restore, an import that drops all tables first, and a drop (roadmap
//! 22.7a), shared by the Databases page and the `pendevo db` commands:
//!
//! 1. the backup made first must read back whole (a full gzip pass and the engine's dump
//!    header), or nothing is touched;
//! 2. the file to load is checked first: a whole gzip, and the right engine's dump;
//! 3. a trial load into [`check_database_name`] (done by the engine);
//! 4. a failed load puts the backup made first back (done by the engine);
//! 5. the last [`SAFETY_BACKUPS_KEPT`] safety backups of a database are kept, and the result
//!    names the backup and the command that undoes the change ([`restore_command`]);
//! 6. the free disk space is checked first ([`check_free_space`]).
//!
//! This module holds the checks that need no server; the engine runs the steps in order.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use flate2::read::MultiGzDecoder;

use crate::api::{BackupInfo, BackupReason};
use crate::databases::backup::list_backups;
use crate::databases::instance::Engine;

/// How many safety backups (before a drop, an import or a restore) of one database are kept;
/// older ones are removed after a new one is made. Manual backups are never removed.
pub const SAFETY_BACKUPS_KEPT: usize = 5;

/// What the trial load's temporary database adds to the database's name.
pub const CHECK_SUFFIX: &str = "__restore_check";

/// How much of a dump's start is read to tell which program made it.
const HEAD_BYTES: usize = 8192;

/// The first four bytes of a `mongodump --archive` file (the archive's magic number,
/// 0x8199e26d, little-endian).
const MONGODUMP_MAGIC: [u8; 4] = [0x6d, 0xe2, 0x99, 0x81];

/// How much is read at a time in a full pass.
const CHUNK: usize = 1024 * 1024;

/// Why a check stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckFailure {
    /// Cancel was clicked.
    Cancelled,
    /// The file is not fit to load, and why, in words for the user.
    Refused(String),
}

/// Returns whether a backup is a safety backup: one PenDevo made by itself before a drop, an
/// import or a restore.
///
/// * `reason` - the backup's reason, read from its file name.
pub fn is_safety_backup(reason: Option<BackupReason>) -> bool {
    matches!(
        reason,
        Some(BackupReason::BeforeDrop | BackupReason::BeforeImport | BackupReason::BeforeRestore)
    )
}

/// Returns the name of the temporary database a trial load goes into: the database's name
/// with [`CHECK_SUFFIX`], the name shortened first when the whole would be too long for the
/// engine.
///
/// * `database` - the database being restored or imported into (a checked name: lowercase
///   letters, digits and underscores).
/// * `engine` - the instance's engine.
pub fn check_database_name(database: &str, engine: Engine) -> String {
    let longest = match engine {
        Engine::Mysql | Engine::Mariadb => 64,
        _ => 63,
    };
    let room = longest - CHECK_SUFFIX.len();
    let base = database.get(..room).unwrap_or(database);
    format!("{base}{CHECK_SUFFIX}")
}

/// Which program made a dump, read from its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DumpMaker {
    /// `mysqldump` or `mariadb-dump` ("-- MySQL dump", "-- MariaDB dump").
    Mysqldump,
    /// Another MySQL tool: phpMyAdmin or Adminer.
    MysqlTool,
    /// `pg_dump` ("-- PostgreSQL database dump").
    PgDump,
    /// A `mongodump --archive` file.
    Mongodump,
    /// Text from a program not known here.
    OtherText,
    /// Bytes that are not text.
    Binary,
    /// Nothing at all.
    Empty,
}

/// Tells which program made a dump.
///
/// * `head` - the first bytes of the dump, after decompression.
pub fn dump_maker(head: &[u8]) -> DumpMaker {
    if head.is_empty() {
        return DumpMaker::Empty;
    }
    if head.starts_with(&MONGODUMP_MAGIC) {
        return DumpMaker::Mongodump;
    }
    let head = &head[..head.len().min(HEAD_BYTES)];
    if head.contains(&0) {
        return DumpMaker::Binary;
    }
    let text = String::from_utf8_lossy(head);
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.starts_with("-- MySQL dump") || line.starts_with("-- MariaDB dump") {
            return DumpMaker::Mysqldump;
        }
        if line.starts_with("-- PostgreSQL database dump") {
            return DumpMaker::PgDump;
        }
        if line.starts_with("-- phpMyAdmin SQL Dump") || line.starts_with("-- Adminer ") {
            return DumpMaker::MysqlTool;
        }
    }
    DumpMaker::OtherText
}

/// Returns the program whose dumps an engine restores, for messages.
///
/// * `engine` - the engine.
fn expected_maker(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgresql => "pg_dump",
        Engine::Mongodb => "mongodump",
        _ => "mysqldump or mariadb-dump",
    }
}

/// Checks that a dump fits an engine.
///
/// * `file` - the file's name, for messages.
/// * `maker` - what made the dump.
/// * `engine` - the instance's engine.
/// * `strict` - a restore: only the engine's own dump program will do. Otherwise (an import
///   that drops tables first) text from other tools is taken too, as Import promises
///   (phpMyAdmin, Adminer, hosting panels), and only another engine's dump, a binary file or
///   an empty one is refused; the trial load checks the rest.
fn check_maker(file: &str, maker: DumpMaker, engine: Engine, strict: bool) -> Result<(), String> {
    let name = engine.display_name();
    let wrong_engine = |other: &str| {
        Err(format!(
            "{file} is a {other} dump, and a {name} database cannot load it. Pick a {} dump.",
            expected_maker(engine)
        ))
    };
    match maker {
        DumpMaker::Empty => return Err(format!("{file} is empty.")),
        DumpMaker::Binary if engine != Engine::Mongodb => {
            return Err(format!(
                "{file} is not an SQL dump: it holds bytes that are not text."
            ));
        }
        _ => {}
    }
    match engine {
        Engine::Mongodb => match maker {
            DumpMaker::Mongodump => Ok(()),
            DumpMaker::Mysqldump | DumpMaker::MysqlTool => wrong_engine("MySQL"),
            DumpMaker::PgDump => wrong_engine("PostgreSQL"),
            _ => Err(format!(
                "{file} is not a mongodump archive: it does not start as one."
            )),
        },
        Engine::Postgresql => match maker {
            DumpMaker::PgDump => Ok(()),
            DumpMaker::Mysqldump | DumpMaker::MysqlTool => wrong_engine("MySQL"),
            DumpMaker::Mongodump => wrong_engine("MongoDB"),
            DumpMaker::OtherText if !strict => Ok(()),
            _ => Err(format!(
                "{file} is not a pg_dump file: its first lines have no \"-- PostgreSQL database dump\" line."
            )),
        },
        _ => match maker {
            DumpMaker::Mysqldump => Ok(()),
            DumpMaker::MysqlTool | DumpMaker::OtherText if !strict => Ok(()),
            DumpMaker::PgDump => wrong_engine("PostgreSQL"),
            DumpMaker::Mongodump => wrong_engine("MongoDB"),
            _ => Err(format!(
                "{file} is not a mysqldump or mariadb-dump file: its first lines have no \"-- MySQL dump\" or \"-- MariaDB dump\" line."
            )),
        },
    }
}

/// Reads a stream to its end, keeping its first bytes.
///
/// * `reader` - the stream.
/// * `cancel` - stops the read when `true`.
///
/// Returns the first bytes, or the read error.
fn read_through(reader: &mut dyn Read, cancel: &AtomicBool) -> Result<Vec<u8>, ReadFailure> {
    let mut head = Vec::new();
    let mut buffer = vec![0u8; CHUNK];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(ReadFailure::Cancelled);
        }
        let count = reader.read(&mut buffer).map_err(ReadFailure::Io)?;
        if count == 0 {
            return Ok(head);
        }
        if head.len() < HEAD_BYTES {
            let take = count.min(HEAD_BYTES - head.len());
            head.extend_from_slice(&buffer[..take]);
        }
    }
}

/// Why a full pass stopped.
enum ReadFailure {
    Cancelled,
    Io(std::io::Error),
}

/// Returns a file's name for messages.
///
/// * `path` - the file.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Reads a file through, decompressing it when it is gzip, and returns its first bytes.
///
/// * `path` - the file.
/// * `gzip` - whether it is compressed.
/// * `cancel` - stops the read when `true`.
fn read_file_through(
    path: &Path,
    gzip: bool,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, CheckFailure> {
    let file = file_name(path);
    let opened = std::fs::File::open(path).map_err(|error| {
        CheckFailure::Refused(format!("Cannot open {}: {error}", path.display()))
    })?;
    let reader = std::io::BufReader::with_capacity(CHUNK, opened);
    let result = if gzip {
        read_through(&mut MultiGzDecoder::new(reader), cancel)
    } else {
        let mut reader = reader;
        read_through(&mut reader, cancel)
    };
    match result {
        Ok(head) => Ok(head),
        Err(ReadFailure::Cancelled) => Err(CheckFailure::Cancelled),
        Err(ReadFailure::Io(error)) if gzip => Err(CheckFailure::Refused(format!(
            "{file} is not a whole gzip file ({error}): it may be cut short or damaged."
        ))),
        Err(ReadFailure::Io(error)) => Err(CheckFailure::Refused(format!(
            "Cannot read {}: {error}",
            path.display()
        ))),
    }
}

/// Checks a backup PenDevo has just made before anything is changed: it must read back
/// whole (a full gzip pass) and be the engine's own dump.
///
/// * `path` - the backup.
/// * `engine` - the instance's engine.
/// * `cancel` - stops the check when `true`.
pub fn check_backup(path: &Path, engine: Engine, cancel: &AtomicBool) -> Result<(), CheckFailure> {
    let head = read_file_through(path, true, cancel)?;
    check_maker(&file_name(path), dump_maker(&head), engine, true).map_err(CheckFailure::Refused)
}

/// Checks the file a restore or an import that drops tables first will load, before anything
/// is changed: a `.gz` must be a whole gzip file, a `.zip` must read whole, and the dump must
/// fit the engine.
///
/// * `path` - the file.
/// * `engine` - the instance's engine.
/// * `strict` - a restore: only the engine's own dump program will do (see [`check_maker`]).
/// * `cancel` - stops the check when `true`.
pub fn check_dump(
    path: &Path,
    engine: Engine,
    strict: bool,
    cancel: &AtomicBool,
) -> Result<(), CheckFailure> {
    let file = file_name(path);
    let lower = file.to_lowercase();
    if lower.ends_with(".zip") {
        return if engine == Engine::Mongodb {
            check_zipped_mongodump(path, cancel)
        } else {
            let head = read_zipped_sql(path, cancel)?;
            check_maker(&file, dump_maker(&head), engine, strict).map_err(CheckFailure::Refused)
        };
    }
    let head = read_file_through(path, lower.ends_with(".gz"), cancel)?;
    check_maker(&file, dump_maker(&head), engine, strict).map_err(CheckFailure::Refused)
}

/// Reads the one `.sql` file of a `.zip` through (which checks its CRC) and returns its
/// first bytes.
///
/// * `path` - the archive.
/// * `cancel` - stops the read when `true`.
fn read_zipped_sql(path: &Path, cancel: &AtomicBool) -> Result<Vec<u8>, CheckFailure> {
    let file = file_name(path);
    let mut archive = open_zip(path)?;
    let mut sql_files = Vec::new();
    for index in 0..archive.len() {
        if let Ok(entry) = archive.by_index(index)
            && entry.is_file()
            && let Ok(name) = entry.name()
            && name.to_lowercase().ends_with(".sql")
        {
            sql_files.push(index);
        }
    }
    let [only] = sql_files[..] else {
        return Err(CheckFailure::Refused(format!(
            "{file} holds {} .sql files; it must hold exactly one.",
            sql_files.len()
        )));
    };
    let mut entry = archive.by_index(only).map_err(|error| {
        CheckFailure::Refused(format!("{file} is not a whole zip file ({error})."))
    })?;
    match read_through(&mut entry, cancel) {
        Ok(head) => Ok(head),
        Err(ReadFailure::Cancelled) => Err(CheckFailure::Cancelled),
        Err(ReadFailure::Io(error)) => Err(CheckFailure::Refused(format!(
            "{file} is not a whole zip file ({error}): it may be cut short or damaged."
        ))),
    }
}

/// Reads every file of a zipped `mongodump` folder through and checks it holds `.bson`
/// files.
///
/// * `path` - the archive.
/// * `cancel` - stops the read when `true`.
fn check_zipped_mongodump(path: &Path, cancel: &AtomicBool) -> Result<(), CheckFailure> {
    let file = file_name(path);
    let mut archive = open_zip(path)?;
    let mut collections = 0;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| {
            CheckFailure::Refused(format!("{file} is not a whole zip file ({error})."))
        })?;
        if !entry.is_file() {
            continue;
        }
        let name = entry.name().unwrap_or_default().to_lowercase();
        if name.ends_with(".bson") || name.ends_with(".bson.gz") {
            collections += 1;
        }
        match read_through(&mut entry, cancel) {
            Ok(_) => {}
            Err(ReadFailure::Cancelled) => return Err(CheckFailure::Cancelled),
            Err(ReadFailure::Io(error)) => {
                return Err(CheckFailure::Refused(format!(
                    "{file} is not a whole zip file ({error}): it may be cut short or damaged."
                )));
            }
        }
    }
    if collections == 0 {
        return Err(CheckFailure::Refused(format!(
            "{file} holds no .bson files, so it is not a zipped mongodump folder."
        )));
    }
    Ok(())
}

/// Opens a `.zip`.
///
/// * `path` - the archive.
fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>, CheckFailure> {
    let opened = std::fs::File::open(path).map_err(|error| {
        CheckFailure::Refused(format!("Cannot open {}: {error}", path.display()))
    })?;
    zip::ZipArchive::new(opened).map_err(|error| {
        CheckFailure::Refused(format!(
            "{} is not a readable zip ({error}).",
            file_name(path)
        ))
    })
}

/// Returns a size as people read it: `512 B`, `12 KB`, `1.5 MB`, `2.0 GB`.
///
/// * `bytes` - the size.
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    // Tenths of the unit, in whole numbers, so no float is needed.
    let mut tenths = bytes.saturating_mul(10) / 1024;
    let mut unit = 0;
    while tenths >= 10 * 1024 && unit + 1 < UNITS.len() {
        tenths /= 1024;
        unit += 1;
    }
    if tenths >= 100 {
        format!("{} {}", tenths / 10, UNITS[unit])
    } else {
        format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit])
    }
}

/// Checks the free disk space before a restore, an import that drops tables first, or a
/// drop. The estimate is the database's size (for the backup made first) plus the size of
/// the file to load.
///
/// * `database_bytes` - the database's size.
/// * `file_bytes` - the file's size; 0 for a drop.
/// * `free_bytes` - the free space on the drive of PenDevo's data folder.
/// * `drive` - that drive, for the message.
///
/// Returns what is needed against what is free when it does not fit.
pub fn check_free_space(
    database_bytes: u64,
    file_bytes: u64,
    free_bytes: u64,
    drive: &Path,
) -> Result<(), String> {
    let needed = database_bytes.saturating_add(file_bytes);
    if needed <= free_bytes {
        return Ok(());
    }
    Err(format!(
        "There is not enough free disk space on {}: about {} is needed (the database for the backup made first{}) and {} is free. Free some space, then try again.",
        drive.display(),
        size_text(needed),
        if file_bytes > 0 { " and the file" } else { "" },
        size_text(free_bytes)
    ))
}

/// Returns the drive a folder is on, such as `D:\`, for messages.
///
/// * `folder` - the folder.
pub fn drive_of(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .last()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| folder.to_path_buf())
}

/// Returns the safety backups of a database that are older than the newest
/// [`SAFETY_BACKUPS_KEPT`]. The newest backup is never among them, and neither are manual
/// backups or the files in `spare` (the backup being restored).
///
/// * `backups` - the instance's backups, newest first.
/// * `database` - the database.
/// * `spare` - files that must stay.
pub fn safety_backups_to_remove(
    backups: &[BackupInfo],
    database: &str,
    spare: &[&Path],
) -> Vec<PathBuf> {
    backups
        .iter()
        .filter(|backup| backup.database == database && is_safety_backup(backup.reason))
        .skip(SAFETY_BACKUPS_KEPT.max(1))
        .filter(|backup| !spare.contains(&backup.path.as_path()))
        .map(|backup| backup.path.clone())
        .collect()
}

/// Removes the safety backups of a database beyond the newest [`SAFETY_BACKUPS_KEPT`].
///
/// * `folder` - the instance's backup folder.
/// * `database` - the database.
/// * `spare` - files that must stay (the backup being restored).
///
/// Returns the files removed.
pub fn prune_safety_backups(folder: &Path, database: &str, spare: &[&Path]) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    for path in safety_backups_to_remove(&list_backups(folder), database, spare) {
        match std::fs::remove_file(&path) {
            Ok(()) => {
                tracing::info!("Removed the old safety backup {}", path.display());
                removed.push(path);
            }
            Err(error) => {
                tracing::warn!(
                    "Cannot remove the old safety backup {}: {error}",
                    path.display()
                );
            }
        }
    }
    removed
}

/// Returns the `pendevo` command that restores a backup into a database: the undo of a
/// restore, an import or a drop.
///
/// * `instance` - the instance.
/// * `database` - the database.
/// * `backup` - the backup file.
pub fn restore_command(instance: &str, database: &str, backup: &Path) -> String {
    format!(
        "pendevo db restore {database} {} --yes --instance {instance}",
        file_name(backup)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    const MARIADB_DUMP: &str = "/*M!999999\\- enable the sandbox mode */ \n-- MariaDB dump 10.19-11.4.3-MariaDB, for Win64 (AMD64)\n--\n-- Host: 127.0.0.1    Database: shop\nCREATE TABLE items (id INT);\n";
    const MYSQL_DUMP: &str = "-- MySQL dump 10.13  Distrib 8.4.3, for Win64 (x86_64)\n--\nCREATE TABLE items (id INT);\n";
    const PG_DUMP: &str = "--\n-- PostgreSQL database dump\n--\n\nSET statement_timeout = 0;\n";
    const PHPMYADMIN: &str =
        "-- phpMyAdmin SQL Dump\n-- version 5.2.1\nCREATE TABLE items (id INT);\n";

    fn temp_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-safety-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn refused(result: Result<(), CheckFailure>) -> String {
        match result {
            Err(CheckFailure::Refused(message)) => message,
            other => panic!("not refused: {other:?}"),
        }
    }

    fn not_cancelled() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn the_maker_of_a_dump_is_read_from_its_first_lines() {
        assert_eq!(dump_maker(MARIADB_DUMP.as_bytes()), DumpMaker::Mysqldump);
        assert_eq!(dump_maker(MYSQL_DUMP.as_bytes()), DumpMaker::Mysqldump);
        assert_eq!(dump_maker(PG_DUMP.as_bytes()), DumpMaker::PgDump);
        assert_eq!(dump_maker(PHPMYADMIN.as_bytes()), DumpMaker::MysqlTool);
        assert_eq!(
            dump_maker(b"CREATE TABLE a (b INT);\n"),
            DumpMaker::OtherText
        );
        assert_eq!(
            dump_maker(&[0x6d, 0xe2, 0x99, 0x81, 1, 0, 0]),
            DumpMaker::Mongodump
        );
        assert_eq!(dump_maker(&[1, 2, 0, 4]), DumpMaker::Binary);
        assert_eq!(dump_maker(b""), DumpMaker::Empty);
    }

    /// A restore takes only the engine's own dump program; an import that drops tables
    /// takes other tools' text too, but never another engine's dump.
    #[test]
    fn a_dump_of_another_engine_is_refused() {
        let strict = |maker, engine| check_maker("x.sql", maker, engine, true);
        let loose = |maker, engine| check_maker("x.sql", maker, engine, false);
        assert!(strict(DumpMaker::Mysqldump, Engine::Mariadb).is_ok());
        assert!(strict(DumpMaker::Mysqldump, Engine::Mysql).is_ok());
        assert!(strict(DumpMaker::PgDump, Engine::Postgresql).is_ok());
        assert!(strict(DumpMaker::Mongodump, Engine::Mongodb).is_ok());
        assert!(strict(DumpMaker::MysqlTool, Engine::Mariadb).is_err());
        assert!(strict(DumpMaker::OtherText, Engine::Postgresql).is_err());
        assert!(loose(DumpMaker::MysqlTool, Engine::Mariadb).is_ok());
        assert!(loose(DumpMaker::OtherText, Engine::Mysql).is_ok());
        assert!(loose(DumpMaker::OtherText, Engine::Postgresql).is_ok());
        let message = loose(DumpMaker::PgDump, Engine::Mariadb).unwrap_err();
        assert_eq!(
            message,
            "x.sql is a PostgreSQL dump, and a MariaDB database cannot load it. Pick a mysqldump or mariadb-dump dump."
        );
        assert!(loose(DumpMaker::Mysqldump, Engine::Postgresql).is_err());
        assert!(loose(DumpMaker::MysqlTool, Engine::Postgresql).is_err());
        assert!(loose(DumpMaker::OtherText, Engine::Mongodb).is_err());
        assert!(loose(DumpMaker::Binary, Engine::Mysql).is_err());
        assert!(loose(DumpMaker::Empty, Engine::Mongodb).is_err());
    }

    #[test]
    fn a_whole_gzip_dump_of_the_right_engine_passes() {
        let folder = temp_folder("whole");
        let backup = folder.join("shop-2026-12-05-0930-before-restore.sql.gz");
        std::fs::write(&backup, gzip(MARIADB_DUMP.as_bytes())).unwrap();
        assert_eq!(
            check_backup(&backup, Engine::Mariadb, &not_cancelled()),
            Ok(())
        );
        assert_eq!(
            check_dump(&backup, Engine::Mariadb, true, &not_cancelled()),
            Ok(())
        );
        let plain = folder.join("shop.sql");
        std::fs::write(&plain, PG_DUMP).unwrap();
        assert_eq!(
            check_dump(&plain, Engine::Postgresql, true, &not_cancelled()),
            Ok(())
        );
        let archive = folder.join("shop.archive.gz");
        std::fs::write(&archive, gzip(&[0x6d, 0xe2, 0x99, 0x81, 7, 7, 7])).unwrap();
        assert_eq!(
            check_backup(&archive, Engine::Mongodb, &not_cancelled()),
            Ok(())
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A gzip cut short (a backup whose disk filled up, a download that stopped) and a file
    /// that is not gzip at all are refused before anything is touched.
    #[test]
    fn a_corrupt_gzip_is_refused() {
        let folder = temp_folder("corrupt");
        let mut whole = gzip(MARIADB_DUMP.repeat(2000).as_bytes());
        whole.truncate(whole.len() / 2);
        let cut = folder.join("cut.sql.gz");
        std::fs::write(&cut, &whole).unwrap();
        let message = refused(check_backup(&cut, Engine::Mariadb, &not_cancelled()));
        assert!(
            message.starts_with("cut.sql.gz is not a whole gzip file"),
            "{message}"
        );
        let message = refused(check_dump(&cut, Engine::Mariadb, true, &not_cancelled()));
        assert!(message.contains("cut short or damaged"), "{message}");
        let plain = folder.join("plain.sql.gz");
        std::fs::write(&plain, MARIADB_DUMP).unwrap();
        let message = refused(check_dump(&plain, Engine::Mariadb, false, &not_cancelled()));
        assert!(
            message.starts_with("plain.sql.gz is not a whole gzip file"),
            "{message}"
        );
        let mut damaged = gzip(MARIADB_DUMP.repeat(200).as_bytes());
        let middle = damaged.len() / 2;
        damaged[middle] ^= 0xff;
        let flipped = folder.join("flipped.sql.gz");
        std::fs::write(&flipped, &damaged).unwrap();
        assert!(check_backup(&flipped, Engine::Mariadb, &not_cancelled()).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_wrong_engine_dump_file_is_refused() {
        let folder = temp_folder("engine");
        let pg = folder.join("pg.sql.gz");
        std::fs::write(&pg, gzip(PG_DUMP.as_bytes())).unwrap();
        let message = refused(check_dump(&pg, Engine::Mariadb, false, &not_cancelled()));
        assert!(message.contains("is a PostgreSQL dump"), "{message}");
        let other = folder.join("notes.sql");
        std::fs::write(&other, "INSERT INTO a VALUES (1);\n").unwrap();
        let message = refused(check_dump(&other, Engine::Mariadb, true, &not_cancelled()));
        assert!(
            message.contains("is not a mysqldump or mariadb-dump file"),
            "{message}"
        );
        assert_eq!(
            check_dump(&other, Engine::Mariadb, false, &not_cancelled()),
            Ok(())
        );
        let sql_archive = folder.join("shop.archive.gz");
        std::fs::write(&sql_archive, gzip(MYSQL_DUMP.as_bytes())).unwrap();
        let message = refused(check_dump(
            &sql_archive,
            Engine::Mongodb,
            false,
            &not_cancelled(),
        ));
        assert!(message.contains("is a MySQL dump"), "{message}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_zip_is_read_whole_and_its_sql_checked() {
        let folder = temp_folder("zip");
        let zip_path = folder.join("dump.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        writer
            .start_file("db/shop.sql", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(PG_DUMP.as_bytes()).unwrap();
        writer.finish().unwrap();
        assert_eq!(
            check_dump(&zip_path, Engine::Postgresql, true, &not_cancelled()),
            Ok(())
        );
        let message = refused(check_dump(
            &zip_path,
            Engine::Mysql,
            false,
            &not_cancelled(),
        ));
        assert!(message.contains("is a PostgreSQL dump"), "{message}");
        let message = refused(check_dump(
            &zip_path,
            Engine::Mongodb,
            false,
            &not_cancelled(),
        ));
        assert!(message.contains("holds no .bson files"), "{message}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_check_stops_on_cancel() {
        let folder = temp_folder("cancel");
        let backup = folder.join("shop.sql.gz");
        std::fs::write(&backup, gzip(MARIADB_DUMP.as_bytes())).unwrap();
        assert_eq!(
            check_backup(&backup, Engine::Mariadb, &AtomicBool::new(true)),
            Err(CheckFailure::Cancelled)
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_trial_database_name_fits_the_engine() {
        assert_eq!(
            check_database_name("shop", Engine::Mariadb),
            "shop__restore_check"
        );
        let long = "a".repeat(64);
        let mysql = check_database_name(&long, Engine::Mysql);
        assert_eq!(mysql.len(), 64);
        assert!(mysql.ends_with(CHECK_SUFFIX));
        assert_eq!(check_database_name(&long, Engine::Postgresql).len(), 63);
    }

    #[test]
    fn free_space_says_what_is_needed_and_what_is_free() {
        let drive = Path::new("D:\\");
        assert_eq!(check_free_space(100, 50, 150, drive), Ok(()));
        let message = check_free_space(
            1024 * 1024 * 1024,
            200 * 1024 * 1024,
            300 * 1024 * 1024,
            drive,
        )
        .unwrap_err();
        assert_eq!(
            message,
            "There is not enough free disk space on D:\\: about 1.1 GB is needed (the database for the backup made first and the file) and 300 MB is free. Free some space, then try again."
        );
        let message = check_free_space(2048, 0, 1024, drive).unwrap_err();
        assert!(
            message.contains("(the database for the backup made first)"),
            "{message}"
        );
        assert_eq!(
            drive_of(Path::new("D:\\pendevo\\data\\backups")),
            PathBuf::from("D:\\")
        );
    }

    fn backup(name: &str, reason: Option<BackupReason>, made_ms: u64) -> BackupInfo {
        BackupInfo {
            database: name.split('-').next().unwrap().to_owned(),
            path: PathBuf::from(format!("C:\\b\\{name}")),
            size_bytes: 1,
            made_ms,
            reason,
        }
    }

    /// The newest five safety backups of a database stay; manual backups, other databases'
    /// backups and the backup being restored are never removed.
    #[test]
    fn pruning_keeps_the_newest_safety_backups() {
        let mut backups = Vec::new();
        for number in 0..8u64 {
            let reason = match number % 3 {
                0 => BackupReason::BeforeDrop,
                1 => BackupReason::BeforeImport,
                _ => BackupReason::BeforeRestore,
            };
            backups.push(backup(
                &format!("shop-{number}"),
                Some(reason),
                100 - number,
            ));
        }
        backups.push(backup("shop-manual", Some(BackupReason::Manual), 10));
        backups.push(backup("shop-old", None, 5));
        backups.push(backup("blog-1", Some(BackupReason::BeforeDrop), 1));
        let removed = safety_backups_to_remove(&backups, "shop", &[]);
        let names: Vec<String> = removed
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["shop-5", "shop-6", "shop-7"]);
        let spared = PathBuf::from("C:\\b\\shop-6");
        let removed = safety_backups_to_remove(&backups, "shop", &[spared.as_path()]);
        assert_eq!(removed.len(), 2);
        assert!(!removed.contains(&spared));
        assert!(safety_backups_to_remove(&backups[..5], "shop", &[]).is_empty());
    }

    #[test]
    fn old_safety_backups_are_removed_from_the_folder() {
        let folder = temp_folder("prune");
        for minute in 0..7 {
            let name = format!("shop-2026-12-05-09{minute:02}-before-import.sql.gz");
            std::fs::write(folder.join(&name), b"x").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        std::fs::write(folder.join("shop-2026-12-05-0800-manual.sql.gz"), b"x").unwrap();
        let removed = prune_safety_backups(&folder, "shop", &[]);
        assert_eq!(removed.len(), 2);
        assert!(
            !folder
                .join("shop-2026-12-05-0900-before-import.sql.gz")
                .exists()
        );
        assert!(
            !folder
                .join("shop-2026-12-05-0901-before-import.sql.gz")
                .exists()
        );
        assert!(
            folder
                .join("shop-2026-12-05-0906-before-import.sql.gz")
                .exists()
        );
        assert!(folder.join("shop-2026-12-05-0800-manual.sql.gz").exists());
        assert_eq!(list_backups(&folder).len(), 6);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_undo_command_restores_the_backup_by_name() {
        assert_eq!(
            restore_command(
                "mariadb-11.8",
                "shop",
                Path::new(
                    "D:\\data\\backups\\mariadb-11.8\\shop-2026-12-05-0930-before-restore.sql.gz"
                )
            ),
            "pendevo db restore shop shop-2026-12-05-0930-before-restore.sql.gz --yes --instance mariadb-11.8"
        );
    }

    #[test]
    fn sizes_read_as_people_read_them() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(1023), "1023 B");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(20 * 1024), "20 KB");
        assert_eq!(size_text(5 * 1024 * 1024 + 300 * 1024), "5.2 MB");
        assert_eq!(size_text(3 * 1024 * 1024 * 1024), "3.0 GB");
    }
}
