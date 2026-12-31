//! The engine (spec: "Architecture principles"): one command thread owns every project,
//! database instance and shared service. Slow work (starting, stopping, downloads) runs on
//! worker threads that report back over a channel, and after each change the command thread
//! publishes a new [`Snapshot`] for the UI.
//!
//! Start it with [`start`]; the returned [`CoreHandle`] is the UI's only way in.

mod cloudflare;
mod components;
mod crashes;
mod databases;
mod delete;
mod dns_rule;
mod folder_watch;
mod http_wait;
mod https;
mod instances;
mod links;
mod live_reload;
#[cfg(test)]
mod live_reload_tests;
#[cfg(test)]
mod live_tests;
mod meilisearch;
mod open;
mod parked;
mod pecl;
mod project_check;
mod project_edits;
mod projects;
mod reattach;
mod records;
mod share;
mod shared;
mod start_queue;
mod start_times;
mod support;
mod terminal_path;
mod terminals;
mod tools;
mod updates;
mod url_rewriting;
mod vite_hot;
#[cfg(test)]
mod wake_tests;
mod xdebug;

pub(crate) use components::task_title;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::api::{
    Closing, Command, CoreHandle, Folders, LoadGate, LogFile, Notice, NoticeAction, NoticeLevel,
    Snapshot, StartProgress, TaskState,
};
use crate::catalog::Catalog;
use crate::catalog::download::Downloader;
use crate::clock::now_ms;
use crate::databases::instance::load_instances;
use crate::logs::rotate::{KEEP_OLD_FILES, LogWatcher, Rotation, rotated_path};
use crate::logs::tail::{LogTail, StartAt};
use crate::paths::Paths;
use crate::power::{Clock, SleepAwareClock};
use crate::project::{self, ProjectId};
use crate::settings::{Settings, read_json, write_json};
use crate::sync::lock;

use components::TaskEntry;
use instances::InstanceEntry;
use projects::ProjectEntry;
use shared::{MailpitEntry, ProxyEntry};
use start_times::{Stage, StartReporter, StartTimes};
use tools::AdminerEntry;

/// Asks the UI to draw again; called after each published snapshot.
pub type Repaint = Arc<dyn Fn() + Send + Sync>;

/// How long the command thread waits for a command before it looks at the services again.
const TICK: Duration = Duration::from_millis(200);

/// A snapshot is rebuilt at least this often, for log sizes and the dev server's URL.
const FULL_REFRESH: Duration = Duration::from_secs(2);

/// How often dev servers started from a terminal are looked for (spec: "Every 2 seconds").
const TERMINAL_SCAN: Duration = Duration::from_secs(2);

/// Toasts kept in the snapshot.
const MAX_NOTICES: usize = 50;

/// How many save outcomes and request outcomes the snapshot keeps ([`Snapshot::saves`],
/// [`Snapshot::requests`]).
const MAX_SAVES: usize = 32;

/// How long a finished task stays in the snapshot, so the UI can show its result.
const TASK_KEEP: Duration = Duration::from_secs(8);

/// Spec: "On P`_APMRESUMEAUTOMATIC: wait a 10-second grace period".
const RESUME_GRACE: Duration = Duration::from_secs(10);

/// Projects that were running, for Settings → "Restart projects that were running".
const RUNNING_FILE: &str = "running.json";

/// What a worker thread reports to the command thread.
#[derive(Debug)]
enum Event {
    /// A batch of changed files of a watched PHP project was handled (live reload).
    LiveBatch(String),
    /// Local HTTPS Set up, Remove or Renew ended.
    HttpsDone {
        job: https::HttpsJob,
        result: https::HttpsResult,
    },
    /// The elevated command of Remove from system PATH ended.
    SystemPathDone {
        folder: PathBuf,
        result: Result<(), String>,
    },
    /// The elevated command of the DNS rule's Set up or Remove ended.
    DnsRuleDone {
        set_up: bool,
        result: Result<(), String>,
    },
    ProjectProgress {
        name: ProjectId,
        step: crate::runtime::project::StartStep,
    },
    ProjectStarted {
        name: ProjectId,
        result: Result<crate::runtime::project::StartOutcome, projects::StartFailure>,
    },
    ProjectStopped {
        name: ProjectId,
        then_start: bool,
    },
    /// A started project's address answered HTTP, or gave no answer within its start
    /// timeout (roadmap 22.13).
    HttpChecked {
        name: ProjectId,
        /// The check the report belongs to.
        generation: u64,
        /// It answered; `false` means the start timeout passed first.
        answered: bool,
    },
    /// The changed processes of a project restarted after a save (`Err`: one did not start).
    ProjectPartsRestarted {
        name: ProjectId,
        result: Result<(), String>,
    },
    /// A first start has made the instance's data folder; the server starts next.
    InstanceInitialized {
        name: String,
    },
    InstanceDone {
        name: String,
        result: Result<(), String>,
        /// The instance after a MySQL start, which may have initialized it.
        updated: Option<Box<crate::databases::instance::Instance>>,
    },
    /// Remove instance stopped the instance and deleted its files.
    InstanceRemoved {
        name: String,
        /// The folders that could not be deleted.
        result: Result<(), String>,
    },
    AdminDone(databases::AdminOutcome),
    DatabasesRead {
        instance: String,
        result: Result<Vec<crate::runtime::mysql::DatabaseSize>, String>,
    },
    /// A Meilisearch Restore ended.
    RestoreDone(meilisearch::RestoreOutcome),
    /// A worker read a Meilisearch instance's indexes.
    IndexesRead {
        instance: String,
        result: Result<Vec<crate::api::IndexInfo>, String>,
    },
    /// A worker checked a Meilisearch instance's default search key for the Copy key menu.
    SearchKeyRead {
        instance: String,
        state: crate::api::SearchKeyState,
    },
    /// A worker read a Meilisearch instance's default search key for Copy key › Search key:
    /// the key, `None` when Meilisearch has none, or why it could not be read. The key goes
    /// to the clipboard only and is never logged.
    SearchKeyForClipboard {
        instance: String,
        result: Result<Option<String>, String>,
    },
    Notice {
        level: NoticeLevel,
        text: String,
    },
    /// A notice whose toast has a button, such as Show in folder after a backup.
    NoticeWithAction {
        level: NoticeLevel,
        text: String,
        action: NoticeAction,
    },
    /// A worker read an instance's backup folder.
    BackupsRead {
        instance: String,
        backups: Vec<crate::api::BackupInfo>,
    },
    /// An import mapped collations (\"from → to\").
    ImportChanges {
        id: u64,
        changes: Vec<String>,
    },
    /// A backup file was written; the instance's backup list is read again.
    BackupMade {
        instance: String,
    },
    ProxyDone {
        result: Result<(), String>,
    },
    ProxyReloaded {
        result: Result<(), String>,
        /// A reload after a project change: only a failure is shown.
        quiet: bool,
    },
    /// A project's `public/hot` address was checked.
    HotChecked {
        name: ProjectId,
        /// The address did not answer (or the file holds none).
        stale: bool,
    },
    /// Mailpit's message count was read.
    MailpitCount {
        count: Option<u64>,
    },
    /// The Xdebug download for a project's switch ended.
    XdebugDownloaded {
        id: u64,
        result: Result<(), TaskState>,
    },
    /// A PECL install ended: the message to show, or how it failed.
    PeclInstalled {
        id: u64,
        result: Result<String, TaskState>,
    },
    /// The update's download is complete; its size and SHA-256 are checked now.
    UpdateChecking {
        /// The download's task.
        id: u64,
    },
    /// The update's download was checked and its files taken out, or why not.
    UpdatePrepared {
        /// The download's task.
        id: u64,
        result: Result<PathBuf, crate::update::install::PrepareError>,
    },
    /// The update check ended: a newer release, none, or why it failed.
    UpdateChecked {
        /// The check's task; `None` for the automatic daily check.
        id: Option<u64>,
        result:
            Result<Option<crate::update::check::AvailableUpdate>, crate::update::check::CheckError>,
    },
    /// A watched file changed in a project folder.
    FolderChanged {
        folder: PathBuf,
    },
    /// An entry of a watched folder was made, deleted or renamed: a parked folder may have
    /// a new or a gone subfolder, or a folder that waits for files got some (roadmap 39).
    FolderEntriesChanged {
        folder: PathBuf,
    },
    /// A project's Nginx was told to reload its config after its URL rewriting changed
    /// (roadmap 37.7).
    /// The code folder of a project deleted in a parked folder was moved to the Recycle Bin
    /// or deleted, or that failed (roadmap 39.6).
    CodeFolderRemoved {
        name: ProjectId,
        removal: delete::Removal,
    },
    ProjectNginxReloaded {
        name: ProjectId,
        result: Result<(), String>,
    },
    /// A project creation ended: the saved project, or how its task ended.
    ProjectCreated {
        id: u64,
        result: Result<Box<project::Project>, TaskState>,
        open_terminal: bool,
    },
    MailpitDone {
        result: Result<(), String>,
    },
    AdminerDone {
        result: Result<(), String>,
    },
    /// A look for MongoDB Compass ended: its program, or `None` when it is not installed.
    CompassFound {
        program: Option<PathBuf>,
    },
    /// MongoDB Shell or MongoDB Database Tools were installed by a MongoDB task; the
    /// Components list is read again.
    MongodbClientInstalled,
    /// Open a web address once a worker is ready (Adminer after its proxy route).
    OpenUrl {
        url: String,
    },
    TaskProgress {
        id: u64,
        step: String,
        done: u64,
        total: Option<u64>,
    },
    TaskFinished {
        id: u64,
        state: TaskState,
    },
    /// One source of a running Check for new versions was read.
    CatalogSourceChecked {
        id: u64,
        outcome: crate::catalog::refresh::SourceOutcome,
    },
    CatalogRefreshed {
        id: u64,
        report: crate::catalog::refresh::RefreshReport,
        checked_at: u64,
    },
    ClosingProgress {
        finished: String,
    },
    /// The sizes of component and database folders were counted, by folder.
    FolderSizes {
        sizes: Vec<(PathBuf, u64)>,
    },
    ClosingDone,
    /// A tunnel printed its public address, or failed to.
    ShareAddress {
        project: ProjectId,
        /// Which share of the project it was, so a stopped share's late answer is ignored.
        attempt: u64,
        result: Result<String, String>,
    },
    /// The check of a share's public address ended.
    ShareReach {
        project: ProjectId,
        /// Which share of the project it was, so a stopped share's late answer is ignored.
        attempt: u64,
        result: Result<(), crate::api::ShareProblem>,
    },
    /// The Cloudflare login printed the page the user must open.
    CloudflareLoginUrl {
        url: String,
    },
    /// Connect Cloudflare ended.
    CloudflareConnected {
        /// The Connect task.
        id: u64,
        end: cloudflare::ConnectEnd,
    },
    /// Disconnect ended; `hosts` are the DNS records left in Cloudflare.
    CloudflareDisconnected {
        result: Result<(), String>,
        hosts: Vec<String>,
    },
    /// The DNS record of a named share was added, or why not.
    NamedRouted {
        project: ProjectId,
        /// Which share of the project it was, so a stopped share's late answer is ignored.
        attempt: u64,
        result: Result<(), String>,
    },
    /// The named tunnel's runner started with a new config, or why not.
    NamedRunnerDone {
        generation: u64,
        result: Result<(), String>,
    },
}

/// Starts the engine on its own thread and returns the UI's handle at once. The engine loads
/// on that thread; until its first full snapshot the handle shows a loading snapshot with the
/// stage that runs (design updates W).
///
/// * `paths` - the app folders.
/// * `repaint` - asks the UI to draw again when a new snapshot is out.
///
/// Returns the handle, or the error when the thread could not be started.
pub fn start(paths: Paths, repaint: Repaint) -> std::io::Result<CoreHandle> {
    start_as(paths, repaint, std::env::current_exe().ok())
}

/// Starts the engine as [`start`] does, with the daily automatic update check on (when
/// Settings › General › Updates allows it). Only the app uses it, so tests never ask GitHub
/// by themselves.
///
/// * `paths` - the app folders.
/// * `repaint` - asks the UI to draw again when a new snapshot is out.
///
/// Returns the handle, or the error when the thread could not be started.
pub fn start_with_update_checks(paths: Paths, repaint: Repaint) -> std::io::Result<CoreHandle> {
    start_engine(paths, repaint, std::env::current_exe().ok(), true)
}

/// Starts the engine as [`start`] does, for an app at a given place: `pendevo-cli.exe` is
/// looked for next to it for the PenDevo command on the Terminal PATH. Tests pass a folder of
/// their own.
///
/// * `paths` - the app folders.
/// * `repaint` - asks the UI to draw again when a new snapshot is out.
/// * `app` - the app's exe; `None` when unknown, which keeps the PenDevo command off.
///
/// Returns the handle, or the error when the thread could not be started.
pub fn start_as(
    paths: Paths,
    repaint: Repaint,
    app: Option<PathBuf>,
) -> std::io::Result<CoreHandle> {
    start_engine(paths, repaint, app, false)
}

/// Starts the engine as [`start`] does, with another Recycle Bin, so tests that delete
/// projects in a parked folder never touch the real Recycle Bin (roadmap 39.6).
///
/// * `paths` - the app folders.
/// * `repaint` - asks the UI to draw again when a new snapshot is out.
/// * `recycle_bin` - where Delete moves the code folder of a project in a parked folder.
///
/// Returns the handle, or the error when the thread could not be started.
pub fn start_with_recycle_bin(
    paths: Paths,
    repaint: Repaint,
    recycle_bin: Arc<dyn crate::recycle_bin::RecycleBin>,
) -> std::io::Result<CoreHandle> {
    let run = EngineRun {
        app: std::env::current_exe().ok(),
        update_checks: false,
        recycle_bin: Some(recycle_bin),
        wake_port: None,
        live_hub: None,
    };
    spawn_engine(paths, repaint, run)
}

/// Starts the engine thread for [`start_as`] and [`start_with_update_checks`].
///
/// * `paths` - the app folders.
/// * `repaint` - asks the UI to draw again when a new snapshot is out.
/// * `app` - the app's exe; `None` when unknown.
/// * `update_checks` - whether the daily automatic update check may run.
///
/// Returns the handle, or the error when the thread could not be started.
fn start_engine(
    paths: Paths,
    repaint: Repaint,
    app: Option<PathBuf>,
    update_checks: bool,
) -> std::io::Result<CoreHandle> {
    let run = EngineRun {
        app,
        update_checks,
        recycle_bin: None,
        wake_port: None,
        live_hub: None,
    };
    spawn_engine(paths, repaint, run)
}

/// Starts the engine thread.
///
/// * `paths` - the app folders.
/// * `repaint` - asks the UI to draw again when a new snapshot is out.
/// * `run` - how the engine runs.
///
/// Returns the handle, or the error when the thread could not be started.
fn spawn_engine(paths: Paths, repaint: Repaint, mut run: EngineRun) -> std::io::Result<CoreHandle> {
    let (sender, receiver) = mpsc::channel();
    watch_power(sender.clone());
    watch_session_end(sender.clone());
    let slot = Arc::new(RwLock::new(Arc::new(Snapshot {
        loading: Some(StartProgress::default()),
        ..Snapshot::default()
    })));
    let gate = Arc::new(LoadGate::loading());
    let handle = CoreHandle::with_gate(sender, Arc::clone(&slot), Arc::clone(&gate));
    // The start page's requests come through the Web proxy to this listener (roadmap 40.3).
    let key_paths = paths.clone();
    let key: crate::wake::KeySource = Box::new(move || {
        let folders = crate::services::proxy::ProxyFolders::of(&key_paths);
        crate::services::proxy::backend_key(&folders).ok()
    });
    // The live reload streams of the open pages read this hub (roadmap 43.2).
    let live_hub = Arc::new(crate::live::LiveHub::new());
    run.live_hub = Some(Arc::clone(&live_hub));
    let wake = match crate::wake::WakeListener::start(handle.clone(), key, live_hub) {
        Ok(listener) => Some(listener),
        Err(error) => {
            tracing::warn!("cannot start the listener of the start page: {error}");
            None
        }
    };
    run.wake_port = wake.as_ref().map(crate::wake::WakeListener::port);
    let engine_slot = Arc::clone(&slot);
    let engine_gate = Arc::clone(&gate);
    std::thread::Builder::new()
        .name("pendevo-engine".to_owned())
        .spawn(move || {
            load_and_run(paths, run, engine_slot, repaint, &engine_gate, &receiver);
            drop(wake);
            engine_gate.end();
        })?;
    Ok(handle)
}

/// Returns the Recycle Bin an engine starts with: Windows'. The core's own unit tests get one
/// that refuses every folder, so none of them can move a folder to the real Recycle Bin by
/// mistake; the tests of Delete set a fake one (roadmap 39.6).
fn default_recycle_bin() -> Arc<dyn crate::recycle_bin::RecycleBin> {
    #[cfg(test)]
    {
        Arc::new(RefusingRecycleBin)
    }
    #[cfg(not(test))]
    {
        Arc::new(crate::recycle_bin::WindowsRecycleBin)
    }
}

/// The Recycle Bin of the core's unit tests: it refuses every folder and deletes nothing.
#[cfg(test)]
struct RefusingRecycleBin;

#[cfg(test)]
impl crate::recycle_bin::RecycleBin for RefusingRecycleBin {
    fn recycle(&self, _folder: &Path) -> crate::recycle_bin::Recycled {
        crate::recycle_bin::Recycled::Refused(
            "unit tests never use the real Recycle Bin".to_owned(),
        )
    }

    fn delete_permanently(&self, _folder: &Path) -> Result<(), String> {
        Err("unit tests never delete a code folder for good".to_owned())
    }
}

/// How the engine thread runs, as [`start_engine`] was asked.
struct EngineRun {
    /// The app's exe, for the PenDevo command; `None` when unknown.
    app: Option<PathBuf>,
    /// Whether the daily automatic update check may run.
    update_checks: bool,
    /// Another Recycle Bin than Windows' (tests, roadmap 39.6).
    recycle_bin: Option<Arc<dyn crate::recycle_bin::RecycleBin>>,
    /// The live reload hub the wake listener reads, set by [`spawn_engine`]; `None` keeps the
    /// engine's own.
    live_hub: Option<Arc<crate::live::LiveHub>>,
    /// The wake listener's port, set by [`spawn_engine`].
    wake_port: Option<crate::ports::Port>,
}

/// The engine thread: loads, then runs until the window is gone. When the window closed
/// during the load, nothing is started (design updates W).
///
/// * `paths` - the app folders.
/// * `run` - the app's exe and whether the daily update check may run.
/// * `slot` - where snapshots are published.
/// * `repaint` - asks the UI to draw again.
/// * `gate` - tells whether the window closed during the load.
/// * `commands` - the UI's commands.
fn load_and_run(
    paths: Paths,
    run: EngineRun,
    slot: Arc<RwLock<Arc<Snapshot>>>,
    repaint: Repaint,
    gate: &Arc<LoadGate>,
    commands: &Receiver<Command>,
) {
    let started = Instant::now();
    let mut reporter =
        StartReporter::new(Arc::clone(&slot), Arc::clone(&repaint), Arc::clone(gate));
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Core::load_reporting(
            paths,
            Arc::clone(&slot),
            Arc::clone(&repaint),
            &mut reporter,
        )
    }));
    let (mut core, mut times) = match loaded {
        Ok(loaded) => loaded,
        Err(panic) => {
            // The panic itself is in the log already (applog's panic hook).
            let reason = if let Some(text) = panic.downcast_ref::<&str>() {
                (*text).to_owned()
            } else if let Some(text) = panic.downcast_ref::<String>() {
                text.clone()
            } else {
                "an unexpected error".to_owned()
            };
            let mut progress = reporter.progress().clone();
            progress.failed = Some(format!("PenDevo could not load: {reason}"));
            start_times::publish_loading(&slot, &repaint, progress);
            return;
        }
    };
    if run.update_checks {
        core.update_app = run.app.clone();
    }
    core.path.app = run.app;
    core.update_auto = run.update_checks;
    if let Some(bin) = run.recycle_bin {
        core.recycle_bin = bin;
    }
    core.wake_port = run.wake_port;
    if let Some(hub) = run.live_hub {
        core.live.hub = hub;
    }
    if !gate.finish_load() {
        tracing::info!(
            "{}; the window closed during the start, so nothing was started",
            times.line(started.elapsed())
        );
        return;
    }
    if run.update_checks {
        // Loaded: an update to this version is done (the old version's watch sees it), and a
        // rollback's notice is in the first snapshot.
        core.take_over_after_update();
    }
    let mark = Instant::now();
    reporter.stage(Stage::Snapshot);
    core.publish();
    times.add(Stage::Snapshot, mark.elapsed());
    tracing::info!("{}", times.line(started.elapsed()));
    core.run(commands);
}

/// Turns Windows' sleep and resume notifications into commands for the engine. Without them
/// PenDevo still works; only timeouts may then count the time asleep.
///
/// * `sender` - the engine's command channel.
fn watch_power(sender: mpsc::Sender<Command>) {
    #[cfg(windows)]
    {
        use crate::platform::windows::PowerChange;
        let callback = Box::new(move |change: PowerChange| {
            let command = match change {
                PowerChange::Suspend => Command::PowerSuspend,
                PowerChange::Resume => Command::PowerResume,
            };
            let _ = sender.send(command);
        });
        if let Err(error) = crate::platform::windows::watch_power(callback) {
            tracing::warn!("cannot watch sleep and resume: {error}");
        }
    }
    #[cfg(not(windows))]
    drop(sender);
}

/// How long Windows is asked to wait at log off or shutdown while the services stop.
const SESSION_END_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Stops every service when Windows logs off or shuts down (spec: "Handle
/// `WM_QUERYENDSESSION` / session end: stop MySQL gracefully"). Windows waits until the
/// engine reports that everything stopped, or [`SESSION_END_WAIT`] passed.
///
/// * `sender` - the engine's command channel.
fn watch_session_end(sender: mpsc::Sender<Command>) {
    #[cfg(windows)]
    {
        let sender = std::sync::Mutex::new(sender);
        let callback = Box::new(move || {
            let (done, stopped) = mpsc::channel::<()>();
            let sent = match sender.lock() {
                Ok(sender) => sender.send(Command::SessionEnding(done)).is_ok(),
                Err(_) => false,
            };
            if sent {
                let _ = stopped.recv_timeout(SESSION_END_WAIT);
            }
        });
        if let Err(error) = crate::platform::windows::watch_session_end(callback) {
            tracing::warn!("cannot watch for log off and shutdown: {error}");
        }
    }
    #[cfg(not(windows))]
    drop(sender);
}

/// Turns the result of a service start into what the UI reports: a start that ended in a
/// crash is a failure too.
///
/// * `result` - what the start returned.
///
/// Returns the reason when the service is not running.
fn service_result<E: std::fmt::Display>(
    result: Result<crate::process::supervisor::ServiceStatus, E>,
) -> Result<(), String> {
    match result {
        Ok(status) => match status.state {
            crate::process::state::ServiceState::Crashed { reason, .. } => Err(reason.to_string()),
            _ => Ok(()),
        },
        Err(error) => Err(error.to_string()),
    }
}

/// Returns the size of a folder and everything in it, in bytes.
///
/// * `folder` - the folder.
fn folder_size(folder: &Path) -> u64 {
    let mut total = 0;
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            total += folder_size(&entry.path());
        } else if let Ok(metadata) = entry.metadata() {
            total += metadata.len();
        }
    }
    total
}

/// Everything the engine owns. Only the command thread touches it.
struct Core {
    paths: Paths,
    slot: Arc<RwLock<Arc<Snapshot>>>,
    repaint: Repaint,
    clock: Arc<SleepAwareClock>,
    /// When the PC last woke up, milliseconds since 1970, for the lost-connection hint.
    resumed_ms: Option<u64>,
    events: Sender<Event>,
    events_in: Receiver<Event>,
    downloader: Downloader,
    settings: Settings,
    projects: Vec<ProjectEntry>,
    /// Projects being created; their names, domains and ports count as taken.
    creating: Vec<project::Project>,
    instances: Vec<InstanceEntry>,
    proxy: ProxyEntry,
    mailpit: MailpitEntry,
    adminer: AdminerEntry,
    /// Where HeidiSQL is installed, if it is.
    heidisql: Option<PathBuf>,
    /// Where MongoDB Compass is installed, as the last look found it.
    compass: Option<PathBuf>,
    /// A look for MongoDB Compass runs on a worker now.
    compass_scan_running: bool,
    /// The shell Settings → Terminal → Auto uses now, such as "pwsh 7".
    auto_terminal: String,
    catalog: Catalog,
    installed: Vec<crate::api::InstalledComponent>,
    refreshing: bool,
    /// Check for new versions, per source, as the snapshot shows it.
    version_check: crate::api::VersionCheck,
    /// The sources' results before the running check, put back when it is cancelled.
    check_before: Vec<crate::api::SourceCheck>,
    /// How many scans of `bin` have ended.
    scans: u64,
    /// The Visual C++ runtimes found in Windows at the last scan.
    vc_runtimes: Vec<(crate::builds::vcruntime::VcRuntime, crate::builds::Arch)>,
    /// Instances added before their version was installed; started once the install ends.
    waiting_for_install: Vec<String>,
    /// The Nginx install started by Install the Web proxy (0.1); the proxy starts when it is
    /// done.
    proxy_install: Option<u64>,
    tasks: Vec<TaskEntry>,
    /// The last creates that ended, kept after their task leaves the snapshot; see
    /// [`Snapshot::ended_creates`].
    ended_creates: Vec<crate::api::Task>,
    /// The last imports that ended; see [`Snapshot::ended_imports`].
    ended_imports: Vec<crate::api::Task>,
    next_id: u64,
    notices: Vec<Notice>,
    /// The outcomes of the last saves sent with a request id; see [`Snapshot::saves`].
    saves: Vec<crate::api::SaveOutcome>,
    /// What the last commands sent with a request id did; see [`Snapshot::requests`].
    requests: Vec<crate::api::RequestOutcome>,
    tails: HashMap<PathBuf, LogTail>,
    log_watcher: LogWatcher,
    closing: Option<Closing>,
    /// The closing cancelled running tasks and stops the services once they have ended.
    closing_waits_for_tasks: bool,
    /// Windows is ending the session (sign-out or shut-down): everything was stopped and
    /// nothing may start any more.
    session_ended: bool,
    version: u64,
    /// Something changed that the service states do not show; publish on the next tick.
    dirty: bool,
    last_signature: String,
    last_full: Instant,
    /// When dev servers started from a terminal were last looked for.
    last_terminal_scan: Instant,
    /// When the `public/hot` files of running PHP projects were last looked at.
    last_hot_scan: Instant,
    /// Live reload: the hub, each PHP project's run and the watches of their folders.
    live: live_reload::LiveReload,
    /// Watches project folders for package.json.
    folder_watch: folder_watch::FolderWatch,
    /// Where Delete moves the code folder of a project in a parked folder (roadmap 39.6).
    recycle_bin: Arc<dyn crate::recycle_bin::RecycleBin>,
    /// The port of the wake listener the Web proxy sends `/__pendevo/` to (roadmap 40.3);
    /// `None` when it could not start, which leaves the start page out.
    wake_port: Option<crate::ports::Port>,
    /// What the last look at the parked folders found (roadmap 39).
    parked: parked::ParkedState,
    /// The latest text for the clipboard, and the id the next one gets.
    clipboard: Option<crate::api::ClipboardText>,
    clipboard_id: u64,
    /// Which services were running, for crash toasts.
    crash_watch: crashes::CrashWatch,
    /// The service processes last written to `run\processes.json`, sorted.
    recorded: Vec<(crate::leftovers::Owner, u32)>,
    /// Processes left from the last session that wait for Re-attach or Stop.
    leftovers: Vec<crate::leftovers::Record>,
    /// `run\processes.json` must be written again even when no service changed.
    records_stale: bool,
    /// What the last Clean up orphans search found.
    orphans: Option<Vec<crate::api::Leftover>>,
    /// What PenDevo set going when it opened, for the `pendevo` command that opened it.
    opening: Option<crate::api::Opening>,
    /// The DNS server for a custom domain suffix; `None` while the suffix is `.localhost`.
    dns: Option<crate::dns::DnsServer>,
    /// Why the DNS server could not start.
    dns_error: Option<String>,
    /// Where the DNS server listens: 127.0.0.1:53, or a free port in tests.
    dns_address: std::net::SocketAddr,
    /// PenDevo's NRPT rule as last read from the registry.
    dns_rule: crate::nrpt::RuleState,
    /// Set up or Remove is waiting for its elevated command.
    dns_rule_busy: bool,
    /// What the Terminal PATH page shows about PATH.
    path: terminal_path::PathState,
    /// Projects shared on the internet.
    shares: Vec<share::ShareEntry>,
    /// Checks that a share's public address reaches the project; tests pass a fake one.
    share_checker: share::ShareChecker,
    /// The Cloudflare account and the named tunnel's runner.
    cloudflare: cloudflare::CloudflareState,
    /// The PenDevo CA while local HTTPS is set up.
    https_authority: Option<Arc<crate::certs::Authority>>,
    /// Whether Windows trusts it, as last read.
    https_state: crate::certs::TrustState,
    /// Set up, Remove or Renew waits for the Windows dialog.
    https_busy: bool,
    /// The job that waits is Renew.
    https_renewing: bool,
    /// When the project certificates are checked next, Unix seconds (once a day).
    https_next_check: i64,
    /// The instances that run an SQL job of [`Core::run_admin`] now, one entry per job, each
    /// with the job's name when it changes a user ("the deletion of user shop").
    admin_running: Vec<(String, Option<String>)>,
    /// SQL jobs that wait for the job before them on the same instance.
    admin_waiting: std::collections::VecDeque<databases::AdminJob>,
    /// The update check's state, kept in `<data>\\update-check.json`.
    update: crate::update::check::UpdateState,
    /// Why the last Check for updates the user clicked failed; cleared by the next check.
    update_error: Option<String>,
    /// The daily automatic update check is allowed: only the app's engine sets it, so tests
    /// never ask GitHub by themselves.
    update_auto: bool,
    /// The automatic update check runs now.
    update_auto_running: bool,
    /// The automatic update check waits until this time after the start.
    update_auto_after: Instant,
    /// The app's exe when this engine may replace PenDevo's files (Update and restart): only
    /// the app's engine sets it.
    update_app: Option<PathBuf>,
    /// The update that runs, or how it failed.
    update_run: Option<updates::UpdateRun>,
    /// The new files are in place: the window closes and the new version starts.
    update_restart: bool,
    /// What ran before an update or a rollback, started once PenDevo has loaded.
    update_resume: crate::update::restart::ResumeList,
    /// What still waits to start after PenDevo opened or an update (roadmap milestone 40).
    start_queue: start_queue::StartQueue,
    /// The last update did not start and this version is back: the notice to show.
    update_rolled_back: Option<crate::api::RolledBack>,
    /// The OneDrive folders named in the environment, read once at load.
    onedrive_roots: Vec<PathBuf>,
    /// The folder warnings and the projects folder they were made for; made again when the
    /// projects folder changes.
    folder_warnings: Option<(PathBuf, Vec<String>)>,
}

impl Core {
    /// Reads settings, projects, instances and the catalog from `<data>`. Problems become
    /// notices; nothing is started here.
    ///
    /// * `paths` - the app folders.
    /// * `slot` - where snapshots are published.
    /// * `repaint` - asks the UI to draw again.
    ///
    /// Returns the engine and the time each part of the load took.
    #[cfg(test)]
    fn load(
        paths: Paths,
        slot: Arc<RwLock<Arc<Snapshot>>>,
        repaint: Repaint,
    ) -> (Core, StartTimes) {
        Core::load_reporting(paths, slot, repaint, &mut StartReporter::quiet())
    }

    /// Does [`Core::load`] and tells the window which stage runs. When the window closes
    /// during the bin scan, the scan stops and the rest of the scan's work is skipped.
    ///
    /// * `paths` - the app folders.
    /// * `slot` - where snapshots are published.
    /// * `repaint` - asks the UI to draw again.
    /// * `reporter` - tells the window which stage runs.
    ///
    /// Returns the engine and the time each part of the load took.
    fn load_reporting(
        paths: Paths,
        slot: Arc<RwLock<Arc<Snapshot>>>,
        repaint: Repaint,
        reporter: &mut StartReporter,
    ) -> (Core, StartTimes) {
        let mut times = StartTimes::default();
        let mark = Instant::now();
        reporter.stage(Stage::Settings);
        let (events, events_in) = mpsc::channel();
        let mut problems: Vec<String> = Vec::new();
        if let Err(error) = paths.create_folders() {
            problems.push(error.to_string());
        }
        // No task runs yet, so what unfinished tasks left behind (database files, partial
        // downloads) can go.
        let leftovers = crate::runtime::temp_files::clean_task_leftovers(&paths);
        if leftovers > 0 {
            tracing::info!("Deleted {leftovers} temporary file(s) left by unfinished tasks");
        }
        let mut settings_loaded = true;
        let settings = match Settings::load(paths.data()) {
            Ok(settings) => settings,
            Err(error) => {
                problems.push(format!("{error} PenDevo uses the default settings."));
                settings_loaded = false;
                Settings::default()
            }
        };
        times.add(Stage::Settings, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Projects);
        let (mut loaded, broken) = project::load_all(paths.data());
        for file in broken {
            problems.push(format!("{}: {}", file.path.display(), file.message));
        }
        // Next.js projects made before `-H 127.0.0.1` stop listening on the network
        // (security review M3).
        for loaded_project in &mut loaded {
            if crate::templates::upgrade_next_dev_command(loaded_project)
                && let Err(error) = project::save(paths.data(), loaded_project)
            {
                problems.push(error.to_string());
            }
        }
        times.projects = loaded.len();
        reporter.projects(loaded.len());
        times.add(Stage::Projects, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Databases);
        let mut instances_loaded = true;
        let mut instances = match load_instances(paths.data()) {
            Ok(list) => list,
            Err(error) => {
                problems.push(error.to_string());
                instances_loaded = false;
                Vec::new()
            }
        };
        if settings_loaded && instances_loaded {
            move_legacy_database_options(paths.data(), &settings, &mut instances, &mut problems);
        }
        reporter.databases(instances.len());
        times.add(Stage::Databases, mark.elapsed());
        let mark = Instant::now();
        let catalog = match Catalog::load(paths.data()) {
            Ok(catalog) => catalog,
            Err(error) => {
                problems.push(error.to_string());
                Catalog::built_in().unwrap_or_default()
            }
        };
        times.add(Stage::Settings, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Tools);
        let clock = Arc::new(SleepAwareClock::new());
        let limit = u64::from(settings.max_log_size_mb) * 1024 * 1024;
        let folder_watch = folder_watch::FolderWatch::new(events.clone());
        let live =
            live_reload::LiveReload::new(Arc::new(crate::live::LiveHub::new()), events.clone());
        let log_watcher = LogWatcher::start(limit);
        // PenDevo's own log follows the same limit while it runs (roadmap 41.7).
        log_watcher.watch(&paths.app_log(), Rotation::CopyTruncate);
        times.add(Stage::Tools, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Https);
        let (https_authority, https_state, https_problem) = https::load_https(&paths);
        if let Some(problem) = https_problem {
            problems.push(problem);
        }
        times.add(Stage::Https, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Tools);
        let heidisql = crate::databases::tools::find_heidisql();
        let auto_terminal = crate::runtime::terminal::auto_shell().label().to_owned();
        times.add(Stage::Tools, mark.elapsed());
        let update = crate::update::check::UpdateState::load(paths.data(), crate::VERSION);
        let mut core = Core {
            proxy: ProxyEntry::new(),
            mailpit: MailpitEntry::new(),
            adminer: AdminerEntry::new(),
            heidisql,
            compass: None,
            compass_scan_running: false,
            auto_terminal,
            instances: Vec::new(),
            projects: Vec::new(),
            creating: Vec::new(),
            paths,
            slot,
            repaint,
            clock,
            resumed_ms: None,
            events,
            events_in,
            downloader: Downloader::with_proxy(&settings.download_proxy),
            settings,
            catalog,
            installed: Vec::new(),
            refreshing: false,
            version_check: crate::api::VersionCheck::default(),
            check_before: Vec::new(),
            scans: 0,
            vc_runtimes: Vec::new(),
            waiting_for_install: Vec::new(),
            proxy_install: None,
            tasks: Vec::new(),
            ended_creates: Vec::new(),
            ended_imports: Vec::new(),
            next_id: 1,
            notices: Vec::new(),
            saves: Vec::new(),
            requests: Vec::new(),
            tails: HashMap::new(),
            log_watcher,
            closing: None,
            closing_waits_for_tasks: false,
            session_ended: false,
            version: 0,
            dirty: true,
            last_signature: String::new(),
            last_full: Instant::now(),
            last_terminal_scan: Instant::now(),
            last_hot_scan: Instant::now(),
            live,
            folder_watch,
            recycle_bin: default_recycle_bin(),
            wake_port: None,
            parked: parked::ParkedState::default(),
            clipboard: None,
            clipboard_id: 0,
            crash_watch: crashes::CrashWatch::default(),
            recorded: Vec::new(),
            leftovers: Vec::new(),
            records_stale: true,
            orphans: None,
            opening: None,
            dns: None,
            dns_error: None,
            dns_address: crate::dns::LISTEN,
            dns_rule: crate::nrpt::RuleState::Unknown,
            dns_rule_busy: false,
            path: terminal_path::PathState::default(),
            shares: Vec::new(),
            share_checker: share::real_share_checker(),
            cloudflare: cloudflare::CloudflareState::new(),
            https_authority,
            https_state,
            https_busy: false,
            https_renewing: false,
            https_next_check: time::OffsetDateTime::now_utc().unix_timestamp()
                + https::CERT_CHECK_SECONDS,
            admin_running: Vec::new(),
            admin_waiting: std::collections::VecDeque::new(),
            update,
            update_error: None,
            update_auto: false,
            update_auto_running: false,
            update_auto_after: Instant::now() + updates::AUTO_CHECK_DELAY,
            update_app: None,
            update_run: None,
            update_restart: false,
            update_resume: crate::update::restart::ResumeList::default(),
            start_queue: start_queue::StartQueue::default(),
            update_rolled_back: None,
            onedrive_roots: crate::folder_warnings::sync_roots_from_environment(),
            folder_warnings: None,
        };
        for project in loaded {
            core.projects.push(ProjectEntry::new(project));
        }
        core.cloudflare.account = crate::runtime::cloudflare::load_account(&core.paths);
        let mark = Instant::now();
        reporter.stage(Stage::Databases);
        for instance in instances {
            let entry = InstanceEntry::new(instance, &core.paths, core.clock());
            core.instances.push(entry);
        }
        times.add(Stage::Databases, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Projects);
        for index in 0..core.projects.len() {
            core.projects[index].read_folder();
        }
        times.add(Stage::Projects, mark.elapsed());
        // Read before anything publishes: publishing rewrites the record file.
        let mark = Instant::now();
        reporter.stage(Stage::Leftovers);
        core.find_leftovers();
        times.add(Stage::Leftovers, mark.elapsed());
        let mark = Instant::now();
        reporter.stage(Stage::Projects);
        core.sync_folder_watch();
        times.add(Stage::Projects, mark.elapsed());
        core.scan_at_start(&mut times, reporter);
        // After the builds are read, so pins resolve to their versions.
        let mark = Instant::now();
        core.check_all_projects();
        // After the builds are read too: a new project picks from them (roadmap 39).
        core.scan_parked();
        times.add(Stage::Projects, mark.elapsed());
        for problem in problems {
            core.notify(NoticeLevel::Error, problem);
        }
        core.notice_ca_without_limits();
        (core, times)
    }

    /// Returns the clock services use for their timeouts.
    fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock) as Arc<dyn Clock>
    }

    /// The command thread: handles commands and worker reports, and publishes snapshots.
    ///
    /// * `commands` - the UI's commands.
    fn run(mut self, commands: &Receiver<Command>) {
        self.start_after_load(commands);
        loop {
            match commands.recv_timeout(TICK) {
                Ok(command) => {
                    self.handle(command);
                    self.dirty = true;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    // The window is gone without a proper close: stop everything here.
                    self.stop_everything_now();
                    return;
                }
            }
            while let Ok(event) = self.events_in.try_recv() {
                self.on_event(event);
                self.dirty = true;
            }
            self.advance_start_queue();
            self.advance_link_waits();
            self.continue_closing();
            self.continue_update();
            self.forget_old_tasks();
            self.count_mail();
            self.check_for_updates_when_due();
            self.check_shares();
            self.check_project_certs_when_due(time::OffsetDateTime::now_utc());
            self.scan_parked_when_due();
            if self.last_terminal_scan.elapsed() >= TERMINAL_SCAN {
                self.scan_terminals();
                self.last_terminal_scan = Instant::now();
            }
            if self.last_hot_scan.elapsed() >= vite_hot::HOT_SCAN {
                self.scan_hot_files();
                self.last_hot_scan = Instant::now();
            }
            self.sync_live_reload();
            self.publish_if_changed();
        }
    }

    /// Starts what runs once the load is done, then carries out the commands that came during
    /// the load. A session end that came during the load is carried out first, so nothing
    /// starts after it.
    ///
    /// * `commands` - the UI's commands.
    fn start_after_load(&mut self, commands: &Receiver<Command>) {
        let queued: Vec<Command> = commands.try_iter().collect();
        let (ending, others): (Vec<Command>, Vec<Command>) = queued
            .into_iter()
            .partition(|command| matches!(command, Command::SessionEnding(_)));
        for command in ending {
            self.handle(command);
        }
        if !self.session_ended {
            self.rescan_compass();
            self.sync_dns();
            self.remove_old_reg_files();
            self.fix_moved_path_entries();
            self.check_pendevo_command();
            self.refresh_terminal_path();
            // Services left from the last session wait for Re-attach or Stop first.
            if self.leftovers.is_empty() {
                self.start_on_open();
            } else {
                self.opening = Some(crate::api::Opening {
                    leftovers: self.leftovers.len(),
                    ..crate::api::Opening::default()
                });
            }
        }
        if self.opening.is_none() {
            self.opening = Some(crate::api::Opening::default());
        }
        self.dirty = true;
        for command in others {
            self.handle(command);
            self.dirty = true;
        }
    }

    /// Carries out one command from the UI.
    ///
    /// * `command` - what to do.
    fn handle(&mut self, command: Command) {
        // Windows logs off or shuts down: stop everything, even while the window closes.
        if let Command::SessionEnding(done) = command {
            tracing::info!("Windows is ending the session: stopping every service");
            self.session_ended = true;
            self.stop_everything_now();
            let _ = done.send(());
            return;
        }
        // While closing, only Cancel of a task is still taken (closing cancels every task
        // anyway, so it changes nothing).
        if self.closing.is_some() && !matches!(command, Command::CancelTask(_)) {
            return;
        }
        match command {
            Command::Tracked { request, command } => self.handle_tracked(request, *command),
            Command::StartShare { project, request } => self.start_share(&project, request),
            Command::StopShare(project) => self.stop_share(&project),
            Command::CheckShare(project) => self.check_share_again(&project),
            Command::NewShareLink(project) => self.new_share_link(&project),
            Command::ConnectCloudflare => self.connect_cloudflare(),
            Command::DisconnectCloudflare => self.disconnect_cloudflare(),
            Command::SetCloudflareDomain(domain) => self.set_cloudflare_domain(&domain),
            Command::StartProject(name) => {
                // Started by the owner (row, page, tray or CLI): no longer New (roadmap 39).
                self.mark_opened(&name);
                self.start_project(&name);
            }
            Command::StartFromBrowser(name) => self.start_from_browser(&name),
            Command::StopProject(name) => self.stop_project(&name, false),
            Command::RestartProject(name) => self.restart_project(&name),
            Command::HttpAnswered(name) => self.on_http_answered_elsewhere(&name),
            Command::RestartProcess { project, process } => {
                self.restart_process(&project, &process);
            }
            Command::InstallMissingBuilds(name) => self.install_missing_builds(&name),
            Command::StartInstance(name) => self.start_instance_by_user(&name),
            Command::StopInstance(name) => self.stop_instance(&name),
            Command::RestartInstance(name) => self.restart_instance(&name),
            Command::AddInstance {
                engine,
                name,
                version,
                port,
                start_on_open,
            } => self.add_instance(engine, &name, &version, port, start_on_open),
            Command::SetInstanceStartOnOpen { instance, on } => {
                self.set_instance_start_on_open(&instance, on);
            }
            Command::SetProjectStartOnOpen { project, on } => {
                self.set_project_start_on_open(&project, on);
            }
            Command::SetInstanceConfig {
                instance,
                config,
                password,
                build,
            } => self.set_instance_config(&instance, config, password, build),
            Command::OpenInstanceOverride(instance) => self.open_instance_override(&instance),
            Command::RemoveInstance { instance } => self.remove_instance(&instance),
            Command::SetProjectStartWith { project, instances } => {
                self.set_project_start_with(&project, &instances);
            }
            Command::CreateDatabase {
                instance,
                name,
                charset,
                collation,
                user,
            } => self.create_database(&instance, &name, &charset, &collation, user),
            Command::DropDatabase { instance, name } => self.drop_database(&instance, &name),
            Command::BackupDatabase { instance, name } => self.backup_database(&instance, &name),
            Command::ReadBackups(instance) => self.read_backups(&instance),
            Command::DeleteBackup { instance, path } => self.delete_backup(&instance, &path),
            Command::BackupInstance(instance) => self.backup_instance(&instance),
            Command::RestoreInstance {
                instance,
                dump,
                backup_first,
            } => self.restore_instance(&instance, &dump, backup_first),
            Command::RefuseDump(dump) => self.refuse_dump(&dump),
            Command::ReadIndexes(instance) => self.read_indexes(&instance),
            Command::ReadSearchKey(instance) => self.read_search_key(&instance),
            Command::CopyMeilisearchKey { instance, key } => {
                self.copy_meilisearch_key(&instance, key);
            }
            Command::CreateUser {
                instance,
                name,
                password,
                access,
            } => self.create_user(&instance, &name, &password, access),
            Command::ChangeAccess {
                instance,
                user,
                access,
                based_on,
            } => self.change_access(&instance, &user, access, based_on.as_ref()),
            Command::ResetPassword {
                instance,
                user,
                password,
            } => self.reset_password(&instance, &user, &password),
            Command::DeleteUser { instance, user } => self.delete_user(&instance, &user),
            Command::SetRootPassword { instance, password } => {
                self.set_root_password(&instance, &password);
            }
            Command::RecoverRoot(instance) => self.recover_root(&instance),
            Command::ImportDatabase {
                instance,
                database,
                source,
                backup_first,
                drop_tables,
                trial_load,
                user,
            } => self.import_database(
                &instance,
                &database,
                source,
                databases::ImportOptions {
                    backup_first,
                    drop_tables,
                    trial_load,
                    user,
                },
            ),
            Command::ReattachLeftovers => self.reattach_leftovers(),
            Command::StopLeftovers => self.stop_leftovers(),
            Command::StopLeftoverProcess(pid) => self.stop_stray(pid),
            Command::FindOrphans => self.find_orphans(),
            Command::SessionEnding(_) => {}
            Command::StopOrphans => self.stop_orphans(),
            Command::StartProxy => self.start_proxy(),
            Command::StopProxy => self.stop_proxy(),
            Command::ReloadProxy => self.reload_proxy(false),
            Command::CreateProject(request) => self.create_project(request),
            Command::DuplicateProject { source, changes } => {
                self.duplicate_project(&source, &changes)
            }
            Command::SaveProject(save) => self.save_project(*save),
            Command::AddWordPressSiteAddress(names) => self.add_wordpress_site_address(&names),
            Command::DeleteProject {
                name,
                permanent,
                done,
            } => self.delete_project(&name, permanent, done),
            Command::ReassignPorts(name) => self.reassign_project_ports(&name),
            Command::ReinstallDependencies(name) => self.reinstall_dependencies(&name),
            Command::UseSuggestion(name) => self.use_suggestion(&name),
            Command::AddWatchScript(name) => self.add_watch_script(&name),
            Command::OpenTerminal(name) => self.open_project_terminal(&name),
            Command::RemoveViteHot(name) => self.remove_vite_hot(&name),
            Command::WriteActivateScripts(name) => self.write_activate(&name),
            Command::BringWindowToFront { project, process } => {
                self.bring_window_to_front(&project, &process);
            }
            Command::StopTerminalProcess { project, pid } => {
                self.stop_terminal_process(&project, pid);
            }
            Command::StartMailpit => self.start_mailpit(),
            Command::StopMailpit => self.stop_mailpit(),
            Command::RestartMailpit => self.restart_mailpit(),
            Command::SetSharedStartOnOpen { mailpit, on } => {
                let mut settings = self.settings.clone();
                if mailpit {
                    settings.mailpit_start_on_open = on;
                } else {
                    settings.proxy.start_on_open = on;
                }
                self.save_settings(*crate::api::Save::new(settings, None));
            }
            Command::Install {
                kind,
                version,
                arch,
            } => self.install(kind, &version, arch),
            Command::InstallProxy { version, arch } => self.install_proxy(&version, arch),
            Command::CancelTask(id) => self.cancel_task(id),
            Command::RemoveComponent { kind, folder } => self.remove_component(kind, &folder),
            Command::RescanComponents => {
                self.rescan_builds(true);
                self.rescan_compass();
            }
            Command::RemoveXdebug { series } => self.remove_xdebug(&series),
            Command::InstallPeclExtension { php, extension } => {
                self.install_pecl_extension(&php, &extension);
            }
            Command::RemovePeclExtension { php, extension } => {
                self.remove_pecl_extension(&php, &extension);
            }
            Command::RefreshCatalog { kinds } => self.refresh_catalog(&kinds),
            Command::SaveSettings(save) => self.save_settings(*save),
            Command::SetPathSlot { slot, build } => self.set_path_slot(slot, build),
            Command::PutPathFirst => self.put_path_first(),
            Command::SetPendevoCommand(on) => self.set_pendevo_command(on),
            Command::RemoveFromSystemPath(folder) => self.remove_from_system_path(folder),
            #[cfg(windows)]
            Command::AttachCommandPipe(keeper) => self.attach_command_pipe(keeper),
            Command::RetryCommandPipe => self.retry_command_pipe(),
            Command::SetUpDnsRule => self.change_dns_rule(true),
            Command::RemoveDnsRule => self.change_dns_rule(false),
            Command::SetUpHttps => self.set_up_https(),
            Command::RemoveHttps => self.remove_https(),
            Command::RenewHttps => self.renew_https(),
            Command::Open(target) => self.open(target),
            Command::ClearLog(buffer) => lock(&buffer).clear(),
            Command::CheckProject(name) => {
                // Sent when the project page opens: a parked project is no longer New.
                self.mark_opened(&name);
                self.on_check_project(&name);
            }
            Command::CheckProjectNow { project, done } => {
                self.on_check_project(&project);
                // The loop publishes after every command: the next snapshot holds the check.
                let _ = done.send(self.version + 1);
            }
            Command::WindowFocused => {
                for index in 0..self.projects.len() {
                    self.reread_folder(index);
                }
                self.check_all_projects();
                self.rescan_heidisql();
                self.rescan_compass();
                self.refresh_dns_rule();
                self.refresh_terminal_path();
                self.refresh_https();
                self.rescan_shell();
                self.scan_terminals();
                // Looks at the parked folders and watches them (roadmap 39).
                self.scan_parked();
                self.read_all_indexes();
            }
            Command::PowerSuspend => {
                tracing::info!("the PC is going to sleep");
                self.clock.suspend();
            }
            Command::PowerResume => {
                tracing::info!("the PC woke up");
                self.resumed_ms = Some(now_ms());
                let clock = Arc::clone(&self.clock);
                std::thread::spawn(move || {
                    std::thread::sleep(RESUME_GRACE);
                    clock.resume();
                });
            }
            Command::OpenAdminer(instance) => self.open_adminer(&instance),
            Command::OpenHeidiSql(instance) => self.open_heidisql(&instance),
            Command::OpenCompass { instance, database } => {
                self.open_compass(&instance, database.as_deref());
            }
            Command::StopAllForExit => self.stop_all_for_exit(),
            Command::CheckForUpdates => self.check_for_updates(),
            Command::SkipUpdate(version) => self.skip_update(&version),
            Command::HideOldBuildNotice => self.hide_old_build_notice(),
            Command::InstallUpdate(version) => self.install_update(&version),
            Command::DismissUpdateFailure => self.dismiss_update_failure(),
            Command::SetXdebug { project, on } => self.set_xdebug(&project, on),
            Command::CancelXdebug { project } => self.cancel_xdebug_for(&project),
            Command::CopyDiagnostics { scaling_percent } => self.copy_diagnostics(scaling_percent),
            Command::CopyNotice {
                text,
                when,
                action,
                scaling_percent,
            } => self.copy_notice(&text, &when, action.as_ref(), scaling_percent),
        }
    }

    /// Applies a worker's report.
    ///
    /// * `event` - the report.
    fn on_event(&mut self, event: Event) {
        match event {
            Event::DnsRuleDone { set_up, result } => self.on_dns_rule_done(set_up, result),
            Event::SystemPathDone { folder, result } => self.on_system_path_done(&folder, result),
            Event::HttpsDone { job, result } => self.on_https_done(job, result),
            Event::ProjectProgress { name, step } => self.on_project_progress(&name, step),
            Event::ProjectStarted { name, result } => self.on_project_started(&name, result),
            Event::ProjectStopped { name, then_start } => {
                self.on_project_stopped(&name, then_start);
            }
            Event::ProjectPartsRestarted { name, result } => {
                self.on_project_parts_restarted(&name, result);
            }
            Event::HttpChecked {
                name,
                generation,
                answered,
            } => self.on_http_checked(&name, generation, answered),
            Event::InstanceInitialized { name } => self.on_instance_initialized(&name),
            Event::InstanceDone {
                name,
                result,
                updated,
            } => self.on_instance_done(&name, result, updated),
            Event::InstanceRemoved { name, result } => self.on_instance_removed(&name, result),
            Event::AdminDone(outcome) => self.on_admin_done(outcome),
            Event::FolderSizes { sizes } => self.on_folder_sizes(&sizes),
            Event::DatabasesRead { instance, result } => {
                self.on_databases_read(&instance, result);
                self.check_projects_after_databases_read();
            }
            Event::IndexesRead { instance, result } => self.on_indexes_read(&instance, result),
            Event::SearchKeyRead { instance, state } => self.on_search_key_read(&instance, state),
            Event::SearchKeyForClipboard { instance, result } => {
                self.on_search_key_for_clipboard(&instance, result);
            }
            Event::RestoreDone(outcome) => self.on_restore_done(outcome),
            Event::Notice { level, text } => self.notify(level, text),
            Event::LiveBatch(name) => self.on_live_batch(&name),
            Event::NoticeWithAction {
                level,
                text,
                action,
            } => self.notify_with_action(level, text, Some(action)),
            Event::BackupsRead { instance, backups } => self.on_backups_read(&instance, backups),
            Event::ImportChanges { id, changes } => self.on_import_changes(id, changes),
            Event::BackupMade { instance } => self.refresh_backups(&instance),
            Event::ProxyDone { result } => self.on_proxy_done(result),
            Event::ProxyReloaded { result, quiet } => self.on_proxy_reloaded(result, quiet),
            Event::FolderChanged { folder } => self.on_folder_changed(&folder),
            Event::FolderEntriesChanged { folder } => self.on_folder_entries_changed(&folder),
            Event::ProjectNginxReloaded { name, result } => self.on_nginx_reloaded(&name, result),
            Event::CodeFolderRemoved { name, removal } => {
                self.on_code_folder_removed(&name, removal);
            }
            Event::UpdateChecked { id, result } => self.on_update_checked(id, result),
            Event::UpdateChecking { id } => self.on_update_checking(id),
            Event::UpdatePrepared { id, result } => self.on_update_prepared(id, result),
            Event::MailpitCount { count } => self.on_mailpit_count(count),
            Event::HotChecked { name, stale } => self.on_hot_checked(&name, stale),
            Event::XdebugDownloaded { id, result } => self.on_xdebug_downloaded(id, result),
            Event::PeclInstalled { id, result } => self.on_pecl_installed(id, result),
            Event::ProjectCreated {
                id,
                result,
                open_terminal,
            } => self.on_project_created(id, result, open_terminal),
            Event::MailpitDone { result } => self.on_mailpit_done(result),
            Event::ShareAddress {
                project,
                attempt,
                result,
            } => self.on_share_address(&project, attempt, result),
            Event::ShareReach {
                project,
                attempt,
                result,
            } => self.on_share_reach(&project, attempt, result),
            Event::CloudflareLoginUrl { url } => self.on_cloudflare_login_url(url),
            Event::CloudflareConnected { id, end } => self.on_cloudflare_connected(id, end),
            Event::CloudflareDisconnected { result, hosts } => {
                self.on_cloudflare_disconnected(result, &hosts)
            }
            Event::NamedRouted {
                project,
                attempt,
                result,
            } => self.on_named_routed(&project, attempt, result),
            Event::NamedRunnerDone { generation, result } => {
                self.on_named_runner_done(generation, result)
            }
            Event::AdminerDone { result } => self.on_adminer_done(result),
            Event::OpenUrl { url } => self.open(crate::api::OpenTarget::Url(url)),
            Event::CompassFound { program } => self.on_compass_found(program),
            Event::MongodbClientInstalled => self.rescan_installed(),
            Event::TaskProgress {
                id,
                step,
                done,
                total,
            } => self.on_task_progress(id, step, done, total),
            Event::TaskFinished { id, state } => self.on_task_finished(id, state),
            Event::CatalogSourceChecked { id, outcome } => {
                self.on_catalog_source_checked(id, &outcome);
            }
            Event::CatalogRefreshed {
                id,
                report,
                checked_at,
            } => self.on_catalog_refreshed(id, report, checked_at),
            Event::ClosingProgress { finished } => {
                if let Some(closing) = &mut self.closing {
                    closing.waiting_for.retain(|name| name != &finished);
                }
            }
            Event::ClosingDone => {
                if let Some(closing) = &mut self.closing {
                    closing.waiting_for.clear();
                    closing.done = true;
                }
            }
        }
    }

    /// Adds a toast message.
    ///
    /// * `level` - how it is shown.
    /// * `text` - the message.
    fn notify(&mut self, level: NoticeLevel, text: String) {
        if level == NoticeLevel::Error
            && let Some((explained, action)) = self.explain_busy_port(&text)
        {
            self.notify_with_action(level, explained, action);
            return;
        }
        self.notify_with_action(level, text, None);
    }

    /// Adds a toast message with View log and Restart buttons.
    ///
    /// * `level` - how it is shown.
    /// * `text` - the message.
    /// * `action` - the service the buttons act on; `None` shows no buttons.
    fn notify_with_action(
        &mut self,
        level: NoticeLevel,
        text: String,
        action: Option<NoticeAction>,
    ) {
        match level {
            NoticeLevel::Error => tracing::error!("{text}"),
            NoticeLevel::Warning => tracing::warn!("{text}"),
            NoticeLevel::Info | NoticeLevel::Success => tracing::info!("{text}"),
        }
        let id = self.next_id;
        self.next_id += 1;
        self.notices.push(Notice {
            id,
            level,
            text,
            at_ms: now_ms(),
            action,
        });
        if self.notices.len() > MAX_NOTICES {
            let extra = self.notices.len() - MAX_NOTICES;
            self.notices.drain(0..extra);
        }
        self.dirty = true;
    }

    /// Carries out a command sent with a request id and keeps what it did: the tasks it
    /// started, or, when it started none, the warning, error and info notices it gave
    /// (roadmap 42.5).
    ///
    /// * `request` - the command's request id.
    /// * `command` - the command.
    fn handle_tracked(&mut self, request: u64, command: Command) {
        // Tasks and notices take their ids from the same counter, so both are newer than this.
        let mark = self.next_id;
        self.handle(command);
        let tasks: Vec<u64> = self
            .tasks
            .iter()
            .map(|entry| entry.task.id)
            .filter(|id| *id >= mark)
            .collect();
        let refused = if tasks.is_empty() {
            let said: Vec<&str> = self
                .notices
                .iter()
                .filter(|notice| notice.id >= mark && notice.level != NoticeLevel::Success)
                .map(|notice| notice.text.as_str())
                .collect();
            (!said.is_empty()).then(|| said.join(" "))
        } else {
            None
        };
        self.requests.push(crate::api::RequestOutcome {
            request,
            tasks,
            refused,
        });
        if self.requests.len() > MAX_SAVES {
            let extra = self.requests.len() - MAX_SAVES;
            self.requests.drain(0..extra);
        }
        self.dirty = true;
    }

    /// Keeps the outcome of a save sent with a request id, for [`Snapshot::saves`].
    ///
    /// * `request` - the save's request id.
    /// * `saved` - whether it was saved.
    /// * `message` - the success text, or why nothing was saved.
    fn record_save(&mut self, request: u64, saved: bool, message: String) {
        self.saves.push(crate::api::SaveOutcome {
            request,
            saved,
            message,
        });
        if self.saves.len() > MAX_SAVES {
            let extra = self.saves.len() - MAX_SAVES;
            self.saves.drain(0..extra);
        }
        self.dirty = true;
    }

    /// Refuses a save: says why in a notice and keeps the outcome under its request id.
    ///
    /// * `request` - the save's request id.
    /// * `level` - how the notice is shown.
    /// * `message` - why nothing was saved.
    fn refuse_save(&mut self, request: u64, level: NoticeLevel, message: String) {
        self.notify(level, message.clone());
        self.record_save(request, false, message);
    }

    /// Saves new settings and applies what changes at once (the log size limit, the HTTP
    /// proxy for downloads, the Web proxy's ports). A save based on settings that have changed
    /// since is refused, and so is a port the running Web proxy cannot take.
    ///
    /// * `save` - the new settings, the copy they were based on and the request id.
    fn save_settings(&mut self, save: crate::api::Save<Settings>) {
        let request = save.request;
        if let Some(based_on) = &save.based_on
            && !crate::settings::same_base(&self.settings, based_on)
        {
            self.refuse_save(
                request,
                NoticeLevel::Error,
                "The settings changed elsewhere (another page, the tray or the pendevo command) \
                 while this change was made, so it was not saved. Look at the new values, then \
                 save again."
                    .to_owned(),
            );
            return;
        }
        let mut settings = save.value;
        match crate::domains::check_suffix(
            &settings.proxy.domain_suffix,
            &self.settings.proxy.domain_suffix,
        ) {
            Ok(suffix) => settings.proxy.domain_suffix = suffix,
            Err(message) => {
                self.refuse_save(request, NoticeLevel::Error, message);
                return;
            }
        }
        if let Some(problem) = self.proxy_port_problem(&settings.proxy) {
            self.refuse_save(request, NoticeLevel::Error, problem);
            return;
        }
        // The Terminal PATH page owns its choices; a Settings save never changes them.
        settings.terminal_path = self.settings.terminal_path.clone();
        settings.pendevo_command = self.settings.pendevo_command;
        if let Err(error) = settings.save(self.paths.data()) {
            self.refuse_save(request, NoticeLevel::Error, error.to_string());
            return;
        }
        self.record_save(request, true, "Settings saved.".to_owned());
        self.log_watcher
            .set_limit(u64::from(settings.max_log_size_mb) * 1024 * 1024);
        let old_suffix = self.settings.proxy.domain_suffix.clone();
        let new_suffix = settings.proxy.domain_suffix.clone();
        let http_port_changed = self.settings.proxy.port != settings.proxy.port;
        let https_port_changed = self.settings.proxy.https_port != settings.proxy.https_port;
        let parked_before = self.parked_folders();
        if self.settings.download_proxy != settings.download_proxy {
            self.downloader = Downloader::with_proxy(&settings.download_proxy);
        }
        self.settings = settings;
        if http_port_changed {
            self.move_proxy_to_saved_port();
        }
        if https_port_changed && self.https_authority.is_some() {
            self.reload_proxy(true);
        }
        if http_port_changed || https_port_changed {
            self.renew_http_waits();
        }
        if old_suffix != new_suffix {
            self.move_domains(&old_suffix, &new_suffix);
            self.sync_dns();
        }
        if parked_before != self.parked_folders() {
            self.scan_parked();
        }
    }

    /// Returns a log file for the snapshot, following the file from now on.
    ///
    /// * `path` - the log file.
    /// * `label` - the tab label.
    fn log_file(&mut self, path: &Path, label: &str) -> LogFile {
        let tail = self
            .tails
            .entry(path.to_path_buf())
            .or_insert_with(|| LogTail::start(path, label, StartAt::RecentLines));
        let buffer = tail.buffer();
        let size = std::fs::metadata(path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        let mut rotated = Vec::new();
        for number in 1..=KEEP_OLD_FILES {
            let old = rotated_path(path, number);
            if old.is_file() {
                rotated.push(old);
            }
        }
        LogFile {
            label: label.to_owned(),
            path: path.to_path_buf(),
            size,
            rotated,
            buffer,
        }
    }

    /// Starts what Settings and each project or instance ask to start when PenDevo opens, and
    /// what ran before an update, in the start order of roadmap milestone 40.
    fn start_on_open(&mut self) {
        let mut instances = Vec::new();
        for entry in &self.instances {
            // A re-attached instance runs already.
            if entry.instance.start_on_open && !entry.is_up() {
                instances.push(entry.instance.name.clone());
            }
        }
        let was_running: Vec<String> = if self.settings.restart_running_projects {
            read_json(&self.paths.run().join(RUNNING_FILE))
                .ok()
                .flatten()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut projects = Vec::new();
        let mut opening = crate::api::Opening {
            instances: instances.clone(),
            ..crate::api::Opening::default()
        };
        for entry in &self.projects {
            let name = entry.project.name.as_str().to_owned();
            let set_to_start = entry.project.behaviour.start_on_open;
            let wanted = set_to_start || was_running.contains(&name);
            if wanted && !entry.is_up() {
                projects.push(entry.project.name.clone());
                if set_to_start {
                    opening.projects.push(name);
                } else {
                    opening.were_running.push(name);
                }
            }
        }
        let proxy = self.settings.proxy.start_on_open;
        let mailpit = self.settings.mailpit_start_on_open;
        // As queue_starts decides: installed and not running yet.
        if proxy && self.proxy_nginx().is_some() && !self.proxy.is_up() {
            opening
                .services
                .push(crate::command_pipe::answers::PROXY.to_owned());
        }
        if mailpit && self.mailpit_version().is_some() && !self.mailpit.is_up() {
            opening
                .services
                .push(crate::command_pipe::answers::MAILPIT.to_owned());
        }
        self.opening = Some(opening);
        self.queue_starts(proxy, mailpit, instances, projects);
        let resume = std::mem::take(&mut self.update_resume);
        self.start_resumed(&resume);
    }

    /// Writes which projects run now, for "Restart projects that were running".
    fn save_running(&mut self) {
        let mut running = Vec::new();
        for entry in &self.projects {
            // A project that waits for its turn to start counts as running.
            if entry.is_up() || self.start_queue.has_project(&entry.project.name) {
                running.push(entry.project.name.as_str().to_owned());
            }
        }
        if let Err(error) = write_json(&self.paths.run().join(RUNNING_FILE), &running) {
            self.notify(NoticeLevel::Warning, error.to_string());
        }
    }

    /// Publishes a snapshot when something changed, or when the last one is getting old.
    fn publish_if_changed(&mut self) {
        let signature = self.signature();
        let changed = signature != self.last_signature;
        if self.dirty || changed || self.last_full.elapsed() >= FULL_REFRESH {
            self.last_signature = signature;
            self.publish();
        }
    }

    /// A short text that changes whenever a service changes state.
    fn signature(&self) -> String {
        let mut text = String::new();
        for entry in &self.projects {
            text.push_str(&entry.signature());
        }
        for entry in &self.instances {
            text.push_str(&entry.signature());
        }
        text.push_str(&self.proxy.signature());
        text.push_str(&self.mailpit.signature());
        text.push_str(&self.live.signature());
        text
    }

    /// Returns the folder warnings for the data folder and a projects folder, made again only
    /// when the projects folder changed since the last call.
    ///
    /// * `projects_folder` - where new projects are created now.
    fn folder_warnings_for(&mut self, projects_folder: &Path) -> Vec<String> {
        if let Some((folder, warnings)) = &self.folder_warnings
            && folder == projects_folder
        {
            return warnings.clone();
        }
        let warnings = crate::folder_warnings::folder_warnings(
            self.paths.data(),
            projects_folder,
            &self.onedrive_roots,
        );
        self.folder_warnings = Some((projects_folder.to_path_buf(), warnings.clone()));
        warnings
    }

    /// Builds a snapshot from the current state, swaps it in and asks the UI to draw.
    fn publish(&mut self) {
        self.version += 1;
        let mut projects = Vec::new();
        for index in 0..self.projects.len() {
            projects.push(self.project_view(index));
        }
        let mut instances = Vec::new();
        for index in 0..self.instances.len() {
            instances.push(self.instance_view(index));
        }
        let proxy = self.proxy_view();
        let mailpit = self.mailpit_view();
        self.notice_crashes(&projects, &instances, &proxy, &mailpit);
        self.record_processes(&projects, &instances, &proxy, &mailpit);
        let components = self.components_view();
        let mut tasks = Vec::new();
        for entry in &self.tasks {
            tasks.push(entry.task.clone());
        }
        let projects_folder = self.projects_folder();
        let warnings = self.folder_warnings_for(&projects_folder);
        let snapshot = Snapshot {
            version: self.version,
            folders: Folders {
                root: self.paths.root().to_path_buf(),
                data: self.paths.data().to_path_buf(),
                projects: projects_folder,
                is_fallback: self.paths.is_fallback(),
                warnings,
            },
            settings: self.settings.clone(),
            projects,
            parked: self.parked_view(),
            instances,
            proxy,
            mailpit,
            dns: crate::api::DnsView {
                running: self.dns.is_some(),
                error: self.dns_error.clone(),
                rule: self.dns_rule.clone(),
                rule_busy: self.dns_rule_busy,
            },
            https: self.https_view(),
            cloudflare: self.cloudflare_view(),
            components,
            tasks,
            ended_creates: self.ended_creates.clone(),
            ended_imports: self.ended_imports.clone(),
            saves: self.saves.clone(),
            requests: self.requests.clone(),
            notices: self.notices.clone(),
            footer: self.notices.last().cloned(),
            auto_terminal: self.auto_terminal.clone(),
            heidisql: self.heidisql.clone(),
            compass: self.compass.clone(),
            closing: self.closing_view(),
            clipboard: self.clipboard.clone(),
            leftovers: self.leftover_views(),
            orphans: self.orphans.clone(),
            opening: self.opening.clone(),
            terminal_path: self.terminal_path_view(),
            update: self.update_view(),
            loading: None,
        };
        match self.slot.write() {
            Ok(mut guard) => *guard = Arc::new(snapshot),
            Err(poisoned) => *poisoned.into_inner() = Arc::new(snapshot),
        }
        self.dirty = false;
        self.last_full = Instant::now();
        (self.repaint)();
    }
}

/// Moves the database options of the old Settings › Database instances card into every MySQL
/// and MariaDB instance, then saves the settings without them (milestone 11). Runs on every
/// load, but finds the old block only once.
///
/// * `data_dir` - `<data>`.
/// * `settings` - the loaded settings, saved again to drop the old block.
/// * `instances` - every instance; changed ones are saved.
/// * `problems` - where errors are added for the user.
fn move_legacy_database_options(
    data_dir: &std::path::Path,
    settings: &Settings,
    instances: &mut [crate::databases::instance::Instance],
    problems: &mut Vec<String>,
) {
    use crate::databases::config::{apply_legacy_options, read_legacy_options};
    let legacy = match read_legacy_options(data_dir) {
        Ok(Some(legacy)) => legacy,
        Ok(None) => return,
        Err(error) => {
            problems.push(error.to_string());
            return;
        }
    };
    if apply_legacy_options(instances, &legacy)
        && let Err(error) = crate::databases::instance::save_instances(data_dir, instances)
    {
        problems.push(error.to_string());
        return;
    }
    if let Err(error) = settings.save(data_dir) {
        problems.push(error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds::registry::REGISTRY_FILE;
    use crate::catalog::ComponentKind;

    #[test]
    fn closing_during_the_load_starts_nothing() {
        let root = std::env::temp_dir().join(format!("pendevo-load-closed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        // Build folders without a manifest: a full scan would run them to recognise them.
        let php = crate::builds::component_folder(&paths.bin(), ComponentKind::Php);
        for version in ["8.4.1", "8.5.0"] {
            std::fs::create_dir_all(php.join(version)).unwrap();
        }
        let bin = paths.bin();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot {
            loading: Some(StartProgress::default()),
            ..Snapshot::default()
        })));
        let repaint: Repaint = Arc::new(|| {});
        let gate = Arc::new(LoadGate::loading());
        let (sender, receiver) = mpsc::channel();
        let handle = CoreHandle::with_gate(sender, Arc::clone(&slot), Arc::clone(&gate));
        assert!(handle.stop_loading(), "nothing runs yet");

        // The command channel stays open: an engine that went on to run would never return.
        let run = EngineRun {
            app: None,
            update_checks: false,
            recycle_bin: None,
            wake_port: None,
            live_hub: None,
        };
        load_and_run(paths, run, Arc::clone(&slot), repaint, &gate, &receiver);

        let snapshot = handle.snapshot();
        assert!(snapshot.loading.is_some(), "no full snapshot was published");
        assert!(snapshot.projects.is_empty() && snapshot.instances.is_empty());
        assert!(!bin.join(REGISTRY_FILE).exists(), "the bin scan stopped");
        assert!(
            !php.join("8.4.1")
                .join(crate::builds::manifest::MANIFEST_FILE)
                .exists()
        );
        drop(handle);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Closing cancels every running task and stops the services only once each task has
    /// reported its end; Cancel of a task is still taken while closing.
    #[test]
    fn closing_cancels_tasks_and_stops_services_after_they_end() {
        use crate::api::{TaskKind, TaskState};
        use std::sync::atomic::Ordering;

        let root =
            std::env::temp_dir().join(format!("pendevo-closing-tasks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let (create, create_cancel) = core.add_task(
            TaskKind::CreateProject {
                name: "shop".to_owned(),
            },
            "Downloading Joomla",
        );
        let (backup, backup_cancel) = core.add_task(
            TaskKind::Backup {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
            },
            "Dumping",
        );

        core.stop_all_for_exit();
        assert!(create_cancel.load(Ordering::SeqCst));
        assert!(backup_cancel.load(Ordering::SeqCst));
        core.handle(Command::CancelTask(backup));
        assert!(core.is_cancel_asked(backup));

        // One task still runs its clean-up: nothing stops yet.
        core.on_task_finished(backup, TaskState::Cancelled);
        core.continue_closing();
        assert!(core.closing_waits_for_tasks);
        std::thread::sleep(Duration::from_millis(100));
        let stopping = core
            .events_in
            .try_iter()
            .any(|event| matches!(event, Event::ClosingDone | Event::ClosingProgress { .. }));
        assert!(!stopping, "the services began to stop");

        // The last task has ended: the services stop and the closing ends.
        core.on_task_finished(create, TaskState::Cancelled);
        core.continue_closing();
        assert!(!core.closing_waits_for_tasks);
        let started = Instant::now();
        let mut done = false;
        while started.elapsed() < Duration::from_secs(5) && !done {
            if let Ok(event) = core.events_in.recv_timeout(Duration::from_millis(100)) {
                done = matches!(event, Event::ClosingDone);
            }
        }
        assert!(done, "the closing never ended");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A worker that ends while PenDevo closes starts nothing (here a MySQL instance that
    /// waited for its install), and the closing waits for a Set up HTTPS whose Windows
    /// dialog is still open.
    #[test]
    fn nothing_starts_while_closing_and_the_closing_waits_for_https() {
        use crate::databases::instance::{Engine, Instance};

        let root =
            std::env::temp_dir().join(format!("pendevo-closing-starts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let instance = Instance {
            pinned_build: None,
            name: "mysql-8.4".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.7".to_owned(),
            port: crate::ports::Port(3306),
            start_on_open: false,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        let entry = InstanceEntry::new(instance, &core.paths, core.clock());
        core.instances.push(entry);
        core.https_busy = true;

        core.stop_all_for_exit();
        assert!(core.closing_waits_for_tasks, "Set up HTTPS has not ended");
        core.start_instance("mysql-8.4");
        assert!(core.instances[0].busy().is_none(), "the instance started");

        core.continue_closing();
        assert!(core.closing_waits_for_tasks);
        core.https_busy = false;
        core.continue_closing();
        assert!(!core.closing_waits_for_tasks);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A session end that Windows sent while the engine still loaded stops everything before
    /// anything that starts when PenDevo opens, and nothing starts after it.
    #[test]
    fn a_session_end_during_the_load_starts_nothing() {
        use crate::databases::instance::{Engine, Instance};

        let root =
            std::env::temp_dir().join(format!("pendevo-session-end-load-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let instance = Instance {
            pinned_build: None,
            name: "mysql-8.4".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.7".to_owned(),
            port: crate::ports::Port(3306),
            start_on_open: true,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        let entry = InstanceEntry::new(instance, &core.paths, core.clock());
        core.instances.push(entry);
        let (sender, receiver) = mpsc::channel();
        let (done, stopped) = mpsc::channel();
        sender.send(Command::SessionEnding(done)).unwrap();

        core.start_after_load(&receiver);
        assert!(
            stopped.try_recv().is_ok(),
            "the stop was reported to Windows"
        );
        // A start would have tried the instance (its build is missing, so it would fail).
        assert!(
            core.instances[0].last_start_error.is_none(),
            "the instance was started"
        );
        assert!(core.instances[0].busy().is_none());

        sender
            .send(Command::StartInstance("mysql-8.4".to_owned()))
            .unwrap();
        core.handle(receiver.try_recv().unwrap());
        assert!(
            core.instances[0].last_start_error.is_none(),
            "a start after the end"
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What PenDevo sets going when it opens is kept for the `pendevo` command that opened it:
    /// the instances and projects set to start, the projects that were running, or the
    /// leftovers that hold everything back (roadmap 42.11).
    #[test]
    fn the_opening_says_what_starts_or_that_leftovers_wait() {
        use crate::databases::instance::{Engine, Instance};

        let root = std::env::temp_dir().join(format!("pendevo-opening-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        write_json(&paths.run().join(RUNNING_FILE), &vec!["blog".to_owned()]).unwrap();
        let load = || {
            let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
            let (mut core, _) = Core::load(paths.clone(), slot, Arc::new(|| {}));
            core.settings.restart_running_projects = true;
            let instance = Instance {
                pinned_build: None,
                name: "mysql-8.4".to_owned(),
                engine: Engine::Mysql,
                version: "8.4.7".to_owned(),
                port: crate::ports::Port(3306),
                start_on_open: true,
                initialized: false,
                admin_password: None,
                root_password: None,
                users: Vec::new(),
                config: Default::default(),
            };
            let entry = InstanceEntry::new(instance, &core.paths, core.clock());
            core.instances.push(entry);
            let mut shop = crate::project::tests::php_project("shop", 18_190, 18_191);
            shop.behaviour.start_on_open = true;
            core.projects.push(ProjectEntry::new(shop));
            let blog = crate::project::tests::php_project("blog", 18_192, 18_193);
            core.projects.push(ProjectEntry::new(blog));
            core
        };

        let mut core = load();
        let (_sender, receiver) = mpsc::channel();
        core.start_after_load(&receiver);
        let opening = core.opening.clone().unwrap();
        assert_eq!(opening.instances, ["mysql-8.4"]);
        assert_eq!(opening.projects, ["shop"]);
        assert_eq!(opening.were_running, ["blog"]);
        assert_eq!(opening.leftovers, 0);
        drop(core);

        let mut core = load();
        core.leftovers.push(crate::leftovers::Record {
            owner: crate::leftovers::Owner::Proxy,
            pid: 4321,
            created: 0,
            program: PathBuf::from("D:\\PenDevo\\data\\bin\\nginx\\nginx.exe"),
        });
        core.start_after_load(&receiver);
        assert_eq!(
            core.opening.clone().unwrap(),
            crate::api::Opening {
                leftovers: 1,
                ..crate::api::Opening::default()
            }
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn closing_after_the_load_stops_services_as_usual() {
        let gate = Arc::new(LoadGate::loading());
        let (sender, _receiver) = mpsc::channel();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let handle = CoreHandle::with_gate(sender, slot, Arc::clone(&gate));
        assert!(gate.finish_load());
        assert!(!handle.stop_loading(), "the engine runs: stop it as usual");
        gate.end();
        assert!(handle.wait_for_engine_end(Duration::from_millis(10)));
    }
}
