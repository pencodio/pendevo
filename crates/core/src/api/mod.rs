//! The contract between the core and the UI (spec: UI rules 2, 3 and 4).
//!
//! The UI sends [`Command`] values over a channel and draws the latest [`Snapshot`]. The
//! snapshot is immutable plain data: the core builds a new one after every change and swaps it
//! in behind a lock, so the UI clones one `Arc` per frame and never sees half an update.
//! Log lines are the one exception: each log source is a shared ring buffer filled by its tail
//! thread, and the UI copies the lines it shows (see [`LogFile`]).

mod commands;
mod components;
mod databases;
mod projects;
mod system;
mod tasks;

pub use self::commands::*;
pub use self::components::*;
pub use self::databases::*;
pub use self::projects::*;
pub use self::system::*;
pub use self::tasks::*;

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Duration;

use crate::logs::tail::LogBuffer;
use crate::settings::Settings;
use crate::sync::lock;

/// A log buffer shared between its tail thread and the UI.
pub type LogHandle = Arc<Mutex<LogBuffer>>;

/// Everything the UI draws.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Goes up by one with every published snapshot.
    pub version: u64,
    pub folders: Folders,
    pub settings: Settings,
    pub projects: Vec<ProjectView>,
    /// The parked folders and the subfolders their last look skipped (roadmap 39).
    pub parked: ParkedView,
    pub instances: Vec<InstanceView>,
    pub proxy: SharedService,
    pub mailpit: SharedService,
    /// PenDevo's DNS server for a custom domain suffix.
    pub dns: DnsView,
    /// Local HTTPS.
    pub https: HttpsView,
    /// The Cloudflare account for named tunnels.
    pub cloudflare: CloudflareView,
    pub components: Components,
    /// Downloads, imports, backups and project creation that are running or just ended.
    pub tasks: Vec<Task>,
    /// The last project creates that ended (newest last), kept after their task has left
    /// `tasks`, so New project still reads how its create ended when it was not drawn for a
    /// while.
    pub ended_creates: Vec<Task>,
    /// The last imports that ended (newest last), kept after their task has left `tasks`, so
    /// Import into a database still reads how its import ended when it was not drawn for a
    /// while.
    pub ended_imports: Vec<Task>,
    /// Messages for toasts, oldest first. The UI shows each id once.
    pub notices: Vec<Notice>,
    /// The outcomes of the last saves sent with a request id ([`Save`]), oldest first, so
    /// the page or the `pendevo` command that sent one learns whether it was saved (roadmap
    /// 42.4).
    pub saves: Vec<SaveOutcome>,
    /// What the engine did with the last commands sent with a request id
    /// ([`Command::Tracked`]), oldest first: the tasks each one started, or why it was
    /// refused, so the `pendevo` command follows only its own task (roadmap 42.5).
    pub requests: Vec<RequestOutcome>,
    /// The latest notable event, shown in the footer line of the Projects screen.
    pub footer: Option<Notice>,
    /// What Settings → Terminal → Auto found, for example "pwsh 7".
    pub auto_terminal: String,
    /// Where HeidiSQL is installed; `None` shows "Install HeidiSQL" instead.
    pub heidisql: Option<PathBuf>,
    /// Where MongoDB Compass is installed (`MongoDBCompass.exe`), looked for when PenDevo
    /// opens, on Rescan and when the window gets focus; `None` shows the Get Compass line
    /// instead of Open in Compass (design updates AI.6).
    pub compass: Option<PathBuf>,
    /// Set while the app is closing and services are being stopped.
    pub closing: Option<Closing>,
    /// Text for the UI to put on the clipboard (Copy diagnostics). The UI copies each id once.
    pub clipboard: Option<ClipboardText>,
    /// Services left running by the last session, waiting for Re-attach or Stop. Empty once
    /// the user chose.
    pub leftovers: Vec<Leftover>,
    /// What the last Clean up orphans search found; `None` before the first search.
    pub orphans: Option<Vec<Leftover>>,
    /// What PenDevo set going when it opened; `None` until the load is done.
    pub opening: Option<Opening>,
    /// The Terminal PATH page: which builds the user's own terminals find.
    pub terminal_path: TerminalPathView,
    /// PenDevo's own updates: what the update check found (roadmap 27).
    pub update: UpdateView,
    /// Set only before the engine's first full snapshot: what it is loading now. The window
    /// then draws the Loading state (design updates W) and every other field is empty.
    pub loading: Option<StartProgress>,
}

impl Snapshot {
    /// Returns the projects that run (or start, or run in a terminal) and start with an
    /// instance: they may be using a database of it that is about to be dropped or replaced.
    /// The app and the `pendevo` command warn about the same ones (roadmap 42.7).
    ///
    /// * `instance` - the instance.
    pub fn running_projects_on(&self, instance: &str) -> Vec<&str> {
        self.projects
            .iter()
            .filter(|view| {
                matches!(
                    view.status,
                    ProjectStatus::Running | ProjectStatus::Starting | ProjectStatus::InTerminal
                ) && view.project.start_with.iter().any(|name| name == instance)
            })
            .map(|view| view.name())
            .collect()
    }

    /// Returns the outcome of a save, once the engine has taken it.
    ///
    /// * `request` - the save's request id.
    pub fn save_outcome(&self, request: u64) -> Option<&SaveOutcome> {
        self.saves.iter().find(|outcome| outcome.request == request)
    }

    /// Returns what the engine did with a command sent with a request id, once it has taken it.
    ///
    /// * `request` - the command's request id.
    pub fn request_outcome(&self, request: u64) -> Option<&RequestOutcome> {
        self.requests
            .iter()
            .find(|outcome| outcome.request == request)
    }

    /// Returns how lists name a database instance: its name, then its build folder in
    /// brackets, for example `mysql-8.4 (mysql-8.4.13-winx64)`. Two instances may share one
    /// build, so the name comes first. Anything that is not an instance, or an instance whose
    /// build is missing, keeps its plain name. The closing view and the tray both use it.
    ///
    /// * `name` - the instance name (or any other item name).
    pub fn instance_label(&self, name: &str) -> String {
        let Some(view) = self
            .instances
            .iter()
            .find(|view| view.instance.name == name)
        else {
            return name.to_owned();
        };
        let kind = view.instance.engine.component();
        match self.components.build(kind, &view.instance.version) {
            Some(build) => format!("{name} ({})", build.folder_name),
            None => name.to_owned(),
        }
    }
}

/// What the engine did with a command sent with a request id ([`Command::Tracked`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestOutcome {
    /// The command's request id.
    pub request: u64,
    /// The ids of the tasks the command started, in the order they were started.
    pub tasks: Vec<u64>,
    /// The warning or error notices the command gave, when it started no task: why it was
    /// refused.
    pub refused: Option<String>,
}

/// How the engine answered a save sent with a request id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveOutcome {
    /// The save's request id.
    pub request: u64,
    /// Whether it was saved.
    pub saved: bool,
    /// What the notice said: the success text, or why nothing was saved.
    pub message: String,
}

/// One part of the engine's start, in the order the parts run (design updates W). The names
/// are the ones the start's log line uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum StartStage {
    /// The data folders, the settings and the catalog.
    #[default]
    Settings,
    /// The project files, their folders and the watch on them.
    Projects,
    /// The database instances.
    Databases,
    /// The HTTPS certificate authority and whether Windows trusts it.
    Https,
    /// HeidiSQL, the default terminal shell and the log watchers.
    Tools,
    /// Services left running by the last session.
    Leftovers,
    /// Unfinished installs removed and the build folders in `bin` read.
    BinScan,
    /// Version pins rewritten to build ids.
    Repin,
    /// The Components list and the Visual C++ runtimes.
    Components,
    /// The PATH slots checked.
    PathSlots,
    /// The first snapshot built.
    Snapshot,
}

impl StartStage {
    /// Every stage, in the order the log line lists them.
    pub const ALL: [StartStage; 11] = [
        StartStage::Settings,
        StartStage::Projects,
        StartStage::Databases,
        StartStage::Https,
        StartStage::Tools,
        StartStage::Leftovers,
        StartStage::BinScan,
        StartStage::Repin,
        StartStage::Components,
        StartStage::PathSlots,
        StartStage::Snapshot,
    ];

    /// Returns the stage's name in the start's log line.
    pub fn name(self) -> &'static str {
        match self {
            StartStage::Settings => "settings",
            StartStage::Projects => "projects",
            StartStage::Databases => "databases",
            StartStage::Https => "https",
            StartStage::Tools => "tools",
            StartStage::Leftovers => "leftovers",
            StartStage::BinScan => "bin scan",
            StartStage::Repin => "repin",
            StartStage::Components => "components",
            StartStage::PathSlots => "path slots",
            StartStage::Snapshot => "snapshot",
        }
    }

    /// Returns the stage's place in [`StartStage::ALL`], from 0.
    pub fn index(self) -> usize {
        StartStage::ALL
            .iter()
            .position(|stage| *stage == self)
            .unwrap_or_default()
    }
}

/// What the engine reports while it loads, before its first full snapshot (design updates W).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartProgress {
    /// The stage that runs now.
    pub stage: StartStage,
    /// The furthest stage reached so far. A few stages run in more than one piece, so
    /// `stage` can go back for a moment; the progress bar follows this one.
    pub furthest: StartStage,
    /// The projects found, once they are read.
    pub projects: Option<usize>,
    /// The database instances found, once they are read.
    pub databases: Option<usize>,
    /// During the bin scan: the build folders done, and all build folders.
    pub folders: Option<(usize, usize)>,
    /// Why the load failed. The engine then stops and no full snapshot follows.
    pub failed: Option<String>,
}

/// Where the engine's start is, shared by the engine thread and the window. Closing the window
/// while the engine loads tells the engine to start nothing (design updates W).
#[derive(Debug, Default)]
pub struct LoadGate {
    state: Mutex<LoadState>,
    changed: Condvar,
}

/// The states of [`LoadGate`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum LoadState {
    /// The engine runs normally (also every handle made without an engine thread).
    #[default]
    Running,
    /// The engine is loading.
    Loading,
    /// The window closed during the load: the engine starts nothing and ends.
    Cancelled,
    /// The engine thread has ended.
    Ended,
}

impl LoadGate {
    /// Returns a gate for an engine that is about to load.
    pub fn loading() -> LoadGate {
        LoadGate {
            state: Mutex::new(LoadState::Loading),
            changed: Condvar::new(),
        }
    }

    /// Returns whether the window closed during the load.
    pub fn is_cancelled(&self) -> bool {
        *lock(&self.state) == LoadState::Cancelled
    }

    /// Called by the engine when its load is done.
    ///
    /// Returns `true` when the engine may go on and start its work, or `false` when the
    /// window closed meanwhile and the engine must start nothing.
    pub fn finish_load(&self) -> bool {
        let mut state = lock(&self.state);
        match *state {
            LoadState::Cancelled | LoadState::Ended => false,
            LoadState::Loading | LoadState::Running => {
                *state = LoadState::Running;
                self.changed.notify_all();
                true
            }
        }
    }

    /// Called by the engine thread as it ends.
    pub fn end(&self) {
        *lock(&self.state) = LoadState::Ended;
        self.changed.notify_all();
    }

    /// Asks a loading engine to start nothing.
    ///
    /// Returns `true` when nothing runs or will run (the engine was loading, or has ended),
    /// `false` when the engine already runs and must be stopped as usual.
    fn cancel(&self) -> bool {
        let mut state = lock(&self.state);
        match *state {
            LoadState::Loading | LoadState::Cancelled => {
                *state = LoadState::Cancelled;
                true
            }
            LoadState::Ended => true,
            LoadState::Running => false,
        }
    }

    /// Waits until the engine thread has ended.
    ///
    /// * `timeout` - the longest wait.
    ///
    /// Returns whether it ended in time.
    fn wait_ended(&self, timeout: Duration) -> bool {
        let state = lock(&self.state);
        let waited = self
            .changed
            .wait_timeout_while(state, timeout, |state| *state != LoadState::Ended);
        match waited {
            Ok((state, _)) => *state == LoadState::Ended,
            Err(poisoned) => *poisoned.into_inner().0 == LoadState::Ended,
        }
    }
}

/// Text the engine prepared for the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardText {
    pub id: u64,
    pub text: String,
}

/// The UI's side of the core: sends commands and reads the latest snapshot.
#[derive(Debug, Clone)]
pub struct CoreHandle {
    sender: Sender<Command>,
    snapshot: Arc<RwLock<Arc<Snapshot>>>,
    gate: Arc<LoadGate>,
}

impl CoreHandle {
    /// Creates a handle from the core's channel and snapshot slot.
    ///
    /// * `sender` - the command channel.
    /// * `snapshot` - the slot the core publishes into.
    pub fn new(sender: Sender<Command>, snapshot: Arc<RwLock<Arc<Snapshot>>>) -> CoreHandle {
        CoreHandle::with_gate(sender, snapshot, Arc::new(LoadGate::default()))
    }

    /// Creates a handle that can tell a loading engine to start nothing.
    ///
    /// * `sender` - the command channel.
    /// * `snapshot` - the slot the core publishes into.
    /// * `gate` - where the engine's start is, shared with the engine thread.
    pub fn with_gate(
        sender: Sender<Command>,
        snapshot: Arc<RwLock<Arc<Snapshot>>>,
        gate: Arc<LoadGate>,
    ) -> CoreHandle {
        CoreHandle {
            sender,
            snapshot,
            gate,
        }
    }

    /// Called when PenDevo closes: an engine that is still loading starts nothing after its
    /// load (design updates W).
    ///
    /// Returns `true` when nothing runs or will run, so nothing has to be stopped; `false`
    /// when the engine already runs and its services must be stopped as usual.
    pub fn stop_loading(&self) -> bool {
        self.gate.cancel()
    }

    /// Waits until the engine thread has ended, after [`CoreHandle::stop_loading`].
    ///
    /// * `timeout` - the longest wait.
    ///
    /// Returns whether it ended in time.
    pub fn wait_for_engine_end(&self, timeout: Duration) -> bool {
        self.gate.wait_ended(timeout)
    }

    /// Sends a command and returns at once. A closed channel (the core has stopped) is
    /// ignored: nothing can be done about it from the UI.
    ///
    /// * `command` - what to do.
    pub fn send(&self, command: Command) {
        let _ = self.sender.send(command);
    }

    /// Returns the latest snapshot.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        match self.snapshot.read() {
            Ok(guard) => Arc::clone(&guard),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        }
    }
}
