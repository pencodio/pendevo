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

use std::cell::RefCell;
use std::fs::File;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::api::Snapshot;
use crate::command_pipe::protocol::{Failure, FailureKind};

thread_local! {
    /// How the request this thread answers learns that its client has gone: the connection,
    /// or in tests a stand-in. `None` outside a request (tests that call a request directly).
    static CLIENT: RefCell<Option<ClientLink>> = const { RefCell::new(None) };
}

/// What [`client_gone`] asks.
#[derive(Clone)]
enum ClientLink {
    /// The connection of the request.
    Pipe(Arc<File>),
    /// A stand-in for tests: says whether the client has gone.
    #[cfg(test)]
    Flag(Arc<std::sync::atomic::AtomicBool>),
}

/// Ties the requests answered on this thread to their connection while it lives, so every
/// wait loop notices a client that has gone (Ctrl+C, a closed terminal) and ends its wait.
pub(super) struct ClientWatch;

impl ClientWatch {
    /// Starts watching a connection on this thread.
    ///
    /// * `pipe` - the connection.
    ///
    /// Returns the watch; the thread stops watching when it is dropped.
    pub(super) fn start(pipe: &File) -> ClientWatch {
        ClientWatch::adopt(
            pipe.try_clone()
                .ok()
                .map(|copy| ClientLink::Pipe(Arc::new(copy))),
        )
    }

    /// Watches, on a helper thread of a request, the client the request's thread watches.
    ///
    /// * `link` - what [`current_client`] gave on the request's thread.
    ///
    /// Returns the watch; the thread stops watching when it is dropped.
    fn adopt(link: Option<ClientLink>) -> ClientWatch {
        CLIENT.with(|client| *client.borrow_mut() = link);
        ClientWatch
    }

    /// Starts a watch whose client is gone once `gone` is set, for tests.
    ///
    /// * `gone` - set to say the client has gone.
    #[cfg(test)]
    pub(super) fn with_flag(gone: Arc<std::sync::atomic::AtomicBool>) -> ClientWatch {
        ClientWatch::adopt(Some(ClientLink::Flag(gone)))
    }
}

/// Returns the client this thread watches, for a helper thread to adopt.
fn current_client() -> Option<ClientLink> {
    CLIENT.with(|client| client.borrow().clone())
}

impl Drop for ClientWatch {
    fn drop(&mut self) {
        CLIENT.with(|client| *client.borrow_mut() = None);
    }
}

/// Returns whether the client of the request this thread answers has closed its end of the
/// pipe; false when no client is watched.
fn client_gone() -> bool {
    CLIENT.with(|client| match &*client.borrow() {
        Some(ClientLink::Pipe(pipe)) => crate::platform::windows::pipe_closed(pipe.as_ref()),
        #[cfg(test)]
        Some(ClientLink::Flag(gone)) => gone.load(std::sync::atomic::Ordering::SeqCst),
        None => false,
    })
}

/// Returns whether a wait has to end: its deadline has passed, or its client has gone and
/// nobody reads the answer any more. The work it waits for goes on in PenDevo either way.
///
/// * `deadline` - when the wait ends.
fn time_is_up(deadline: Instant) -> bool {
    Instant::now() >= deadline || client_gone()
}

/// The longest wait a request may ask for: 24 hours. The `pendevo` command refuses a longer
/// `--timeout`; the server cuts any longer wait a client sends to this.
pub const MAX_TIMEOUT_SECS: u64 = 24 * 60 * 60;

/// Returns when a wait of `timeout` that starts now ends.
///
/// * `timeout` - how long the request may take; a longer one than [`MAX_TIMEOUT_SECS`] is cut
///   to it, so a huge timeout from a client never overflows the clock.
fn deadline_after(timeout: Duration) -> Instant {
    deadline_from(Instant::now(), timeout)
}

/// Returns when a wait of `timeout` that started at `start` ends, cut like
/// [`deadline_after`].
///
/// * `start` - when the wait started.
/// * `timeout` - how long it may take.
fn deadline_from(start: Instant, timeout: Duration) -> Instant {
    let capped = timeout.min(Duration::from_secs(MAX_TIMEOUT_SECS));
    start.checked_add(capped).unwrap_or(start)
}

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

/// Makes the failure of work that ran and failed.
///
/// * `message` - what went wrong and what to do.
///
/// Returns the failure to answer with.
fn failed(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Failed, message)
}

/// Makes the answer of a wait that ended before the work did: the work goes on in PenDevo.
///
/// * `message` - what still runs and how to follow it.
///
/// Returns the failure to answer with.
fn still_running(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::StillRunning, message)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_timeout_is_cut_to_the_longest_wait() {
        let start = Instant::now();
        let longest = start + Duration::from_secs(MAX_TIMEOUT_SECS);
        assert_eq!(deadline_from(start, Duration::from_secs(u64::MAX)), longest);
        assert_eq!(deadline_from(start, Duration::MAX), longest);
        assert_eq!(
            deadline_from(start, Duration::from_secs(30)),
            start + Duration::from_secs(30)
        );
        assert!(deadline_after(Duration::from_secs(u64::MAX)) > start);
    }

    #[test]
    fn a_wait_ends_when_its_client_closes_the_pipe() {
        let name = format!(r"\\.\pipe\PenDevo-test-client-gone-{}", std::process::id());
        let mut listener = crate::platform::windows::listen_pipe(&name).unwrap();
        let client = crate::platform::windows::open_pipe(&name).unwrap();
        let server_end = listener.accept().unwrap();
        let far = Instant::now() + Duration::from_secs(3600);
        assert!(!time_is_up(far), "no client is watched yet");
        let watch = ClientWatch::start(&server_end);
        assert!(!client_gone());
        assert!(!time_is_up(far));
        // A helper thread of the request sees the same client.
        let link = current_client();
        let helper = std::thread::spawn(move || {
            let _watch = ClientWatch::adopt(link);
            client_gone()
        });
        assert!(!helper.join().unwrap());
        drop(client);
        assert!(client_gone());
        assert!(time_is_up(far));
        drop(watch);
        assert!(!client_gone(), "the watch ends with the request");
    }
}
