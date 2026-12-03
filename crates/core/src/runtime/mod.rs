//! Running the real services (milestone 5): projects, database instances, Redis, Mailpit and
//! the Web proxy, on top of the supervisor in `process`.

pub mod cloudflare;
pub mod env;
pub mod external;
pub mod mysql;
pub mod oneshot;
pub mod postgres;
pub mod project;
pub mod proxy;
pub mod shared;
pub mod terminal;
pub mod tunnel;

use std::path::{Path, PathBuf};

use crate::catalog::ComponentKind;
use crate::paths::Paths;
use crate::process::state::Illegal;
use crate::runtime::oneshot::OneShotError;
use crate::services::ConfigError;

/// The DNS preload for Node processes (spec: "Server-side calls to `*.localhost`").
const DNS_PRELOAD: &str = include_str!("../../../../assets/lib/pendevo-dns.cjs");

/// Returns the message for a component a project needs but cannot find.
///
/// * `kind` - the component.
/// * `pin` - the build id or version the project pins.
fn missing_component_message(kind: ComponentKind, pin: &str) -> String {
    if crate::builds::resolve::is_build_id(kind, pin) {
        format!(
            "The {} build {pin} is missing from the bin folder. Choose another build in the project's settings, or put the folder back.",
            kind.display_name()
        )
    } else {
        format!(
            "{kind} {pin} is not installed. Install it in Components, or choose another version."
        )
    }
}

/// Why a start or another runtime action failed. Each message says what to do next.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("{}", missing_component_message(*kind, version))]
    MissingComponent {
        kind: ComponentKind,
        version: String,
    },
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("{project} has no start command yet. Set one in On start commands.")]
    NotSetUp { project: String },
    #[error("{step} failed with exit code {code}. Its output is in {log}.")]
    InstallFailed {
        step: String,
        code: u32,
        log: PathBuf,
    },
    #[error(transparent)]
    OneShot(#[from] OneShotError),
    #[error("{service} {reason}. See {log}.")]
    ServiceFailed {
        service: String,
        reason: String,
        log: PathBuf,
        /// The last lines of the log, shown with the error.
        log_tail: Vec<String>,
    },
    #[error(transparent)]
    Illegal(#[from] Illegal),
    #[error("{message}")]
    Database { message: String },
    #[error("Cannot {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Writes `<data>\lib\pendevo-dns.cjs` when it is missing or out of date.
///
/// * `paths` - the app folders.
///
/// Returns the file's path.
pub fn write_dns_preload(paths: &Paths) -> Result<PathBuf, RunError> {
    let folder = paths.data().join("lib");
    let file = folder.join("pendevo-dns.cjs");
    let current = std::fs::read_to_string(&file).unwrap_or_default();
    if current != DNS_PRELOAD {
        std::fs::create_dir_all(&folder).map_err(|source| RunError::Io {
            action: "create",
            path: folder.clone(),
            source,
        })?;
        std::fs::write(&file, DNS_PRELOAD).map_err(|source| RunError::Io {
            action: "write",
            path: file.clone(),
            source,
        })?;
    }
    Ok(file)
}

/// How much longer than a database's own shutdown wait a stop waits for another thread's
/// stop of the same server: the graceful command, the kill and the port release.
pub const STOP_EXTRA_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Lets PenDevo's exit cut short the start of a MySQL, MariaDB or PostgreSQL server that a
/// worker runs while it holds the server's lock (Close now on the "Stopping services" view).
/// Once cancelled, no server process starts any more; a data folder creation that already
/// runs is left to finish.
#[derive(Default)]
pub struct StartCancel {
    cancelled: std::sync::atomic::AtomicBool,
    /// The server process of the start under way, once it is made.
    service: std::sync::Mutex<Option<std::sync::Arc<crate::process::supervisor::Service>>>,
}

impl std::fmt::Debug for StartCancel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StartCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl StartCancel {
    /// Cancels every start from now on.
    ///
    /// Returns the server of the start under way, if one was made, so the caller can stop
    /// it (with [`crate::process::supervisor::Service::stop_patiently`]).
    pub fn cancel(&self) -> Option<std::sync::Arc<crate::process::supervisor::Service>> {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
        crate::sync::lock(&self.service).clone()
    }

    /// Returns whether the starts were cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Records the server a start is about to run, then checks for a cancel; a cancel that
    /// comes after this sees the server and stops it.
    ///
    /// * `service` - the server.
    ///
    /// Returns an error when the starts were cancelled, so the server is not started.
    pub fn begin(
        &self,
        service: &std::sync::Arc<crate::process::supervisor::Service>,
    ) -> Result<(), RunError> {
        *crate::sync::lock(&self.service) = Some(std::sync::Arc::clone(service));
        self.check()
    }

    /// Returns an error when the starts were cancelled.
    pub fn check(&self) -> Result<(), RunError> {
        if self.is_cancelled() {
            return Err(RunError::Database {
                message: "The start was cancelled because PenDevo is closing.".to_owned(),
            });
        }
        Ok(())
    }
}

/// Returns the marker file that exists while a database data folder is being created for the
/// first time (`mysqld --initialize-insecure`, `mariadb-install-db`, `initdb`): the data
/// folder's name with `.initializing` added, next to it.
///
/// * `data_folder` - the instance's data folder.
pub fn initializing_marker(data_folder: &Path) -> PathBuf {
    let mut name = data_folder
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".initializing");
    data_folder.with_file_name(name)
}

/// Runs the first-time creation of a data folder with its marker file in place. The marker is
/// removed only when the creation succeeded, so a creation that was cut (PenDevo killed or
/// closed past its exit timeout, a power loss) or that failed leaves it behind, and
/// [`discard_half_made`] makes the folder again on the next start.
///
/// * `data_folder` - the instance's data folder.
/// * `create` - the creation itself.
///
/// Returns what `create` returned, or why the marker could not be written.
pub fn initialize_marked(
    data_folder: &Path,
    create: impl FnOnce() -> Result<(), RunError>,
) -> Result<(), RunError> {
    let marker = initializing_marker(data_folder);
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&marker, "PenDevo is creating this data folder.\n").map_err(|source| {
        RunError::Io {
            action: "write",
            path: marker.clone(),
            source,
        }
    })?;
    create()?;
    let _ = std::fs::remove_file(&marker);
    Ok(())
}

/// Deletes a data folder whose first-time creation never finished (its marker file is still
/// there), so the next start creates it again instead of running a server on half-made data.
/// The data folder of an instance that has started before is never touched.
///
/// * `data_folder` - the instance's data folder.
/// * `initialized` - whether the instance has started successfully before.
///
/// Returns whether a half-made folder was found and deleted, or why it could not be deleted.
pub fn discard_half_made(data_folder: &Path, initialized: bool) -> Result<bool, RunError> {
    let marker = initializing_marker(data_folder);
    if initialized || !marker.is_file() {
        return Ok(false);
    }
    if data_folder.exists() {
        std::fs::remove_dir_all(data_folder).map_err(|source| RunError::Io {
            action: "delete the half-made data folder",
            path: data_folder.to_path_buf(),
            source,
        })?;
    }
    let _ = std::fs::remove_file(&marker);
    crate::applog::info(&format!(
        "Deleted the half-made data folder {}; it is created again.",
        data_folder.display()
    ));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder for one test.
    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("pendevo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_cut_first_creation_leaves_its_marker_and_the_next_start_makes_the_folder_again() {
        let base = temp_folder("half-made");
        let data_folder = base.join("databases").join("mysql-8.4");
        let marker = initializing_marker(&data_folder);
        assert_eq!(
            marker,
            base.join("databases").join("mysql-8.4.initializing")
        );
        // A creation that is cut halfway: files written, then it fails (or never returns).
        let result = initialize_marked(&data_folder, || {
            assert!(
                marker.is_file(),
                "the marker exists while the folder is made"
            );
            std::fs::create_dir_all(data_folder.join("mysql")).unwrap();
            std::fs::write(data_folder.join("ibdata1"), "half").unwrap();
            Err(RunError::Database {
                message: "cut".to_owned(),
            })
        });
        assert!(result.is_err());
        assert!(marker.is_file());
        // An instance that started before keeps its folder, marker or not.
        assert!(!discard_half_made(&data_folder, true).unwrap());
        assert!(data_folder.join("ibdata1").is_file());
        // A first start finds the half-made folder and deletes it.
        assert!(discard_half_made(&data_folder, false).unwrap());
        assert!(!data_folder.exists());
        assert!(!marker.exists());
        // A creation that finishes leaves no marker, so its folder is kept.
        initialize_marked(&data_folder, || {
            std::fs::create_dir_all(&data_folder).unwrap();
            std::fs::write(data_folder.join("ibdata1"), "whole").unwrap();
            Ok(())
        })
        .unwrap();
        assert!(!marker.exists());
        assert!(!discard_half_made(&data_folder, false).unwrap());
        assert!(data_folder.join("ibdata1").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }
}
