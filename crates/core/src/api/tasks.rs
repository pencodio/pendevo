//! Running tasks, notices and the closing state.

use std::path::PathBuf;

use crate::catalog::ComponentKind;
use crate::project::ProjectId;

/// Work with progress: a download, an import, a backup or a new project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: u64,
    pub kind: TaskKind,
    /// What it is doing now ("Downloading", "Checking SHA-256", "Unpacking").
    pub step: String,
    pub done_bytes: u64,
    /// `None` when the size is not known.
    pub total_bytes: Option<u64>,
    pub state: TaskState,
}

/// The step of a MongoDB Backup or Import task while it downloads MongoDB Database Tools,
/// which the first Backup or Import does before its own work (design updates AI.5); the
/// task's bytes are the download's.
pub const GETTING_DATABASE_TOOLS_STEP: &str = "Getting MongoDB Database Tools";

/// The step of a Drop database task, and of an Import task while it drops the tables. The drop
/// is the point of no return, so the task shows no Cancel during it.
pub const DROPPING_STEP: &str = "Dropping… cannot be cancelled";

/// The step of an Import task while a failed load puts the backup made first back (roadmap
/// 22.7a). It must finish, so the task shows no Cancel during it.
pub const PUTTING_BACK_STEP: &str = "Putting the backup back… cannot be cancelled";

/// The step of a Meilisearch Backup task: Meilisearch makes the dump, and a dump cannot be
/// cancelled (design updates AO.6).
pub const DUMPING_STEP: &str = "Dumping… cannot be cancelled";

impl Task {
    /// Returns whether Cancel can be offered: the task runs and is not at a step that cannot
    /// be stopped, such as [`DROPPING_STEP`].
    pub fn can_cancel(&self) -> bool {
        self.state == TaskState::Running
            && self.step != DROPPING_STEP
            && self.step != DUMPING_STEP
            && self.step != PUTTING_BACK_STEP
    }

    /// Returns the progress from 0 to 1, when the total is known.
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "the ratio only feeds a progress bar, so lost precision does not matter"
    )]
    pub fn fraction(&self) -> Option<f32> {
        match self.total_bytes {
            Some(total) if total > 0 => Some((self.done_bytes as f64 / total as f64) as f32),
            _ => None,
        }
    }
}

/// What a [`Task`] does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskKind {
    /// A component download; the x64 and x86 builds of one version are separate tasks.
    Install {
        kind: ComponentKind,
        version: String,
        /// The processor of the build.
        arch: crate::builds::Arch,
    },
    CreateProject {
        name: String,
    },
    Backup {
        instance: String,
        database: String,
    },
    /// Drop database: the in-use check, then the drop. No backup is made first (roadmap
    /// 42.6a).
    DropDatabase {
        instance: String,
        database: String,
    },
    Import {
        instance: String,
        database: String,
        /// The file being read.
        file: String,
        /// Collations that were mapped, "from → to".
        collation_changes: Vec<String>,
    },
    RefreshCatalog,
    /// Check for updates: asks GitHub for the newest PenDevo release.
    CheckForUpdates,
    /// Update and restart: the download of a PenDevo release zip.
    DownloadUpdate {
        version: String,
    },
    /// The Xdebug DLL for a PHP version.
    Xdebug {
        /// The PHP version, shown in the task line.
        php: String,
        /// The PHP build folder the DLL goes into; one download runs per build.
        php_dir: PathBuf,
        /// The projects waiting for it (their switch, save or start asked for it): each one's
        /// PHP tab shows the download, and each is switched on when it is done.
        projects: Vec<ProjectId>,
    },
    /// A PECL extension going into a PHP build.
    PeclExtension {
        /// The PHP build id.
        php: String,
        extension: String,
    },
    /// Settings › Sharing › Connect Cloudflare: the login, then PenDevo's tunnel.
    ConnectCloudflare,
}

/// Whether a [`Task`] still runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskState {
    Running,
    Done,
    Failed { message: String },
    Cancelled,
}

/// A message for a toast or the footer line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: u64,
    pub level: NoticeLevel,
    /// The message. `{ago}` in it is replaced with the time since `at_ms` when drawn
    /// ("2 minutes ago").
    pub text: String,
    pub at_ms: u64,
    /// What the toast's View log and Restart buttons act on; `None` shows no buttons.
    pub action: Option<NoticeAction>,
}

/// The service a crash toast is about, for its View log and Restart buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeAction {
    /// A MySQL or Redis instance, by name.
    Instance(String),
    /// One process of a project.
    Process {
        project: ProjectId,
        process: String,
    },
    Proxy,
    Mailpit,
    /// A process from `<data>\bin` left over from a previous session (PID): the toast has
    /// a Stop button only.
    StopLeftover(u32),
    /// A file the toast shows with its Show in folder button only, such as a new backup.
    ShowInFolder(PathBuf),
    /// A Meilisearch instance whose master key was turned on by the update (design updates
    /// BG.2), by name: the toast has a Copy .env button only, which copies the instance's
    /// lines as the strip's Copy .env does.
    CopyMeilisearchEnv(String),
    /// The "renew it once" notice of a CA made before the name limits (design updates BH.2):
    /// the toast has an Open Settings button only, which opens Settings › Web and domains.
    OpenHttpsSettings,
    /// Another Windows account holds the `pendevo` command's pipe (design updates BI.2): the
    /// toast has an Open Terminal PATH button only, which opens that page.
    OpenTerminalPath,
}

/// How a [`Notice`] is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// The "Stopping services" view while the app closes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closing {
    /// What is still stopping, by name ("mysql-8.4", "shop-api").
    pub waiting_for: Vec<String>,
    /// Database instances in `waiting_for` that are still starting or creating their data
    /// folder: the closing waits for that to finish, then stops them cleanly.
    pub still_starting: Vec<StillStarting>,
    /// Every service has stopped; the app may exit.
    pub done: bool,
}

/// A database instance the closing waits for while it still comes up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillStarting {
    /// Its name, as in [`Closing::waiting_for`].
    pub name: String,
    /// It creates its data folder (first start) rather than starting.
    pub initializing: bool,
}
