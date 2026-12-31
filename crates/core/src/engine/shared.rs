//! The Web proxy and Mailpit in the engine (spec: "Web proxy", "Mailpit"), and stopping
//! everything when the app closes (spec: "Shutdown order").

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{Core, Event, now_ms, service_result};
use crate::api::{NoticeLevel, ProcessState, SharedService};
use crate::builds::{Build, newest_build, resolve, version_of_pin};
use crate::catalog::install::component_dir;
use crate::catalog::{ComponentKind, compare_versions};
use crate::process::state::StateKind;
use crate::process::supervisor::Service;
use crate::runtime::project::ProjectRunner;
use crate::runtime::proxy::ProxyServer;
use crate::runtime::shared::mailpit_spec;
use crate::services::proxy::ProxyFolders;
use crate::sync::lock;

use super::projects::process_state;

/// Returns the toast for a Web proxy that did not start: the reason as a sentence, and for a
/// busy port where to pick another one (spec: Web proxy, "The user can then pick another proxy
/// port in Settings").
///
/// * `message` - why it did not start, such as "port 80 is in use".
fn proxy_failed(message: &str) -> String {
    let mut reason = String::new();
    let mut chars = message.chars();
    if let Some(first) = chars.next() {
        reason.extend(first.to_uppercase());
        reason.push_str(chars.as_str());
    }
    if super::reattach::busy_port(message).is_none() {
        return format!("The Web proxy did not start. {reason}");
    }
    if !reason.ends_with('.') {
        reason.push('.');
    }
    format!(
        "The Web proxy did not start. {reason} Stop it, or pick another Web proxy port in \
         Settings › Web and domains."
    )
}

/// How long a proxy reload may take before the UI hears it failed.
const RELOAD_TIMEOUT: Duration = Duration::from_secs(15);

/// The Web proxy's live state.
pub(super) struct ProxyEntry {
    server: Option<Arc<ProxyServer>>,
    /// The Nginx version and port the server was built with.
    built_for: Option<(String, crate::ports::Port)>,
    busy: bool,
    started_ms: Option<u64>,
    last_reload_ms: Option<u64>,
    /// The routes changed while a start or stop ran: they are written and reloaded once it
    /// ends, since the start writes the routes it was given and then reads them.
    reload_after_start: bool,
    /// The proxy is being stopped to move to the port saved in Settings: it starts again once
    /// the stop ends.
    start_again: bool,
}

impl ProxyEntry {
    /// Returns the Nginx pin (build id or version) the proxy runs on, while it runs.
    pub fn running_nginx(&self) -> Option<&str> {
        let (pin, _) = self.built_for.as_ref()?;
        let server = self.server.as_ref()?;
        if process_state(&server.status().state).is_up() {
            Some(pin.as_str())
        } else {
            None
        }
    }

    /// Creates the entry of a proxy that was never started.
    pub fn new() -> ProxyEntry {
        ProxyEntry {
            server: None,
            built_for: None,
            busy: false,
            started_ms: None,
            last_reload_ms: None,
            reload_after_start: false,
            start_again: false,
        }
    }

    /// Returns the proxy server and its port while it is starting or running.
    pub fn running_server(&self) -> Option<(Arc<ProxyServer>, crate::ports::Port)> {
        let server = self.server.as_ref()?;
        if !process_state(&server.status().state).is_up() {
            return None;
        }
        let port = self.built_for.as_ref()?.1;
        Some((Arc::clone(server), port))
    }

    /// Returns whether the proxy is starting or running.
    pub fn is_up(&self) -> bool {
        self.running_server().is_some()
    }

    /// Returns whether the proxy runs, or a start or stop of it is going on.
    pub fn is_up_or_starting(&self) -> bool {
        self.is_up() || self.busy
    }

    /// Returns the port of a proxy that runs, comes up, or is about to come back by itself
    /// after a crash.
    fn active_port(&self) -> Option<crate::ports::Port> {
        if !self.is_up() && !self.restarts_by_itself() {
            return None;
        }
        self.built_for.as_ref().map(|(_, port)| *port)
    }

    /// Makes the proxy count as starting.
    #[cfg(test)]
    pub fn set_busy_for_test(&mut self) {
        self.busy = true;
    }

    /// Returns whether a start or stop of the proxy runs.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Returns whether the proxy crashed and its supervisor starts it again by itself.
    pub fn restarts_by_itself(&self) -> bool {
        self.server.as_ref().is_some_and(|server| {
            matches!(
                server.status().state,
                crate::process::state::ServiceState::Crashed {
                    will_restart: true,
                    ..
                }
            )
        })
    }

    /// A short text that changes when the proxy's state changes.
    pub fn signature(&self) -> String {
        match &self.server {
            Some(server) => {
                let status = server.status();
                format!(
                    "{:?}{}{:?}{}",
                    status.state.kind(),
                    status.generation,
                    status.pid,
                    self.busy
                )
            }
            None => format!("-{}", self.busy),
        }
    }
}

/// Mailpit's live state.
pub(super) struct MailpitEntry {
    service: Option<Arc<Service>>,
    /// The version the service was built with.
    built_for: Option<String>,
    busy: bool,
    started_ms: Option<u64>,
    /// The number of messages, read from Mailpit's API while it runs.
    count: Option<u64>,
    /// A count request is on its way.
    counting: bool,
    last_count: Option<Instant>,
}

impl MailpitEntry {
    /// Creates the entry of a Mailpit that was never started.
    pub fn new() -> MailpitEntry {
        MailpitEntry {
            service: None,
            built_for: None,
            busy: false,
            started_ms: None,
            count: None,
            counting: false,
            last_count: None,
        }
    }

    /// Returns whether a start or stop of Mailpit runs.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Returns whether Mailpit is starting or running.
    pub fn is_up(&self) -> bool {
        match &self.service {
            Some(service) => process_state(&service.status().state).is_up(),
            None => false,
        }
    }

    /// A short text that changes when Mailpit's state changes.
    pub fn signature(&self) -> String {
        match &self.service {
            Some(service) => {
                let status = service.status();
                format!(
                    "{:?}{}{:?}{}",
                    status.state.kind(),
                    status.generation,
                    status.pid,
                    self.busy
                )
            }
            None => format!("-{}", self.busy),
        }
    }
}

/// What has to stop when the app closes, in the spec's order.
pub(super) struct ShutdownPlan {
    projects: Vec<(String, Arc<ProjectRunner>)>,
    proxy: Option<Arc<ProxyServer>>,
    adminer: Option<Arc<Service>>,
    mailpit: Option<Arc<Service>>,
    redis: Vec<(String, Arc<Service>)>,
    /// MySQL, MariaDB and PostgreSQL servers.
    mysql: Vec<(String, Arc<Mutex<super::instances::SqlServer>>)>,
}

impl ShutdownPlan {
    /// Returns the names of everything the plan stops, for "Stopping services".
    pub fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for (name, _) in &self.projects {
            names.push(name.clone());
        }
        if self.proxy.is_some() {
            names.push("Web proxy".to_owned());
        }
        if self.adminer.is_some() {
            names.push("Adminer".to_owned());
        }
        if self.mailpit.is_some() {
            names.push("Mailpit".to_owned());
        }
        for (name, _) in &self.redis {
            names.push(name.clone());
        }
        for (name, _) in &self.mysql {
            names.push(name.clone());
        }
        names
    }

    /// Stops projects first (all at once), then the proxy, Adminer, Mailpit, Redis and MySQL.
    /// Blocks until everything has stopped.
    ///
    /// * `finished` - called with each name once it has stopped.
    pub fn run(self, finished: &dyn Fn(String)) {
        let mut workers = Vec::new();
        for (name, runner) in self.projects {
            workers.push(std::thread::spawn(move || {
                runner.stop();
                name
            }));
        }
        for worker in workers {
            if let Ok(name) = worker.join() {
                finished(name);
            }
        }
        if let Some(proxy) = self.proxy {
            proxy.stop();
            finished("Web proxy".to_owned());
        }
        if let Some(adminer) = self.adminer {
            let _ = adminer.stop();
            finished("Adminer".to_owned());
        }
        if let Some(mailpit) = self.mailpit {
            let _ = mailpit.stop();
            finished("Mailpit".to_owned());
        }
        for (name, redis) in self.redis {
            let _ = redis.stop();
            finished(name);
        }
        for (name, mysql) in self.mysql {
            lock(&mysql).stop();
            finished(name);
        }
    }
}

/// Picks the newest version from a list.
///
/// * `versions` - installed versions.
pub(super) fn newest(versions: Vec<String>) -> Option<String> {
    let mut best: Option<String> = None;
    for version in versions {
        let is_better = match &best {
            Some(current) => compare_versions(&version, current).is_gt(),
            None => true,
        };
        if is_better {
            best = Some(version);
        }
    }
    best
}

impl Core {
    /// Returns the build id of the Nginx the proxy runs: the build from Settings when it is
    /// installed, else the newest installed one. A version saved by an older PenDevo picks the
    /// build it resolves to.
    pub(super) fn proxy_nginx(&self) -> Option<String> {
        let bin = self.paths.bin();
        if let Some(chosen) = &self.settings.proxy.nginx
            && let Some(build) = resolve(&bin, ComponentKind::Nginx, chosen)
            && build.main_file_exists()
        {
            return Some(build.manifest.id);
        }
        newest_build(&bin, ComponentKind::Nginx).map(|build| build.manifest.id)
    }

    /// Returns the Mailpit build to run: the build picked in Services when it is still
    /// installed, otherwise the newest installed one (design updates AP.5).
    pub(super) fn mailpit_build(&self) -> Option<Build> {
        let bin = self.paths.bin();
        if let Some(chosen) = &self.settings.mailpit_build
            && let Some(build) = resolve(&bin, ComponentKind::Mailpit, chosen)
            && build.main_file_exists()
        {
            return Some(build);
        }
        newest_build(&bin, ComponentKind::Mailpit)
    }

    /// Returns the version of the Mailpit build to run.
    pub(super) fn mailpit_version(&self) -> Option<String> {
        self.mailpit_build().map(|build| build.manifest.version)
    }

    /// Returns the proxy server for a start or a re-attach, built anew when the Nginx
    /// version or the port changed. `None` (with a toast) when Nginx is missing, or when the
    /// running proxy still uses the old settings.
    pub(super) fn prepared_proxy(&mut self) -> Option<Arc<ProxyServer>> {
        let Some(version) = self.proxy_nginx() else {
            self.notify(
                NoticeLevel::Error,
                "The Web proxy needs Nginx. Install it in Components.".to_owned(),
            );
            return None;
        };
        let port = self.settings.proxy.port;
        let wanted = (version.clone(), port);
        let rebuild = self.proxy.built_for.as_ref() != Some(&wanted);
        if rebuild {
            if let Some(old) = &self.proxy.server
                && process_state(&old.status().state).is_up()
            {
                // Settings changed while it runs: the new server starts after a restart.
                return None;
            }
            let nginx_dir = component_dir(&self.paths.bin(), ComponentKind::Nginx, &version);
            let server = ProxyServer::new(&self.paths, &nginx_dir, port, self.clock());
            self.proxy.server = Some(Arc::new(server));
            self.proxy.built_for = Some(wanted);
        }
        self.proxy.server.clone()
    }

    /// Takes over a running proxy left from the last session (Re-attach), then writes the
    /// current routes into it.
    ///
    /// * `pid` - the running `nginx.exe` master process.
    ///
    /// Returns why it could not be taken over.
    pub(super) fn reattach_proxy(&mut self, pid: u32) -> Result<(), String> {
        let Some(server) = self.prepared_proxy() else {
            return Err("The Web proxy cannot be prepared.".to_owned());
        };
        server.adopt(pid).map_err(|error| error.to_string())?;
        self.proxy.started_ms = Some(now_ms());
        self.reload_proxy(true);
        Ok(())
    }

    /// Takes over a running Mailpit left from the last session (Re-attach).
    ///
    /// * `pid` - the running `mailpit.exe`.
    ///
    /// Returns why it could not be taken over.
    pub(super) fn reattach_mailpit(&mut self, pid: u32) -> Result<(), String> {
        let Some(service) = self.prepared_mailpit() else {
            return Err("Mailpit cannot be prepared.".to_owned());
        };
        service.adopt(pid).map_err(|error| error.to_string())?;
        self.mailpit.started_ms = Some(now_ms());
        Ok(())
    }

    /// Starts the proxy on a worker thread with every project's route.
    pub(super) fn start_proxy(&mut self) {
        if self.refuses_start_while_closing("The Web proxy") {
            return;
        }
        if self.proxy.busy {
            return;
        }
        let Some(server) = self.prepared_proxy() else {
            return;
        };
        let mut projects = Vec::new();
        for entry in &self.projects {
            projects.push(entry.project.clone());
        }
        server.set_extra_routes(self.extra_routes());
        server.set_wake_port(self.wake_port);
        server.set_share_routes(self.share_routes());
        self.prepare_https(&server);
        self.proxy.busy = true;
        self.proxy.started_ms = Some(now_ms());
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = service_result(server.start(&projects));
            let _ = events.send(Event::ProxyDone { result });
        });
    }

    /// Starts the Web proxy with a project that starts, when the proxy is installed but
    /// stopped, so the project's address answers (design updates AR). A proxy that fails to
    /// start shows the usual toast and never stops the project.
    pub(super) fn start_proxy_with_project(&mut self) {
        let installed = self.proxy_nginx().is_some();
        if !installed
            || self.closing.is_some()
            || self.proxy.busy
            || self.proxy.is_up()
            || self.proxy.restarts_by_itself()
        {
            return;
        }
        self.start_proxy();
    }

    /// Starts the proxy after the Nginx install of Install the Web proxy (0.1) is done, unless
    /// PenDevo is closing or the proxy runs already.
    pub(super) fn start_proxy_after_install(&mut self) {
        if self.closing.is_some() || self.proxy.is_up() || self.proxy_nginx().is_none() {
            return;
        }
        self.start_proxy();
    }

    /// Stops the proxy on a worker thread.
    pub(super) fn stop_proxy(&mut self) {
        if self.proxy.busy {
            self.proxy.start_again = false;
            // A start may wait minutes on a slow disk (roadmap milestone 40): Stop ends it,
            // and the start reports its end as usual.
            if let Some(server) = self.proxy.server.clone()
                && server.status().state.kind() == StateKind::Starting
            {
                std::thread::spawn(move || {
                    server.stop();
                });
            }
            return;
        }
        let Some(server) = self.proxy.server.clone() else {
            return;
        };
        self.proxy.busy = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            server.stop();
            let _ = events.send(Event::ProxyDone { result: Ok(()) });
        });
    }

    /// Returns why the ports of new settings cannot be taken over by the proxy, or `None` when
    /// they can. While the proxy is stopped every port is accepted: its next start checks them.
    ///
    /// * `wanted` - the proxy settings about to be saved.
    pub(super) fn proxy_port_problem(
        &self,
        wanted: &crate::settings::ProxySettings,
    ) -> Option<String> {
        let running_port = self.proxy.active_port()?;
        let current = &self.settings.proxy;
        let http_changed = wanted.port != current.port;
        if http_changed && !self.shares.is_empty() {
            return Some(format!(
                "The settings were not saved: a shared project uses Web proxy port {}. Stop \
                 sharing, then change the port.",
                current.port
            ));
        }
        let https_on = self.https_view().is_on();
        let own_ports = if https_on {
            vec![running_port, current.https_port]
        } else {
            vec![running_port]
        };
        let https_changed = https_on && wanted.https_port != current.https_port;
        for (changed, port, field) in [
            (http_changed, wanted.port, "Web proxy port"),
            (https_changed, wanted.https_port, "HTTPS port"),
        ] {
            if !changed || own_ports.contains(&port) || crate::ports::is_free(port) {
                continue;
            }
            let reason = format!("port {port} is in use");
            let reason = match self.explain_busy_port(&reason) {
                Some((explained, _)) => explained,
                None => format!("{reason} by another program"),
            };
            return Some(format!(
                "The settings were not saved: {reason}. Pick another {field}."
            ));
        }
        None
    }

    /// Restarts a running proxy that listens on another port than the one in Settings: Nginx
    /// is supervised by its port, so a reload is not enough. Projects keep running.
    pub(super) fn move_proxy_to_saved_port(&mut self) {
        if self.proxy.busy {
            // `on_proxy_done` asks again.
            return;
        }
        let Some(port) = self.proxy.active_port() else {
            return;
        };
        if port == self.settings.proxy.port {
            return;
        }
        self.stop_proxy();
        self.proxy.start_again = true;
    }

    /// Writes every route again and reloads the proxy.
    ///
    /// * `quiet` - a reload after a project change: skipped when the proxy is not running,
    ///   and only a failure is shown.
    pub(super) fn reload_proxy(&mut self, quiet: bool) {
        if self.proxy.busy {
            // A start in progress wrote the routes it was given and Nginx reads them as it
            // comes up: a route written now would be missed (a new project's address then
            // shows the project list) or overwritten by the start.
            self.proxy.reload_after_start = true;
            return;
        }
        let server = if quiet {
            match self.proxy.running_server() {
                Some((server, _)) => server,
                None => return,
            }
        } else {
            let Some(server) = self.proxy.server.clone() else {
                return;
            };
            server
        };
        let mut projects = Vec::new();
        for entry in &self.projects {
            projects.push(entry.project.clone());
        }
        server.set_extra_routes(self.extra_routes());
        server.set_wake_port(self.wake_port);
        server.set_share_routes(self.share_routes());
        self.prepare_https(&server);
        let ticket = server.update(projects);
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = match ticket.wait(RELOAD_TIMEOUT) {
                Some(result) => result,
                None => Err("The reload did not finish in time.".to_owned()),
            };
            let _ = events.send(Event::ProxyReloaded { result, quiet });
        });
    }

    /// Applies the end of a proxy start or stop.
    ///
    /// * `result` - the error message when it failed.
    pub(super) fn on_proxy_done(&mut self, result: Result<(), String>) {
        self.proxy.busy = false;
        if std::mem::take(&mut self.proxy.start_again) {
            self.start_proxy();
            return;
        }
        self.move_proxy_to_saved_port();
        if std::mem::take(&mut self.proxy.reload_after_start) {
            // Skipped when the proxy did not start or was stopped.
            self.reload_proxy(true);
        }
        if let Err(message) = result {
            // The owner is named before the reason becomes a sentence of the toast.
            let (message, action) = match self.explain_busy_port(&message) {
                Some((explained, action)) => (explained, action),
                None => (message, None),
            };
            self.notify_with_action(NoticeLevel::Error, proxy_failed(&message), action);
            return;
        }
        let warning = match &self.proxy.server {
            Some(server) => server.take_ipv6_warning(),
            None => None,
        };
        if let Some(text) = warning {
            self.notify(NoticeLevel::Warning, text);
        }
    }

    /// Applies the end of a proxy reload.
    ///
    /// * `result` - Nginx's message when the new config was refused.
    /// * `quiet` - do not show a success.
    pub(super) fn on_proxy_reloaded(&mut self, result: Result<(), String>, quiet: bool) {
        match result {
            Ok(()) => {
                self.proxy.last_reload_ms = Some(now_ms());
                if !quiet {
                    self.notify(NoticeLevel::Success, "Web proxy reloaded.".to_owned());
                }
            }
            Err(message) => self.notify(
                NoticeLevel::Error,
                format!("The Web proxy kept its old config. {message}"),
            ),
        }
    }

    /// Returns Mailpit's service for a start or a re-attach, built anew when the build to run
    /// changed (a new install, or another build picked in Services). `None` (with a toast)
    /// when Mailpit is missing.
    pub(super) fn prepared_mailpit(&mut self) -> Option<Arc<Service>> {
        let Some(version) = self.mailpit_build().map(|build| build.manifest.id) else {
            self.notify(
                NoticeLevel::Error,
                "Mailpit is not installed. Install it in Components.".to_owned(),
            );
            return None;
        };
        if self.mailpit.built_for.as_ref() != Some(&version) {
            let ranges = self.settings.ports;
            let spec = match mailpit_spec(
                &self.paths,
                &version,
                ranges.mailpit_smtp,
                ranges.mailpit_ui,
            ) {
                Ok(spec) => spec,
                Err(error) => {
                    self.notify(
                        NoticeLevel::Error,
                        format!("Mailpit did not start. {error}"),
                    );
                    return None;
                }
            };
            self.mailpit.service = Some(Service::new(spec, self.clock()));
            self.mailpit.built_for = Some(version);
        }
        self.mailpit.service.clone()
    }

    /// Starts Mailpit on a worker thread.
    pub(super) fn start_mailpit(&mut self) {
        if self.refuses_start_while_closing("Mailpit") {
            return;
        }
        if self.mailpit.busy {
            return;
        }
        let Some(service) = self.prepared_mailpit() else {
            return;
        };
        self.mailpit.busy = true;
        self.mailpit.started_ms = Some(now_ms());
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = service_result(service.start());
            let _ = events.send(Event::MailpitDone { result });
        });
    }

    /// Stops Mailpit on a worker thread.
    pub(super) fn stop_mailpit(&mut self) {
        if self.mailpit.busy {
            // A start may wait minutes on a slow disk (roadmap milestone 40): Stop ends it,
            // and the start reports its end as usual.
            if let Some(service) = self.mailpit.service.clone()
                && service.status().state.kind() == StateKind::Starting
            {
                std::thread::spawn(move || {
                    let _ = service.stop();
                });
            }
            return;
        }
        let Some(service) = self.mailpit.service.clone() else {
            return;
        };
        self.mailpit.busy = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let _ = service.stop();
            let _ = events.send(Event::MailpitDone { result: Ok(()) });
        });
    }

    /// Restarts Mailpit on a worker thread.
    pub(super) fn restart_mailpit(&mut self) {
        if self.refuses_start_while_closing("Mailpit") {
            return;
        }
        if self.mailpit.busy {
            return;
        }
        let Some(service) = self.mailpit.service.clone() else {
            self.start_mailpit();
            return;
        };
        // Another build was picked (or installed) since the last start: stop this one and
        // start that one (design updates AP.5).
        let wanted = self.mailpit_build().map(|build| build.manifest.id);
        if wanted.is_some() && self.mailpit.built_for != wanted {
            let Some(next) = self.prepared_mailpit() else {
                return;
            };
            self.mailpit.busy = true;
            self.mailpit.started_ms = Some(now_ms());
            let events = self.events.clone();
            std::thread::spawn(move || {
                let _ = service.stop();
                let result = service_result(next.start());
                let _ = events.send(Event::MailpitDone { result });
            });
            return;
        }
        self.mailpit.busy = true;
        self.mailpit.started_ms = Some(now_ms());
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = service_result(service.restart());
            let _ = events.send(Event::MailpitDone { result });
        });
    }

    /// Applies the end of a Mailpit start or stop.
    ///
    /// * `result` - the error message when it failed.
    pub(super) fn on_mailpit_done(&mut self, result: Result<(), String>) {
        self.mailpit.busy = false;
        if let Err(message) = result {
            self.notify(
                NoticeLevel::Error,
                format!("Mailpit did not start. {message}"),
            );
        }
    }

    /// Builds the proxy's view.
    pub(super) fn proxy_view(&mut self) -> SharedService {
        let (state, pid) = match &self.proxy.server {
            Some(server) => {
                let status = server.status();
                (process_state(&status.state), status.pid)
            }
            None => (ProcessState::Stopped, None),
        };
        let logs_folder = ProxyFolders::of(&self.paths).logs;
        let logs = vec![
            self.log_file(&logs_folder.join("access.log"), "access.log"),
            self.log_file(&logs_folder.join("error.log"), "error.log"),
        ];
        SharedService {
            started_ms: if state.is_up() {
                self.proxy.started_ms
            } else {
                None
            },
            state,
            pid,
            port: Some(self.settings.proxy.port),
            ui_port: None,
            version: self
                .proxy_nginx()
                .map(|pin| version_of_pin(&self.paths.bin(), ComponentKind::Nginx, &pin)),
            count: Some(self.projects.len() as u64),
            last_reload_ms: self.proxy.last_reload_ms,
            start_on_open: self.settings.proxy.start_on_open,
            start_page: self.wake_port.is_some(),
            logs,
            busy: self.proxy.busy,
        }
    }

    /// Asks Mailpit how many messages it holds, at most every [`MAIL_COUNT_EVERY`], on a
    /// worker thread. The answer arrives as [`Event::MailpitCount`].
    pub(super) fn count_mail(&mut self) {
        let running = match &self.mailpit.service {
            Some(service) => process_state(&service.status().state).is_up(),
            None => false,
        };
        if !running {
            self.mailpit.count = None;
            return;
        }
        let due = match self.mailpit.last_count {
            Some(at) => at.elapsed() >= MAIL_COUNT_EVERY,
            None => true,
        };
        if !due || self.mailpit.counting {
            return;
        }
        self.mailpit.counting = true;
        self.mailpit.last_count = Some(Instant::now());
        let port = self.settings.ports.mailpit_ui.0;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let count = read_message_total(port);
            let _ = events.send(Event::MailpitCount { count });
        });
    }

    /// Keeps the message count that a worker read.
    ///
    /// * `count` - the count, or `None` when Mailpit did not answer.
    pub(super) fn on_mailpit_count(&mut self, count: Option<u64>) {
        self.mailpit.counting = false;
        if count.is_some() {
            self.mailpit.count = count;
        }
    }

    /// Builds Mailpit's view.
    pub(super) fn mailpit_view(&mut self) -> SharedService {
        let (state, pid) = match &self.mailpit.service {
            Some(service) => {
                let status = service.status();
                (process_state(&status.state), status.pid)
            }
            None => (ProcessState::Stopped, None),
        };
        let up = state.is_up();
        let log = self.paths.mailpit_logs().join("mailpit.log");
        let logs = vec![self.log_file(&log, "mailpit.log")];
        SharedService {
            started_ms: if state.is_up() {
                self.mailpit.started_ms
            } else {
                None
            },
            state,
            pid,
            port: Some(self.settings.ports.mailpit_smtp),
            ui_port: Some(self.settings.ports.mailpit_ui),
            version: self.mailpit_version(),
            count: if up { self.mailpit.count } else { None },
            last_reload_ms: None,
            start_on_open: self.settings.mailpit_start_on_open,
            start_page: false,
            logs,
            busy: self.mailpit.busy,
        }
    }

    /// Collects everything that has to stop when the app closes.
    pub(super) fn shutdown_plan(&self) -> ShutdownPlan {
        let mut projects = Vec::new();
        for entry in &self.projects {
            if let Some(runner) = entry.runner_if_up() {
                projects.push((entry.project.name.as_str().to_owned(), runner));
            }
        }
        let proxy = match &self.proxy.server {
            Some(server) if process_state(&server.status().state).is_up() => {
                Some(Arc::clone(server))
            }
            _ => None,
        };
        let mailpit = match &self.mailpit.service {
            Some(service) if process_state(&service.status().state).is_up() => {
                Some(Arc::clone(service))
            }
            _ => None,
        };
        let mut redis = Vec::new();
        let mut mysql = Vec::new();
        for entry in &self.instances {
            if !entry.is_up() {
                continue;
            }
            let name = entry.instance.name.clone();
            if let Some(service) = entry.redis_service() {
                redis.push((name.clone(), service));
            }
            if let Some(server) = entry.sql_server() {
                mysql.push((name, server));
            }
        }
        ShutdownPlan {
            projects,
            proxy,
            adminer: self.adminer.service_if_up(),
            mailpit,
            redis,
            mysql,
        }
    }

    /// Starts stopping everything for the app's exit; the UI shows "Stopping services" until
    /// `closing.done`.
    pub(super) fn stop_all_for_exit(&mut self) {
        if self.closing.is_some() {
            return;
        }
        self.save_running();
        self.clear_start_queue();
        self.end_link_waits();
        self.dns = None;
        self.stop_all_shares_now();
        let plan = self.shutdown_plan();
        self.closing = Some(crate::api::Closing {
            waiting_for: plan.names(),
            ..Default::default()
        });
        for entry in &self.projects {
            entry.cancel_start();
        }
        // Running tasks are cancelled first; the services stop once each task has run its
        // clean-up and reported its end (see `continue_closing`).
        // SQL jobs, Set up HTTPS and a Cloudflare Disconnect are not cancelled: stopping them
        // in the middle would lose a password change, leave HTTPS half set up or leave the
        // tunnel half deleted.
        let cancelled = self.cancel_all_tasks();
        if cancelled > 0 || self.closing_has_work() {
            tracing::info!(
                "Closing: cancelled {cancelled} running task(s); services stop once every task, SQL job, HTTPS set-up and Cloudflare Disconnect has ended"
            );
            self.closing_waits_for_tasks = true;
            return;
        }
        self.run_shutdown_plan(plan);
    }

    /// Stops the services of a closing that waited for its cancelled tasks, once none of them
    /// runs any more. Called on every tick of the engine.
    pub(super) fn continue_closing(&mut self) {
        if !self.closing_waits_for_tasks || self.closing_has_work() {
            return;
        }
        self.closing_waits_for_tasks = false;
        // A task may have started something before it saw Cancel: the plan is made now.
        let plan = self.shutdown_plan();
        if let Some(closing) = &mut self.closing {
            closing.waiting_for = plan.names();
        }
        self.dirty = true;
        self.run_shutdown_plan(plan);
    }

    /// Returns whether the closing must still wait before it stops the services: a task, an
    /// SQL job, an HTTPS set-up (Windows' trust dialog) or a Cloudflare Disconnect (deleting
    /// the tunnel) has not ended yet.
    fn closing_has_work(&self) -> bool {
        self.has_running_tasks()
            || self.has_admin_jobs()
            || self.https_busy
            || self.cloudflare_disconnecting()
    }

    /// Returns whether PenDevo is closing, when nothing new may start (an instance, a project,
    /// Adminer, the browser or a terminal); a worker that ends during the closing must not
    /// start what it would start otherwise.
    ///
    /// * `what` - what was not started, for the log.
    pub(super) fn refuses_start_while_closing(&self, what: &str) -> bool {
        if self.session_ended {
            tracing::info!("Windows is ending the session: {what} is not started");
            return true;
        }
        if self.closing.is_none() {
            return false;
        }
        tracing::info!("Closing: {what} is not started");
        true
    }

    /// Runs a shutdown plan on its own thread; it reports each stopped item and then the end.
    ///
    /// * `plan` - what to stop.
    fn run_shutdown_plan(&self, plan: ShutdownPlan) {
        let events = self.events.clone();
        std::thread::spawn(move || {
            let progress = events.clone();
            plan.run(&move |finished| {
                let _ = progress.send(Event::ClosingProgress { finished });
            });
            let _ = events.send(Event::ClosingDone);
        });
    }

    /// Returns the closing view for the snapshot: the closing as it stands, with the
    /// database instances that are still coming up marked, so the view can say it waits
    /// for them to finish starting.
    pub(super) fn closing_view(&self) -> Option<crate::api::Closing> {
        let mut closing = self.closing.clone()?;
        if closing.done {
            return Some(closing);
        }
        for entry in &self.instances {
            let name = &entry.instance.name;
            if !closing.waiting_for.contains(name) {
                continue;
            }
            let initializing = match entry.busy() {
                Some("Initializing") => true,
                Some("Starting" | "Restarting") => false,
                _ => continue,
            };
            closing.still_starting.push(crate::api::StillStarting {
                name: name.clone(),
                initializing,
            });
        }
        Some(closing)
    }

    /// Stops everything on this thread; used when the UI went away without closing properly.
    pub(super) fn stop_everything_now(&mut self) {
        if self.closing.is_none() {
            self.save_running();
        }
        self.clear_start_queue();
        self.end_link_waits();
        for entry in &self.projects {
            entry.cancel_start();
        }
        self.cancel_all_tasks();
        self.stop_all_shares_now();
        self.shutdown_plan().run(&|_| {});
    }
}

/// How often the Mailpit message count is read.
const MAIL_COUNT_EVERY: Duration = Duration::from_secs(5);

/// Reads the message total from Mailpit's API on 127.0.0.1 (plain HTTP, no proxy).
///
/// * `port` - Mailpit's web UI port.
///
/// Returns the total, or `None` when Mailpit did not answer.
fn read_message_total(port: u16) -> Option<u64> {
    use std::io::{Read, Write};
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let request = format!(
        "GET /api/v1/messages?limit=1 HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).ok()?;
    parse_message_total(&String::from_utf8_lossy(&response))
}

/// Reads `total` from the JSON body of an HTTP response.
///
/// * `response` - the whole response, headers first.
fn parse_message_total(response: &str) -> Option<u64> {
    let (head, body) = response.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.") || !head.lines().next()?.contains(" 200") {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value["total"].as_u64()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::Port;

    #[test]
    fn a_proxy_on_a_busy_port_says_where_to_pick_another() {
        assert_eq!(
            proxy_failed(
                "port 80 is in use by Windows (HTTP.sys, PID 4): IIS or another Windows web \
                 service holds it; netsh http show servicestate lists them"
            ),
            "The Web proxy did not start. Port 80 is in use by Windows (HTTP.sys, PID 4): IIS or \
             another Windows web service holds it; netsh http show servicestate lists them. Stop \
             it, or pick another Web proxy port in Settings › Web and domains."
        );
        assert_eq!(
            proxy_failed("Web proxy has an invalid config: x"),
            "The Web proxy did not start. Web proxy has an invalid config: x"
        );
    }

    /// A project created while the Web proxy starts (PenDevo opening with the proxy set to
    /// start, then `pendevo create`) gets its route once the start is done: the start wrote
    /// only the routes it was given, and a reload during it was lost.
    #[test]
    fn a_route_change_during_a_proxy_start_is_reloaded_after_it() {
        use crate::api::Snapshot;
        use std::sync::RwLock;

        let root =
            std::env::temp_dir().join(format!("pendevo-proxy-late-route-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        core.proxy.busy = true;
        core.reload_proxy(true);
        assert!(
            core.proxy.reload_after_start,
            "the change was dropped while the proxy started"
        );
        core.on_proxy_done(Ok(()));
        assert!(!core.proxy.busy);
        assert!(!core.proxy.reload_after_start, "the change was applied");
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    /// An engine whose Web proxy counts as running on port 18480: a stand-in process plays
    /// its Nginx, so nothing listens there.
    ///
    /// * `case` - names the folder of this test.
    #[allow(
        clippy::zombie_processes,
        reason = "the proxy's job object ends the stand-in"
    )]
    fn engine_with_running_proxy(case: &str) -> Core {
        use super::super::links::engine_tests::{engine, install_proxy};

        let (mut core, _) = engine(case);
        install_proxy(&core);
        core.settings.proxy.port = Port(18480);
        core.settings.proxy.https_port = Port(18443);
        let server = core.prepared_proxy().unwrap();
        let stand_in = std::process::Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        server.adopt(stand_in.id()).unwrap();
        assert!(core.proxy.is_up());
        core
    }

    /// Saves the proxy's ports as Settings does.
    ///
    /// Returns whether the save was accepted, and its message.
    fn save_ports(core: &mut Core, http: Port, https: Port) -> (bool, String) {
        let mut settings = core.settings.clone();
        settings.proxy.port = http;
        settings.proxy.https_port = https;
        core.save_settings(*crate::api::Save::new(settings, None));
        let outcome = core.saves.last().unwrap();
        (outcome.saved, outcome.message.clone())
    }

    /// A port that another program (this test) listens on.
    fn busy_port() -> (std::net::TcpListener, Port) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = Port(listener.local_addr().unwrap().port());
        (listener, port)
    }

    /// Without the restart Nginx stayed on the old port while every check and link used the
    /// new one ("No HTTP answer" on a site that works).
    #[test]
    fn a_new_http_port_restarts_the_running_proxy_on_it() {
        use super::super::links::engine_tests::finish;

        let mut core = engine_with_running_proxy("proxy-port-moves");
        let (saved, message) = save_ports(&mut core, Port(18481), Port(18443));
        assert!(saved, "{message}");
        assert!(core.proxy.start_again);

        let deadline = Instant::now() + Duration::from_secs(20);
        while core.proxy.is_up() {
            assert!(Instant::now() < deadline, "the old proxy never stopped");
            std::thread::sleep(Duration::from_millis(20));
        }
        core.on_proxy_done(Ok(()));
        assert!(core.proxy.is_busy(), "the proxy did not start again");
        assert_eq!(core.proxy.built_for.as_ref().unwrap().1, Port(18481));
        finish(core);
    }

    #[test]
    fn a_stop_during_the_move_to_a_new_port_keeps_the_proxy_stopped() {
        use super::super::links::engine_tests::finish;

        let mut core = engine_with_running_proxy("proxy-port-stop");
        save_ports(&mut core, Port(18481), Port(18443));
        core.stop_proxy();
        assert!(!core.proxy.start_again);
        finish(core);
    }

    #[test]
    fn a_new_https_port_does_not_restart_the_proxy() {
        use super::super::links::engine_tests::finish;

        let mut core = engine_with_running_proxy("proxy-https-port");
        core.https_state = crate::certs::TrustState::Trusted;
        let (saved, message) = save_ports(&mut core, Port(18480), Port(18444));
        assert!(saved, "{message}");
        assert!(!core.proxy.is_busy());
        assert!(core.proxy.is_up());
        finish(core);
    }

    #[test]
    fn a_port_of_another_program_is_refused_and_the_proxy_runs_on() {
        use super::super::links::engine_tests::finish;

        let mut core = engine_with_running_proxy("proxy-port-busy");
        core.https_state = crate::certs::TrustState::Trusted;
        let (_listener, busy) = busy_port();
        for (http, https, field) in [
            (busy, Port(18443), "Web proxy port"),
            (Port(18480), busy, "HTTPS port"),
        ] {
            let (saved, message) = save_ports(&mut core, http, https);
            assert!(!saved, "{field} {busy} was saved");
            assert!(
                message.contains(&format!("port {busy} is in use by")),
                "{message}"
            );
            assert!(
                message.ends_with(&format!("Pick another {field}.")),
                "{message}"
            );
            assert_eq!(core.settings.proxy.port, Port(18480));
            assert_eq!(core.settings.proxy.https_port, Port(18443));
            assert!(core.proxy.is_up() && !core.proxy.is_busy());
        }
        finish(core);
    }

    #[test]
    fn a_stopped_proxy_takes_any_port_and_stays_stopped() {
        use super::super::links::engine_tests::{engine, finish, install_proxy};

        let (mut core, _) = engine("proxy-port-stopped");
        install_proxy(&core);
        let (_listener, busy) = busy_port();
        let (saved, message) = save_ports(&mut core, busy, Port(18443));
        assert!(saved, "{message}");
        assert!(!core.proxy.is_busy());
        finish(core);
    }

    #[test]
    fn the_mailpit_total_is_read_from_a_200_answer() {
        let ok =
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"total\":12,\"unread\":3}";
        assert_eq!(parse_message_total(ok), Some(12));
        let error = "HTTP/1.1 404 Not Found\r\n\r\n{\"total\":1}";
        assert_eq!(parse_message_total(error), None);
    }

    /// Mailpit runs the newest installed build until another one is picked in Services; a
    /// picked build that is no longer in `bin` falls back to the newest one, and the service
    /// is built anew for the next start (design updates AP.5).
    #[test]
    fn mailpit_runs_the_picked_build_or_the_newest() {
        use crate::api::Snapshot;
        use crate::builds::resolve::fake_build;
        use std::sync::RwLock;

        let root =
            std::env::temp_dir().join(format!("pendevo-mailpit-build-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let bin = core.paths.bin();
        let newest = fake_build(&bin, ComponentKind::Mailpit, "mailpit-1.27.10", "1.27.10");
        let older = fake_build(&bin, ComponentKind::Mailpit, "mailpit-1.26.2", "1.26.2");
        assert_eq!(core.mailpit_version().as_deref(), Some("1.27.10"));
        core.prepared_mailpit().unwrap();
        assert_eq!(core.mailpit.built_for, Some(newest.manifest.id));

        core.settings.mailpit_build = Some(older.manifest.id.clone());
        assert_eq!(core.mailpit_version().as_deref(), Some("1.26.2"));
        core.prepared_mailpit().unwrap();
        assert_eq!(core.mailpit.built_for, Some(older.manifest.id.clone()));

        std::fs::remove_dir_all(&older.folder).unwrap();
        assert_eq!(core.mailpit_version().as_deref(), Some("1.27.10"));
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Ends an Nginx install and returns whether the proxy began to start.
    ///
    /// * `case` - names the data folder of this case.
    /// * `from_proxy_dialog` - the install was started by Install the Web proxy (0.1).
    /// * `closing` - PenDevo is closing when the install ends.
    /// * `end` - how the install ends.
    fn proxy_starts_after_install(
        case: &str,
        from_proxy_dialog: bool,
        closing: bool,
        end: crate::api::TaskState,
    ) -> bool {
        use crate::api::{Snapshot, TaskKind};
        use crate::builds::resolve::fake_build;
        use std::sync::RwLock;

        let root = std::env::temp_dir().join(format!(
            "pendevo-proxy-install-{case}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        fake_build(
            &core.paths.bin(),
            ComponentKind::Nginx,
            "nginx-1.30.8",
            "1.30.8",
        );
        let (id, _) = core.add_task(
            TaskKind::Install {
                kind: ComponentKind::Nginx,
                version: "1.30.8".to_owned(),
                arch: crate::builds::Arch::X64,
            },
            "Downloading",
        );
        if from_proxy_dialog {
            core.proxy_install = Some(id);
        }
        if closing {
            core.stop_all_for_exit();
        }
        core.on_task_finished(id, end);
        let started = core.proxy.busy;
        assert!(
            core.proxy_install.is_none(),
            "the mark outlived its install"
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
        started
    }

    /// The Nginx install of Install the Web proxy (0.1) starts the proxy once it is done; a
    /// Cancel, a failure, the closing of PenDevo and an Nginx install from Components do not.
    #[test]
    fn only_a_finished_install_from_the_proxy_dialog_starts_the_proxy() {
        use crate::api::TaskState;
        let failed = TaskState::Failed {
            message: "The checksum does not match.".to_owned(),
        };
        assert!(proxy_starts_after_install(
            "done",
            true,
            false,
            TaskState::Done
        ));
        assert!(!proxy_starts_after_install(
            "components",
            false,
            false,
            TaskState::Done
        ));
        assert!(!proxy_starts_after_install(
            "cancelled",
            true,
            false,
            TaskState::Cancelled
        ));
        assert!(!proxy_starts_after_install("failed", true, false, failed));
        assert!(!proxy_starts_after_install(
            "closing",
            true,
            true,
            TaskState::Done
        ));
    }
}
