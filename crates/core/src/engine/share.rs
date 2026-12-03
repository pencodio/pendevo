//! Sharing projects on the internet through Cloudflare tunnels (milestone 14).
//!
//! A quick share has its own `cloudflared` process, which prints a random public address. A
//! named share gets a DNS record on the connected Cloudflare account and an ingress rule in the
//! one named tunnel (see `engine::cloudflare`). Once the address answers, the Web proxy gets a
//! route for it (`<project>.share.conf`). A share ends with Stop sharing, when the project
//! stops, and when PenDevo closes.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{Core, Event};
use crate::api::{NoticeLevel, ShareRequest, ShareState, ShareView};
use crate::catalog::ComponentKind;
use crate::process::state::StateKind;
use crate::process::supervisor::Service;
use crate::project::ProjectId;
use crate::runtime::tunnel;
use crate::services::proxy::ShareRoute;

/// One shared project.
pub(super) struct ShareEntry {
    project: ProjectId,
    request: ShareRequest,
    /// The quick tunnel's own process; `None` for a named share, which uses the shared runner.
    service: Option<Arc<Service>>,
    /// The public address once visitors can reach it.
    address: Option<String>,
    /// A named share's DNS record is in place.
    routed: bool,
    log: PathBuf,
    /// Tells this share apart from an earlier share of the same project, whose late answer
    /// must not touch it.
    attempt: u64,
    /// Set when the share stops, to stop a DNS route that still runs.
    cancel: Arc<AtomicBool>,
}

impl ShareEntry {
    /// Stops what the share runs: the quick tunnel's process, and a DNS route in progress.
    fn stop_in_background(self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(service) = self.service {
            stop_in_background(service);
        }
    }
}

impl Core {
    /// Starts sharing a running project.
    ///
    /// * `project` - the project.
    /// * `request` - a quick tunnel, or a named tunnel at a hostname.
    pub(super) fn start_share(&mut self, project: &ProjectId, request: ShareRequest) {
        if self.refuses_start_while_closing("A share") {
            return;
        }
        if self.share_index(project).is_some() {
            return;
        }
        let Some(index) = self.project_index(project) else {
            return;
        };
        if self.projects[index].runner_if_up().is_none() {
            self.notify(
                NoticeLevel::Error,
                format!("Start {project} before sharing it."),
            );
            return;
        }
        let Some((_, proxy_port)) = self.proxy.running_server() else {
            self.notify(
                NoticeLevel::Error,
                "Start the Web proxy before sharing: the tunnel goes through it.".to_owned(),
            );
            return;
        };
        let Some(program) = self.cloudflared_program() else {
            self.notify(
                NoticeLevel::Error,
                "Install cloudflared in Components before sharing.".to_owned(),
            );
            return;
        };
        if let ShareRequest::Named { hostname } = &request {
            self.start_named_share(project, hostname, program);
            return;
        }
        let spec = tunnel::quick_tunnel_spec(&self.paths, &program, project.as_str(), proxy_port);
        for folder in [spec.working_dir.clone(), self.paths.share_logs()] {
            if let Err(error) = std::fs::create_dir_all(&folder) {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot create {}: {error}", folder.display()),
                );
                return;
            }
        }
        let log = spec.log_file.clone();
        let from = tunnel::log_length(&log);
        let service = Service::new(
            spec,
            Arc::clone(&self.clock) as Arc<dyn crate::power::Clock>,
        );
        let attempt = self.next_share_attempt();
        self.shares.push(ShareEntry {
            project: project.clone(),
            request,
            service: Some(Arc::clone(&service)),
            address: None,
            routed: false,
            log: log.clone(),
            attempt,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        let events = self.events.clone();
        let id = project.clone();
        std::thread::spawn(move || {
            let result = match service.start() {
                Ok(_) => tunnel::wait_for_quick_address(
                    &service,
                    &log,
                    from,
                    tunnel::QUICK_ADDRESS_TIMEOUT,
                ),
                Err(error) => Err(error.to_string()),
            };
            let _ = events.send(Event::ShareAddress {
                project: id,
                attempt,
                result,
            });
        });
    }

    /// Starts a named share: the DNS record first, then the runner with the new hostname.
    ///
    /// * `project` - the project.
    /// * `hostname` - the hostname the user typed.
    /// * `program` - `cloudflared.exe`.
    fn start_named_share(&mut self, project: &ProjectId, hostname: &str, program: PathBuf) {
        let host = match self.check_named_hostname(project.as_str(), hostname) {
            Ok(host) => host,
            Err(reason) => {
                self.notify(NoticeLevel::Error, reason);
                return;
            }
        };
        let Some(account) = self.cloudflare.account.clone() else {
            return;
        };
        if let Err(error) = std::fs::create_dir_all(self.paths.share_logs()) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "Cannot create {}: {error}",
                    self.paths.share_logs().display()
                ),
            );
            return;
        }
        let attempt = self.next_share_attempt();
        let cancel = Arc::new(AtomicBool::new(false));
        self.shares.push(ShareEntry {
            project: project.clone(),
            request: ShareRequest::Named {
                hostname: host.clone(),
            },
            service: None,
            address: None,
            routed: false,
            log: crate::runtime::cloudflare::runner_log(&self.paths),
            attempt,
            cancel: Arc::clone(&cancel),
        });
        self.remember_hostname(project.as_str(), &host);
        self.dirty = true;
        let paths = self.paths.clone();
        let events = self.events.clone();
        let id = project.clone();
        std::thread::spawn(move || {
            let result = crate::runtime::cloudflare::route_dns(
                &paths,
                &program,
                &account.tunnel_id,
                &host,
                &cancel,
            );
            let _ = events.send(Event::NamedRouted {
                project: id,
                attempt,
                result,
            });
        });
    }

    /// Applies the end of a DNS route: the runner starts again with the hostname, or the share
    /// is dropped.
    ///
    /// * `project` - the project.
    /// * `attempt` - which share of the project it was.
    /// * `result` - why the record could not be added, if so.
    pub(super) fn on_named_routed(
        &mut self,
        project: &ProjectId,
        attempt: u64,
        result: Result<(), String>,
    ) {
        let Some(index) = self.share_attempt_index(project, attempt) else {
            return;
        };
        match result {
            Ok(()) => {
                self.shares[index].routed = true;
                self.restart_named_runner();
            }
            Err(reason) => {
                self.shares.remove(index);
                self.notify(
                    NoticeLevel::Error,
                    format!("Sharing {project} did not start. {reason}"),
                );
            }
        }
    }

    /// Marks the routed named shares live once the runner serves them.
    pub(super) fn named_shares_live(&mut self) {
        let mut live = Vec::new();
        for entry in &mut self.shares {
            if entry.service.is_some() || !entry.routed || entry.address.is_some() {
                continue;
            }
            if let ShareRequest::Named { hostname } = &entry.request {
                let address = format!("https://{hostname}");
                entry.address = Some(address.clone());
                live.push((entry.project.clone(), address));
            }
        }
        if live.is_empty() {
            return;
        }
        self.reload_proxy(true);
        for (project, address) in live {
            self.notify(
                NoticeLevel::Success,
                format!("{project} is shared at {address}. Anyone with the link can open it."),
            );
        }
    }

    /// Drops every named share, after the runner failed or ended.
    ///
    /// * `reason` - what the notice says.
    pub(super) fn drop_named_shares(&mut self, reason: &str) {
        let mut was_live = false;
        let mut dropped = false;
        let mut index = 0;
        while index < self.shares.len() {
            if self.shares[index].service.is_none() {
                let entry = self.shares.remove(index);
                entry.cancel.store(true, Ordering::SeqCst);
                was_live = was_live || entry.address.is_some();
                dropped = true;
            } else {
                index += 1;
            }
        }
        if was_live {
            self.reload_proxy(true);
        }
        if dropped {
            self.notify(NoticeLevel::Error, reason.to_owned());
        }
    }

    /// Returns the projects that have a named share.
    pub(super) fn named_share_projects(&self) -> Vec<ProjectId> {
        let mut projects = Vec::new();
        for entry in &self.shares {
            if entry.service.is_none() {
                projects.push(entry.project.clone());
            }
        }
        projects
    }

    /// Returns the hostnames of the named shares whose DNS record is in place.
    pub(super) fn routed_named_hosts(&self) -> Vec<String> {
        let mut hosts = Vec::new();
        for entry in &self.shares {
            if let ShareRequest::Named { hostname } = &entry.request
                && entry.routed
            {
                hosts.push(hostname.clone());
            }
        }
        hosts
    }

    /// Returns each shared project's name and what was asked for.
    pub(super) fn share_requests(&self) -> Vec<(String, ShareRequest)> {
        let mut requests = Vec::new();
        for entry in &self.shares {
            requests.push((entry.project.as_str().to_owned(), entry.request.clone()));
        }
        requests
    }

    /// Removes a share without touching the named runner; the caller handles the runner.
    ///
    /// * `project` - the project.
    pub(super) fn remove_share_entry(&mut self, project: &ProjectId) {
        if let Some(index) = self.share_index(project) {
            self.shares.remove(index).stop_in_background();
        }
    }

    /// Applies the end of a tunnel start: the route goes live, or the share is dropped.
    ///
    /// * `project` - the project.
    /// * `attempt` - which share of the project it was.
    /// * `result` - the public address, or why there is none.
    pub(super) fn on_share_address(
        &mut self,
        project: &ProjectId,
        attempt: u64,
        result: Result<String, String>,
    ) {
        let Some(index) = self.share_attempt_index(project, attempt) else {
            return;
        };
        match result {
            Ok(address) => {
                self.shares[index].address = Some(address.clone());
                self.reload_proxy(true);
                self.notify(
                    NoticeLevel::Success,
                    format!("{project} is shared at {address}. Anyone with the link can open it."),
                );
            }
            Err(reason) => {
                self.shares.remove(index).stop_in_background();
                self.notify(
                    NoticeLevel::Error,
                    format!("Sharing {project} did not start. {reason}"),
                );
            }
        }
    }

    /// Ends the sharing of a project; the project keeps running.
    ///
    /// * `project` - the project.
    pub(super) fn stop_share(&mut self, project: &ProjectId) {
        let Some(index) = self.share_index(project) else {
            return;
        };
        let entry = self.shares.remove(index);
        let was_live = entry.address.is_some();
        // A named share: the runner starts again without its hostname.
        let restart_runner = entry.service.is_none() && entry.routed;
        entry.stop_in_background();
        if restart_runner {
            self.restart_named_runner();
        }
        if was_live {
            self.reload_proxy(true);
        }
    }

    /// Ends the sharing of a project that stopped, and says so.
    ///
    /// * `project` - the project.
    pub(super) fn stop_share_with_project(&mut self, project: &ProjectId) {
        if self.share_index(project).is_none() {
            return;
        }
        self.stop_share(project);
        self.notify(
            NoticeLevel::Info,
            format!("{project} is no longer shared because it stopped."),
        );
    }

    /// Drops the shares whose tunnel ended by itself (cloudflared exited or crashed).
    pub(super) fn check_shares(&mut self) {
        let mut ended = Vec::new();
        for entry in &self.shares {
            if entry.address.is_none() {
                continue;
            }
            let Some(service) = &entry.service else {
                continue;
            };
            let kind = service.status().state.kind();
            if kind == StateKind::Stopped || kind == StateKind::Crashed {
                ended.push(entry.project.clone());
            }
        }
        for project in ended {
            self.stop_share(&project);
            self.notify(
                NoticeLevel::Warning,
                format!("The tunnel for {project} ended. Share it again to get a new address."),
            );
        }
        self.check_named_runner();
    }

    /// Stops every tunnel on this thread, for PenDevo's exit.
    pub(super) fn stop_all_shares_now(&mut self) {
        for entry in self.shares.drain(..) {
            entry.cancel.store(true, Ordering::SeqCst);
            if let Some(service) = entry.service {
                let _ = service.stop();
            }
        }
        self.stop_named_runner_now();
    }

    /// Returns the proxy routes of the live shares.
    pub(super) fn share_routes(&self) -> Vec<ShareRoute> {
        let mut routes = Vec::new();
        for entry in &self.shares {
            let Some(address) = &entry.address else {
                continue;
            };
            let host = address.trim_start_matches("https://").to_owned();
            routes.push(ShareRoute {
                project: entry.project.as_str().to_owned(),
                hosts: vec![host],
            });
        }
        routes
    }

    /// Returns how a project is shared, for its view.
    ///
    /// * `project` - the project.
    pub(super) fn share_view(&self, project: &ProjectId) -> Option<ShareView> {
        let index = self.share_index(project)?;
        let entry = &self.shares[index];
        let state = match entry.address {
            Some(_) => ShareState::Live,
            None => ShareState::Starting,
        };
        Some(ShareView {
            request: entry.request.clone(),
            state,
            url: entry.address.clone(),
            log: entry.log.clone(),
        })
    }

    /// Returns where a share is in the share list, when it is still the given attempt.
    ///
    /// * `project` - the project.
    /// * `attempt` - which share of the project.
    fn share_attempt_index(&self, project: &ProjectId, attempt: u64) -> Option<usize> {
        let index = self.share_index(project)?;
        if self.shares[index].attempt == attempt {
            Some(index)
        } else {
            None
        }
    }

    /// Returns a new share attempt number.
    fn next_share_attempt(&mut self) -> u64 {
        let attempt = self.next_id;
        self.next_id += 1;
        attempt
    }

    /// Returns where a project is in the share list.
    ///
    /// * `project` - the project.
    fn share_index(&self, project: &ProjectId) -> Option<usize> {
        for (index, entry) in self.shares.iter().enumerate() {
            if &entry.project == project {
                return Some(index);
            }
        }
        None
    }

    /// Returns `cloudflared.exe` of the newest usable cloudflared build.
    pub(super) fn cloudflared_program(&self) -> Option<PathBuf> {
        let mut best: Option<&crate::api::InstalledComponent> = None;
        for component in &self.installed {
            if component.kind != ComponentKind::Cloudflared || !component.is_usable() {
                continue;
            }
            let newer = match best {
                Some(current) => {
                    crate::catalog::compare_versions(&component.version, &current.version)
                        == std::cmp::Ordering::Greater
                }
                None => true,
            };
            if newer {
                best = Some(component);
            }
        }
        let program = best?.folder.join("cloudflared.exe");
        if program.is_file() {
            Some(program)
        } else {
            None
        }
    }
}

/// Stops a tunnel on a worker thread.
///
/// * `service` - the tunnel's service.
fn stop_in_background(service: Arc<Service>) {
    std::thread::spawn(move || {
        let _ = service.stop();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adds a share that is still starting, as `start_named_share` does.
    fn starting_share(core: &mut Core, project: &ProjectId, attempt: u64) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        core.shares.push(ShareEntry {
            project: project.clone(),
            request: ShareRequest::Named {
                hostname: "shop.example.com".to_owned(),
            },
            service: None,
            address: None,
            routed: false,
            log: PathBuf::from("named-tunnel.log"),
            attempt,
            cancel: Arc::clone(&cancel),
        });
        cancel
    }

    /// Stop sharing while the DNS route runs stops cloudflared, and the late answer of that
    /// share does not touch a new share of the same project.
    #[test]
    fn stop_sharing_stops_the_route_and_a_late_answer_is_ignored() {
        let root = std::env::temp_dir().join(format!("pendevo-share-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let project = ProjectId::new("shop").unwrap();

        let first = starting_share(&mut core, &project, 1);
        core.stop_share(&project);
        assert!(
            first.load(Ordering::SeqCst),
            "Stop sharing left the route running"
        );
        assert!(core.shares.is_empty());

        let second = starting_share(&mut core, &project, 2);
        let notices = core.notices.len();
        core.on_named_routed(&project, 1, Err("Cancelled.".to_owned()));
        core.on_share_address(&project, 1, Ok("https://old.trycloudflare.com".to_owned()));
        assert_eq!(core.shares.len(), 1, "the old answer dropped the new share");
        assert_eq!(core.shares[0].address, None);
        assert_eq!(core.notices.len(), notices);
        assert!(!second.load(Ordering::SeqCst));

        // The closing stops a route that still runs.
        core.stop_all_shares_now();
        assert!(second.load(Ordering::SeqCst));
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }
}
