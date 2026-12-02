//! Milestone 13 with the real PostgreSQL builds from EDB.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test real_postgres -- --ignored --nocapture`.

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
#[ignore = "downloads every PostgreSQL series (about 1.9 GB) unless they are cached"]
fn every_series_installs_without_pgadmin() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let releases = catalog.releases(ComponentKind::Postgresql);
    assert_eq!(releases.len(), 5);
    for release in &releases {
        ensure_installed(&paths, release);
    }
    let builds = list_builds(&paths.bin(), ComponentKind::Postgresql);
    for release in &releases {
        let build = builds
            .iter()
            .find(|build| build.manifest.version == release.version)
            .unwrap_or_else(|| panic!("PostgreSQL {} is not listed", release.version));
        assert!(build.folder.join("bin").join("postgres.exe").is_file());
        assert!(build.folder.join("share").is_dir());
        for skipped in ["pgAdmin 4", "StackBuilder", "doc"] {
            assert!(
                !build.folder.join(skipped).exists(),
                "{skipped} was unpacked for {}",
                release.version
            );
        }
    }
}
