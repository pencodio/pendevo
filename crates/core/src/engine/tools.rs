//! Adminer and HeidiSQL in the engine (spec: "Database tools").

use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;

use super::{Core, Event, service_result};
use crate::api::{NoticeLevel, OpenTarget};
use crate::catalog::ComponentKind;
use crate::catalog::install::installed_versions;
use crate::databases::instance::Engine;
use crate::databases::tools::{
    adminer_direct_url, adminer_has_postgresql, adminer_proxy_url, adminer_query, find_heidisql,
    heidisql_arguments, login_of,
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
                domain: format!("adminer.{}", self.settings.proxy.domain_suffix),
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
    /// newest installed PHP, adds the `adminer.localhost` route and opens the browser.
    ///
    /// * `instance` - the SQL instance to point Adminer at.
    pub(super) fn open_adminer(&mut self, instance: &str) {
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
            self.adminer.pending = Some(instance.to_owned());
            self.install(ComponentKind::Adminer, &version, crate::builds::Arch::X64);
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
        self.stop_adminer();
        let folder = crate::catalog::install::component_dir(
            &self.paths.bin(),
            ComponentKind::Adminer,
            old_version,
        );
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "Adminer {old_version} has no PostgreSQL driver and cannot be replaced: {error}. Remove it in Components and open Adminer again."
                ),
            );
            return;
        }
        self.rescan_installed();
        self.notify(
            NoticeLevel::Info,
            format!(
                "Installing Adminer {new_version} with PostgreSQL support; it opens when ready."
            ),
        );
        self.adminer.pending = Some(instance.to_owned());
        self.install(
            ComponentKind::Adminer,
            &new_version,
            crate::builds::Arch::X64,
        );
    }

    /// Applies the end of an Adminer start: adds the proxy route and opens the waiting
    /// instance.
    ///
    /// * `result` - the error message when it failed.
    pub(super) fn on_adminer_done(&mut self, result: Result<(), String>) {
        self.adminer.busy = false;
        self.dirty = true;
        let pending = self.adminer.pending.take();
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

    /// Opens Adminer once an Adminer install finished, when a click was waiting for it.
    ///
    /// * `installed` - whether the install succeeded.
    pub(super) fn on_adminer_installed(&mut self, installed: bool) {
        let Some(instance) = self.adminer.pending.take() else {
            return;
        };
        if installed {
            self.open_adminer(&instance);
        }
    }

    /// Opens the browser at a running Adminer: through the proxy when it runs (after its
    /// route is written), else on Adminer's own port.
    ///
    /// * `instance` - the SQL instance.
    fn show_adminer(&mut self, instance: &str) {
        let Some(index) = self.instance_index(instance) else {
            return;
        };
        let Some(adminer_port) = self.adminer.port_if_up() else {
            return;
        };
        let entry = &self.instances[index].instance;
        let (user, database) = login_of(entry);
        let query = adminer_query(entry.engine, entry.port, &user, database.as_deref());
        let direct = adminer_direct_url(adminer_port, &query);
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
        let through_proxy = adminer_proxy_url(proxy_port, &query);
        let events = self.events.clone();
        std::thread::spawn(move || {
            let url = match ticket.wait(ROUTE_TIMEOUT) {
                Some(Ok(())) => through_proxy,
                _ => direct,
            };
            let _ = events.send(Event::OpenUrl { url });
        });
    }

    /// Starts HeidiSQL with the instance's host, port and user (no password).
    ///
    /// * `instance` - the SQL instance.
    pub(super) fn open_heidisql(&mut self, instance: &str) {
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

    /// Looks for HeidiSQL again (after the window got focus, as it may have been installed).
    pub(super) fn rescan_heidisql(&mut self) {
        let found = find_heidisql();
        if found != self.heidisql {
            self.heidisql = found;
            self.dirty = true;
        }
    }
}
