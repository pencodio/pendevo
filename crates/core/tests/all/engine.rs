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
        trial_load: true,
        user: None,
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
    core.send(Command::SaveSettings(pendevo_core::api::Save::new(
        settings, None,
    )));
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
fn the_pendevo_command_cannot_be_turned_on_without_the_cli() {
    let (core, root) = start_engine("pendevo-command-missing");
    let snapshot = wait_for(&core, |snapshot| snapshot.version >= 1);
    let command = &snapshot.terminal_path.command;
    assert!(!command.on, "off by default");
    // The test exe has no pendevo-cli.exe next to it.
    assert!(!command.cli_found);
    core.send(Command::SetPendevoCommand(true));
    let snapshot = wait_for(&core, |snapshot| !snapshot.notices.is_empty());
    let notice = snapshot.notices.last().unwrap();
    assert_eq!(notice.level, NoticeLevel::Error);
    assert!(notice.text.contains("pendevo-cli.exe"), "{}", notice.text);
    assert!(!snapshot.settings.pendevo_command);
    assert!(!root.join("data\\path\\pendevo").exists());
}

#[test]
fn the_pendevo_command_row_sees_the_cli_next_to_the_app() {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "engine-pendevo-command-{}-{number}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("pendevo-cli.exe"), "cli").unwrap();
    let app = root.join("pendevo.exe");
    let core = engine::start_as(Paths::at(&root), Arc::new(|| {}), Some(app)).unwrap();
    let snapshot = wait_for(&core, |snapshot| snapshot.terminal_path.command.cli_found);
    let command = &snapshot.terminal_path.command;
    assert!(!command.on);
    assert_eq!(command.cli, root.join("pendevo-cli.exe"));
    // Nothing is copied while the row is off.
    assert!(!root.join("data\\path\\pendevo").exists());
}

#[test]
fn a_settings_save_never_changes_the_pendevo_command() {
    let (core, _) = start_engine("pendevo-command-settings");
    let mut settings = core.snapshot().settings.clone();
    settings.max_log_size_mb = 8;
    settings.pendevo_command = true;
    core.send(Command::SaveSettings(pendevo_core::api::Save::new(
        settings, None,
    )));
    let snapshot = wait_for(&core, |snapshot| snapshot.settings.max_log_size_mb == 8);
    assert!(!snapshot.settings.pendevo_command);
}

#[test]
fn a_settings_save_never_changes_the_terminal_path() {
    let (core, _) = start_engine("terminal-path-settings");
    let mut settings = core.snapshot().settings.clone();
    settings.max_log_size_mb = 9;
    settings
        .terminal_path
        .insert(PathSlot::Node, "node-00000000".to_owned());
    core.send(Command::SaveSettings(pendevo_core::api::Save::new(
        settings, None,
    )));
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

/// A server that accepts connections and never answers: a download from it runs until it is
/// cancelled.
///
/// Returns its port.
fn silent_server() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            held.push(stream);
        }
    });
    port
}

/// A catalog release whose download comes from a local port.
///
/// * `kind` - the component.
/// * `version` - its version.
/// * `arch` - the processor of the build.
/// * `port` - where the download is.
fn local_release(
    kind: pendevo_core::catalog::ComponentKind,
    version: &str,
    arch: pendevo_core::builds::Arch,
    port: u16,
) -> pendevo_core::catalog::Release {
    pendevo_core::catalog::Release {
        kind,
        version: version.to_owned(),
        build: arch.label().to_owned(),
        urls: vec![format!(
            "https://127.0.0.1:{port}/{}-{version}-{}.zip",
            kind.folder_name(),
            arch.label()
        )],
        sha256: Some("0".repeat(64)),
        sha256_source: None,
        sha1: None,
        archived: false,
        arch,
        size: None,
        archive: pendevo_core::catalog::ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts: false,
        end_of_life_mark: false,
        support_until: None,
        note: None,
    }
}

/// Starts an engine on a fresh root folder whose catalog holds the given releases.
///
/// * `name` - a name for the folder.
/// * `releases` - the catalog's extra releases.
fn start_engine_with_catalog(
    name: &str,
    releases: &[pendevo_core::catalog::Release],
) -> CoreHandle {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("engine-{name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let paths = Paths::at(&root);
    paths.create_folders().unwrap();
    // The releases go in the user's extra file: the cache keeps only components that Check
    // for new versions reads, and these tests also install MySQL.
    pendevo_core::catalog::save_cache(paths.data(), releases, Some(1_796_083_200)).unwrap();
    std::fs::rename(
        paths.data().join(pendevo_core::catalog::CACHE_FILE),
        paths.data().join(pendevo_core::catalog::EXTRA_FILE),
    )
    .unwrap();
    let core = engine::start(paths, Arc::new(|| {})).unwrap();
    wait_for(&core, |snapshot| snapshot.version >= 1);
    core
}

/// Waits up to twenty seconds until a snapshot passes a check.
///
/// * `core` - the engine.
/// * `check` - what the snapshot must show.
fn wait_long(core: &CoreHandle, check: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
    let started = Instant::now();
    loop {
        let snapshot = core.snapshot();
        if check(&snapshot) {
            return snapshot;
        }
        if started.elapsed() > Duration::from_secs(20) {
            panic!("the engine never published the expected snapshot");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Install the basics (1.1h) sends Install and AddInstance for MySQL together: a Cancel of the
/// download removes the instance that waited for it, so Retry can add it again.
#[test]
fn a_cancelled_mysql_download_removes_the_instance_that_waited_for_it() {
    use pendevo_core::builds::Arch;
    use pendevo_core::catalog::ComponentKind;
    use pendevo_core::databases::instance::Engine;
    let port = silent_server();
    let release = local_release(ComponentKind::Mysql, "8.4.99", Arch::X64, port);
    let core = start_engine_with_catalog("waiting-instance", &[release]);
    let send_install_and_instance = || {
        core.send(Command::Install {
            kind: ComponentKind::Mysql,
            version: "8.4.99".to_owned(),
            arch: Arch::X64,
        });
        core.send(Command::AddInstance {
            engine: Engine::Mysql,
            name: "mysql-8.4".to_owned(),
            version: "8.4.99".to_owned(),
            port: Some(pendevo_core::ports::Port(3307)),
            start_on_open: false,
        });
    };
    let running_task = |snapshot: &Snapshot| {
        snapshot
            .tasks
            .iter()
            .find(|task| {
                task.state == TaskState::Running && matches!(task.kind, TaskKind::Install { .. })
            })
            .map(|task| task.id)
    };
    let has_instance = |snapshot: &Snapshot| {
        snapshot
            .instances
            .iter()
            .any(|view| view.instance.name == "mysql-8.4")
    };
    for _ in 0..2 {
        send_install_and_instance();
        let snapshot = wait_for(&core, |snapshot| {
            running_task(snapshot).is_some() && has_instance(snapshot)
        });
        core.send(Command::CancelTask(running_task(&snapshot).unwrap()));
        let snapshot = wait_long(&core, |snapshot| {
            running_task(snapshot).is_none() && !has_instance(snapshot)
        });
        // Retry adds the instance again instead of saying it already exists.
        assert!(
            !snapshot
                .notices
                .iter()
                .any(|notice| notice.text.contains("already exists")),
            "{:?}",
            snapshot.notices
        );
    }
}

/// Closing PenDevo during a download cancels it and ends only after the download has ended.
#[test]
fn closing_cancels_a_running_download_and_ends_after_it() {
    use pendevo_core::builds::Arch;
    use pendevo_core::catalog::ComponentKind;
    let port = silent_server();
    let release = local_release(ComponentKind::Php, "8.4.99", Arch::X64, port);
    let core = start_engine_with_catalog("closing-download", &[release]);
    core.send(Command::Install {
        kind: ComponentKind::Php,
        version: "8.4.99".to_owned(),
        arch: Arch::X64,
    });
    let running = |snapshot: &Snapshot| {
        snapshot
            .tasks
            .iter()
            .any(|task| task.state == TaskState::Running)
    };
    wait_for(&core, running);
    core.send(Command::StopAllForExit);
    let snapshot = wait_long(&core, |snapshot| {
        snapshot
            .closing
            .as_ref()
            .is_some_and(|closing| closing.done)
    });
    assert!(!running(&snapshot), "the closing ended before the download");
    let task = snapshot
        .tasks
        .iter()
        .find(|task| matches!(task.kind, TaskKind::Install { .. }))
        .unwrap();
    assert_eq!(task.state, TaskState::Cancelled);
}

/// The x64 and x86 builds of one version are two downloads, each with its own task.
#[test]
fn the_x64_and_x86_builds_of_one_version_download_as_two_tasks() {
    use pendevo_core::builds::Arch;
    use pendevo_core::catalog::ComponentKind;
    let port = silent_server();
    let releases = [
        local_release(ComponentKind::Php, "8.4.99", Arch::X64, port),
        local_release(ComponentKind::Php, "8.4.99", Arch::X86, port),
    ];
    let core = start_engine_with_catalog("two-arches", &releases);
    for arch in [Arch::X64, Arch::X86] {
        core.send(Command::Install {
            kind: ComponentKind::Php,
            version: "8.4.99".to_owned(),
            arch,
        });
    }
    let installs = |snapshot: &Snapshot| -> Vec<(u64, Arch)> {
        let mut list = Vec::new();
        for task in &snapshot.tasks {
            if let TaskKind::Install { arch, .. } = &task.kind
                && task.state == TaskState::Running
            {
                list.push((task.id, *arch));
            }
        }
        list
    };
    let snapshot = wait_for(&core, |snapshot| installs(snapshot).len() == 2);
    let running = installs(&snapshot);
    assert!(running.iter().any(|(_, arch)| *arch == Arch::X64));
    assert!(running.iter().any(|(_, arch)| *arch == Arch::X86));
    for (id, _) in running {
        core.send(Command::CancelTask(id));
    }
    wait_long(&core, |snapshot| installs(snapshot).is_empty());
}
