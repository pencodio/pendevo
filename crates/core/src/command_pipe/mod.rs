//! The command pipe (roadmap milestone 22): the running app serves the `pendevo` command
//! over a named pipe, so a terminal or an AI tool can list, describe, start and stop projects,
//! instances and services, and read their logs.
//!
//! - [`protocol`]: the requests and answers, JSON lines with a protocol version.
//! - [`answers`]: answers built from the engine's snapshot.
//! - [`serve`]: the app's side; every answer comes from the snapshot and the commands the UI
//!   sends too, so the command does nothing the app cannot do.
//! - [`client`]: the command's side: connect, ask, read the answer, and a clear "PenDevo is
//!   not running".
//! - [`launcher`]: the command opens PenDevo in the tray when it is not running.
//! - [`components`]: the component and PHP extension commands, and the failures of a version
//!   PenDevo does not list.
//! - [`share`]: sharing a project on the internet and ending the share.
//!
//! The pipe is `\\.\pipe\PenDevo-<user SID>`. Only that Windows user can open it, and
//! clients on other computers are refused.

pub mod answers;
mod check;
pub mod client;
pub mod components;
mod control;
mod databases;
pub mod launcher;
pub mod owner;
pub mod parked;
pub mod projects;
pub mod protocol;
mod server;
pub mod share;
mod update;

pub use owner::PipeKeeper;
pub use server::{PipeServer, serve, serve_named};

use crate::api::Snapshot;
use crate::command_pipe::protocol::{Failure, FailureKind};

/// Returns the name of the current Windows user's command pipe.
///
/// Returns the name, or the OS error when the user's SID cannot be read.
pub fn pipe_name() -> std::io::Result<String> {
    let sid = crate::platform::windows::current_user_sid()?;
    Ok(format!("\\\\.\\pipe\\PenDevo-{sid}"))
}

/// Makes a refusal: PenDevo does not do this, and the message says what to do instead.
///
/// * `message` - what is wrong and what to do.
///
/// Returns the failure to answer with.
fn refused(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Refused, message)
}

/// Makes the failure of work that ran and failed or did not end in time.
///
/// * `message` - what went wrong and what to do.
///
/// Returns the failure to answer with.
fn failed(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Failed, message)
}

/// Returns the id of the newest notice, so later notices can be told apart.
///
/// * `snapshot` - the snapshot.
fn newest_notice(snapshot: &Snapshot) -> u64 {
    snapshot
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0)
}
