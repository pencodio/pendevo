//! The answers of the command pipe, built from the engine's snapshot only (roadmap 22.1): the
//! list, a project's details, the project of a folder, the status of a target and its log
//! lines. Nothing here changes anything.

use std::path::Path;

use crate::api::{
    InstanceView, LiveHint, LiveState, LogFile, ProcessState, ProjectStatus, ProjectView,
    SharedService, Snapshot,
};
use crate::command_pipe::protocol::{
    BuildUse, DatabaseLogin, Failure, FailureKind, InstanceSummary, LinkedDatabase, List,
    LiveStatus, LogEntry, LogPath, ParkedUse, PortUse, ProjectDetails, ProjectProblem,
    ProjectSummary, ServiceSummary, TargetKind, UrlRewritingUse, WatchScriptUse,
};
use crate::databases::connection::{Login, login_for, url as connection_url};
use crate::databases::instance::Instance;
use crate::logs::tail::merge_by_time;
use crate::project::{JsEngine, Runtime};
use crate::settings::WebServerKind;

/// The name of the Web proxy in requests and answers.
pub const PROXY: &str = "proxy";

/// The name of Mailpit in requests and answers.
pub const MAILPIT: &str = "mailpit";

/// A project, instance or service a request names, as found in the snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub kind: TargetKind,
    pub name: String,
}

/// Where a target stands, in the terms a control request waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Running (a project also when a terminal process serves it).
    Up,
    /// Stopped.
    Down,
    /// Starting, stopping, restarting or busy with another command.
    Moving,
    /// Crashed, or its last start failed.
    Crashed,
}

/// The state of a target in one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub phase: Phase,
    /// The status word answers show.
    pub status: String,
    /// When it last started, for telling a new start from an old one.
    pub started_ms: Option<u64>,
    /// The error of a crash or a failed start.
    pub error: Option<String>,
}

/// Returns the status of a project as answers show it.
///
/// * `status` - the project's status.
pub fn project_status_word(status: ProjectStatus) -> &'static str {
    match status {
        ProjectStatus::Stopped => "stopped",
        ProjectStatus::NotSetUp => "not_set_up",
        ProjectStatus::Starting => "starting",
        ProjectStatus::Running => "running",
        ProjectStatus::Stopping => "stopping",
        ProjectStatus::Crashed => "crashed",
        ProjectStatus::InTerminal => "in_terminal",
    }
}

/// Returns the status of the Web proxy or Mailpit as answers show it.
///
/// * `service` - the service.
pub fn service_status_word(service: &SharedService) -> &'static str {
    if service.version.is_none() {
        return "not_installed";
    }
    match service.state {
        ProcessState::Running => "running",
        ProcessState::Starting | ProcessState::Waiting { .. } => "starting",
        ProcessState::Stopping => "stopping",
        ProcessState::Crashed { .. } | ProcessState::Failed { .. } => "crashed",
        ProcessState::Stopped | ProcessState::Done { .. } | ProcessState::Skipped => "stopped",
    }
}

/// Returns a project's runtime as a word: `php`, `node` or `bun`.
///
/// * `runtime` - the project's runtime.
pub(crate) fn runtime_word(runtime: &Runtime) -> &'static str {
    match runtime {
        Runtime::Php(_) => "php",
        Runtime::Js(js) => match js.engine {
            JsEngine::Node => "node",
            JsEngine::Bun => "bun",
        },
    }
}

/// Returns the address of a domain through the Web proxy, with `https://` while local HTTPS
/// is on, as Open in browser uses it.
///
/// * `snapshot` - the settings and the HTTPS state.
/// * `domain` - the domain.
pub fn proxy_url(snapshot: &Snapshot, domain: &str) -> String {
    snapshot.https.url(domain, snapshot.settings.proxy.port)
}

/// Returns the address of a project's own web server or dev server, without the Web proxy.
///
/// * `project` - the project.
pub fn direct_url(project: &crate::project::Project) -> String {
    format!("http://127.0.0.1:{}/", project.backend_port())
}

/// Returns why a project's address through the Web proxy does not answer and what to open
/// instead (design updates AR): the proxy is not installed, or it does not run. Starting a
/// project starts an installed proxy, so this shows only when the proxy is missing, failed to
/// start or was stopped since.
///
/// * `snapshot` - the Web proxy's state.
/// * `project` - the project.
///
/// Returns the note, or `None` while the proxy runs or starts.
pub fn url_note(snapshot: &Snapshot, project: &crate::project::Project) -> Option<String> {
    let url = proxy_url(snapshot, &project.domain);
    let direct = direct_url(project);
    match service_status_word(&snapshot.proxy) {
        "running" | "starting" => None,
        "not_installed" => Some(format!(
            "{url} needs the Web proxy, which is not installed; open {direct} instead, or \
             install the Web proxy on PenDevo's Components page or with `{}`.",
            crate::command_pipe::components::install_command(
                snapshot,
                crate::catalog::ComponentKind::Nginx
            )
        )),
        status => Some(format!(
            "{url} needs the Web proxy, which is {}; open {direct} instead, or run \
             `pendevo start proxy` (`pendevo logs proxy` shows why it stopped).",
            status.replace('_', " ")
        )),
    }
}

/// Returns the version of the build an instance pins.
///
/// * `snapshot` - the installed builds.
/// * `view` - the instance.
pub(super) fn instance_version(snapshot: &Snapshot, view: &InstanceView) -> String {
    snapshot
        .components
        .version_of(view.instance.engine.component(), &view.instance.version)
}

/// Returns an instance's connection URL as Copy URL gives it, from the same code
/// (`databases::connection`, roadmap 42.7): the user Copy URL picks for `database` (or for
/// any database), the password masked unless `reveal`, and the database in the path.
///
/// * `instance` - the instance.
/// * `database` - the database, or `None` for the instance.
/// * `reveal` - put the plain password in, for `describe`; the CLI hides it again unless
///   `--show-secrets` is given.
///
/// Returns the login and the URL.
pub fn copy_url(instance: &Instance, database: Option<&str>, reveal: bool) -> (Login, String) {
    let login = login_for(instance, database, reveal);
    let url = connection_url(instance, &login, database);
    (login, url)
}

/// Builds the answer of `pendevo list`.
///
/// * `snapshot` - the engine's latest snapshot.
///
/// Returns projects (by name), instances and the two services.
pub fn list(snapshot: &Snapshot) -> List {
    let mut projects = Vec::new();
    for view in &snapshot.projects {
        projects.push(ProjectSummary {
            name: view.name().to_owned(),
            status: project_status_word(view.status).to_owned(),
            runtime: runtime_word(&view.project.runtime).to_owned(),
            url: proxy_url(snapshot, &view.project.domain),
            folder: view.project.folder.clone(),
            share_url: view.share.as_ref().and_then(|share| share.url.clone()),
        });
    }
    projects.sort_by_key(|project| project.name.to_lowercase());
    let mut instances = Vec::new();
    for view in &snapshot.instances {
        instances.push(InstanceSummary {
            name: view.name().to_owned(),
            engine: view.instance.engine.display_name().to_owned(),
            version: instance_version(snapshot, view),
            port: view.instance.port.0,
            status: view.status.word().to_lowercase(),
            // The password masked, as on the Databases page (roadmap 42.7).
            url: copy_url(&view.instance, None, false).1,
        });
    }
    let proxy_port = snapshot.proxy.port.unwrap_or(snapshot.settings.proxy.port);
    let https_port = if snapshot.https.is_on() {
        Some(snapshot.https.port.0)
    } else {
        None
    };
    let inbox = snapshot
        .mailpit
        .ui_port
        .unwrap_or(snapshot.settings.ports.mailpit_ui);
    let services = vec![
        ServiceSummary {
            name: PROXY.to_owned(),
            status: service_status_word(&snapshot.proxy).to_owned(),
            version: snapshot.proxy.version.clone(),
            port: proxy_port.0,
            https_port,
            url: None,
        },
        ServiceSummary {
            name: MAILPIT.to_owned(),
            status: service_status_word(&snapshot.mailpit).to_owned(),
            version: snapshot.mailpit.version.clone(),
            port: snapshot
                .mailpit
                .port
                .unwrap_or(snapshot.settings.ports.mailpit_smtp)
                .0,
            https_port: None,
            url: Some(format!("http://127.0.0.1:{inbox}/")),
        },
    ];
    List {
        projects,
        instances,
        services,
    }
}

/// Finds a project by name.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `name` - the project's name.
///
/// Returns the project, or a not-found failure that says how to list them.
pub fn find_project<'a>(snapshot: &'a Snapshot, name: &str) -> Result<&'a ProjectView, Failure> {
    snapshot
        .projects
        .iter()
        .find(|view| view.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            Failure::new(
                FailureKind::NotFound,
                format!(
                    "There is no project named {name}. Run `pendevo list` to see the projects."
                ),
            )
        })
}

/// Builds the answer of `pendevo describe`.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `name` - the project's name.
///
/// Returns the details, or a not-found failure.
pub fn describe(snapshot: &Snapshot, name: &str) -> Result<ProjectDetails, Failure> {
    let view = find_project(snapshot, name)?;
    let project = &view.project;
    let mut urls = vec![proxy_url(snapshot, &project.domain)];
    for alias in &project.aliases {
        urls.push(proxy_url(snapshot, alias));
    }
    let mut ports = Vec::new();
    match &project.runtime {
        Runtime::Php(php) => {
            ports.push(PortUse {
                role: "web server".to_owned(),
                port: php.backend_port.0,
            });
            for offset in 0..php.workers.max(1) {
                if let Some(port) = php.fastcgi_port.0.checked_add(offset) {
                    ports.push(PortUse {
                        role: "php-cgi".to_owned(),
                        port,
                    });
                }
            }
        }
        Runtime::Js(js) => ports.push(PortUse {
            role: "app".to_owned(),
            port: js.app_port.0,
        }),
    }
    let mut builds = Vec::new();
    for (kind, pin) in project.components() {
        builds.push(BuildUse {
            component: kind.display_name().to_owned(),
            version: snapshot.components.version_of(kind, &pin),
            folder: snapshot
                .components
                .build(kind, &pin)
                .map(|build| build.folder.clone()),
        });
    }
    let mut databases = Vec::new();
    for instance in &project.start_with {
        databases.push(linked_database(snapshot, instance));
    }
    let mut logs: Vec<LogPath> = Vec::new();
    for process in &view.processes {
        for log in &process.logs {
            if logs.iter().any(|known| known.path == log.path) {
                continue;
            }
            logs.push(LogPath {
                process: process.label.clone(),
                label: log.label.clone(),
                path: log.path.clone(),
            });
        }
    }
    Ok(ProjectDetails {
        name: view.name().to_owned(),
        status: project_status_word(view.status).to_owned(),
        error: view.error.clone(),
        problems: project_problems(view),
        folder: project.folder.clone(),
        parked: parked_use(snapshot, view),
        web_root: project.web_root_path(),
        url_rewriting: url_rewriting_use(view),
        live_reload: live_reload_use(view),
        live_skip_paths: live_skip_paths_use(view),
        hints: live_hint_lines(view),
        watch_script: watch_script_use(view),
        runtime: runtime_word(&project.runtime).to_owned(),
        urls,
        direct_url: direct_url(project),
        url_note: url_note(snapshot, project),
        local_url: view.local_url.clone(),
        share_url: view.share.as_ref().and_then(|share| share.url.clone()),
        ports,
        builds,
        start_with: project.start_with.clone(),
        databases,
        log_folder: view.log_folder.clone(),
        logs,
    })
}

/// Returns how a project stands to the parked folders, as `pendevo describe` gives it
/// (roadmap 39.2): the parked folder its folder is in, and what PenDevo knows of a project it
/// added from there.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `view` - the project's view.
///
/// Returns `None` when the project folder is in no parked folder.
pub fn parked_use(snapshot: &Snapshot, view: &ProjectView) -> Option<ParkedUse> {
    let folder = snapshot.parked.holder_of(&view.project.folder)?;
    let origin = view.project.parked.as_ref();
    Some(ParkedUse {
        folder: folder.to_path_buf(),
        found: origin.is_some(),
        new: view.project.is_new(),
        changed: origin.is_some_and(|origin| origin.changed),
        naming: origin.and_then(|origin| origin.naming_note(view.name())),
    })
}

/// Returns the URL rewriting of a PHP project as `pendevo describe` gives it: the mode in
/// effect on Nginx and why, or that Apache follows `.htaccess`; `None` for a Node.js or Bun
/// project.
///
/// * `view` - the project's view.
pub fn url_rewriting_use(view: &ProjectView) -> Option<UrlRewritingUse> {
    let Runtime::Php(php) = &view.project.runtime else {
        return None;
    };
    let found = view.url_rewriting.as_ref()?;
    let setting = found.setting.word().to_owned();
    Some(match php.web_server.kind {
        WebServerKind::Apache => UrlRewritingUse {
            setting,
            mode: "htaccess".to_owned(),
            reason: "Apache reads .htaccess".to_owned(),
        },
        WebServerKind::Nginx => UrlRewritingUse {
            setting,
            mode: found.mode.word().to_owned(),
            reason: found.reason.clone(),
        },
    })
}

/// Returns the Live reload switch of a project as `pendevo describe`, `config` and `live` give
/// it (roadmap 43.6).
///
/// * `view` - the project's view.
///
/// Returns `None` for a Node.js or Bun project, whose dev server reloads its pages itself.
pub fn live_reload_use(view: &ProjectView) -> Option<bool> {
    match view.project.runtime {
        Runtime::Php(_) => Some(view.project.behaviour.live_reload),
        Runtime::Js(_) => None,
    }
}

/// Returns the paths with no live reload of a project as `pendevo describe`, `config` and
/// `live` give them (design updates BX 12). The command only shows them; they are changed on
/// the project's Behaviour tab.
///
/// * `view` - the project's view.
///
/// Returns `None` for a Node.js or Bun project, which has no live reload.
pub fn live_skip_paths_use(view: &ProjectView) -> Option<Vec<String>> {
    match view.project.runtime {
        Runtime::Php(_) => Some(view.project.behaviour.live_skip_paths.clone()),
        Runtime::Js(_) => None,
    }
}

/// Returns the hints of live reload as sentences (design updates BX 6), only while the
/// project's switch is on.
///
/// * `view` - the project's view.
pub fn live_hint_lines(view: &ProjectView) -> Vec<String> {
    let Some(live) = &view.live else {
        return Vec::new();
    };
    if !view.project.behaviour.live_reload {
        return Vec::new();
    }
    live.hints.iter().map(LiveHint::sentence).collect()
}

/// Returns the watch script the project could run on start (design updates BX 5), only while
/// the project's switch is on.
///
/// * `view` - the project's view.
pub fn watch_script_use(view: &ProjectView) -> Option<WatchScriptUse> {
    let live = view.live.as_ref()?;
    if !view.project.behaviour.live_reload {
        return None;
    }
    let offer = live.watch_script.as_ref()?;
    Some(WatchScriptUse {
        script: offer.script.clone(),
        command: offer.command.clone(),
        has_node: offer.has_node,
    })
}

/// Returns where live reload of a PHP project stands, from its saved switch and the engine's
/// live view. The switch is read from the project itself, so an answer built right after a
/// save never shows the old state.
///
/// * `view` - the project's view.
///
/// Returns the state and how many pages are connected.
fn live_state_of(view: &ProjectView) -> (LiveState, usize) {
    if !view.project.behaviour.live_reload {
        return (LiveState::Off, 0);
    }
    match &view.live {
        Some(live) if live.state != LiveState::Off => (live.state, live.connected),
        _ => (LiveState::Waiting, 0),
    }
}

/// Returns what `pendevo live` answers: the switch, where it stands, the hints and the watch
/// script of a PHP project (design updates BX 11).
///
/// * `view` - the project's view, read after any change.
/// * `lead` - what the command did, put before the sentence about the state: "Turned live
///   reload on."; `None` when it only reads.
///
/// Returns the status, or a refusal for a Node.js or Bun project.
pub fn live_status(view: &ProjectView, lead: Option<&str>) -> Result<LiveStatus, Failure> {
    let name = view.name().to_owned();
    let Some(live_reload) = live_reload_use(view) else {
        return Err(Failure::new(
            FailureKind::Refused,
            format!(
                "Live reload is for PHP projects; {name}'s dev server reloads its pages itself."
            ),
        ));
    };
    let (state, connected) = live_state_of(view);
    let sentence = match state {
        LiveState::Off => format!("Live reload is off for {name}."),
        LiveState::Waiting => {
            format!("Live reload is on for {name}: it starts when {name} runs.")
        }
        LiveState::NoProxy => format!(
            "Live reload is on for {name}: the Web proxy is not running, so pages get no live \
             reload."
        ),
        LiveState::Watching if connected > 0 => {
            format!("Live reload is on for {name}: watching the folder, connected to a browser.")
        }
        LiveState::Watching => {
            format!("Live reload is on for {name}: watching the folder, no page open yet.")
        }
    };
    let message = match lead {
        Some(lead) => format!("{lead} {sentence}"),
        None => sentence,
    };
    Ok(LiveStatus {
        name,
        live_reload,
        live_skip_paths: view.project.behaviour.live_skip_paths.clone(),
        state: state.word().to_owned(),
        connected,
        hints: live_hint_lines(view),
        watch_script: watch_script_use(view),
        message,
    })
}

/// Returns what needs a look in a project, as the pipe answers it: problems before notes.
///
/// * `view` - the project's view.
pub fn project_problems(view: &ProjectView) -> Vec<ProjectProblem> {
    view.problems.iter().map(ProjectProblem::from).collect()
}

/// Returns how a project connects to one instance of its Start with, password included.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `name` - the instance's name.
fn linked_database(snapshot: &Snapshot, name: &str) -> LinkedDatabase {
    let Some(view) = snapshot.instances.iter().find(|view| view.name() == name) else {
        return LinkedDatabase {
            instance: name.to_owned(),
            engine: None,
            version: None,
            status: "missing".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: None,
            user: None,
            password: None,
            databases: Vec::new(),
            url: None,
            logins: Vec::new(),
        };
    };
    let details = &view.connection;
    let password = details
        .password
        .as_ref()
        .and_then(|secret| secret.reveal().ok());
    let login = Login {
        user: details.user.clone().unwrap_or_default(),
        password: password.clone().unwrap_or_default(),
    };
    // Per database, the user and URL Copy URL gives on the Databases page (roadmap 42.7).
    let logins = details
        .databases
        .iter()
        .map(|database| {
            let (login, url) = copy_url(&view.instance, Some(database), true);
            DatabaseLogin {
                database: database.clone(),
                user: Some(login.user).filter(|user| !user.is_empty()),
                password: Some(login.password).filter(|password| !password.is_empty()),
                url,
            }
        })
        .collect();
    LinkedDatabase {
        instance: name.to_owned(),
        engine: Some(details.engine.display_name().to_owned()),
        version: Some(instance_version(snapshot, view)),
        status: view.status.word().to_lowercase(),
        host: details.host.clone(),
        port: Some(details.port.0),
        user: details.user.clone(),
        password,
        databases: details.databases.clone(),
        url: Some(connection_url(&view.instance, &login, None)),
        logins,
    }
}

/// Finds the project whose folder holds a folder: the folder itself or one below it. When
/// project folders lie inside each other, the innermost one wins.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `folder` - the folder, such as the current folder of a terminal.
///
/// Returns the project's name, or a not-found failure that says what to do.
pub fn project_for_folder(snapshot: &Snapshot, folder: &Path) -> Result<String, Failure> {
    let folders = snapshot
        .projects
        .iter()
        .map(|view| (view.project.folder.as_path(), view));
    match innermost_holder(folders, folder) {
        Some(view) => Ok(view.name().to_owned()),
        None => Err(Failure::new(
            FailureKind::NotFound,
            format!(
                "No PenDevo project holds {}. Run the command inside a project folder, or name \
                 the project (`pendevo list` shows them).",
                folder.display()
            ),
        )),
    }
}

/// Finds which of several folders holds a folder: the folder itself or one below it. When
/// the folders lie inside each other, the innermost one wins. The `pendevo` command uses it
/// to find the project of the current folder, also without the app (`pendevo exec`).
///
/// * `candidates` - each folder with what it stands for, such as a project.
/// * `folder` - the folder to look for.
///
/// Returns what the innermost holding folder stands for, or `None`.
pub fn innermost_holder<'a, T>(
    candidates: impl IntoIterator<Item = (&'a Path, T)>,
    folder: &Path,
) -> Option<T> {
    let mut best: Option<(usize, T)> = None;
    for (own, item) in candidates {
        if !crate::paths::is_inside(folder, own) {
            continue;
        }
        let length = crate::paths::comparable(own).len();
        if best.as_ref().is_none_or(|(longest, _)| length > *longest) {
            best = Some((length, item));
        }
    }
    best.map(|(_, item)| item)
}

/// Finds what a name stands for: a project, an instance, or `proxy` and `mailpit`.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `name` - the name.
/// * `kind` - the kind, when the client knows it; otherwise projects come first, then
///   instances, then services.
///
/// Returns the target, or a not-found failure.
pub fn resolve(
    snapshot: &Snapshot,
    name: &str,
    kind: Option<TargetKind>,
) -> Result<Resolved, Failure> {
    let wants = |wanted: TargetKind| kind.is_none_or(|kind| kind == wanted);
    if wants(TargetKind::Project)
        && let Ok(view) = find_project(snapshot, name)
    {
        return Ok(Resolved {
            kind: TargetKind::Project,
            name: view.name().to_owned(),
        });
    }
    if wants(TargetKind::Instance)
        && let Some(view) = snapshot
            .instances
            .iter()
            .find(|view| view.name().eq_ignore_ascii_case(name))
    {
        return Ok(Resolved {
            kind: TargetKind::Instance,
            name: view.name().to_owned(),
        });
    }
    let service = name.to_lowercase();
    if wants(TargetKind::Service) && (service == PROXY || service == MAILPIT) {
        return Ok(Resolved {
            kind: TargetKind::Service,
            name: service,
        });
    }
    let what = match kind {
        Some(TargetKind::Project) => "project",
        Some(TargetKind::Instance) => "database instance",
        Some(TargetKind::Service) => "service",
        None => "project, database instance or service",
    };
    Err(Failure::new(
        FailureKind::NotFound,
        format!(
            "There is no {what} named {name}. Run `pendevo list` to see the names; the services \
             are called {PROXY} and {MAILPIT}."
        ),
    ))
}

/// Returns the Web proxy or Mailpit by its name.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `name` - `proxy` or `mailpit`.
fn service<'a>(snapshot: &'a Snapshot, name: &str) -> Option<&'a SharedService> {
    match name {
        PROXY => Some(&snapshot.proxy),
        MAILPIT => Some(&snapshot.mailpit),
        _ => None,
    }
}

/// Returns the error text of a crashed process state.
///
/// * `state` - the state.
fn crash_reason(state: &ProcessState) -> Option<String> {
    match state {
        ProcessState::Crashed { reason, .. } => Some(reason.clone()),
        ProcessState::Failed { exit_code } => Some(format!("exit code {exit_code}")),
        _ => None,
    }
}

/// Returns where a target stands in a snapshot.
///
/// * `snapshot` - the snapshot.
/// * `target` - the target.
///
/// Returns the observation, or `None` when the target is gone (a deleted project).
pub fn observe(snapshot: &Snapshot, target: &Resolved) -> Option<Observation> {
    match target.kind {
        TargetKind::Project => {
            let view = snapshot
                .projects
                .iter()
                .find(|view| view.name() == target.name)?;
            let phase = match view.status {
                _ if view.busy => Phase::Moving,
                // The app's own wait for an HTTP answer (roadmap 22.13): the processes run, and
                // the command makes its own HTTP check from here, as before.
                ProjectStatus::Starting if view.http.is_waiting() => Phase::Up,
                ProjectStatus::Running | ProjectStatus::InTerminal => Phase::Up,
                ProjectStatus::Stopped | ProjectStatus::NotSetUp => Phase::Down,
                ProjectStatus::Starting | ProjectStatus::Stopping => Phase::Moving,
                ProjectStatus::Crashed => Phase::Crashed,
            };
            Some(Observation {
                phase,
                status: project_status_word(view.status).to_owned(),
                started_ms: view.last_started_ms,
                error: view.error.clone(),
            })
        }
        TargetKind::Instance => {
            let view = snapshot
                .instances
                .iter()
                .find(|view| view.name() == target.name)?;
            let phase = match view.status {
                crate::api::InstanceStatus::Running => Phase::Up,
                crate::api::InstanceStatus::Stopped => Phase::Down,
                crate::api::InstanceStatus::Crashed => Phase::Crashed,
                _ => Phase::Moving,
            };
            Some(Observation {
                phase,
                status: view.status.word().to_lowercase(),
                started_ms: view.started_ms,
                // A start that ran out of time ends Stopped; its error says why.
                error: crash_reason(&view.state).or_else(|| view.start_error.clone()),
            })
        }
        TargetKind::Service => {
            let service = service(snapshot, &target.name)?;
            let status = service_status_word(service);
            let phase = match status {
                _ if service.busy => Phase::Moving,
                "running" => Phase::Up,
                "starting" | "stopping" => Phase::Moving,
                "crashed" => Phase::Crashed,
                _ => Phase::Down,
            };
            Some(Observation {
                phase,
                status: status.to_owned(),
                started_ms: service.started_ms,
                error: crash_reason(&service.state),
            })
        }
    }
}

/// Returns the log files of a target, each once.
///
/// * `snapshot` - the snapshot.
/// * `target` - the target.
pub fn log_files(snapshot: &Snapshot, target: &Resolved) -> Vec<LogFile> {
    let mut files: Vec<LogFile> = Vec::new();
    match target.kind {
        TargetKind::Project => {
            if let Some(view) = snapshot
                .projects
                .iter()
                .find(|view| view.name() == target.name)
            {
                for process in &view.processes {
                    for log in &process.logs {
                        if !files.iter().any(|known| known.path == log.path) {
                            files.push(log.clone());
                        }
                    }
                }
            }
        }
        TargetKind::Instance => {
            if let Some(view) = snapshot
                .instances
                .iter()
                .find(|view| view.name() == target.name)
            {
                files.extend(view.logs.iter().cloned());
            }
        }
        TargetKind::Service => {
            if let Some(service) = service(snapshot, &target.name) {
                files.extend(service.logs.iter().cloned());
            }
        }
    }
    files
}

/// Returns the log files that explain a failed start: a project whose linked instance did
/// not start points at that instance's logs; anything else at its own.
///
/// * `snapshot` - the snapshot.
/// * `target` - the target that failed.
pub fn failure_log_files(snapshot: &Snapshot, target: &Resolved) -> Vec<LogFile> {
    if target.kind == TargetKind::Project
        && let Some(view) = snapshot
            .projects
            .iter()
            .find(|view| view.name() == target.name)
        && let Some(instance) = &view.failed_link
    {
        let linked = Resolved {
            kind: TargetKind::Instance,
            name: instance.clone(),
        };
        return log_files(snapshot, &linked);
    }
    log_files(snapshot, target)
}

/// Returns the newest lines of some log files, merged by time, oldest first.
///
/// * `files` - the log files.
/// * `count` - how many lines.
pub fn last_lines(files: &[LogFile], count: usize) -> Vec<LogEntry> {
    let buffers: Vec<_> = files.iter().map(|file| file.buffer.clone()).collect();
    merge_by_time(&buffers, count)
        .into_iter()
        .map(|line| LogEntry {
            time_ms: line.time_ms,
            source: line.source.to_string(),
            text: line.line.text(),
        })
        .collect()
}

/// Returns a target's address, for a project once it runs.
///
/// * `snapshot` - the snapshot.
/// * `target` - the target.
pub fn target_url(snapshot: &Snapshot, target: &Resolved) -> Option<String> {
    match target.kind {
        TargetKind::Project => {
            let view = find_project(snapshot, &target.name).ok()?;
            Some(proxy_url(snapshot, &view.project.domain))
        }
        TargetKind::Instance => {
            let view = snapshot
                .instances
                .iter()
                .find(|view| view.name() == target.name)?;
            Some(copy_url(&view.instance, None, false).1)
        }
        TargetKind::Service if target.name == MAILPIT => {
            let inbox = snapshot
                .mailpit
                .ui_port
                .unwrap_or(snapshot.settings.ports.mailpit_ui);
            Some(format!("http://127.0.0.1:{inbox}/"))
        }
        TargetKind::Service => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::api::InstanceStatus;
    use crate::databases::instance::{Engine, Instance};
    use crate::logs::clean::{Style, StyledLine};
    use crate::logs::tail::LogLine;
    use crate::ports::Port;
    use crate::project::tests::php_project;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn folder(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    pub(crate) fn project(name: &str, status: ProjectStatus) -> ProjectView {
        ProjectView {
            waiting_for: None,
            failed_link: None,
            http: Default::default(),
            problems: Vec::new(),
            code_removal: None,
            live: None,
            project: php_project(name, 8080, 9100),
            status,
            processes: Vec::new(),
            error: None,
            progress: None,
            suggestion: None,
            terminal_process: None,
            warning: None,
            local_url: None,
            last_started_ms: None,
            busy: false,
            log_folder: PathBuf::new(),
            framework: None,
            folder_info: Default::default(),
            newer_installed: Vec::new(),
            has_htaccess: false,
            url_rewriting: None,
            share: None,
            missing_builds: Vec::new(),
            vite_hot: false,
        }
    }

    fn instance(name: &str, engine: Engine, port: u16, status: InstanceStatus) -> InstanceView {
        let instance = Instance {
            pinned_build: None,
            name: name.to_owned(),
            engine,
            version: "8.4.7".to_owned(),
            port: Port(port),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        InstanceView {
            connection: crate::api::ConnectionDetails::for_instance(&instance, &[]),
            instance,
            state: ProcessState::Stopped,
            pid: None,
            disk_bytes: None,
            databases: Vec::new(),
            creating: Vec::new(),
            dropping: Vec::new(),
            busy: None,
            queued: false,
            status,
            logs: Vec::new(),
            backups: Vec::new(),
            backups_read: false,
            backups_folder: PathBuf::new(),
            started_ms: None,
            override_file: PathBuf::new(),
            linked_by: Vec::new(),
            indexes: Vec::new(),
            search_key: None,
            start_line: None,
            start_error: None,
        }
    }

    fn snapshot() -> Snapshot {
        let mut shop = project("shop", ProjectStatus::Running);
        shop.project.folder = folder("D:\\www\\shop");
        shop.project.aliases = vec!["shop.test.localhost".to_owned()];
        shop.project.start_with = vec!["mysql-8.4".to_owned(), "gone".to_owned()];
        let mut inner = project("inner", ProjectStatus::Stopped);
        inner.project.folder = folder("D:\\www\\shop\\packages\\inner");
        let mut blog = project("blog", ProjectStatus::Crashed);
        blog.project.folder = folder("d:/www/blog/");
        let mut snapshot = Snapshot {
            projects: vec![shop, inner, blog],
            instances: vec![instance(
                "mysql-8.4",
                Engine::Mysql,
                3307,
                InstanceStatus::Running,
            )],
            ..Snapshot::default()
        };
        snapshot.settings.proxy.port = Port(80);
        snapshot
    }

    #[test]
    fn the_list_names_every_project_instance_and_service() {
        let list = list(&snapshot());
        let names: Vec<&str> = list
            .projects
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["blog", "inner", "shop"]);
        let shop = &list.projects[2];
        assert_eq!(shop.status, "running");
        assert_eq!(shop.runtime, "php");
        assert_eq!(shop.url, "http://shop.localhost/");
        assert_eq!(list.instances[0].status, "running");
        assert_eq!(list.instances[0].url, "mysql://root@127.0.0.1:3307/");
        let services: Vec<&str> = list
            .services
            .iter()
            .map(|service| service.name.as_str())
            .collect();
        assert_eq!(services, [PROXY, MAILPIT]);
        assert_eq!(list.services[0].status, "not_installed");
    }

    #[test]
    fn describe_gives_addresses_ports_builds_and_linked_databases() {
        let details = describe(&snapshot(), "SHOP").unwrap();
        assert_eq!(details.name, "shop");
        assert_eq!(
            details.urls,
            ["http://shop.localhost/", "http://shop.test.localhost/"]
        );
        assert_eq!(details.direct_url, "http://127.0.0.1:8080/");
        let note = details.url_note.as_deref().unwrap();
        assert!(
            note.starts_with("http://shop.localhost/ needs the Web proxy, which is not installed")
                && note.contains("open http://127.0.0.1:8080/ instead"),
            "{note}"
        );
        assert_eq!(details.ports[0].role, "web server");
        assert_eq!(details.ports[0].port, 8080);
        assert_eq!(details.ports.len(), 5, "web server and 4 php-cgi workers");
        let components: Vec<&str> = details
            .builds
            .iter()
            .map(|build| build.component.as_str())
            .collect();
        assert_eq!(components, ["PHP", "Nginx"]);
        assert_eq!(details.builds[0].version, "8.4.28");
        assert!(details.builds[0].folder.is_none());
        assert_eq!(details.databases.len(), 2);
        let mysql = &details.databases[0];
        assert_eq!(mysql.port, Some(3307));
        assert_eq!(mysql.user.as_deref(), Some("root"));
        assert_eq!(mysql.url.as_deref(), Some("mysql://root@127.0.0.1:3307/"));
        assert_eq!(details.databases[1].status, "missing");
        let missing = describe(&snapshot(), "nope").unwrap_err();
        assert_eq!(missing.kind, FailureKind::NotFound);
        assert!(
            missing.message.contains("pendevo list"),
            "{}",
            missing.message
        );
    }

    #[test]
    fn the_url_note_follows_the_web_proxy() {
        let mut snapshot = snapshot();
        let shop = snapshot.projects[0].project.clone();
        snapshot.proxy.version = Some("1.30.8".to_owned());
        snapshot.proxy.state = ProcessState::Running;
        assert_eq!(url_note(&snapshot, &shop), None);
        snapshot.proxy.state = ProcessState::Starting;
        assert_eq!(url_note(&snapshot, &shop), None);
        snapshot.proxy.state = ProcessState::Stopped;
        let note = url_note(&snapshot, &shop).unwrap();
        assert!(note.contains("which is stopped"), "{note}");
        assert!(note.contains("`pendevo start proxy`"), "{note}");
        snapshot.proxy.version = None;
        let note = url_note(&snapshot, &shop).unwrap();
        assert!(note.contains("not installed"), "{note}");
    }

    #[test]
    fn a_folder_finds_the_innermost_project_that_holds_it() {
        let snapshot = snapshot();
        let find = |path: &str| project_for_folder(&snapshot, Path::new(path));
        assert_eq!(find("D:\\www\\shop").unwrap(), "shop");
        assert_eq!(find("d:\\WWW\\Shop\\app\\Http\\").unwrap(), "shop");
        assert_eq!(find("D:/www/shop/packages/inner/src").unwrap(), "inner");
        assert_eq!(find("\\\\?\\D:\\www\\blog").unwrap(), "blog");
        assert!(find("D:\\www\\shopping").is_err());
        assert!(find("D:\\www").is_err());
    }

    #[test]
    fn names_resolve_to_projects_first_then_instances_then_services() {
        let mut snapshot = snapshot();
        snapshot.instances.push(instance(
            "shop",
            Engine::Redis,
            6380,
            InstanceStatus::Stopped,
        ));
        let target = resolve(&snapshot, "shop", None).unwrap();
        assert_eq!(target.kind, TargetKind::Project);
        let target = resolve(&snapshot, "shop", Some(TargetKind::Instance)).unwrap();
        assert_eq!(target.kind, TargetKind::Instance);
        let target = resolve(&snapshot, "MySQL-8.4", None).unwrap();
        assert_eq!(target.name, "mysql-8.4");
        let target = resolve(&snapshot, "Mailpit", None).unwrap();
        assert_eq!(
            target,
            Resolved {
                kind: TargetKind::Service,
                name: MAILPIT.to_owned()
            }
        );
        assert!(resolve(&snapshot, "proxy", Some(TargetKind::Project)).is_err());
    }

    #[test]
    fn observations_follow_the_status_and_a_busy_target_is_moving() {
        let mut snapshot = snapshot();
        let shop = Resolved {
            kind: TargetKind::Project,
            name: "shop".to_owned(),
        };
        assert_eq!(observe(&snapshot, &shop).unwrap().phase, Phase::Up);
        // The app's own wait for an HTTP answer: the command checks HTTP itself from here.
        snapshot.projects[0].status = ProjectStatus::Starting;
        snapshot.projects[0].http = crate::api::HttpCheck::Waiting {
            url: "http://shop.localhost".to_owned(),
            since_ms: 1,
        };
        assert_eq!(observe(&snapshot, &shop).unwrap().phase, Phase::Up);
        snapshot.projects[0].http = crate::api::HttpCheck::Done;
        assert_eq!(observe(&snapshot, &shop).unwrap().phase, Phase::Moving);
        snapshot.projects[0].status = ProjectStatus::Running;
        snapshot.projects[0].busy = true;
        assert_eq!(observe(&snapshot, &shop).unwrap().phase, Phase::Moving);
        let blog = Resolved {
            kind: TargetKind::Project,
            name: "blog".to_owned(),
        };
        assert_eq!(observe(&snapshot, &blog).unwrap().phase, Phase::Crashed);
        let proxy = Resolved {
            kind: TargetKind::Service,
            name: PROXY.to_owned(),
        };
        assert_eq!(observe(&snapshot, &proxy).unwrap().phase, Phase::Down);
        let gone = Resolved {
            kind: TargetKind::Project,
            name: "gone".to_owned(),
        };
        assert!(observe(&snapshot, &gone).is_none());
    }

    /// `list` and `describe` take their URLs from Copy URL's own code (roadmap 42.7): the
    /// user of the database, the database in the path, and a Redis password masked.
    #[test]
    fn connection_urls_match_copy_url() {
        use crate::databases::admin::Access;
        use crate::databases::instance::DbUser;
        use crate::databases::secret::Secret;

        let mut mysql = Instance {
            pinned_build: None,
            name: "mysql-8.4".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.7".to_owned(),
            port: Port(3307),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        assert_eq!(
            copy_url(&mysql, None, true).1,
            "mysql://root@127.0.0.1:3307/"
        );
        mysql.users.push(DbUser {
            name: "shop_user".to_owned(),
            password: Secret::protect("a@b").unwrap(),
            access: Access::Databases(vec!["shop".to_owned()]),
        });
        assert_eq!(
            copy_url(&mysql, Some("shop"), true).1,
            "mysql://shop_user:a%40b@127.0.0.1:3307/shop"
        );
        let (login, url) = copy_url(&mysql, Some("shop"), false);
        assert_eq!(login.user, "shop_user");
        assert_eq!(url, "mysql://shop_user:••••••@127.0.0.1:3307/shop");
        let mut redis = mysql.clone();
        redis.engine = Engine::Redis;
        redis.port = Port(6380);
        redis.config.password = Some(Secret::protect("secret").unwrap());
        assert_eq!(
            copy_url(&redis, None, false).1,
            "redis://:••••••@127.0.0.1:6380"
        );
        assert_eq!(
            copy_url(&redis, None, true).1,
            "redis://:secret@127.0.0.1:6380"
        );
    }

    /// A PHP project's view with live reload as the engine would show it.
    ///
    /// * `switch` - the saved switch.
    /// * `state` - the live view's state.
    /// * `connected` - the pages connected.
    fn live_view(switch: bool, state: LiveState, connected: usize) -> ProjectView {
        let mut view = project("blog", ProjectStatus::Running);
        view.project.behaviour.live_reload = switch;
        view.live = Some(crate::api::LiveView {
            state,
            connected,
            hints: vec![LiveHint {
                title: "Autoptimize is installed.".to_owned(),
                text: vec![crate::api::HintPiece::plain("Turn it off while you work.")],
            }],
            watch_script: Some(crate::api::WatchScriptOffer {
                script: "watch".to_owned(),
                command: "npm run watch".to_owned(),
                has_node: true,
            }),
        });
        view
    }

    /// `pendevo live` says where live reload stands in the words of design updates BX 11.
    #[test]
    fn live_status_says_where_live_reload_stands() {
        let said = |view: &ProjectView| live_status(view, None).unwrap();
        let watching = said(&live_view(true, LiveState::Watching, 2));
        assert_eq!(watching.state, "watching");
        assert_eq!(watching.connected, 2);
        assert_eq!(
            watching.message,
            "Live reload is on for blog: watching the folder, connected to a browser."
        );
        assert_eq!(
            said(&live_view(true, LiveState::Watching, 0)).message,
            "Live reload is on for blog: watching the folder, no page open yet."
        );
        let waiting = said(&live_view(true, LiveState::Waiting, 0));
        assert_eq!(waiting.state, "waiting");
        assert_eq!(
            waiting.message,
            "Live reload is on for blog: it starts when blog runs."
        );
        let no_proxy = said(&live_view(true, LiveState::NoProxy, 0));
        assert_eq!(no_proxy.state, "no_proxy");
        assert!(no_proxy.message.contains("Web proxy is not running"));
        let off = said(&live_view(false, LiveState::Off, 0));
        assert_eq!(off.state, "off");
        assert!(!off.live_reload);
        assert_eq!(off.message, "Live reload is off for blog.");
        // A lead says what the command did.
        let lead = live_status(
            &live_view(false, LiveState::Off, 0),
            Some("Turned live reload off."),
        )
        .unwrap();
        assert_eq!(
            lead.message,
            "Turned live reload off. Live reload is off for blog."
        );
    }

    /// Right after a save the engine's live view may still show the old state: the answer
    /// follows the saved switch.
    #[test]
    fn live_status_follows_the_saved_switch_over_a_stale_live_view() {
        let just_on = live_status(&live_view(true, LiveState::Off, 0), None).unwrap();
        assert_eq!(just_on.state, "waiting");
        let just_off = live_status(&live_view(false, LiveState::Watching, 3), None).unwrap();
        assert_eq!(just_off.state, "off");
        assert_eq!(just_off.connected, 0);
    }

    /// The hints and the watch script show only while the switch is on.
    #[test]
    fn live_hints_and_the_watch_script_show_only_while_the_switch_is_on() {
        let on = live_status(&live_view(true, LiveState::Watching, 1), None).unwrap();
        assert_eq!(
            on.hints,
            ["Autoptimize is installed. Turn it off while you work."]
        );
        assert_eq!(on.watch_script.unwrap().command, "npm run watch");
        let off = live_view(false, LiveState::Off, 0);
        let status = live_status(&off, None).unwrap();
        assert!(status.hints.is_empty());
        assert!(status.watch_script.is_none());
        assert!(live_hint_lines(&off).is_empty());
        assert!(watch_script_use(&off).is_none());
    }

    /// A Node.js or Bun project has no switch: `describe` and `config` give null, and
    /// `pendevo live` refuses with the message of design updates BX 11.
    #[test]
    fn a_node_project_has_no_live_reload() {
        let mut view = project("shop-next", ProjectStatus::Running);
        view.project.runtime = Runtime::Js(crate::project::JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        assert_eq!(live_reload_use(&view), None);
        let refusal = live_status(&view, None).unwrap_err();
        assert_eq!(refusal.kind, FailureKind::Refused);
        assert_eq!(
            refusal.message,
            "Live reload is for PHP projects; shop-next's dev server reloads its pages itself."
        );
        assert_eq!(
            live_reload_use(&project("blog", ProjectStatus::Stopped)),
            Some(false)
        );
        assert_eq!(live_skip_paths_use(&view), None);
    }

    /// Design updates BX 12: `pendevo live`, `describe` and `config` show the paths with no
    /// live reload of a PHP project, also while the switch is off.
    #[test]
    fn live_answers_show_the_paths_with_no_live_reload() {
        let mut view = live_view(false, LiveState::Off, 0);
        view.project.behaviour.live_skip_paths =
            vec!["/wp-admin".to_owned(), "/wp-login.php".to_owned()];
        let status = live_status(&view, None).unwrap();
        assert_eq!(status.live_skip_paths, ["/wp-admin", "/wp-login.php"]);
        assert_eq!(
            live_skip_paths_use(&view),
            Some(vec!["/wp-admin".to_owned(), "/wp-login.php".to_owned()])
        );
    }

    #[test]
    fn the_last_lines_of_several_logs_merge_by_time() {
        let make = |label: &str, lines: &[(u64, &str)]| {
            let mut buffer = crate::logs::tail::LogBuffer::default();
            for (time_ms, text) in lines {
                buffer.push(LogLine {
                    time_ms: *time_ms,
                    source: Arc::from(label),
                    line: StyledLine::plain(text, Style::default()),
                });
            }
            LogFile {
                label: label.to_owned(),
                path: PathBuf::from(label),
                size: 0,
                rotated: Vec::new(),
                buffer: Arc::new(Mutex::new(buffer)),
            }
        };
        let files = [
            make("nginx", &[(1, "a"), (4, "d")]),
            make("php-cgi", &[(2, "b"), (3, "c")]),
        ];
        let lines = last_lines(&files, 3);
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["b", "c", "d"]);
        assert_eq!(lines[0].source, "php-cgi");
    }
}
