//! Milestone 14 with the real `cloudflared` from GitHub: it installs and reports its version.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test real_share -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Mutex;

use pendevo_core::builds::list_builds;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::paths::Paths;

mod common;

use common::{ensure_installed, root};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "downloads cloudflared (55 MB) unless it is cached"]
fn cloudflared_installs_and_reports_its_version() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let releases = catalog.releases(ComponentKind::Cloudflared);
    assert_eq!(releases.len(), 1);
    ensure_installed(&paths, releases[0]);
    let builds = list_builds(&paths.bin(), ComponentKind::Cloudflared);
    let build = builds
        .iter()
        .find(|build| build.manifest.version == releases[0].version)
        .unwrap_or_else(|| panic!("cloudflared {} is not listed", releases[0].version));
    let program = build.folder.join("cloudflared.exe");
    assert!(program.is_file());
    let output = std::process::Command::new(&program)
        .arg("--version")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains(&releases[0].version),
        "cloudflared --version printed: {text}"
    );
}
