//! Views of the app-wide parts: updates, the terminal PATH, DNS, local HTTPS, folders,
//! leftover processes and the shared services (Web proxy, Mailpit).

use std::path::PathBuf;

use super::{LogFile, ProcessState};
use crate::catalog::ComponentKind;
use crate::paths::Paths;
use crate::ports::Port;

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
    /// The newer release the last check found when the user skipped its version: hidden in
    /// the app, installed by `pendevo update --yes` only when it names that version (roadmap
    /// 42.6).
    pub skipped_release: Option<crate::update::check::AvailableUpdate>,
    /// Why the last Check for updates the user clicked failed.
    pub error: Option<String>,
    /// The update that runs now, or how it failed.
    pub install: Option<UpdateInstall>,
    /// The last update did not start and PenDevo went back to the version before it.
    pub rolled_back: Option<RolledBack>,
    /// The new files are in place and everything has stopped: the window closes, and PenDevo
    /// starts the new version as it ends.
    pub restart: bool,
    /// The day the running PenDevo was released, `YYYY-MM-DD`; `None` in a build without one
    /// (roadmap 36.4).
    pub release_date: Option<String>,
    /// When Hide for 30 days of the old build notice ends, milliseconds since 1970.
    pub old_notice_hidden_until_ms: Option<u64>,
    /// When a check (the automatic or the user's) last found that this PenDevo is the newest
    /// release, milliseconds since 1970; the old build notice stays away 30 days after it.
    pub up_to_date_checked_ms: Option<u64>,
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
    /// Whether this PenDevo serves the pipe the command talks to (design updates BI.2).
    pub pipe: CommandPipeState,
}

/// Whether this PenDevo serves the pipe of the `pendevo` command, and who holds it when not
/// (design updates BI.2, screens 5.1p and 5.1q).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CommandPipeState {
    /// Not tried (tests, or the app has not started it yet).
    #[default]
    NotStarted,
    /// This PenDevo serves the pipe.
    Serving,
    /// A process of another Windows account holds the pipe (5.1p). `account` is `None` when
    /// Windows does not say whose it is.
    OtherAccount { account: Option<String> },
    /// Another process of the same user holds the pipe, usually another PenDevo (5.1q).
    /// `program` is that process's exe, when it can be read.
    OtherPenDevo { program: Option<PathBuf> },
    /// The pipe could not be made for another reason, logged; no box is shown.
    Failed(String),
}

impl CommandPipeState {
    /// Tells whether the command cannot reach this PenDevo because another process holds the
    /// pipe, so the Terminal PATH page shows a box with Try again.
    pub fn is_taken(&self) -> bool {
        matches!(
            self,
            CommandPipeState::OtherAccount { .. } | CommandPipeState::OtherPenDevo { .. }
        )
    }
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
}

/// Local HTTPS (Settings › Web and domains).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpsView {
    /// Whether the PenDevo CA exists and Windows trusts it.
    pub state: crate::certs::TrustState,
    /// The HTTPS port from Settings.
    pub port: crate::ports::Port,
    /// Set up, Remove or Renew waits for the Windows dialog.
    pub busy: bool,
    /// The job that waits is Renew.
    pub renewing: bool,
    /// The CA certificate, for "Show CA file".
    pub ca_file: PathBuf,
    /// The last moment the CA is valid, Unix seconds; `None` without a CA.
    pub valid_until: Option<i64>,
    /// The names the CA may sign (with their subdomains), such as `localhost` and `test`;
    /// `None` without a CA or for a CA made before the name limits, which Settings asks to
    /// renew once (design updates BH).
    pub limits: Option<Vec<String>>,
}

impl HttpsView {
    /// Tells whether the CA signs names under a domain suffix: a CA without limits signs any
    /// name.
    ///
    /// * `suffix` - the domain suffix, without its dot.
    pub fn covers(&self, suffix: &str) -> bool {
        match &self.limits {
            Some(limits) => limits.iter().any(|limit| limit == suffix),
            None => true,
        }
    }

    /// Returns whether the proxy serves HTTPS: the CA exists and Windows trusts it. A CA that
    /// is not trusted is unfinished (Set up HTTPS asks Windows again) and is not served.
    pub fn is_on(&self) -> bool {
        self.state == crate::certs::TrustState::Trusted
    }

    /// Returns how many whole days the CA has left.
    ///
    /// * `now` - the time now, Unix seconds.
    ///
    /// Returns the days, or `None` without a CA.
    pub fn days_left(&self, now: i64) -> Option<i64> {
        self.valid_until
            .map(|valid_until| crate::certs::days_left(valid_until, now))
    }

    /// Returns whether Settings warns that the CA ends soon: HTTPS is on and fewer than
    /// [`crate::certs::CA_WARNING_DAYS`] days are left.
    ///
    /// * `now` - the time now, Unix seconds.
    pub fn ends_soon(&self, now: i64) -> bool {
        if !self.is_on() {
            return false;
        }
        match self.days_left(now) {
            Some(days) => days < crate::certs::CA_WARNING_DAYS,
            None => false,
        }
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

/// What PenDevo set going when it opened (roadmap 42.11), so the `pendevo` command that
/// opened it can say what starts with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Opening {
    /// `proxy` and `mailpit`, when they start.
    pub services: Vec<String>,
    /// The database instances set to start when PenDevo opens, in their start order.
    pub instances: Vec<String>,
    /// The projects set to start when PenDevo opens.
    pub projects: Vec<String>,
    /// The projects that ran when PenDevo last closed (Settings: restart the projects that
    /// were running).
    pub were_running: Vec<String>,
    /// How many services the last session left running: nothing starts until the user picks
    /// Re-attach or Stop in the window.
    pub leftovers: usize,
}

/// A service process left running by the last PenDevo session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    /// What it is, for example "shop: php-cgi", "mysql-8.4" or "Web proxy".
    pub label: String,
    pub pid: u32,
    pub program: PathBuf,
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
    /// Proxy: whether its project routes have the start page and its own address
    /// `/__pendevo/starting` (roadmap 40.3, 40.6): true when PenDevo's wake listener runs.
    pub start_page: bool,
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
            start_page: false,
            logs: Vec::new(),
            busy: false,
        }
    }
}
