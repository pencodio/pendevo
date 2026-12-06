//! Roadmap 36.6: an older PHP build from windows.php.net's archive folder, pinned by the catalog
//! tool with a SHA-256 PenDevo computed (`sha256_source` "pendevo"), installs from the built-in
//! catalog through the engine (Install component) and runs: `php -v` names the version.
//!
//! PHP 5.6 is built with Visual C++ 2012 (VC11); without its runtime the test stops early with a
//! message saying so. Run with
//! `cargo test -p pendevo-core --test all real_php_archive:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pendevo_core::api::{Command, TaskKind, TaskState};
use pendevo_core::builds::Arch;
use pendevo_core::builds::vcruntime::{is_installed, runtime_of_toolset};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::engine;
use pendevo_core::paths::Paths;

/// The archived build the test installs.
const VERSION: &str = "5.6.40";

#[test]
#[ignore = "downloads PHP 5.6.40 (about 23 MB) from windows.php.net; run with --ignored"]
fn php_5_6_from_the_archive_installs_through_the_engine_and_runs() {
    let catalog = Catalog::built_in().unwrap();
    let release = catalog
        .find_build(ComponentKind::Php, VERSION, Arch::X64)
        .unwrap_or_else(|| panic!("PHP {VERSION} is not in the built-in catalog"))
        .clone();
    assert_eq!(release.sha256_source.as_deref(), Some("pendevo"));
    assert!(
        release.urls[0].contains("/releases/archives/"),
        "{:?}",
        release.urls
    );

    let runtime = runtime_of_toolset("VC11").unwrap();
    if !is_installed(runtime, Arch::X64) {
        println!(
            "SKIPPED: PHP {VERSION} needs the {} (x64), which is not installed; install it from {} and run again",
            runtime.label(),
            runtime.redistributable()
        );
        return;
    }

    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-php-archive");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let paths = Paths::at(&root);
    let core = engine::start(paths.clone(), Arc::new(|| {})).unwrap();
    core.send(Command::Install {
        kind: ComponentKind::Php,
        version: VERSION.to_owned(),
        arch: Arch::X64,
    });

    let started = Instant::now();
    let state = loop {
        let snapshot = core.snapshot();
        let task = snapshot
            .tasks
            .iter()
            .find(|task| matches!(task.kind, TaskKind::Install { .. }));
        if let Some(task) = task
            && task.state != TaskState::Running
        {
            break task.state.clone();
        }
        assert!(
            started.elapsed() < Duration::from_secs(600),
            "the install did not end within ten minutes"
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(
        state,
        TaskState::Done,
        "the install of PHP {VERSION} failed"
    );

    let folder = component_dir(&paths.bin(), ComponentKind::Php, VERSION);
    let output = std::process::Command::new(folder.join("php.exe"))
        .arg("-v")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    println!("{text}");
    assert!(output.status.success(), "php -v failed: {output:?}");
    assert!(text.starts_with(&format!("PHP {VERSION} ")), "{text}");
}
