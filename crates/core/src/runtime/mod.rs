//! Running the real services (milestone 5): projects, database instances, Redis, Mailpit and
//! the Web proxy, on top of the supervisor in `process`.

pub mod env;
pub mod external;
pub mod mysql;
pub mod oneshot;
pub mod project;
pub mod proxy;
pub mod shared;
pub mod terminal;

use std::path::PathBuf;

use crate::catalog::ComponentKind;
use crate::paths::Paths;
use crate::process::state::Illegal;
use crate::runtime::oneshot::OneShotError;
use crate::services::ConfigError;

/// The DNS preload for Node processes (spec: "Server-side calls to `*.localhost`").
const DNS_PRELOAD: &str = include_str!("../../../../assets/lib/pendevo-dns.cjs");

/// Why a start or another runtime action failed. Each message says what to do next.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(
        "{kind} {version} is not installed. Install it in Components, or choose another version."
    )]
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
