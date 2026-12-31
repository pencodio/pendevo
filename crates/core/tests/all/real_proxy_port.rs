//! A new Web proxy port saved in Settings while a real Nginx runs: the proxy moves to it, the
//! old port closes, and a port another program holds is refused with the proxy left running.
//!
//! Run with `cargo test -p pendevo-core --test all real_proxy_port:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use pendevo_core::api::{Command, CoreHandle, ProcessState, Save, Snapshot};
use pendevo_core::ports::{Port, is_free};
use pendevo_core::settings::Settings;

use crate::common::{http_get, setup, wait_for_snapshot};

const FIRST_PORT: Port = Port(18490);
const SECOND_PORT: Port = Port(18491);

fn proxy_runs(snapshot: &Snapshot) -> bool {
    snapshot.proxy.state == ProcessState::Running && !snapshot.proxy.busy
}

/// Saves a Web proxy port as Settings does and waits for the outcome.
///
/// Returns whether it was saved.
fn save_port(core: &CoreHandle, port: Port) -> bool {
    let mut settings = core.snapshot().settings.clone();
    settings.proxy.port = port;
    let save = Save::new(settings, None);
    let request = save.request;
    core.send(Command::SaveSettings(save));
    let outcome = |snapshot: &Snapshot| {
        snapshot
            .saves
            .iter()
            .find(|outcome| outcome.request == request)
            .map(|outcome| outcome.saved)
    };
    wait_for_snapshot(
        core,
        "the outcome of the save",
        Duration::from_secs(10),
        &|snapshot| outcome(snapshot).is_some(),
    );
    outcome(&core.snapshot()).unwrap()
}

#[test]
#[ignore = "downloads PHP, Apache and Nginx unless they are cached"]
fn a_running_proxy_moves_to_the_saved_port_and_stays_when_it_is_taken() {
    let paths = setup(&[]).paths;
    let before = Settings::load(paths.data()).unwrap();
    let mut settings = before.clone();
    settings.proxy.port = FIRST_PORT;
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();
    let core = pendevo_core::engine::start(paths.clone(), Arc::new(|| {})).unwrap();

    core.send(Command::StartProxy);
    wait_for_snapshot(&core, "the proxy", Duration::from_secs(60), &proxy_runs);
    assert!(http_get(FIRST_PORT, "localhost", "/").is_some());

    assert!(save_port(&core, SECOND_PORT));
    wait_for_snapshot(
        &core,
        "the proxy on its new port",
        Duration::from_secs(60),
        &|snapshot| proxy_runs(snapshot) && !is_free(SECOND_PORT),
    );
    assert!(http_get(SECOND_PORT, "localhost", "/").is_some());
    assert!(is_free(FIRST_PORT), "the old port is still open");

    let _other_program = TcpListener::bind(("127.0.0.1", FIRST_PORT.0)).unwrap();
    assert!(!save_port(&core, FIRST_PORT), "a taken port was saved");
    assert!(proxy_runs(&core.snapshot()));
    assert!(http_get(SECOND_PORT, "localhost", "/").is_some());

    core.send(Command::StopProxy);
    wait_for_snapshot(
        &core,
        "the stopped proxy",
        Duration::from_secs(30),
        &|snapshot| snapshot.proxy.state == ProcessState::Stopped && !snapshot.proxy.busy,
    );
    drop(core);
    before.save(paths.data()).unwrap();
}
