//! Who serves the command pipe (security review M10, design updates BI.1 and BI.2).
//!
//! The pipe's name, `\\.\pipe\PenDevo-<SID>`, can be guessed, so another Windows account can
//! create it before PenDevo starts. The `pendevo` command therefore checks that the process
//! serving the pipe runs as the same user before it sends anything ([`server_is_own`]), and
//! the app, when it cannot create the pipe, finds out who holds it ([`pipe_owner`]) and keeps
//! trying when asked ([`PipeKeeper`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::api::{CommandPipeState, CoreHandle};
use crate::command_pipe::server::{PipeServer, serve_named};
use crate::platform::windows::{
    account_name, current_user_sid, open_pipe, pipe_server_process, process_image_path,
    process_user_sid,
};
use crate::sync::lock;

/// Windows' "all pipe instances are busy".
const ERROR_PIPE_BUSY: i32 = 231;

/// How long the owner check waits for a free pipe instance.
const BUSY_WAIT: Duration = Duration::from_secs(2);

/// Works out who holds the pipe from what Windows said about its server process.
///
/// * `own_sid` - the current user's SID.
/// * `server_sid` - the SID of the server's user, or `None` when it cannot be read (which
///   happens for a process of another account).
/// * `account` - the server user's account name, when known.
/// * `program` - the server's exe, when it can be read.
///
/// Returns the state to show: another PenDevo of the same user, or another account.
pub fn owner_from(
    own_sid: &str,
    server_sid: Option<&str>,
    account: Option<String>,
    program: Option<PathBuf>,
) -> CommandPipeState {
    match server_sid {
        Some(sid) if sid.eq_ignore_ascii_case(own_sid) => {
            CommandPipeState::OtherPenDevo { program }
        }
        _ => CommandPipeState::OtherAccount { account },
    }
}

/// Checks that the process serving an opened pipe runs as the expected user, before anything
/// is sent on it.
///
/// * `pipe` - the client end of the pipe.
/// * `own_sid` - the SID the server must run as: the current user's.
///
/// Returns `Ok(())` for the same user, or the other account's name (`None` when unknown).
pub fn server_is_own(pipe: &std::fs::File, own_sid: &str) -> Result<(), Option<String>> {
    let Ok(pid) = pipe_server_process(pipe) else {
        return Err(None);
    };
    match process_user_sid(pid) {
        Ok(sid) if sid.eq_ignore_ascii_case(own_sid) => Ok(()),
        Ok(sid) => Err(account_name(&sid)),
        Err(_) => Err(None),
    }
}

/// Finds out who holds a pipe this process could not create.
///
/// * `name` - the pipe name.
///
/// Returns the holder, or `None` when no one serves the pipe (it is gone now, so creating it
/// may work), or the reason when it cannot be told.
pub fn pipe_owner(name: &str) -> Result<Option<CommandPipeState>, String> {
    let own_sid = current_user_sid().map_err(|error| error.to_string())?;
    let started = Instant::now();
    let pipe = loop {
        match open_pipe(name) {
            Ok(pipe) => break pipe,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            // Our own pipes let only this user in: a pipe that refuses us is another account's.
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return Ok(Some(CommandPipeState::OtherAccount { account: None }));
            }
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    && started.elapsed() < BUSY_WAIT =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    let Ok(pid) = pipe_server_process(&pipe) else {
        return Ok(Some(CommandPipeState::OtherAccount { account: None }));
    };
    let server_sid = process_user_sid(pid).ok();
    let account = server_sid.as_deref().and_then(account_name);
    let program = process_image_path(pid).ok();
    Ok(Some(owner_from(
        &own_sid,
        server_sid.as_deref(),
        account,
        program,
    )))
}

/// Keeps the app's side of the command pipe: serves it when it can, remembers who holds it
/// when it cannot, and tries again when asked (Try again, and each time the Terminal PATH
/// page opens). The app makes one at start and stops it as it closes; the engine keeps a copy
/// for the retries.
#[derive(Debug)]
pub struct PipeKeeper {
    name: String,
    core: CoreHandle,
    inner: Mutex<KeeperInner>,
}

/// The keeper's changing part.
#[derive(Debug)]
struct KeeperInner {
    server: Option<PipeServer>,
    state: CommandPipeState,
    stopped: bool,
}

impl PipeKeeper {
    /// Serves the current user's command pipe for the running app.
    ///
    /// * `core` - the handle to the engine.
    ///
    /// Returns the keeper, whatever the first try gave.
    pub fn start(core: CoreHandle) -> Arc<PipeKeeper> {
        match super::pipe_name() {
            Ok(name) => PipeKeeper::start_named(&name, core),
            Err(error) => Arc::new(PipeKeeper {
                name: String::new(),
                core,
                inner: Mutex::new(KeeperInner {
                    server: None,
                    state: CommandPipeState::Failed(error.to_string()),
                    stopped: false,
                }),
            }),
        }
    }

    /// Serves a pipe of the given name, so tests never meet a real PenDevo.
    ///
    /// * `name` - the pipe name.
    /// * `core` - the handle to the engine.
    ///
    /// Returns the keeper, whatever the first try gave.
    pub fn start_named(name: &str, core: CoreHandle) -> Arc<PipeKeeper> {
        let keeper = Arc::new(PipeKeeper {
            name: name.to_owned(),
            core,
            inner: Mutex::new(KeeperInner {
                server: None,
                state: CommandPipeState::NotStarted,
                stopped: false,
            }),
        });
        keeper.try_serve();
        keeper
    }

    /// Returns the state now.
    pub fn state(&self) -> CommandPipeState {
        lock(&self.inner).state.clone()
    }

    /// Tries to serve the pipe again, unless it is served already or the keeper was stopped.
    ///
    /// Returns the new state.
    pub fn try_serve(&self) -> CommandPipeState {
        let mut inner = lock(&self.inner);
        if inner.stopped || inner.server.is_some() || self.name.is_empty() {
            return inner.state.clone();
        }
        // The holder may close the pipe between the failed create and the check, so a pipe
        // found gone is tried once more.
        for _ in 0..2 {
            match serve_named(&self.name, self.core.clone()) {
                Ok(server) => {
                    inner.server = Some(server);
                    inner.state = CommandPipeState::Serving;
                    return inner.state.clone();
                }
                Err(error) => match pipe_owner(&self.name) {
                    Ok(None) => {
                        inner.state = CommandPipeState::Failed(error.to_string());
                    }
                    Ok(Some(owner)) => {
                        inner.state = owner;
                        break;
                    }
                    Err(reason) => {
                        inner.state = CommandPipeState::Failed(format!("{error} ({reason})"));
                        break;
                    }
                },
            }
        }
        crate::applog::info(&format!(
            "The pendevo command cannot reach this PenDevo: {:?}",
            inner.state
        ));
        inner.state.clone()
    }

    /// Stops serving the pipe; later tries do nothing. The app calls it as it closes, before
    /// a new version starts.
    pub fn stop(&self) {
        let mut inner = lock(&self.inner);
        inner.stopped = true;
        inner.server = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_is_told_by_the_server_user() {
        let own = "S-1-5-21-1-2-3-1001";
        assert_eq!(
            owner_from(
                own,
                Some(own),
                Some("PC\\me".to_owned()),
                Some(PathBuf::from("E:\\Tools\\PenDevo\\pendevo.exe"))
            ),
            CommandPipeState::OtherPenDevo {
                program: Some(PathBuf::from("E:\\Tools\\PenDevo\\pendevo.exe"))
            }
        );
        assert_eq!(
            owner_from(
                own,
                Some("S-1-5-21-1-2-3-1002"),
                Some("PC\\guest".to_owned()),
                None
            ),
            CommandPipeState::OtherAccount {
                account: Some("PC\\guest".to_owned())
            }
        );
        // A server whose user cannot be read is never trusted.
        assert_eq!(
            owner_from(own, None, None, None),
            CommandPipeState::OtherAccount { account: None }
        );
    }
}
