//! Milestone 17 (step 17.2) with the real downloads: a MongoDB series, MongoDB Shell and
//! MongoDB Database Tools install from the built-in catalog, without the debug symbols and the
//! other files PenDevo leaves out of the server zip, and each program reports its version.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test all real_mongodb:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::Path;
use std::time::Duration;

use pendevo_core::builds::list_builds;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::paths::Paths;

use crate::common::{ensure_installed, release, root, run_program};

/// Returns the bytes of every file under a folder.
fn folder_size(folder: &Path) -> u64 {
    let mut total = 0;
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            total += folder_size(&entry.path());
        } else {
            total += entry.metadata().unwrap().len();
        }
    }
    total
}

/// Returns the names of every file under a folder, relative to it, with `/`.
fn file_names(folder: &Path, prefix: &str) -> Vec<String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type().unwrap().is_dir() {
            names.extend(file_names(&entry.path(), &format!("{name}/")));
        } else {
            names.push(name);
        }
    }
    names
}

/// Installs a release and runs one of its programs with `--version`.
///
/// * `paths` - the data folder.
/// * `release` - the release.
/// * `program` - the program inside the build.
///
/// Returns the build folder and what the program printed.
fn install_and_run(
    paths: &Paths,
    release: &Release,
    program: &str,
) -> (std::path::PathBuf, String) {
    ensure_installed(paths, release);
    let bin = paths.bin();
    let listed = list_builds(&bin, release.kind)
        .into_iter()
        .any(|build| build.manifest.version == release.version);
    assert!(listed, "{} {} is not listed", release.kind, release.version);
    let folder = component_dir(&bin, release.kind, &release.version);
    let (code, output) = run_program(
        &folder.join(program),
        &["--version"],
        &root().join("mongodb-version-check"),
        &[],
        Duration::from_secs(60),
    );
    assert_eq!(code, 0, "{program} --version: {output}");
    (folder, output)
}

#[test]
#[ignore = "downloads MongoDB 8.0 (about 810 MB), MongoDB Shell (63 MB) and Database Tools (46 MB) unless installed"]
fn mongodb_mongosh_and_database_tools_install_and_run() {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();

    let server = release(&catalog, ComponentKind::Mongodb, "8.0.");
    assert!(server.version.starts_with("8.0."));
    assert!(!server.end_of_life);
    let (folder, output) = install_and_run(&paths, &server, "bin\\mongod.exe");
    assert!(
        output.contains(&format!("db version v{}", server.version)),
        "mongod --version printed: {output}"
    );
    let files = file_names(&folder, "");
    for left_out in [
        "bin/mongod.pdb",
        "bin/mongos.exe",
        "bin/mongos.pdb",
        "bin/Install-Compass.ps1",
        "bin/vc_redist.x64.exe",
    ] {
        assert!(
            !files.iter().any(|name| name == left_out),
            "{left_out} was installed"
        );
    }
    assert!(
        !files.iter().any(|name| name.ends_with(".pdb")),
        "{files:?}"
    );
    println!(
        "MongoDB {} installed: {} bytes in {} files: {files:?}",
        server.version,
        folder_size(&folder),
        files.len()
    );

    let shells = catalog.releases(ComponentKind::Mongosh);
    assert_eq!(shells.len(), 1, "only the newest MongoDB Shell is offered");
    let shell = shells[0].clone();
    let (folder, output) = install_and_run(&paths, &shell, "bin\\mongosh.exe");
    assert_eq!(output.trim(), shell.version);
    println!(
        "MongoDB Shell {} installed: {} bytes",
        shell.version,
        folder_size(&folder)
    );

    let tool_releases = catalog.releases(ComponentKind::MongodbTools);
    assert_eq!(
        tool_releases.len(),
        1,
        "only the newest Database Tools are offered"
    );
    let tools = tool_releases[0].clone();
    let (folder, output) = install_and_run(&paths, &tools, "bin\\mongodump.exe");
    assert!(
        output.contains(&format!("mongodump version: {}", tools.version)),
        "mongodump --version printed: {output}"
    );
    let (code, output) = run_program(
        &folder.join("bin").join("mongorestore.exe"),
        &["--version"],
        &root().join("mongodb-version-check"),
        &[],
        Duration::from_secs(60),
    );
    assert_eq!(code, 0, "{output}");
    assert!(output.contains(&tools.version), "{output}");
    println!(
        "MongoDB Database Tools {} installed: {} bytes",
        tools.version,
        folder_size(&folder)
    );
}
