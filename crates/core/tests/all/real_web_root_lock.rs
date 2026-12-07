//! Roadmap 39.7 for real: a project in a parked folder whose web root is a subfolder
//! (Laravel's `public/`, with its `.htaccess`) can be renamed and moved to the Windows Recycle
//! Bin while the real engine runs and watches it. A watch of the web root held a folder open
//! inside the project folder, and Windows refuses to rename or move a folder while a folder
//! inside it is open.
//!
//! The test leaves one folder in the real Recycle Bin, named `pendevo-weblock-test-<seconds>`;
//! empty it by hand. Run with
//! `cargo test -p pendevo-core --test all real_web_root_lock:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pendevo_core::api::{CodeFolderFate, Command, DeleteResult, Snapshot};
use pendevo_core::paths::Paths;
use pendevo_core::project::ProjectId;
use pendevo_core::settings::Settings;

use crate::common::{TestEngine, poll_snapshot};

/// What Laravel's `public/.htaccess` does: send what is not a file or folder to `index.php`.
const HTACCESS: &str = "<IfModule mod_rewrite.c>\n    RewriteEngine On\n    RewriteCond %{REQUEST_FILENAME} !-d\n    RewriteCond %{REQUEST_FILENAME} !-f\n    RewriteRule ^ index.php [L]\n</IfModule>\n";

/// Returns the seconds since 1970, to name the folders.
fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Makes a Laravel-like project folder: `artisan`, `composer.json`, and `public/` with
/// `index.php` and `.htaccess`.
///
/// * `folder` - the project folder.
fn laravel_like(folder: &Path) {
    let public = folder.join("public");
    std::fs::create_dir_all(&public).unwrap();
    std::fs::write(folder.join("artisan"), "#!/usr/bin/env php\n<?php\n").unwrap();
    std::fs::write(
        folder.join("composer.json"),
        "{\"require\": {\"php\": \"^8.2\", \"laravel/framework\": \"^11.0\"}}\n",
    )
    .unwrap();
    std::fs::write(public.join("index.php"), "<?php echo 'weblock';\n").unwrap();
    std::fs::write(public.join(".htaccess"), HTACCESS).unwrap();
}

/// Returns the web root of a project, when the engine has it.
///
/// * `snapshot` - the engine's snapshot.
/// * `name` - the project.
fn web_root_of(snapshot: &Snapshot, name: &str) -> Option<String> {
    snapshot
        .projects
        .iter()
        .find(|view| view.project.name.as_str() == name)
        .map(|view| view.project.web_root.clone())
}

/// Renames a folder away and back, and says whether Windows allowed it.
///
/// * `folder` - the folder.
fn rename_away_and_back(folder: &Path) -> Result<(), String> {
    let away = folder.with_file_name(format!(
        "{}-renamed",
        folder.file_name().unwrap().to_string_lossy()
    ));
    std::fs::rename(folder, &away).map_err(|error| format!("rename: {error}"))?;
    std::fs::rename(&away, folder).map_err(|error| format!("rename back: {error}"))?;
    Ok(())
}

#[test]
#[ignore = "moves a folder to the real Recycle Bin; run by hand"]
fn a_watched_laravel_folder_can_be_renamed_and_moved_to_the_recycle_bin() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-weblock");
    let _ = std::fs::remove_dir_all(&root);
    let paths = Paths::at(&root);
    paths.create_folders().unwrap();
    let parked = std::env::temp_dir().join(format!("pendevo-weblock-parked-{}", seconds()));
    let name = format!("pendevo-weblock-test-{}", seconds());
    let folder = parked.join(&name);
    laravel_like(&folder);
    let settings = Settings {
        park_projects_folder: false,
        parked_folders: vec![parked.clone()],
        ..Settings::default()
    };
    settings.save(paths.data()).unwrap();

    let core = TestEngine::start(paths);
    let snapshot = poll_snapshot(&core, Duration::from_secs(30), &|snapshot| {
        web_root_of(snapshot, &name).is_some()
    })
    .unwrap_or_else(|| {
        panic!(
            "{name} was not registered; skipped: {:?}",
            core.snapshot().parked
        )
    });
    assert_eq!(web_root_of(&snapshot, &name).as_deref(), Some("public"));
    let id = ProjectId::new(&name).unwrap();
    // The page opens (the folder is read again) and the window gets focus (the watch is
    // synced again): the watch holds what it holds while PenDevo runs.
    core.send(Command::CheckProject(id.clone()));
    core.send(Command::WindowFocused);
    poll_snapshot(&core, Duration::from_secs(10), &|snapshot| {
        snapshot
            .projects
            .iter()
            .find(|view| view.project.name == id)
            .and_then(|view| view.url_rewriting.as_ref())
            .is_some()
    })
    .expect("the project's URL rewriting is read");
    std::thread::sleep(Duration::from_millis(500));

    // The folder and its web root can be renamed while the engine watches.
    rename_away_and_back(&folder).expect("the project folder can be renamed");
    println!("{name} renamed away and back while PenDevo watched it");

    // The look at the parked folder after the renames settles; the project stays.
    std::thread::sleep(Duration::from_secs(4));
    core.send(Command::WindowFocused);
    let snapshot = poll_snapshot(&core, Duration::from_secs(10), &|snapshot| {
        web_root_of(snapshot, &name).is_some()
    });
    assert!(snapshot.is_some(), "{name} is still a project");
    std::thread::sleep(Duration::from_millis(500));

    // Delete moves it to the real Recycle Bin.
    let (done, outcome) = std::sync::mpsc::channel();
    core.send(Command::DeleteProject {
        name: id,
        permanent: false,
        done: Some(done),
    });
    let outcome = outcome
        .recv_timeout(Duration::from_secs(60))
        .expect("the delete ended");
    println!("delete: {}", outcome.message);
    assert_eq!(
        outcome.result,
        DeleteResult::Deleted(CodeFolderFate::Recycled),
        "{}",
        outcome.message
    );
    assert!(!folder.exists(), "the folder is gone from its place");
    println!("{name} is in the Recycle Bin now; empty it by hand.");
    drop(core);
    let _ = std::fs::remove_dir(&parked);
}
