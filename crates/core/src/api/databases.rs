//! Views of database instances: status, connection details, databases and backups.

use std::path::PathBuf;

use super::{LogFile, ProcessState};
use crate::databases::instance::{Engine, Instance};
use crate::ports::Port;
use crate::project::ProjectId;

/// One database instance with its live state.
#[derive(Debug, Clone)]
pub struct InstanceView {
    pub instance: Instance,
    pub state: ProcessState,
    pub pid: Option<u32>,
    /// Size of the data folder in bytes.
    pub disk_bytes: Option<u64>,
    /// The databases, read from the running server.
    pub databases: Vec<DatabaseInfo>,
    /// Databases whose Create database was sent and has not ended yet; the Databases table
    /// shows each as a greyed "Creating…" row (design updates AL).
    pub creating: Vec<String>,
    /// Databases whose Drop runs (its backup first, then the drop); the Databases table
    /// greys their rows with "Dropping…" until they are gone (design updates AL).
    pub dropping: Vec<String>,
    /// What the instance is doing, for a spinner ("Initializing", "Stopping").
    pub busy: Option<String>,
    /// The instance waits for its turn in the start queue (roadmap 40.4): the app shows it as
    /// Starting, the start page (6.1) as Waiting, since its start has not begun.
    pub queued: bool,
    /// The one status every page and the tray show for the instance, with the same words.
    pub status: InstanceStatus,
    pub logs: Vec<LogFile>,
    /// PenDevo backups of this instance, newest first. The backup folder is read when the
    /// instance's page asks for it ([`Command::ReadBackups`]), not at start.
    pub backups: Vec<BackupInfo>,
    /// The backup folder has been read; until then `backups` is empty.
    pub backups_read: bool,
    /// `<data>\backups\<instance>`, for Open folder.
    pub backups_folder: PathBuf,
    pub started_ms: Option<u64>,
    /// The instance's override file (`my.override.ini` or `redis.override.conf`); it may not
    /// exist before the first start.
    pub override_file: PathBuf,
    /// The projects whose Start with lists this instance, for Remove instance (2.9).
    pub linked_by: Vec<ProjectId>,
    /// How a project connects to the instance, for the project page (1.3j).
    pub connection: ConnectionDetails,
    /// Meilisearch: the indexes with their document counts, read from the running server
    /// (design updates AO.4); empty for the other engines and while the instance is stopped.
    pub indexes: Vec<IndexInfo>,
    /// Meilisearch: what the Copy key menu knows about the instance's default search key,
    /// read when the menu opens ([`Command::ReadSearchKey`]); `None` until it is asked. The
    /// key itself is never kept (design updates BG.4).
    pub search_key: Option<SearchKeyState>,
    /// While the instance has been coming up for [`START_LINE_AFTER_MS`] or more: the last
    /// line its server log got since the start, so a long start shows it is working (design
    /// updates AZ). `None` otherwise.
    pub start_line: Option<String>,
    /// Why the last start did not work ("MySQL mysql-8.4 took longer than 20 minutes to
    /// start, so PenDevo stopped it. See …"); `None` after a start that worked or before any.
    pub start_error: Option<String>,
}

/// How long an instance comes up before its row shows the last line of its server log.
pub const START_LINE_AFTER_MS: u64 = 10_000;

/// One index of a Meilisearch instance (design updates AO.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexInfo {
    pub name: String,
    pub documents: u64,
}

/// What a read of a Meilisearch instance's default search key found, for the Search key item
/// of the Copy key menu (design updates BG.4). It never holds the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchKeyState {
    /// The read runs.
    Reading,
    /// Meilisearch has its "Default Search API Key": the item copies it.
    Found,
    /// The instance is not running.
    NotRunning,
    /// Meilisearch has no "Default Search API Key" (it was deleted in the dashboard).
    Missing,
    /// The read failed; the message says why.
    Failed(String),
}

/// Which key the Copy key menu of a Meilisearch instance copies (design updates BG.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeilisearchKey {
    /// The master key PenDevo made, for server code and the dashboard.
    Master,
    /// Meilisearch's "Default Search API Key", which can only search.
    Search,
}

/// How a project connects to a database instance (1.3j). PenDevo shows these to copy and never
/// writes them into project files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionDetails {
    pub engine: Engine,
    /// Always `127.0.0.1`.
    pub host: String,
    pub port: Port,
    /// The user a project connects as when it has none of its own: `root` on MySQL and
    /// MariaDB, `postgres` on PostgreSQL, `pendevo_admin` on MongoDB with authentication on;
    /// `None` for Redis and for MongoDB with authentication off.
    pub user: Option<String>,
    /// That user's password, still encrypted with DPAPI (the UI reveals it only for Copy);
    /// `None` when there is none.
    pub password: Option<crate::databases::secret::Secret>,
    /// The databases of a SQL or MongoDB instance, as the Databases page reads them from the
    /// running server; empty for Redis and while the instance is stopped.
    pub databases: Vec<String>,
}

impl ConnectionDetails {
    /// Returns how a project connects to an instance. The engine (and on MongoDB the
    /// authentication switch) decides the user and which password applies.
    ///
    /// * `instance` - the instance.
    /// * `databases` - its databases as last read from the running server.
    pub fn for_instance(instance: &Instance, databases: &[DatabaseInfo]) -> ConnectionDetails {
        let names = if instance.engine.has_databases() {
            databases
                .iter()
                .map(|database| database.name.clone())
                .collect()
        } else {
            Vec::new()
        };
        ConnectionDetails {
            engine: instance.engine,
            host: "127.0.0.1".to_owned(),
            port: instance.port,
            user: instance.default_user().map(str::to_owned),
            password: instance.default_password().cloned(),
            databases: names,
        }
    }

    /// Returns whether connecting needs a password.
    pub fn has_password(&self) -> bool {
        self.password.is_some()
    }
}

/// The status of a database instance, as every page and the tray show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceStatus {
    /// The data folder is being created on the first start.
    Initializing,
    Starting,
    Restarting,
    /// A Meilisearch instance restarts with a dump that replaces all its data (design updates
    /// AO.7).
    Restoring,
    Running,
    Stopping,
    Stopped,
    Crashed,
}

impl InstanceStatus {
    /// Works out the status from what a worker does and the server's state.
    ///
    /// * `busy` - what a worker does now ("Initializing", "Starting", "Restarting",
    ///   "Restoring", "Stopping"), or `None`.
    /// * `state` - the server's state.
    pub fn from_parts(busy: Option<&str>, state: &ProcessState) -> InstanceStatus {
        match busy {
            Some("Initializing") => return InstanceStatus::Initializing,
            Some("Restarting") => return InstanceStatus::Restarting,
            Some("Restoring") => return InstanceStatus::Restoring,
            Some("Stopping") => return InstanceStatus::Stopping,
            Some(_) => return InstanceStatus::Starting,
            None => {}
        }
        match state {
            ProcessState::Running => InstanceStatus::Running,
            ProcessState::Starting | ProcessState::Waiting { .. } => InstanceStatus::Starting,
            ProcessState::Stopping => InstanceStatus::Stopping,
            ProcessState::Crashed { .. } | ProcessState::Failed { .. } => InstanceStatus::Crashed,
            ProcessState::Stopped | ProcessState::Done { .. } | ProcessState::Skipped => {
                InstanceStatus::Stopped
            }
        }
    }

    /// Returns the status in words, capitalised: "Initializing", "Running".
    pub fn word(self) -> &'static str {
        match self {
            InstanceStatus::Initializing => "Initializing",
            InstanceStatus::Starting => "Starting",
            InstanceStatus::Restarting => "Restarting",
            InstanceStatus::Restoring => "Restoring",
            InstanceStatus::Running => "Running",
            InstanceStatus::Stopping => "Stopping",
            InstanceStatus::Stopped => "Stopped",
            InstanceStatus::Crashed => "Crashed",
        }
    }

    /// Returns whether a start, restart or stop is under way.
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            InstanceStatus::Initializing
                | InstanceStatus::Starting
                | InstanceStatus::Restarting
                | InstanceStatus::Restoring
                | InstanceStatus::Stopping
        )
    }

    /// Returns whether the instance is still on its way up: creating its data folder,
    /// starting, restarting or restoring.
    pub fn is_coming_up(self) -> bool {
        matches!(
            self,
            InstanceStatus::Initializing
                | InstanceStatus::Starting
                | InstanceStatus::Restarting
                | InstanceStatus::Restoring
        )
    }
}

impl InstanceView {
    /// Returns the instance's name.
    pub fn name(&self) -> &str {
        &self.instance.name
    }
}

/// One database of an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseInfo {
    pub name: String,
    pub size_bytes: u64,
    /// The newest backup, milliseconds since 1970.
    pub last_backup_ms: Option<u64>,
}

/// One backup file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    pub database: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub made_ms: u64,
    /// Why it was made, read from its file name; `None` for backups made before PenDevo
    /// recorded it.
    pub reason: Option<BackupReason>,
}

/// Why a backup was made (design updates AJ).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupReason {
    /// Backup on a database row.
    Manual,
    /// Drop backs the database up first.
    BeforeDrop,
    /// Import with Back up first.
    BeforeImport,
    /// Meilisearch Restore with Back up first: a dump of the data as it was (design updates
    /// AO.7).
    BeforeRestore,
}

impl BackupReason {
    /// Every reason, in the order they are read from file names.
    pub const ALL: [BackupReason; 4] = [
        BackupReason::Manual,
        BackupReason::BeforeDrop,
        BackupReason::BeforeImport,
        BackupReason::BeforeRestore,
    ];

    /// Returns the reason's part of a backup's file name: `manual`, `before-drop`,
    /// `before-import` or `before-restore`.
    pub fn tag(self) -> &'static str {
        match self {
            BackupReason::Manual => "manual",
            BackupReason::BeforeDrop => "before-drop",
            BackupReason::BeforeImport => "before-import",
            BackupReason::BeforeRestore => "before-restore",
        }
    }

    /// Returns the reason as the Backups card shows it: "manual", "before drop", "before
    /// import" or "before restore".
    pub fn label(self) -> &'static str {
        match self {
            BackupReason::Manual => "manual",
            BackupReason::BeforeDrop => "before drop",
            BackupReason::BeforeImport => "before import",
            BackupReason::BeforeRestore => "before restore",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::databases::instance::Instance;
    use crate::ports::Port;

    #[test]
    fn mongodb_connection_details_follow_the_authentication_switch() {
        let text = r#"{"name":"mongodb-8.0","engine":"mongodb","version":"8.0.38","port":27018,
            "admin_password":"00ff"}"#;
        let mut instance: Instance = serde_json::from_str(text).unwrap();
        let databases = vec![DatabaseInfo {
            name: "shop".to_owned(),
            size_bytes: 0,
            last_backup_ms: None,
        }];
        let open = ConnectionDetails::for_instance(&instance, &databases);
        assert_eq!(open.engine, Engine::Mongodb);
        assert_eq!(open.port, Port(27018));
        assert_eq!(open.user, None);
        assert!(!open.has_password());
        assert_eq!(open.databases, vec!["shop".to_owned()]);
        instance.config.auth = true;
        let closed = ConnectionDetails::for_instance(&instance, &databases);
        assert_eq!(closed.user.as_deref(), Some("pendevo_admin"));
        assert!(closed.has_password());
    }
}
