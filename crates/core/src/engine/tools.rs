//! Adminer and HeidiSQL in the engine (spec: "Database tools"), and MongoDB Compass for
//! MongoDB instances (design updates AI.6).

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::{Core, Event, service_result};
use crate::api::{NoticeLevel, OpenTarget};
use crate::catalog::ComponentKind;
use crate::catalog::install::installed_versions;
use crate::databases::instance::Engine;
use crate::databases::tools::{
    AdminerAccess, COMPASS_DOWNLOAD, adminer_direct_url, adminer_domain, adminer_has_postgresql,
    adminer_link, adminer_names, adminer_proxy_url, adminer_query, compass_arguments,
    compass_connection_string, find_compass, find_heidisql, heidisql_arguments, login_of,
    write_adminer_access,
};
use crate::platform::windows::shell_open;
use crate::ports::{Port, allocate, is_free};
use crate::process::supervisor::Service;
use crate::runtime::shared::adminer_spec;
use crate::services::proxy::ExtraRoute;

use super::projects::process_state;
use super::shared::newest;

/// How long Adminer may wait for the proxy to add its route before it opens on its own port.
const ROUTE_TIMEOUT: Duration = Duration::from_secs(15);

/// Adminer's live state.
pub(super) struct AdminerEntry {
    service: Option<Arc<Service>>,
    /// The PHP and Adminer versions and the port the service was built with.
    built_for: Option<(String, String, Port)>,
    busy: bool,
    /// The instance to open once Adminer is installed or has started.
    pending: Option<String>,
    /// The Adminer install task the pending instance waits for; `None` while it waits for
    /// Adminer to start. Only the end of that task opens or drops it.
    pending_install: Option<u64>,
    /// The install task that replaces the MySQL-only Adminer, and the old build's folder,
    /// deleted only once the new build is installed.
    replacing: Option<(u64, PathBuf)>,
}

impl AdminerEntry {
    /// Returns the PID of Adminer's PHP server while it runs.
    pub fn pid(&self) -> Option<u32> {
        self.service.as_ref()?.status().pid
    }
}

impl AdminerEntry {
    /// Creates the entry of an Adminer that was never started.
    pub fn new() -> AdminerEntry {
        AdminerEntry {
            service: None,
            built_for: None,
            busy: false,
            pending: None,
            pending_install: None,
            replacing: None,
        }
    }

    /// Returns the service while it is starting or running.
    pub fn service_if_up(&self) -> Option<Arc<Service>> {
        match &self.service {
            Some(service) if process_state(&service.status().state).is_up() => {
                Some(Arc::clone(service))
            }
            _ => None,
        }
    }

    /// Returns the PHP and Adminer versions while Adminer runs.
    pub fn running_versions(&self) -> Option<(&str, &str)> {
        self.service_if_up()?;
        self.built_for
            .as_ref()
            .map(|built| (built.0.as_str(), built.1.as_str()))
    }

    /// Returns Adminer's port while it runs.
    pub fn port_if_up(&self) -> Option<Port> {
        self.service_if_up()?;
        self.built_for.as_ref().map(|built| built.2)
    }
}

impl Core {
    /// Returns the proxy routes of PenDevo's own pages: Adminer while it runs.
    pub(super) fn extra_routes(&self) -> Vec<ExtraRoute> {
        match self.adminer.port_if_up() {
            Some(port) => vec![ExtraRoute {
                name: "adminer".to_owned(),
                // adminer.<suffix>; the route also answers adminer.localhost.
                domain: adminer_domain(&self.settings.proxy.domain_suffix),
                backend_port: port,
            }],
            None => Vec::new(),
        }
    }

    /// Returns whether Adminer runs now on a build: the Adminer build or its PHP.
    ///
    /// * `row` - the build.
    pub(super) fn adminer_runs_on(&self, row: &crate::api::InstalledComponent) -> bool {
        let Some((php, adminer)) = self.adminer.running_versions() else {
            return false;
        };
        match row.kind {
            ComponentKind::Adminer => row.version == adminer,
            ComponentKind::Php => row.version == php,
            _ => false,
        }
    }

    /// Stops Adminer and forgets its service, so its files can be removed. The next Adminer
    /// click starts it again on the builds still installed.
    pub(super) fn stop_adminer(&mut self) {
        if let Some(service) = self.adminer.service.take() {
            let _ = service.stop();
        }
        self.adminer.built_for = None;
        self.dirty = true;
    }

    /// Opens Adminer for an instance: installs Adminer first when needed, starts it on the
    /// newest installed PHP, adds the `adminer.<suffix>` route and opens the browser.
    ///
    /// * `instance` - the SQL instance to point Adminer at.
    pub(super) fn open_adminer(&mut self, instance: &str) {
        if self.refuses_start_while_closing("Adminer") {
            return;
        }
        if self.instance_index(instance).is_none() {
            return;
        }
        let bin = self.paths.bin();
        let Some(adminer_version) = newest(installed_versions(&bin, ComponentKind::Adminer)) else {
            let release = self
                .catalog
                .releases(ComponentKind::Adminer)
                .first()
                .map(|release| release.version.clone());
            let Some(version) = release else {
                self.notify(
                    NoticeLevel::Error,
                    "Adminer is not in the catalog. Check for new versions in Components."
                        .to_owned(),
                );
                return;
            };
            let task = self
                .install_build(
                    ComponentKind::Adminer,
                    &version,
                    crate::builds::Arch::X64,
                    None,
                )
                .or_else(|| self.running_adminer_install());
            if let Some(task) = task {
                self.adminer.pending = Some(instance.to_owned());
                self.adminer.pending_install = Some(task);
            }
            return;
        };
        let Some(php_version) = newest(installed_versions(&bin, ComponentKind::Php)) else {
            self.notify(
                NoticeLevel::Error,
                "Adminer needs PHP. Install a PHP version in Components.".to_owned(),
            );
            return;
        };
        let mut is_postgres = false;
        if let Some(index) = self.instance_index(instance) {
            is_postgres = self.instances[index].instance.engine == Engine::Postgresql;
        }
        let adminer_file =
            crate::catalog::install::component_dir(&bin, ComponentKind::Adminer, &adminer_version)
                .join("adminer.php");
        if is_postgres && !adminer_has_postgresql(&adminer_file) {
            self.replace_mysql_only_adminer(instance, &adminer_version);
            return;
        }
        if self.adminer.port_if_up().is_some() && !self.adminer.busy {
            let current = self
                .adminer
                .running_versions()
                .is_some_and(|(php, adminer)| php == php_version && adminer == adminer_version);
            if current {
                self.show_adminer(instance);
                return;
            }
            // A newer Adminer or PHP was installed since it started: start it again on those.
            self.stop_adminer();
        }
        self.adminer.pending = Some(instance.to_owned());
        self.adminer.pending_install = None;
        if self.adminer.busy {
            return;
        }
        let same_versions = match &self.adminer.built_for {
            Some((php, adminer, _)) => php == &php_version && adminer == &adminer_version,
            None => false,
        };
        if !same_versions || self.adminer.service.is_none() {
            let start = self.settings.ports.web;
            let port = match allocate(start, 1, &self.reserved_ports(), &is_free) {
                Ok(port) => port,
                Err(error) => {
                    self.adminer.pending = None;
                    self.notify(
                        NoticeLevel::Error,
                        format!("Adminer did not start. {error}"),
                    );
                    return;
                }
            };
            let spec = match adminer_spec(&self.paths, &php_version, &adminer_version, port) {
                Ok(spec) => spec,
                Err(error) => {
                    self.adminer.pending = None;
                    self.notify(
                        NoticeLevel::Error,
                        format!("Adminer did not start. {error}"),
                    );
                    return;
                }
            };
            self.adminer.service = Some(Service::new(spec, self.clock()));
            self.adminer.built_for = Some((php_version, adminer_version, port));
        }
        let Some(service) = self.adminer.service.clone() else {
            return;
        };
        self.adminer.busy = true;
        self.dirty = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = service_result(service.start());
            let _ = events.send(Event::AdminerDone { result });
        });
    }

    /// Replaces the MySQL-only Adminer that PenDevo installed before milestone 13 with the
    /// catalog's build that has every driver, then opens the instance once it is installed.
    ///
    /// * `instance` - the PostgreSQL instance to open afterwards.
    /// * `old_version` - the installed MySQL-only Adminer.
    fn replace_mysql_only_adminer(&mut self, instance: &str, old_version: &str) {
        let mut new_version = None;
        if let Some(release) = self.catalog.releases(ComponentKind::Adminer).first() {
            new_version = Some(release.version.clone());
        }
        let Some(new_version) = new_version else {
            self.notify(
                NoticeLevel::Error,
                "Adminer is not in the catalog. Check for new versions in Components.".to_owned(),
            );
            return;
        };
        if let Some(installing) = self.running_adminer_install() {
            self.notify(
                NoticeLevel::Info,
                format!(
                    "Adminer is being installed already; {instance} opens in it once that install is done."
                ),
            );
            self.adminer.pending = Some(instance.to_owned());
            self.adminer.pending_install = Some(installing);
            return;
        }
        let folder = crate::catalog::install::component_dir(
            &self.paths.bin(),
            ComponentKind::Adminer,
            old_version,
        );
        // The old build stays until the new one is installed, so a Cancel or a failed
        // download keeps a working Adminer for MySQL.
        let task = self.install_build(
            ComponentKind::Adminer,
            &new_version,
            crate::builds::Arch::X64,
            Some(folder.clone()),
        );
        let Some(task) = task else {
            return;
        };
        self.notify(
            NoticeLevel::Info,
            format!(
                "Installing Adminer {new_version} with PostgreSQL support; it opens when ready."
            ),
        );
        self.adminer.pending = Some(instance.to_owned());
        self.adminer.pending_install = Some(task);
        self.adminer.replacing = Some((task, folder));
    }

    /// Returns the newest running Adminer install task, if any.
    fn running_adminer_install(&self) -> Option<u64> {
        self.tasks.iter().rev().find_map(|entry| {
            let installs_adminer = entry.task.state == crate::api::TaskState::Running
                && matches!(
                    entry.task.kind,
                    crate::api::TaskKind::Install {
                        kind: ComponentKind::Adminer,
                        ..
                    }
                );
            installs_adminer.then_some(entry.task.id)
        })
    }

    /// Deletes the MySQL-only Adminer once its replacement is installed; a cancelled or
    /// failed replacement keeps it.
    ///
    /// * `task` - the Adminer install task that ended.
    /// * `installed` - whether it installed the new build.
    ///
    /// Returns false when the old build could not be deleted.
    fn finish_adminer_replacement(&mut self, task: u64, installed: bool) -> bool {
        let Some((replacing, old_folder)) = self.adminer.replacing.take() else {
            return true;
        };
        if replacing != task {
            self.adminer.replacing = Some((replacing, old_folder));
            return true;
        }
        if !installed {
            return true;
        }
        self.stop_adminer();
        let removed = crate::catalog::install::remove_folder(&old_folder);
        self.rescan_installed();
        if let Err(error) = removed {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{error} The old Adminer has no PostgreSQL driver: remove it in Components and open Adminer again."
                ),
            );
            return false;
        }
        true
    }

    /// Applies the end of an Adminer start: adds the proxy route and opens the waiting
    /// instance.
    ///
    /// * `result` - the error message when it failed.
    pub(super) fn on_adminer_done(&mut self, result: Result<(), String>) {
        self.adminer.busy = false;
        self.dirty = true;
        // An instance that waits for an install is opened when that install ends.
        let pending = if self.adminer.pending_install.is_none() {
            self.adminer.pending.take()
        } else {
            None
        };
        if let Err(message) = result {
            self.notify(
                NoticeLevel::Error,
                format!("Adminer did not start. {message}"),
            );
            return;
        }
        if let Some(instance) = pending {
            self.show_adminer(&instance);
        }
    }

    /// Opens Adminer once an Adminer install finished, when a click was waiting for that
    /// install; the end of another Adminer install leaves the waiting click alone. An install
    /// that replaced the MySQL-only Adminer deletes the old build first.
    ///
    /// * `task` - the install task.
    /// * `installed` - whether the install succeeded.
    pub(super) fn on_adminer_installed(&mut self, task: u64, installed: bool) {
        let replaced = self.finish_adminer_replacement(task, installed);
        if self.adminer.pending_install != Some(task) {
            return;
        }
        self.adminer.pending_install = None;
        let Some(instance) = self.adminer.pending.take() else {
            return;
        };
        if installed && replaced {
            self.open_adminer(&instance);
        }
    }

    /// Opens the browser at a running Adminer: through the proxy when it runs (after its
    /// route is written), else on Adminer's own port.
    ///
    /// * `instance` - the SQL instance.
    fn show_adminer(&mut self, instance: &str) {
        if self.refuses_start_while_closing("Adminer") {
            return;
        }
        let Some(index) = self.instance_index(instance) else {
            return;
        };
        let Some(adminer_port) = self.adminer.port_if_up() else {
            return;
        };
        let entry = &self.instances[index].instance;
        let (user, database) = login_of(entry);
        let query = adminer_query(entry.engine, entry.port, &user, database.as_deref());
        // Adminer lets in only the browser that opens this one-time link (security review M5).
        let Some(token) = self.write_adminer_access(adminer_port) else {
            return;
        };
        let direct = adminer_link(&adminer_direct_url(adminer_port, &query), &token);
        let routes = self.extra_routes();
        let Some((server, proxy_port)) = self.proxy.running_server() else {
            self.open(OpenTarget::Url(direct));
            return;
        };
        server.set_extra_routes(routes);
        server.set_share_routes(self.share_routes());
        let mut projects = Vec::new();
        for entry in &self.projects {
            projects.push(entry.project.clone());
        }
        let ticket = server.update(projects);
        let through_proxy = adminer_link(
            &adminer_proxy_url(proxy_port, &self.settings.proxy.domain_suffix, &query),
            &token,
        );
        let events = self.events.clone();
        std::thread::spawn(move || {
            let url = match ticket.wait(ROUTE_TIMEOUT) {
                Some(Ok(())) => through_proxy,
                _ => direct,
            };
            let _ = events.send(Event::OpenUrl { url });
        });
    }

    /// Writes what Adminer lets in now: its names on the current suffix, its port, every SQL
    /// instance and a new one-time token. The token is never logged.
    ///
    /// * `adminer_port` - Adminer's port.
    ///
    /// Returns the token, or `None` (after a notice) when it could not be written.
    fn write_adminer_access(&mut self, adminer_port: Port) -> Option<String> {
        let mut servers = Vec::new();
        for entry in &self.instances {
            if entry.instance.engine.is_sql() {
                servers.push(format!("127.0.0.1:{}", entry.instance.port));
            }
        }
        let written = crate::databases::secret::generate_password()
            .map_err(|error| error.to_string())
            .and_then(|token| {
                let access = AdminerAccess {
                    port: adminer_port,
                    names: adminer_names(&self.settings.proxy.domain_suffix),
                    servers,
                    token: token.clone(),
                };
                write_adminer_access(&self.paths, &access)
                    .map(|()| token)
                    .map_err(|error| error.to_string())
            });
        match written {
            Ok(token) => Some(token),
            Err(error) => {
                self.notify(
                    NoticeLevel::Error,
                    format!("Adminer cannot be opened. {error}"),
                );
                None
            }
        }
    }

    /// Starts HeidiSQL with the instance's host, port and user (no password).
    ///
    /// * `instance` - the SQL instance.
    pub(super) fn open_heidisql(&mut self, instance: &str) {
        if self.refuses_start_while_closing("HeidiSQL") {
            return;
        }
        let Some(index) = self.instance_index(instance) else {
            return;
        };
        let entry = &self.instances[index].instance;
        if !entry.engine.is_sql() {
            return;
        }
        self.heidisql = find_heidisql();
        let Some(program) = self.heidisql.clone() else {
            self.dirty = true;
            self.notify(
                NoticeLevel::Error,
                "HeidiSQL is not installed. Install it from heidisql.com.".to_owned(),
            );
            return;
        };
        let (user, database) = login_of(entry);
        let parameters = heidisql_arguments(entry.engine, entry.port, &user, database.as_deref());
        if let Err(error) = shell_open(program.as_os_str(), Some(OsStr::new(&parameters))) {
            self.notify(
                NoticeLevel::Error,
                format!("HeidiSQL did not open. {error}"),
            );
        }
    }

    /// Starts MongoDB Compass connected to a running MongoDB instance: the connection string
    /// is its one argument, as Compass documents it, and it is started like HeidiSQL, through
    /// the Windows shell. With authentication on, the string holds the user's password.
    ///
    /// * `instance` - the MongoDB instance.
    /// * `database` - the database chosen on the page, or `None`.
    pub(super) fn open_compass(&mut self, instance: &str, database: Option<&str>) {
        if self.refuses_start_while_closing("MongoDB Compass") {
            return;
        }
        let Some(index) = self.instance_index(instance) else {
            return;
        };
        let entry = &self.instances[index];
        if entry.instance.engine != Engine::Mongodb {
            return;
        }
        if !entry.is_running() {
            self.notify(
                NoticeLevel::Warning,
                format!("Start {instance} first, then open it in Compass."),
            );
            return;
        }
        let program = match &self.compass {
            Some(program) if program.is_file() => program.clone(),
            _ => {
                self.rescan_compass();
                self.notify(
                    NoticeLevel::Error,
                    format!("MongoDB Compass is not installed. Get it from {COMPASS_DOWNLOAD}"),
                );
                return;
            }
        };
        let connection = match compass_connection_string(&entry.instance, database) {
            Ok(connection) => connection,
            Err(message) => {
                self.notify(NoticeLevel::Error, message);
                return;
            }
        };
        let parameters = compass_arguments(&connection);
        if let Err(error) = shell_open(program.as_os_str(), Some(OsStr::new(&parameters))) {
            self.notify(
                NoticeLevel::Error,
                format!("MongoDB Compass did not open. {error}"),
            );
        }
    }

    /// Looks for MongoDB Compass on a worker (when PenDevo opens, on Rescan and when the
    /// window gets focus, as it may have been installed or removed since). It reads the
    /// registry, so it never runs on the command thread.
    pub(super) fn rescan_compass(&mut self) {
        if self.compass_scan_running {
            return;
        }
        self.compass_scan_running = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let program = find_compass();
            let _ = events.send(Event::CompassFound { program });
        });
    }

    /// Keeps where MongoDB Compass was found.
    ///
    /// * `program` - `MongoDBCompass.exe`, or `None`.
    pub(super) fn on_compass_found(&mut self, program: Option<PathBuf>) {
        self.compass_scan_running = false;
        if program != self.compass {
            match &program {
                Some(path) => tracing::info!("MongoDB Compass found: {}", path.display()),
                None => tracing::info!("MongoDB Compass is not installed"),
            }
            self.compass = program;
            self.dirty = true;
        }
    }

    /// Looks for HeidiSQL again (after the window got focus, as it may have been installed).
    pub(super) fn rescan_heidisql(&mut self) {
        let found = find_heidisql();
        if found != self.heidisql {
            self.heidisql = found;
            self.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::TaskState;
    use crate::builds::resolve::fake_build;
    use crate::paths::Paths;

    /// Loads an engine on an empty test folder whose downloads all fail at once (a proxy
    /// that cannot be read), so no test reaches the network.
    fn test_core(name: &str) -> (PathBuf, Core) {
        let root =
            std::env::temp_dir().join(format!("pendevo-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let repaint: super::super::Repaint = Arc::new(|| {});
        let mut core = Core::load(paths, slot, repaint).0;
        core.downloader = crate::catalog::download::Downloader::with_proxy("http://bad proxy:80");
        (root, core)
    }

    #[test]
    fn the_mysql_only_adminer_stays_until_its_replacement_is_installed() {
        let (root, mut core) = test_core("adminer-replace");
        let bin = core.paths.bin();
        let old = fake_build(&bin, ComponentKind::Adminer, "adminer-4.8.1", "4.8.1");
        core.rescan_installed();

        // A cancelled replacement keeps the old Adminer.
        core.replace_mysql_only_adminer("pg-18", "4.8.1");
        let (task, folder) = core.adminer.replacing.clone().unwrap();
        assert_eq!(folder, old.folder);
        assert!(
            old.folder.is_dir(),
            "the old Adminer went before the download"
        );
        core.on_task_finished(task, TaskState::Cancelled);
        assert!(old.folder.is_dir());
        assert!(core.adminer.replacing.is_none());

        // A finished replacement deletes it.
        core.replace_mysql_only_adminer("pg-18", "4.8.1");
        let (task, _) = core.adminer.replacing.clone().unwrap();
        let new = fake_build(&bin, ComponentKind::Adminer, "adminer-5.4.1", "5.4.1");
        core.on_task_finished(task, TaskState::Done);
        assert!(!old.folder.exists());
        assert!(new.folder.is_dir());
        assert!(core.adminer.replacing.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Opening a PostgreSQL instance again while the replacement downloads says why no second
    /// download starts, instead of doing nothing.
    #[test]
    fn a_second_adminer_replacement_says_why_it_waits() {
        let (root, mut core) = test_core("adminer-twice");
        let bin = core.paths.bin();
        fake_build(&bin, ComponentKind::Adminer, "adminer-4.8.1", "4.8.1");
        core.rescan_installed();
        core.replace_mysql_only_adminer("pg-18", "4.8.1");
        let (first, _) = core.adminer.replacing.clone().unwrap();
        core.replace_mysql_only_adminer("pg-17", "4.8.1");
        let said = core.notices.iter().any(|notice| {
            notice
                .text
                .starts_with("Adminer is being installed already;")
        });
        assert!(said, "no notice for the second replacement");
        assert_eq!(core.adminer.replacing.clone().unwrap().0, first);
        assert_eq!(core.adminer.pending.as_deref(), Some("pg-17"));
        assert_eq!(core.adminer.pending_install, Some(first));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A failed or cancelled Adminer install that the waiting click did not start leaves that
    /// click waiting for its own install.
    #[test]
    fn another_adminer_install_does_not_drop_the_waiting_open() {
        let (root, mut core) = test_core("adminer-other");
        let bin = core.paths.bin();
        fake_build(&bin, ComponentKind::Adminer, "adminer-4.8.1", "4.8.1");
        core.rescan_installed();
        core.replace_mysql_only_adminer("pg-18", "4.8.1");
        let (own, _) = core.adminer.replacing.clone().unwrap();
        let (other, _) = core.add_task(
            crate::api::TaskKind::Install {
                kind: ComponentKind::Adminer,
                version: "4.8.0".to_owned(),
                arch: crate::builds::Arch::X64,
            },
            "Downloading",
        );
        core.on_task_finished(
            other,
            TaskState::Failed {
                message: "network".to_owned(),
            },
        );
        assert_eq!(core.adminer.pending.as_deref(), Some("pg-18"));
        assert_eq!(core.adminer.pending_install, Some(own));

        core.on_task_finished(own, TaskState::Cancelled);
        assert_eq!(core.adminer.pending, None);
        assert_eq!(core.adminer.pending_install, None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
