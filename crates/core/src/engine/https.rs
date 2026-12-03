//! Local HTTPS in the engine (roadmap milestone 12): Set up and Remove, and a certificate for
//! every route before the proxy writes its config.

use std::sync::Arc;

use super::{Core, Event};
use crate::api::{HttpsView, NoticeLevel};
use crate::certs::{
    self, Authority, CertError, DEFAULT_CERT, TrustState, ensure_project_cert, remove_authority,
};
use crate::ports::Port;
use crate::runtime::proxy::ProxyServer;

/// The name the default server's certificate holds.
const DEFAULT_NAME: &str = "localhost";

/// What Set up or Remove reports back.
pub(super) type HttpsResult = Result<Option<Arc<Authority>>, String>;

/// Reads the CA of this data folder and whether Windows trusts it.
///
/// * `paths` - the PenDevo folders.
///
/// Returns the CA (if any), its state, and a problem for the user when the CA files cannot be
/// read, such as a data folder copied from another Windows account.
pub(super) fn load_https(
    paths: &crate::paths::Paths,
) -> (Option<Arc<Authority>>, TrustState, Option<String>) {
    match Authority::load(paths) {
        Ok(Some(authority)) => {
            let state = match authority.is_trusted() {
                Ok(true) => TrustState::Trusted,
                _ => TrustState::Made,
            };
            (Some(Arc::new(authority)), state, None)
        }
        Ok(None) => (None, TrustState::None, None),
        Err(error) => (
            None,
            TrustState::None,
            Some(format!(
                "Local HTTPS is off: {error}. Remove the files in {} and set it up again.",
                paths.certs().display()
            )),
        ),
    }
}

impl Core {
    /// Returns the view for Settings.
    pub(super) fn https_view(&self) -> HttpsView {
        HttpsView {
            state: self.https_state,
            port: self.settings.proxy.https_port,
            busy: self.https_busy,
            ca_file: certs::authority_cert_path(&self.paths),
        }
    }

    /// Reads again whether Windows trusts the CA (the user may have removed it by hand).
    pub(super) fn refresh_https(&mut self) {
        let state = match &self.https_authority {
            Some(authority) => match authority.is_trusted() {
                Ok(true) => TrustState::Trusted,
                _ => TrustState::Made,
            },
            None => TrustState::None,
        };
        if state != self.https_state {
            self.https_state = state;
            self.dirty = true;
        }
    }

    /// Makes the certificates every route needs and tells the proxy whether to serve HTTPS:
    /// only with a CA that Windows trusts.
    /// Certificates of projects that are gone are deleted. Problems become a warning; the
    /// routes without a certificate stay on HTTP.
    ///
    /// * `server` - the proxy.
    pub(super) fn prepare_https(&mut self, server: &ProxyServer) {
        // A CA that Windows does not trust (the user said No, closed PenDevo while Windows
        // asked, or removed it by hand) counts as not set up: browsers would warn.
        let authority = match &self.https_authority {
            Some(authority) if self.https_state == TrustState::Trusted => Arc::clone(authority),
            _ => {
                server.set_https(None);
                return;
            }
        };
        server.set_https(Some(self.settings.proxy.https_port));
        let now = time::OffsetDateTime::now_utc();
        let mut routes: Vec<(String, Vec<String>)> = Vec::new();
        for entry in &self.projects {
            let mut names = vec![entry.project.domain.clone()];
            names.extend(entry.project.aliases.iter().cloned());
            routes.push((
                entry.project.name.to_string(),
                crate::domains::names_with_twins(&names),
            ));
        }
        for route in self.extra_routes() {
            let names = crate::domains::names_with_twins(std::slice::from_ref(&route.domain));
            routes.push((route.name, names));
        }
        routes.push((DEFAULT_CERT.to_owned(), vec![DEFAULT_NAME.to_owned()]));
        let mut problems = Vec::new();
        for (name, names) in &routes {
            if let Err(error) = ensure_project_cert(&self.paths, &authority, name, names, now) {
                problems.push(format!("{name}: {error}"));
            }
        }
        remove_other_certs(&self.paths, &routes);
        if !problems.is_empty() {
            self.notify(
                NoticeLevel::Warning,
                format!("Some routes stay on HTTP: {}", problems.join("; ")),
            );
        }
    }

    /// Set up: makes the CA when there is none and asks Windows to trust it, on a worker
    /// thread because Windows' dialog waits for the user.
    pub(super) fn set_up_https(&mut self) {
        if self.https_busy {
            return;
        }
        self.refresh_https();
        if self.https_state == TrustState::Trusted {
            self.notify(
                NoticeLevel::Info,
                "Local HTTPS is already set up.".to_owned(),
            );
            return;
        }
        let port = self.settings.proxy.https_port;
        if self.https_authority.is_none() && !crate::ports::is_free(port) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "Port {port} is used by another program. Pick another HTTPS port in Settings › Web and domains, Save, then Set up HTTPS again."
                ),
            );
            return;
        }
        self.https_busy = true;
        self.dirty = true;
        let existing = self.https_authority.clone();
        let paths = self.paths.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = trust_authority(&paths, existing);
            let _ = events.send(Event::HttpsDone {
                set_up: true,
                result,
            });
        });
    }

    /// Remove: takes the CA out of Windows (Windows asks first), then deletes it and every
    /// project certificate.
    pub(super) fn remove_https(&mut self) {
        if self.https_busy {
            return;
        }
        let Some(authority) = self.https_authority.clone() else {
            self.notify(NoticeLevel::Info, "Local HTTPS is not set up.".to_owned());
            return;
        };
        self.https_busy = true;
        self.dirty = true;
        let paths = self.paths.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = untrust_authority(&paths, &authority);
            let _ = events.send(Event::HttpsDone {
                set_up: false,
                result,
            });
        });
    }

    /// Applies the end of Set up or Remove: the new CA (or none), the proxy reload and a toast.
    ///
    /// * `set_up` - which of the two ran.
    /// * `result` - the CA after it, or what went wrong.
    pub(super) fn on_https_done(&mut self, set_up: bool, result: HttpsResult) {
        self.https_busy = false;
        self.dirty = true;
        match result {
            Ok(authority) => {
                self.https_authority = authority;
                self.refresh_https();
                self.reload_proxy(true);
                let message = if set_up {
                    format!(
                        "Local HTTPS is on: projects open at https://<name>.{}{}. Restart running projects so PHP and Node trust it too.",
                        self.settings.proxy.domain_suffix,
                        port_suffix(self.settings.proxy.https_port)
                    )
                } else {
                    "Local HTTPS is off and the PenDevo CA is removed from Windows.".to_owned()
                };
                self.notify(NoticeLevel::Success, message);
            }
            Err(message) => {
                self.refresh_https();
                self.notify(NoticeLevel::Error, message);
            }
        }
    }
}

/// Returns `:<port>` for a port other than 443, else nothing.
///
/// * `port` - the HTTPS port.
fn port_suffix(port: Port) -> String {
    if port.0 == 443 {
        String::new()
    } else {
        format!(":{port}")
    }
}

/// Makes the CA when there is none, saves it, and asks Windows to trust it. A CA made here is
/// deleted again when the user says No, so nothing is left half set up.
///
/// * `paths` - the PenDevo folders.
/// * `existing` - the CA, when one was made before.
///
/// Returns the trusted CA, or a message for the user.
fn trust_authority(paths: &crate::paths::Paths, existing: Option<Arc<Authority>>) -> HttpsResult {
    let (authority, made_now) = match existing {
        Some(authority) => (authority, false),
        None => {
            let authority = Authority::create(time::OffsetDateTime::now_utc())
                .map_err(|error| format!("Local HTTPS was not set up: {error}"))?;
            authority
                .save(paths)
                .map_err(|error| format!("Local HTTPS was not set up: {error}"))?;
            (Arc::new(authority), true)
        }
    };
    match authority.trust() {
        Ok(()) => Ok(Some(authority)),
        Err(error) => {
            if made_now {
                let _ = remove_authority(paths);
            }
            Err(match error {
                CertError::Cancelled => {
                    "Local HTTPS was not set up: Windows was not allowed to trust the PenDevo CA."
                        .to_owned()
                }
                other => format!("Local HTTPS was not set up: {other}"),
            })
        }
    }
}

/// Takes the CA out of Windows, then deletes it, every project certificate and the PHP CA
/// file that holds it.
///
/// * `paths` - the PenDevo folders.
/// * `authority` - the CA.
///
/// Returns `None` (no CA any more), or a message for the user.
fn untrust_authority(paths: &crate::paths::Paths, authority: &Authority) -> HttpsResult {
    match authority.untrust() {
        Ok(_) => {}
        Err(CertError::Cancelled) => {
            return Err(
                "Local HTTPS is still on: Windows was not allowed to remove the PenDevo CA."
                    .to_owned(),
            );
        }
        Err(error) => return Err(format!("Local HTTPS is still on: {error}")),
    }
    remove_authority(paths).map_err(|error| error.to_string())?;
    let _ = std::fs::remove_dir_all(paths.proxy_certs());
    let _ = std::fs::remove_file(certs::trust_bundle_path(paths));
    Ok(None)
}

/// Deletes the certificate files of routes that no longer exist.
///
/// * `paths` - the PenDevo folders.
/// * `routes` - the routes that need a certificate now.
fn remove_other_certs(paths: &crate::paths::Paths, routes: &[(String, Vec<String>)]) {
    let Ok(entries) = std::fs::read_dir(paths.proxy_certs()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let mut wanted = false;
        for (name, _) in routes {
            if name == stem {
                wanted = true;
            }
        }
        if !wanted {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Paths;

    fn test_core(name: &str, with_ca: bool) -> (std::path::PathBuf, Core) {
        let root =
            std::env::temp_dir().join(format!("pendevo-https-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        if with_ca {
            Authority::create(time::OffsetDateTime::now_utc())
                .unwrap()
                .save(&paths)
                .unwrap();
        }
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let repaint: super::super::Repaint = Arc::new(|| {});
        (root, Core::load(paths, slot, repaint).0)
    }

    #[test]
    fn without_a_ca_https_is_off() {
        let (root, mut core) = test_core("off", false);
        let view = core.https_view();
        assert_eq!(view.state, TrustState::None);
        assert!(!view.is_on());
        assert_eq!(view.port, Port(443));
        assert_eq!(
            view.url("shop.localhost", Port(80)),
            "http://shop.localhost/"
        );
        assert_eq!(
            view.url("shop.localhost", Port(8000)),
            "http://shop.localhost:8000/"
        );
        core.remove_https();
        assert!(!core.https_busy);
        assert!(core.notices.last().unwrap().text.contains("not set up"));
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_saved_ca_that_windows_does_not_trust_is_unfinished_and_not_served() {
        let (root, mut core) = test_core("made", true);
        let view = core.https_view();
        assert_eq!(view.state, TrustState::Made);
        assert!(!view.is_on());
        assert_eq!(
            view.url("shop.localhost", Port(80)),
            "http://shop.localhost/"
        );
        let server = ProxyServer::new(
            &core.paths,
            &core.paths.bin().join("nginx").join("1.30.8"),
            Port(80),
            core.clock(),
        );
        core.prepare_https(&server);
        assert!(
            certs::read_project_cert(&core.paths, DEFAULT_CERT).is_none(),
            "no certificate is made for an untrusted CA"
        );

        // Once Windows trusts it, HTTPS is on and served.
        core.https_state = TrustState::Trusted;
        let view = core.https_view();
        assert!(view.is_on());
        assert_eq!(
            view.url("shop.localhost", Port(80)),
            "https://shop.localhost/"
        );
        core.settings.proxy.https_port = Port(8443);
        assert_eq!(
            core.https_view().url("shop.localhost", Port(80)),
            "https://shop.localhost:8443/"
        );

        // A stale certificate goes; the default server gets one.
        let stale = certs::project_cert_files(&core.paths, "deleted-project");
        std::fs::create_dir_all(core.paths.proxy_certs()).unwrap();
        std::fs::write(&stale.cert, "old").unwrap();
        core.prepare_https(&server);
        assert!(!stale.cert.exists());
        let default = certs::read_project_cert(&core.paths, DEFAULT_CERT).unwrap();
        assert_eq!(default.names, vec!["localhost".to_owned()]);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_ca_from_another_account_is_a_problem_not_a_crash() {
        let root = std::env::temp_dir().join(format!("pendevo-https-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        std::fs::create_dir_all(paths.certs()).unwrap();
        std::fs::write(certs::authority_cert_path(&paths), "x").unwrap();
        std::fs::write(
            paths.certs().join("ca.json"),
            r#"{"id":"ab","not_after":1,"key":"00ff"}"#,
        )
        .unwrap();
        let (authority, state, problem) = load_https(&paths);
        assert!(authority.is_none());
        assert_eq!(state, TrustState::None);
        assert!(problem.unwrap().contains("Local HTTPS is off"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
