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
//! - `http_check`: whether a started project answers HTTP, so `start` ends only then.
//!
//! The pipe is `\\.\pipe\PenDevo-<user SID>`. Only that Windows user can open it, and
//! clients on other computers are refused.

pub mod answers;
pub mod client;
pub mod components;
mod control;
mod databases;
mod http_check;
pub mod launcher;
pub mod projects;
pub mod protocol;
mod server;
pub mod share;

pub use server::{PipeServer, serve, serve_named};

/// Returns the name of the current Windows user's command pipe.
///
/// Returns the name, or the OS error when the user's SID cannot be read.
pub fn pipe_name() -> std::io::Result<String> {
    let sid = crate::platform::windows::current_user_sid()?;
    Ok(format!("\\\\.\\pipe\\PenDevo-{sid}"))
}
