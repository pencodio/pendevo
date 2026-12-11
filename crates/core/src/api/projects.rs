//! Views of projects: status, processes, sharing, folders and logs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{LogHandle, MissingBuild};
use crate::catalog::ComponentKind;
use crate::ports::Port;
use crate::project::Project;
use crate::sync::lock;
use crate::templates::detect::PackageManager;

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
    /// The URL rewriting of a PHP project: its setting, what Nginx does now and why (roadmap
    /// 37.7). `None` for Node.js and Bun projects.
    pub url_rewriting: Option<crate::project_check::url_rewriting::UrlRewritingInEffect>,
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
    /// What needs a look in the project (roadmap 37), problems before notes: what the last
    /// project check found and the timeout port of the last start. Never blocks an action.
    pub problems: Vec<crate::project_check::Problem>,
    /// A Delete of a project in a parked folder that moves or deletes its code folder now, or
    /// that the Recycle Bin refused (roadmap 39.6); `None` otherwise.
    pub code_removal: Option<CodeRemoval>,
    /// Live reload of a PHP project (roadmap 43, design updates BX); `None` for Node.js and
    /// Bun projects, which have no switch.
    pub live: Option<LiveView>,
}

/// Live reload of a PHP project as the Behaviour tab (1.3v, 1.3vb) and `pendevo live` show
/// it (design updates BX 4 and 11).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveView {
    /// Where it stands, from the saved setting.
    pub state: LiveState,
    /// How many pages of the project have a live reload stream open now; a tab that shares
    /// another tab's stream is not counted.
    pub connected: usize,
    /// The hints that stop "I edited it but nothing changed" (BX 6), read from the folder
    /// (roadmap 43.5). The Behaviour tab and the command show them only while the switch is on.
    pub hints: Vec<LiveHint>,
    /// The watch script the project could run on start (BX 5); `None` when there is none, On
    /// start already runs it, or the project is a Laravel one. Read from the folder
    /// (roadmap 43.5).
    pub watch_script: Option<WatchScriptOffer>,
}

/// The blue bar of the Behaviour tab (1.3v): a `package.json` script that builds the CSS while
/// the project runs, and the command that adds it to On start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchScriptOffer {
    /// The script's name: `watch`, `dev` or `start`.
    pub script: String,
    /// The command that runs it with the folder's package manager: `npm run watch`.
    pub command: String,
    /// Whether the project has a Node.js version, so the button can add the process. Without
    /// one the bar says to pick a version on the Runtime tab first.
    pub has_node: bool,
}

impl LiveView {
    /// Returns whether at least one page is connected while the folder is watched (the green
    /// status line).
    pub fn is_connected(&self) -> bool {
        self.state == LiveState::Watching && self.connected > 0
    }
}

/// Where live reload of a project stands (design updates BX 3 and 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveState {
    /// The saved switch is off.
    #[default]
    Off,
    /// The switch is on; the watch starts when the project runs.
    Waiting,
    /// The project runs, but the Web proxy or PenDevo's wake listener does not, so pages get
    /// no live reload.
    NoProxy,
    /// The project folder is watched and changes go to the open pages.
    Watching,
}

impl LiveState {
    /// Returns the word `pendevo live --json` gives for it: `off`, `waiting`, `no_proxy` or
    /// `watching`.
    pub fn word(self) -> &'static str {
        match self {
            LiveState::Off => "off",
            LiveState::Waiting => "waiting",
            LiveState::NoProxy => "no_proxy",
            LiveState::Watching => "watching",
        }
    }
}

/// One hint of design updates BX 6, such as "**Autoptimize is installed.** When it is active
/// it sends its own copies of CSS and JS, …".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveHint {
    /// The bold first sentence: "Autoptimize is installed."
    pub title: String,
    /// The rest in pieces, so a folder name can be drawn in mono: "When it is active it
    /// sends its own copies of CSS and JS, …"
    pub text: Vec<HintPiece>,
}

/// A piece of a hint's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintPiece {
    pub text: String,
    /// Draw it in mono, as a folder or file name.
    pub code: bool,
}

impl HintPiece {
    /// Returns a piece of plain text.
    ///
    /// * `text` - the text.
    pub fn plain(text: &str) -> HintPiece {
        HintPiece {
            text: text.to_owned(),
            code: false,
        }
    }

    /// Returns a piece in mono.
    ///
    /// * `text` - the text.
    pub fn code(text: &str) -> HintPiece {
        HintPiece {
            text: text.to_owned(),
            code: true,
        }
    }
}

impl LiveHint {
    /// Returns the text of the hint without its title.
    pub fn text_line(&self) -> String {
        let mut line = String::new();
        for piece in &self.text {
            line.push_str(&piece.text);
        }
        line
    }

    /// Returns the whole hint as one line, for the command.
    pub fn sentence(&self) -> String {
        format!("{} {}", self.title, self.text_line())
    }
}

/// Returns whether Delete moves a project's code folder away (roadmap 39.6): the folder is in
/// a parked folder and no other project uses it. Otherwise Delete keeps it.
///
/// * `parked` - the parked folders.
/// * `folder` - the project's code folder.
/// * `other_folders` - the code folders of the other projects.
pub fn delete_removes_code_folder<'a>(
    parked: &ParkedView,
    folder: &Path,
    mut other_folders: impl Iterator<Item = &'a Path>,
) -> bool {
    parked.holder_of(folder).is_some()
        && !other_folders.any(|other| crate::single_instance::same_folder(other, folder))
}

/// Where a Delete of a project in a parked folder stands (roadmap 39.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeRemoval {
    /// The code folder is being moved to the Recycle Bin.
    MovingToRecycleBin,
    /// The code folder is being deleted for good.
    DeletingPermanently,
    /// The Recycle Bin would not take the code folder, so nothing was deleted; a Delete with
    /// `permanent` deletes it for good. The text says why. Cleared by the next Delete or
    /// Start.
    Refused(String),
}

/// What a Delete did with the code folder (roadmap 39.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeFolderFate {
    /// Kept where it is: the project is not in a parked folder.
    Kept,
    /// Moved to the Recycle Bin.
    Recycled,
    /// Deleted for good, as asked after the Recycle Bin refused.
    DeletedPermanently,
}

/// The outcome of a Delete (roadmap 39.6), sent to whoever asked through
/// [`Command::DeleteProject`](super::Command::DeleteProject).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteOutcome {
    pub project: String,
    /// The code folder.
    pub folder: PathBuf,
    /// What happened.
    pub result: DeleteResult,
    /// The instances in the project's Start with; they and every database are kept.
    pub linked: Vec<String>,
    /// What was done and what was kept, as the notice says it.
    pub message: String,
}

/// What a Delete came to (roadmap 39.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteResult {
    /// The project is gone from PenDevo; its code folder went as said.
    Deleted(CodeFolderFate),
    /// The Recycle Bin would not take the code folder; nothing was deleted.
    RecycleBinRefused(String),
    /// The project was not deleted: the text says why.
    Failed(String),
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
    /// The public address is known and PenDevo opens it to see that it reaches the project
    /// (roadmap 36.15); the app still shows the share as Sharing….
    Checking,
    /// Visitors can open the public address: it answered with the project.
    Live,
    /// The public address did not reach the project within the check's time. The share is
    /// kept, since Cloudflare may still finish.
    NotReachable {
        /// Why, from the last attempt.
        reason: ShareProblem,
        /// Check again runs now.
        checking: bool,
    },
}

/// Why a share's public address does not reach the project yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareProblem {
    /// Cloudflare answers for the address, but with its own error page (530, 1033, 502),
    /// not with the project.
    CloudflareNotReady,
    /// Cloudflare's DNS does not know the address's name yet.
    NameNotFound,
    /// Nothing answered at the address.
    NoAnswer,
}

impl ShareProblem {
    /// Returns the sentence the app and the `pendevo` command show for it.
    pub fn sentence(self) -> &'static str {
        match self {
            ShareProblem::CloudflareNotReady => "Cloudflare is not ready for this link.",
            ShareProblem::NameNotFound => "Its name is not found on the internet.",
            ShareProblem::NoAnswer => "Nothing answers at this link.",
        }
    }

    /// Returns the word `pendevo share --json` gives for it.
    pub fn word(self) -> &'static str {
        match self {
            ShareProblem::CloudflareNotReady => "cloudflare_not_ready",
            ShareProblem::NameNotFound => "name_not_found",
            ShareProblem::NoAnswer => "no_answer",
        }
    }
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

impl CloudflareView {
    /// Returns the hostname a project is shared at on the user's own domain: the one used
    /// last time, else `<project>.<domain>`. Share in the app and `pendevo share` both start
    /// from it while Cloudflare is connected (roadmap 42.8).
    ///
    /// * `project` - the project name.
    ///
    /// Returns the hostname, or `None` when Cloudflare is not connected or the domain is not
    /// known.
    pub fn default_hostname(&self, project: &str) -> Option<String> {
        if !self.connected {
            return None;
        }
        if let Some(remembered) = self.hostnames.get(project) {
            return Some(remembered.clone());
        }
        self.domain
            .as_ref()
            .map(|domain| format!("{project}.{domain}"))
    }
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

    /// Returns whether the row shows New: the project was found in a parked folder and its
    /// page was never opened (roadmap 39).
    pub fn is_new(&self) -> bool {
        self.project.is_new()
    }
}

/// The parked folders and what their last look skipped (roadmap 39), for Settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParkedView {
    /// Every parked folder, the projects folder first when it is parked.
    pub folders: Vec<PathBuf>,
    /// The subfolders that did not become a project, and why.
    pub skipped: Vec<SkippedFolder>,
}

impl ParkedView {
    /// Returns the parked folder a project folder is in: the folder is a direct subfolder of
    /// a parked folder and its name does not start with `.` or `_` (the subfolders a look at
    /// the parked folder reads). Such a folder is the project (roadmap 39).
    ///
    /// * `folder` - the project folder.
    ///
    /// Returns the parked folder, or `None` when the project folder is not in one.
    pub fn holder_of(&self, folder: &Path) -> Option<&Path> {
        let name = folder.file_name()?.to_string_lossy();
        if name.starts_with('.') || name.starts_with('_') {
            return None;
        }
        let parent = folder.parent()?;
        self.folders
            .iter()
            .find(|parked| crate::single_instance::same_folder(parked, parent))
            .map(PathBuf::as_path)
    }
}

/// Returns why a folder cannot be parked (`pendevo park` and Settings › Parked folders): a
/// drive root, PenDevo's own folder or a folder inside its data folder, and a project's folder
/// or a folder inside one, whose subfolders are not projects.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `folder` - the folder.
///
/// Returns the refusal, or `None` when the folder can be parked.
pub fn park_refusal(snapshot: &super::Snapshot, folder: &Path) -> Option<String> {
    let is_inside = |folder: &Path, outer: &Path| {
        folder
            .ancestors()
            .any(|ancestor| crate::single_instance::same_folder(ancestor, outer))
    };
    if folder.parent().is_none() {
        return Some(format!(
            "{} is a whole drive. Park the folder that holds your projects, such as {}.",
            folder.display(),
            folder.join("sites").display()
        ));
    }
    let root = &snapshot.folders.root;
    let data = &snapshot.folders.data;
    if crate::single_instance::same_folder(folder, root) || is_inside(folder, data) {
        return Some(format!(
            "{} is PenDevo's own folder. Park the folder that holds your projects.",
            folder.display()
        ));
    }
    for view in &snapshot.projects {
        if is_inside(folder, &view.project.folder) {
            return Some(format!(
                "{} is in the folder of the project {}, so its subfolders are not projects. \
                 Park the folder that holds your projects.",
                folder.display(),
                view.name()
            ));
        }
    }
    None
}

/// A subfolder of a parked folder that did not become a project (roadmap 39).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedFolder {
    /// The subfolder.
    pub folder: PathBuf,
    /// Why, as a sentence for the owner.
    pub reason: String,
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
    /// The last port when the process listens on a range: php-cgi of PHP 5.6 and 7.0 runs
    /// one process per worker, on `port` to `last_port`.
    pub last_port: Option<Port>,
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

impl PartialEq for LogFile {
    fn eq(&self, other: &LogFile) -> bool {
        self.path == other.path && Arc::ptr_eq(&self.buffer, &other.buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Share in the app and `pendevo share` start from the same hostname (roadmap 42.8).
    #[test]
    fn the_default_hostname_is_the_last_one_or_the_project_on_the_domain() {
        let mut cloudflare = CloudflareView {
            domain: Some("example.com".to_owned()),
            ..CloudflareView::default()
        };
        assert_eq!(cloudflare.default_hostname("shop"), None);
        cloudflare.connected = true;
        assert_eq!(
            cloudflare.default_hostname("shop").as_deref(),
            Some("shop.example.com")
        );
        cloudflare
            .hostnames
            .insert("shop".to_owned(), "store.example.com".to_owned());
        assert_eq!(
            cloudflare.default_hostname("shop").as_deref(),
            Some("store.example.com")
        );
    }
}
