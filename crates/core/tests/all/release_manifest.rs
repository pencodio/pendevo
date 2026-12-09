//! The release manifest and the SHA-256 check of a downloaded release zip (roadmap 27.1).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use pendevo_core::update::manifest::{
    MANIFEST_FILE_NAME, ManifestError, ReleaseManifest, parse_manifest, release_zip_name,
    verify_download,
};

/// The SHA-256 of the text "abc".
const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// A fresh, empty folder for one test.
fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("manifest-{name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A downloaded "zip" holding the text "abc", and the manifest that matches it.
fn download(name: &str) -> (PathBuf, ReleaseManifest) {
    let path = temp_dir(name).join(release_zip_name("9.9.9"));
    std::fs::write(&path, b"abc").unwrap();
    let manifest = ReleaseManifest {
        version: "9.9.9".to_string(),
        file: release_zip_name("9.9.9"),
        size: 3,
        sha256: ABC_SHA256.to_string(),
    };
    (path, manifest)
}

#[test]
fn the_names_are_the_ones_the_release_script_writes() {
    assert_eq!(MANIFEST_FILE_NAME, "pendevo-manifest.json");
    assert_eq!(release_zip_name("0.2.0"), "pendevo-0.2.0-windows-x64.zip");
}

#[test]
fn a_manifest_as_the_release_script_writes_it_is_read() {
    // ConvertTo-Json in scripts/make-release.ps1 writes this layout.
    let text = "{\r\n    \"version\":  \"0.2.0\",\r\n    \"file\":  \"pendevo-0.2.0-windows-x64.zip\",\r\n    \"size\":  12345678,\r\n    \"sha256\":  \"BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD\"\r\n}\r\n";
    let manifest = parse_manifest(text).unwrap();
    assert_eq!(
        manifest,
        ReleaseManifest {
            version: "0.2.0".to_string(),
            file: "pendevo-0.2.0-windows-x64.zip".to_string(),
            size: 12_345_678,
            sha256: ABC_SHA256.to_string(),
        }
    );
}

#[test]
fn a_manifest_without_a_valid_sha256_is_refused() {
    let text =
        r#"{"version":"0.2.0","file":"pendevo-0.2.0-windows-x64.zip","size":1,"sha256":"abc"}"#;
    let result = parse_manifest(text);
    assert!(
        matches!(result, Err(ManifestError::BadSha256(_))),
        "{result:?}"
    );
}

#[test]
fn a_manifest_naming_another_file_is_refused() {
    let text = format!(
        r#"{{"version":"0.2.0","file":"pendevo-0.1.0-windows-x64.zip","size":1,"sha256":"{ABC_SHA256}"}}"#
    );
    let result = parse_manifest(&text);
    assert!(
        matches!(result, Err(ManifestError::UnexpectedFileName { .. })),
        "{result:?}"
    );
}

#[test]
fn a_manifest_with_a_missing_field_is_refused() {
    let text = r#"{"version":"0.2.0","file":"pendevo-0.2.0-windows-x64.zip","size":1}"#;
    let result = parse_manifest(text);
    assert!(matches!(result, Err(ManifestError::Parse(_))), "{result:?}");
}

#[test]
fn a_matching_download_passes() {
    let (path, manifest) = download("matching");
    verify_download(&path, &manifest).unwrap();
    let upper = ReleaseManifest {
        sha256: ABC_SHA256.to_uppercase(),
        ..manifest
    };
    verify_download(&path, &upper).unwrap();
}

#[test]
fn one_changed_byte_fails_the_sha256() {
    let (path, manifest) = download("changed-byte");
    std::fs::write(&path, b"abd").unwrap();
    let result = verify_download(&path, &manifest);
    match result {
        Err(ManifestError::Sha256Mismatch { expected, found }) => {
            assert_eq!(expected, ABC_SHA256);
            assert_ne!(found, ABC_SHA256);
        }
        other => panic!("expected a SHA-256 mismatch, got {other:?}"),
    }
}

#[test]
fn a_short_download_fails_the_size() {
    let (path, manifest) = download("short");
    std::fs::write(&path, b"ab").unwrap();
    let result = verify_download(&path, &manifest);
    assert!(
        matches!(
            result,
            Err(ManifestError::SizeMismatch {
                expected: 3,
                found: 2
            })
        ),
        "{result:?}"
    );
}

#[test]
fn a_missing_download_is_a_read_error() {
    let (path, manifest) = download("missing");
    std::fs::remove_file(&path).unwrap();
    let result = verify_download(&path, &manifest);
    assert!(
        matches!(result, Err(ManifestError::Read { .. })),
        "{result:?}"
    );
}
