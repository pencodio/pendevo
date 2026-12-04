//! Roadmap step 18.2 for real: the newest Meilisearch of the built-in catalog downloads from
//! GitHub, passes its SHA-256 check, lands as one program in `bin\meilisearch\meilisearch-<version>`,
//! prints its version, and PenDevo recognises the build when it scans `bin`.
//!
//! Meilisearch (about 353 MB) is downloaded once into `target\tmp\real-config`. Run with
//! `cargo test -p pendevo-core --test all real_meilisearch:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::time::{Duration, Instant};

use pendevo_core::builds::detect::{Detector, Health, SystemDetector};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::verify::sha256_file;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::paths::Paths;

use crate::common::{ensure_installed, release, root, run_program};

#[test]
#[ignore = "downloads Meilisearch (about 353 MB)"]
fn the_newest_meilisearch_installs_as_one_program_and_runs() {
    let catalog = Catalog::built_in().unwrap();
    let meilisearch = release(&catalog, ComponentKind::Meilisearch, "");
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let started = Instant::now();
    ensure_installed(&paths, &meilisearch);
    println!(
        "Meilisearch {} ready in {:.0} s",
        meilisearch.version,
        started.elapsed().as_secs_f32()
    );

    let folder = component_dir(
        &paths.bin(),
        ComponentKind::Meilisearch,
        &meilisearch.version,
    );
    println!("installed in {}", folder.display());
    assert_eq!(
        folder.file_name().unwrap().to_string_lossy(),
        format!("meilisearch-{}", meilisearch.version)
    );
    let program = folder.join("meilisearch.exe");
    assert!(program.is_file(), "meilisearch.exe is missing");

    // The program in place is the file GitHub published, byte for byte.
    let expected = meilisearch.sha256.clone().unwrap();
    assert_eq!(sha256_file(&program).unwrap(), expected);
    assert_eq!(
        std::fs::metadata(&program).unwrap().len(),
        meilisearch.size.unwrap()
    );

    let work = paths.run().join("real-meilisearch");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let (code, output) = run_program(
        &program,
        &["--version"],
        &work,
        &[],
        Duration::from_secs(60),
    );
    println!("> meilisearch --version\n{}", output.trim_end());
    assert_eq!(code, 0, "{output}");
    assert!(
        output.contains(&format!("meilisearch {}", meilisearch.version)),
        "{output}"
    );

    // PenDevo recognises the build when it scans bin.
    let detector = SystemDetector { work_dir: work };
    let detection = detector.detect(ComponentKind::Meilisearch, &folder, None);
    println!("{detection:?}");
    assert_eq!(detection.health, Health::Ready);
    assert_eq!(
        detection.version.as_deref(),
        Some(meilisearch.version.as_str())
    );
}
