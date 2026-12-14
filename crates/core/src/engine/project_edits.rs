//! Project changes in the engine (spec: "New project", "Project settings", "Delete project",
//! "Reassign ports", "Reinstall dependencies", "Suggested start command"): creating a project
//! from a template on a worker thread, saving changed settings, deleting, new ports, and the
//! Use this button.

use super::projects::ProjectEntry;
use super::{Core, Event};
use crate::api::{CreateProject, NoticeLevel, RuntimeRequest, TaskKind, TaskState};
use crate::builds::version_of_pin;
use crate::catalog::ComponentKind;
use crate::catalog::download::Downloader;
use crate::catalog::install::{InstallError, Step, install, is_installed};
use crate::catalog::{Catalog, Release};
use crate::databases::tools::{ADMINER_DOMAIN, adminer_domain};
use crate::paths::Paths;
use crate::ports;
use crate::project::{
    self, DuplicateChanges, InstallStep, JsEngine, ProcessCommand, Project, ProjectId, Reservation,
    Runtime, Template, WebServer, check_conflicts, check_new_domains, reassign_ports,
    reserved_ports,
};
use crate::settings::Settings;
use crate::templates::{
    CreateStep, Creator, NewProject, RuntimeChoice, TemplateError, build_project,
};

/// PHP workers of a new PHP project (spec: "the project's PHP workers, default 4").
pub(super) const DEFAULT_WORKERS: u16 = 4;

/// Turns a create step into the task's step text and byte counts.
///
/// * `step` - what the creation does now.
///
/// Returns the text, the bytes done and the total when known.
fn describe_create(step: CreateStep) -> (String, u64, Option<u64>) {
    match step {
        CreateStep::Checking => ("Finding the latest release".to_owned(), 0, None),
        CreateStep::Package(Step::Waiting) => ("Waiting for the download".to_owned(), 0, None),
        CreateStep::Package(Step::Downloading { done, total }) => {
            ("Downloading".to_owned(), done, total)
        }
        CreateStep::Package(Step::Verifying) => ("Checking the checksum".to_owned(), 0, None),
        CreateStep::Package(Step::Unpacking { done, total }) => {
            ("Unpacking".to_owned(), done as u64, Some(total as u64))
        }
        CreateStep::Package(Step::Checking) => ("Checking".to_owned(), 0, None),
        CreateStep::Running { label } => (format!("Running {label}"), 0, None),
        CreateStep::RemovingFiles => ("Removing the files it made…".to_owned(), 0, None),
    }
}

/// Returns the major version: the part before the first dot.
///
/// * `version` - a version such as "24.11.0".
fn major(version: &str) -> &str {
    version.split('.').next().unwrap_or(version)
}

/// Returns whether a runtime change means `node_modules` must be installed again (spec:
/// "When the major version changes (or Node ↔ Bun)").
///
/// * `bin` - `<data>\\bin`, to read the versions of the pinned builds.
/// * `old` - the saved runtime.
/// * `new` - the runtime being saved.
pub(super) fn needs_reinstall(bin: &std::path::Path, old: &Runtime, new: &Runtime) -> bool {
    let node_major =
        |pin: &str| -> String { major(&version_of_pin(bin, ComponentKind::Node, pin)).to_owned() };
    match (old, new) {
        (Runtime::Js(old), Runtime::Js(new)) => {
            let kind = match new.engine {
                crate::project::JsEngine::Node => ComponentKind::Node,
                crate::project::JsEngine::Bun => ComponentKind::Bun,
            };
            let old_version = version_of_pin(bin, kind, &old.version);
            let new_version = version_of_pin(bin, kind, &new.version);
            old.engine != new.engine || major(&old_version) != major(&new_version)
        }
        (Runtime::Php(old), Runtime::Php(new)) => match (&old.node, &new.node) {
            (Some(old), Some(new)) => node_major(old) != node_major(new),
            _ => false,
        },
        _ => true,
    }
}

/// Returns whether a saved change affects the running services, so a running project must
/// restart. "Start when PenDevo opens" changes nothing that runs, and live reload and its
/// paths only rewrite the proxy route ([`changes_route`]; design updates BX 4, 12).
///
/// * `old` - the saved project.
/// * `new` - the project being saved.
///
/// Returns `true` when a running project must restart.
pub(super) fn needs_restart(old: &Project, new: &Project) -> bool {
    let mut old = old.clone();
    let mut new = new.clone();
    old.behaviour.start_on_open = false;
    new.behaviour.start_on_open = false;
    old.behaviour.live_reload = false;
    new.behaviour.live_reload = false;
    old.behaviour.live_skip_paths.clear();
    new.behaviour.live_skip_paths.clear();
    old.needs_reinstall = false;
    new.needs_reinstall = false;
    // Start with is used at the next start; the running processes do not change.
    old.start_with.clear();
    new.start_with.clear();
    old != new
}

/// Returns whether a saved change changes the project's proxy route. Live reload and its
/// paths count: their lines are in the route (design updates BX 7, 12).
///
/// * `old` - the saved project.
/// * `new` - the project being saved.
///
/// Returns `true` when the proxy must write the route again and reload.
pub(super) fn changes_route(old: &Project, new: &Project) -> bool {
    old.domain != new.domain
        || old.aliases != new.aliases
        || old.backend_port() != new.backend_port()
        || old.proxy_read_timeout_secs != new.proxy_read_timeout_secs
        || old.behaviour.live_reload != new.behaviour.live_reload
        || old.behaviour.live_skip_paths != new.behaviour.live_skip_paths
}

/// What a create worker needs, moved to its thread.
struct CreateJob {
    id: u64,
    project: Project,
    vite: crate::templates::ViteFlavour,
    open_terminal: bool,
    /// Components to install before the project is created.
    missing: Vec<Release>,
    paths: Paths,
    settings: Settings,
    downloader: Downloader,
    clock: std::sync::Arc<dyn crate::power::Clock>,
}

/// Installs the missing components, then creates the project's files and saves it. Runs on
/// a worker thread and reports through `events`.
///
/// * `job` - what to create.
/// * `cancel` - set to `true` to stop.
/// * `events` - the engine's channel.
fn run_create(
    job: CreateJob,
    cancel: &std::sync::atomic::AtomicBool,
    events: &std::sync::mpsc::Sender<Event>,
) {
    let id = job.id;
    let send_progress = |step: String, done: u64, total: Option<u64>| {
        let _ = events.send(Event::TaskProgress {
            id,
            step,
            done,
            total,
        });
    };
    for release in &job.missing {
        let name = format!("{} {}", release.kind.display_name(), release.version);
        let mut progress = |step: Step| {
            let (text, done, total) = match step {
                Step::Waiting => (format!("Waiting for the download of {name}"), 0, None),
                Step::Downloading { done, total } => (format!("Downloading {name}"), done, total),
                Step::Verifying => (format!("Checking {name}"), 0, None),
                Step::Unpacking { done, total } => {
                    (format!("Unpacking {name}"), done as u64, Some(total as u64))
                }
                Step::Checking => (format!("Checking {name}"), 0, None),
            };
            send_progress(text, done, total);
        };
        let result = install(
            &job.downloader,
            release,
            &job.paths.bin(),
            &job.paths.downloads(),
            &mut progress,
            cancel,
        );
        if let Some(state) = install_failure_state(&name, result) {
            let _ = events.send(Event::ProjectCreated {
                id,
                result: Err(state),
                open_terminal: false,
            });
            return;
        }
    }
    let creator = Creator {
        task: id,
        paths: &job.paths,
        settings: &job.settings,
        downloader: &job.downloader,
        clock: job.clock.clone(),
    };
    let mut progress = |step: CreateStep| {
        let (text, done, total) = describe_create(step);
        send_progress(text, done, total);
    };
    let result = creator.create(&job.project, job.vite, &mut progress, cancel);
    if let Err(error @ TemplateError::LeftAfterCancel { .. }) = &result {
        let _ = events.send(Event::Notice {
            level: NoticeLevel::Warning,
            text: error.to_string(),
        });
    }
    let result = result
        .map(|()| Box::new(job.project))
        .map_err(create_failure_state);
    let _ = events.send(Event::ProjectCreated {
        id,
        result,
        open_terminal: job.open_terminal,
    });
}

/// Returns how the install of a component a create needs ended, when it stopped the create.
/// A build that is already installed (an install from Components finished first) is what the
/// create needs, so it goes on. Like [`create_failure_state`], the cancel flag is not read
/// again: a Cancel pressed after a failure leaves it a failure.
///
/// * `name` - the component and version, such as "PHP 8.4.15".
/// * `result` - what the install returned.
///
/// Returns `None` when the create goes on, or the state it ends with.
fn install_failure_state(
    name: &str,
    result: Result<crate::builds::Build, InstallError>,
) -> Option<TaskState> {
    match result {
        Ok(_) | Err(InstallError::AlreadyInstalled { .. }) => None,
        Err(error) if error.is_cancelled() => Some(TaskState::Cancelled),
        Err(error) => Some(TaskState::Failed {
            message: format!("{name} could not be installed. {error}"),
        }),
    }
}

/// Returns how a create that did not finish ended. [`Creator::create`] has already told a
/// Cancel from a failure, so the cancel flag is not read again: a Cancel pressed after a
/// failure leaves it a failure.
///
/// * `error` - what the create returned.
fn create_failure_state(error: TemplateError) -> TaskState {
    if error.is_cancelled() {
        TaskState::Cancelled
    } else {
        TaskState::Failed {
            message: error.to_string(),
        }
    }
}

impl Core {
    /// Lists what other projects, instances and shared services reserve, for the conflict
    /// check of a new or changed project.
    ///
    /// * `except` - the project being changed, left out of the list.
    pub(super) fn reservations(&self, except: Option<&ProjectId>) -> Vec<Reservation> {
        let mut list = Vec::new();
        for entry in &self.projects {
            if Some(&entry.project.name) != except {
                list.push(Reservation::of_project(&entry.project));
            }
        }
        for project in &self.creating {
            if Some(&project.name) != except {
                list.push(Reservation::of_project(project));
            }
        }
        for entry in &self.instances {
            list.push(entry.instance.reservation());
        }
        let ranges = &self.settings.ports;
        list.push(Reservation {
            owner: "the Web proxy".to_owned(),
            name: Some("proxy".to_owned()),
            domains: Vec::new(),
            ports: vec![self.settings.proxy.port],
        });
        list.push(Reservation {
            owner: "Mailpit".to_owned(),
            name: Some("mailpit".to_owned()),
            domains: Vec::new(),
            ports: vec![ranges.mailpit_smtp, ranges.mailpit_ui],
        });
        let mut adminer_ports = Vec::new();
        if let Some(port) = self.adminer.port_if_up() {
            adminer_ports.push(port);
        }
        // Adminer answers on the domain suffix and on its .localhost twin.
        let mut adminer_domains = vec![adminer_domain(&self.settings.proxy.domain_suffix)];
        if !adminer_domains
            .iter()
            .any(|domain| domain == ADMINER_DOMAIN)
        {
            adminer_domains.push(ADMINER_DOMAIN.to_owned());
        }
        list.push(Reservation {
            owner: "Adminer".to_owned(),
            name: Some("adminer".to_owned()),
            domains: adminer_domains,
            ports: adminer_ports,
        });
        list
    }

    /// Builds the project record of a New project request and checks it against everything
    /// else. Nothing is written.
    ///
    /// * `request` - the form.
    ///
    /// Returns the project, or a message for the user.
    pub(super) fn project_from_request(&self, request: &CreateProject) -> Result<Project, String> {
        let runtime = match &request.runtime {
            RuntimeRequest::Php {
                php,
                web_server,
                web_server_version,
                node,
            } => RuntimeChoice::Php {
                php: php.clone(),
                web_server: WebServer {
                    kind: *web_server,
                    version: web_server_version.clone(),
                },
                node: node.clone(),
                workers: DEFAULT_WORKERS,
            },
            RuntimeRequest::Js { engine, version } => RuntimeChoice::Js {
                engine: *engine,
                version: version.clone(),
            },
        };
        let new = NewProject {
            name: request.name.trim().to_owned(),
            folder: request.folder.clone(),
            domain: request.domain.clone(),
            aliases: request.aliases.clone(),
            template: request.template,
            runtime,
        };
        let reservations = self.reservations(None);
        let mut reserved = reserved_ports(&reservations);
        if let Some(port) = request.port {
            // The chosen port must not be picked again for the php-cgi block.
            reserved.push(port);
        }
        let mut project = build_project(&new, &self.settings.ports, &reserved, &ports::is_free)
            .map_err(|error| error.to_string())?;
        if let Some(port) = request.port {
            match &mut project.runtime {
                Runtime::Php(php) => php.backend_port = port,
                Runtime::Js(js) => js.app_port = port,
            }
            if !ports::is_free(port) {
                return Err(format!(
                    "Port {port} is used by another program. Pick another port or leave it on Auto."
                ));
            }
        }
        if let Some(commands) = &request.commands {
            project.commands = commands.clone();
        }
        if let Some(web_root) = &request.web_root {
            project.web_root = web_root.clone();
        }
        project.start_with = self.known_instances(&request.start_with);
        check_conflicts(&project, None, &reservations).map_err(|error| error.to_string())?;
        check_new_domains(None, &project, &self.settings.proxy.domain_suffix)?;
        Ok(project)
    }

    /// Lists the catalog releases a new project needs that are not installed yet: its
    /// runtime versions, and Composer for Laravel.
    ///
    /// * `project` - the new project.
    ///
    /// Returns the releases, or a message naming a version the catalog does not have (or
    /// saying that Laravel needs Composer 2 when only Composer 1 is installed).
    fn missing_components(&self, project: &Project) -> Result<Vec<Release>, String> {
        let bin = self.paths.bin();
        let mut wanted = project.components();
        let has_composer =
            !crate::catalog::install::installed_versions(&bin, ComponentKind::Composer).is_empty();
        // Only Composer 1 is installed: say so before any download (Packagist no longer
        // serves Composer 1).
        if project.template == Template::Laravel
            && has_composer
            && !crate::templates::has_composer_2(&bin)
        {
            return Err(crate::templates::TemplateError::ComposerTwoNeeded.to_string());
        }
        if project.template == Template::Laravel && !has_composer {
            let newest = newest_release(&self.catalog, ComponentKind::Composer)
                .ok_or("Laravel needs Composer, and the catalog has no Composer version.")?;
            wanted.push((ComponentKind::Composer, newest.version.clone()));
        }
        let mut missing = Vec::new();
        for (kind, version) in wanted {
            if is_installed(&bin, kind, &version) {
                continue;
            }
            let Some(release) = self.catalog.find(kind, &version) else {
                return Err(format!(
                    "{} {version} is not installed and not in the catalog. Pick another version.",
                    kind.display_name()
                ));
            };
            missing.push(release.clone());
        }
        Ok(missing)
    }

    /// Creates a project from New project on a worker thread: installs missing versions,
    /// creates the files from the template and saves the project. The progress and the
    /// result are a task the dialog follows.
    ///
    /// * `request` - the form.
    pub(super) fn create_project(&mut self, request: CreateProject) {
        let name = request.name.trim().to_owned();
        let (id, cancel) = self.add_task(TaskKind::CreateProject { name }, "Checking");
        let checked = self
            .project_from_request(&request)
            .and_then(|project| Ok((self.missing_components(&project)?, project)));
        let (missing, project) = match checked {
            Ok(found) => found,
            Err(message) => {
                self.finish_task_quietly(id, TaskState::Failed { message });
                return;
            }
        };
        self.creating.push(project.clone());
        let job = CreateJob {
            id,
            project,
            vite: request.vite,
            open_terminal: request.open_terminal,
            missing,
            paths: self.paths.clone(),
            settings: self.settings.clone(),
            downloader: self.downloader.clone(),
            clock: self.clock(),
        };
        let events = self.events.clone();
        std::thread::spawn(move || run_create(job, &cancel, &events));
    }

    /// Applies the end of a project creation.
    ///
    /// * `id` - the creation task.
    /// * `result` - the saved project, or how the task ended.
    /// * `open_terminal` - open a terminal in the new folder.
    pub(super) fn on_project_created(
        &mut self,
        id: u64,
        result: Result<Box<Project>, TaskState>,
        open_terminal: bool,
    ) {
        let name = self.task_project_name(id);
        self.creating
            .retain(|project| Some(project.name.as_str()) != name.as_deref());
        self.rescan_installed();
        match result {
            Ok(project) => {
                let id_of_project = project.name.clone();
                let mut entry = ProjectEntry::new(*project);
                entry.read_folder();
                self.projects.push(entry);
                self.check_project_at(self.projects.len() - 1);
                self.sync_folder_watch();
                self.finish_task_quietly(id, TaskState::Done);
                self.notify(
                    NoticeLevel::Success,
                    format!("Project {id_of_project} created."),
                );
                self.reload_proxy(true);
                if open_terminal {
                    self.handle(crate::api::Command::OpenTerminal(id_of_project));
                }
            }
            Err(state) => self.finish_task_quietly(id, state),
        }
    }

    /// Returns the project name of a creation task.
    ///
    /// * `id` - the task.
    fn task_project_name(&self, id: u64) -> Option<String> {
        for entry in &self.tasks {
            if entry.task.id == id
                && let TaskKind::CreateProject { name } = &entry.task.kind
            {
                return Some(name.clone());
            }
        }
        None
    }

    /// Moves every project's domain and aliases to a new suffix (`shop.localhost` →
    /// `shop.test`) after the suffix changed in Settings, then rewrites the proxy routes. No
    /// project restarts: only the proxy uses the names.
    ///
    /// * `old` - the previous suffix, without its dot.
    /// * `new` - the new suffix, without its dot.
    pub(super) fn move_domains(&mut self, old: &str, new: &str) {
        let mut moved = 0;
        let mut failures = Vec::new();
        for index in 0..self.projects.len() {
            let Some(changed) =
                crate::domains::project_with_suffix(&self.projects[index].project, old, new)
            else {
                continue;
            };
            match project::save(self.paths.data(), &changed) {
                Ok(()) => {
                    self.projects[index].project = changed;
                    moved += 1;
                }
                Err(error) => failures.push(error.to_string()),
            }
        }
        for failure in failures {
            self.notify(NoticeLevel::Error, failure);
        }
        if moved > 0 {
            self.reload_proxy(true);
        }
        self.notify(
            NoticeLevel::Success,
            format!(
                "Domain suffix is now .{new}; {moved} project(s) moved. The .{} names keep working through the proxy.",
                crate::domains::DEFAULT_SUFFIX
            ),
        );
    }

    /// Adds the site address settings to the `wp-config.php` of WordPress projects (after a
    /// new domain suffix or domain), backing the file up first and removing the copy once the
    /// change is written. Tells the user what happened to each project.
    ///
    /// * `names` - the projects.
    pub(super) fn add_wordpress_site_address(&mut self, names: &[ProjectId]) {
        let now = time::OffsetDateTime::now_utc();
        let stamp = format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        for name in names {
            let Some(index) = self.project_index(name) else {
                continue;
            };
            let web_root = self.projects[index].project.web_root_path();
            let result =
                crate::wordpress::add_site_address(&self.paths, name.as_str(), &web_root, &stamp);
            self.projects[index].read_folder();
            self.check_project_at(index);
            match result {
                Ok(true) => self.notify(
                    NoticeLevel::Success,
                    format!("{name}: WordPress now uses the address it is opened on."),
                ),
                Ok(false) => {}
                Err(error) => self.notify(
                    NoticeLevel::Error,
                    format!(
                        "{name}: {error} Add WP_HOME and WP_SITEURL to wp-config.php by hand (user guide › Projects › WordPress and a new domain)."
                    ),
                ),
            }
        }
    }

    /// Saves changed project settings. A running project restarts when something it runs
    /// changed; the proxy reloads when the route changed. A save based on a copy of the
    /// project that has changed since is refused (roadmap 42.4). The outcome is kept under
    /// the save's request id.
    ///
    /// * `save` - the project as edited, the copy it was based on and the request id.
    pub(super) fn save_project(&mut self, save: crate::api::Save<Project>) {
        let request = save.request;
        let changed = save.value;
        let Some(index) = self.project_index(&changed.name) else {
            self.refuse_save(
                request,
                NoticeLevel::Error,
                format!("{} is not a project any more.", changed.name),
            );
            return;
        };
        if let Some(based_on) = &save.based_on
            && !self.projects[index].project.same_base(based_on)
        {
            self.refuse_save(
                request,
                NoticeLevel::Error,
                format!(
                    "{} changed elsewhere (another page, the tray or the pendevo command) while \
                     this change was made, so it was not saved. Look at the new values, then save \
                     again.",
                    changed.name
                ),
            );
            return;
        }
        if self.projects[index].is_busy() {
            self.refuse_save(
                request,
                NoticeLevel::Warning,
                format!(
                    "{} is starting or stopping. Save again when it is done.",
                    changed.name
                ),
            );
            return;
        }
        let reservations = self.reservations(Some(&changed.name));
        if let Err(error) =
            check_conflicts(&changed, Some(&self.projects[index].project), &reservations)
        {
            self.refuse_save(request, NoticeLevel::Error, error.to_string());
            return;
        }
        let old = self.projects[index].project.clone();
        if let Err(message) =
            check_new_domains(Some(&old), &changed, &self.settings.proxy.domain_suffix)
        {
            self.refuse_save(request, NoticeLevel::Error, message);
            return;
        }
        if let Some(message) = refused_runtime_change(&old, &changed, &ports::is_free) {
            self.refuse_save(request, NoticeLevel::Error, message);
            return;
        }
        let mut changed = changed;
        // The parked origin is the engine's own; the page's copy may be older (roadmap 39).
        changed.parked = old.parked.clone();
        if changed != old {
            changed.mark_changed_by_owner();
        }
        if needs_reinstall(&self.paths.bin(), &old.runtime, &changed.runtime) {
            changed.needs_reinstall = true;
        }
        if let Err(error) = project::save(self.paths.data(), &changed) {
            self.refuse_save(request, NoticeLevel::Error, error.to_string());
            return;
        }
        let restart = needs_restart(&old, &changed) && self.projects[index].is_up();
        let route = changes_route(&old, &changed);
        let environment_changed =
            old.runtime != changed.runtime || old.environment != changed.environment;
        let switched_off = old.behaviour.live_reload && !changed.behaviour.live_reload;
        let name = changed.name.clone();
        self.projects[index].project = changed;
        self.projects[index].read_folder();
        self.check_project_at(index);
        if switched_off {
            // The open pages stop listening before the route loses its script.
            self.live_switched_off(name.as_str());
        }
        self.sync_folder_watch();
        self.rescan_installed();
        let text = if restart {
            self.restart_after_save(&name)
        } else {
            format!("{name} saved.")
        };
        self.notify(NoticeLevel::Success, text.clone());
        self.record_save(request, true, text);
        if route {
            self.reload_proxy(true);
        }
        if environment_changed {
            self.refresh_activate(&name);
        }
        self.ensure_xdebug_dll(&name);
    }

    /// Adds a copy of a project that runs on another version and shares its code folder
    /// (Duplicate with another version, design updates A). Nothing is installed: the dialog
    /// only offers installed builds.
    ///
    /// * `source` - the project to copy.
    /// * `changes` - the name, domain, version, web server and commands kept.
    pub(super) fn duplicate_project(&mut self, source: &ProjectId, changes: &DuplicateChanges) {
        let Some(index) = self.project_index(source) else {
            self.notify(
                NoticeLevel::Error,
                format!("{source} is not a project any more."),
            );
            return;
        };
        let reservations = self.reservations(None);
        let copy = match project::duplicate(
            &self.projects[index].project,
            changes,
            &self.settings.ports,
            &reserved_ports(&reservations),
            &ports::is_free,
        ) {
            Ok(copy) => copy,
            Err(message) => {
                self.notify(NoticeLevel::Error, message);
                return;
            }
        };
        if let Err(error) = check_conflicts(&copy, None, &reservations) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        if let Err(message) = check_new_domains(None, &copy, &self.settings.proxy.domain_suffix) {
            self.notify(NoticeLevel::Error, message);
            return;
        }
        if let Err(error) = project::save(self.paths.data(), &copy) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        let name = copy.name.clone();
        let mut entry = ProjectEntry::new(copy);
        entry.read_folder();
        self.projects.push(entry);
        self.check_project_at(self.projects.len() - 1);
        self.sync_folder_watch();
        self.rescan_installed();
        self.notify(
            NoticeLevel::Success,
            format!("{name} created. It uses the folder of {source}."),
        );
        self.reload_proxy(true);
    }

    /// Gives a stopped project new ports for every port that another program holds now
    /// (spec: "Reassign port").
    ///
    /// * `name` - the project.
    pub(super) fn reassign_project_ports(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.projects[index].is_up() || self.projects[index].is_busy() {
            self.notify(
                NoticeLevel::Warning,
                format!("Stop {name} before reassigning its ports."),
            );
            return;
        }
        let reserved = reserved_ports(&self.reservations(Some(name)));
        let mut project = self.projects[index].project.clone();
        let changes = match reassign_ports(
            &mut project,
            &[],
            &self.settings.ports,
            &reserved,
            &ports::is_free,
        ) {
            Ok(changes) => changes,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.to_string());
                return;
            }
        };
        if changes.is_empty() {
            self.notify(
                NoticeLevel::Info,
                format!("Every port of {name} is free. Nothing changed."),
            );
            return;
        }
        if let Err(error) = project::save(self.paths.data(), &project) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        let mut lines = Vec::new();
        for change in &changes {
            lines.push(format!(":{} → :{}", change.old, change.new));
        }
        self.projects[index].project = project;
        self.projects[index].read_folder();
        self.check_project_at(index);
        self.notify(
            NoticeLevel::Success,
            format!("New ports for {name}: {}.", lines.join(", ")),
        );
        self.reload_proxy(true);
    }

    /// Marks a project's Node or Bun packages for a clean install. A running project
    /// restarts at once; a stopped one reinstalls at its next start.
    ///
    /// * `name` - the project.
    pub(super) fn reinstall_dependencies(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let has_js_install = self.projects[index]
            .project
            .commands
            .install
            .iter()
            .any(|step| matches!(step, InstallStep::Node | InstallStep::Bun));
        if !has_js_install {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} has no npm or Bun install step. Add one in On start commands."),
            );
            return;
        }
        if self.projects[index].is_busy() {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} is starting or stopping. Try again when it is done."),
            );
            return;
        }
        let mut project = self.projects[index].project.clone();
        project.needs_reinstall = true;
        if let Err(error) = project::save(self.paths.data(), &project) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.projects[index].project = project;
        if self.projects[index].is_up() {
            self.stop_project(name, true);
        } else {
            self.notify(
                NoticeLevel::Info,
                format!("{name} reinstalls its dependencies at the next start."),
            );
        }
    }

    /// Changes whether a project starts when PenDevo opens (the ··· menu checkbox). It saves
    /// at once and never restarts the project.
    ///
    /// * `name` - the project.
    /// * `on` - start it on open.
    pub(super) fn set_project_start_on_open(&mut self, name: &ProjectId, on: bool) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let mut project = self.projects[index].project.clone();
        if project.behaviour.start_on_open == on {
            return;
        }
        project.behaviour.start_on_open = on;
        project.mark_changed_by_owner();
        if let Err(error) = project::save(self.paths.data(), &project) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.projects[index].project = project;
        self.dirty = true;
    }

    /// Saves the suggested start command of a project that is not set up yet (Use this).
    ///
    /// * `name` - the project.
    pub(super) fn use_suggestion(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let Some(command) = self.projects[index].suggested_command() else {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} has no suggested start command."),
            );
            return;
        };
        let mut project = self.projects[index].project.clone();
        let install = match &project.runtime {
            Runtime::Js(js) if js.engine == JsEngine::Bun => InstallStep::Bun,
            _ => InstallStep::Node,
        };
        if !project.commands.install.contains(&install) {
            project.commands.install.push(install);
        }
        project.commands.processes = vec![ProcessCommand {
            name: "dev".to_owned(),
            command,
            auto_restart: false,
        }];
        project.mark_changed_by_owner();
        if let Err(error) = project::save(self.paths.data(), &project) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.projects[index].project = project;
        self.projects[index].read_folder();
        self.check_project_at(index);
        self.notify(
            NoticeLevel::Success,
            format!("{name} has its start command. Press Start to run it."),
        );
    }

    /// Adds the watch script of a PHP project to On start (the blue bar's Add to On start,
    /// design updates BX 5): a process named after the script and the package install before
    /// start. Saves the project and says what it runs from its next start; a running project
    /// is not restarted.
    ///
    /// * `name` - the project.
    pub(super) fn add_watch_script(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        if self.projects[index].is_busy() {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} is starting or stopping. Save again when it is done."),
            );
            return;
        }
        let entry = &self.projects[index];
        let Some(found) = entry.found_watch_script() else {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} has no watch script to add."),
            );
            return;
        };
        let has_node = matches!(&entry.project.runtime, Runtime::Php(php) if php.node.is_some());
        if !has_node {
            self.notify(
                NoticeLevel::Warning,
                format!("Pick a Node.js version for {name} on the Runtime tab first."),
            );
            return;
        }
        let mut project = entry.project.clone();
        if !project.commands.install.contains(&InstallStep::Node) {
            project.commands.install.push(InstallStep::Node);
        }
        let process_name = unused_process_name(&project, &found.script);
        project.commands.processes.push(ProcessCommand {
            name: process_name,
            command: found.command.clone(),
            auto_restart: false,
        });
        project.mark_changed_by_owner();
        if let Err(error) = project::save(self.paths.data(), &project) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.projects[index].project = project;
        self.projects[index].read_folder();
        self.check_project_at(index);
        self.dirty = true;
        self.notify(
            NoticeLevel::Success,
            format!("{name} runs {} from its next start.", found.command),
        );
    }
}

/// Returns a process name for a new On start process that no process of the project has.
///
/// * `project` - the project.
/// * `wanted` - the name to use when it is free; a number is added when it is not.
fn unused_process_name(project: &Project, wanted: &str) -> String {
    let taken = |name: &str| {
        project
            .commands
            .processes
            .iter()
            .any(|process| process.name == name)
    };
    if !taken(wanted) {
        return wanted.to_owned();
    }
    let mut number = 2;
    loop {
        let name = format!("{wanted}-{number}");
        if !taken(&name) {
            return name;
        }
        number += 1;
    }
}

/// Returns why a saved change of a project's runtime is refused, as `pendevo config` refuses
/// it (roadmap 42.8): a new main port (the backend port of a PHP project, the app port of a
/// Node.js or Bun one) that another program uses, or a Laravel project set to no Node.js.
///
/// * `old` - the project as it was.
/// * `changed` - the project as edited.
/// * `is_free` - whether a port can be bound right now.
///
/// Returns the refusal, or `None` when the change can be saved.
fn refused_runtime_change(
    old: &Project,
    changed: &Project,
    is_free: &dyn Fn(ports::Port) -> bool,
) -> Option<String> {
    let main_port = |runtime: &Runtime| match runtime {
        Runtime::Php(php) => php.backend_port,
        Runtime::Js(js) => js.app_port,
    };
    let port = main_port(&changed.runtime);
    if port != main_port(&old.runtime) && !is_free(port) {
        return Some(format!(
            "Port {} is used by another program. Pick another port.",
            port.0
        ));
    }
    let had_node = matches!(&old.runtime, Runtime::Php(php) if php.node.is_some());
    let has_node = matches!(&changed.runtime, Runtime::Php(php) if php.node.is_some());
    if changed.template == Template::Laravel && had_node && !has_node {
        return Some(format!(
            "{} is a Laravel project and needs a Node.js for Vite.",
            changed.name
        ));
    }
    None
}

/// Returns the newest release of a component in the catalog.
///
/// * `catalog` - the catalog.
/// * `kind` - the component.
fn newest_release(catalog: &Catalog, kind: ComponentKind) -> Option<&Release> {
    catalog.releases(kind).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Save;
    use crate::ports::Port;
    use crate::project::{JsRuntime, PhpRuntime};
    use crate::settings::WebServerKind;

    fn js(engine: JsEngine, version: &str) -> Runtime {
        Runtime::Js(JsRuntime {
            engine,
            version: version.to_owned(),
            app_port: Port(3000),
        })
    }

    fn php(node: Option<&str>) -> Runtime {
        Runtime::Php(PhpRuntime {
            php: "8.4.15".to_owned(),
            web_server: WebServer {
                kind: WebServerKind::Nginx,
                version: "1.30.8".to_owned(),
            },
            backend_port: Port(8080),
            fastcgi_port: Port(9100),
            workers: 4,
            node: node.map(str::to_owned),
        })
    }

    /// The project page refuses what `pendevo config` refuses (roadmap 42.8): a new port that
    /// another program uses, and a Laravel project without a Node.js.
    #[test]
    fn a_save_refuses_a_busy_port_and_laravel_without_node() {
        let old = crate::project::tests::php_project("shop", 8080, 9100);
        let free = |_: Port| true;
        let taken = |_: Port| false;
        assert_eq!(refused_runtime_change(&old, &old, &taken), None);
        let mut moved = old.clone();
        if let Runtime::Php(php) = &mut moved.runtime {
            php.backend_port = Port(8090);
        }
        assert_eq!(
            refused_runtime_change(&old, &moved, &taken).as_deref(),
            Some("Port 8090 is used by another program. Pick another port.")
        );
        assert_eq!(refused_runtime_change(&old, &moved, &free), None);

        let mut laravel = old;
        laravel.template = Template::Laravel;
        laravel.runtime = php(Some("22.12.0"));
        let mut without = laravel.clone();
        without.runtime = php(None);
        assert!(
            refused_runtime_change(&laravel, &without, &free)
                .unwrap()
                .contains("needs a Node.js for Vite")
        );
        without.template = Template::Blank;
        laravel.template = Template::Blank;
        assert_eq!(refused_runtime_change(&laravel, &without, &free), None);
    }

    #[test]
    fn a_failed_create_stays_failed_when_cancel_comes_after_it() {
        // The cancel flag is not an input: only the error says whether the create was
        // cancelled, so a Cancel pressed after a failure cannot hide it.
        let failure = TemplateError::FolderNotEmpty {
            path: std::path::PathBuf::from("C:/www/shop"),
        };
        assert!(matches!(
            create_failure_state(failure),
            TaskState::Failed { message } if message.contains("is not empty")
        ));
        let cancelled = TemplateError::Download(crate::catalog::download::DownloadError::Cancelled);
        assert_eq!(create_failure_state(cancelled), TaskState::Cancelled);
    }

    /// A component install that failed stays a failure even when Cancel came after it, and a
    /// build that an install from Components put in place first lets the create go on.
    #[test]
    fn a_component_install_ends_a_create_by_its_error() {
        let failed = InstallError::CheckFailed {
            program: std::path::PathBuf::from("php.exe"),
            message: "it exited with code 1.".to_owned(),
        };
        assert!(matches!(
            install_failure_state("PHP 8.4.15", Err(failed)),
            Some(TaskState::Failed { message }) if message.starts_with("PHP 8.4.15 could not be installed.")
        ));
        assert_eq!(
            install_failure_state("PHP 8.4.15", Err(InstallError::Cancelled)),
            Some(TaskState::Cancelled)
        );
        let already = InstallError::AlreadyInstalled {
            kind: ComponentKind::Php,
            version: "8.4.15".to_owned(),
            path: std::path::PathBuf::from("bin/php/php-8.4.15"),
        };
        assert_eq!(install_failure_state("PHP 8.4.15", Err(already)), None);
    }

    /// A create that fails at once is kept with its message after its task has left the
    /// snapshot, so New project shows the failure instead of Creating….
    #[test]
    fn a_create_that_fails_at_once_is_kept_for_the_dialog() {
        let root = test_root("ended-create");
        let mut core = test_core(&root);
        let runtime = RuntimeRequest::Php {
            php: "9.9.9".to_owned(),
            web_server: WebServerKind::Nginx,
            web_server_version: "1.30.8".to_owned(),
            node: None,
        };
        core.create_project(request("shop", &root.join("www").join("shop"), runtime));
        core.tasks.clear();
        let ended = core.ended_creates.last().expect("the create was not kept");
        assert!(matches!(
            &ended.state,
            TaskState::Failed { message } if message.contains("9.9.9")
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Adminer keeps both its names: the one on the domain suffix and the .localhost twin.
    #[test]
    fn adminer_reserves_its_name_on_the_suffix_and_on_localhost() {
        let root = test_root("adminer-names");
        let mut core = test_core(&root);
        core.settings.proxy.domain_suffix = "test".to_owned();
        let adminer = core
            .reservations(None)
            .into_iter()
            .find(|reservation| reservation.owner == "Adminer")
            .expect("Adminer reserves nothing");
        assert_eq!(adminer.domains, ["adminer.test", "adminer.localhost"]);
        core.settings.proxy.domain_suffix = "localhost".to_owned();
        let adminer = core
            .reservations(None)
            .into_iter()
            .find(|reservation| reservation.owner == "Adminer")
            .expect("Adminer reserves nothing");
        assert_eq!(adminer.domains, ["adminer.localhost"]);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_clean_up_after_cancel_has_its_own_step_text() {
        let (text, _, total) = describe_create(CreateStep::RemovingFiles);
        assert_eq!(text, "Removing the files it made…");
        assert_eq!(total, None);
    }

    /// Design updates BX 4: switching live reload rewrites the proxy route and restarts
    /// nothing; a change that restarts still does with the switch changed alongside.
    #[test]
    fn live_reload_reloads_the_proxy_and_restarts_nothing() {
        let old = crate::project::tests::php_project("blog", 8080, 9100);
        let mut switched = old.clone();
        switched.behaviour.live_reload = true;
        assert!(!needs_restart(&old, &switched));
        assert!(changes_route(&old, &switched));
        assert!(!needs_restart(&switched, &old));
        assert!(changes_route(&switched, &old));

        assert!(!changes_route(&old, &old));
        let mut other = switched;
        other.behaviour.restart_on_crash = true;
        assert!(needs_restart(&old, &other));
    }

    /// Design updates BX 12: changing the paths without live reload rewrites the proxy route
    /// and restarts nothing.
    #[test]
    fn live_skip_paths_reload_the_proxy_and_restart_nothing() {
        let old = crate::project::tests::php_project("blog", 8080, 9100);
        let mut changed = old.clone();
        changed.behaviour.live_skip_paths = vec!["/wp-admin".to_owned()];
        assert!(!needs_restart(&old, &changed));
        assert!(changes_route(&old, &changed));
        assert!(!needs_restart(&changed, &old));
        assert!(changes_route(&changed, &old));
    }

    #[test]
    fn a_major_or_engine_change_needs_a_reinstall() {
        let node_24 = js(JsEngine::Node, "24.11.0");
        assert!(!needs_reinstall(
            std::path::Path::new("no-bin"),
            &node_24,
            &js(JsEngine::Node, "24.12.1")
        ));
        assert!(needs_reinstall(
            std::path::Path::new("no-bin"),
            &node_24,
            &js(JsEngine::Node, "22.20.0")
        ));
        assert!(needs_reinstall(
            std::path::Path::new("no-bin"),
            &node_24,
            &js(JsEngine::Bun, "1.3.2")
        ));
        assert!(!needs_reinstall(
            std::path::Path::new("no-bin"),
            &php(Some("24.1.0")),
            &php(Some("24.2.0"))
        ));
        assert!(needs_reinstall(
            std::path::Path::new("no-bin"),
            &php(Some("24.1.0")),
            &php(Some("22.2.0"))
        ));
        assert!(!needs_reinstall(
            std::path::Path::new("no-bin"),
            &php(None),
            &php(Some("22.2.0"))
        ));
    }

    /// Makes a folder for one test, empty.
    fn test_root(name: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("pendevo-edits-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// Loads an engine on a test folder, with PHP, Nginx and Node.js marked as installed.
    fn test_core(root: &std::path::Path) -> Core {
        let paths = Paths::at(root);
        paths.create_folders().unwrap();
        for (kind, version) in [
            (ComponentKind::Php, "8.4.15"),
            (ComponentKind::Nginx, "1.30.8"),
            (ComponentKind::Node, "24.11.0"),
        ] {
            crate::builds::resolve::fake_build(&paths.bin(), kind, version, version);
        }
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let repaint: super::super::Repaint = std::sync::Arc::new(|| {});
        Core::load(paths, slot, repaint).0
    }

    /// Applies worker reports until a project creation ends.
    fn wait_for_creation(core: &mut Core) {
        loop {
            let event = core
                .events_in
                .recv_timeout(std::time::Duration::from_secs(20))
                .expect("the creation did not end");
            let done = matches!(event, Event::ProjectCreated { .. });
            core.on_event(event);
            if done {
                return;
            }
        }
    }

    fn request(name: &str, folder: &std::path::Path, runtime: RuntimeRequest) -> CreateProject {
        CreateProject {
            start_with: Vec::new(),
            name: name.to_owned(),
            folder: folder.to_path_buf(),
            domain: format!("{name}.localhost"),
            aliases: Vec::new(),
            template: Template::Blank,
            runtime,
            commands: None,
            vite: crate::templates::ViteFlavour::React,
            port: None,
            open_terminal: false,
            web_root: None,
        }
    }

    fn task_state(core: &Core, name: &str) -> Option<TaskState> {
        for entry in &core.tasks {
            if entry.task.kind
                == (TaskKind::CreateProject {
                    name: name.to_owned(),
                })
            {
                return Some(entry.task.state.clone());
            }
        }
        None
    }

    #[test]
    fn start_when_pendevo_opens_is_saved_at_once() {
        let root = test_root("start-on-open");
        let mut core = test_core(&root);
        let folder = root.join("www").join("shop");
        let php_request = RuntimeRequest::Php {
            php: "8.4.15".to_owned(),
            web_server: WebServerKind::Nginx,
            web_server_version: "1.30.8".to_owned(),
            node: None,
        };
        core.create_project(request("shop", &folder, php_request));
        wait_for_creation(&mut core);
        let name = ProjectId::new("shop").unwrap();
        core.set_project_start_on_open(&name, true);
        let saved = project::load_all(core.paths.data())
            .0
            .into_iter()
            .find(|project| project.name == name)
            .unwrap();
        assert!(saved.behaviour.start_on_open);
        core.set_project_start_on_open(&name, false);
        let index = core.project_index(&name).unwrap();
        assert!(!core.projects[index].project.behaviour.start_on_open);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removing_a_pecl_extension_turns_it_off_in_projects() {
        let root = test_root("pecl-remove");
        let mut core = test_core(&root);
        let folder = root.join("www").join("shop");
        let php_request = RuntimeRequest::Php {
            php: "8.4.15".to_owned(),
            web_server: WebServerKind::Nginx,
            web_server_version: "1.30.8".to_owned(),
            node: None,
        };
        core.create_project(request("shop", &folder, php_request));
        wait_for_creation(&mut core);
        let name = ProjectId::new("shop").unwrap();
        let index = core.project_index(&name).unwrap();
        let mut changed = core.projects[index].project.clone();
        changed.php.extensions.insert("redis".to_owned(), true);
        project::save(core.paths.data(), &changed).unwrap();
        core.projects[index].project = changed;

        let row = core
            .installed
            .iter()
            .find(|row| row.kind == ComponentKind::Php)
            .unwrap()
            .clone();
        let dll = crate::catalog::pecl::extension_dll(&row.folder, "redis");
        std::fs::create_dir_all(dll.parent().unwrap()).unwrap();
        std::fs::write(&dll, b"x").unwrap();
        core.rescan_installed();
        let php = row.id.unwrap();
        let listed = core
            .installed
            .iter()
            .find(|row| row.id.as_deref() == Some(php.as_str()))
            .unwrap();
        assert!(
            listed
                .php_extensions
                .iter()
                .any(|extension| extension.name == "redis" && extension.pecl)
        );
        assert!(listed.pecl_offers.iter().all(|offer| offer.name != "redis"));

        core.remove_pecl_extension(&php, "redis");
        assert!(!dll.exists());
        let saved = project::load_all(core.paths.data())
            .0
            .into_iter()
            .find(|project| project.name == name)
            .unwrap();
        assert!(saved.php.extensions.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_suffix_moves_every_project_domain() {
        let root = test_root("suffix");
        let mut core = test_core(&root);
        core.dns_address = "127.0.0.1:0".parse().unwrap();
        let folder = root.join("www").join("shop");
        let php_request = RuntimeRequest::Php {
            php: "8.4.15".to_owned(),
            web_server: WebServerKind::Nginx,
            web_server_version: "1.30.8".to_owned(),
            node: None,
        };
        let mut create = request("shop", &folder, php_request);
        create.aliases = vec!["www.shop.localhost".to_owned()];
        core.create_project(create);
        wait_for_creation(&mut core);

        // An unsafe suffix is refused and nothing changes.
        let mut settings = core.settings.clone();
        settings.proxy.domain_suffix = "dev".to_owned();
        core.save_settings(*Save::new(settings, None));
        assert_eq!(core.settings.proxy.domain_suffix, "localhost");
        // Only reserved suffixes are taken now (design updates BH.5), with the same words as
        // Settings.
        let mut settings = core.settings.clone();
        settings.proxy.domain_suffix = "pendevo".to_owned();
        core.save_settings(*Save::new(settings, None));
        assert_eq!(core.settings.proxy.domain_suffix, "localhost");
        assert!(
            core.notices
                .last()
                .unwrap()
                .text
                .starts_with(".pendevo is not kept for local use.")
        );

        let mut settings = core.settings.clone();
        settings.proxy.domain_suffix = ".Test".to_owned();
        core.save_settings(*Save::new(settings, None));
        assert_eq!(core.settings.proxy.domain_suffix, "test");
        let name = ProjectId::new("shop").unwrap();
        let saved = project::load_all(core.paths.data())
            .0
            .into_iter()
            .find(|project| project.name == name)
            .unwrap();
        assert_eq!(saved.domain, "shop.test");
        assert_eq!(saved.aliases, vec!["www.shop.test".to_owned()]);
        let reloaded = crate::settings::Settings::load(core.paths.data()).unwrap();
        assert_eq!(reloaded.proxy.domain_suffix, "test");
        assert!(core.dns.is_some(), "the DNS server runs for .test");

        // And back.
        let mut settings = core.settings.clone();
        settings.proxy.domain_suffix = "localhost".to_owned();
        core.save_settings(*Save::new(settings, None));
        let index = core.project_index(&name).unwrap();
        assert_eq!(core.projects[index].project.domain, "shop.localhost");
        assert!(core.dns.is_none(), "no DNS server for .localhost");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_blank_php_project_is_created_saved_and_deleted() {
        let root = test_root("php");
        let mut core = test_core(&root);
        let folder = root.join("www").join("blog");
        let php_request = RuntimeRequest::Php {
            php: "8.4.15".to_owned(),
            web_server: WebServerKind::Nginx,
            web_server_version: "1.30.8".to_owned(),
            node: None,
        };
        core.create_project(request("blog", &folder, php_request.clone()));
        wait_for_creation(&mut core);
        assert_eq!(task_state(&core, "blog"), Some(TaskState::Done));
        // Blank PHP writes nothing into its folder.
        assert!(folder.is_dir());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::write(folder.join("index.php"), "<?php").unwrap();
        let name = ProjectId::new("blog").unwrap();
        let index = core.project_index(&name).expect("the project is listed");
        assert!(project::project_dir(core.paths.data(), &name).is_dir());

        // A taken domain is refused before anything is written.
        let mut same_domain = request(
            "blog-3",
            &root.join("www").join("blog-3"),
            php_request.clone(),
        );
        same_domain.domain = "blog.localhost".to_owned();
        core.create_project(same_domain);
        assert!(matches!(
            task_state(&core, "blog-3"),
            Some(TaskState::Failed { .. })
        ));
        // So is a domain outside the suffix and .localhost (security review L3).
        let mut outside = request("blog-4", &root.join("www").join("blog-4"), php_request);
        outside.domain = "blog-4.test".to_owned();
        core.create_project(outside);
        assert!(matches!(
            task_state(&core, "blog-4"),
            Some(TaskState::Failed { .. })
        ));

        let mut changed = core.projects[index].project.clone();
        changed.aliases = vec!["www.blog.localhost".to_owned()];
        core.save_project(*Save::new(changed, None));
        let (loaded, _) = project::load_all(core.paths.data());
        let saved = loaded.iter().find(|project| project.name == name).unwrap();
        assert_eq!(saved.aliases, vec!["www.blog.localhost".to_owned()]);

        // An alias outside the suffix and .localhost is refused (security review L3).
        let mut outside = core.projects[index].project.clone();
        outside.aliases.push("blog.example".to_owned());
        let refused = Save::new(outside, None);
        let refused_request = refused.request;
        core.save_project(*refused);
        assert_eq!(
            core.projects[index].project.aliases,
            vec!["www.blog.localhost".to_owned()]
        );
        assert!(
            core.saves
                .iter()
                .any(|outcome| outcome.request == refused_request && !outcome.saved)
        );

        // A save based on an older copy is refused and never puts back a change made
        // meanwhile; one based on the current copy is saved (roadmap 42.4).
        let older = core.projects[index].project.clone();
        let environment_before = older.environment.clone();
        let mut meanwhile = older.clone();
        meanwhile.aliases.push("api.blog.localhost".to_owned());
        core.save_project(*Save::new(meanwhile.clone(), Some(older.clone())));
        let mut late = older.clone();
        late.environment
            .insert("APP_DEBUG".to_owned(), "true".to_owned());
        let stale = Save::new(late.clone(), Some(older));
        let stale_request = stale.request;
        core.save_project(*stale);
        let outcome = core
            .saves
            .iter()
            .find(|outcome| outcome.request == stale_request)
            .unwrap();
        assert!(!outcome.saved);
        assert!(
            outcome.message.contains("changed elsewhere"),
            "{}",
            outcome.message
        );
        assert_eq!(core.projects[index].project.aliases, meanwhile.aliases);
        assert_eq!(core.projects[index].project.environment, environment_before);
        let mut current = core.projects[index].project.clone();
        // What PenDevo keeps up itself does not count as a change.
        current.needs_reinstall = !current.needs_reinstall;
        let mut rebased = core.projects[index].project.clone();
        rebased.environment = late.environment.clone();
        let good = Save::new(rebased, Some(current));
        let good_request = good.request;
        core.save_project(*good);
        assert!(
            core.saves
                .iter()
                .any(|outcome| outcome.request == good_request && outcome.saved)
        );
        assert_eq!(core.projects[index].project.environment, late.environment);
        let mut back = core.projects[index].project.clone();
        back.aliases = vec!["www.blog.localhost".to_owned()];
        back.environment = environment_before;
        core.save_project(*Save::new(back, None));
        let (loaded, _) = project::load_all(core.paths.data());
        let saved = loaded.iter().find(|project| project.name == name).unwrap();
        assert_eq!(saved.aliases, vec!["www.blog.localhost".to_owned()]);
        // The version picked in the form is pinned as the id of the build it resolved to.
        let crate::project::Runtime::Php(php) = &saved.runtime else {
            panic!("a PHP project");
        };
        assert!(
            php.php.starts_with("php-"),
            "pinned by build id: {}",
            php.php
        );
        let row = core
            .installed
            .iter()
            .find(|row| row.id.as_deref() == Some(php.php.as_str()))
            .expect("the pinned build is listed");
        assert_eq!(row.version, "8.4.15");
        assert_eq!(row.used_by_projects, vec!["blog".to_owned()]);
        assert!(
            core.projects[index]
                .project
                .with_versions(&core.paths.bin())
                .components()
                .contains(&(ComponentKind::Php, "8.4.15".to_owned()))
        );

        // Outside parked folders Delete keeps the code folder (roadmap 39.6); the Recycle Bin
        // of a parked folder has tests of its own in `engine::delete`.
        core.settings.park_projects_folder = false;
        core.delete_project(&name, false, None);
        assert!(core.project_index(&name).is_none());
        assert!(!project::project_dir(core.paths.data(), &name).exists());
        assert!(folder.join("index.php").is_file(), "the code folder stays");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn use_this_saves_the_suggested_start_command() {
        let root = test_root("node");
        let mut core = test_core(&root);
        let folder = root.join("www").join("site");
        let node_request = RuntimeRequest::Js {
            engine: JsEngine::Node,
            version: "24.11.0".to_owned(),
        };
        core.create_project(request("site", &folder, node_request));
        wait_for_creation(&mut core);
        let name = ProjectId::new("site").unwrap();
        let index = core.project_index(&name).expect("the project is listed");
        assert!(core.projects[index].project.commands.processes.is_empty());

        std::fs::write(
            folder.join("package.json"),
            r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"^7.0.0"}}"#,
        )
        .unwrap();
        core.projects[index].read_folder();
        core.use_suggestion(&name);
        let processes = &core.projects[index].project.commands.processes;
        assert_eq!(processes.len(), 1);
        assert!(processes[0].command.contains("{port}"));
        assert!(
            core.projects[index]
                .project
                .commands
                .install
                .contains(&InstallStep::Node)
        );

        core.write_activate(&name);
        let scripts = project::project_dir(core.paths.data(), &name);
        // The app port is the first free one from 3000, so it depends on this machine.
        let port = core.projects[index].project.backend_port();
        let ps1 = std::fs::read_to_string(scripts.join("activate.ps1")).unwrap();
        assert!(ps1.contains(&format!("$env:PORT = '{port}'")));
        assert!(ps1.contains("NPM_CONFIG_PREFIX"));
        let cmd = std::fs::read_to_string(scripts.join("activate.cmd")).unwrap();
        assert!(cmd.contains(&format!("set \"PORT={port}\"")));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Creates a blank PHP project with a `package.json` and returns its place in the list.
    fn php_project_with_package(
        core: &mut Core,
        root: &std::path::Path,
        node: Option<&str>,
        package_json: &str,
    ) -> (ProjectId, usize) {
        let folder = root.join("www").join("theme-site");
        let php_request = RuntimeRequest::Php {
            php: "8.4.15".to_owned(),
            web_server: WebServerKind::Nginx,
            web_server_version: "1.30.8".to_owned(),
            node: node.map(str::to_owned),
        };
        core.create_project(request("theme-site", &folder, php_request));
        wait_for_creation(core);
        std::fs::write(folder.join("package.json"), package_json).unwrap();
        let name = ProjectId::new("theme-site").unwrap();
        let index = core.project_index(&name).expect("the project is listed");
        core.projects[index].read_folder();
        (name, index)
    }

    #[test]
    fn add_to_on_start_saves_the_watch_process_and_the_install_step() {
        let root = test_root("watch-add");
        let mut core = test_core(&root);
        let (name, index) = php_project_with_package(
            &mut core,
            &root,
            Some("24.11.0"),
            r#"{"scripts":{"watch":"sass --watch a:b","build":"sass a:b"}}"#,
        );
        let offer = core.projects[index].watch_script_offer().expect("a bar");
        assert_eq!(offer.script, "watch");
        assert_eq!(offer.command, "npm run watch");
        assert!(offer.has_node);

        core.add_watch_script(&name);
        let saved = project::load_all(core.paths.data())
            .0
            .into_iter()
            .find(|project| project.name == name)
            .unwrap();
        assert_eq!(saved.commands.processes.len(), 1);
        assert_eq!(saved.commands.processes[0].name, "watch");
        assert_eq!(saved.commands.processes[0].command, "npm run watch");
        assert!(saved.commands.install.contains(&InstallStep::Node));
        // On start runs it now, so the bar is gone and a second click adds nothing.
        assert!(core.projects[index].watch_script_offer().is_none());
        core.add_watch_script(&name);
        assert_eq!(core.projects[index].project.commands.processes.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_project_without_node_shows_the_bar_but_adds_nothing() {
        let root = test_root("watch-no-node");
        let mut core = test_core(&root);
        let (name, index) = php_project_with_package(
            &mut core,
            &root,
            None,
            r#"{"scripts":{"watch":"sass --watch a:b"}}"#,
        );
        let offer = core.projects[index].watch_script_offer().expect("a bar");
        assert!(!offer.has_node);
        let install_before = core.projects[index].project.commands.install.clone();
        core.add_watch_script(&name);
        assert!(core.projects[index].project.commands.processes.is_empty());
        assert_eq!(
            core.projects[index].project.commands.install,
            install_before
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_laravel_project_and_a_vite_dev_script_get_no_bar() {
        let root = test_root("watch-none");
        let mut core = test_core(&root);
        let (_, index) = php_project_with_package(
            &mut core,
            &root,
            Some("24.11.0"),
            r#"{"scripts":{"watch":"sass --watch a:b"}}"#,
        );
        core.projects[index].project.template = Template::Laravel;
        core.projects[index].read_folder();
        assert!(core.projects[index].watch_script_offer().is_none());

        core.projects[index].project.template = Template::Blank;
        std::fs::write(
            core.projects[index].project.folder.join("package.json"),
            r#"{"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();
        core.projects[index].read_folder();
        assert!(core.projects[index].watch_script_offer().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_live_view_carries_the_folder_hints() {
        let root = test_root("watch-hints");
        let mut core = test_core(&root);
        let (_, index) = php_project_with_package(&mut core, &root, None, "{}");
        assert!(core.projects[index].live_hints().is_empty());
        let folder = core.projects[index].project.folder.clone();
        std::fs::create_dir_all(folder.join("wp-content/plugins/wp-rocket")).unwrap();
        core.projects[index].read_folder();
        let view = core
            .live_view(index, crate::api::ProjectStatus::Running)
            .expect("a PHP project has a live view");
        assert_eq!(view.hints.len(), 1);
        assert_eq!(view.hints[0].title, "WP Rocket is installed.");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn add_to_on_start_is_refused_while_the_project_starts() {
        let root = test_root("watch-busy");
        let mut core = test_core(&root);
        let (name, index) = php_project_with_package(
            &mut core,
            &root,
            Some("24.11.0"),
            r#"{"scripts":{"watch":"sass --watch a:b"}}"#,
        );
        core.projects[index].pretend_starting();
        core.add_watch_script(&name);
        assert!(core.projects[index].project.commands.processes.is_empty());
        assert!(core.notices.iter().any(|notice| {
            notice.text == "theme-site is starting or stopping. Save again when it is done."
        }));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_handled_batch_reads_the_folder_hints_again() {
        let root = test_root("watch-batch");
        let mut core = test_core(&root);
        let (name, index) = php_project_with_package(&mut core, &root, None, "{}");
        assert!(core.projects[index].live_hints().is_empty());
        let folder = core.projects[index].project.folder.clone();
        std::fs::create_dir_all(folder.join("wp-content/plugins/autoptimize")).unwrap();
        core.on_event(Event::LiveBatch(name.to_string()));
        let hints = core.projects[index].live_hints();
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].title, "Autoptimize is installed.");
        let _ = std::fs::remove_dir_all(&root);
    }
}
