//! "Never touch another process's memory or code" (Process creation on Windows, rule 10):
//! fails when any forbidden API or technique appears in the source of any crate.

// Test code: failing loudly is the point.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::{Path, PathBuf};

/// APIs that must never appear anywhere.
const FORBIDDEN: &[&str] = &[
    "WriteProcessMemory",
    "ReadProcessMemory",
    "VirtualAllocEx",
    "CreateRemoteThread",
    "NtCreateThreadEx",
    "QueueUserAPC",
    "SetThreadContext",
    "NtUnmapViewOfSection",
    "SetWindowsHookEx",
    "CREATE_SUSPENDED",
];

/// DPAPI decryption is allowed only for PenDevo's own stored passwords, inside the platform module.
const DPAPI_DECRYPT: &str = "CryptUnprotectData";
/// The platform file that wraps DPAPI.
const PLATFORM_FILE: &str = "platform/windows/files.rs";

fn rust_files(folder: &Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(folder).unwrap();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn no_forbidden_api_in_any_crate() {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let this_file = Path::new(file!()).file_name().unwrap();
    let mut files = Vec::new();
    rust_files(crates_dir, &mut files);
    assert!(!files.is_empty());

    let mut problems = Vec::new();
    for path in &files {
        if path.file_name() == Some(this_file) {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        for name in FORBIDDEN {
            if text.contains(name) {
                problems.push(format!("{} uses {name}", path.display()));
            }
        }
        let in_platform = path.ends_with(PLATFORM_FILE);
        if text.contains(DPAPI_DECRYPT) && !in_platform {
            problems.push(format!(
                "{} uses {DPAPI_DECRYPT} outside {PLATFORM_FILE}",
                path.display()
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "forbidden APIs found:\n{}",
        problems.join("\n")
    );
}
