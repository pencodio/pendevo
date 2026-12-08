//! Running the Web proxy (spec: "Web proxy and domains", "One reload queue").
//!
//! Every change to the routes goes through one queue. It waits 200 ms to gather changes,
//! writes all files, runs `nginx -t` once and, when the test passes and the proxy runs,
//! `nginx -s reload` once. A failed test puts the previous files back, so the running proxy
//! and the files on disk keep matching.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::paths::Paths;
use crate::ports::{self, Ipv6Loopback, Port};
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{Service, ServiceSpec, ServiceStatus};
use crate::project::Project;
use crate::runtime::RunError;
use crate::runtime::env::Environment;
use crate::runtime::oneshot::{self, OneShot};
use crate::runtime::project::{arguments, nginx_arguments};
use crate::runtime::slow_start::SERVER_START_LIMIT;
use crate::services::proxy::{ExtraRoute, Listen, ProxyFolders, ShareRoute, write_proxy_files};
use crate::sync::lock;

/// How long the queue waits for more changes before applying them.
pub const GATHER_TIME: Duration = Duration::from_millis(200);
/// How long a reload waits for a proxy that is coming up to run.
const RELOAD_SETTLE_WAIT: Duration = Duration::from_secs(10);
/// How often a reload checks whether a proxy that is coming up runs yet.
const STATE_POLL: Duration = Duration::from_millis(50);
/// `nginx -t` and `nginx -s reload` may take this long.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// One change waiting in the queue.
struct Change {
    projects: Vec<Project>,
    reply: Sender<Result<(), String>>,
}

/// The answer to one queued change, once its batch was applied.
#[derive(Debug)]
pub struct ReloadTicket {
    receiver: Receiver<Result<(), String>>,
}

impl ReloadTicket {
    /// Waits for the batch that holds this change.
    ///
    /// * `timeout` - how long to wait.
    ///
    /// Returns `Ok` when the files were written and the test passed, `Err` with Nginx's
    /// message otherwise, or `None` on timeout.
    pub fn wait(&self, timeout: Duration) -> Option<Result<(), String>> {
        self.receiver.recv_timeout(timeout).ok()
    }
}

/// What the queue thread and the commands share.
struct Shared {
    folders: ProxyFolders,
    nginx_dir: PathBuf,
    port: Port,
    service: Arc<Service>,
    /// PenDevo's own routes (Adminer), written with every change.
    extra: Mutex<Vec<ExtraRoute>>,
    /// The public hostnames of shared projects, written with every change.
    shares: Mutex<Vec<ShareRoute>>,
    /// Whether the proxy also listens on [::1]; decided at each start.
    ipv6: Mutex<bool>,
    /// The HTTPS port while local HTTPS is on.
    https: Mutex<Option<Port>>,
    /// Why the last start left out [::1], until the engine shows it.
    ipv6_warning: Mutex<Option<String>>,
    /// The wake listener's port, written into every project route (roadmap 40.3).
    wake: Mutex<Option<Port>>,
}

/// The Web proxy: one shared Nginx with a route per project.
pub struct ProxyServer {
    shared: Arc<Shared>,
    queue: Mutex<Sender<Change>>,
}

impl std::fmt::Debug for ProxyServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProxyServer")
            .field("port", &self.shared.port)
            .field("status", &self.shared.service.status())
            .finish()
    }
}

impl ProxyServer {
    /// Prepares the proxy and starts its reload queue. Nothing is started yet.
    ///
    /// * `paths` - the app folders.
    /// * `nginx_dir` - `bin\nginx\<version>` of the proxy's Nginx.
    /// * `port` - the proxy port (Settings, 80 by default).
    /// * `clock` - the clock for start timeouts.
    pub fn new(paths: &Paths, nginx_dir: &Path, port: Port, clock: Arc<dyn Clock>) -> ProxyServer {
        let folders = ProxyFolders::of(paths);
        let mut environment = Environment::from_system();
        environment.prepend_path(&[nginx_dir.to_path_buf()]);
        let spec = ServiceSpec {
            name: "Web proxy".to_owned(),
            program: nginx_dir.join("nginx.exe"),
            command_line: arguments(&nginx_arguments(
                &folders.run,
                &folders.main_conf(),
                &folders.logs.join("error.log"),
                &[],
            )),
            working_dir: folders.run.clone(),
            environment: environment.to_list(),
            log_file: folders.logs.join("console.log"),
            ports: vec![port],
            ipv6_optional: true,
            ready_port: Some(port),
            // It waits while nginx is alive (roadmap milestone 40).
            start_timeout: SERVER_START_LIMIT,
            // Spec: "It restarts automatically on crash (3 times per 60 s, like php-cgi)".
            auto_restart: true,
            slow_start: false,
            graceful_stop: None,
            terminal: None,
        };
        let shared = Arc::new(Shared {
            folders,
            nginx_dir: nginx_dir.to_path_buf(),
            port,
            service: Service::new(spec, clock),
            extra: Mutex::new(Vec::new()),
            shares: Mutex::new(Vec::new()),
            ipv6: Mutex::new(false),
            https: Mutex::new(None),
            ipv6_warning: Mutex::new(None),
            wake: Mutex::new(None),
        });
        let (sender, receiver) = mpsc::channel::<Change>();
        let worker = Arc::clone(&shared);
        std::thread::spawn(move || run_queue(&worker, &receiver));
        ProxyServer {
            shared,
            queue: Mutex::new(sender),
        }
    }

    /// Writes every route, checks the config and starts the proxy.
    ///
    /// * `projects` - every project.
    ///
    /// Returns the status once Running, or why it did not start.
    pub fn start(&self, projects: &[Project]) -> Result<ServiceStatus, RunError> {
        self.choose_ipv6();
        if let Err(message) = self.shared.apply(projects, false) {
            return Err(RunError::ServiceFailed {
                service: "Web proxy".to_owned(),
                reason: format!("has an invalid config: {message}"),
                log: self.shared.folders.logs.join("error.log"),
                log_tail: Vec::new(),
            });
        }
        Ok(self.shared.service.start()?)
    }

    /// Decides whether the proxy listens on [::1] too, unless it already runs (then [::1]
    /// is taken by the proxy itself and the last choice stays).
    fn choose_ipv6(&self) {
        let kind = self.shared.service.status().state.kind();
        if kind != StateKind::Stopped && kind != StateKind::Crashed {
            return;
        }
        let port = self.shared.port;
        let state = ports::ipv6_loopback(port);
        *lock(&self.shared.ipv6) = state == Ipv6Loopback::Free;
        *lock(&self.shared.ipv6_warning) = if state == Ipv6Loopback::Busy {
            let owner =
                ports::ipv6_loopback_owner(port).unwrap_or_else(|| "another program".to_owned());
            Some(format!(
                "Port {port} on [::1] is used by {owner}, so the Web proxy listens on 127.0.0.1 \
                 only. Programs that try [::1] first, such as Node 18, cannot open .localhost \
                 domains until it is free and the proxy restarts."
            ))
        } else {
            None
        };
    }

    /// Takes over a running proxy left from an earlier PenDevo session (Re-attach). The
    /// next reload keeps [::1] when the proxy listens there now.
    ///
    /// * `pid` - the running `nginx.exe` master process.
    ///
    /// Returns the status (Running), or why the process could not be taken over.
    pub fn adopt(&self, pid: u32) -> std::io::Result<ServiceStatus> {
        let status = self.shared.service.adopt(pid)?;
        *lock(&self.shared.ipv6) = ports::ipv6_loopback(self.shared.port) == Ipv6Loopback::Busy;
        Ok(status)
    }

    /// Returns why the last start left out [::1], once; `None` when it did not.
    pub fn take_ipv6_warning(&self) -> Option<String> {
        lock(&self.shared.ipv6_warning).take()
    }

    /// Stops the proxy. Projects stay reachable on their own ports.
    pub fn stop(&self) -> Option<ServiceStatus> {
        self.shared.service.stop().ok()
    }

    /// Returns the proxy's status.
    pub fn status(&self) -> ServiceStatus {
        self.shared.service.status()
    }

    /// Returns the supervised service.
    pub fn service(&self) -> &Arc<Service> {
        &self.shared.service
    }

    /// Turns local HTTPS on (with its port) or off. It is written with the next start or
    /// [`ProxyServer::update`]; the certificates must be in place by then.
    ///
    /// * `port` - the HTTPS port, or `None` for HTTP only.
    pub fn set_https(&self, port: Option<Port>) {
        *lock(&self.shared.https) = port;
    }

    /// Sets PenDevo's own routes (Adminer). They are written with the next start or
    /// [`ProxyServer::update`].
    ///
    /// * `routes` - every extra route.
    pub fn set_extra_routes(&self, routes: Vec<ExtraRoute>) {
        *lock(&self.shared.extra) = routes;
    }

    /// Sets the port of the wake listener that every project route sends `/__pendevo/` to
    /// (roadmap 40.3). It is written with the next start or [`ProxyServer::update`].
    ///
    /// * `port` - the listener's port, or `None` for no start page.
    pub fn set_wake_port(&self, port: Option<Port>) {
        *lock(&self.shared.wake) = port;
    }

    /// Sets the public hostnames of shared projects. They are written with the next start or
    /// [`ProxyServer::update`].
    ///
    /// * `routes` - one entry per shared project.
    pub fn set_share_routes(&self, routes: Vec<ShareRoute>) {
        *lock(&self.shared.shares) = routes;
    }

    /// Queues a change of the routes: a project was created, renamed, deleted, or its
    /// domain, aliases or backend port changed.
    ///
    /// * `projects` - every project after the change.
    ///
    /// Returns a ticket that tells when the change was applied.
    pub fn update(&self, projects: Vec<Project>) -> ReloadTicket {
        let (reply, receiver) = mpsc::channel();
        let change = Change { projects, reply };
        if let Err(error) = lock(&self.queue).send(change) {
            // The queue thread is gone only when the app is closing.
            let _ = error
                .0
                .reply
                .send(Err("The Web proxy is shutting down.".to_owned()));
        }
        ReloadTicket { receiver }
    }
}

/// The queue thread: gathers changes for [`GATHER_TIME`], applies the newest list once and
/// answers every change in the batch.
fn run_queue(shared: &Shared, receiver: &Receiver<Change>) {
    while let Ok(first) = receiver.recv() {
        let mut projects = first.projects;
        let mut replies = vec![first.reply];
        loop {
            match receiver.recv_timeout(GATHER_TIME) {
                Ok(change) => {
                    projects = change.projects;
                    replies.push(change.reply);
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let result = shared.apply(&projects, true);
        for reply in replies {
            let _ = reply.send(result.clone());
        }
    }
}

impl Shared {
    /// Writes the files, tests them and, when asked and running, reloads the proxy. On a
    /// failed test the previous files are put back.
    fn apply(&self, projects: &[Project], reload: bool) -> Result<(), String> {
        let backup = read_config_files(&self.folders);
        let extra = lock(&self.extra).clone();
        let shares = lock(&self.shares).clone();
        let ipv6 = *lock(&self.ipv6);
        let listen = Listen {
            http: self.port,
            https: *lock(&self.https),
            ipv6,
            wake: *lock(&self.wake),
        };
        let written = write_proxy_files(
            &self.folders,
            &self.nginx_dir,
            &listen,
            projects,
            &extra,
            &shares,
        );
        if let Err(error) = written {
            restore_config_files(&self.folders, &backup);
            return Err(error.to_string());
        }
        let (code, output) = self.nginx(&["-t"]);
        if code != Some(0) {
            restore_config_files(&self.folders, &backup);
            return Err(output.trim().to_owned());
        }
        let state = || self.service.status().state.kind();
        if reload && settled_kind(&state, RELOAD_SETTLE_WAIT, STATE_POLL) == StateKind::Running {
            let (code, output) = self.nginx(&["-s", "reload"]);
            if code != Some(0) {
                return Err(output.trim().to_owned());
            }
        }
        Ok(())
    }

    /// Runs the proxy's `nginx.exe` with its prefix and config plus the given arguments.
    ///
    /// Returns the exit code (`None` when it did not run) and its output.
    fn nginx(&self, extra: &[&str]) -> (Option<u32>, String) {
        let log = self.folders.logs.join("command.log");
        let _ = std::fs::remove_file(&log);
        let command = OneShot {
            program: self.nginx_dir.join("nginx.exe"),
            command_line: arguments(&nginx_arguments(
                &self.folders.run,
                &self.folders.main_conf(),
                &self.folders.logs.join("error.log"),
                extra,
            )),
            working_dir: self.folders.run.clone(),
            environment: Environment::from_system().to_list(),
            log_file: log.clone(),
            timeout: COMMAND_TIMEOUT,
        };
        let result = oneshot::run(&command, None);
        let output = std::fs::read_to_string(&log).unwrap_or_default();
        match result {
            Ok(code) => (Some(code), output),
            Err(error) => (None, format!("{error}\n{output}")),
        }
    }
}

/// Waits while the proxy is coming up (a restart after a crash), so files written meanwhile
/// are reloaded once it runs instead of being missed: Nginx read the old ones as it started.
///
/// * `kind` - reads the proxy's state.
/// * `timeout` - the longest wait.
/// * `pause` - the time between reads.
///
/// Returns the state once it is no longer Starting, or Starting after the timeout.
fn settled_kind(kind: &dyn Fn() -> StateKind, timeout: Duration, pause: Duration) -> StateKind {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let now = kind();
        if now != StateKind::Starting || std::time::Instant::now() >= deadline {
            return now;
        }
        std::thread::sleep(pause);
    }
}

/// Reads `nginx.conf` and every route file, so a failed change can be undone.
fn read_config_files(folders: &ProxyFolders) -> BTreeMap<PathBuf, Option<String>> {
    let mut files = BTreeMap::new();
    let main = folders.main_conf();
    files.insert(main.clone(), std::fs::read_to_string(&main).ok());
    if let Ok(entries) = std::fs::read_dir(folders.sites()) {
        for entry in entries.flatten() {
            let path = entry.path();
            files.insert(path.clone(), std::fs::read_to_string(&path).ok());
        }
    }
    files
}

/// Puts the files back as they were and removes route files added since.
fn restore_config_files(folders: &ProxyFolders, backup: &BTreeMap<PathBuf, Option<String>>) {
    if let Ok(entries) = std::fs::read_dir(folders.sites()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !backup.contains_key(&path) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    for (path, content) in backup {
        match content {
            Some(text) => {
                let _ = std::fs::write(path, text);
            }
            None => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_reload_waits_for_a_proxy_that_is_coming_up() {
        let reads = Cell::new(0);
        let kind = || {
            reads.set(reads.get() + 1);
            if reads.get() < 4 {
                StateKind::Starting
            } else {
                StateKind::Running
            }
        };
        let settled = settled_kind(&kind, Duration::from_secs(5), Duration::from_millis(1));
        assert_eq!(settled, StateKind::Running);
        assert_eq!(reads.get(), 4);
    }

    #[test]
    fn a_reload_does_not_wait_for_a_stopped_proxy_or_past_the_timeout() {
        let stopped = || StateKind::Stopped;
        assert_eq!(
            settled_kind(&stopped, Duration::from_secs(5), Duration::from_millis(1)),
            StateKind::Stopped
        );
        let starting = || StateKind::Starting;
        assert_eq!(
            settled_kind(
                &starting,
                Duration::from_millis(20),
                Duration::from_millis(5)
            ),
            StateKind::Starting
        );
    }
}
