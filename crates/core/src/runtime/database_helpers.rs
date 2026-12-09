//! Helpers the database runtimes share (MySQL, PostgreSQL, MongoDB and Meilisearch): data
//! folders, config files, saved passwords, the import log and the database list.

use std::path::{Path, PathBuf};

use crate::databases::instance::Instance;
use crate::databases::secret::Secret;
use crate::paths::Paths;
use crate::runtime::RunError;
use crate::runtime::mysql::DatabaseSize;

/// Returns whether a folder is empty or missing, so a new data folder can be made in it.
///
/// * `folder` - the folder.
pub(crate) fn is_empty_folder(folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => true,
    }
}

/// Writes a text file, making its folder first.
///
/// * `path` - the file.
/// * `text` - what it holds.
///
/// Returns the write error, if any.
pub(crate) fn write(path: &Path, text: &str) -> Result<(), RunError> {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    std::fs::write(path, text).map_err(|source| RunError::Io {
        action: "write",
        path: path.to_path_buf(),
        source,
    })
}

/// Encrypts a password with Windows DPAPI for the instance's saved settings.
///
/// * `password` - the password.
///
/// Returns the encrypted password, or why it cannot be encrypted.
pub(crate) fn protect(password: &str) -> Result<Secret, RunError> {
    Secret::protect(password).map_err(|error| RunError::Database {
        message: format!("Cannot encrypt the password with Windows DPAPI: {error}"),
    })
}

/// Returns `<data>\logs\instances\<instance>\import.log`, where the output of the import
/// tools (`mysql`, `psql`, `mongodump` and `mongorestore`) is kept.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
pub fn import_log(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_logs(&instance.name).join("import.log")
}

/// Returns the last lines a log got after `start`, joined into one line.
///
/// * `log` - the log file.
/// * `start` - the log's size before the work began, in bytes.
pub(crate) fn log_tail_since(log: &Path, start: u64) -> String {
    let text = std::fs::read(log).unwrap_or_default();
    let start = usize::try_from(start).unwrap_or(0).min(text.len());
    let added = String::from_utf8_lossy(&text[start..]).into_owned();
    let lines: Vec<&str> = added
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let first = lines.len().saturating_sub(3);
    lines[first..].join(" ")
}

/// Reads the rows of the database list: a name and a size, separated by a tab. Lines
/// without a tab (output of other statements) are skipped.
///
/// * `output` - the client's output.
///
/// Returns the databases with their sizes in bytes.
pub fn parse_database_sizes(output: &str) -> Vec<DatabaseSize> {
    let mut list = Vec::new();
    for line in output.lines() {
        let mut columns = line.split('\t');
        let (Some(name), Some(size)) = (columns.next(), columns.next()) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        list.push(DatabaseSize {
            name: name.to_owned(),
            size_bytes: size.trim().parse().unwrap_or(0),
        });
    }
    list
}
