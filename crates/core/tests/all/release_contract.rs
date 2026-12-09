//! The release script's update contract check (docs/update-contract.md, roadmap 36.5):
//! runs `scripts/test-update-contract.ps1`, which checks that
//! `scripts/check-update-contract.ps1` passes a good release and stops broken zips and
//! manifests. The release workflow runs the same script before it builds.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::PathBuf;

#[test]
fn the_contract_check_stops_broken_releases() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let script = workspace.join("scripts").join("test-update-contract.ps1");
    let work = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("update-contract-{}", std::process::id()));
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script)
        .arg("-WorkDir")
        .arg(&work)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(text.contains("PASS: a good release"), "{text}");
    assert!(
        text.contains("PASS: a zip with a DLL PenDevo would need"),
        "{text}"
    );
}
