//! Roadmap 39.6 for real: Delete of a project in a parked folder moves its code folder to the
//! Windows Recycle Bin through the Shell's file operation, with undo and no dialog.
//!
//! The test leaves one folder in the real Recycle Bin, named `pendevo-recycle-test-<seconds>`;
//! empty it by hand. It also opens a folder through the `\\localhost\C$` share, where the Shell
//! has no Recycle Bin and would delete for good: PenDevo must refuse and leave the folder. That
//! part is skipped when the share cannot be opened. Run with
//! `cargo test -p pendevo-core --test all real_recycle_bin:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use pendevo_core::platform::windows::{RecycleOutcome, move_without_drive_check};
use pendevo_core::recycle_bin::{RecycleBin, Recycled, WindowsRecycleBin};

/// Makes a folder with a file and a subfolder, in the temp folder.
///
/// * `name` - the folder's name.
fn sample_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("public")).unwrap();
    std::fs::write(folder.join("index.php"), "<?php echo 'recycle test';").unwrap();
    std::fs::write(folder.join("public").join("app.js"), "console.log(1);").unwrap();
    folder
}

/// Returns the seconds since 1970, to name the folder left in the Recycle Bin.
fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Returns the same folder through the `\\localhost\X$` administrative share.
///
/// * `folder` - a folder on a local drive.
fn through_share(folder: &Path) -> Option<PathBuf> {
    let text = folder.to_string_lossy();
    let (drive, rest) = text.split_once(":\\")?;
    Some(PathBuf::from(format!("\\\\localhost\\{drive}$\\{rest}")))
}

#[test]
#[ignore = "moves a folder to the real Recycle Bin; run by hand"]
fn a_folder_goes_to_the_real_recycle_bin_and_a_share_is_refused() {
    let name = format!("pendevo-recycle-test-{}", seconds());
    let folder = sample_folder(&name);
    let outcome = WindowsRecycleBin.recycle(&folder);
    assert_eq!(outcome, Recycled::Moved);
    assert!(!folder.exists(), "the folder is gone from its place");
    println!("{name} is in the Recycle Bin now; empty it by hand.");

    // A network folder has no Recycle Bin: the drive check refuses first, and without it the
    // Shell's own answer is caught, so the folder is never deleted for good.
    let shared = sample_folder(&format!("pendevo-recycle-share-{}", seconds()));
    let Some(remote) = through_share(&shared).filter(|remote| remote.is_dir()) else {
        println!("\\\\localhost share not reachable; the network part is skipped.");
        std::fs::remove_dir_all(&shared).unwrap();
        return;
    };
    let checked = WindowsRecycleBin.recycle(&remote);
    assert!(
        matches!(&checked, Recycled::Refused(reason) if reason.contains("network")),
        "{checked:?}"
    );
    let unchecked = move_without_drive_check(&remote);
    println!("without the drive check: {unchecked:?}");
    assert!(
        matches!(unchecked, RecycleOutcome::Refused(_)),
        "{unchecked:?}"
    );
    assert!(
        shared.join("index.php").is_file(),
        "nothing was deleted for good"
    );
    std::fs::remove_dir_all(&shared).unwrap();
}
