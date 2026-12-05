//! The contract between the core and the UI (spec: UI rules 2, 3 and 4).
//!
//! The UI sends [`Command`] values over a channel and draws the latest [`Snapshot`]. The
//! snapshot is immutable plain data: the core builds a new one after every change and swaps it
//! in behind a lock, so the UI clones one `Arc` per frame and never sees half an update.
//! Log lines are the one exception: each log source is a shared ring buffer filled by its tail
//! thread, and the UI copies the lines it shows (see [`LogFile`]).

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Duration;

use crate::catalog::{ComponentKind, Release};
use crate::databases::admin::Access;
use crate::databases::config::InstanceConfig;
use crate::databases::instance::{Engine, Instance};
use crate::logs::tail::LogBuffer;
use crate::paths::Paths;
use crate::ports::Port;
use crate::project::{Commands, JsEngine, Project, ProjectId, Template};
use crate::settings::{Settings, WebServerKind};
use crate::sync::lock;
use crate::templates::ViteFlavour;
use crate::templates::detect::PackageManager;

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
    /// The Terminal PATH page: which builds the user's own terminals find.
    pub terminal_path: TerminalPathView,
    /// PenDevo's own updates: what the update check found (roadmap 27).
    pub update: UpdateView,
    /// Set only before the engine's first full snapshot: what it is loading now. The window
    /// then draws the Loading state (design updates W) and every other field is empty.
    pub loading: Option<StartProgress>,
}

impl Snapshot {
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

/// PenDevo's own updates (roadmap 27): what the update check found, and how an update that
/// runs goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateView {
    /// The running PenDevo's version.
    pub current: String,
    /// When the last check started, milliseconds since 1970; `None` before the first one.
    pub last_check_ms: Option<u64>,
    /// The newer release to show; `None` when PenDevo is the newest or the user skipped it.
    pub available: Option<crate::update::check::AvailableUpdate>,
    /// The version the user chose Skip this version for.
    pub skipped: Option<String>,
    /// Why the last Check for updates the user clicked failed.
    pub error: Option<String>,
    /// The update that runs now, or how it failed.
    pub install: Option<UpdateInstall>,
    /// The last update did not start and PenDevo went back to the version before it.
    pub rolled_back: Option<RolledBack>,
    /// The new files are in place and everything has stopped: the window closes, and PenDevo
    /// starts the new version as it ends.
    pub restart: bool,
}

/// An update that runs: the version and the step it is at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInstall {
    /// The version being installed.
    pub version: String,
    /// The step it is at.
    pub stage: UpdateStage,
}

/// The steps of an update, in order, or how it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStage {
    /// The zip is downloading, as a task with a Cancel.
    Downloading {
        /// The download's task.
        task: u64,
        /// Bytes downloaded.
        done: u64,
        /// The zip's size, from the manifest.
        total: u64,
    },
    /// The zip's size and SHA-256 are checked against the manifest.
    Checking,
    /// Projects, databases and services are stopped.
    Stopping,
    /// The files are replaced and PenDevo restarts.
    Restarting,
    /// The update failed; nothing was changed.
    Failed(UpdateFailure),
}

/// Why an update failed before anything was changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateFailure {
    /// The download does not match the release manifest.
    Mismatch {
        /// The SHA-256 (or size) the manifest gives.
        expected: String,
        /// The SHA-256 (or size) of the download.
        found: String,
    },
    /// The download failed.
    Download(String),
    /// PenDevo cannot put the new files in place (its folder cannot be written, for example);
    /// what ran is started again.
    CannotInstall(String),
}

/// An update that did not start: PenDevo went back to the version before it on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolledBack {
    /// The version that did not start.
    pub failed: String,
    /// The version PenDevo went back to (the running one).
    pub restored: String,
    /// Why the new version did not start.
    pub reason: String,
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

/// The Terminal PATH page (roadmap milestone 21).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalPathView {
    /// One row per slot, in the page's order.
    pub slots: Vec<PathSlotView>,
    /// PenDevo's folders lead the user PATH. Only matters while a slot is set.
    pub first_on_user_path: bool,
    /// Remove from system PATH waits for its elevated command.
    pub busy: bool,
    /// `<data>\path`, the folder PenDevo adds to the user PATH.
    pub folder: PathBuf,
    /// The PenDevo command row (roadmap 22.4).
    pub command: PendevoCommandView,
}

/// The PenDevo command row of the Terminal PATH page: `pendevo` in the user's own terminals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendevoCommandView {
    /// The row is on: the copy is in `<data>\path\pendevo` and that folder is on the user PATH.
    pub on: bool,
    /// `pendevo-cli.exe` is next to `pendevo.exe`; without it the row cannot be turned on.
    pub cli_found: bool,
    /// Where `pendevo-cli.exe` is looked for.
    pub cli: PathBuf,
    /// What a new terminal runs for `pendevo`; `None` when nothing answers.
    pub found: Option<FoundCommand>,
}

/// One row of the Terminal PATH page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSlotView {
    pub slot: crate::terminal_path::PathSlot,
    /// The build id the slot points at; `None` for None.
    pub chosen: Option<String>,
    /// The usable builds the slot can point at, newest first.
    pub choices: Vec<PathChoice>,
    /// What a new terminal runs for the slot's first command; `None` when nothing answers.
    pub found: Option<FoundCommand>,
    /// The chosen PHP build has a `php.ini` of the user's own, which PenDevo left alone.
    pub own_php_ini: bool,
    /// The commands the slot gives, as typed in a terminal: `corepack` only when the chosen
    /// Node.js build has it.
    pub commands: Vec<&'static str>,
}

/// A build a Terminal PATH slot can point at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathChoice {
    pub id: String,
    pub kind: ComponentKind,
    pub version: String,
    /// The folder name, the main text of the dropdown (design updates T).
    pub folder_name: String,
    /// "NTS x64", "x64", or empty.
    pub build: String,
}

/// The program a new terminal runs for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundCommand {
    /// The program, such as `C:\xampp\php\php.exe`.
    pub file: PathBuf,
    /// Its PATH folder.
    pub folder: PathBuf,
    pub winner: PathWinner,
}

/// Whose folder answers a command in a new terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathWinner {
    /// PenDevo's slot folder.
    PenDevo,
    /// Another folder on the system PATH; removing it needs administrator rights.
    System,
    /// Another folder on the user's own PATH, in front of PenDevo's.
    User,
}

/// The state of PenDevo's DNS server (Settings › Web and domains).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DnsView {
    /// It answers on 127.0.0.1:53. Always false while the suffix is `.localhost`.
    pub running: bool,
    /// Why it could not start, such as "port 53 is taken".
    pub error: Option<String>,
    /// PenDevo's NRPT rule in Windows.
    pub rule: crate::nrpt::RuleState,
    /// Set up or Remove waits for its elevated command.
    pub rule_busy: bool,
    /// The command Set up runs, for the user to read or run by hand as administrator.
    pub setup_command: String,
    /// The command Remove runs.
    pub remove_command: String,
}

/// Local HTTPS (Settings › Web and domains).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpsView {
    /// Whether the PenDevo CA exists and Windows trusts it.
    pub state: crate::certs::TrustState,
    /// The HTTPS port from Settings.
    pub port: crate::ports::Port,
    /// Set up or Remove waits for the Windows dialog.
    pub busy: bool,
    /// The CA certificate, for "Show CA file".
    pub ca_file: PathBuf,
}

impl HttpsView {
    /// Returns whether the proxy serves HTTPS: the CA exists and Windows trusts it. A CA that
    /// is not trusted is unfinished (Set up HTTPS asks Windows again) and is not served.
    pub fn is_on(&self) -> bool {
        self.state == crate::certs::TrustState::Trusted
    }

    /// Returns the address of a domain through the proxy: `https://` while HTTPS is on, with
    /// the port only when it is not the default one.
    ///
    /// * `domain` - the domain, such as `shop.localhost`.
    /// * `http_port` - the proxy's HTTP port.
    pub fn url(&self, domain: &str, http_port: crate::ports::Port) -> String {
        let (scheme, port, default_port) = if self.is_on() {
            ("https", self.port, 443)
        } else {
            ("http", http_port, 80)
        };
        if port.0 == default_port {
            format!("{scheme}://{domain}/")
        } else {
            format!("{scheme}://{domain}:{port}/")
        }
    }
}

/// A service process left running by the last PenDevo session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    /// What it is, for example "shop: php-cgi", "mysql-8.4" or "Web proxy".
    pub label: String,
    pub pid: u32,
    pub program: PathBuf,
}

/// Text the engine prepared for the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardText {
    pub id: u64,
    pub text: String,
}

/// The app folders (spec: "Folders live next to the exe by default").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folders {
    /// `<root>`, the folder of `pendevo.exe` or `PENDEVO_HOME`.
    pub root: PathBuf,
    /// `<data>`.
    pub data: PathBuf,
    /// Where new projects are created.
    pub projects: PathBuf,
    /// `%LOCALAPPDATA%\\PenDevo` is used because `<root>` was not writable.
    pub is_fallback: bool,
    /// OneDrive, spaces or a long path: shown in Settings and in diagnostics.
    pub warnings: Vec<String>,
}

impl Folders {
    /// Returns the core's folder layout below `root`, for paths to files the core writes
    /// (logs, override files), so the app never spells out folder names itself.
    pub fn paths(&self) -> Paths {
        Paths::at(&self.root)
    }
}

/// The state of a whole project, as the list shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProjectStatus {
    #[default]
    Stopped,
    /// A Node or Bun project without a start command.
    NotSetUp,
    Starting,
    Running,
    Stopping,
    Crashed,
    /// Its app port is served by a process started from a terminal.
    InTerminal,
}

impl ProjectStatus {
    /// Returns the status filter this status counts under: Starting and Stopping count as
    /// Running so rows do not jump between tabs, In terminal as Running, Not set up as
    /// Stopped.
    pub fn filter_group(self) -> StatusGroup {
        match self {
            ProjectStatus::Starting
            | ProjectStatus::Running
            | ProjectStatus::Stopping
            | ProjectStatus::InTerminal => StatusGroup::Running,
            ProjectStatus::Crashed => StatusGroup::Crashed,
            ProjectStatus::Stopped | ProjectStatus::NotSetUp => StatusGroup::Stopped,
        }
    }
}

/// The status tabs of the Projects screen (except All).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatusGroup {
    Running,
    Crashed,
    Stopped,
}

/// One project with its live state.
#[derive(Debug, Clone)]
pub struct ProjectView {
    pub project: Project,
    pub status: ProjectStatus,
    /// Install steps first, then the web server and php-cgi, then the long-running commands.
    pub processes: Vec<ProcessView>,
    /// The error line of a crash or a failed start.
    pub error: Option<String>,
    /// What a start is doing, for example "Step 1 of 2 · reinstalling dependencies".
    pub progress: Option<String>,
    /// A start command suggested from `package.json` (Not set up yet).
    pub suggestion: Option<SuggestionView>,
    /// A process started from a terminal that serves this project.
    pub terminal_process: Option<TerminalProcess>,
    /// A warning shown in the opened row, for example a process on the wrong port.
    pub warning: Option<ProjectWarning>,
    /// The URL the dev server printed (`Local: http://...`).
    pub local_url: Option<String>,
    /// When the project last started, milliseconds since 1970.
    pub last_started_ms: Option<u64>,
    /// A command for this project is being carried out; its buttons are disabled.
    pub busy: bool,
    /// `<data>\\logs\\<project>`.
    pub log_folder: PathBuf,
    /// The framework shown in the Server column for Node and Bun projects ("Next.js", "Hono").
    pub framework: Option<String>,
    /// What the project folder holds, for the On start commands dialog.
    pub folder_info: FolderInfo,
    /// Newer installed versions of what the project runs, for "Nginx 1.31.10 is installed.
    /// Switch?" hints.
    pub newer_installed: Vec<(ComponentKind, String)>,
    /// The project has a `.htaccess` file (warning when switching to Nginx).
    pub has_htaccess: bool,
    /// The project is shared on the internet through a Cloudflare tunnel.
    pub share: Option<ShareView>,
    /// The builds the project pins that are not in `bin` (design updates D.4); it cannot
    /// start until they are installed again or other builds are chosen.
    pub missing_builds: Vec<MissingBuild>,
    /// A Laravel project has Vite's `public/hot` file: the dev server runs, and visitors of a
    /// shared address would get no CSS or JS.
    pub vite_hot: bool,
    /// The linked instance the start waits for now (1.1m: "Waiting for mysql-8.4…"); its
    /// processes wait until every linked instance runs.
    pub waiting_for: Option<String>,
    /// The linked instance that did not start, so the project was not started (1.1m); View
    /// log opens that instance's log. `error` holds the message.
    pub failed_link: Option<String>,
    /// Whether the started project's address answers HTTP yet (roadmap 22.13, 1.1o).
    pub http: HttpCheck,
}

/// Where the check for a started project's first HTTP answer stands (roadmap 22.13). After
/// Start, Restart or Start with, a project whose processes run stays Starting until its
/// address gives any HTTP answer; one that gives none within its start timeout keeps
/// running with a warning, and PenDevo keeps checking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HttpCheck {
    /// No check runs: the project answered, or it is not running.
    #[default]
    Done,
    /// The processes run; the address has not answered yet.
    Waiting {
        /// The address checked, such as `http://shop.localhost`.
        url: String,
        /// When the check began, milliseconds since 1970.
        since_ms: u64,
    },
    /// No answer within the start timeout; PenDevo checks again every few seconds.
    NotAnswering {
        url: String,
        /// The start timeout that passed.
        after_secs: u32,
    },
}

impl HttpCheck {
    /// Returns whether the first answer is still awaited within the start timeout.
    pub fn is_waiting(&self) -> bool {
        matches!(self, HttpCheck::Waiting { .. })
    }

    /// Returns the warning shown while the address gives no answer after the start timeout:
    /// "No HTTP answer from http://shop.localhost after 120 s".
    pub fn warning(&self) -> Option<String> {
        match self {
            HttpCheck::NotAnswering { url, after_secs } => {
                Some(format!("No HTTP answer from {url} after {after_secs} s"))
            }
            _ => None,
        }
    }
}

/// What the user asks for when sharing a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareRequest {
    /// A quick tunnel: a random `https://<words>.trycloudflare.com` address, no account.
    Quick,
    /// A named tunnel on the user's Cloudflare account, at this hostname.
    Named { hostname: String },
}

/// Where a shared project stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareState {
    /// The tunnel is starting and has no public address yet.
    Starting,
    /// Visitors can open the public address.
    Live,
}

/// The Cloudflare account used for named tunnels (Settings › Sharing).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloudflareView {
    /// PenDevo has a login certificate and its tunnel.
    pub connected: bool,
    /// The tunnel's name, `pendevo-<computer>`.
    pub tunnel: Option<String>,
    /// The domain picked at login; `None` while it is not known.
    pub domain: Option<String>,
    /// Connect or Disconnect is running.
    pub task: Option<CloudflareTask>,
    /// The login page while Connect waits for the user, to open it again.
    pub login_url: Option<String>,
    /// The hostname each project was last shared at, by project name.
    pub hostnames: std::collections::BTreeMap<String, String>,
}

/// What the Cloudflare connection is busy with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudflareTask {
    Connecting,
    Disconnecting,
}

/// A project shared on the internet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareView {
    pub request: ShareRequest,
    pub state: ShareState,
    /// The public address, such as `https://calm-river-1234.trycloudflare.com`, once known.
    pub url: Option<String>,
    /// The tunnel's log file.
    pub log: PathBuf,
}

impl ProjectView {
    /// Returns the project's name.
    pub fn name(&self) -> &str {
        self.project.name.as_str()
    }
}

/// What the project folder holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderInfo {
    pub exists: bool,
    pub has_composer_json: bool,
    pub has_package_json: bool,
    /// The lockfile that picked the package manager, if any (`package-lock.json`).
    pub lockfile: Option<String>,
    pub package_manager: Option<PackageManager>,
    /// `package.json` scripts: name and command.
    pub scripts: Vec<(String, String)>,
    /// `engines.node` from `package.json`.
    pub engines_node: Option<String>,
    /// How a WordPress project finds its address; `None` when the project is not WordPress.
    pub wordpress: Option<crate::wordpress::SiteAddress>,
}

/// A suggested start command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestionView {
    /// The framework that was detected ("Astro"), or `None` when unknown.
    pub framework: Option<String>,
    /// The command with `{port}` still in it.
    pub command: String,
    /// The command with the project's port filled in, for display.
    pub display_command: String,
}

/// A process started from a terminal that listens on the project's port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalProcess {
    pub image: String,
    pub pid: u32,
    pub port: Port,
}

/// A warning for the opened row of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectWarning {
    /// A process from a PenDevo terminal listens on another port than the project's.
    WrongPort { listening: Port, expected: Port },
    /// A running PHP project has a `public/hot` file whose Vite dev server does not answer,
    /// so its page loads CSS and JS from nowhere (design updates AG.5).
    StaleViteHot,
    /// Any other warning.
    Text(String),
}

/// What kind of process a [`ProcessView`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessKind {
    /// A dependency install before start.
    Install,
    WebServer,
    FastCgi,
    /// A long-running command (the dev server, a queue worker).
    App,
}

/// The state of one process of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessState {
    Stopped,
    /// Not started yet because an earlier step is still running.
    Waiting {
        on: String,
    },
    Starting,
    Running,
    Stopping,
    Crashed {
        reason: String,
        exit_code: Option<u32>,
        will_restart: bool,
    },
    /// An install step that finished.
    Done {
        at_ms: u64,
    },
    /// An install step that failed.
    Failed {
        exit_code: u32,
    },
    /// An install step that was not needed this time.
    Skipped,
}

impl ProcessState {
    /// Returns whether the process is up (Starting or Running).
    pub fn is_up(&self) -> bool {
        matches!(self, ProcessState::Starting | ProcessState::Running)
    }

    /// Returns whether the process failed: a crash or an install with an exit code other
    /// than 0.
    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            ProcessState::Crashed { .. } | ProcessState::Failed { .. }
        )
    }
}

/// One process of a project: an install step, a web server, php-cgi or a long-running command.
#[derive(Debug, Clone)]
pub struct ProcessView {
    /// Stable key within the project ("install-npm", "nginx", "php-cgi", "app", "queue").
    pub key: String,
    /// Shown in mono ("npm install", "nginx", "php-cgi 8.4", "next dev").
    pub label: String,
    /// The short name used as the prefix in All ("nginx", "php", "vite", "queue").
    pub prefix: String,
    pub kind: ProcessKind,
    pub state: ProcessState,
    pub port: Option<Port>,
    pub pid: Option<u32>,
    /// php-cgi workers.
    pub workers: Option<u16>,
    /// Automatic restarts used in the current window, and the limit.
    pub restarts_used: u32,
    pub started_ms: Option<u64>,
    /// Set when the process runs in its own terminal window.
    pub terminal_window: Option<TerminalWindow>,
    /// The process's log files; the first is the main one.
    pub logs: Vec<LogFile>,
    /// A known error found in its log.
    pub hint: Option<Hint>,
}

/// A process that runs in its own console window (Behaviour → Terminal window).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalWindow {
    pub title: String,
    /// "pwsh 7", "Windows PowerShell" or "cmd".
    pub shell: String,
    pub shell_pid: u32,
}

/// One log file and the buffer of its cleaned lines.
#[derive(Debug, Clone)]
pub struct LogFile {
    /// Shown on the tab ("app.log", "access", "errors").
    pub label: String,
    pub path: PathBuf,
    pub size: u64,
    /// Rotated copies (`app.1.log`, `app.2.log`) that exist.
    pub rotated: Vec<PathBuf>,
    pub buffer: LogHandle,
}

impl LogFile {
    /// Returns how many lines were ever added to the buffer, without copying them.
    pub fn added(&self) -> u64 {
        lock(&self.buffer).added()
    }
}

/// A known problem found in a log, with what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    /// Text a button copies (for example the `--require` flag), with its label.
    pub copy: Option<(String, String)>,
}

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
}

/// One index of a Meilisearch instance (design updates AO.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexInfo {
    pub name: String,
    pub documents: u64,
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

/// The Web proxy or Mailpit.
#[derive(Debug, Clone)]
pub struct SharedService {
    pub state: ProcessState,
    pub pid: Option<u32>,
    /// The proxy's port, or Mailpit's SMTP port.
    pub port: Option<Port>,
    /// Mailpit's web inbox port.
    pub ui_port: Option<Port>,
    /// The version it runs; `None` when it is not installed.
    pub version: Option<String>,
    pub started_ms: Option<u64>,
    /// Proxy: the number of routes. Mailpit: the number of messages.
    pub count: Option<u64>,
    /// Proxy: when the config was last reloaded.
    pub last_reload_ms: Option<u64>,
    pub start_on_open: bool,
    pub logs: Vec<LogFile>,
    pub busy: bool,
}

impl Default for SharedService {
    fn default() -> SharedService {
        SharedService {
            state: ProcessState::Stopped,
            pid: None,
            port: None,
            ui_port: None,
            version: None,
            started_ms: None,
            count: None,
            last_reload_ms: None,
            start_on_open: false,
            logs: Vec::new(),
            busy: false,
        }
    }
}

/// Installed components and the catalog.
#[derive(Debug, Clone, Default)]
pub struct Components {
    pub installed: Vec<InstalledComponent>,
    /// Every installable release.
    pub catalog: Vec<Release>,
    /// When the version lists were last checked, Unix seconds.
    pub checked_at: Option<u64>,
    pub refreshing: bool,
    /// The Visual C++ runtimes installed in Windows, per processor, read at each scan of
    /// `bin` (Install component warns when an old build needs one that is missing).
    pub vc_runtimes: Vec<(crate::builds::vcruntime::VcRuntime, crate::builds::Arch)>,
    /// `<data>\bin`, shown in the header and opened by Open folder.
    pub bin: PathBuf,
    /// A scan of `bin` runs (Rescan).
    pub scanning: bool,
    /// How many scans of `bin` have ended since PenDevo opened, so a waiting `pendevo
    /// components rescan` sees its own end.
    pub scans: u64,
    /// Check for new versions, per source (roadmap 22.8a).
    pub check: VersionCheck,
    /// What projects, instances and the Web proxy remember of the builds they pin: the
    /// component, the build id, and the build's version and folder name. Names a build whose
    /// folder is gone ("PHP 8.4.15 missing").
    pub pinned: Vec<(ComponentKind, String, crate::builds::PinnedBuild)>,
}

/// Check for new versions, per official source (roadmap 22.8a): what the running check reads
/// and the latest result of each source checked since PenDevo opened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionCheck {
    /// Counts the checks since PenDevo opened; the running or latest check has this number.
    pub run: u64,
    /// The sources the running check reads; empty while no check runs.
    pub running: Vec<ComponentKind>,
    /// The latest result of each source checked since PenDevo opened.
    pub sources: Vec<SourceCheck>,
}

impl VersionCheck {
    /// Returns the latest result of one source, if it was checked since PenDevo opened.
    ///
    /// * `kind` - the component.
    pub fn source(&self, kind: ComponentKind) -> Option<&SourceCheck> {
        self.sources.iter().find(|source| source.kind == kind)
    }

    /// Returns how many sources of the running check are done, and how many it reads.
    pub fn progress(&self) -> (usize, usize) {
        let done = self
            .running
            .iter()
            .filter(|kind| {
                self.source(**kind)
                    .is_some_and(|source| source.state != SourceState::Checking)
            })
            .count();
        (done, self.running.len())
    }
}

/// One official source in Check for new versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCheck {
    pub kind: ComponentKind,
    /// The check this result comes from ([`VersionCheck::run`]).
    pub run: u64,
    pub state: SourceState,
}

/// Where one source of Check for new versions stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceState {
    /// It is being read.
    Checking,
    /// It was read.
    Done {
        /// Versions PenDevo did not list before, newest first.
        new_versions: Vec<String>,
        /// The newest version it lists.
        newest: Option<String>,
        /// How long reading it took.
        millis: u64,
    },
    /// It could not be read; PenDevo keeps the versions of the last check.
    Failed {
        /// What went wrong and what to do next.
        reason: String,
        /// The source could not be reached at all (see [`crate::catalog::refresh::SourceError`]).
        offline: bool,
        millis: u64,
    },
}

/// Finds the build a pin names among the installed builds: by id, or a usable build of the
/// version an older project pins.
///
/// * `installed` - the installed builds.
/// * `kind` - the component.
/// * `pin` - a build id, or a version.
pub fn find_installed<'a>(
    installed: &'a [InstalledComponent],
    kind: ComponentKind,
    pin: &str,
) -> Option<&'a InstalledComponent> {
    let by_id = installed
        .iter()
        .find(|component| component.kind == kind && component.id.as_deref() == Some(pin));
    if by_id.is_some() {
        return by_id;
    }
    // Two usable builds of that version: the first by folder name, as the dropdowns list them.
    installed
        .iter()
        .filter(|component| {
            component.kind == kind && component.is_usable() && component.version == pin
        })
        .min_by(|first, second| first.folder_name.cmp(&second.folder_name))
}

/// Lists the builds a project pins that are not in `bin` (design updates D.4).
///
/// * `installed` - the installed builds.
/// * `catalog` - the installable releases.
/// * `project` - the project.
pub fn missing_builds(
    installed: &[InstalledComponent],
    catalog: &[Release],
    project: &Project,
) -> Vec<MissingBuild> {
    let mut list = Vec::new();
    for (kind, pin) in project.components() {
        if pin.is_empty() || find_installed(installed, kind, &pin).is_some() {
            continue;
        }
        let (version, folder) = match project.pinned_builds.get(&pin) {
            Some(pinned) => (pinned.version.clone(), pinned.folder.clone()),
            None if crate::builds::resolve::is_build_id(kind, &pin) => {
                (String::new(), String::new())
            }
            None => (pin.clone(), String::new()),
        };
        let in_catalog = !version.is_empty()
            && catalog
                .iter()
                .any(|release| release.kind == kind && release.version == version);
        list.push(MissingBuild {
            kind,
            pin,
            version,
            folder,
            in_catalog,
        });
    }
    list
}

/// A build a project pins that is not in `bin` (design updates D.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingBuild {
    pub kind: ComponentKind,
    /// The pin: a build id, or a version.
    pub pin: String,
    /// The build's version; empty when it was never known.
    pub version: String,
    /// The build's folder name; empty when it was never known.
    pub folder: String,
    /// The catalog has this version, so Install can download it again.
    pub in_catalog: bool,
}

impl MissingBuild {
    /// Returns how the build is named to the user: "PHP 8.4.15", or "PHP build" when its
    /// version is not known.
    pub fn label(&self) -> String {
        if self.version.is_empty() {
            format!("{} build", self.kind.display_name())
        } else {
            format!("{} {}", self.kind.display_name(), self.version)
        }
    }
}

impl Components {
    /// Returns the installed versions of one component that projects can use, each once,
    /// newest first.
    ///
    /// * `kind` - the component.
    pub fn installed_versions(&self, kind: ComponentKind) -> Vec<String> {
        let mut list: Vec<String> = Vec::new();
        for component in self.usable_builds(kind) {
            if !list.contains(&component.version) {
                list.push(component.version.clone());
            }
        }
        list.sort_by(|first, second| crate::catalog::compare_versions(second, first));
        list
    }

    /// Returns the builds of one component that projects can use, newest version first.
    ///
    /// * `kind` - the component.
    pub fn usable_builds(&self, kind: ComponentKind) -> Vec<&InstalledComponent> {
        let mut list: Vec<&InstalledComponent> = Vec::new();
        for component in &self.installed {
            if component.kind == kind && component.is_usable() {
                list.push(component);
            }
        }
        list.sort_by(|first, second| {
            crate::catalog::compare_versions(&second.version, &first.version)
                .then_with(|| first.folder_name.cmp(&second.folder_name))
        });
        list
    }

    /// Finds the build a project or instance pins.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id, or a version from an older project.
    pub fn build(&self, kind: ComponentKind, pin: &str) -> Option<&InstalledComponent> {
        find_installed(&self.installed, kind, pin)
    }

    /// Returns the build a new project (or a project switching runtime) starts with: the one
    /// a setting names when it is there and usable, else the newest usable build.
    ///
    /// * `kind` - the component.
    /// * `setting` - the build id from Settings (or a version saved by an older PenDevo);
    ///   `None` for Newest.
    ///
    /// Returns the build, or `None` when no usable build is installed.
    pub fn default_build(
        &self,
        kind: ComponentKind,
        setting: Option<&str>,
    ) -> Option<&InstalledComponent> {
        if let Some(pin) = setting
            && let Some(build) = self.build(kind, pin)
            && build.is_usable()
        {
            return Some(build);
        }
        self.usable_builds(kind).into_iter().next()
    }

    /// Returns whether the build a pin names is there and usable.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id, or a version.
    pub fn is_installed(&self, kind: ComponentKind, pin: &str) -> bool {
        match self.build(kind, pin) {
            Some(component) => component.is_usable(),
            None => false,
        }
    }

    /// Returns the version to show for a pin: the build's version, or the pin itself when
    /// the build is missing.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id, or a version.
    pub fn version_of(&self, kind: ComponentKind, pin: &str) -> String {
        if let Some(component) = self.build(kind, pin) {
            return component.version.clone();
        }
        match self.pinned_build(kind, pin) {
            Some(pinned) if !pinned.version.is_empty() => pinned.version.clone(),
            _ => pin.to_owned(),
        }
    }

    /// Returns what is remembered of the build a pin names (version and folder name), for a
    /// build whose folder may be gone.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id.
    pub fn pinned_build(
        &self,
        kind: ComponentKind,
        pin: &str,
    ) -> Option<&crate::builds::PinnedBuild> {
        self.pinned
            .iter()
            .find(|(pinned_kind, id, _)| *pinned_kind == kind && id == pin)
            .map(|(_, _, pinned)| pinned)
    }

    /// Returns the releases of one component, newest first.
    ///
    /// * `kind` - the component.
    pub fn releases(&self, kind: ComponentKind) -> Vec<&Release> {
        let mut list: Vec<&Release> = Vec::new();
        for release in &self.catalog {
            if release.kind == kind {
                list.push(release);
            }
        }
        list.sort_by(|first, second| {
            crate::catalog::compare_versions(&second.version, &first.version)
        });
        list
    }
}

/// One build folder in `<data>\bin\<component>` (design updates B and E).
/// One extension DLL of a PHP build (`ext\php_<name>.dll`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpExtension {
    /// The name used in `php.ini` and in a project's choices ("redis").
    pub name: String,
    /// On for a project that has not changed it.
    pub on_by_default: bool,
    /// One of the PECL extensions PenDevo installs, so it can be removed from the build.
    pub pecl: bool,
}

/// A PECL extension PenDevo can install into a PHP build that does not have it yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeclOffer {
    /// The extension name ("redis").
    pub name: String,
    /// The extension version that matches the build ("6.3.0").
    pub version: String,
    /// One line on what it is.
    pub description: String,
    /// The size of the download.
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledComponent {
    pub kind: ComponentKind,
    /// The build id projects pin; `None` for a folder that cannot be used (Needs attention).
    pub id: Option<String>,
    /// The folder name, shown in mono under the version.
    pub folder_name: String,
    /// The full folder path.
    pub folder: PathBuf,
    /// The version found, or empty when unknown.
    pub version: String,
    /// The Build column: "NTS x64", "x64", or empty.
    pub build: String,
    /// Copied into `bin` by the user rather than installed ("added by hand").
    pub added_by_hand: bool,
    /// Whether it can be used, and why not.
    pub health: crate::builds::detect::Health,
    /// The version the folder name says, when it differs ("Folder name says 8.4.14").
    pub folder_name_says: Option<String>,
    /// The Xdebug version found for this PHP build, if any.
    pub xdebug: Option<String>,
    /// The extensions of a PHP build a project can turn on or off, in name order; empty for
    /// other components.
    pub php_extensions: Vec<PhpExtension>,
    /// PECL extensions PenDevo can install into this PHP build; empty for other components.
    pub pecl_offers: Vec<PeclOffer>,
    /// A Node.js build that has corepack (`corepack.cmd` in its folder); false for other
    /// components.
    pub corepack: bool,
    pub size_bytes: u64,
    /// Projects that use this build.
    pub used_by_projects: Vec<String>,
    /// Instances that use this build.
    pub used_by_instances: Vec<String>,
    /// The Web proxy runs on this Nginx build.
    pub used_by_proxy: bool,
    /// Adminer runs now on this build: the Adminer build itself, or the PHP it runs on.
    /// It does not block Remove: removing the build stops Adminer first.
    pub used_by_adminer: bool,
    /// A Terminal PATH slot points at this build. It does not block Remove: removing the build
    /// takes it off the Terminal PATH first (design updates S).
    pub on_terminal_path: bool,
}

impl InstalledComponent {
    /// Returns whether projects can use the build: recognised and runs.
    pub fn is_usable(&self) -> bool {
        self.id.is_some() && self.health == crate::builds::detect::Health::Ready
    }

    /// Returns whether anything uses the build, so Remove is greyed out.
    pub fn is_used(&self) -> bool {
        !self.used_by_projects.is_empty()
            || !self.used_by_instances.is_empty()
            || self.used_by_proxy
    }
}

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

/// The step of a Backup or Import task while it drops the database or its tables. The drop is
/// the point of no return, so the task shows no Cancel during it.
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

/// What the UI asks the core to do. Commands are idempotent; the core rejects illegal ones.
#[derive(Debug, Clone)]
pub enum Command {
    StartProject(ProjectId),
    StopProject(ProjectId),
    /// Shares a running project on the internet through a Cloudflare tunnel.
    StartShare {
        project: ProjectId,
        request: ShareRequest,
    },
    /// Ends the sharing of a project; the project keeps running.
    StopShare(ProjectId),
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
    /// Save changed project settings; a running project restarts only what changed.
    SaveProject(Box<Project>),
    /// Add the site address settings (`WP_HOME`, `WP_SITEURL`) to the `wp-config.php` of
    /// these WordPress projects, so they follow a renamed domain (design updates M).
    AddWordPressSiteAddress(Vec<ProjectId>),
    DeleteProject(ProjectId),
    ReassignPorts(ProjectId),
    ReinstallDependencies(ProjectId),
    /// Save the suggested start command (Use this).
    UseSuggestion(ProjectId),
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
    /// database first (`pendevo db restore --quick` turns it off).
    ImportDatabase {
        instance: String,
        database: String,
        source: ImportSource,
        backup_first: bool,
        drop_tables: bool,
        trial_load: bool,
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

    SaveSettings(Box<Settings>),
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
    Open(OpenTarget),
    /// Empty the view of a log buffer (Clear). The file is not touched.
    ClearLog(LogHandle),
    CheckForUpdates,
    /// Skip this version: the newer release is no longer shown until a newer one comes out or
    /// the user clicks Check for updates.
    SkipUpdate(String),
    /// Update and restart, confirmed for this version.
    InstallUpdate(String),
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
    /// The window got focus: re-check folders and terminal processes now.
    WindowFocused,
    /// The PC is going to sleep or woke up.
    PowerSuspend,
    PowerResume,
    /// Stop everything and report through [`Snapshot::closing`].
    StopAllForExit,
    /// Windows logs off or shuts down: stop everything now, then send on the channel.
    SessionEnding(std::sync::mpsc::Sender<()>),
}

impl PartialEq for LogFile {
    fn eq(&self, other: &LogFile) -> bool {
        self.path == other.path && Arc::ptr_eq(&self.buffer, &other.buffer)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds::detect::Health;

    /// Returns a usable build for the tests.
    fn build(id: &str, version: &str, folder_name: &str) -> InstalledComponent {
        InstalledComponent {
            kind: ComponentKind::Php,
            id: Some(id.to_owned()),
            folder_name: folder_name.to_owned(),
            folder: PathBuf::from(folder_name),
            version: version.to_owned(),
            build: "NTS x64".to_owned(),
            added_by_hand: false,
            health: Health::Ready,
            folder_name_says: None,
            xdebug: None,
            php_extensions: Vec::new(),
            pecl_offers: Vec::new(),
            corepack: false,
            size_bytes: 0,
            used_by_projects: Vec::new(),
            used_by_instances: Vec::new(),
            used_by_proxy: false,
            used_by_adminer: false,
            on_terminal_path: false,
        }
    }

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

    #[test]
    fn the_default_build_follows_the_setting_and_falls_back_to_the_newest() {
        let mut broken = build("php-cccccccc", "8.5.13", "php-8.5.13-broken");
        broken.health = Health::MainFileMissing;
        let components = Components {
            installed: vec![
                build("php-aaaaaaaa", "8.4.15", "php-8.4.15-nts-Win32-vs17-x64"),
                build("php-bbbbbbbb", "8.4.16", "php-8.4.16-nts-Win32-vs17-x64"),
                broken,
            ],
            ..Components::default()
        };
        let id_of = |setting: Option<&str>| {
            components
                .default_build(ComponentKind::Php, setting)
                .and_then(|found| found.id.clone())
        };
        // A build id, and a version saved by an older PenDevo.
        assert_eq!(id_of(Some("php-aaaaaaaa")).as_deref(), Some("php-aaaaaaaa"));
        assert_eq!(id_of(Some("8.4.15")).as_deref(), Some("php-aaaaaaaa"));
        // Newest, a removed build, a version no longer installed and a build that cannot run.
        assert_eq!(id_of(None).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(id_of(Some("php-dddddddd")).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(id_of(Some("8.3.28")).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(id_of(Some("php-cccccccc")).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(
            Components::default().default_build(ComponentKind::Php, Some("8.4.15")),
            None
        );
    }
}
