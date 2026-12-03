//! The Cloudflare account and the named tunnel in the engine (milestone 14).
//!
//! Connect runs the login on a worker thread and opens the login page in the browser; once the
//! certificate arrives, PenDevo's tunnel is created and the account file saved. One runner
//! serves every named share; it is started again with a new ingress config whenever a named
//! share starts or stops.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{Core, Event};
use crate::api::{CloudflareTask, CloudflareView, NoticeLevel, OpenTarget, ShareRequest};
use crate::paths::Paths;
use crate::process::state::StateKind;
use crate::process::supervisor::Service;
use crate::runtime::cloudflare::{self, Account};
use crate::runtime::tunnel;

/// The Cloudflare account and the named tunnel's runner.
pub(super) struct CloudflareState {
    /// The connected account; `None` when Cloudflare is not connected.
    pub account: Option<Account>,
    task: Option<CloudflareTask>,
    login_url: Option<String>,
    /// Set to stop waiting for the login.
    cancel: Arc<AtomicBool>,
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
            cancel: Arc::new(AtomicBool::new(false)),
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

    /// Starts Connect Cloudflare: the login, then PenDevo's tunnel.
    pub(super) fn connect_cloudflare(&mut self) {
        if self.cloudflare.task.is_some() || self.cloudflare.account.is_some() {
            return;
        }
        let Some(program) = self.cloudflared_program() else {
            self.notify(
                NoticeLevel::Error,
                "Install cloudflared in Components before connecting Cloudflare.".to_owned(),
            );
            return;
        };
        self.cloudflare.task = Some(CloudflareTask::Connecting);
        self.cloudflare.login_url = None;
        self.cloudflare.cancel = Arc::new(AtomicBool::new(false));
        self.dirty = true;
        let paths = self.paths.clone();
        let clock = self.clock();
        let cancel = Arc::clone(&self.cloudflare.cancel);
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = connect(&paths, &program, clock, &cancel, &events);
            let _ = events.send(Event::CloudflareConnected { result });
        });
    }

    /// Stops waiting for the Cloudflare login.
    pub(super) fn cancel_cloudflare_connect(&mut self) {
        if self.cloudflare.task == Some(CloudflareTask::Connecting) {
            self.cloudflare.cancel.store(true, Ordering::SeqCst);
        }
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

    /// Applies the end of Connect.
    ///
    /// * `result` - the saved account, or why there is none.
    pub(super) fn on_cloudflare_connected(&mut self, result: Result<Account, String>) {
        self.cloudflare.task = None;
        self.cloudflare.login_url = None;
        self.dirty = true;
        match result {
            Ok(account) => {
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
            Err(reason) => {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cloudflare is not connected. {reason}"),
                );
            }
        }
    }

    /// Starts Disconnect: stops the named shares and deletes PenDevo's tunnel.
    pub(super) fn disconnect_cloudflare(&mut self) {
        if self.cloudflare.task.is_some() {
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
        let program = self.cloudflared_program();
        let paths = self.paths.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            if let Some(runner) = runner {
                let _ = runner.stop();
            }
            let result = match program {
                Some(program) => cloudflare::delete_tunnel(&paths, &program, &account.tunnel_id),
                None => Err("cloudflared is not installed".to_owned()),
            };
            cloudflare::forget_account(&paths);
            let _ = events.send(Event::CloudflareDisconnected { result, hosts });
        });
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

/// Runs the login and creates PenDevo's tunnel, on a worker thread.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
/// * `clock` - for the login service.
/// * `cancel` - set when the user cancels.
/// * `events` - to send the login page.
///
/// Returns the saved account, or why there is none.
fn connect(
    paths: &Paths,
    program: &std::path::Path,
    clock: Arc<dyn crate::power::Clock>,
    cancel: &AtomicBool,
    events: &std::sync::mpsc::Sender<Event>,
) -> Result<Account, String> {
    let cert = cloudflare::cert_file(paths);
    // A certificate left by an earlier connect would make the login refuse to start.
    let _ = std::fs::remove_file(&cert);
    let mut folders: Vec<PathBuf> = vec![paths.share_logs()];
    if let Some(folder) = cert.parent() {
        folders.push(folder.to_path_buf());
    }
    for folder in folders {
        if let Err(error) = std::fs::create_dir_all(&folder) {
            return Err(format!("Cannot create {}: {error}", folder.display()));
        }
    }
    let spec = cloudflare::login_spec(paths, program);
    let log = spec.log_file.clone();
    let from = tunnel::log_length(&log);
    let login = Service::new(spec, clock);
    if let Err(error) = login.start() {
        return Err(error.to_string());
    }
    let started = Instant::now();
    let mut sent_url = false;
    let outcome = loop {
        if cert.is_file() {
            break Ok(());
        }
        let text = tunnel::read_from(&log, from);
        if !sent_url && let Some(url) = cloudflare::find_login_url(&text) {
            sent_url = true;
            let _ = events.send(Event::CloudflareLoginUrl { url });
        }
        if cancel.load(Ordering::SeqCst) {
            break Err("Cancelled.".to_owned());
        }
        let kind = login.status().state.kind();
        if (kind == StateKind::Stopped || kind == StateKind::Crashed) && !cert.is_file() {
            break Err(format!(
                "The login ended without a certificate. See {}.",
                log.display()
            ));
        }
        if started.elapsed() >= cloudflare::LOGIN_TIMEOUT {
            break Err(
                "The login took too long. Connect again and pick a domain in the browser."
                    .to_owned(),
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    // cloudflared writes the file and then exits; give it a moment before it is stopped.
    std::thread::sleep(Duration::from_millis(500));
    let _ = login.stop();
    outcome?;
    let name = cloudflare::tunnel_name(&cloudflare::computer_name());
    let tunnel_id = match cloudflare::ensure_tunnel(paths, program, &name) {
        Ok(id) => id,
        Err(reason) => {
            let _ = std::fs::remove_file(&cert);
            return Err(reason);
        }
    };
    let mut domain = None;
    if let Ok(text) = std::fs::read_to_string(&cert)
        && let Some(token) = cloudflare::read_cert_token(&text)
        && let Ok(name) = cloudflare::zone_name(&token)
    {
        domain = Some(name);
    }
    let account = Account {
        tunnel_name: name,
        tunnel_id,
        domain,
        hostnames: std::collections::BTreeMap::new(),
    };
    cloudflare::save_account(paths, &account)?;
    Ok(account)
}
