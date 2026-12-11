//! The [`Command`] list the UI sends to the core, and the request types it carries.

use std::path::PathBuf;

use super::{DeleteOutcome, LogHandle, NoticeAction, ShareRequest};
use crate::catalog::ComponentKind;
use crate::databases::admin::Access;
use crate::databases::config::InstanceConfig;
use crate::databases::instance::Engine;
use crate::ports::Port;
use crate::project::{Commands, JsEngine, Project, ProjectId, Template};
use crate::settings::{Settings, WebServerKind};
use crate::templates::ViteFlavour;

/// What the New project form sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateProject {
    pub name: String,
    pub folder: PathBuf,
    pub domain: String,
    pub aliases: Vec<String>,
    pub template: Template,
    pub runtime: RuntimeRequest,
    /// The On start commands as edited in the dialog; `None` keeps the template defaults.
    pub commands: Option<Commands>,
    pub vite: ViteFlavour,
    /// The backend or app port; `None` picks a free one.
    pub port: Option<Port>,
    /// Open a terminal in the folder after creating (Blank with Node.js or Bun).
    pub open_terminal: bool,
    /// The database instances started before the project (Start with), by name.
    pub start_with: Vec<String>,
    /// The served folder inside the project folder (`pendevo create --web-root`); `None`
    /// keeps the template's or the folder's own.
    pub web_root: Option<String>,
}

/// The runtime chosen in New project. Versions that are not installed are downloaded first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeRequest {
    Php {
        php: String,
        web_server: WebServerKind,
        web_server_version: String,
        node: Option<String>,
    },
    Js {
        engine: JsEngine,
        version: String,
    },
}

/// Where an Import reads from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportSource {
    File(PathBuf),
    Backup(PathBuf),
}

/// A file or folder action that starts a program, which only the core may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    /// A folder in Explorer.
    Folder(PathBuf),
    /// `explorer /select,<file>`.
    ShowInFolder(PathBuf),
    /// A file in the editor from Settings, or the Windows default program.
    InEditor(PathBuf),
    /// An address in the default browser.
    Url(String),
}

/// How Save in the Instance config dialog changes the Redis password.
#[derive(Clone, PartialEq, Eq)]
pub enum PasswordChange {
    /// Keep the stored password, or no password.
    Keep,
    /// Remove the password.
    Clear,
    /// Use this password; empty is the same as Clear.
    Set(String),
}

impl std::fmt::Debug for PasswordChange {
    /// Never prints the password itself.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PasswordChange::Keep => formatter.write_str("Keep"),
            PasswordChange::Clear => formatter.write_str("Clear"),
            PasswordChange::Set(_) => formatter.write_str("Set(…)"),
        }
    }
}

/// The source of request ids: every save gets its own, so the page or the `pendevo` command
/// that sent it finds its outcome in [`Snapshot::saves`](super::Snapshot::saves).
static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Returns a request id no other request of this PenDevo has.
pub fn new_request_id() -> u64 {
    NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A save of an edited copy (a project, the settings) with the copy it was based on (roadmap
/// 42.4). The engine refuses the save when what it holds has changed since that copy was
/// read (in another page, the tray or the `pendevo` command), so an edit never silently puts
/// back values changed meanwhile. The outcome is kept under `request` in
/// [`Snapshot::saves`](super::Snapshot::saves).
#[derive(Debug, Clone, PartialEq)]
pub struct Save<T> {
    /// The edited copy to save.
    pub value: T,
    /// The copy the edit started from; `None` saves without the check.
    pub based_on: Option<T>,
    /// The id the outcome is kept under.
    pub request: u64,
}

impl<T> Save<T> {
    /// Makes a save with a new request id.
    ///
    /// * `value` - the edited copy.
    /// * `based_on` - the copy the edit started from, or `None` to save without the check.
    ///
    /// Returns the save, boxed for its command.
    pub fn new(value: T, based_on: Option<T>) -> Box<Save<T>> {
        Box::new(Save {
            value,
            based_on,
            request: new_request_id(),
        })
    }
}

impl Command {
    /// Wraps the command with a new request id, so its outcome can be found (roadmap 42.5).
    ///
    /// Returns the request id and the wrapped command.
    pub fn tracked(self) -> (u64, Command) {
        let request = new_request_id();
        (
            request,
            Command::Tracked {
                request,
                command: Box::new(self),
            },
        )
    }
}

/// What the UI asks the core to do. Commands are idempotent; the core rejects illegal ones.
#[derive(Debug, Clone)]
pub enum Command {
    /// Another command sent with a request id (roadmap 42.5): the engine carries it out as
    /// usual and keeps, under the id, the tasks it started or why it was refused, in
    /// [`Snapshot::requests`](super::Snapshot::requests). Make one with [`Command::tracked`].
    Tracked {
        request: u64,
        command: Box<Command>,
    },
    StartProject(ProjectId),
    /// A page load of the project reached the Web proxy's start page (roadmap 40.3, design
    /// updates BL): a Stopped project starts as Start does, a Crashed one starts again as
    /// Restart does, one waiting in the start order starts at once, and a Starting or Running
    /// one is left as it is. Only the wake listener sends it.
    StartFromBrowser(ProjectId),
    StopProject(ProjectId),
    /// Shares a running project on the internet through a Cloudflare tunnel.
    StartShare {
        project: ProjectId,
        request: ShareRequest,
    },
    /// Ends the sharing of a project; the project keeps running.
    StopShare(ProjectId),
    /// Checks again whether a share that was not reachable now reaches the project.
    CheckShare(ProjectId),
    /// Replaces a quick share that is not reachable with a new quick tunnel (a new address).
    NewShareLink(ProjectId),
    /// Settings › Sharing › Connect Cloudflare: log in, then create PenDevo's tunnel.
    ConnectCloudflare,
    /// Settings › Sharing › Disconnect: stops the named shares and deletes PenDevo's tunnel.
    DisconnectCloudflare,
    /// The domain of the connected account, typed when Cloudflare did not say which it is.
    SetCloudflareDomain(String),
    RestartProject(ProjectId),
    /// The project's address gave an HTTP answer to `pendevo start` or `restart`, which made
    /// its own check: the engine's wait for the first answer ends, so the project shows
    /// Running at once (roadmap 22.13). Ignored unless that wait still runs.
    HttpAnswered(ProjectId),
    /// Restart one process of a running project.
    RestartProcess {
        project: ProjectId,
        process: String,
    },
    CreateProject(CreateProject),
    /// Duplicate with another version: a new project on the same code folder.
    DuplicateProject {
        source: ProjectId,
        changes: crate::project::DuplicateChanges,
    },
    /// Save changed project settings; a running project restarts only what changed. A save
    /// based on an older copy of the project is refused (roadmap 42.4).
    SaveProject(Box<Save<Project>>),
    /// Add the site address settings (`WP_HOME`, `WP_SITEURL`) to the `wp-config.php` of
    /// these WordPress projects, so they follow a renamed domain (design updates M).
    AddWordPressSiteAddress(Vec<ProjectId>),
    /// Delete a project (stopped first when it runs). Outside parked folders its code folder
    /// is kept; in a parked folder it goes to the Recycle Bin, or with `permanent` (asked
    /// again after the Recycle Bin refused) it is deleted for good (roadmap 39.6). Databases
    /// are never dropped.
    DeleteProject {
        name: ProjectId,
        permanent: bool,
        /// Gets the outcome once the delete is done, refused or failed (the command pipe).
        done: Option<std::sync::mpsc::Sender<DeleteOutcome>>,
    },
    ReassignPorts(ProjectId),
    ReinstallDependencies(ProjectId),
    /// Save the suggested start command (Use this).
    UseSuggestion(ProjectId),
    /// Add the project's watch script and its package install to On start and save (the blue
    /// bar of the Behaviour tab, design updates BX 5).
    AddWatchScript(ProjectId),
    OpenTerminal(ProjectId),
    /// Delete the project's `public/hot` file, left from a Vite dev server that stopped
    /// (Remove public/hot). Only that file inside the project folder is deleted.
    RemoveViteHot(ProjectId),
    /// Copying happens in the UI; this only asks the core for the activate scripts.
    WriteActivateScripts(ProjectId),
    /// Stop a process that was started from a terminal (after the user confirmed).
    StopTerminalProcess {
        project: ProjectId,
        pid: u32,
    },
    BringWindowToFront {
        project: ProjectId,
        process: String,
    },
    SetXdebug {
        project: ProjectId,
        on: bool,
    },
    /// Cancel of the Xdebug download in a project's PHP tab: only that project stops waiting
    /// and its switch goes off; the download stops when no project waits for it any more.
    CancelXdebug {
        project: ProjectId,
    },

    StartInstance(String),
    StopInstance(String),
    RestartInstance(String),
    AddInstance {
        engine: Engine,
        name: String,
        version: String,
        port: Option<Port>,
        start_on_open: bool,
    },
    SetInstanceStartOnOpen {
        instance: String,
        on: bool,
    },
    /// Start a project when PenDevo opens, or not; saved at once.
    SetProjectStartOnOpen {
        project: ProjectId,
        on: bool,
    },
    /// Save the config of an instance (dialog 2.8); a running instance restarts.
    SetInstanceConfig {
        instance: String,
        /// The new fields; its `password` is ignored, `password` below says what changes.
        config: InstanceConfig,
        password: PasswordChange,
        /// The build id to run from now on (only while the instance is stopped, and only of
        /// the same version line); `None` keeps the build.
        build: Option<String>,
    },
    /// Open the instance's override file in the editor, creating it first when missing.
    OpenInstanceOverride(String),
    /// Remove an instance (2.9): stop it when it runs, forget it, delete its config, logs and
    /// data folder and unlink it from every project that starts with it. Its backups stay.
    RemoveInstance {
        instance: String,
    },
    /// Change the instances a project starts with; saved at once and used at its next start.
    SetProjectStartWith {
        project: ProjectId,
        instances: Vec<String>,
    },
    CreateDatabase {
        instance: String,
        name: String,
        charset: String,
        collation: String,
        /// A user that gets all privileges on the new database, with its password.
        user: Option<(String, String)>,
    },
    DropDatabase {
        instance: String,
        name: String,
    },
    BackupDatabase {
        instance: String,
        name: String,
    },
    /// Reads an instance's backup folder on a worker thread, for its page (design updates AJ).
    ReadBackups(String),
    /// Deletes one backup file of an instance; refused while a backup or import of its
    /// database runs.
    DeleteBackup {
        instance: String,
        path: PathBuf,
    },
    /// Imports a file, or restores one of PenDevo's backups (`ImportSource::Backup`, which
    /// always backs the database up first). A restore and an import with `drop_tables` get
    /// the safety layers of roadmap 22.7a; `trial_load` loads the file into a temporary
    /// database first (`pendevo db restore --quick` turns it off). On MySQL, MariaDB and
    /// PostgreSQL the file runs as `user`, a user of the database (roadmap 34.5); `None`
    /// takes the only such user. MongoDB ignores it.
    ImportDatabase {
        instance: String,
        database: String,
        source: ImportSource,
        backup_first: bool,
        drop_tables: bool,
        trial_load: bool,
        user: Option<String>,
    },
    CreateUser {
        instance: String,
        name: String,
        password: String,
        access: Access,
    },
    ChangeAccess {
        instance: String,
        user: String,
        access: Access,
        /// The access the edit started from; when the user's access has changed since, nothing
        /// is changed (roadmap 42.4). `None` changes it without the check.
        based_on: Option<Access>,
    },
    ResetPassword {
        instance: String,
        user: String,
        password: String,
    },
    DeleteUser {
        instance: String,
        user: String,
    },
    SetRootPassword {
        instance: String,
        password: String,
    },
    RecoverRoot(String),
    OpenAdminer(String),
    OpenHeidiSql(String),
    /// Backup on a Meilisearch instance: a dump of the whole instance (design updates AO.6).
    BackupInstance(String),
    /// Restore on a Meilisearch instance: replace all its data with a dump, after a dump of
    /// the data as it is now when `backup_first` is set (design updates AO.7).
    RestoreInstance {
        instance: String,
        /// The `.dump` file: one of its backups or a file picked with Restore from file….
        dump: PathBuf,
        backup_first: bool,
    },
    /// Say that a file picked for a Meilisearch Restore is not a dump: the page checked it
    /// with `runtime::meilisearch::is_meilisearch_dump` and asks nothing (design updates
    /// AP.7).
    RefuseDump(PathBuf),
    /// Read a running Meilisearch instance's indexes again, for its page.
    ReadIndexes(String),
    /// Check whether a Meilisearch instance has its default search key, for the Copy key
    /// menu that just opened (design updates BG.4); the answer is
    /// [`InstanceView::search_key`](crate::api::InstanceView::search_key).
    ReadSearchKey(String),
    /// Copy key › Master key or Search key on a Meilisearch instance (design updates BG.3):
    /// the engine reads the key and hands it to the UI through `Snapshot::clipboard`, with a
    /// "Master key copied." or "Search key copied." toast.
    CopyMeilisearchKey {
        instance: String,
        key: crate::api::MeilisearchKey,
    },
    /// Open MongoDB Compass connected to a MongoDB instance (design updates AI.6); Get
    /// Compass is `Open(OpenTarget::Url(COMPASS_DOWNLOAD))`.
    OpenCompass {
        instance: String,
        /// The database chosen on the page, which goes into the connection string.
        database: Option<String>,
    },

    /// Supervise the services left from the last session again.
    ReattachLeftovers,
    /// Stop the services left from the last session.
    StopLeftovers,
    /// Stop a process from `<data>\bin` that PenDevo does not supervise (PID).
    StopLeftoverProcess(u32),
    /// Clean up orphans: list every process from `<data>\bin` that no job owns.
    FindOrphans,
    /// End the orphans the last search listed.
    StopOrphans,

    StartProxy,
    StopProxy,
    ReloadProxy,
    StartMailpit,
    StopMailpit,
    RestartMailpit,
    SetSharedStartOnOpen {
        mailpit: bool,
        on: bool,
    },

    /// Install the builds a project pins that are missing (design updates D.4): each is
    /// installed again from the catalog at its version, and every project pinned to the same
    /// missing build is pinned to the new one. A build of that version that is already
    /// installed is used instead of a download.
    InstallMissingBuilds(ProjectId),
    /// Download and install a release; `arch` picks between the x64 and x86 builds of one
    /// version, when the catalog has both.
    Install {
        kind: ComponentKind,
        version: String,
        arch: crate::builds::Arch,
    },
    /// Download and install Nginx for the Web proxy, from Install the Web proxy (0.1): the
    /// proxy starts as soon as this install is done. A Cancel, a failure or the closing of
    /// PenDevo starts nothing; an Nginx install from Components never starts the proxy.
    InstallProxy {
        version: String,
        arch: crate::builds::Arch,
    },
    CancelTask(u64),
    /// Delete a build folder, unless a project, an instance or the Web proxy uses it.
    RemoveComponent {
        kind: ComponentKind,
        /// The folder name in `<data>\bin\<component>`.
        folder: String,
    },
    /// Scan `bin` again, also running the folders that could not be used before.
    RescanComponents,
    /// Delete the Xdebug DLL from every PHP build of a series ("8.4").
    RemoveXdebug {
        series: String,
    },
    /// Download a PECL extension (redis, apcu, imagick) into a PHP build.
    InstallPeclExtension {
        /// The PHP build id.
        php: String,
        extension: String,
    },
    /// Delete a PECL extension from a PHP build; projects that had it on get it turned off.
    RemovePeclExtension {
        /// The PHP build id.
        php: String,
        extension: String,
    },
    /// Check for new versions: read the official version lists of these components, all at the
    /// same time; empty reads every one (roadmap 22.8a).
    RefreshCatalog {
        kinds: Vec<ComponentKind>,
    },

    /// Save the settings; a save based on an older copy of them is refused (roadmap 42.4).
    SaveSettings(Box<Save<Settings>>),
    /// Set up the NRPT rule for the domain suffix (one UAC prompt).
    SetUpDnsRule,
    /// Remove the NRPT rule (one UAC prompt).
    RemoveDnsRule,
    /// Make the PenDevo CA (when there is none) and have Windows trust it; the proxy then
    /// serves HTTPS. Windows shows its own Security Warning dialog.
    SetUpHttps,
    /// Take the PenDevo CA out of Windows, delete it and every project certificate; the proxy
    /// goes back to HTTP only.
    RemoveHttps,
    /// Renew the PenDevo CA: make a new one, have Windows trust it and remove the old one
    /// (Windows asks twice), then remake every project certificate. A No keeps the old CA.
    RenewHttps,
    Open(OpenTarget),
    /// Empty the view of a log buffer (Clear). The file is not touched.
    ClearLog(LogHandle),
    CheckForUpdates,
    /// Skip this version: the newer release is no longer shown until a newer one comes out or
    /// the user clicks Check for updates.
    SkipUpdate(String),
    /// Update and restart, confirmed for this version.
    InstallUpdate(String),
    /// Hide for 30 days on the notice that PenDevo is over six months old (1.1q).
    HideOldBuildNotice,
    /// Close of a failed update's dialog: the failure is forgotten.
    DismissUpdateFailure,
    /// Build the diagnostics report and hand it to the UI through [`Snapshot::clipboard`].
    CopyDiagnostics {
        /// The display scaling the window sees, in percent.
        scaling_percent: Option<u32>,
    },
    /// Build a report for one toast (its message, the end of the related log and the
    /// diagnostics) and hand it to the UI through [`Snapshot::clipboard`].
    CopyNotice {
        /// The toast's message as shown.
        text: String,
        /// When it happened, as the UI shows it.
        when: String,
        /// The service or process it is about; its log goes into the report.
        action: Option<NoticeAction>,
        /// The display scaling the window sees, in percent.
        scaling_percent: Option<u32>,
    },
    /// Points a Terminal PATH slot at a build (an id), or at nothing.
    SetPathSlot {
        slot: crate::terminal_path::PathSlot,
        build: Option<String>,
    },
    /// Puts PenDevo's folders back at the front of the user PATH.
    PutPathFirst,
    /// Turns the PenDevo command row of the Terminal PATH page on or off.
    SetPendevoCommand(bool),
    /// Removes a folder from the system PATH through one UAC prompt.
    RemoveFromSystemPath(PathBuf),
    /// Hands the engine the keeper of the `pendevo` command's pipe, which the app made at
    /// start; another account holding the pipe shows one toast (design updates BI.2).
    #[cfg(windows)]
    AttachCommandPipe(std::sync::Arc<crate::command_pipe::PipeKeeper>),
    /// Try again to serve the `pendevo` command's pipe (Try again on 5.1p and 5.1q, and the
    /// Terminal PATH page opening). Does nothing while the pipe is served.
    RetryCommandPipe,
    /// The window got focus: re-check folders and terminal processes now.
    WindowFocused,
    /// The project page opened: check the project again (roadmap 37.2).
    CheckProject(ProjectId),
    /// The command pipe is about to answer with a project's problems (`pendevo describe`, a
    /// failed `pendevo start`): check the project again, then send on `done` the version of
    /// the first snapshot that holds the result.
    CheckProjectNow {
        project: ProjectId,
        done: std::sync::mpsc::Sender<u64>,
    },
    /// The PC is going to sleep or woke up.
    PowerSuspend,
    PowerResume,
    /// Stop everything and report through [`Snapshot::closing`].
    StopAllForExit,
    /// Windows logs off or shuts down: stop everything now, then send on the channel.
    SessionEnding(std::sync::mpsc::Sender<()>),
}
