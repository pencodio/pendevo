//! Projects in the engine (spec: "Project commands"): start, stop and restart on worker
//! threads, and the views the Projects screens draw.

use crate::logs::hints::{HintContext, HintLine, LINES_SEARCHED, find_hint};
use crate::platform::windows::{bring_window_to_front, process_list};
use crate::runtime::external::tree_to_stop;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::{Core, Event, now_ms};
use crate::api::{
    FolderInfo, HttpCheck, NoticeLevel, ProcessKind, ProcessState, ProcessView, ProjectStatus,
    ProjectView, SuggestionView, TerminalProcess, TerminalWindow,
};
use crate::catalog::compare_versions;
use crate::catalog::install::installed_versions;
use crate::ports::Port;
use crate::process::state::{ServiceState, StateKind};
use crate::process::supervisor::ServiceStatus;
use crate::project::{self, JsEngine, Project, ProjectId, Runtime};
use crate::runtime::RunError;
use crate::runtime::project::{
    PlannedInstall, ProjectRunner, StartOutcome, StartStep, safe_file_name,
};
use crate::settings::WebServerKind;
use crate::templates::detect::{
    PackageManager, WatchScript, detect, framework_name, runs_script, suggest_command, watch_script,
};

/// Why a start failed, for the project's error line.
#[derive(Debug)]
pub(super) struct StartFailure {
    pub message: String,
    /// The exit code of the install step that failed, if an install failed.
    pub install_exit: Option<u32>,
}

/// What a project is doing as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    /// The start waits for the database instances the project starts with (design updates
    /// AE); none of its own processes run yet.
    WaitingForLinks,
    Starting,
    Stopping,
    /// Some processes restart after a saved change; the others keep running.
    Restarting,
}

/// One project and its live state.
pub(super) struct ProjectEntry {
    pub project: Project,
    /// Built at the last start; kept after a stop so the views show the last states.
    runner: Option<Arc<ProjectRunner>>,
    phase: Phase,
    progress: Option<String>,
    /// The install step a start is running now, counted from 1.
    install_step: Option<usize>,
    installs_finished_ms: Option<u64>,
    install_failed: Option<u32>,
    error: Option<String>,
    pub last_started_ms: Option<u64>,
    /// Set by Stop to end a running install.
    cancel: Arc<AtomicBool>,
    folder: FolderInfo,
    suggestion: Option<SuggestionView>,
    has_htaccess: bool,
    /// The URL rewriting in effect of a PHP project, as the last folder read found it
    /// (roadmap 37.7); `None` for Node.js and Bun projects.
    pub url_rewriting: Option<crate::project_check::url_rewriting::UrlRewritingInEffect>,
    /// Delete was asked while the project ran, or is being carried out: it is deleted once
    /// stopped, with what to do with its code folder (roadmap 39.6).
    pub delete_after_stop: Option<super::delete::PendingDelete>,
    /// The code folder is being moved to the Recycle Bin or deleted, or the Recycle Bin
    /// refused it (roadmap 39.6).
    pub code_removal: Option<crate::api::CodeRemoval>,
    /// Shells opened with Open terminal here, by process ID.
    pub terminal_pids: Vec<u32>,
    /// A dev server started from a terminal that serves the app port.
    pub terminal_process: Option<TerminalProcess>,
    /// A process from the project's terminal that listens on another port.
    pub wrong_port: Option<Port>,
    /// The framework read from `package.json` ("Next.js"), for Node and Bun projects.
    framework: Option<String>,
    /// The hints of design updates BX 6 the folder gave at its last read (roadmap 43.5); empty
    /// for Node.js and Bun projects.
    live_hints: Vec<crate::api::LiveHint>,
    /// The script that could build the CSS while the project runs, as the last folder read
    /// found it (design updates BX 5); `None` when there is none, On start runs it, or the
    /// project is not a PHP project or is a Laravel one.
    watch_script: Option<WatchScript>,
    /// An Xdebug download for this PHP build folder ended while the project was starting or
    /// stopping; the switch or restart is applied once it is idle again.
    pub xdebug_pending: Option<std::path::PathBuf>,
    /// While the start waits for linked instances: which ones, and since when.
    pub waiting: Option<super::links::LinkWait>,
    /// The linked instance that did not start, so the last start never reached the
    /// project's processes.
    pub failed_link: Option<String>,
    /// The project's `public/hot` file and whether its dev server answers.
    pub hot: super::vite_hot::HotCheck,
    /// The wait for the first HTTP answer after a start (roadmap 22.13).
    pub http: super::http_wait::HttpWatch,
    /// What the last project check found (roadmap 37.2).
    pub problems: Vec<crate::project_check::Problem>,
    /// The timeout port problem of the last start; cleared by the next start or stop.
    pub start_port: Option<crate::project_check::Problem>,
    /// Where the app's log ended when the last start began.
    pub start_log_offset: u64,
}

impl ProjectEntry {
    /// Creates the entry of a stopped project.
    ///
    /// * `project` - the saved project.
    pub fn new(project: Project) -> ProjectEntry {
        ProjectEntry {
            project,
            runner: None,
            phase: Phase::Idle,
            progress: None,
            install_step: None,
            installs_finished_ms: None,
            install_failed: None,
            error: None,
            last_started_ms: None,
            cancel: Arc::new(AtomicBool::new(false)),
            folder: FolderInfo::default(),
            suggestion: None,
            has_htaccess: false,
            url_rewriting: None,
            delete_after_stop: None,
            code_removal: None,
            terminal_pids: Vec::new(),
            terminal_process: None,
            wrong_port: None,
            framework: None,
            live_hints: Vec::new(),
            watch_script: None,
            xdebug_pending: None,
            waiting: None,
            failed_link: None,
            hot: Default::default(),
            http: Default::default(),
            problems: Vec::new(),
            start_port: None,
            start_log_offset: 0,
        }
    }

    /// Reads the project folder again: package.json, lockfile, .htaccess, the URL rewriting
    /// in effect and the suggested start command.
    pub fn read_folder(&mut self) {
        let folder = self.project.folder.clone();
        let detected = detect(&folder);
        let lockfile_name = match detected.package_manager {
            PackageManager::Npm => "package-lock.json",
            PackageManager::Pnpm => "pnpm-lock.yaml",
            PackageManager::Yarn => "yarn.lock",
            PackageManager::Bun => {
                if folder.join("bun.lock").is_file() {
                    "bun.lock"
                } else {
                    "bun.lockb"
                }
            }
        };
        let lockfile = if folder.join(lockfile_name).is_file() {
            Some(lockfile_name.to_owned())
        } else {
            None
        };
        let package: Option<Value> = std::fs::read_to_string(folder.join("package.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        let mut scripts = Vec::new();
        let mut engines_node = None;
        if let Some(package) = &package {
            scripts = detected.scripts.clone();
            engines_node = package["engines"]["node"].as_str().map(str::to_owned);
        }
        self.folder = FolderInfo {
            exists: folder.is_dir(),
            has_composer_json: detected.has_composer,
            has_package_json: detected.has_package_json,
            lockfile,
            package_manager: if detected.has_package_json {
                Some(detected.package_manager)
            } else {
                None
            },
            scripts,
            engines_node,
            wordpress: crate::wordpress::site_address(&self.project.web_root_path()),
        };
        self.framework = framework_name(&detected.dependencies).map(str::to_owned);
        self.suggestion = None;
        if let Runtime::Js(js) = &self.project.runtime
            && self.project.commands.processes.is_empty()
            && let Some(found) = suggest_command(&detected, js.engine == JsEngine::Bun)
        {
            self.suggestion = Some(SuggestionView {
                framework: self.framework.clone(),
                display_command: found.command.replace("{port}", &js.app_port.to_string()),
                command: found.command,
            });
        }
        self.has_htaccess = self.project.web_root_path().join(".htaccess").is_file();
        self.read_live_hints(&detected);
        self.url_rewriting = match &self.project.runtime {
            Runtime::Php(_) => {
                Some(crate::project_check::url_rewriting::url_rewriting_in_effect(&self.project))
            }
            Runtime::Js(_) => None,
        };
    }

    /// Returns the states of the project's services, in start order; empty before the
    /// first start.
    fn statuses(&self) -> Vec<ServiceStatus> {
        let mut list = Vec::new();
        if let Some(runner) = &self.runner {
            for (_, status) in runner.statuses() {
                list.push(status);
            }
        }
        list
    }

    /// Returns the place and PID of each php-cgi process that starts or runs; a project on
    /// PHP 5.6 or 7.0 has one per worker, other PHP projects one.
    pub(super) fn worker_pids(&self) -> Vec<(usize, u32)> {
        let Some(runner) = &self.runner else {
            return Vec::new();
        };
        let Some(cgi) = runner.services().first() else {
            return Vec::new();
        };
        let mut list = Vec::new();
        for (member, service) in cgi.service.members().iter().enumerate() {
            let status = service.status();
            let is_up = matches!(
                status.state.kind(),
                StateKind::Starting | StateKind::Running
            );
            if let (true, Some(pid)) = (is_up, status.pid) {
                list.push((member, pid));
            }
        }
        list
    }

    /// Marks the project as starting without starting anything, for tests of what a busy
    /// project refuses.
    #[cfg(test)]
    pub(super) fn pretend_starting(&mut self) {
        self.phase = Phase::Starting;
    }

    /// Returns whether the project is starting or any of its services is up.
    pub fn is_up(&self) -> bool {
        if matches!(self.phase, Phase::Starting | Phase::WaitingForLinks) {
            return true;
        }
        self.statuses().iter().any(|status| {
            matches!(
                status.state.kind(),
                StateKind::Starting | StateKind::Running
            )
        })
    }

    /// Returns whether the project's Nginx runs and nothing starts, stops or restarts, so it
    /// can take a reload of its config.
    pub(super) fn nginx_running(&self) -> bool {
        if self.phase != Phase::Idle {
            return false;
        }
        let Some(runner) = &self.runner else {
            return false;
        };
        runner.services().iter().any(|part| {
            part.name.starts_with("nginx ")
                && part.service.status().state.kind() == StateKind::Running
        })
    }

    /// Returns whether the dev server of a Node.js or Bun project ran past its start timeout
    /// without opening the app port.
    pub(super) fn app_port_timed_out(&self) -> bool {
        let Runtime::Js(js) = &self.project.runtime else {
            return false;
        };
        self.statuses().iter().any(|status| {
            matches!(
                &status.state,
                ServiceState::Crashed {
                    reason: crate::process::state::CrashReason::DidNotOpenPort { port },
                    ..
                } if *port == js.app_port
            )
        })
    }

    /// Returns whether a start or stop is going on.
    pub fn is_busy(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// Returns whether Delete moves or deletes the code folder now (roadmap 39.6).
    pub fn is_removing_code(&self) -> bool {
        matches!(
            self.code_removal,
            Some(crate::api::CodeRemoval::MovingToRecycleBin)
                | Some(crate::api::CodeRemoval::DeletingPermanently)
        )
    }

    /// Returns whether the start waits for the instances the project starts with.
    pub fn is_waiting_for_links(&self) -> bool {
        self.phase == Phase::WaitingForLinks
    }

    /// Begins a start that waits for linked instances before the project's processes.
    ///
    /// * `wait` - the instances it waits for.
    pub fn begin_link_wait(&mut self, wait: super::links::LinkWait) {
        self.phase = Phase::WaitingForLinks;
        self.progress = Some(wait.progress_line());
        self.waiting = Some(wait);
        // The processes of an earlier run have all ended (a start begins only then); their
        // states would show beside the waiting chips.
        self.runner = None;
        self.install_step = None;
        self.installs_finished_ms = None;
        self.install_failed = None;
        self.error = None;
        self.failed_link = None;
        self.last_started_ms = Some(now_ms());
        self.cancel = Arc::new(AtomicBool::new(false));
    }

    /// Ends the wait for linked instances; the project is idle again, and a start that goes
    /// on begins from there.
    pub fn end_link_wait(&mut self) {
        if self.phase == Phase::WaitingForLinks {
            self.phase = Phase::Idle;
        }
        self.waiting = None;
        self.progress = None;
    }

    /// Ends the wait because a linked instance did not start: the project shows Crashed with
    /// the message, and its processes were not started.
    ///
    /// * `instance` - the instance that did not start.
    /// * `message` - "mysql-8.0 did not start: <reason>".
    pub fn fail_link_wait(&mut self, instance: &str, message: String) {
        self.end_link_wait();
        self.error = Some(message);
        self.failed_link = Some(instance.to_owned());
    }

    /// Updates the progress line of the wait ("Waiting for mysql-8.4…").
    pub fn refresh_wait_progress(&mut self) {
        if let Some(wait) = &self.waiting {
            self.progress = Some(wait.progress_line());
        }
    }

    /// Marks the project as starting (`true`) or stopping, for tests of what waits for it.
    #[cfg(test)]
    pub fn set_busy_for_test(&mut self, starting: bool) {
        self.phase = if starting {
            Phase::Starting
        } else {
            Phase::Stopping
        };
    }

    /// Reads what live reload shows from the folder (roadmap 43.5): the hints of design updates
    /// BX 6 and the watch script of BX 5. A Node.js or Bun project has neither, and a Laravel
    /// project has no watch script (its owner runs Vite himself).
    ///
    /// * `detected` - what [`detect`] found in the project folder.
    fn read_live_hints(&mut self, detected: &crate::templates::detect::Detected) {
        self.live_hints = Vec::new();
        self.watch_script = None;
        if !matches!(self.project.runtime, Runtime::Php(_)) {
            return;
        }
        self.live_hints = crate::live::hints::folder_hints(&self.project.web_root_path());
        if self.project.template == crate::project::Template::Laravel {
            return;
        }
        let Some(found) = watch_script(detected) else {
            return;
        };
        let already_runs = self
            .project
            .commands
            .processes
            .iter()
            .any(|process| runs_script(&process.command, &found.script));
        if !already_runs {
            self.watch_script = Some(found);
        }
    }

    /// Reads the folder hints again, without the rest of the folder.
    ///
    /// Returns whether they changed.
    pub(super) fn refresh_live_hints(&mut self) -> bool {
        if !matches!(self.project.runtime, Runtime::Php(_)) {
            return false;
        }
        let hints = crate::live::hints::folder_hints(&self.project.web_root_path());
        let changed = hints != self.live_hints;
        self.live_hints = hints;
        changed
    }

    /// Returns the hints the folder gave at its last read (design updates BX 6).
    pub(super) fn live_hints(&self) -> Vec<crate::api::LiveHint> {
        self.live_hints.clone()
    }

    /// Returns the watch script bar of the Behaviour tab (design updates BX 5), or `None`.
    pub(super) fn watch_script_offer(&self) -> Option<crate::api::WatchScriptOffer> {
        let found = self.watch_script.as_ref()?;
        let has_node = matches!(&self.project.runtime, Runtime::Php(php) if php.node.is_some());
        Some(crate::api::WatchScriptOffer {
            script: found.script.clone(),
            command: found.command.clone(),
            has_node,
        })
    }

    /// Returns the watch script found at the last folder read, for the command that adds it.
    pub(super) fn found_watch_script(&self) -> Option<WatchScript> {
        self.watch_script.clone()
    }

    /// Returns the suggested start command (with `{port}` in it), if there is one.
    pub fn suggested_command(&self) -> Option<String> {
        self.suggestion
            .as_ref()
            .map(|suggestion| suggestion.command.clone())
    }

    /// Returns the runner when a service of the project may be up, for the shutdown.
    pub fn runner_if_up(&self) -> Option<Arc<ProjectRunner>> {
        if self.is_up() || self.phase == Phase::Stopping {
            self.runner.clone()
        } else {
            None
        }
    }

    /// Ends a running install of a start that is still going.
    pub fn cancel_start(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// A short text that changes when the project's state changes.
    pub fn signature(&self) -> String {
        let mut text = format!(
            "{:?}{:?}{:?}{:?}{:?}",
            self.phase, self.progress, self.terminal_process, self.wrong_port, self.http.state
        );
        for status in self.statuses() {
            text.push_str(&format!(
                "{:?}{}{:?}",
                status.state.kind(),
                status.generation,
                status.pid
            ));
        }
        text
    }

    /// Returns the project's status from its own state, as the list shows it apart from a
    /// place in the start order.
    pub(super) fn current_status(&self) -> ProjectStatus {
        self.status(&self.statuses())
    }

    /// Returns the project's status as the list shows it.
    ///
    /// * `statuses` - its services' states.
    fn status(&self, statuses: &[ServiceStatus]) -> ProjectStatus {
        match self.phase {
            Phase::Starting | Phase::Restarting | Phase::WaitingForLinks => {
                return ProjectStatus::Starting;
            }
            Phase::Stopping => return ProjectStatus::Stopping,
            Phase::Idle => {}
        }
        let kinds: Vec<StateKind> = statuses.iter().map(|status| status.state.kind()).collect();
        if kinds.contains(&StateKind::Crashed) || self.error.is_some() {
            return ProjectStatus::Crashed;
        }
        if !kinds.is_empty() && kinds.iter().all(|kind| *kind == StateKind::Running) {
            // Starting until the address answers HTTP (roadmap 22.13).
            if self.http.is_waiting() {
                return ProjectStatus::Starting;
            }
            return ProjectStatus::Running;
        }
        if kinds.contains(&StateKind::Starting) {
            return ProjectStatus::Starting;
        }
        if kinds.contains(&StateKind::Stopping) {
            return ProjectStatus::Stopping;
        }
        if self.terminal_process.is_some() {
            return ProjectStatus::InTerminal;
        }
        let not_set_up = matches!(self.project.runtime, Runtime::Js(_))
            && self.project.commands.processes.is_empty();
        if not_set_up {
            ProjectStatus::NotSetUp
        } else {
            ProjectStatus::Stopped
        }
    }
}

/// One process of a project as the views show it, known without starting it.
struct ProcessDefinition {
    key: String,
    label: String,
    prefix: String,
    kind: ProcessKind,
    port: Option<Port>,
    /// The last port of a range: php-cgi of PHP 5.6 and 7.0, one process per worker.
    last_port: Option<Port>,
    workers: Option<u16>,
    /// Log files and their tab labels; the first is the main one.
    logs: Vec<(PathBuf, String)>,
}

/// Lists a project's services in start order: php-cgi and the web server for PHP, then its
/// own processes. The same order as [`ProjectRunner`] builds them.
///
/// * `project` - the project.
/// * `logs` - its log folder.
fn definitions(project: &Project, logs: &Path, bin: &Path) -> Vec<ProcessDefinition> {
    let project = &project.with_versions(bin);
    let mut list = Vec::new();
    let mut dev_server_port = None;
    let mut command_port = project.backend_port();
    match &project.runtime {
        Runtime::Php(php) => {
            let ports = crate::services::php_cgi::worker_ports(php, &php.php);
            let last_port = match ports.last() {
                Some(last) if ports.len() >= 2 => Some(*last),
                _ => None,
            };
            list.push(ProcessDefinition {
                key: "php-cgi".to_owned(),
                label: format!("php-cgi {}", php.php),
                prefix: "php".to_owned(),
                kind: ProcessKind::FastCgi,
                port: Some(php.fastcgi_port),
                last_port,
                workers: Some(php.workers),
                logs: vec![
                    (logs.join("php-error.log"), "php-error.log".to_owned()),
                    (logs.join("php-console.log"), "php-console.log".to_owned()),
                ],
            });
            let (key, files): (&str, [&str; 3]) = match php.web_server.kind {
                WebServerKind::Apache => (
                    "apache",
                    [
                        "apache-error.log",
                        "apache-access.log",
                        "apache-console.log",
                    ],
                ),
                WebServerKind::Nginx => ("nginx", ["error.log", "access.log", "nginx-console.log"]),
            };
            let mut server_logs = Vec::new();
            for file in files {
                server_logs.push((logs.join(file), file.to_owned()));
            }
            list.push(ProcessDefinition {
                key: key.to_owned(),
                label: format!("{key} {}", php.web_server.version),
                prefix: key.to_owned(),
                kind: ProcessKind::WebServer,
                port: Some(php.backend_port),
                last_port: None,
                workers: None,
                logs: server_logs,
            });
        }
        Runtime::Js(js) => {
            dev_server_port = Some(js.app_port);
            command_port = js.app_port;
        }
    }
    for (index, command) in project.commands.processes.iter().enumerate() {
        let is_dev_server = index == 0 && dev_server_port.is_some();
        let file = if is_dev_server {
            "app".to_owned()
        } else {
            safe_file_name(&command.name)
        };
        let key = if is_dev_server {
            "app".to_owned()
        } else {
            command.name.clone()
        };
        let label = command.command.replace("{port}", &command_port.to_string());
        list.push(ProcessDefinition {
            key,
            label,
            prefix: command.name.clone(),
            kind: ProcessKind::App,
            port: if is_dev_server { dev_server_port } else { None },
            last_port: None,
            workers: None,
            logs: vec![(logs.join(format!("{file}.log")), format!("{file}.log"))],
        });
    }
    list
}

/// Returns the key a process is recorded under in `run\processes.json`: the process key for
/// the first (or only) process, "php-cgi:2" and on for the other php-cgi workers of PHP 5.6
/// and 7.0.
///
/// * `key` - the process key ("php-cgi").
/// * `member` - the worker's place, from 0.
pub(super) fn worker_key(key: &str, member: usize) -> String {
    if member == 0 {
        key.to_owned()
    } else {
        format!("{key}:{}", member + 1)
    }
}

/// Turns a service state into the state the UI shows.
///
/// * `state` - the supervisor's state.
pub(super) fn process_state(state: &ServiceState) -> ProcessState {
    match state {
        ServiceState::Stopped => ProcessState::Stopped,
        ServiceState::Starting => ProcessState::Starting,
        ServiceState::Running => ProcessState::Running,
        ServiceState::Stopping { .. } => ProcessState::Stopping,
        ServiceState::Crashed {
            reason,
            exit_code,
            will_restart,
            ..
        } => ProcessState::Crashed {
            reason: reason.to_string(),
            exit_code: *exit_code,
            will_restart: *will_restart,
        },
    }
}

/// Returns the key of an install step ("install-npm").
///
/// * `install` - the step.
fn install_key(install: &PlannedInstall) -> String {
    let first = install.label.split_whitespace().next().unwrap_or("deps");
    format!("install-{first}")
}

impl Core {
    /// Finds a project.
    ///
    /// * `name` - its name.
    pub(super) fn project_index(&self, name: &ProjectId) -> Option<usize> {
        self.projects
            .iter()
            .position(|entry| &entry.project.name == name)
    }

    /// Starts a project on a worker thread: installs, then every service in order.
    ///
    /// * `name` - the project.
    pub(super) fn start_project(&mut self, name: &ProjectId) {
        // A start takes it out of the start queue (roadmap milestone 40).
        self.dequeue_project(name);
        if self.refuses_start_while_closing(name.as_str()) {
            return;
        }
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.projects[index].phase != Phase::Idle || self.projects[index].is_up() {
            return;
        }
        // A Delete moves its code folder away now (roadmap 39.6).
        if self.projects[index].is_removing_code() {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} is being deleted, so it cannot start."),
            );
            return;
        }
        // A start ends the wait for a permanent delete after the Recycle Bin refused.
        self.projects[index].code_removal = None;
        // The project check runs before the start sequence and never stops it (roadmap 37.2).
        self.projects[index].start_port = None;
        // The folder is read again first, with the web root's `.htaccess`, which no watch
        // follows (roadmap 39.7).
        self.reread_folder(index);
        self.check_project_at(index);
        // A project with Xdebug on whose PHP build lost or never had the DLL gets it now; it
        // restarts with Xdebug once the download is done.
        self.ensure_xdebug_dll(name);
        if let Some(process) = &self.projects[index].terminal_process {
            let text = format!(
                "{name} is already running in a terminal ({} PID {}). Stop it with Stop… first.",
                process.image, process.pid
            );
            self.notify(NoticeLevel::Warning, text);
            return;
        }
        // The project's address goes through the Web proxy (design updates AR).
        self.start_proxy_with_project();
        if self.wait_for_links(index) {
            return;
        }
        self.start_project_processes(name);
    }

    /// Starts a project's own processes on a worker thread: installs, then every service in
    /// order. The instances it starts with run already, or it has none.
    ///
    /// * `name` - the project.
    pub(super) fn start_project_processes(&mut self, name: &ProjectId) {
        if self.refuses_start_while_closing(name.as_str()) {
            return;
        }
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.projects[index].phase != Phase::Idle {
            return;
        }
        let clock = self.clock();
        let prepared = ProjectRunner::prepare(
            &self.paths,
            &self.settings,
            &self.projects[index].project,
            clock,
        );
        let runner = match prepared {
            Ok(runner) => Arc::new(runner),
            Err(error) => {
                let message = error.to_string();
                self.projects[index].error = Some(message.clone());
                self.notify(
                    NoticeLevel::Error,
                    format!("{name} did not start. {message}"),
                );
                return;
            }
        };
        for (path, kind) in runner.watched_logs() {
            self.log_watcher.watch(path, runner.rotation_for(kind));
        }
        self.mark_start_log(index);
        let cancel = Arc::new(AtomicBool::new(false));
        let entry = &mut self.projects[index];
        entry.runner = Some(Arc::clone(&runner));
        entry.phase = Phase::Starting;
        // The status word and the process chips already say it starts; only install steps get a
        // progress line.
        entry.progress = None;
        entry.install_step = None;
        entry.installs_finished_ms = None;
        entry.install_failed = None;
        entry.error = None;
        entry.failed_link = None;
        entry.last_started_ms = Some(now_ms());
        entry.cancel = Arc::clone(&cancel);
        let events = self.events.clone();
        let id = name.clone();
        std::thread::spawn(move || {
            let mut progress = |step: StartStep| {
                let _ = events.send(Event::ProjectProgress {
                    name: id.clone(),
                    step,
                });
            };
            let result = runner.start(&mut progress, &cancel);
            let result = result.map_err(|error| {
                let install_exit = match &error {
                    RunError::InstallFailed { code, .. } => Some(*code),
                    _ => None,
                };
                StartFailure {
                    message: error.to_string(),
                    install_exit,
                }
            });
            let _ = events.send(Event::ProjectStarted { name: id, result });
        });
    }

    /// Stops a project on a worker thread; a running install is cancelled.
    ///
    /// * `name` - the project.
    /// * `then_start` - start it again afterwards (Restart).
    pub(super) fn stop_project(&mut self, name: &ProjectId, then_start: bool) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        // Stop of a project that waits for its turn to start: it does not start.
        if self.dequeue_project(name)
            && !then_start
            && self.projects[index].phase == Phase::Idle
            && !self.projects[index].is_up()
        {
            self.save_running();
            return;
        }
        let entry = &mut self.projects[index];
        if entry.phase == Phase::Stopping {
            return;
        }
        entry.cancel.store(true, Ordering::SeqCst);
        entry.error = None;
        entry.failed_link = None;
        entry.start_port = None;
        entry.http.end();
        if entry.phase == Phase::WaitingForLinks {
            // Nothing of the project runs yet; the linked instances keep running or starting.
            entry.end_link_wait();
            if entry.delete_after_stop.is_some() {
                self.finish_delete(name);
            } else if then_start {
                self.start_project(name);
            } else {
                self.save_running();
            }
            return;
        }
        let Some(runner) = entry.runner.clone() else {
            if then_start {
                self.start_project(name);
            }
            return;
        };
        entry.phase = Phase::Stopping;
        entry.progress = None;
        let events = self.events.clone();
        let id = name.clone();
        std::thread::spawn(move || {
            runner.stop();
            let _ = events.send(Event::ProjectStopped {
                name: id,
                then_start,
            });
        });
    }

    /// Restarts a project: stop, then start with freshly written config.
    ///
    /// * `name` - the project.
    pub(super) fn restart_project(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.projects[index].phase == Phase::Idle && self.projects[index].runner.is_some() {
            self.stop_project(name, true);
        } else {
            self.start_project(name);
        }
    }

    /// Starts a project whose page was loaded through the Web proxy's start page (roadmap
    /// 40.3, design updates BL 5, 9): a Crashed project starts again as Restart does; any
    /// other goes through Start, which starts a Stopped or waiting one at once and leaves a
    /// Starting or Running one alone. Linked instances that run or start already are shared,
    /// never started twice (BL 12). Nothing opens the browser here.
    ///
    /// * `name` - the project.
    pub(super) fn start_from_browser(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &self.projects[index];
        let crashed = entry.phase == Phase::Idle
            && entry.status(&entry.statuses()) == crate::api::ProjectStatus::Crashed;
        if crashed {
            self.restart_project(name);
        } else {
            self.start_project(name);
        }
    }

    /// Restarts what a saved change affects: only the changed processes when the project
    /// runs and can keep the others, or else the whole project.
    ///
    /// * `name` - the project, already saved with the change.
    ///
    /// Returns the text of the "saved" toast.
    pub(super) fn restart_after_save(&mut self, name: &ProjectId) -> String {
        let Some(index) = self.project_index(name) else {
            return format!("{name} saved.");
        };
        let old = match &self.projects[index].runner {
            Some(runner) if self.projects[index].phase == Phase::Idle => Arc::clone(runner),
            _ => {
                self.stop_project(name, true);
                return format!("{name} saved and restarting.");
            }
        };
        let before = old.read_inputs();
        let prepared = ProjectRunner::prepare(
            &self.paths,
            &self.settings,
            &self.projects[index].project,
            self.clock(),
        );
        // A runner that cannot be prepared restarts as a whole; the start reports why.
        let Ok(mut runner) = prepared else {
            self.stop_project(name, true);
            return format!("{name} saved and restarting.");
        };
        let Some(positions) = runner.take_over(&old, &before) else {
            self.stop_project(name, true);
            return format!("{name} saved and restarting.");
        };
        let mut old_parts = Vec::new();
        let mut labels = Vec::new();
        for position in &positions {
            old_parts.push(Arc::clone(&old.services()[*position].service));
            labels.push(runner.services()[*position].name.clone());
        }
        for (path, _) in old.watched_logs() {
            self.log_watcher.unwatch(path);
        }
        for (path, kind) in runner.watched_logs() {
            self.log_watcher.watch(path, runner.rotation_for(kind));
        }
        let runner = Arc::new(runner);
        let entry = &mut self.projects[index];
        entry.runner = Some(Arc::clone(&runner));
        if positions.is_empty() {
            return format!("{name} saved.");
        }
        let list = labels.join(", ");
        entry.phase = Phase::Restarting;
        entry.progress = None;
        entry.error = None;
        let events = self.events.clone();
        let id = name.clone();
        std::thread::spawn(move || {
            let result = runner
                .restart_parts(&old_parts, &positions)
                .map_err(|error| error.to_string());
            let _ = events.send(Event::ProjectPartsRestarted { name: id, result });
        });
        format!("{name} saved; restarting {list}.")
    }

    /// Applies the end of a restart after a saved change.
    ///
    /// * `name` - the project.
    /// * `result` - `Err` with the reason when a process did not start.
    pub(super) fn on_project_parts_restarted(
        &mut self,
        name: &ProjectId,
        result: Result<(), String>,
    ) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &mut self.projects[index];
        if entry.phase == Phase::Restarting {
            entry.phase = Phase::Idle;
            entry.progress = None;
        }
        if let Err(message) = result {
            self.notify(
                NoticeLevel::Error,
                format!("{name} is not fully running. {message}"),
            );
        }
        self.save_running();
        self.apply_pending_xdebug(name);
    }

    /// Takes over the running processes of a project left from the last session
    /// (Re-attach). Its processes that are gone start again.
    ///
    /// * `name` - the project.
    /// * `pids` - the process key and PID of each process left running.
    ///
    /// Returns why the project could not be taken over.
    pub(super) fn reattach_project(
        &mut self,
        name: &ProjectId,
        pids: &[(String, u32)],
    ) -> Result<(), String> {
        let Some(index) = self.project_index(name) else {
            return Err(format!("{name} is not a project any more."));
        };
        if self.projects[index].phase != Phase::Idle || self.projects[index].is_up() {
            return Err(format!("{name} runs already."));
        }
        let runner = ProjectRunner::prepare(
            &self.paths,
            &self.settings,
            &self.projects[index].project,
            self.clock(),
        )
        .map_err(|error| error.to_string())?;
        let logs = self.paths.project_logs(name.as_str());
        let mut keys = Vec::new();
        for definition in definitions(&self.projects[index].project, &logs, &self.paths.bin()) {
            keys.push(definition.key);
        }
        let mut adopted: Vec<u32> = Vec::new();
        let mut missing = Vec::new();
        for (position, part) in runner.services().iter().enumerate() {
            let Some(key) = keys.get(position) else {
                missing.push(position);
                continue;
            };
            // One php-cgi per worker (PHP 5.6 and 7.0): each was recorded with its own key.
            let mut all_adopted = true;
            for member in 0..part.service.members().len() {
                let member_key = worker_key(key, member);
                let recorded = pids
                    .iter()
                    .find(|(process, _)| *process == member_key)
                    .map(|(_, pid)| *pid);
                match recorded {
                    Some(pid) if part.service.adopt_member(member, pid).is_ok() => {
                        adopted.push(pid);
                    }
                    _ => all_adopted = false,
                }
            }
            if !all_adopted {
                missing.push(position);
            }
        }
        // Processes that could not be taken over would block the ports of their restart.
        let mut to_end = Vec::new();
        for (_, pid) in pids {
            if !adopted.contains(pid) {
                to_end.push(*pid);
            }
        }
        if adopted.is_empty() {
            for pid in to_end {
                super::reattach::end_tree(pid);
            }
            return Err(format!(
                "None of the processes of {name} could be taken over."
            ));
        }
        for (path, kind) in runner.watched_logs() {
            self.log_watcher.watch(path, runner.rotation_for(kind));
        }
        let runner = Arc::new(runner);
        let entry = &mut self.projects[index];
        entry.runner = Some(Arc::clone(&runner));
        entry.error = None;
        entry.last_started_ms = Some(now_ms());
        if !missing.is_empty() {
            let mut labels = Vec::new();
            for position in &missing {
                labels.push(runner.services()[*position].name.clone());
            }
            entry.phase = Phase::Restarting;
            entry.progress = None;
            let events = self.events.clone();
            let id = name.clone();
            std::thread::spawn(move || {
                for pid in to_end {
                    super::reattach::end_tree(pid);
                }
                let result = runner
                    .restart_parts(&[], &missing)
                    .map_err(|error| error.to_string());
                let _ = events.send(Event::ProjectPartsRestarted { name: id, result });
            });
        }
        self.save_running();
        Ok(())
    }

    /// Restarts one service of a running project.
    ///
    /// * `name` - the project.
    /// * `key` - the process key ("php-cgi", "nginx", "app", "queue").
    pub(super) fn restart_process(&mut self, name: &ProjectId, key: &str) {
        if self.refuses_start_while_closing(name.as_str()) {
            return;
        }
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &self.projects[index];
        let Some(runner) = entry.runner.clone() else {
            return;
        };
        let logs = self.paths.project_logs(name.as_str());
        let Some(position) = definitions(&entry.project, &logs, &self.paths.bin())
            .iter()
            .position(|definition| definition.key == key)
        else {
            return;
        };
        let Some(part) = runner.services().get(position) else {
            return;
        };
        let service = Arc::clone(&part.service);
        std::thread::spawn(move || {
            let _ = service.restart();
        });
    }

    /// Brings the console window of a process that runs in its own window to the front.
    ///
    /// * `name` - the project.
    /// * `key` - the process key.
    pub(super) fn bring_window_to_front(&mut self, name: &ProjectId, key: &str) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &self.projects[index];
        let Some(runner) = entry.runner.clone() else {
            return;
        };
        let logs = self.paths.project_logs(name.as_str());
        let Some(position) = definitions(&entry.project, &logs, &self.paths.bin())
            .iter()
            .position(|definition| definition.key == key)
        else {
            return;
        };
        let Some(part) = runner.services().get(position) else {
            return;
        };
        let Some(shell_pid) = part.service.status().pid else {
            return;
        };
        let processes = process_list().unwrap_or_default();
        let pids = tree_to_stop(shell_pid, &processes);
        if !bring_window_to_front(&pids) {
            let text = format!(
                "Cannot find the window of {key}. It may be a tab in Windows Terminal; switch to it there."
            );
            self.notify(NoticeLevel::Warning, text);
        }
    }

    /// Applies a progress report of a start.
    ///
    /// * `name` - the project.
    /// * `step` - what the start does now.
    pub(super) fn on_project_progress(&mut self, name: &ProjectId, step: StartStep) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &mut self.projects[index];
        match step {
            StartStep::Installing { step, total, label } => {
                entry.install_step = Some(step);
                entry.progress = Some(format!("Step {step} of {total} · {label}"));
            }
            StartStep::Starting { .. } => {
                if entry.install_step.is_some() && entry.installs_finished_ms.is_none() {
                    entry.installs_finished_ms = Some(now_ms());
                }
                entry.install_step = None;
                entry.progress = None;
            }
        }
    }

    /// Applies the end of a start.
    ///
    /// * `name` - the project.
    /// * `result` - what the start reported.
    pub(super) fn on_project_started(
        &mut self,
        name: &ProjectId,
        result: Result<StartOutcome, StartFailure>,
    ) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let stop_was_asked = self.projects[index].cancel.load(Ordering::SeqCst);
        let mut begin_http_wait = false;
        let entry = &mut self.projects[index];
        if entry.phase == Phase::Starting {
            entry.phase = Phase::Idle;
        }
        entry.progress = None;
        match result {
            Ok(outcome) => {
                if entry.install_step.is_some() || entry.installs_finished_ms.is_none() {
                    entry.installs_finished_ms = Some(now_ms());
                }
                entry.install_step = None;
                begin_http_wait = !stop_was_asked;
                if outcome.reinstalled && entry.project.needs_reinstall {
                    entry.project.needs_reinstall = false;
                    let project = entry.project.clone();
                    if let Err(error) = project::save(self.paths.data(), &project) {
                        self.notify(NoticeLevel::Warning, error.to_string());
                    }
                }
            }
            Err(failure) => {
                if stop_was_asked {
                    entry.install_step = None;
                } else {
                    entry.install_failed = failure.install_exit;
                    entry.error = Some(failure.message.clone());
                    self.notify(
                        NoticeLevel::Error,
                        format!("{name} did not start. {}", failure.message),
                    );
                }
            }
        }
        // A Stop that came while services were still starting: stop what came up since.
        if stop_was_asked && let Some(runner) = self.projects[index].runner.clone() {
            std::thread::spawn(move || runner.stop());
        }
        if begin_http_wait {
            self.begin_http_wait(index);
        } else if !stop_was_asked && self.projects[index].app_port_timed_out() {
            self.find_start_port(index);
        }
        self.save_running();
        self.apply_pending_xdebug(name);
    }

    /// Applies the end of a stop.
    ///
    /// * `name` - the project.
    /// * `then_start` - start it again (Restart).
    pub(super) fn on_project_stopped(&mut self, name: &ProjectId, then_start: bool) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &mut self.projects[index];
        entry.phase = Phase::Idle;
        entry.http.end();
        if let Some(runner) = &entry.runner {
            for (path, _) in runner.watched_logs() {
                self.log_watcher.unwatch(path);
            }
        }
        if !then_start {
            self.stop_share_with_project(name);
        }
        if self.projects[index].delete_after_stop.is_none() {
            // Before a restart's start, so the start already loads Xdebug.
            self.apply_pending_xdebug(name);
        }
        if self.projects[index].delete_after_stop.is_some() {
            self.finish_delete(name);
        } else if then_start {
            self.start_project(name);
        } else {
            self.save_running();
        }
    }

    /// Builds the view of one project.
    ///
    /// * `index` - its place in the list.
    pub(super) fn project_view(&mut self, index: usize) -> ProjectView {
        let log_folder = self
            .paths
            .project_logs(self.projects[index].project.name.as_str());
        let entry = &self.projects[index];
        let runner = entry.runner.clone();
        let statuses = entry.statuses();
        let mut status = entry.status(&statuses);
        // A project that waits for its turn in the start order shows as Starting (roadmap
        // milestone 40).
        if entry.phase == Phase::Idle && self.project_queued(&entry.project.name) {
            status = ProjectStatus::Starting;
        }
        let definitions = definitions(&entry.project, &log_folder, &self.paths.bin());
        let installs: Vec<PlannedInstall> = match &entry.runner {
            Some(runner) => runner.planned_installs().to_vec(),
            None => Vec::new(),
        };
        let phase = entry.phase;
        let install_step = entry.install_step;
        let installs_finished_ms = entry.installs_finished_ms;
        let install_failed = entry.install_failed;
        let started_ms = entry.last_started_ms;
        let waiting_for = entry
            .waiting
            .as_ref()
            .and_then(|wait| wait.current().map(str::to_owned));
        let local_url = match (&entry.runner, status) {
            (Some(runner), ProjectStatus::Running)
                if matches!(entry.project.runtime, Runtime::Js(_)) =>
            {
                runner.local_url()
            }
            _ => None,
        };
        let newer_installed = self.newer_installed(&entry.project);

        let mut processes = Vec::new();
        let mut previous_label = String::new();
        for (position, install) in installs.iter().enumerate() {
            let number = position + 1;
            let state = if install_failed.is_some() && install_step == Some(number) {
                ProcessState::Failed {
                    exit_code: install_failed.unwrap_or(1),
                }
            } else if let Some(step) = install_step.filter(|_| phase == Phase::Starting) {
                if number < step {
                    ProcessState::Done { at_ms: now_ms() }
                } else if number == step {
                    ProcessState::Starting
                } else {
                    ProcessState::Waiting {
                        on: previous_label.clone(),
                    }
                }
            } else if let Some(at_ms) = installs_finished_ms {
                ProcessState::Done { at_ms }
            } else {
                ProcessState::Waiting {
                    on: previous_label.clone(),
                }
            };
            let install_log = log_folder.join("install.log");
            let logs = vec![self.log_file(&install_log, "install.log")];
            processes.push(ProcessView {
                key: install_key(install),
                label: install.label.clone(),
                prefix: install_key(install)
                    .trim_start_matches("install-")
                    .to_owned(),
                kind: ProcessKind::Install,
                state,
                port: None,
                last_port: None,
                pid: None,
                workers: None,
                restarts_used: 0,
                started_ms,
                terminal_window: None,
                logs,
                hint: None,
            });
            previous_label = install.label.clone();
        }
        for (position, definition) in definitions.iter().enumerate() {
            let service_status = statuses.get(position);
            let mut state = match service_status {
                Some(found) => process_state(&found.state),
                None => ProcessState::Stopped,
            };
            if phase == Phase::Starting && state == ProcessState::Stopped {
                state = ProcessState::Waiting {
                    on: previous_label.clone(),
                };
            }
            if phase == Phase::WaitingForLinks
                && let Some(instance) = &waiting_for
            {
                state = ProcessState::Waiting {
                    on: instance.clone(),
                };
            }
            let pid = match service_status {
                Some(found) if state.is_up() || state == ProcessState::Stopping => found.pid,
                _ => None,
            };
            let mut logs = Vec::new();
            for (path, label) in &definition.logs {
                logs.push(self.log_file(path, label));
            }
            let window_open = state.is_up() || matches!(state, ProcessState::Crashed { .. });
            let terminal_window = match (&runner, service_status) {
                (Some(runner), Some(found)) if window_open => runner
                    .services()
                    .get(position)
                    .and_then(|part| part.service.spec().terminal.clone())
                    .zip(found.pid)
                    .map(|(terminal, shell_pid)| TerminalWindow {
                        title: terminal.title,
                        shell: terminal.shell,
                        shell_pid,
                    }),
                _ => None,
            };
            if terminal_window.is_some() {
                logs.clear();
            }
            processes.push(ProcessView {
                key: definition.key.clone(),
                label: definition.label.clone(),
                prefix: definition.prefix.clone(),
                kind: definition.kind,
                state: state.clone(),
                port: definition.port,
                last_port: definition.last_port,
                pid,
                workers: definition.workers,
                restarts_used: 0,
                started_ms: if state.is_up() { started_ms } else { None },
                terminal_window,
                logs,
                hint: None,
            });
            previous_label = definition.label.clone();
        }
        self.add_hints(index, &mut processes);
        let entry = &self.projects[index];
        let http = match status {
            ProjectStatus::Starting | ProjectStatus::Running => entry.http.state.clone(),
            _ => HttpCheck::Done,
        };
        let progress = match (&http, status) {
            (HttpCheck::Waiting { url, .. }, ProjectStatus::Starting)
                if entry.progress.is_none() =>
            {
                Some(format!("Waiting for {url} to answer"))
            }
            _ => entry.progress.clone(),
        };
        ProjectView {
            project: entry.project.clone(),
            status,
            processes,
            error: entry.error.clone(),
            progress,
            suggestion: entry.suggestion.clone(),
            terminal_process: entry.terminal_process.clone(),
            warning: entry
                .wrong_port
                .map(|listening| crate::api::ProjectWarning::WrongPort {
                    listening,
                    expected: entry.project.backend_port(),
                })
                .or(entry
                    .hot
                    .stale
                    .then_some(crate::api::ProjectWarning::StaleViteHot)),
            local_url,
            last_started_ms: entry.last_started_ms,
            busy: entry.phase != Phase::Idle || entry.is_removing_code(),
            log_folder,
            framework: match &entry.project.runtime {
                Runtime::Js(_) => entry.framework.clone(),
                Runtime::Php(_) => None,
            },
            folder_info: entry.folder.clone(),
            newer_installed,
            has_htaccess: entry.has_htaccess,
            url_rewriting: entry.url_rewriting.clone(),
            share: self.share_view(&entry.project.name),
            missing_builds: crate::api::missing_builds(
                &self.installed,
                self.catalog.all(),
                &entry.project,
            ),
            vite_hot: entry.project.template == crate::project::Template::Laravel
                && entry.project.folder.join("public").join("hot").is_file(),
            waiting_for,
            failed_link: entry.failed_link.clone(),
            http,
            problems: super::project_check::view_problems(
                &entry.problems,
                entry.start_port.as_ref(),
            ),
            code_removal: entry.code_removal.clone(),
            live: self.live_view(index, status),
        }
    }

    /// Returns the log file PenDevo writes its own lines about a project's start in: the dev
    /// server's log of a Node.js or Bun project, the web server's console log of a PHP one.
    ///
    /// * `index` - the project's place in the list.
    pub(super) fn own_line_log(&self, index: usize) -> Option<PathBuf> {
        let project = &self.projects[index].project;
        let logs = self.paths.project_logs(project.name.as_str());
        let definitions = definitions(project, &logs, &self.paths.bin());
        let (kind, last) = match project.runtime {
            Runtime::Js(_) => (ProcessKind::App, false),
            Runtime::Php(_) => (ProcessKind::WebServer, true),
        };
        let definition = definitions
            .iter()
            .find(|definition| definition.kind == kind)?;
        let file = if last {
            definition.logs.last()
        } else {
            definition.logs.first()
        };
        file.map(|(path, _)| path.clone())
    }

    /// Fills the Hint box of each process from the newest lines of its log.
    ///
    /// * `index` - the project.
    /// * `processes` - the project's processes, as built for the view.
    fn add_hints(&self, index: usize, processes: &mut [ProcessView]) {
        let project = &self.projects[index].project;
        let mut domains = Vec::new();
        for entry in &self.projects {
            let port = entry.project.backend_port().0;
            let mut names = vec![entry.project.domain.to_ascii_lowercase()];
            for alias in &entry.project.aliases {
                names.push(alias.to_ascii_lowercase());
            }
            // The proxy answers the .localhost twins too.
            for name in crate::domains::names_with_twins(&names) {
                domains.push((name, port));
            }
        }
        let is_node = matches!(
            &project.runtime,
            Runtime::Js(js) if js.engine == crate::project::JsEngine::Node
        );
        let node_preload = if is_node && project.node.resolve_localhost {
            let preload = self.paths.data().join("lib").join("pendevo-dns.cjs");
            let slashed = preload.to_string_lossy().replace('\\', "/");
            Some(format!("--require \"{slashed}\""))
        } else {
            None
        };
        let base = HintContext {
            mysql_ports: self
                .instances
                .iter()
                .filter(|entry| entry.instance.engine.is_mysql_family())
                .map(|entry| entry.instance.port.0)
                .collect(),
            domains,
            node_preload: None,
            resumed_ms: self.resumed_ms,
            suffixes: crate::runtime::project::dns_suffixes(&self.settings.proxy.domain_suffix)
                .split(',')
                .map(str::to_owned)
                .collect(),
            failed_install: false,
        };
        for process in processes.iter_mut() {
            if process.logs.is_empty() {
                continue;
            }
            let mut texts: Vec<(u64, String)> = Vec::new();
            for log in &process.logs {
                let buffer = crate::sync::lock(&log.buffer);
                let lines = buffer.lines();
                let start = lines.len().saturating_sub(LINES_SEARCHED);
                for line in lines.iter().skip(start) {
                    texts.push((line.time_ms, line.line.text()));
                }
            }
            texts.sort_by_key(|(time_ms, _)| *time_ms);
            let lines: Vec<HintLine> = texts
                .iter()
                .map(|(time_ms, text)| HintLine {
                    time_ms: *time_ms,
                    text: text.as_str(),
                })
                .collect();
            let context = HintContext {
                node_preload: if process.kind == ProcessKind::App {
                    node_preload.clone()
                } else {
                    None
                },
                failed_install: process.kind == ProcessKind::Install
                    && matches!(process.state, ProcessState::Failed { .. }),
                ..base.clone()
            };
            process.hint = find_hint(&lines, &context);
        }
    }

    /// Lists installed versions newer than what a project runs, for "Switch?" hints.
    ///
    /// * `project` - the project.
    fn newer_installed(&self, project: &Project) -> Vec<(crate::catalog::ComponentKind, String)> {
        let mut list = Vec::new();
        for (kind, pin) in project.components() {
            let version = crate::builds::version_of_pin(&self.paths.bin(), kind, &pin);
            let mut newest: Option<String> = None;
            for installed in installed_versions(&self.paths.bin(), kind) {
                let is_newer = compare_versions(&installed, &version).is_gt();
                let beats_newest = match &newest {
                    Some(current) => compare_versions(&installed, current).is_gt(),
                    None => true,
                };
                if is_newer && beats_newest {
                    newest = Some(installed);
                }
            }
            if let Some(version) = newest {
                list.push((kind, version));
            }
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> ServiceStatus {
        ServiceStatus {
            state: crate::process::state::ServiceState::Running,
            generation: 1,
            pid: Some(4),
        }
    }

    #[test]
    fn a_running_project_is_starting_until_its_address_answers() {
        let mut entry =
            ProjectEntry::new(crate::project::tests::php_project("shop", 18_090, 18_091));
        let statuses = [running(), running()];
        assert_eq!(entry.status(&statuses), ProjectStatus::Running);

        entry.http.state = HttpCheck::Waiting {
            url: "http://shop.localhost".to_owned(),
            since_ms: 1,
        };
        assert_eq!(entry.status(&statuses), ProjectStatus::Starting);

        // No answer within the start timeout: it keeps running, with the warning.
        entry.http.state = HttpCheck::NotAnswering {
            url: "http://shop.localhost".to_owned(),
            after_secs: 120,
        };
        assert_eq!(entry.status(&statuses), ProjectStatus::Running);

        // A process that is down is not hidden by the wait.
        entry.http.state = HttpCheck::Waiting {
            url: "http://shop.localhost".to_owned(),
            since_ms: 1,
        };
        let crashed = ServiceStatus {
            state: crate::process::state::ServiceState::Stopped,
            ..running()
        };
        assert_eq!(entry.status(&[running(), crashed]), ProjectStatus::Stopped);
        entry.http.end();
    }
}
