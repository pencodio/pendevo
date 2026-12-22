//! What the `pendevo` command and the running app say to each other over the command pipe
//! (roadmap 22.1).
//!
//! The shape is JSON lines: the client opens the pipe, writes one [`RequestLine`] and reads
//! [`ReplyLine`]s. Most requests get one reply, after which the app closes the connection.
//! A log request with `follow` gets its answer first and then one reply per new log line
//! until the client closes the pipe.
//!
//! Every line carries [`PROTOCOL`]. The app refuses a request of another protocol with a
//! [`FailureKind::ProtocolMismatch`], and the client refuses a reply of another protocol, so
//! an older or newer `pendevo` command says clearly what to do instead of misreading answers.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::catalog::ComponentKind;

/// The version of this protocol. Raise it when a request or an answer changes in a way the
/// other side would misread. New optional fields read with a default need no raise, and
/// neither do new requests: an older app answers a request it does not know with a bad
/// request that says to use the command that came with it.
pub const PROTOCOL: u32 = 1;

/// The one line a client sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestLine {
    pub protocol: u32,
    pub request: Request,
}

/// What a client asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Which PenDevo answers and whether it has loaded. Answered at once, also while the
    /// app still loads, so a client can wait for the load.
    Hello,
    /// What PenDevo knows about its own updates (`pendevo update`, roadmap 27.3). Answered at
    /// once, also while PenDevo stops everything for an update.
    UpdateStatus,
    /// Check for updates as the button in Settings does, and wait for the answer. With
    /// `keep_skipped` (`pendevo update --yes` without a version, roadmap 42.6) a release the
    /// user skipped stays skipped, where the button shows it again.
    CheckForUpdates {
        timeout_secs: u64,
        #[serde(default)]
        keep_skipped: bool,
    },
    /// Update and restart to the release the last check found, as the update dialog does
    /// (`pendevo update --yes`): download, check, stop everything, replace the files. Answered
    /// once PenDevo restarts; download steps come as [`Reply::Progress`] lines.
    InstallUpdate { version: String, timeout_secs: u64 },
    /// Projects, database instances, the Web proxy and Mailpit, with state and URL.
    List,
    /// One project's details.
    Describe { project: String },
    /// The project whose folder holds this folder (the folder itself or a subfolder).
    FindProject { folder: PathBuf },
    /// Start, stop or restart a project, an instance or a service, or every project, and
    /// wait until each is Running, Stopped or Crashed.
    Control {
        action: Action,
        target: Target,
        /// How long to wait for the outcome.
        timeout_secs: u64,
    },
    /// Stop every project, instance and service; the app stays open.
    Poweroff { timeout_secs: u64 },
    /// The last log lines of a project, an instance or a service, and with `follow` every
    /// new line after them.
    Logs {
        name: String,
        /// Which kind of thing `name` is, when the client knows; otherwise projects are
        /// looked up first, then instances, then services.
        #[serde(default)]
        kind: Option<TargetKind>,
        /// How many of the last lines to send first.
        tail: usize,
        follow: bool,
    },
    /// Open a project's address in the browser.
    Launch { project: String },
    /// The databases of one instance, or of every instance that has databases.
    DatabaseList { instance: Option<String> },
    /// Create a database, with a user when asked, and wait until it exists.
    CreateDatabase {
        target: DatabaseTarget,
        /// MySQL and MariaDB only; `None` takes the default or the collation's set.
        charset: Option<String>,
        /// MySQL and MariaDB only; `None` takes the character set's default.
        collation: Option<String>,
        /// A new user that gets the database.
        user: Option<String>,
        /// The user's password; `None` makes one.
        password: Option<String>,
        /// Without `user`: make a user named after the database, as Create database does,
        /// when the instance has users (roadmap 42.7). `pendevo db create --no-user` sends
        /// false.
        #[serde(default)]
        default_user: bool,
        /// Write the connection lines into the `.env` of `target.project` (roadmap 22.9).
        #[serde(default)]
        write_env: bool,
        timeout_secs: u64,
    },
    /// Drop a database, as Drop in the app does, and wait for the end. No backup is made.
    DropDatabase {
        target: DatabaseTarget,
        timeout_secs: u64,
    },
    /// Back a database up into the instance's backup folder and wait for the end.
    BackupDatabase {
        target: DatabaseTarget,
        timeout_secs: u64,
    },
    /// Import a dump into a database, as Import in the app does, and wait for the end.
    ImportDatabase {
        target: DatabaseTarget,
        /// The dump, an absolute path.
        file: PathBuf,
        backup_first: bool,
        drop_tables: bool,
        /// Skip the trial load of an import with `drop_tables` (`--quick`).
        #[serde(default)]
        quick: bool,
        /// The user the dump runs as (`--user`); `None` takes the only user of the
        /// database (roadmap 34.5).
        #[serde(default)]
        user: Option<String>,
        timeout_secs: u64,
    },
    /// Restore one of PenDevo's backups (or a dump file) into a database with the safety
    /// layers of roadmap 22.7a, and wait for the end.
    RestoreDatabase {
        target: DatabaseTarget,
        source: RestoreSource,
        /// Skip the trial load (`--quick`).
        quick: bool,
        /// The user the backup runs as (`--user`); `None` takes the only user of the
        /// database (roadmap 34.5).
        #[serde(default)]
        user: Option<String>,
        timeout_secs: u64,
    },
    /// The backups in an instance's backup folder: of one database, or of all of them.
    DatabaseBackups {
        /// The instance; `None` takes the only database instance in the project's Start
        /// with.
        instance: Option<String>,
        project: Option<String>,
        database: Option<String>,
    },
    /// Delete one backup file of an instance, and wait until it is gone.
    DeleteBackup {
        instance: Option<String>,
        project: Option<String>,
        /// The file as typed: a file name of `pendevo db backups`, or a path.
        file: String,
        /// The same as a full path, read from the command's current folder.
        path: PathBuf,
        timeout_secs: u64,
    },
    /// Back a database up and copy the backup to a file, and wait for the end.
    ExportDatabase {
        target: DatabaseTarget,
        /// Where the copy goes, an absolute path; it must not exist yet.
        file: PathBuf,
        timeout_secs: u64,
    },
    /// The templates, the builds New project offers and the default projects folder
    /// (`pendevo create --list`).
    CreateChoices,
    /// Work out a new project as New project does and, unless it is a dry run, create it and
    /// wait for the end. Downloads are reported as [`Reply::Progress`] lines.
    CreateProject(Box<CreateRequest>),
    /// A project's settings, or a change of them saved as Save in the app does
    /// (`pendevo config`). Downloads are reported as [`Reply::Progress`] lines.
    ProjectConfig {
        project: String,
        /// The changes; none prints the settings.
        #[serde(default)]
        changes: ConfigChanges,
        timeout_secs: u64,
    },
    /// Live reload of a PHP project (`pendevo live`, roadmap 43.6): its setting and state, or
    /// the switch turned on or off as the Behaviour tab's switch and Save do.
    Live {
        project: String,
        /// `Some(true)` turns it on, `Some(false)` off; `None` only reads the state.
        on: Option<bool>,
    },
    /// Delete a project as Delete in the app does (stopped first when it runs) and wait until
    /// it is gone.
    DeleteProject {
        project: String,
        /// Delete the code folder of a project in a parked folder for good instead of moving
        /// it to the Recycle Bin (roadmap 39.6), after the Recycle Bin refused.
        #[serde(default)]
        permanent: bool,
        timeout_secs: u64,
    },
    /// The parked folders, the projects each gives and the subfolders skipped
    /// (`pendevo parked`, roadmap 39.2).
    Parked,
    /// Park a folder as Settings › Parked folders does, and wait until its subfolders were
    /// looked at (`pendevo park`).
    Park {
        /// The folder, an absolute path.
        folder: PathBuf,
        timeout_secs: u64,
    },
    /// Stop parking a folder; its projects stay (`pendevo unpark`).
    Unpark {
        /// The folder, an absolute path.
        folder: PathBuf,
        timeout_secs: u64,
    },
    /// The installed builds and the versions to download, of one component or of all
    /// (`pendevo components list`).
    ComponentList { kind: Option<ComponentKind> },
    /// Install a version as Install component does, and wait until its build can be used
    /// (`pendevo components install`). A version PenDevo does not list makes it check that
    /// component's source once first. Downloads are reported as [`Reply::Progress`] lines.
    InstallComponent {
        kind: ComponentKind,
        /// A version or a version line (`24` is the newest 24.x).
        version: String,
        timeout_secs: u64,
    },
    /// Scan `<data>\bin` again, as Rescan does, and wait for the end
    /// (`pendevo components rescan`).
    RescanComponents { timeout_secs: u64 },
    /// Check for new versions of some components, or of all of them, and wait for the end.
    /// Each source is reported as a [`Reply::Progress`] line as soon as it is read
    /// (`pendevo components refresh`).
    RefreshCatalog {
        /// Empty checks every component PenDevo refreshes.
        kinds: Vec<ComponentKind>,
        timeout_secs: u64,
    },
    /// A project's PHP extensions, or one turned on or off and saved as the PHP tab does
    /// (`pendevo ext`).
    PhpExtensions {
        project: String,
        /// The change; none lists the extensions.
        change: Option<ExtensionChange>,
        timeout_secs: u64,
    },
    /// Share a running project on the internet through a Cloudflare tunnel, as Share does in
    /// the app, and wait until it has a public address (`pendevo share`). The `pendevo`
    /// command sends it only with `--yes`.
    Share {
        project: String,
        /// A hostname on the connected Cloudflare account (a named tunnel); `None` is a
        /// quick tunnel at a random `https://….trycloudflare.com` address.
        #[serde(default)]
        hostname: Option<String>,
        /// A quick link even while Cloudflare is connected (`--quick`); without it and without
        /// a hostname, a new share goes on the connected domain, as Share in the app does
        /// (roadmap 42.8).
        #[serde(default)]
        quick: bool,
        timeout_secs: u64,
    },
    /// End a project's share and wait until it has ended (`pendevo share --stop`).
    StopShare { project: String, timeout_secs: u64 },
}

/// One extension to turn on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionChange {
    /// The name used in `php.ini` (`redis`, `intl`).
    pub name: String,
    pub on: bool,
}

/// What `pendevo create` asks for. Every choice left out is made as New project makes it;
/// 22.9 adds choices read from the folder's own files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRequest {
    /// The command's current folder: the Existing folder when `folder` is not given.
    pub current: Option<PathBuf>,
    /// `--folder`, a full path.
    pub folder: Option<PathBuf>,
    /// `--template`: a template word (`laravel`, `nextjs`); `None` is Existing folder.
    pub template: Option<String>,
    pub name: Option<String>,
    /// `--php`: a version, a version line (`8.3`) or a build id.
    pub php: Option<String>,
    /// `--web-server`: `apache`, `nginx`, or `KIND@VERSION`.
    pub web_server: Option<String>,
    /// `--node`: the Node.js of a PHP project (`none` for none), or the version of a
    /// Node.js project.
    pub node: Option<String>,
    /// `--js node|bun [VERSION]`: run on Node.js or Bun.
    pub js: Option<JsChoice>,
    /// `--bun`: run on Bun of this version.
    pub bun: Option<String>,
    pub domain: Option<String>,
    pub port: Option<u16>,
    /// `--start-with`: instance names; an empty list starts with none.
    pub start_with: Option<Vec<String>>,
    /// `--command`: the start command of the app process.
    pub command: Option<String>,
    /// `--web-root`: the served folder inside the project folder.
    pub web_root: Option<String>,
    /// `--vite react|vue`.
    pub vite: Option<String>,
    /// Print the choices and create nothing.
    pub dry_run: bool,
    /// `--write-env`: copy `.env.example` to `.env` when there is none and write the
    /// connection lines of the databases and services the project gets (roadmap 22.9).
    #[serde(default)]
    pub write_env: bool,
    pub timeout_secs: u64,
}

/// `--js node|bun [VERSION]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsChoice {
    /// `node` or `bun`.
    pub engine: String,
    pub version: Option<String>,
}

/// What `pendevo config` changes; `None` leaves a setting as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigChanges {
    pub php: Option<String>,
    /// The Node.js of a PHP project (`none` for none), or the version of a Node.js or Bun
    /// project, which then runs on Node.js.
    pub node: Option<String>,
    /// The Bun version of a Node.js or Bun project, which then runs on Bun.
    pub bun: Option<String>,
    /// `KIND` or `KIND@VERSION`.
    pub web_server: Option<String>,
    pub domain: Option<String>,
    pub port: Option<u16>,
    pub start_with: Option<Vec<String>>,
    pub start_on_open: Option<bool>,
    /// The start command of the app process; empty removes it.
    pub command: Option<String>,
    /// How the project's Nginx answers a URL that is not a file (roadmap 37.7).
    #[serde(default)]
    pub url_rewriting: Option<crate::project::UrlRewriting>,
    /// With a new domain: leave `wp-config.php` of a WordPress site as it is, as unticking
    /// the box on the project page does (roadmap 42.8).
    #[serde(default)]
    pub keep_site_address: bool,
}

impl ConfigChanges {
    /// Returns whether nothing is to change, so the settings are printed.
    pub fn is_empty(&self) -> bool {
        *self == ConfigChanges::default()
    }
}

/// Which file a restore loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreSource {
    /// The newest backup of the database (`--latest`).
    Latest,
    /// A file name of `pendevo db backups`, or a path.
    File {
        /// The file as typed.
        typed: String,
        /// The same as a full path, read from the command's current folder.
        path: PathBuf,
    },
}

/// The database a database request acts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseTarget {
    /// The database.
    pub database: String,
    /// The instance; `None` takes the only database instance in the project's Start with.
    pub instance: Option<String>,
    /// The project whose Start with names the instance when `instance` is `None`.
    pub project: Option<String>,
}

/// Start, stop or restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Start,
    Stop,
    Restart,
}

impl Action {
    /// Returns the action as a word: "start", "stop" or "restart".
    pub fn word(self) -> &'static str {
        match self {
            Action::Start => "start",
            Action::Stop => "stop",
            Action::Restart => "restart",
        }
    }
}

/// What a control request acts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// One project, instance or service by name.
    Named {
        name: String,
        /// Which kind of thing `name` is, when the client knows; otherwise projects are
        /// looked up first, then instances, then services.
        #[serde(default)]
        kind: Option<TargetKind>,
    },
    /// Every project (`--all`).
    AllProjects,
}

/// The kinds of things a name can stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Project,
    Instance,
    /// The Web proxy (`proxy`) or Mailpit (`mailpit`).
    Service,
}

/// One line the app sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyLine {
    pub protocol: u32,
    pub reply: Reply,
}

/// An answer, a failure, or one followed log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Answer(Answer),
    Failure(Failure),
    /// A new log line of a followed log.
    Log(LogEntry),
    /// A step of long work (a download) before the answer.
    Progress(Progress),
}

/// The answer to a request that was carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Hello(Hello),
    List(List),
    Project(Box<ProjectDetails>),
    /// The project of a folder.
    Found {
        project: String,
    },
    /// The outcome of a control request or a poweroff, one entry per project, instance or
    /// service it acted on.
    Control(ControlOutcome),
    Logs(LogLines),
    /// The address that was opened in the browser.
    Launched {
        url: String,
    },
    /// The databases of each instance.
    Databases(DatabaseList),
    /// A database that was created, with how to connect to it.
    DatabaseCreated(Box<NewDatabase>),
    /// The end of a drop, backup, import, export or restore.
    DatabaseTask(DatabaseTaskOutcome),
    /// The backups of an instance.
    Backups(BackupList),
    /// A backup that was deleted.
    BackupDeleted(DeletedBackup),
    /// The templates, builds and projects folder for `pendevo create`.
    CreateChoices(CreateChoices),
    /// The choices of `pendevo create`, and whether the project was created.
    Created(Box<CreatePlan>),
    /// A project's settings after `pendevo config`.
    Config(Box<ProjectConfig>),
    /// Live reload of a project after `pendevo live`.
    Live(Box<LiveStatus>),
    /// A project that was deleted.
    ProjectDeleted(DeletedProject),
    /// The parked folders, after `pendevo parked`, `park` or `unpark`.
    Parked(ParkedList),
    /// The installed builds and the versions to download.
    Components(ComponentList),
    /// A build that was installed, or was installed already.
    ComponentInstalled(InstalledBuild),
    /// The end of a scan of `bin`.
    Rescanned(RescanOutcome),
    /// The end of a check for new versions.
    CatalogChecked(CatalogCheck),
    /// A project's PHP extensions after `pendevo ext`.
    Extensions(ExtensionList),
    /// A project that is shared, with its public address.
    Shared(ShareOutcome),
    /// The end of a project's share.
    ShareStopped(ShareStopped),
    /// What PenDevo knows about its own updates.
    Update(Box<UpdateStatus>),
}

/// What PenDevo knows about its own updates, for `pendevo update` (roadmap 27.3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    /// The running PenDevo's version.
    pub current: String,
    /// The newer release the last check found; `None` when PenDevo is the newest, or the
    /// release was skipped.
    pub available: Option<UpdateOffer>,
    /// The version the user chose Skip this version for.
    pub skipped: Option<String>,
    /// The newer release the last check found when the user skipped its version; `pendevo
    /// update --yes` installs it only when the version is named (roadmap 42.6).
    #[serde(default)]
    pub skipped_release: Option<UpdateOffer>,
    /// When the last check started, milliseconds since 1970.
    pub last_check_ms: Option<u64>,
    /// When a check last found that this PenDevo is the newest release, milliseconds since
    /// 1970 (roadmap 36.4).
    #[serde(default)]
    pub up_to_date_checked_ms: Option<u64>,
    /// Why the last check the user (or a command) asked for failed.
    pub check_error: Option<String>,
    /// What an update stops now and starts again after the restart (running tasks are
    /// cancelled and not started again).
    pub would_stop: Vec<String>,
    /// What an update that runs does now: `downloading`, `checking`, `stopping`,
    /// `restarting` or `failed`.
    pub stage: Option<String>,
    /// Why the update failed; nothing was changed.
    pub failure: Option<String>,
    /// The last update did not start and PenDevo went back to the version before it.
    pub rolled_back: Option<UpdateRollback>,
}

/// A newer release of PenDevo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateOffer {
    pub version: String,
    /// The day it was published, `YYYY-MM-DD`.
    pub published: String,
    /// The zip's file name.
    pub file: String,
    /// The zip's size in bytes.
    pub size: u64,
    /// The release page on GitHub.
    pub page: String,
}

/// An update that did not start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRollback {
    /// The version that did not start.
    pub failed: String,
    /// The version PenDevo went back to.
    pub restored: String,
    /// Why the new version did not start.
    pub reason: String,
}

/// A shared project, for `pendevo share`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareOutcome {
    pub project: String,
    /// The public address anyone can open.
    pub url: String,
    /// `quick` (a random trycloudflare.com address) or `named` (a hostname on the user's
    /// Cloudflare account).
    pub kind: String,
    /// The hostname of a named share.
    pub hostname: Option<String>,
    /// The project was shared already; nothing new was started.
    pub already_shared: bool,
    /// PenDevo opened the public address and it answered with the project (roadmap 36.15).
    /// `false`: the share is kept but the address did not reach the project in time.
    pub reachable: bool,
    /// Why it is not reachable: `cloudflare_not_ready`, `name_not_found` or `no_answer`;
    /// `None` when it is.
    pub reason: Option<String>,
    /// What visitors would find broken, each with what to do (Vite's dev server, a
    /// WordPress site with a fixed address).
    pub warnings: Vec<String>,
    /// The tunnel's log file.
    pub log: PathBuf,
    pub message: String,
    /// The command that ends the share.
    pub stop: String,
}

/// The end of a share, for `pendevo share --stop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareStopped {
    pub project: String,
    /// The project was shared when the command came; `false` means nothing was to stop.
    pub was_shared: bool,
    /// The public address that no longer opens the project.
    pub url: Option<String>,
    pub message: String,
}

/// The builds and versions of each component, for `pendevo components list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentList {
    pub components: Vec<ComponentEntry>,
    /// When every source was last checked, Unix seconds; `None` when never.
    pub checked_at: Option<u64>,
}

/// One component's builds and versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentEntry {
    /// The word the components commands take: `php`, `node`, `mongodb-tools`.
    pub kind: String,
    /// The name shown in PenDevo: `Node.js`.
    pub name: String,
    /// Its versions come from an official source that `pendevo components refresh` reads;
    /// otherwise only from PenDevo's built-in list, which an update of PenDevo brings.
    pub refreshed: bool,
    /// The build folders in `<data>\bin`, newest first.
    pub installed: Vec<InstalledEntry>,
    /// The versions that can be downloaded and are not installed, newest first.
    pub downloadable: Vec<DownloadEntry>,
}

/// One build folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledEntry {
    /// Empty when the version is not known.
    pub version: String,
    /// `NTS x64`, `x64`, or empty.
    pub build: String,
    pub folder: PathBuf,
    /// The build id projects pin; `None` for a folder that cannot be used.
    pub id: Option<String>,
    pub usable: bool,
    /// Why it cannot be used, and what to do.
    pub problem: Option<String>,
    pub added_by_hand: bool,
    pub end_of_life: bool,
    /// The projects, instances and services that use it.
    pub used_by: Vec<String>,
}

/// One version to download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub version: String,
    pub build: String,
    /// `x64` or `x86`.
    pub arch: String,
    pub lts: bool,
    pub end_of_life: bool,
    /// An older build from the source's archive.
    pub archived: bool,
    pub size_bytes: Option<u64>,
    /// A short note, such as the Node.js LTS name.
    pub note: Option<String>,
}

/// A build `pendevo components install` installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledBuild {
    pub kind: String,
    pub name: String,
    pub version: String,
    /// The build id projects pin.
    pub id: String,
    pub folder: Option<PathBuf>,
    /// It was installed before the command; nothing was downloaded.
    pub already_installed: bool,
    /// What was done.
    pub message: String,
}

/// The end of a scan of `bin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RescanOutcome {
    /// Usable builds, per component, as `PHP 8.4.15`.
    pub builds: Vec<String>,
    /// Folders that cannot be used, with why.
    pub attention: Vec<String>,
    /// What was found.
    pub message: String,
}

/// The end of a check for new versions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogCheck {
    /// Each source, in the order they finished.
    pub sources: Vec<SourceLine>,
    /// How long the whole check took.
    pub millis: u64,
    /// How many versions PenDevo did not list before.
    pub new_versions: usize,
    /// How many sources could not be read.
    pub failed: usize,
}

/// One source of a check for new versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLine {
    /// The component word: `node`.
    pub kind: String,
    /// `Node.js`.
    pub name: String,
    /// `new`, `up_to_date` or `failed`.
    pub status: String,
    /// How long reading it took.
    pub millis: u64,
    /// Versions PenDevo did not list before, newest first.
    pub new_versions: Vec<String>,
    /// The newest version it lists.
    pub newest: Option<String>,
    /// Why it could not be read: `offline` or `source_failed`, with what to do next.
    pub error: Option<SourceFailure>,
}

/// Why one source could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFailure {
    /// `offline` (the source could not be reached) or `source_failed` (it answered with an
    /// error or something PenDevo cannot read).
    pub kind: String,
    pub message: String,
}

/// A project's PHP extensions, for `pendevo ext`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionList {
    pub project: String,
    /// The version of the project's PHP build.
    pub php: String,
    /// The extensions of that build, in name order.
    pub extensions: Vec<ExtensionEntry>,
    /// PECL extensions that `pendevo ext enable` downloads into the build first.
    pub pecl_offers: Vec<PeclEntry>,
    /// What was turned on or off; `None` when it only listed.
    pub changed: Option<String>,
    /// What was done.
    pub message: Option<String>,
}

/// One extension of a PHP build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionEntry {
    pub name: String,
    /// On for this project.
    pub on: bool,
    /// On for a project that has not changed it.
    pub on_by_default: bool,
    /// A PECL extension PenDevo installed into the build.
    pub pecl: bool,
}

/// A PECL extension PenDevo can download into a PHP build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeclEntry {
    pub name: String,
    pub version: String,
    pub description: String,
    pub size_bytes: u64,
}

/// One choice of `pendevo create` and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice<T> {
    pub value: T,
    /// `--php` (typed), `default` (Settings › Defaults or the newest build), `folder` (what the
    /// folder holds), `template` (the template's default); roadmap 22.9 adds the repo's own
    /// files, such as `composer.json require ^8.2`.
    pub from: String,
}

impl<T> Choice<T> {
    /// Makes a choice.
    ///
    /// * `value` - the value.
    /// * `from` - where it came from.
    pub fn new(value: T, from: impl Into<String>) -> Choice<T> {
        Choice {
            value,
            from: from.into(),
        }
    }
}

/// A build a new or changed project runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedBuild {
    /// `PHP`, `Apache`, `Nginx`, `Node.js` or `Bun`.
    pub component: String,
    pub version: String,
    /// It is downloaded first (it is in the catalog, not installed).
    pub download: bool,
    /// The download's size, when known.
    pub size_bytes: Option<u64>,
    pub from: String,
}

/// What `pendevo create` worked out, and did unless it was a dry run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatePlan {
    /// The project was created; `false` for `--dry-run`.
    pub created: bool,
    pub name: Choice<String>,
    pub folder: Choice<PathBuf>,
    /// The template word (`existing`, `laravel`).
    pub template: Choice<String>,
    /// What the folder holds: `php`, `node`, `bun`, `static`, or `new` for a template.
    pub folder_kind: String,
    /// The framework the folder uses, such as `Astro`, when known.
    pub framework: Option<String>,
    /// `php`, `node` or `bun`.
    pub runtime: Choice<String>,
    pub builds: Vec<PlannedBuild>,
    pub domain: Choice<String>,
    /// The address through the Web proxy.
    pub url: String,
    /// The backend or app port; `None` picks a free one.
    pub port: Choice<Option<u16>>,
    /// The served folder inside the project folder; empty for the folder itself.
    pub web_root: Choice<String>,
    /// The install steps of On start (`composer install`, `npm install`).
    pub install: Vec<String>,
    /// The app processes of On start, as `name: command`.
    pub processes: Choice<Vec<String>>,
    pub start_with: Choice<Vec<String>>,
    /// The package manager of a project with `package.json` (`npm`, `pnpm`, `yarn`,
    /// `bun`), from `packageManager` or the lockfile.
    #[serde(default)]
    pub package_manager: Option<Choice<String>>,
    /// The PHP extensions the repo requires (`ext-*` of `composer.json`).
    #[serde(default)]
    pub extensions: Vec<PlannedExtension>,
    /// The database instances and Mailpit the repo needs, reused or made.
    #[serde(default)]
    pub services: Vec<PlannedService>,
    /// What the repo needs that PenDevo does not provide, each with where it was found:
    /// "Elasticsearch (docker-compose.yml image elasticsearch:8.11.0)".
    #[serde(default)]
    pub not_provided: Vec<String>,
    /// Things to tell the user, such as SQLite needing no instance.
    #[serde(default)]
    pub notes: Vec<String>,
    /// What the user must decide before the project can be created, such as which of
    /// several fitting instances to use; a create without `--dry-run` is refused while
    /// there are any.
    #[serde(default)]
    pub questions: Vec<String>,
    /// The `.env` `--write-env` writes, or wrote.
    #[serde(default)]
    pub env: Option<EnvPlan>,
    /// Things to know, such as the PORT warning of an unknown framework.
    pub warnings: Vec<String>,
    /// What was done, or what would be done.
    pub message: String,
    /// Commands to run next.
    pub next: Vec<String>,
}

/// A PHP extension the repo requires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedExtension {
    /// The name used in `php.ini`: `redis`.
    pub name: String,
    /// `built in` (always there), `on` (on already), `turn on`, `download` (a PECL
    /// build PenDevo adds to the PHP build), `after download` (checked once the PHP build
    /// is downloaded) or `missing` (PenDevo has no build of it for this PHP).
    pub action: String,
    pub from: String,
}

/// A database instance or Mailpit a new project gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedService {
    /// `MySQL`, `MariaDB`, `PostgreSQL`, `MongoDB`, `Redis`, `Meilisearch` or
    /// `Mailpit`.
    pub service: String,
    /// The instance; `None` for Mailpit and while several fit.
    pub instance: Option<String>,
    /// `reuse` (an instance that fits), `create` (a new instance), `start` (Mailpit),
    /// `ask` (several instances fit: see `questions`).
    pub action: String,
    /// The version of the instance's build, or of the one to download.
    pub version: Option<String>,
    /// The build is downloaded first.
    pub download: bool,
    /// The database made on it, from `DB_DATABASE` or the project name.
    pub database: Option<String>,
    /// Where the need was found, and the version: `.env.example DB_CONNECTION=mysql,
    /// docker-compose.yml image mysql:8.0`.
    pub from: String,
}

/// A `.env` that `--write-env` writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvPlan {
    pub file: PathBuf,
    /// It is made from `.env.example`.
    pub from_example: bool,
    /// The copy of the old `.env`, when it is changed.
    pub backup: Option<PathBuf>,
    /// The keys set, without their values (they hold passwords).
    pub keys: Vec<String>,
    /// It was written; `false` for a dry run.
    pub written: bool,
}

/// The templates, builds and projects folder, for `pendevo create --list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateChoices {
    pub templates: Vec<TemplateChoice>,
    /// Where new projects go when `--folder` is not given.
    pub projects_folder: PathBuf,
    /// The builds New project offers, per component.
    pub builds: Vec<BuildChoices>,
    /// The database instances `--start-with` takes.
    pub instances: Vec<String>,
}

/// One template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateChoice {
    /// The word `--template` takes.
    pub word: String,
    pub label: String,
    /// `php`, `js`, or `any`.
    pub runtime: String,
}

/// The builds of one component New project offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildChoices {
    pub component: String,
    /// Installed builds first, newest first.
    pub installed: Vec<String>,
    /// Versions to download.
    pub downloadable: Vec<String>,
    /// What a new project gets when no version is given.
    pub default: Option<String>,
}

/// A project's settings, as `pendevo config` prints and changes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub name: String,
    pub status: String,
    pub folder: PathBuf,
    pub web_root: String,
    /// `php`, `node` or `bun`.
    pub runtime: String,
    pub builds: Vec<BuildUse>,
    /// `apache` or `nginx`, for a PHP project.
    pub web_server: Option<String>,
    pub domain: String,
    pub aliases: Vec<String>,
    pub url: String,
    /// The backend port of a PHP project, or the app port of a Node.js or Bun project.
    pub port: u16,
    pub start_with: Vec<String>,
    pub start_on_open: bool,
    /// The URL rewriting setting of a PHP project (`auto`, `front-controller` or
    /// `files-only`, roadmap 37.7); `None` for a Node.js or Bun project.
    #[serde(default)]
    pub url_rewriting: Option<String>,
    /// The Live reload switch of a PHP project (roadmap 43.6); `None` for a Node.js or Bun
    /// project, whose dev server reloads its pages itself.
    #[serde(default)]
    pub live_reload: Option<bool>,
    /// The paths of a PHP project whose pages get no live reload (design updates BX 12),
    /// changed only on the Behaviour tab; `None` for a Node.js or Bun project.
    #[serde(default)]
    pub live_skip_paths: Option<Vec<String>>,
    pub install: Vec<String>,
    /// The app processes, as `name: command`.
    pub processes: Vec<String>,
    /// What `pendevo config` changed; empty when it only printed.
    pub changed: Vec<String>,
    /// What was done.
    pub message: Option<String>,
}

/// A step of long work, sent before the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// What it does now: `Downloading PHP 8.4.15`.
    pub step: String,
    pub done_bytes: u64,
    pub total_bytes: Option<u64>,
    /// A source of a check for new versions that was just read.
    #[serde(default)]
    pub source: Option<SourceLine>,
}

/// The backups of an instance, for `pendevo db backups`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupList {
    pub instance: String,
    /// `MySQL`, `MariaDB`, `PostgreSQL` or `MongoDB`.
    pub engine: String,
    /// `<data>\\backups\\<instance>`.
    pub folder: PathBuf,
    /// The database asked for; `None` lists every database's backups.
    pub database: Option<String>,
    /// Newest first.
    pub backups: Vec<BackupEntry>,
}

/// One backup file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    pub database: String,
    /// Why it was made: `manual`, `before_drop`, `before_import` or `before_restore`;
    /// `None` for a backup made before PenDevo recorded it.
    pub kind: Option<String>,
    /// When it was made, local time, as its file name says: `2026-12-05 09:30`.
    pub time: String,
    /// When the file was last written, milliseconds since 1970.
    pub made_ms: u64,
    pub size_bytes: u64,
    /// The file name, which `pendevo db restore` and `--delete` take.
    pub file: String,
    pub path: PathBuf,
}

/// A deleted backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedBackup {
    pub instance: String,
    pub path: PathBuf,
    /// What was done.
    pub message: String,
}

/// The databases of each instance, for `pendevo db list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseList {
    pub instances: Vec<InstanceDatabases>,
}

/// One instance and its databases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceDatabases {
    pub name: String,
    /// `MySQL`, `MariaDB`, `PostgreSQL` or `MongoDB`.
    pub engine: String,
    pub version: String,
    pub port: u16,
    /// The instance's status, as `pendevo list` shows it.
    pub status: String,
    /// The databases, as last read from the running server; empty while it does not run.
    pub databases: Vec<DatabaseEntry>,
    /// Why there is no list and what to do, for an instance that does not run.
    pub note: Option<String>,
}

/// One database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseEntry {
    pub name: String,
    pub size_bytes: u64,
}

/// A new database and how a project connects to it, as Copy › .env lines gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDatabase {
    pub instance: String,
    pub engine: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    /// The user a project connects as; `None` on MongoDB without authentication.
    pub user: Option<String>,
    /// That user's password; `None` when it has none.
    pub password: Option<String>,
    /// The connection URL with the user and password.
    pub url: String,
    /// The `.env` lines of Copy › .env lines, one per line.
    pub env_lines: String,
    /// The project's `.env` that `--write-env` wrote.
    #[serde(default)]
    pub env: Option<EnvPlan>,
    /// What was done.
    pub message: String,
}

/// The end of a drop, backup, import, export or restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseTaskOutcome {
    /// `drop`, `backup`, `import`, `export` or `restore`.
    pub action: String,
    pub instance: String,
    pub database: String,
    /// What was done.
    pub message: String,
    /// The backup PenDevo made: the backup itself, the one before a drop or import, or the
    /// one an export copied.
    pub backup: Option<PathBuf>,
    /// The file an export wrote, or the file an import or a restore read.
    pub file: Option<PathBuf>,
    /// The commands that undo a drop, an import or a restore, in order: they restore the
    /// backup PenDevo made first (roadmap 22.7a).
    #[serde(default)]
    pub undo: Vec<String>,
    /// Warnings, such as a running project that starts with the instance.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Which PenDevo answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// PenDevo's version, such as `0.1.0`.
    pub version: String,
    pub pid: u32,
    /// The folder PenDevo runs from (where `data\\` lives).
    pub root: PathBuf,
    /// The app has loaded its projects and services and takes every request.
    pub loaded: bool,
    /// Why the load failed, when it did.
    pub load_failed: Option<String>,
    /// What PenDevo set going when it opened; `None` until it has (roadmap 42.11).
    #[serde(default)]
    pub opening: Option<crate::api::Opening>,
}

/// Everything PenDevo runs, for `pendevo list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub projects: Vec<ProjectSummary>,
    pub instances: Vec<InstanceSummary>,
    /// The Web proxy and Mailpit.
    pub services: Vec<ServiceSummary>,
}

/// One project in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub name: String,
    /// `running`, `starting`, `stopping`, `stopped`, `crashed`, `not_set_up` or
    /// `in_terminal`.
    pub status: String,
    /// `php`, `node` or `bun`.
    pub runtime: String,
    /// The address through the Web proxy.
    pub url: String,
    pub folder: PathBuf,
    /// The public address while the project is shared (`pendevo share`).
    #[serde(default)]
    pub share_url: Option<String>,
}

/// One database instance in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceSummary {
    pub name: String,
    /// `MySQL`, `MariaDB`, `PostgreSQL`, `Redis`, `MongoDB` or `Meilisearch`.
    pub engine: String,
    pub version: String,
    pub port: u16,
    /// `running`, `starting`, `initializing`, `restarting`, `restoring`, `stopping`,
    /// `stopped` or `crashed`.
    pub status: String,
    /// The connection URL without the password.
    pub url: String,
}

/// The Web proxy or Mailpit in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceSummary {
    /// `proxy` or `mailpit`, the names the control and log requests take.
    pub name: String,
    /// `running`, `starting`, `stopping`, `stopped`, `crashed` or `not_installed`.
    pub status: String,
    pub version: Option<String>,
    /// The proxy's HTTP port, or Mailpit's SMTP port.
    pub port: u16,
    /// The proxy's HTTPS port while local HTTPS is on.
    pub https_port: Option<u16>,
    /// Mailpit's web inbox.
    pub url: Option<String>,
}

/// A project's details, for `pendevo describe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDetails {
    pub name: String,
    pub status: String,
    /// The error of a crash or a failed start.
    pub error: Option<String>,
    /// What needs a look in the project (roadmap 37), problems before notes; empty when
    /// nothing does. The project is checked again just before the answer.
    #[serde(default)]
    pub problems: Vec<ProjectProblem>,
    pub folder: PathBuf,
    /// The parked folder the project folder is in (roadmap 39.2); `None` when it is in none.
    #[serde(default)]
    pub parked: Option<ParkedUse>,
    /// The folder the web server serves (`public` for Laravel).
    pub web_root: PathBuf,
    /// How the project's web server answers a URL that is not a file (roadmap 37.7); `None`
    /// for a Node.js or Bun project.
    #[serde(default)]
    pub url_rewriting: Option<UrlRewritingUse>,
    /// The Live reload switch of a PHP project (roadmap 43.6); `None` for a Node.js or Bun
    /// project.
    #[serde(default)]
    pub live_reload: Option<bool>,
    /// The paths of a PHP project whose pages get no live reload (design updates BX 12);
    /// `None` for a Node.js or Bun project.
    #[serde(default)]
    pub live_skip_paths: Option<Vec<String>>,
    /// The hints of live reload (design updates BX 6) as sentences, only while the switch is
    /// on.
    #[serde(default)]
    pub hints: Vec<String>,
    /// The watch script the project could run on start (BX 5); `None` when there is none.
    #[serde(default)]
    pub watch_script: Option<WatchScriptUse>,
    /// `php`, `node` or `bun`.
    pub runtime: String,
    /// The addresses through the Web proxy: the domain first, then each alias.
    pub urls: Vec<String>,
    /// The project's own web server or dev server, without the proxy.
    pub direct_url: String,
    /// Why the addresses in `urls` do not answer now and what to open instead: the Web proxy
    /// is not installed, or it is not running. `None` while the proxy runs or starts.
    #[serde(default)]
    pub url_note: Option<String>,
    /// The address the dev server printed, while it runs.
    pub local_url: Option<String>,
    /// The public address while the project is shared.
    pub share_url: Option<String>,
    pub ports: Vec<PortUse>,
    /// What the project runs on: PHP and its web server, or Node.js or Bun, and the Node.js of
    /// a PHP project.
    pub builds: Vec<BuildUse>,
    /// The instances in Start with, in order.
    pub start_with: Vec<String>,
    /// How to connect to each instance in Start with.
    pub databases: Vec<LinkedDatabase>,
    /// `<data>\\logs\\<project>`.
    pub log_folder: PathBuf,
    pub logs: Vec<LogPath>,
}

/// A `package.json` script that builds the CSS while the project runs, as `pendevo describe`
/// and `pendevo live` give it (design updates BX 5, 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchScriptUse {
    /// The script's name: `watch`, `dev` or `start`.
    pub script: String,
    /// The command that runs it: `npm run watch`.
    pub command: String,
    /// The project has a Node.js version, so PenDevo can add the process to On start.
    pub has_node: bool,
}

/// Live reload of a PHP project, for `pendevo live` (design updates BX 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveStatus {
    pub name: String,
    /// The saved switch.
    pub live_reload: bool,
    /// The paths whose pages get no live reload (design updates BX 12); changed only on the
    /// project's Behaviour tab.
    #[serde(default)]
    pub live_skip_paths: Vec<String>,
    /// `watching`, `waiting` (it starts when the project runs), `no_proxy` (the Web proxy
    /// or PenDevo's listener does not run) or `off`.
    pub state: String,
    /// How many pages have a live reload stream open now.
    pub connected: usize,
    /// The hints of design updates BX 6 as sentences; empty while the switch is off.
    pub hints: Vec<String>,
    /// The watch script of BX 5, while the switch is on.
    pub watch_script: Option<WatchScriptUse>,
    /// What was done and where it stands, in a sentence.
    pub message: String,
}

/// A deleted project, for `pendevo delete` (roadmap 39.6).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedProject {
    pub project: String,
    /// What was done and what was kept.
    pub message: String,
    /// What happened to the code folder: `kept` (not in a parked folder), `recycle_bin`
    /// (moved there; it can be restored) or `deleted` (for good, with `--permanent`).
    #[serde(default)]
    pub code_folder: String,
    /// The code folder.
    #[serde(default)]
    pub folder: PathBuf,
    /// The database instances in the project's Start with. They and every database are kept.
    #[serde(default)]
    pub linked_databases: Vec<String>,
}

/// The parked folders (roadmap 39.2), for `pendevo parked`, `park` and `unpark`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParkedList {
    /// Every parked folder, the projects folder first when it is parked.
    pub folders: Vec<ParkedFolder>,
    /// `park` or `unpark` changed the setting; `false` when it was so already, and for
    /// `parked`.
    pub changed: bool,
    /// What was done, or what the list shows.
    pub message: String,
}

/// One parked folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParkedFolder {
    pub folder: PathBuf,
    /// It is the projects folder (Settings › General).
    pub projects_folder: bool,
    /// The folder can be read now; a drive that is not plugged in is not.
    pub reachable: bool,
    /// The projects whose folder is a subfolder of it.
    pub projects: Vec<ParkedProject>,
    /// The subfolders that did not become a project, and why.
    pub skipped: Vec<SkippedSubfolder>,
}

/// A project in a parked folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParkedProject {
    pub name: String,
    /// PenDevo added it from the folder and its page was not opened yet (the row's New tag).
    pub new: bool,
    /// Why it is not named after its folder (roadmap 39): `Named api-2: api is used by
    /// D:\PenDevo\www\api`; `None` when it is.
    #[serde(default)]
    pub naming: Option<String>,
}

/// A subfolder of a parked folder that did not become a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedSubfolder {
    pub folder: PathBuf,
    pub reason: String,
}

/// How a project stands to the parked folders, as `pendevo describe` gives it (roadmap 39.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParkedUse {
    /// The parked folder the project folder is a subfolder of.
    pub folder: PathBuf,
    /// PenDevo added the project from the folder by itself; `false` for a project made with
    /// create or New project in a parked folder.
    pub found: bool,
    /// Its page was not opened yet (the row's New tag).
    pub new: bool,
    /// The owner changed it since PenDevo added it (a setting, the start command, a linked
    /// database), so it stays when its folder is deleted.
    pub changed: bool,
    /// Why it is not named after its folder (roadmap 39): `Named api-2: api is used by
    /// D:\PenDevo\www\api`; `None` when it is.
    #[serde(default)]
    pub naming: Option<String>,
}

/// The URL rewriting of a PHP project, as `pendevo describe` gives it (roadmap 37.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlRewritingUse {
    /// The project's setting: `auto`, `front-controller` or `files-only`.
    pub setting: String,
    /// What the web server does now: `front-controller` (a URL that is not a file goes to
    /// `index.php`) or `files-only` (it gives 404) on Nginx; `htaccess` on Apache, which
    /// follows the project's `.htaccess` and ignores the setting.
    pub mode: String,
    /// Why: "Laravel detected", ".htaccess sends to index.php", "Laravel template", "no front
    /// controller found", "set for this project" or "Apache reads .htaccess".
    pub reason: String,
}

/// One thing in a project that needs a look (roadmap 37), as `pendevo describe` and a failed
/// `pendevo start` give it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectProblem {
    /// A stable code, such as `folder_missing` or `php_version`. Codes never change once
    /// released; new ones may be added.
    pub code: String,
    /// `problem`, or `note` for what is worth knowing but does not stop the project.
    pub severity: String,
    /// One line saying what is wrong.
    pub text: String,
    /// What was found: file names, versions.
    pub found: String,
    /// What the user can do, sometimes naming a command; `None` when there is nothing to add.
    #[serde(default)]
    pub hint: Option<String>,
}

impl ProjectProblem {
    /// Returns whether this is a note rather than a problem.
    pub fn is_note(&self) -> bool {
        self.severity == "note"
    }
}

impl From<&crate::project_check::Problem> for ProjectProblem {
    fn from(problem: &crate::project_check::Problem) -> ProjectProblem {
        ProjectProblem {
            code: problem.code.as_str().to_owned(),
            severity: problem.severity.as_str().to_owned(),
            text: problem.text.clone(),
            found: problem.found.clone(),
            hint: problem.hint.clone(),
        }
    }
}

/// One port a project uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortUse {
    /// `web server`, `php-cgi` or `app`.
    pub role: String,
    pub port: u16,
}

/// One build a project runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildUse {
    /// `PHP`, `Nginx`, `Apache`, `Node.js` or `Bun`.
    pub component: String,
    pub version: String,
    /// The build's folder in `bin`; `None` when it is not installed.
    pub folder: Option<PathBuf>,
}

/// How a project connects to an instance of its Start with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedDatabase {
    pub instance: String,
    /// `None` when no instance has this name any more.
    pub engine: Option<String>,
    pub version: Option<String>,
    /// The instance's status, or `missing`.
    pub status: String,
    pub host: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub password: Option<String>,
    /// The databases, as last read from the running server.
    pub databases: Vec<String>,
    /// The connection URL with the user and password.
    pub url: Option<String>,
    /// Per database, the user and URL Copy URL gives on the Databases page (roadmap 42.7).
    #[serde(default)]
    pub logins: Vec<DatabaseLogin>,
}

/// How a project connects to one database of an instance, as Copy URL gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseLogin {
    pub database: String,
    /// The user Copy URL picks: a PenDevo user that can use the database, else the admin.
    pub user: Option<String>,
    pub password: Option<String>,
    /// The URL with the user, the password and the database.
    pub url: String,
}

/// A log file of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogPath {
    /// The process: `nginx`, `php-cgi 8.4`, `npm install`, `next dev`.
    pub process: String,
    /// The log's tab: `app.log`, `errors`.
    pub label: String,
    pub path: PathBuf,
}

/// The outcome of a control request or a poweroff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlOutcome {
    /// `start`, `stop`, `restart` or `poweroff`.
    pub action: String,
    pub targets: Vec<TargetOutcome>,
}

impl ControlOutcome {
    /// Returns whether every target reached the state asked for.
    pub fn all_ok(&self) -> bool {
        self.targets.iter().all(|target| target.ok)
    }
}

/// What happened to one project, instance or service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetOutcome {
    pub name: String,
    pub kind: TargetKind,
    /// It reached the state asked for.
    pub ok: bool,
    /// Its status when the wait ended.
    pub status: String,
    /// What happened, and on failure what to do next.
    pub message: String,
    /// The project's address, once it runs.
    pub url: Option<String>,
    /// The project's own web server or dev server, without the proxy, once it runs.
    #[serde(default)]
    pub direct_url: Option<String>,
    /// Why `url` does not answer and what to open instead, when the Web proxy is not
    /// installed or not running (design updates AR).
    #[serde(default)]
    pub url_note: Option<String>,
    /// The last log lines of a crash or a failed start.
    pub log_lines: Vec<LogEntry>,
    /// What needs a look in a project that did not start or restart (roadmap 37), problems
    /// before notes; empty otherwise.
    #[serde(default)]
    pub problems: Vec<ProjectProblem>,
    /// `--all` left it out: a project started from a terminal, or one without a start command
    /// (roadmap 42.9). `ok` is true and `message` says why.
    #[serde(default)]
    pub skipped: bool,
    /// The wait ended before it reached the state asked for; it goes on in PenDevo, so the
    /// command reports `still_running` (roadmap 42.9).
    #[serde(default)]
    pub timed_out: bool,
}

/// Log lines, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLines {
    pub lines: Vec<LogEntry>,
}

/// One log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// When PenDevo read the line, milliseconds since 1970.
    pub time_ms: u64,
    /// The log it came from: `nginx`, `php-cgi`, `app`, `mysql-8.4`.
    pub source: String,
    pub text: String,
}

/// Why a request was not carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub kind: FailureKind,
    /// What went wrong and what to do next.
    pub message: String,
}

/// The kinds of failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// The client speaks another protocol version.
    ProtocolMismatch,
    /// The request could not be read.
    BadRequest,
    /// The app has not loaded yet, or its load failed.
    NotLoaded,
    /// The app is closing and takes no requests.
    Closing,
    /// No project, instance or service has that name, or no project holds the folder.
    NotFound,
    /// The app does not do this for that target.
    Refused,
    /// The work ran and failed.
    Failed,
    /// The wait ended (the timeout passed) before the work did; the work goes on in PenDevo
    /// (roadmap 42.3). The command exits with 1, as for `Failed`.
    StillRunning,
    /// A version PenDevo does not list, and its official source answered with an error or
    /// with something PenDevo cannot read.
    SourceFailed,
    /// A version PenDevo does not list, and its official source could not be reached.
    Offline,
    /// The Recycle Bin would not take the code folder of a project in a parked folder, so
    /// nothing was deleted; `pendevo delete --permanent` deletes it for good (roadmap 39.6).
    RecycleBinRefused,
}

impl Failure {
    /// Makes a failure.
    ///
    /// * `kind` - the kind.
    /// * `message` - what went wrong and what to do next.
    ///
    /// Returns the failure.
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Failure {
        Failure {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_replies_read_back_as_written() {
        let line = RequestLine {
            protocol: PROTOCOL,
            request: Request::Control {
                action: Action::Restart,
                target: Target::Named {
                    name: "shop".to_owned(),
                    kind: None,
                },
                timeout_secs: 120,
            },
        };
        let text = serde_json::to_string(&line).unwrap();
        assert_eq!(
            text,
            r#"{"protocol":1,"request":{"type":"control","action":"restart","target":{"named":{"name":"shop","kind":null}},"timeout_secs":120}}"#
        );
        assert_eq!(serde_json::from_str::<RequestLine>(&text).unwrap(), line);

        let reply = ReplyLine {
            protocol: PROTOCOL,
            reply: Reply::Answer(Answer::Found {
                project: "shop".to_owned(),
            }),
        };
        let text = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            text,
            r#"{"protocol":1,"reply":{"answer":{"type":"found","project":"shop"}}}"#
        );
        assert_eq!(serde_json::from_str::<ReplyLine>(&text).unwrap(), reply);
    }

    #[test]
    fn a_target_kind_may_be_left_out() {
        let text = r#"{"type":"logs","name":"shop","tail":20,"follow":false}"#;
        let request: Request = serde_json::from_str(text).unwrap();
        assert_eq!(
            request,
            Request::Logs {
                name: "shop".to_owned(),
                kind: None,
                tail: 20,
                follow: false
            }
        );
        let all = r#"{"type":"control","action":"stop","target":"all_projects","timeout_secs":5}"#;
        assert!(matches!(
            serde_json::from_str::<Request>(all).unwrap(),
            Request::Control {
                target: Target::AllProjects,
                ..
            }
        ));
    }
}
