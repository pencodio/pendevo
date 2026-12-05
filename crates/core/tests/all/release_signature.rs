//! Release signature checks (roadmap 27.1) against fixtures signed with a test key.
//!
//! The fixtures in `tests/assets/release-signing` were made once with the `minisign` crate:
//! a throwaway test key pair (its secret key was not kept), another key pair whose public key is
//! the "wrong key", and two signatures of `test-release.bin` by the test key, one with the
//! trusted comment for version 9.9.9 and one for 9.9.8. They have nothing to do with the real
//! release key.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use pendevo_core::catalog::verify::sha256_file;
use pendevo_core::update::signature::{
    SignatureError, release_trusted_comment, verify_file, verify_release,
};

/// The folder that holds the signing fixtures.
fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/assets/release-signing")
}

/// Reads a fixture as text.
fn fixture_text(name: &str) -> String {
    std::fs::read_to_string(assets().join(name)).unwrap()
}

/// The base64 line of a fixture `.pub` file.
fn public_key(name: &str) -> String {
    fixture_text(name).lines().nth(1).unwrap().to_string()
}

/// A fresh, empty folder for one test.
fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("signature-{name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The signed test file and its SHA-256.
fn signed_file() -> (PathBuf, String) {
    let path = assets().join("test-release.bin");
    let sha256 = sha256_file(&path).unwrap();
    (path, sha256)
}

/// Checks the signed test file with the test key and the 9.9.9 comment.
fn verify_with_test_key(path: &Path, signature: &str, sha256: &str) -> Result<(), SignatureError> {
    verify_file(
        path,
        signature,
        &public_key("test-key.pub"),
        &release_trusted_comment("9.9.9"),
        sha256,
    )
}

#[test]
fn a_signed_file_passes() {
    let (path, sha256) = signed_file();
    let signature = fixture_text("test-release.bin.minisig");
    verify_with_test_key(&path, &signature, &sha256).unwrap();
    verify_with_test_key(&path, &signature, &sha256.to_uppercase()).unwrap();
}

#[test]
fn one_changed_byte_fails_the_signature() {
    let (original, _) = signed_file();
    let mut bytes = std::fs::read(&original).unwrap();
    bytes[10] ^= 0x01;
    let changed = temp_dir("changed-byte").join("test-release.bin");
    std::fs::write(&changed, &bytes).unwrap();
    let sha256 = sha256_file(&changed).unwrap();

    let result = verify_with_test_key(&changed, &fixture_text("test-release.bin.minisig"), &sha256);
    assert!(
        matches!(result, Err(SignatureError::SignatureMismatch)),
        "{result:?}"
    );
}

#[test]
fn another_key_is_refused() {
    let (path, sha256) = signed_file();
    let result = verify_file(
        &path,
        &fixture_text("test-release.bin.minisig"),
        &public_key("other-key.pub"),
        &release_trusted_comment("9.9.9"),
        &sha256,
    );
    assert!(
        matches!(result, Err(SignatureError::WrongKey)),
        "{result:?}"
    );
}

#[test]
fn the_built_in_release_key_refuses_a_test_signature() {
    let (path, sha256) = signed_file();
    let result = verify_release(
        &path,
        &fixture_text("test-release.bin.minisig"),
        "9.9.9",
        &sha256,
    );
    assert!(
        matches!(result, Err(SignatureError::WrongKey)),
        "{result:?}"
    );
}

#[test]
fn an_edited_trusted_comment_fails_the_signature() {
    let (path, sha256) = signed_file();
    let edited = fixture_text("test-release.bin.minisig").replace(
        "trusted comment: version:9.9.9",
        "trusted comment: version:9.9.10",
    );
    let result = verify_file(
        &path,
        &edited,
        &public_key("test-key.pub"),
        "version:9.9.10 file:pendevo-9.9.9-windows-x64.zip",
        &sha256,
    );
    assert!(
        matches!(result, Err(SignatureError::SignatureMismatch)),
        "{result:?}"
    );
}

#[test]
fn a_signature_for_another_version_is_refused() {
    let (path, sha256) = signed_file();
    let result = verify_with_test_key(&path, &fixture_text("older-version.minisig"), &sha256);
    match result {
        Err(SignatureError::TrustedCommentMismatch { expected, found }) => {
            assert_eq!(expected, "version:9.9.9 file:pendevo-9.9.9-windows-x64.zip");
            assert_eq!(found, "version:9.9.8 file:pendevo-9.9.8-windows-x64.zip");
        }
        other => panic!("expected a trusted comment mismatch, got {other:?}"),
    }
}

#[test]
fn a_wrong_sha256_is_refused() {
    let (path, _) = signed_file();
    let wrong = "0".repeat(64);
    let result = verify_with_test_key(&path, &fixture_text("test-release.bin.minisig"), &wrong);
    assert!(
        matches!(result, Err(SignatureError::Sha256Mismatch { .. })),
        "{result:?}"
    );
}

#[test]
fn a_damaged_signature_file_is_refused() {
    let (path, sha256) = signed_file();
    let result = verify_with_test_key(&path, "not a signature", &sha256);
    assert!(
        matches!(result, Err(SignatureError::BadSignatureFile)),
        "{result:?}"
    );
}

#[test]
fn a_missing_file_is_a_read_error() {
    let missing = temp_dir("missing").join("test-release.bin");
    let result = verify_with_test_key(&missing, &fixture_text("test-release.bin.minisig"), "");
    assert!(
        matches!(result, Err(SignatureError::Read { .. })),
        "{result:?}"
    );
}
