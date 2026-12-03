//! The Cloudflare account and the named tunnel in the engine (milestone 14).
//!
//! Connect runs the login on a worker thread and opens the login page in the browser; once the
//! certificate arrives, PenDevo's tunnel is created and the account file saved. One runner
//! serves every named share; it is started again with a new ingress config whenever a named
//! share starts or stops.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::{Core, Event};
use crate::api::{
    CloudflareTask, CloudflareView, NoticeLevel, OpenTarget, ShareRequest, TaskKind, TaskState,
};
use crate::paths::Paths;
use crate::process::state::StateKind;
use crate::process::supervisor::Service;
use crate::runtime::cloudflare::{self, Account, MadeTunnel, TunnelError};
use crate::runtime::tunnel;

/// The Cloudflare account and the named tunnel's runner.
pub(super) struct CloudflareState {
    /// The connected account; `None` when Cloudflare is not connected.
    pub account: Option<Account>,
    task: Option<CloudflareTask>,
    login_url: Option<String>,
    /// The runner of the named tunnel while any named share runs.
    runner: Option<Arc<Service>>,
    /// Goes up with every runner start, so an older start's result is ignored.
    generation: u64,
    /// A runner start is in progress (the old runner is stopped on purpose meanwhile).
    restarting: bool,
}

impl CloudflareState {
    /// Creates the state of a PenDevo with no account loaded yet.
    pub fn new() -> CloudflareState {
        CloudflareState {
            account: None,
            task: None,
            login_url: None,
            runner: None,
            generation: 0,
            restarting: false,
        }
    }
}

impl Core {
    /// Returns the Cloudflare part of the snapshot.
    pub(super) fn cloudflare_view(&self) -> CloudflareView {
        let state = &self.cloudflare;
        let mut view = CloudflareView {
            connected: state.account.is_some(),
            task: state.task,
            login_url: state.login_url.clone(),
            ..CloudflareView::default()
        };
        if let Some(account) = &state.account {
            view.tunnel = Some(account.tunnel_name.clone());
            view.domain = account.domain.clone();
            view.hostnames = account.hostnames.clone();
        }
        view
    }

    /// Starts Connect Cloudflare: the login, then PenDevo's tunnel. It runs as a task, so
    /// Cancel and the closing of PenDevo stop it like any other task.
    pub(super) fn connect_cloudflare(&mut self) {
        if self.cloudflare.task.is_some()
            || self.cloudflare.account.is_some()
            || self.refuses_start_while_closing("Connect Cloudflare")
        {
            return;
        }
        let Some(program) = self.cloudflared_program() else {
            self.notify(
                NoticeLevel::Error,
                "Install cloudflared in Components before connecting Cloudflare.".to_owned(),
            );
            return;
        };
        let steps = CloudflaredSteps {
            paths: self.paths.clone(),
            program,
            clock: self.clock(),
        };
        self.start_connect(Box::new(steps));
    }

    /// Adds the Connect task and runs its stages on a worker thread.
    ///
    /// * `steps` - what each stage runs (cloudflared, or a stand-in in tests).
    fn start_connect(&mut self, steps: Box<dyn ConnectSteps>) {
        let (id, cancel) = self.add_task(TaskKind::ConnectCloudflare, LOGIN_STEP);
        self.cloudflare.task = Some(CloudflareTask::Connecting);
        self.cloudflare.login_url = None;
        self.dirty = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let progress = |step: &str| {
                let _ = events.send(Event::TaskProgress {
                    id,
                    step: step.to_owned(),
                    done: 0,
                    total: None,
                });
            };
            let login_url = |url: String| {
                let _ = events.send(Event::CloudflareLoginUrl { url });
            };
            let end = connect(steps.as_ref(), &cancel, &progress, &login_url);
            let _ = events.send(Event::CloudflareConnected { id, end });
        });
    }

    /// Opens the login page the login printed.
    ///
    /// * `url` - the page.
    pub(super) fn on_cloudflare_login_url(&mut self, url: String) {
        if self.cloudflare.task != Some(CloudflareTask::Connecting) {
            return;
        }
        self.cloudflare.login_url = Some(url.clone());
        self.dirty = true;
        self.open(OpenTarget::Url(url));
    }

    /// Applies the end of Connect. A cancelled Connect ends quietly, like other tasks.
    ///
    /// * `id` - the Connect task.
    /// * `end` - the saved account, a cancel, or why there is no account.
    pub(super) fn on_cloudflare_connected(&mut self, id: u64, end: ConnectEnd) {
        self.cloudflare.task = None;
        self.cloudflare.login_url = None;
        self.dirty = true;
        match end {
            ConnectEnd::Connected(account) => {
                self.finish_task_quietly(id, TaskState::Done);
                let message = match &account.domain {
                    Some(domain) => format!(
                        "Cloudflare is connected: projects can be shared on {domain} through the tunnel {}.",
                        account.tunnel_name
                    ),
                    None => format!(
                        "Cloudflare is connected with the tunnel {}. Type the domain you picked in Settings › Web and domains.",
                        account.tunnel_name
                    ),
                };
                self.cloudflare.account = Some(account);
                self.notify(NoticeLevel::Success, message);
            }
            ConnectEnd::Cancelled { left } => {
                self.finish_task_quietly(id, TaskState::Cancelled);
                if let Some(left) = left {
                    self.notify(NoticeLevel::Warning, left);
                }
            }
            ConnectEnd::Failed(reason) => {
                self.finish_task_quietly(
                    id,
                    TaskState::Failed {
                        message: reason.clone(),
                    },
                );
                self.notify(
                    NoticeLevel::Error,
                    format!("Cloudflare is not connected. {reason}"),
                );
            }
        }
    }

    /// Starts Disconnect: stops the named shares and deletes PenDevo's tunnel with
    /// cloudflared.
    pub(super) fn disconnect_cloudflare(&mut self) {
        let program = self.cloudflared_program();
        let paths = self.paths.clone();
        self.start_disconnect(Box::new(move |tunnel_id: &str| match program {
            Some(program) => cloudflare::delete_tunnel(&paths, &program, tunnel_id),
            None => Err("cloudflared is not installed".to_owned()),
        }));
    }

    /// Stops the named shares and runs Disconnect on a worker thread: stops the runner,
    /// deletes the tunnel, then forgets the account. The account files are deleted only once
    /// the delete has ended, so a Disconnect cut short by Close anyway keeps the account and
    /// the next start shows Cloudflare as connected. The closing of PenDevo waits for it.
    ///
    /// * `delete` - deletes the tunnel by its id (cloudflared, or a stand-in in tests).
    fn start_disconnect(&mut self, delete: DeleteTunnel) {
        if self.cloudflare.task.is_some() || self.refuses_start_while_closing("Disconnect") {
            return;
        }
        let Some(account) = self.cloudflare.account.clone() else {
            return;
        };
        let mut named = Vec::new();
        for project in self.named_share_projects() {
            named.push(project);
        }
        for project in &named {
            self.remove_share_entry(project);
        }
        let runner = self.cloudflare.runner.take();
        self.cloudflare.generation += 1;
        self.cloudflare.restarting = false;
        if !named.is_empty() {
            self.reload_proxy(true);
        }
        self.cloudflare.task = Some(CloudflareTask::Disconnecting);
        self.dirty = true;
        let mut hosts = Vec::new();
        for host in account.hostnames.values() {
            if !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
        let paths = self.paths.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            if let Some(runner) = runner {
                let _ = runner.stop();
            }
            let result = delete(&account.tunnel_id);
            cloudflare::forget_account(&paths);
            let _ = events.send(Event::CloudflareDisconnected { result, hosts });
        });
    }

    /// Returns whether Disconnect is still deleting the tunnel.
    pub(super) fn cloudflare_disconnecting(&self) -> bool {
        self.cloudflare.task == Some(CloudflareTask::Disconnecting)
    }

    /// Applies the end of Disconnect.
    ///
    /// * `result` - why the tunnel could not be deleted, if so.
    /// * `hosts` - the hostnames whose DNS records stay in Cloudflare.
    pub(super) fn on_cloudflare_disconnected(
        &mut self,
        result: Result<(), String>,
        hosts: &[String],
    ) {
        self.cloudflare.task = None;
        self.cloudflare.account = None;
        self.dirty = true;
        let mut message = "Cloudflare is disconnected.".to_owned();
        if let Err(reason) = result {
            message.push_str(&format!(
                " The tunnel could not be deleted ({reason}); delete it in the Cloudflare dashboard under Networks › Tunnels."
            ));
        }
        if !hosts.is_empty() {
            message.push_str(&format!(
                " The DNS records of {} still point at the old tunnel; delete them in the Cloudflare dashboard if you no longer need them.",
                hosts.join(", ")
            ));
        }
        self.notify(NoticeLevel::Info, message);
    }

    /// Saves the domain the user typed for the connected account.
    ///
    /// * `domain` - such as `example.com`.
    pub(super) fn set_cloudflare_domain(&mut self, domain: &str) {
        let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if !crate::services::proxy::is_valid_public_host(&domain) {
            self.notify(
                NoticeLevel::Error,
                format!("\"{domain}\" is not a domain name, such as example.com."),
            );
            return;
        }
        let Some(account) = self.cloudflare.account.as_mut() else {
            return;
        };
        account.domain = Some(domain);
        let saved = cloudflare::save_account(&self.paths, account);
        self.dirty = true;
        if let Err(error) = saved {
            self.notify(NoticeLevel::Error, error);
        }
    }

    /// Remembers the hostname a project is shared at.
    ///
    /// * `project` - the project name.
    /// * `hostname` - the hostname.
    pub(super) fn remember_hostname(&mut self, project: &str, hostname: &str) {
        let Some(account) = self.cloudflare.account.as_mut() else {
            return;
        };
        if account.hostnames.get(project).map(String::as_str) == Some(hostname) {
            return;
        }
        account
            .hostnames
            .insert(project.to_owned(), hostname.to_owned());
        if let Err(error) = cloudflare::save_account(&self.paths, account) {
            self.notify(NoticeLevel::Warning, error);
        }
    }

    /// Checks a hostname for a named share and returns it in lowercase, or why it cannot be used.
    ///
    /// * `project` - the project being shared.
    /// * `hostname` - what the user typed.
    pub(super) fn check_named_hostname(
        &self,
        project: &str,
        hostname: &str,
    ) -> Result<String, String> {
        let Some(account) = &self.cloudflare.account else {
            return Err(
                "Connect Cloudflare in Settings › Web and domains before sharing on your own domain."
                    .to_owned(),
            );
        };
        let host = hostname.trim().trim_end_matches('.').to_ascii_lowercase();
        if !crate::services::proxy::is_valid_public_host(&host) {
            return Err(format!(
                "\"{host}\" is not a hostname, such as {project}.example.com."
            ));
        }
        if let Some(domain) = &account.domain
            && host != *domain
            && !host.ends_with(&format!(".{domain}"))
        {
            return Err(format!(
                "{host} is not on {domain}, the domain picked when Cloudflare was connected."
            ));
        }
        for (other, request) in self.share_requests() {
            if other != project
                && let ShareRequest::Named { hostname } = &request
                && *hostname == host
            {
                return Err(format!("{other} is already shared at {host}."));
            }
        }
        Ok(host)
    }

    /// Starts the named tunnel's runner again with the hostnames of the routed named shares,
    /// or stops it when there are none.
    pub(super) fn restart_named_runner(&mut self) {
        let hosts = self.routed_named_hosts();
        self.cloudflare.generation += 1;
        let generation = self.cloudflare.generation;
        let old = self.cloudflare.runner.take();
        let Some(account) = self.cloudflare.account.clone() else {
            stop_runner_in_background(old);
            return;
        };
        if hosts.is_empty() {
            self.cloudflare.restarting = false;
            stop_runner_in_background(old);
            return;
        }
        let Some(program) = self.cloudflared_program() else {
            events_send_failure(self, generation, "cloudflared is not installed.".to_owned());
            stop_runner_in_background(old);
            return;
        };
        let Some((_, proxy_port)) = self.proxy.running_server() else {
            events_send_failure(self, generation, "The Web proxy is not running.".to_owned());
            stop_runner_in_background(old);
            return;
        };
        let config = cloudflare::ingress_config(
            &account.tunnel_id,
            &cloudflare::credentials_file(&self.paths),
            &hosts,
            proxy_port,
        );
        let config_file = cloudflare::config_file(&self.paths);
        if let Err(error) = std::fs::write(&config_file, config) {
            events_send_failure(
                self,
                generation,
                format!("Cannot write {}: {error}", config_file.display()),
            );
            stop_runner_in_background(old);
            return;
        }
        let spec = cloudflare::runner_spec(&self.paths, &program, &account.tunnel_id);
        let log = spec.log_file.clone();
        let service = Service::new(spec, self.clock());
        self.cloudflare.runner = Some(Arc::clone(&service));
        self.cloudflare.restarting = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            if let Some(old) = old {
                let _ = old.stop();
            }
            let from = tunnel::log_length(&log);
            let result = match service.start() {
                Ok(_) => cloudflare::wait_for_connection(
                    &service,
                    &log,
                    from,
                    cloudflare::CONNECT_TIMEOUT,
                ),
                Err(error) => Err(error.to_string()),
            };
            let _ = events.send(Event::NamedRunnerDone { generation, result });
        });
    }

    /// Applies the end of a runner start: the routed named shares go live, or are dropped.
    ///
    /// * `generation` - which start it was.
    /// * `result` - why it failed, if so.
    pub(super) fn on_named_runner_done(&mut self, generation: u64, result: Result<(), String>) {
        if generation != self.cloudflare.generation {
            return;
        }
        self.cloudflare.restarting = false;
        match result {
            Ok(()) => self.named_shares_live(),
            Err(reason) => {
                let runner = self.cloudflare.runner.take();
                stop_runner_in_background(runner);
                self.drop_named_shares(&format!("The Cloudflare tunnel did not start. {reason}"));
            }
        }
    }

    /// Drops the named shares when the runner ended by itself.
    pub(super) fn check_named_runner(&mut self) {
        if self.cloudflare.restarting {
            return;
        }
        let Some(runner) = &self.cloudflare.runner else {
            return;
        };
        let kind = runner.status().state.kind();
        if kind == StateKind::Stopped || kind == StateKind::Crashed {
            self.cloudflare.runner = None;
            self.drop_named_shares("The Cloudflare tunnel ended. Share the projects again.");
        }
    }

    /// Stops the runner on this thread, for PenDevo's exit.
    pub(super) fn stop_named_runner_now(&mut self) {
        self.cloudflare.generation += 1;
        if let Some(runner) = self.cloudflare.runner.take() {
            let _ = runner.stop();
        }
    }
}

/// Reports a runner start that failed before its thread started.
///
/// * `core` - the engine.
/// * `generation` - the start.
/// * `reason` - why.
fn events_send_failure(core: &mut Core, generation: u64, reason: String) -> bool {
    core.events
        .send(Event::NamedRunnerDone {
            generation,
            result: Err(reason),
        })
        .is_ok()
}

/// Stops an old runner on a worker thread.
///
/// * `runner` - the runner, if any.
fn stop_runner_in_background(runner: Option<Arc<Service>>) {
    if let Some(runner) = runner {
        std::thread::spawn(move || {
            let _ = runner.stop();
        });
    }
}

/// Deletes PenDevo's tunnel by its id, for Disconnect: cloudflared, or a stand-in in tests.
type DeleteTunnel = Box<dyn FnOnce(&str) -> Result<(), String> + Send>;

/// The task step while Connect waits for the login.
const LOGIN_STEP: &str = "Waiting for the login";

/// How often a stage that cannot see Cancel itself is checked for it.
const CANCEL_CHECK: Duration = Duration::from_millis(100);

/// How Connect ended.
#[derive(Debug)]
pub(super) enum ConnectEnd {
    /// The account is saved.
    Connected(Account),
    /// Cancel stopped it and what it made was removed; `left` says what could not be.
    Cancelled {
        left: Option<String>,
    },
    Failed(String),
}

/// Why a stage of Connect stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Stop {
    Cancelled,
    Failed(String),
}

/// What each stage of Connect runs. The engine uses cloudflared; tests use a stand-in.
pub(super) trait ConnectSteps: Send {
    /// Makes the folders and removes a certificate and credentials left by an earlier
    /// connect (they would make the login or the create refuse to start).
    fn prepare(&self) -> Result<(), String>;

    /// Runs the login until the certificate is saved, and stops cloudflared before it
    /// returns, also on Cancel.
    ///
    /// * `cancel` - set when the user cancels.
    /// * `login_url` - called once with the page the user must open.
    fn login(&self, cancel: &AtomicBool, login_url: &dyn Fn(String)) -> Result<(), Stop>;

    /// Creates PenDevo's tunnel, or fetches the one an earlier connect made; Cancel stops
    /// cloudflared.
    ///
    /// * `name` - the tunnel name.
    /// * `cancel` - set when the user cancels.
    fn tunnel(&self, name: &str, cancel: &AtomicBool) -> Result<MadeTunnel, TunnelError>;

    /// Returns the lookup of the domain picked at login, to run on a thread of its own; it
    /// answers `None` when Cloudflare does not say.
    fn domain_lookup(&self) -> Box<dyn FnOnce() -> Option<String> + Send>;

    /// Deletes a tunnel this Connect created.
    ///
    /// * `id` - the tunnel.
    fn delete_tunnel(&self, id: &str) -> Result<(), String>;

    /// Saves the account file.
    ///
    /// * `account` - what to save.
    fn save(&self, account: &Account) -> Result<(), String>;

    /// Deletes the certificate, the credentials, the config and the account file.
    fn forget(&self);
}

/// The stages of Connect run with cloudflared.
struct CloudflaredSteps {
    paths: Paths,
    program: PathBuf,
    clock: Arc<dyn crate::power::Clock>,
}

impl ConnectSteps for CloudflaredSteps {
    fn prepare(&self) -> Result<(), String> {
        let cert = cloudflare::cert_file(&self.paths);
        let _ = std::fs::remove_file(&cert);
        let _ = std::fs::remove_file(cloudflare::credentials_file(&self.paths));
        let mut folders: Vec<PathBuf> = vec![self.paths.share_logs(), self.paths.cloudflared()];
        if let Some(folder) = cert.parent() {
            folders.push(folder.to_path_buf());
        }
        for folder in folders {
            if let Err(error) = std::fs::create_dir_all(&folder) {
                return Err(format!("Cannot create {}: {error}", folder.display()));
            }
        }
        Ok(())
    }

    fn login(&self, cancel: &AtomicBool, login_url: &dyn Fn(String)) -> Result<(), Stop> {
        login(
            &self.paths,
            &self.program,
            Arc::clone(&self.clock),
            cancel,
            login_url,
        )
    }

    fn tunnel(&self, name: &str, cancel: &AtomicBool) -> Result<MadeTunnel, TunnelError> {
        cloudflare::ensure_tunnel(&self.paths, &self.program, name, cancel)
    }

    fn domain_lookup(&self) -> Box<dyn FnOnce() -> Option<String> + Send> {
        let cert = cloudflare::cert_file(&self.paths);
        Box::new(move || {
            let text = std::fs::read_to_string(&cert).ok()?;
            let token = cloudflare::read_cert_token(&text)?;
            cloudflare::zone_name(&token).ok()
        })
    }

    fn delete_tunnel(&self, id: &str) -> Result<(), String> {
        cloudflare::delete_tunnel(&self.paths, &self.program, id)
    }

    fn save(&self, account: &Account) -> Result<(), String> {
        cloudflare::save_account(&self.paths, account)
    }

    fn forget(&self) {
        cloudflare::forget_account(&self.paths);
    }
}

/// Runs `cloudflared tunnel login` until the certificate is saved, Cancel is clicked, the
/// login ends or [`cloudflare::LOGIN_TIMEOUT`] passes. cloudflared is stopped in every case.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
/// * `clock` - for the login service.
/// * `cancel` - set when the user cancels.
/// * `login_url` - called once with the login page.
fn login(
    paths: &Paths,
    program: &Path,
    clock: Arc<dyn crate::power::Clock>,
    cancel: &AtomicBool,
    login_url: &dyn Fn(String),
) -> Result<(), Stop> {
    let cert = cloudflare::cert_file(paths);
    let spec = cloudflare::login_spec(paths, program);
    let log = spec.log_file.clone();
    let from = tunnel::log_length(&log);
    let service = Service::new(spec, clock);
    if let Err(error) = service.start() {
        return Err(Stop::Failed(error.to_string()));
    }
    let started = Instant::now();
    let mut sent_url = false;
    let outcome = loop {
        if cancel.load(Ordering::SeqCst) {
            break Err(Stop::Cancelled);
        }
        if cert.is_file() {
            // cloudflared writes the file and then exits; give it a moment before it is
            // stopped.
            std::thread::sleep(Duration::from_millis(500));
            break Ok(());
        }
        let text = tunnel::read_from(&log, from);
        if !sent_url && let Some(url) = cloudflare::find_login_url(&text) {
            sent_url = true;
            login_url(url);
        }
        let kind = service.status().state.kind();
        if (kind == StateKind::Stopped || kind == StateKind::Crashed) && !cert.is_file() {
            break Err(Stop::Failed(format!(
                "The login ended without a certificate. See {}.",
                log.display()
            )));
        }
        if started.elapsed() >= cloudflare::LOGIN_TIMEOUT {
            break Err(Stop::Failed(
                "The login took too long. Connect again and pick a domain in the browser."
                    .to_owned(),
            ));
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    let _ = service.stop();
    outcome
}

/// Runs a piece of work that cannot see Cancel on a thread of its own and waits for it, or
/// for Cancel, whichever comes first. On Cancel the work is left to end by itself and its
/// answer is dropped.
///
/// * `work` - what to run.
/// * `cancel` - set when the user cancels.
///
/// Returns the work's answer (`None` when its thread ended without one), or `Err` on Cancel.
fn wait_unless_cancelled<T: Send + 'static>(
    work: Box<dyn FnOnce() -> T + Send>,
    cancel: &AtomicBool,
) -> Result<Option<T>, Stop> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Stop::Cancelled);
        }
        match receiver.recv_timeout(CANCEL_CHECK) {
            Ok(answer) => return Ok(Some(answer)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(None),
        }
    }
}

/// Undoes a cancelled Connect: deletes the tunnel it created and the files it wrote, so
/// nothing of it is left and the next Connect starts clean.
///
/// * `steps` - the stages.
/// * `created` - the tunnel this Connect created, if any.
/// * `progress` - shows the step in the task.
fn undo_connect(
    steps: &dyn ConnectSteps,
    created: Option<&str>,
    progress: &dyn Fn(&str),
) -> ConnectEnd {
    let mut left = None;
    if let Some(id) = created {
        progress("Deleting the tunnel");
        if let Err(reason) = steps.delete_tunnel(id) {
            left = Some(format!(
                "Connect Cloudflare was cancelled, but the tunnel it created could not be deleted ({reason}); delete it in the Cloudflare dashboard under Networks › Tunnels."
            ));
        }
    }
    steps.forget();
    tracing::info!("Connect Cloudflare: cancelled; removed what it made");
    ConnectEnd::Cancelled { left }
}

/// Runs the login and creates PenDevo's tunnel, on a worker thread. Cancel is checked at
/// every stage; a Connect cancelled after the login deletes the tunnel it created and the
/// files it wrote.
///
/// * `steps` - what each stage runs.
/// * `cancel` - set when the user cancels.
/// * `progress` - shows the current step in the task.
/// * `login_url` - called once with the login page.
///
/// Returns how Connect ended.
fn connect(
    steps: &dyn ConnectSteps,
    cancel: &AtomicBool,
    progress: &dyn Fn(&str),
    login_url: &dyn Fn(String),
) -> ConnectEnd {
    if let Err(reason) = steps.prepare() {
        return ConnectEnd::Failed(reason);
    }
    match steps.login(cancel, login_url) {
        Ok(()) => {}
        Err(Stop::Cancelled) => return undo_connect(steps, None, progress),
        Err(Stop::Failed(reason)) => {
            steps.forget();
            return ConnectEnd::Failed(reason);
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return undo_connect(steps, None, progress);
    }
    progress("Creating the tunnel");
    let name = cloudflare::tunnel_name(&cloudflare::computer_name());
    let made = match steps.tunnel(&name, cancel) {
        Ok(made) => made,
        Err(TunnelError::Cancelled { created }) => {
            return undo_connect(steps, created.as_deref(), progress);
        }
        Err(TunnelError::Failed(reason)) => {
            steps.forget();
            return ConnectEnd::Failed(reason);
        }
    };
    let created = if made.created {
        Some(made.id.as_str())
    } else {
        None
    };
    if cancel.load(Ordering::SeqCst) {
        return undo_connect(steps, created, progress);
    }
    progress("Reading the domain");
    let domain = match wait_unless_cancelled(steps.domain_lookup(), cancel) {
        Ok(domain) => domain.flatten(),
        Err(_) => return undo_connect(steps, created, progress),
    };
    if cancel.load(Ordering::SeqCst) {
        return undo_connect(steps, created, progress);
    }
    let account = Account {
        tunnel_name: name,
        tunnel_id: made.id.clone(),
        domain,
        hostnames: std::collections::BTreeMap::new(),
    };
    if let Err(reason) = steps.save(&account) {
        return ConnectEnd::Failed(reason);
    }
    ConnectEnd::Connected(account)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A stand-in for cloudflared that records what Connect asked of it.
    struct FakeSteps {
        /// Each call, in order: "login", "tunnel", "domain", "delete <id>", "save", "forget".
        calls: Arc<Mutex<Vec<String>>>,
        /// The Cancel flag of the Connect, so a stage can click Cancel while it runs.
        cancel: Arc<AtomicBool>,
        /// Click Cancel while the login runs, and wait for it like the real login.
        cancel_in_login: bool,
        /// What the tunnel stage answers; it clicks Cancel first when `cancel_in_tunnel`.
        tunnel: Result<MadeTunnel, TunnelError>,
        cancel_in_tunnel: bool,
        /// How long the domain lookup takes.
        domain_takes: Duration,
        /// What deleting a tunnel answers.
        delete: Result<(), String>,
    }

    impl FakeSteps {
        fn new(calls: &Arc<Mutex<Vec<String>>>, cancel: &Arc<AtomicBool>) -> FakeSteps {
            FakeSteps {
                calls: Arc::clone(calls),
                cancel: Arc::clone(cancel),
                cancel_in_login: false,
                tunnel: Ok(MadeTunnel {
                    id: "t1".to_owned(),
                    created: true,
                }),
                cancel_in_tunnel: false,
                domain_takes: Duration::ZERO,
                delete: Ok(()),
            }
        }

        fn record(&self, call: &str) {
            self.calls.lock().unwrap().push(call.to_owned());
        }
    }

    impl ConnectSteps for FakeSteps {
        fn prepare(&self) -> Result<(), String> {
            Ok(())
        }

        fn login(&self, cancel: &AtomicBool, _login_url: &dyn Fn(String)) -> Result<(), Stop> {
            self.record("login");
            if !self.cancel_in_login {
                return Ok(());
            }
            self.cancel.store(true, Ordering::SeqCst);
            while !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(Stop::Cancelled)
        }

        fn tunnel(&self, _name: &str, _cancel: &AtomicBool) -> Result<MadeTunnel, TunnelError> {
            self.record("tunnel");
            if self.cancel_in_tunnel {
                self.cancel.store(true, Ordering::SeqCst);
            }
            self.tunnel.clone()
        }

        fn domain_lookup(&self) -> Box<dyn FnOnce() -> Option<String> + Send> {
            self.record("domain");
            let takes = self.domain_takes;
            Box::new(move || {
                std::thread::sleep(takes);
                Some("example.com".to_owned())
            })
        }

        fn delete_tunnel(&self, id: &str) -> Result<(), String> {
            self.record(&format!("delete {id}"));
            self.delete.clone()
        }

        fn save(&self, _account: &Account) -> Result<(), String> {
            self.record("save");
            Ok(())
        }

        fn forget(&self) {
            self.record("forget");
        }
    }

    /// Runs Connect with a stand-in and returns how it ended and the calls it made.
    fn run(steps: FakeSteps) -> (ConnectEnd, Vec<String>) {
        let calls = Arc::clone(&steps.calls);
        let cancel = Arc::clone(&steps.cancel);
        let end = connect(&steps, &cancel, &|_| {}, &|_| {});
        let calls = calls.lock().unwrap().clone();
        (end, calls)
    }

    #[test]
    fn connect_without_cancel_saves_the_account() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (end, calls) = run(FakeSteps::new(&calls, &cancel));
        match end {
            ConnectEnd::Connected(account) => {
                assert_eq!(account.tunnel_id, "t1");
                assert_eq!(account.domain.as_deref(), Some("example.com"));
            }
            other => panic!("not connected: {other:?}"),
        }
        assert_eq!(calls, ["login", "tunnel", "domain", "save"]);
    }

    /// Cancel after the login, while the tunnel is created: the tunnel this Connect created
    /// is deleted and the files go, so nothing half made is left or saved.
    #[test]
    fn cancel_after_the_tunnel_was_created_deletes_it_and_saves_nothing() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut steps = FakeSteps::new(&calls, &cancel);
        steps.cancel_in_tunnel = true;
        let (end, calls) = run(steps);
        assert!(
            matches!(end, ConnectEnd::Cancelled { left: None }),
            "{end:?}"
        );
        assert_eq!(calls, ["login", "tunnel", "delete t1", "forget"]);
    }

    /// Cancel stopped cloudflared in the middle of the create, after it wrote the
    /// credentials: that tunnel is deleted too.
    #[test]
    fn cancel_during_the_create_deletes_the_tunnel_it_wrote() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut steps = FakeSteps::new(&calls, &cancel);
        steps.cancel_in_tunnel = true;
        steps.tunnel = Err(TunnelError::Cancelled {
            created: Some("t2".to_owned()),
        });
        let (end, calls) = run(steps);
        assert!(
            matches!(end, ConnectEnd::Cancelled { left: None }),
            "{end:?}"
        );
        assert_eq!(calls, ["login", "tunnel", "delete t2", "forget"]);
    }

    /// A tunnel left by an earlier connect is reused, so a Cancel does not delete it.
    #[test]
    fn cancel_keeps_a_tunnel_this_connect_did_not_create() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut steps = FakeSteps::new(&calls, &cancel);
        steps.cancel_in_tunnel = true;
        steps.tunnel = Ok(MadeTunnel {
            id: "old".to_owned(),
            created: false,
        });
        let (end, calls) = run(steps);
        assert!(
            matches!(end, ConnectEnd::Cancelled { left: None }),
            "{end:?}"
        );
        assert_eq!(calls, ["login", "tunnel", "forget"]);
    }

    /// Cancel while Cloudflare is asked for the domain ends Connect at once, not after the
    /// 20 s request, and deletes the tunnel.
    #[test]
    fn cancel_while_reading_the_domain_ends_at_once() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut steps = FakeSteps::new(&calls, &cancel);
        steps.domain_takes = Duration::from_secs(30);
        let clicker = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            clicker.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let (end, calls) = run(steps);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "Connect waited for the domain"
        );
        assert!(
            matches!(end, ConnectEnd::Cancelled { left: None }),
            "{end:?}"
        );
        assert_eq!(calls, ["login", "tunnel", "domain", "delete t1", "forget"]);
    }

    /// A tunnel that cannot be deleted after a Cancel is named in a warning, with where to
    /// delete it.
    #[test]
    fn a_tunnel_that_cannot_be_deleted_after_cancel_is_reported() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut steps = FakeSteps::new(&calls, &cancel);
        steps.cancel_in_tunnel = true;
        steps.delete = Err("network down".to_owned());
        let (end, _) = run(steps);
        match end {
            ConnectEnd::Cancelled { left: Some(left) } => {
                assert!(left.contains("network down"), "{left}");
                assert!(left.contains("Networks › Tunnels"), "{left}");
            }
            other => panic!("no warning: {other:?}"),
        }
    }

    /// Connect is a task: Cancel reaches it, it ends as Cancelled without an error toast, and
    /// the closing of PenDevo cancels it and waits for it like any other task.
    #[test]
    fn a_cancelled_connect_ends_quietly_and_the_closing_waits_for_it() {
        let root = std::env::temp_dir().join(format!("pendevo-cf-connect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut steps = FakeSteps::new(&calls, &Arc::new(AtomicBool::new(false)));
        steps.cancel_in_login = true;
        core.start_connect(Box::new(steps));
        let id = core
            .tasks
            .iter()
            .find(|entry| entry.task.kind == TaskKind::ConnectCloudflare)
            .map(|entry| entry.task.id)
            .expect("Connect is not a task");
        assert_eq!(core.cloudflare.task, Some(CloudflareTask::Connecting));
        let notices = core.notices.len();

        core.stop_all_for_exit();
        assert!(core.is_cancel_asked(id));
        assert!(core.closing_waits_for_tasks);
        let started = Instant::now();
        let mut ended = false;
        while started.elapsed() < Duration::from_secs(5) && !ended {
            if let Ok(event) = core.events_in.recv_timeout(Duration::from_millis(100)) {
                ended = matches!(event, Event::CloudflareConnected { .. });
                core.on_event(event);
            }
        }
        assert!(ended, "Connect never ended");
        let task = core.tasks.iter().find(|entry| entry.task.id == id).unwrap();
        assert_eq!(task.task.state, TaskState::Cancelled);
        assert_eq!(core.cloudflare.task, None);
        assert!(core.cloudflare.account.is_none());
        let errors = core.notices[notices..]
            .iter()
            .filter(|notice| notice.level == NoticeLevel::Error)
            .count();
        assert_eq!(errors, 0, "a cancelled Connect showed an error");
        assert_eq!(*calls.lock().unwrap(), ["login", "forget"]);
        core.continue_closing();
        assert!(!core.closing_waits_for_tasks);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Loads an engine in a new folder with a saved Cloudflare account.
    ///
    /// * `name` - the folder's name under the temp folder.
    ///
    /// Returns the folder and the engine.
    fn connected_core(name: &str) -> (PathBuf, Core) {
        let root = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let account = Account {
            tunnel_name: "pendevo-test".to_owned(),
            tunnel_id: "t1".to_owned(),
            domain: Some("example.com".to_owned()),
            hostnames: std::collections::BTreeMap::new(),
        };
        for file in [
            cloudflare::cert_file(&paths),
            cloudflare::credentials_file(&paths),
        ] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "test").unwrap();
        }
        cloudflare::save_account(&paths, &account).unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (core, _) = Core::load(paths, slot, Arc::new(|| {}));
        assert!(
            core.cloudflare.account.is_some(),
            "the account was not loaded"
        );
        (root, core)
    }

    /// Returns a stand-in delete that waits until `release` is sent, and names the tunnel it
    /// deleted on `deleted`.
    fn held_delete(release: mpsc::Receiver<()>, deleted: mpsc::Sender<String>) -> DeleteTunnel {
        Box::new(move |id: &str| {
            let _ = release.recv();
            let _ = deleted.send(id.to_owned());
            Ok(())
        })
    }

    /// The closing of PenDevo waits for a Disconnect that is still deleting the tunnel, and
    /// stops the services once it has ended; the account files go only after the delete.
    #[test]
    fn the_closing_waits_for_disconnect() {
        let (root, mut core) = connected_core("pendevo-cf-disconnect-close");
        let (release, held) = mpsc::channel();
        let (deleted, deleted_in) = mpsc::channel();
        core.start_disconnect(held_delete(held, deleted));
        assert_eq!(core.cloudflare.task, Some(CloudflareTask::Disconnecting));

        core.stop_all_for_exit();
        assert!(core.closing_waits_for_tasks, "the closing did not wait");
        core.continue_closing();
        assert!(core.closing_waits_for_tasks);
        assert!(cloudflare::account_file(&core.paths).is_file());

        release.send(()).unwrap();
        assert_eq!(
            deleted_in.recv_timeout(Duration::from_secs(5)).unwrap(),
            "t1"
        );
        let started = Instant::now();
        let mut ended = false;
        while started.elapsed() < Duration::from_secs(5) && !ended {
            if let Ok(event) = core.events_in.recv_timeout(Duration::from_millis(100)) {
                ended = matches!(event, Event::CloudflareDisconnected { .. });
                core.on_event(event);
            }
        }
        assert!(ended, "Disconnect never ended");
        assert_eq!(core.cloudflare.task, None);
        assert!(!cloudflare::account_file(&core.paths).is_file());
        core.continue_closing();
        assert!(!core.closing_waits_for_tasks, "the services stop now");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Close anyway ends PenDevo while Disconnect still deletes the tunnel: the account file
    /// is still there, so the next start shows Cloudflare as connected and Disconnect can be
    /// pressed again. Nothing new starts while closing: neither Connect nor another Disconnect.
    #[test]
    fn close_anyway_during_disconnect_keeps_the_account() {
        let (root, mut core) = connected_core("pendevo-cf-disconnect-anyway");
        let (release, held) = mpsc::channel();
        let (deleted, deleted_in) = mpsc::channel();
        core.start_disconnect(held_delete(held, deleted));
        core.stop_all_for_exit();
        assert!(core.closing_waits_for_tasks);

        // While closing, Connect and Disconnect start nothing.
        core.cloudflare.task = None;
        core.cloudflare.account = None;
        core.connect_cloudflare();
        assert_eq!(core.cloudflare.task, None, "Connect started while closing");
        assert!(core.tasks.is_empty(), "Connect started while closing");
        core.cloudflare.account = cloudflare::load_account(&core.paths);
        core.disconnect_cloudflare();
        assert_eq!(
            core.cloudflare.task, None,
            "Disconnect started while closing"
        );

        // Close anyway: PenDevo ends while the delete still runs; it never reaches the
        // account files.
        assert!(cloudflare::account_file(&core.paths).is_file());
        let paths = core.paths.clone();
        drop(core);
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (next, _) = Core::load(paths, slot, Arc::new(|| {}));
        assert!(
            next.cloudflare_view().connected,
            "the next start is not connected"
        );
        drop(next);

        // Let the held delete end so its thread does not outlive the test folder.
        drop(release);
        let _ = deleted_in.recv_timeout(Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(100));
        let _ = std::fs::remove_dir_all(&root);
    }
}
