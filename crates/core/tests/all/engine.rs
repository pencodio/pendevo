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

use pendevo_core::api::{
    Command, CoreHandle, ImportSource, NoticeLevel, OpenTarget, Snapshot, TaskKind, TaskState,
};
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
fn a_refused_import_ends_as_a_failed_task_with_the_reason() {
    let (core, _) = start_engine("import-refused");
    wait_for(&core, |snapshot| snapshot.version >= 1);
    core.send(Command::ImportDatabase {
        instance: "mysql-84".to_owned(),
        database: "shop".to_owned(),
        source: ImportSource::File(PathBuf::from("C:\\dumps\\shop.sql")),
        backup_first: true,
        drop_tables: true,
    });
    let snapshot = wait_for(&core, |snapshot| {
        snapshot
            .tasks
            .iter()
            .any(|task| matches!(task.kind, TaskKind::Import { .. }))
    });
    let task = snapshot
        .tasks
        .iter()
        .find(|task| matches!(task.kind, TaskKind::Import { .. }))
        .unwrap();
    assert_eq!(
        task.state,
        TaskState::Failed {
            message: "There is no instance named mysql-84.".to_owned()
        }
    );
}

#[test]
fn files_left_by_unfinished_database_tasks_are_deleted_at_start() {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("engine-leftovers-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let run = root.join("data").join("run");
    let backups = root.join("data").join("backups").join("mysql-84");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::create_dir_all(&backups).unwrap();
    let leftover = run.join("mysql-84-sql-1-1.sql");
    let partial = backups.join("shop-2026-12-03-0905.sql.gz.part");
    let backup = backups.join("shop-2026-12-03-0904.sql.gz");
    for path in [&leftover, &partial, &backup] {
        std::fs::write(path, "x").unwrap();
    }
    let core = engine::start(Paths::at(&root), Arc::new(|| {})).unwrap();
    wait_for(&core, |snapshot| snapshot.version >= 1);
    assert!(!leftover.exists());
    assert!(!partial.exists());
    assert!(backup.exists());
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

#[test]
fn versions_saved_in_settings_are_rewritten_to_build_ids() {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "engine-repin-settings-{}-{number}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    // An Nginx build with its manifest, and settings from an older PenDevo that name it by
    // version, plus a PHP version that is not installed.
    let folder = data.join("bin").join("nginx").join("nginx-1.30.8");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("nginx.exe"), "fake").unwrap();
    std::fs::write(
        folder.join("pendevo.json"),
        r#"{"id": "nginx-1a2b3c4d", "component": "nginx", "version": "1.30.8", "arch": "x64",
            "source": "install", "version_source": "run", "added_at": 0}"#,
    )
    .unwrap();
    std::fs::write(
        data.join("settings.json"),
        r#"{"defaults": {"nginx": "1.30.8", "php": "8.4.15"}, "proxy": {"nginx": "1.30.8"}}"#,
    )
    .unwrap();

    let core = engine::start(Paths::at(&root), Arc::new(|| {})).unwrap();
    let snapshot = wait_for(&core, |snapshot| {
        snapshot.settings.defaults.nginx.as_deref() == Some("nginx-1a2b3c4d")
    });
    assert_eq!(
        snapshot.settings.proxy.nginx.as_deref(),
        Some("nginx-1a2b3c4d")
    );
    // Nothing is installed for PHP 8.4.15: the version stays, and New project falls back.
    assert_eq!(snapshot.settings.defaults.php.as_deref(), Some("8.4.15"));
    assert_eq!(snapshot.proxy.version.as_deref(), Some("1.30.8"));
    let text = std::fs::read_to_string(data.join("settings.json")).unwrap();
    assert!(text.contains("nginx-1a2b3c4d"), "{text}");
}
