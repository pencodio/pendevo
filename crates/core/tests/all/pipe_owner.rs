//! Who serves the command pipe (roadmap 34.10, security review M10, design updates BI.1 and
//! BI.2), on test-only pipe names so the tests never meet a real PenDevo: a pipe of this
//! process stands in for another PenDevo of the same user, a pipe only SYSTEM may open for
//! one of another account, and a check against another SID for a server of another user.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::Read;
use std::sync::atomic::{AtomicU32, Ordering};

use pendevo_core::api::CommandPipeState;
use pendevo_core::command_pipe::client::{ClientError, connect_checked, connect_to};
use pendevo_core::command_pipe::owner::pipe_owner;
use pendevo_core::platform::windows::{listen_pipe, listen_pipe_only_for};

/// Returns a pipe name of its own for one test.
///
/// * `name` - a name for the test.
fn pipe(name: &str) -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!(
        "\\\\.\\pipe\\PenDevo-test-owner-{name}-{}-{number}",
        std::process::id()
    )
}

#[test]
fn no_one_serves_a_missing_pipe() {
    assert_eq!(pipe_owner(&pipe("missing")), Ok(None));
}

#[test]
fn a_pipe_of_the_same_user_is_another_pendevo_with_its_exe() {
    let name = pipe("same");
    let _listener = listen_pipe(&name).unwrap();
    let owner = pipe_owner(&name).unwrap();
    assert_eq!(
        owner,
        Some(CommandPipeState::OtherPenDevo {
            program: Some(std::env::current_exe().unwrap())
        })
    );
}

#[test]
fn a_pipe_that_refuses_this_user_is_another_account() {
    let name = pipe("foreign");
    let _listener = listen_pipe_only_for(&name, "S-1-5-18").unwrap();
    assert_eq!(
        pipe_owner(&name).unwrap(),
        Some(CommandPipeState::OtherAccount { account: None })
    );
    match connect_to(&name) {
        Err(ClientError::ForeignServer { account: None }) => {}
        other => panic!("expected a refusal, got {other:?}"),
    }
    // This PenDevo cannot serve a pipe another process created first.
    assert!(listen_pipe(&name).is_err());
}

/// The command checks the server's user before it sends anything: a server that runs as
/// another user than expected gets no byte.
#[test]
fn the_command_sends_nothing_to_a_server_of_another_user() {
    let name = pipe("other-user");
    let mut listener = listen_pipe(&name).unwrap();
    let server = std::thread::spawn(move || {
        // A client that went before the accept leaves nothing to read either.
        let Ok(mut connection) = listener.accept() else {
            return Vec::new();
        };
        let mut received = Vec::new();
        // The client goes without writing: the read ends (a broken pipe counts as the end).
        let _ = connection.read_to_end(&mut received);
        received
    });
    // This process runs as the current user, so for a check against another SID it is a
    // server of another user.
    std::thread::sleep(std::time::Duration::from_millis(200));
    let refused = connect_checked(&name, "S-1-5-21-1-2-3-500");
    let account = match refused {
        Err(ClientError::ForeignServer { account }) => account,
        other => panic!("expected a refusal, got {other:?}"),
    };
    // The real server user's name is known, so the message names it.
    let account = account.expect("the account name of this process's user");
    assert!(account.contains('\\'), "{account}");
    let message = ClientError::ForeignServer {
        account: Some(account.clone()),
    }
    .to_string();
    assert_eq!(
        message,
        format!(
            "Another Windows account ({account}) serves the pipe the pendevo command uses, not your PenDevo. Nothing was sent. Sign that account out or restart Windows, then start PenDevo again."
        )
    );
    assert!(server.join().unwrap().is_empty(), "the server got bytes");
}
