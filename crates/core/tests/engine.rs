//! Engine tests on an empty data folder: no components are installed, so nothing really
//! starts, but commands, notices, settings and the close sequence can be checked.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use pendevo_core::api::{Command, CoreHandle, NoticeLevel, OpenTarget, Snapshot};
use pendevo_core::engine;
use pendevo_core::paths::Paths;
use pendevo_core::terminal_path::PathSlot;

/// Starts an engine on a fresh, empty root folder.
///
/// * `name` - a name for the folder.
///
/// Returns the handle and the root folder.
fn start_engine(name: &str) -> (CoreHandle, PathBuf) {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("engine-{name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let core = engine::start(Paths::at(&root), Arc::new(|| {})).unwrap();
    (core, root)
}

/// Waits until a snapshot passes a check.
///
/// * `core` - the engine.
/// * `check` - what the snapshot must show.
///
/// Returns the first snapshot that passes; panics after five seconds.
fn wait_for(core: &CoreHandle, check: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
    let started = Instant::now();
    loop {
        let snapshot = core.snapshot();
        if check(&snapshot) {
            return snapshot;
        }
        if started.elapsed() > Duration::from_secs(5) {
            panic!("the engine never published the expected snapshot");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn first_snapshot_shows_the_folders() {
    let (core, root) = start_engine("folders");
    let snapshot = wait_for(&core, |snapshot| snapshot.version >= 1);
    assert_eq!(snapshot.folders.root, root);
    assert!(snapshot.projects.is_empty());
    assert!(snapshot.instances.is_empty());
    assert!(root.join("data").join("run").is_dir());
    assert!(root.join("data").join("databases").is_dir());
    assert!(root.join("data").join("downloads").is_dir());
}

#[test]
fn saved_settings_reach_the_snapshot_and_the_file() {
    let (core, root) = start_engine("settings");
    let mut settings = core.snapshot().settings.clone();
    settings.max_log_size_mb = 7;
    core.send(Command::SaveSettings(Box::new(settings)));
    wait_for(&core, |snapshot| snapshot.settings.max_log_size_mb == 7);
    let text = std::fs::read_to_string(root.join("data").join("settings.json")).unwrap();
    assert!(text.contains("\"max_log_size_mb\": 7"));
}

#[test]
fn starting_the_proxy_without_nginx_says_what_is_missing() {
    let (core, _) = start_engine("proxy");
    core.send(Command::StartProxy);
    let snapshot = wait_for(&core, |snapshot| !snapshot.notices.is_empty());
    let notice = snapshot.notices.last().unwrap();
    assert_eq!(notice.level, NoticeLevel::Error);
    assert!(notice.text.contains("Nginx"), "{}", notice.text);
}

#[test]
fn only_web_addresses_open_in_the_browser() {
    let (core, _) = start_engine("open");
    core.send(Command::Open(OpenTarget::Url(
        "file:///C:/Windows".to_owned(),
    )));
    let snapshot = wait_for(&core, |snapshot| !snapshot.notices.is_empty());
    assert!(snapshot.notices[0].text.contains("not a web address"));
}

#[test]
fn closing_with_nothing_running_finishes_at_once() {
    let (core, _) = start_engine("closing");
    core.send(Command::StopAllForExit);
    let snapshot = wait_for(&core, |snapshot| {
        snapshot
            .closing
            .as_ref()
            .is_some_and(|closing| closing.done)
    });
    assert!(snapshot.closing.as_ref().unwrap().waiting_for.is_empty());
}

#[test]
fn the_terminal_path_page_lists_every_slot() {
    let (core, root) = start_engine("terminal-path");
    let snapshot = wait_for(&core, |snapshot| snapshot.version >= 1);
    let view = &snapshot.terminal_path;
    assert_eq!(view.slots.len(), PathSlot::ALL.len());
    assert!(
        view.slots
            .iter()
            .all(|row| row.chosen.is_none() && row.choices.is_empty())
    );
    assert_eq!(view.folder, root.join("data").join("path"));
}

#[test]
fn a_build_that_is_not_installed_cannot_go_on_the_terminal_path() {
    let (core, _) = start_engine("terminal-path-missing");
    core.send(Command::SetPathSlot {
        slot: PathSlot::Php,
        build: Some("php-00000000".to_owned()),
    });
    let snapshot = wait_for(&core, |snapshot| !snapshot.notices.is_empty());
    let notice = snapshot.notices.last().unwrap();
    assert_eq!(notice.level, NoticeLevel::Error);
    assert!(notice.text.contains("not installed"), "{}", notice.text);
    assert!(snapshot.settings.terminal_path.is_empty());
}

#[test]
fn a_settings_save_never_changes_the_terminal_path() {
    let (core, _) = start_engine("terminal-path-settings");
    let mut settings = core.snapshot().settings.clone();
    settings.max_log_size_mb = 9;
    settings
        .terminal_path
        .insert(PathSlot::Node, "node-00000000".to_owned());
    core.send(Command::SaveSettings(Box::new(settings)));
    let snapshot = wait_for(&core, |snapshot| snapshot.settings.max_log_size_mb == 9);
    assert!(snapshot.settings.terminal_path.is_empty());
}
