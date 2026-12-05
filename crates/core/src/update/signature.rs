//! Checks a release zip against its minisign signature and its SHA-256 (roadmap 27.1).
//!
//! Every release zip is signed by the owner with minisign (`scripts/make-release.ps1`). The
//! signature's trusted comment names the version and the zip, so a correctly signed older zip
//! cannot pass as a newer one. PenDevo installs an update only when all of these hold:
//! the signature was made by the built-in key, it covers the file's bytes, the trusted comment
//! is the one expected for the version, and the file's SHA-256 is the one from the release notes.

use std::io::Read;
use std::path::{Path, PathBuf};

use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};

/// The public half of the owner's release key (key id 1BC55242808C5BEF). The secret half stays
/// on the owner's PC and never enters the repository.
pub const RELEASE_PUBLIC_KEY: &str = "RWTvW4yAQlLFG75FNd7t9N7jNENXXFU9GcA+9l57hMIA1m//VnaS56RZ";

/// Why a file did not pass the checks.
#[derive(Debug, thiserror::Error)]
pub enum SignatureError {
    /// The file could not be read.
    #[error("could not read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The public key is not a minisign public key.
    #[error("the public key is not a minisign public key")]
    BadPublicKey,
    /// The signature text is not a minisign signature.
    #[error("the signature file is not a minisign signature")]
    BadSignatureFile,
    /// The signature was made with another key than the trusted one.
    #[error("the file was signed with another key than PenDevo's")]
    WrongKey,
    /// The signature is in minisign's old format (not prehashed), which PenDevo does not accept.
    #[error("the signature uses minisign's old format; sign again with a current minisign")]
    LegacySignature,
    /// The signature does not match the file's bytes or its trusted comment.
    #[error("the signature does not match the file")]
    SignatureMismatch,
    /// The signature is valid but names another release.
    #[error("the signature is for \"{found}\", expected \"{expected}\"")]
    TrustedCommentMismatch { expected: String, found: String },
    /// The file's SHA-256 is not the expected one.
    #[error("the SHA-256 is {found}, expected {expected}")]
    Sha256Mismatch { expected: String, found: String },
}

/// The file name of a release zip.
///
/// * `version` - the release version, for example `0.2.0` (no leading `v`).
///
/// Returns the name, for example `pendevo-0.2.0-windows-x64.zip`.
pub fn release_zip_name(version: &str) -> String {
    format!("pendevo-{version}-windows-x64.zip")
}

/// The trusted comment `scripts/make-release.ps1` signs into a release's signature.
///
/// * `version` - the release version, for example `0.2.0` (no leading `v`).
///
/// Returns the comment, for example `version:0.2.0 file:pendevo-0.2.0-windows-x64.zip`.
pub fn release_trusted_comment(version: &str) -> String {
    format!("version:{version} file:{}", release_zip_name(version))
}

/// Checks a downloaded release zip with PenDevo's built-in release key.
///
/// * `zip` - the downloaded zip.
/// * `signature_text` - the content of the zip's `.minisig` file.
/// * `version` - the version the release says it is (no leading `v`).
/// * `expected_sha256` - the SHA-256 from the release notes, in hex (either case).
///
/// Returns `Ok(())` when every check passes, or the first check that failed.
pub fn verify_release(
    zip: &Path,
    signature_text: &str,
    version: &str,
    expected_sha256: &str,
) -> Result<(), SignatureError> {
    verify_file(
        zip,
        signature_text,
        RELEASE_PUBLIC_KEY,
        &release_trusted_comment(version),
        expected_sha256,
    )
}

/// Checks a file against a minisign signature made by the given key, and its SHA-256.
/// The file is read once, for both checks.
///
/// * `path` - the file to check.
/// * `signature_text` - the content of the `.minisig` file.
/// * `public_key_base64` - the trusted public key, as the base64 line of a minisign `.pub` file.
/// * `expected_trusted_comment` - the trusted comment the signature must carry.
/// * `expected_sha256` - the expected SHA-256, in hex (either case).
///
/// Returns `Ok(())` when every check passes, or the first check that failed.
pub fn verify_file(
    path: &Path,
    signature_text: &str,
    public_key_base64: &str,
    expected_trusted_comment: &str,
    expected_sha256: &str,
) -> Result<(), SignatureError> {
    let public_key = PublicKey::from_base64(public_key_base64.trim())
        .map_err(|_| SignatureError::BadPublicKey)?;
    let signature =
        Signature::decode(signature_text).map_err(|_| SignatureError::BadSignatureFile)?;
    let mut verifier = public_key
        .verify_stream(&signature)
        .map_err(map_verify_error)?;

    let read_error = |source| SignatureError::Read {
        path: path.to_path_buf(),
        source,
    };
    let mut file = std::fs::File::open(path).map_err(read_error)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(read_error)?;
        if read == 0 {
            break;
        }
        verifier.update(&buffer[..read]);
        hasher.update(&buffer[..read]);
    }
    verifier.finalize().map_err(map_verify_error)?;

    // The comment is covered by the signature, so it is only read once the signature holds.
    let found_comment = signature.trusted_comment();
    if found_comment != expected_trusted_comment {
        return Err(SignatureError::TrustedCommentMismatch {
            expected: expected_trusted_comment.to_string(),
            found: found_comment.to_string(),
        });
    }

    let found_sha256 = to_hex(&hasher.finalize());
    let expected_sha256 = expected_sha256.trim().to_ascii_lowercase();
    if found_sha256 != expected_sha256 {
        return Err(SignatureError::Sha256Mismatch {
            expected: expected_sha256,
            found: found_sha256,
        });
    }
    Ok(())
}

/// Turns an error of the minisign library into the matching check.
///
/// * `error` - the library's error.
///
/// Returns the check that failed.
fn map_verify_error(error: minisign_verify::Error) -> SignatureError {
    match error {
        minisign_verify::Error::UnexpectedKeyId => SignatureError::WrongKey,
        minisign_verify::Error::UnsupportedLegacyMode
        | minisign_verify::Error::UnexpectedAlgorithm => SignatureError::LegacySignature,
        minisign_verify::Error::InvalidEncoding | minisign_verify::Error::UnsupportedAlgorithm => {
            SignatureError::BadSignatureFile
        }
        minisign_verify::Error::IoError(_) | minisign_verify::Error::InvalidSignature => {
            SignatureError::SignatureMismatch
        }
    }
}

/// Formats bytes as lowercase hex.
///
/// * `bytes` - the bytes to format.
///
/// Returns two hex characters per byte.
fn to_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_key_is_a_minisign_public_key() {
        assert!(PublicKey::from_base64(RELEASE_PUBLIC_KEY).is_ok());
    }

    #[test]
    fn the_trusted_comment_names_the_version_and_the_zip() {
        assert_eq!(
            release_trusted_comment("0.2.0"),
            "version:0.2.0 file:pendevo-0.2.0-windows-x64.zip"
        );
    }
}
