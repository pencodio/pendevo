//! Temporary files of tasks: a guard that deletes a file when it goes out of scope, and the
//! start-up clean-up of the files a killed or closed PenDevo left behind.

use std::path::{Path, PathBuf};

use crate::catalog::ComponentKind;
use crate::catalog::pecl::STAGING_PREFIX;
use crate::paths::Paths;

/// A temporary file that is deleted when the guard is dropped, on every path out of the code
/// that made it (an error, an early return or a panic).
#[derive(Debug)]
pub struct TempFile {
    path: PathBuf,
}

impl TempFile {
    /// Takes charge of a file that is about to be written.
    ///
    /// * `path` - the file; it need not exist yet.
    pub fn new(path: PathBuf) -> TempFile {
        TempFile { path }
    }

    /// Returns the file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Deletes what tasks of an earlier PenDevo left behind when it was killed or closed in the
/// middle: in `<data>\downloads`, the unfinished downloads of installs (`*.download`),
/// Xdebug and PECL (`*.part`) and CMS templates (`template-*`); in each `<data>\bin\<kind>`,
/// the run-check logs of older PenDevo versions (`.tmp-*.check.log`); in each PHP build, the
/// staging folders of PECL installs (`.tmp-pecl-*`); in `<data>\run`, the plain dumps of backups (`*-backup-<id>.sql`), the
/// unpacked `.zip` imports (`*-import-<id>.sql`), the SQL files and client output of
/// `run_sql` (`*-sql-<pid>-<n>.sql` and `.out`, which can hold passwords) and the dump
/// output (`*-dump-<pid>-<n>.out`), the MySQL init files with pendevo_admin's password
/// (`<instance>-init.sql`), the MongoDB scripts and their output (`*-script-<pid>-<n>.js` and
/// `.out`), the Database Tools configs with a password (`*-tools-<pid>-<n>.yaml`) and the
/// unpacked zips of MongoDB imports (`*-import-<pid>-<n>` folders); in each `<data>\backups\<instance>`, the unfinished
/// `*.sql.gz.part` and `*.archive.gz.part` files. Nothing else is touched.
///
/// Call it while the engine loads: no task runs yet, and the single-instance lock keeps any
/// other PenDevo away from the same data folder.
///
/// * `paths` - the app folders.
///
/// Returns the number of files deleted.
pub fn clean_task_leftovers(paths: &Paths) -> usize {
    let mut deleted = 0;
    deleted += delete_matching(&paths.downloads(), is_unfinished_download);
    if let Ok(entries) = std::fs::read_dir(paths.bin()) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                deleted += delete_matching(&entry.path(), is_old_check_log);
            }
        }
    }
    let php = crate::builds::component_folder(&paths.bin(), ComponentKind::Php);
    if let Ok(entries) = std::fs::read_dir(php) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                deleted += delete_staging_folders(&entry.path());
            }
        }
    }
    deleted += delete_matching(&paths.run(), is_run_leftover);
    deleted += delete_import_folders(&paths.run());
    if let Ok(entries) = std::fs::read_dir(paths.backups()) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                deleted += delete_matching(&entry.path(), is_unfinished_backup);
            }
        }
    }
    deleted
}

/// Deletes the files of one folder whose name passes the test.
///
/// * `folder` - the folder; sub-folders are left alone.
/// * `test` - says whether a file name is a leftover.
///
/// Returns the number of files deleted.
fn delete_matching(folder: &Path, test: fn(&str) -> bool) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    let mut deleted = 0;
    for entry in entries.flatten() {
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_file && test(&name) && std::fs::remove_file(entry.path()).is_ok() {
            deleted += 1;
        }
    }
    deleted
}

/// Deletes the folders a MongoDB import unpacks a zipped `mongodump` folder into
/// (`<instance>-import-<pid>-<n>`).
///
/// * `run` - `<data>\run`.
///
/// Returns the number of folders deleted.
fn delete_import_folders(run: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(run) else {
        return 0;
    };
    let mut deleted = 0;
    for entry in entries.flatten() {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_folder
            && ends_with_numbers(&name, "-import-", 2)
            && std::fs::remove_dir_all(entry.path()).is_ok()
        {
            deleted += 1;
        }
    }
    deleted
}

/// Deletes the PECL staging folders of one PHP build.
///
/// * `php_dir` - the PHP build folder.
///
/// Returns the number of folders deleted.
fn delete_staging_folders(php_dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(php_dir) else {
        return 0;
    };
    let mut deleted = 0;
    for entry in entries.flatten() {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_folder
            && has_stem_after(&name, STAGING_PREFIX)
            && std::fs::remove_dir_all(entry.path()).is_ok()
        {
            deleted += 1;
        }
    }
    deleted
}

/// Returns whether a file in `<data>\run` is a temporary file of a database task.
///
/// * `name` - the file name.
fn is_run_leftover(name: &str) -> bool {
    if let Some(stem) = name.strip_suffix(".sql") {
        // A MySQL init file holds pendevo_admin's password; the start that needs one writes
        // it again, so a file a killed PenDevo left behind can go.
        if stem.len() > "-init".len() && stem.ends_with("-init") {
            return true;
        }
        return ends_with_numbers(stem, "-backup-", 1)
            || ends_with_numbers(stem, "-import-", 1)
            || ends_with_numbers(stem, "-sql-", 2);
    }
    if let Some(stem) = name.strip_suffix(".out") {
        return ends_with_numbers(stem, "-sql-", 2)
            || ends_with_numbers(stem, "-script-", 2)
            || ends_with_numbers(stem, "-dump-", 2);
    }
    // MongoDB: the mongosh scripts and the Database Tools config with pendevo_admin's
    // password.
    if let Some(stem) = name.strip_suffix(".js") {
        return ends_with_numbers(stem, "-script-", 2);
    }
    if let Some(stem) = name.strip_suffix(".yaml") {
        return ends_with_numbers(stem, "-tools-", 2);
    }
    false
}

/// Returns whether a file in `<data>\downloads` is a download of a PenDevo task: an install
/// (`php-8.4.15-x64.download`), an Xdebug or PECL DLL zip (`*.part`) or a CMS template
/// (`template-wordpress-6.8.zip`).
///
/// * `name` - the file name.
fn is_unfinished_download(name: &str) -> bool {
    let has_stem = |suffix: &str| name.len() > suffix.len() && name.ends_with(suffix);
    has_stem(".download") || has_stem(".part") || has_stem_after(name, "template-")
}

/// Returns whether a name starts with a prefix and has more after it.
///
/// * `name` - the file name.
/// * `prefix` - the start.
fn has_stem_after(name: &str, prefix: &str) -> bool {
    name.len() > prefix.len() && name.starts_with(prefix)
}

/// Returns whether a file in a component folder is the run-check log of an older PenDevo,
/// which wrote it beside the `.tmp-` staging folder (`.tmp-php-8.4.check.log`).
///
/// * `name` - the file name.
fn is_old_check_log(name: &str) -> bool {
    has_stem_after(name, ".tmp-") && name.ends_with(".check.log")
}

/// Returns whether a file in a backups folder is a backup that was never finished.
///
/// * `name` - the file name.
fn is_unfinished_backup(name: &str) -> bool {
    let has_stem = |suffix: &str| name.len() > suffix.len() && name.ends_with(suffix);
    has_stem(".sql.gz.part") || has_stem(".archive.gz.part")
}

/// Returns whether a name ends with a marker followed by a number of `-`-separated numbers,
/// with something before the marker: "mysql-8.4-sql-4120-7" ends with "-sql-" and 2 numbers.
///
/// * `stem` - the file name without its extension.
/// * `marker` - the word between dashes.
/// * `count` - how many numbers follow it.
fn ends_with_numbers(stem: &str, marker: &str, count: usize) -> bool {
    let Some(position) = stem.rfind(marker) else {
        return false;
    };
    if position == 0 {
        return false;
    }
    let numbers: Vec<&str> = stem[position + marker.len()..].split('-').collect();
    numbers.len() == count
        && numbers.iter().all(|number| {
            !number.is_empty() && number.chars().all(|character| character.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-temp-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_temp_file_is_deleted_when_its_guard_goes() {
        let folder = temp_root("guard");
        let path = folder.join("mysql-8.4-sql-1-1.sql");
        {
            let guard = TempFile::new(path.clone());
            std::fs::write(guard.path(), "SET PASSWORD").unwrap();
            assert!(path.is_file());
        }
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn only_the_task_leftovers_are_cleaned_at_start() {
        let root = temp_root("start");
        let paths = Paths::at(&root);
        let run = paths.run();
        let backups = paths.instance_backups("mysql-8.4");
        let downloads = paths.downloads();
        let php = paths.bin().join("php");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&php).unwrap();
        let leftovers = [
            downloads.join("php-8.4.15-x64.download"),
            downloads.join("mysql-8.4.7.download"),
            downloads.join("php_xdebug-3.4.7-8.4-nts-vs17-x86_64.dll.12.part"),
            downloads.join("php_imagick-3.8.1-8.4-nts-vs17-x64.zip.13.part"),
            downloads.join("template-wordpress-6.8.3.zip"),
            php.join(".tmp-php-8.4.check.log"),
            run.join("mysql-8.4-shop-backup-12.sql"),
            run.join("mysql-8.4-import-13.sql"),
            run.join("mysql-8.4-sql-4120-7.sql"),
            run.join("mysql-8.4-sql-4120-7.out"),
            run.join("pg-18-dump-4120-8.out"),
            run.join("mysql-8.4-init.sql"),
            backups.join("shop-2026-12-03-0905.sql.gz.part"),
            run.join("mongodb-8.0-script-4120-9.js"),
            run.join("mongodb-8.0-script-4120-9.out"),
            run.join("mongodb-8.0-tools-4120-10.yaml"),
            backups.join("shop-2026-12-03-0905.archive.gz.part"),
        ];
        let kept = [
            downloads.join("notes.txt"),
            php.join("php-8.4.15-nts-Win32-vs17-x64.zip"),
            run.join("mysql-8.4.pid"),
            run.join("-init.sql"),
            run.join("pg-18-ready.out"),
            run.join("running.json"),
            run.join("notes-backup-x.sql"),
            backups.join("shop-2026-12-03-0905.sql.gz"),
            backups.join("shop-2026-12-03-0905.archive.gz"),
            run.join("mongod.yaml"),
        ];
        for path in leftovers.iter().chain(kept.iter()) {
            std::fs::write(path, "x").unwrap();
        }
        // A PECL install killed in the middle left its staging folder in a PHP build.
        let build =
            crate::builds::component_folder(&paths.bin(), ComponentKind::Php).join("8.4.15");
        let staging = crate::catalog::pecl::staging_dir(&build, "imagick", 14);
        std::fs::create_dir_all(staging.join("ext")).unwrap();
        std::fs::write(staging.join("ext").join("php_imagick.dll"), "x").unwrap();
        std::fs::create_dir_all(build.join("ext")).unwrap();
        // A MongoDB import of a zipped folder left what it unpacked; mongosh's own settings
        // folder stays.
        let unpacked = run.join("mongodb-8.0-import-4120-11");
        std::fs::create_dir_all(unpacked.join("dump").join("shop")).unwrap();
        std::fs::write(unpacked.join("dump").join("shop").join("items.bson"), "x").unwrap();
        std::fs::create_dir_all(run.join("mongosh").join("Local")).unwrap();
        assert_eq!(clean_task_leftovers(&paths), leftovers.len() + 2);
        assert!(!unpacked.exists());
        assert!(run.join("mongosh").join("Local").is_dir());
        assert!(!staging.exists());
        assert!(build.join("ext").is_dir());
        for path in &leftovers {
            assert!(!path.exists(), "{} was left", path.display());
        }
        for path in &kept {
            assert!(path.exists(), "{} was deleted", path.display());
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
