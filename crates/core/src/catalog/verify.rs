//! SHA-256 checks of downloaded files.

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

/// Computes the SHA-256 of a file.
///
/// * `path` - the file to hash.
///
/// Returns the hash as 64 lowercase hex characters.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let never = AtomicBool::new(false);
    let hash = sha256_file_unless_cancelled(path, &never)?;
    Ok(hash.unwrap_or_default())
}

/// Computes the SHA-256 of a file and stops early when asked to.
///
/// * `path` - the file to hash.
/// * `cancel` - set to `true` to stop.
///
/// Returns the hash as 64 lowercase hex characters, or `None` when it was cancelled.
pub fn sha256_file_unless_cancelled(
    path: &Path,
    cancel: &AtomicBool,
) -> std::io::Result<Option<String>> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(Some(to_hex(&hasher.finalize())))
}

/// Formats bytes as lowercase hex.
pub(crate) fn to_hex(bytes: &[u8]) -> String {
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
    fn hash_of_a_known_text() {
        let path = std::env::temp_dir().join(format!("pendevo-sha-{}.txt", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_cancelled_hash_returns_nothing() {
        let path =
            std::env::temp_dir().join(format!("pendevo-sha-cancel-{}.txt", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        let cancel = AtomicBool::new(true);
        assert_eq!(sha256_file_unless_cancelled(&path, &cancel).unwrap(), None);
        std::fs::remove_file(&path).unwrap();
    }
}
