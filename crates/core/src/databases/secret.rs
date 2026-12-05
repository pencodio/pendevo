//! Passwords: generated with the OS random source, stored encrypted with Windows DPAPI.

use crate::catalog::verify::to_hex;
use serde::{Deserialize, Serialize};

/// Length of a generated password.
pub const PASSWORD_LENGTH: usize = 20;

/// Characters of a generated password: letters and digits only, so it can be pasted into any
/// `.env` file, URL or shell without quoting.
const PASSWORD_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// Generates a random password of [`PASSWORD_LENGTH`] letters and digits.
///
/// Returns the password, or an error when the OS random source fails.
pub fn generate_password() -> Result<String, getrandom::Error> {
    let mut password = String::with_capacity(PASSWORD_LENGTH);
    // 62 letters fit 4 times in 256; bytes from 248 up are thrown away so every letter is
    // equally likely.
    let limit = 256 / PASSWORD_ALPHABET.len() * PASSWORD_ALPHABET.len();
    while password.len() < PASSWORD_LENGTH {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)?;
        for byte in bytes {
            if usize::from(byte) < limit && password.len() < PASSWORD_LENGTH {
                let index = usize::from(byte) % PASSWORD_ALPHABET.len();
                password.push(char::from(PASSWORD_ALPHABET[index]));
            }
        }
    }
    Ok(password)
}

/// A password encrypted with DPAPI, stored as hex. Only the same Windows account on the same
/// machine can read it back; a copied data folder needs the passwords set again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

#[cfg(windows)]
impl Secret {
    /// Encrypts a password.
    ///
    /// * `password` - the plain password.
    ///
    /// Returns the stored form.
    pub fn protect(password: &str) -> std::io::Result<Secret> {
        let protected = crate::platform::windows::protect_secret(password.as_bytes())?;
        Ok(Secret(to_hex(&protected)))
    }

    /// Decrypts the password.
    ///
    /// Returns the plain password, or an error when this Windows account cannot read it.
    pub fn reveal(&self) -> std::io::Result<String> {
        let Some(bytes) = from_hex(&self.0) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the stored password is damaged",
            ));
        };
        let plain = crate::platform::windows::unprotect_secret(&bytes)?;
        match String::from_utf8(plain) {
            Ok(text) => Ok(text),
            Err(_) => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the stored password is not text",
            )),
        }
    }
}

/// Reads lowercase or uppercase hex back into bytes.
///
/// * `text` - the hex text.
///
/// Returns the bytes, or `None` for text that is not hex.
fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 2);
    let mut index = 0;
    while index < text.len() {
        let pair = text.get(index..index + 2)?;
        bytes.push(u8::from_str_radix(pair, 16).ok()?);
        index += 2;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_passwords_are_letters_and_digits_and_differ() {
        let first = generate_password().unwrap();
        let second = generate_password().unwrap();
        assert_eq!(first.len(), PASSWORD_LENGTH);
        assert!(
            first
                .chars()
                .all(|character| character.is_ascii_alphanumeric())
        );
        assert_ne!(first, second);
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(
            from_hex(&to_hex(&[0, 1, 254, 255])).unwrap(),
            vec![0, 1, 254, 255]
        );
        assert!(from_hex("abc").is_none());
        assert!(from_hex("zz").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_secret_is_stored_encrypted() {
        let secret = Secret::protect("Pa55word").unwrap();
        let stored = serde_json::to_string(&secret).unwrap();
        assert!(!stored.contains("Pa55word"));
        let back: Secret = serde_json::from_str(&stored).unwrap();
        assert_eq!(back.reveal().unwrap(), "Pa55word");
    }
}
