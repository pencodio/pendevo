//! The release manifest and the SHA-256 check of a downloaded release zip (roadmap 27.1).
//!
//! Every GitHub release of PenDevo carries `pendevo-manifest.json`, written by
//! `scripts/make-release.ps1` in the release workflow. It names the version, the zip, its size and
//! its SHA-256. PenDevo installs an update only when the downloaded zip has that size and hash.
//! The manifest comes from the same release as the zip (owner decision 2026-12-05: no signature).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::verify::sha256_file;

/// The file name of the manifest in every release.
pub const MANIFEST_FILE_NAME: &str = "pendevo-manifest.json";

/// What `pendevo-manifest.json` says about a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    /// The release version, for example `0.2.0` (no leading `v`).
    pub version: String,
    /// The zip's file name, for example `pendevo-0.2.0-windows-x64.zip`.
    pub file: String,
    /// The zip's size in bytes.
    pub size: u64,
    /// The zip's SHA-256, as 64 hex characters.
    pub sha256: String,
}

/// Why a manifest or a downloaded file did not pass the checks.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The manifest is not the JSON PenDevo expects.
    #[error("the release manifest could not be read: {0}")]
    Parse(#[from] serde_json::Error),
    /// The manifest's SHA-256 is not 64 hex characters.
    #[error("the release manifest has no valid SHA-256: \"{0}\"")]
    BadSha256(String),
    /// The manifest names another file than the zip of its version.
    #[error("the release manifest names \"{found}\", expected \"{expected}\"")]
    UnexpectedFileName { expected: String, found: String },
    /// The downloaded file could not be read.
    #[error("could not read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The downloaded file has another size than the manifest says.
    #[error("the download is {found} bytes, expected {expected}")]
    SizeMismatch { expected: u64, found: u64 },
    /// The downloaded file's SHA-256 is not the manifest's.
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

/// Reads a release manifest and checks that it is complete.
///
/// * `text` - the content of `pendevo-manifest.json`.
///
/// Returns the manifest, with the SHA-256 in lowercase, or what is wrong with it.
pub fn parse_manifest(text: &str) -> Result<ReleaseManifest, ManifestError> {
    let mut manifest: ReleaseManifest = serde_json::from_str(text)?;
    let sha256 = manifest.sha256.trim().to_ascii_lowercase();
    if sha256.len() != 64
        || !sha256
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err(ManifestError::BadSha256(manifest.sha256));
    }
    manifest.sha256 = sha256;
    let expected_file = release_zip_name(&manifest.version);
    if manifest.file != expected_file {
        return Err(ManifestError::UnexpectedFileName {
            expected: expected_file,
            found: manifest.file,
        });
    }
    Ok(manifest)
}

/// Checks a downloaded release zip against its manifest: first the size, then the SHA-256.
///
/// * `path` - the downloaded zip.
/// * `manifest` - the release's manifest, from [`parse_manifest`].
///
/// Returns `Ok(())` when both match, or the first check that failed.
pub fn verify_download(path: &Path, manifest: &ReleaseManifest) -> Result<(), ManifestError> {
    let read_error = |source| ManifestError::Read {
        path: path.to_path_buf(),
        source,
    };
    let size = std::fs::metadata(path).map_err(read_error)?.len();
    if size != manifest.size {
        return Err(ManifestError::SizeMismatch {
            expected: manifest.size,
            found: size,
        });
    }
    let found = sha256_file(path).map_err(read_error)?;
    let expected = manifest.sha256.trim().to_ascii_lowercase();
    if found != expected {
        return Err(ManifestError::Sha256Mismatch { expected, found });
    }
    Ok(())
}
