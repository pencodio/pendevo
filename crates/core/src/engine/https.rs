//! Local HTTPS in the engine (roadmap milestone 12): Set up, Remove and Renew (roadmap 36.3),
//! a certificate for every route before the proxy writes its config, and a daily check of those
//! certificates while PenDevo runs.

use std::sync::Arc;

use super::{Core, Event};
use crate::api::{HttpsView, NoticeLevel};
use crate::certs::{
    self, Authority, CertError, DEFAULT_CERT, TrustState, TrustStore, ensure_project_cert,
    remove_authority,
};
use crate::ports::Port;
use crate::runtime::proxy::ProxyServer;

/// The name the default server's certificate holds.
const DEFAULT_NAME: &str = "localhost";

/// What Set up, Remove or Renew reports back.
pub(super) type HttpsResult = Result<Option<Arc<Authority>>, String>;

/// How often the project certificates are checked while PenDevo runs, in seconds.
pub(super) const CERT_CHECK_SECONDS: i64 = 24 * 60 * 60;

/// The local HTTPS job that waits for Windows' dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HttpsJob {
    SetUp,
    Remove,
    Renew,
}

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
            renewing: self.https_busy && self.https_renewing,
            ca_file: certs::authority_cert_path(&self.paths),
            valid_until: self
                .https_authority
                .as_ref()
                .map(|authority| authority.not_after().unix_timestamp()),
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
        let Some(authority) = self.trusted_authority() else {
            server.set_https(None);
            return;
        };
        server.set_https(Some(self.settings.proxy.https_port));
        self.ensure_route_certs(&authority, time::OffsetDateTime::now_utc());
    }

    /// Returns the CA while Windows trusts it. A CA that Windows does not trust (the user said
    /// No, closed PenDevo while Windows asked, or removed it by hand) counts as not set up:
    /// browsers would warn.
    fn trusted_authority(&self) -> Option<Arc<Authority>> {
        match &self.https_authority {
            Some(authority) if self.https_state == TrustState::Trusted => {
                Some(Arc::clone(authority))
            }
            _ => None,
        }
    }

    /// Checks the project certificates once a day while PenDevo runs, so a PenDevo left
    /// running never serves an expired one: those near their end are made again and the
    /// proxy reloads.
    ///
    /// * `now` - the time now.
    pub(super) fn check_project_certs_when_due(&mut self, now: time::OffsetDateTime) {
        let seconds = now.unix_timestamp();
        // A clock set back by more than a day would otherwise wait that long.
        let due = seconds >= self.https_next_check
            || self.https_next_check - seconds > CERT_CHECK_SECONDS;
        if !due {
            return;
        }
        self.https_next_check = seconds + CERT_CHECK_SECONDS;
        if self.https_busy {
            // Set up, Remove or Renew reloads the proxy when it ends.
            return;
        }
        let Some(authority) = self.trusted_authority() else {
            return;
        };
        if self.ensure_route_certs(&authority, now) {
            tracing::info!("the daily check made project certificates again");
            self.reload_proxy(true);
        }
    }

    /// Makes the certificates of every route that has none or needs a new one, and deletes
    /// those of routes that are gone.
    ///
    /// * `authority` - the trusted CA.
    /// * `now` - the time now.
    ///
    /// Returns true when a certificate was written.
    fn ensure_route_certs(&mut self, authority: &Authority, now: time::OffsetDateTime) -> bool {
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
        let mut written = false;
        for (name, names) in &routes {
            match ensure_project_cert(&self.paths, authority, name, names, now) {
                Ok(true) => written = true,
                Ok(false) => {}
                Err(error) => problems.push(format!("{name}: {error}")),
            }
        }
        remove_other_certs(&self.paths, &routes);
        if !problems.is_empty() {
            self.notify(
                NoticeLevel::Warning,
                format!("Some routes stay on HTTP: {}", problems.join("; ")),
            );
        }
        written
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
                job: HttpsJob::SetUp,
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
                job: HttpsJob::Remove,
                result,
            });
        });
    }

    /// Renew: makes a new CA, has Windows trust it and remove the old one (Windows asks
    /// twice), on a worker thread. The proxy reload at the end makes every project
    /// certificate again, since they were signed by the old CA.
    pub(super) fn renew_https(&mut self) {
        if self.https_busy {
            return;
        }
        self.refresh_https();
        let Some(authority) = self.trusted_authority() else {
            self.notify(
                NoticeLevel::Info,
                "Local HTTPS is not set up, so there is no CA to renew.".to_owned(),
            );
            return;
        };
        self.https_busy = true;
        self.https_renewing = true;
        self.dirty = true;
        let paths = self.paths.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = renew_authority(
                &paths,
                &certs::WindowsTrustStore,
                &authority,
                time::OffsetDateTime::now_utc(),
            );
            let _ = events.send(Event::HttpsDone {
                job: HttpsJob::Renew,
                result,
            });
        });
    }

    /// Applies the end of Set up, Remove or Renew: the new CA (or none), the proxy reload and a
    /// toast.
    ///
    /// * `job` - which of the three ran.
    /// * `result` - the CA after it, or what went wrong.
    pub(super) fn on_https_done(&mut self, job: HttpsJob, result: HttpsResult) {
        self.https_busy = false;
        self.https_renewing = false;
        self.dirty = true;
        match result {
            Ok(authority) => {
                self.https_authority = authority;
                self.refresh_https();
                self.reload_proxy(true);
                let message = match job {
                    HttpsJob::SetUp => format!(
                        "Local HTTPS is on: projects open at https://<name>.{}{}. Restart running projects so PHP and Node trust it too.",
                        self.settings.proxy.domain_suffix,
                        port_suffix(self.settings.proxy.https_port)
                    ),
                    HttpsJob::Remove => {
                        "Local HTTPS is off and the PenDevo CA is removed from Windows.".to_owned()
                    }
                    HttpsJob::Renew => renewed_message(self.https_authority.as_deref()),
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

/// Returns the toast of a finished Renew: the new last day and the restart note.
///
/// * `authority` - the new CA.
fn renewed_message(authority: Option<&Authority>) -> String {
    let until = match authority {
        Some(authority) => format!(
            " and valid until {}",
            certs::day_text(authority.not_after().unix_timestamp())
        ),
        None => String::new(),
    };
    format!(
        "The PenDevo CA is renewed{until}. Restart running projects that call other projects over HTTPS."
    )
}

/// Renews the CA: makes a new one and saves it beside the current one, has the store trust
/// it, removes the old one from the store, then makes the new one current. Until that last
/// step nothing the old CA needs is changed, so a No or a failure keeps the old CA working.
///
/// * `paths` - the PenDevo folders.
/// * `store` - the trusted root store.
/// * `old` - the current CA.
/// * `now` - the time now.
///
/// Returns the new CA, or a message for the user.
fn renew_authority(
    paths: &crate::paths::Paths,
    store: &dyn TrustStore,
    old: &Authority,
    now: time::OffsetDateTime,
) -> HttpsResult {
    let failed = |error: CertError| {
        format!("The PenDevo CA was not renewed: {error}. The old one still works.")
    };
    let new = Authority::create(now).map_err(failed)?;
    let new_der = new.cert_der().map_err(failed)?;
    let old_der = old.cert_der().map_err(failed)?;
    new.stage(paths).map_err(failed)?;
    if let Err(error) = store.add(&new_der) {
        let _ = certs::discard_staged_authority(paths);
        return Err(match error {
            CertError::Cancelled => "The PenDevo CA was not renewed: Windows was not allowed to trust the new one. The old one still works.".to_owned(),
            other => failed(other),
        });
    }
    if let Err(error) = store.remove(&old_der) {
        let _ = certs::discard_staged_authority(paths);
        // Only the CA in use stays trusted: the new one goes again (Windows asks once more).
        if let Err(cleanup) = store.remove(&new_der) {
            tracing::warn!("the new CA of a cancelled Renew stays in the Windows store: {cleanup}");
        }
        return Err(match error {
            CertError::Cancelled => "The PenDevo CA was not renewed: Windows was not allowed to remove the old one, so PenDevo keeps using it.".to_owned(),
            other => failed(other),
        });
    }
    if let Err(error) = certs::promote_staged_authority(paths) {
        return Err(format!(
            "The PenDevo CA was not renewed: {error}. Windows no longer trusts the old one: Set up HTTPS asks Windows to trust it again."
        ));
    }
    Ok(Some(Arc::new(new)))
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

    /// A trusted root store in memory that can refuse one step, as a No in Windows' dialog.
    #[derive(Default)]
    struct FakeStore {
        trusted: std::sync::Mutex<Vec<Vec<u8>>>,
        refuse_add: bool,
        /// Refuses to remove this certificate.
        refuse_remove: Option<Vec<u8>>,
    }

    impl FakeStore {
        fn holds(&self, der: &[u8]) -> bool {
            self.trusted.lock().unwrap().iter().any(|held| held == der)
        }
    }

    impl TrustStore for FakeStore {
        fn add(&self, der: &[u8]) -> Result<(), CertError> {
            if self.refuse_add {
                return Err(CertError::Cancelled);
            }
            self.trusted.lock().unwrap().push(der.to_vec());
            Ok(())
        }

        fn remove(&self, der: &[u8]) -> Result<bool, CertError> {
            if self.refuse_remove.as_deref() == Some(der) {
                return Err(CertError::Cancelled);
            }
            let mut trusted = self.trusted.lock().unwrap();
            let before = trusted.len();
            trusted.retain(|held| held != der);
            Ok(trusted.len() != before)
        }
    }

    /// A data folder with a saved CA that the fake store trusts.
    fn renew_setup(name: &str) -> (std::path::PathBuf, Paths, Authority) {
        let root =
            std::env::temp_dir().join(format!("pendevo-renew-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let old = Authority::create(time::OffsetDateTime::now_utc()).unwrap();
        old.save(&paths).unwrap();
        (root, paths, old)
    }

    fn staged_files_left(paths: &Paths) -> bool {
        let mut found = false;
        for entry in std::fs::read_dir(paths.certs()).unwrap().flatten() {
            if entry.path().to_string_lossy().ends_with(".new") {
                found = true;
            }
        }
        found
    }

    #[test]
    fn renew_trusts_a_new_ca_removes_the_old_one_and_saves_it() {
        let (root, paths, old) = renew_setup("ok");
        let store = FakeStore::default();
        store.add(&old.cert_der().unwrap()).unwrap();
        let later = time::OffsetDateTime::now_utc() + time::Duration::days(3000);
        let new = renew_authority(&paths, &store, &old, later)
            .unwrap()
            .unwrap();
        assert_ne!(new.id(), old.id());
        assert!(store.holds(&new.cert_der().unwrap()));
        assert!(!store.holds(&old.cert_der().unwrap()));
        let saved = Authority::load(&paths).unwrap().unwrap();
        assert_eq!(saved.id(), new.id());
        assert_eq!(
            saved.not_after(),
            new.not_after().replace_nanosecond(0).unwrap()
        );
        assert_eq!(
            new.not_after(),
            later + time::Duration::days(3650),
            "valid for ten years from the Renew"
        );
        assert!(!staged_files_left(&paths));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_no_to_the_new_ca_keeps_the_old_one() {
        let (root, paths, old) = renew_setup("no-add");
        let store = FakeStore {
            refuse_add: true,
            ..FakeStore::default()
        };
        store.trusted.lock().unwrap().push(old.cert_der().unwrap());
        let error =
            renew_authority(&paths, &store, &old, time::OffsetDateTime::now_utc()).unwrap_err();
        assert!(
            error.contains("not allowed to trust the new one"),
            "{error}"
        );
        assert!(error.contains("The old one still works"), "{error}");
        assert!(store.holds(&old.cert_der().unwrap()));
        assert_eq!(store.trusted.lock().unwrap().len(), 1);
        assert_eq!(Authority::load(&paths).unwrap().unwrap().id(), old.id());
        assert!(!staged_files_left(&paths));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_no_to_removing_the_old_ca_keeps_it_and_takes_the_new_one_out() {
        let (root, paths, old) = renew_setup("no-remove");
        let store = FakeStore {
            refuse_remove: Some(old.cert_der().unwrap()),
            ..FakeStore::default()
        };
        store.add(&old.cert_der().unwrap()).unwrap();
        let error =
            renew_authority(&paths, &store, &old, time::OffsetDateTime::now_utc()).unwrap_err();
        assert!(error.contains("PenDevo keeps using it"), "{error}");
        assert!(store.holds(&old.cert_der().unwrap()));
        assert_eq!(
            store.trusted.lock().unwrap().len(),
            1,
            "the new CA went again"
        );
        assert_eq!(Authority::load(&paths).unwrap().unwrap().id(), old.id());
        assert!(!staged_files_left(&paths));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn renew_ends_with_the_restart_note_and_the_new_last_day() {
        let (root, mut core) = test_core("renew-done", true);
        let old_id = core.https_authority.as_ref().unwrap().id().to_owned();
        let new = Authority::create(time::OffsetDateTime::now_utc()).unwrap();
        let until = certs::day_text(new.not_after().unix_timestamp());
        core.https_busy = true;
        core.https_renewing = true;
        assert!(core.https_view().renewing);
        core.on_https_done(HttpsJob::Renew, Ok(Some(Arc::new(new))));
        assert!(!core.https_busy && !core.https_view().renewing);
        assert_ne!(core.https_authority.as_ref().unwrap().id(), old_id);
        let text = &core.notices.last().unwrap().text;
        assert!(text.contains(&format!("valid until {until}")), "{text}");
        assert!(
            text.contains("Restart running projects that call other projects over HTTPS"),
            "{text}"
        );

        // A refused Renew keeps the CA and says why.
        let kept = core.https_authority.as_ref().unwrap().id().to_owned();
        core.on_https_done(
            HttpsJob::Renew,
            Err("The PenDevo CA was not renewed".to_owned()),
        );
        assert_eq!(core.https_authority.as_ref().unwrap().id(), kept);
        assert_eq!(core.notices.last().unwrap().level, NoticeLevel::Error);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn renew_needs_https_on() {
        let (root, mut core) = test_core("renew-off", false);
        core.renew_https();
        assert!(!core.https_busy);
        assert!(core.notices.last().unwrap().text.contains("no CA to renew"));
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn settings_warn_under_ninety_days_by_the_given_clock() {
        let (root, mut core) = test_core("warning", true);
        core.https_state = TrustState::Trusted;
        let view = core.https_view();
        let until = view.valid_until.unwrap();
        let day = 24 * 60 * 60;
        assert_eq!(view.days_left(until - 90 * day), Some(90));
        assert!(!view.ends_soon(until - 90 * day));
        assert!(view.ends_soon(until - 90 * day + 1));
        assert!(view.ends_soon(until - day));
        assert!(view.ends_soon(until + day), "an ended CA warns too");
        core.https_state = TrustState::Made;
        assert!(
            !core.https_view().ends_soon(until - day),
            "only while HTTPS is on"
        );
        drop(core);
        let (root_off, core_off) = test_core("warning-off", false);
        assert_eq!(core_off.https_view().valid_until, None);
        assert!(!core_off.https_view().ends_soon(0));
        drop(core_off);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&root_off);
    }

    #[test]
    fn the_daily_check_makes_certificates_near_their_end_again() {
        let (root, mut core) = test_core("daily", true);
        core.https_state = TrustState::Trusted;
        let authority = Arc::clone(core.https_authority.as_ref().unwrap());
        let start = time::OffsetDateTime::now_utc();
        let localhost = vec![DEFAULT_NAME.to_owned()];
        ensure_project_cert(&core.paths, &authority, DEFAULT_CERT, &localhost, start).unwrap();
        let first = certs::read_project_cert(&core.paths, DEFAULT_CERT).unwrap();
        core.https_next_check = start.unix_timestamp() + CERT_CHECK_SECONDS;

        // Not due yet: nothing is read or made.
        core.check_project_certs_when_due(start + time::Duration::hours(23));
        assert_eq!(
            certs::read_project_cert(&core.paths, DEFAULT_CERT).unwrap(),
            first
        );

        // A day later the certificate is still far from its end and stays.
        core.check_project_certs_when_due(start + time::Duration::days(1));
        assert_eq!(
            certs::read_project_cert(&core.paths, DEFAULT_CERT).unwrap(),
            first
        );
        assert_eq!(
            core.https_next_check,
            (start + time::Duration::days(2)).unix_timestamp()
        );

        // Left running for almost two years: the check makes it again.
        let late = start + time::Duration::days(710);
        core.check_project_certs_when_due(late);
        let renewed = certs::read_project_cert(&core.paths, DEFAULT_CERT).unwrap();
        assert!(renewed.not_after > first.not_after, "{renewed:?}");
        assert_eq!(
            renewed.not_after,
            (late + time::Duration::days(730)).unix_timestamp()
        );

        // A CA that Windows does not trust is left alone.
        core.https_state = TrustState::Made;
        certs::remove_project_cert(&core.paths, DEFAULT_CERT).unwrap();
        core.check_project_certs_when_due(late + time::Duration::days(2));
        assert!(certs::read_project_cert(&core.paths, DEFAULT_CERT).is_none());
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
