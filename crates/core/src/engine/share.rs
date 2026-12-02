//! Sharing projects on the internet through Cloudflare tunnels (milestone 14).
//!
//! Each shared project has one `cloudflared` process. A quick tunnel prints a random public
//! address; once it is known, the Web proxy gets a route for it (`<project>.share.conf`). The
//! tunnel ends with Stop sharing, when the project stops, and when PenDevo closes.

use std::path::PathBuf;
use std::sync::Arc;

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
    service: Arc<Service>,
    /// The public address once the tunnel printed it.
    address: Option<String>,
    log: PathBuf,
}

impl Core {
    /// Starts sharing a running project.
    ///
    /// * `project` - the project.
    /// * `request` - a quick tunnel, or a named tunnel at a hostname.
    pub(super) fn start_share(&mut self, project: &ProjectId, request: ShareRequest) {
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
        if let ShareRequest::Named { .. } = request {
            self.notify(
                NoticeLevel::Error,
                "Named tunnels are not ready yet; use a quick tunnel.".to_owned(),
            );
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
        self.shares.push(ShareEntry {
            project: project.clone(),
            request,
            service: Arc::clone(&service),
            address: None,
            log: log.clone(),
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
                result,
            });
        });
    }

    /// Applies the end of a tunnel start: the route goes live, or the share is dropped.
    ///
    /// * `project` - the project.
    /// * `result` - the public address, or why there is none.
    pub(super) fn on_share_address(&mut self, project: &ProjectId, result: Result<String, String>) {
        let Some(index) = self.share_index(project) else {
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
                let entry = self.shares.remove(index);
                stop_in_background(entry.service);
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
        stop_in_background(entry.service);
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
            let kind = entry.service.status().state.kind();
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
    }

    /// Stops every tunnel on this thread, for PenDevo's exit.
    pub(super) fn stop_all_shares_now(&mut self) {
        for entry in self.shares.drain(..) {
            let _ = entry.service.stop();
        }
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
    fn cloudflared_program(&self) -> Option<PathBuf> {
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
