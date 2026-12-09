//! Processes left from an earlier PenDevo session (spec: "Crash safety and orphan
//! recovery"). Job Objects end every service when PenDevo ends, so this only matters for what
//! slips through. The engine records each running service in `run\processes.json`; at the next
//! launch the records whose process still runs are offered as Re-attach or Stop.
//!
//! A record matches a running process only when the PID, the creation time and the program
//! are all the same, because Windows gives the ID of an ended process to a new one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::platform::windows::process_identity;
use crate::settings::{read_json, write_json};

/// The file in `<data>\run` that holds the records.
pub const RECORD_FILE: &str = "processes.json";

/// The service a recorded process belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Owner {
    /// One process of a project, by its key ("php-cgi", "nginx", "app").
    Process {
        project: String,
        process: String,
    },
    /// A MySQL or Redis instance.
    Instance {
        name: String,
    },
    Proxy,
    Mailpit,
}

/// One running service process, as recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub owner: Owner,
    pub pid: u32,
    /// When the process started, as a `FILETIME` (see `ProcessIdentity`).
    pub created: u64,
    pub program: PathBuf,
}

/// Writes the records, replacing the earlier ones.
///
/// * `run` - `<data>\run`.
/// * `records` - every service process that runs now.
///
/// Returns the error when the file cannot be written.
pub fn save(run: &Path, records: &[Record]) -> Result<(), crate::settings::SettingsError> {
    write_json(&run.join(RECORD_FILE), &records)
}

/// Reads the records of the last session; a missing or broken file gives none.
///
/// * `run` - `<data>\run`.
pub fn load(run: &Path) -> Vec<Record> {
    read_json(&run.join(RECORD_FILE))
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Returns whether a recorded process still runs: the same PID, started at the same time,
/// from the same program.
///
/// * `record` - the record.
pub fn still_runs(record: &Record) -> bool {
    match process_identity(record.pid) {
        Ok(identity) => {
            identity.created == record.created && same_path(&identity.program, &record.program)
        }
        Err(_) => false,
    }
}

/// Returns the records of the last session whose processes still run.
///
/// * `run` - `<data>\run`.
pub fn find(run: &Path) -> Vec<Record> {
    let mut alive = Vec::new();
    for record in load(run) {
        if still_runs(&record) {
            alive.push(record);
        }
    }
    alive
}

/// Returns whether a program lives under a folder, compared the way Windows compares paths.
///
/// * `program` - the program's full path.
/// * `folder` - the folder, for example `<data>\bin`.
pub fn is_under(program: &Path, folder: &Path) -> bool {
    let program = normalized(program);
    let mut folder = normalized(folder);
    if !folder.ends_with('\\') {
        folder.push('\\');
    }
    program.starts_with(&folder)
}

/// Compares two paths the way Windows does: without case, `/` and `\` alike.
fn same_path(first: &Path, second: &Path) -> bool {
    normalized(first) == normalized(second)
}

/// Lower case with backslashes, for comparing paths.
fn normalized(path: &Path) -> String {
    path.to_string_lossy().to_lowercase().replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_matches_its_record_and_a_changed_one_does_not() {
        let pid = std::process::id();
        let identity = process_identity(pid).unwrap();
        let record = Record {
            owner: Owner::Proxy,
            pid,
            created: identity.created,
            program: PathBuf::from(identity.program.to_string_lossy().to_uppercase()),
        };
        assert!(still_runs(&record));
        let reused = Record {
            created: identity.created + 1,
            ..record.clone()
        };
        assert!(!still_runs(&reused), "same PID, another process");
        let other_program = Record {
            program: PathBuf::from("C:\\other.exe"),
            ..record
        };
        assert!(!still_runs(&other_program));
    }

    #[test]
    fn records_round_trip_and_a_missing_file_gives_none() {
        let run = std::env::temp_dir().join(format!("pendevo-leftovers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&run);
        assert!(load(&run).is_empty());
        std::fs::create_dir_all(&run).unwrap();
        let records = vec![
            Record {
                owner: Owner::Process {
                    project: "shop".to_owned(),
                    process: "php-cgi".to_owned(),
                },
                pid: 10,
                created: 20,
                program: PathBuf::from("D:\\PenDevo\\data\\bin\\php\\8.4\\php-cgi.exe"),
            },
            Record {
                owner: Owner::Instance {
                    name: "mysql-8.4".to_owned(),
                },
                pid: 11,
                created: 21,
                program: PathBuf::from("D:\\PenDevo\\data\\bin\\mysql\\8.4\\bin\\mysqld.exe"),
            },
        ];
        save(&run, &records).unwrap();
        assert_eq!(load(&run), records);
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn programs_under_the_bin_folder_are_recognised() {
        let bin = Path::new("D:\\PenDevo\\data\\bin");
        assert!(is_under(
            Path::new("d:/pendevo/data/bin/php/8.4/php-cgi.exe"),
            bin
        ));
        assert!(!is_under(
            Path::new("D:\\PenDevo\\data\\binary\\x.exe"),
            bin
        ));
        assert!(!is_under(Path::new("C:\\Windows\\System32\\cmd.exe"), bin));
    }
}
