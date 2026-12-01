//! HTTPS downloads (spec: "Downloads look like what they are").
//!
//! Only called after the user pressed Install or Check for new versions, and only from worker
//! threads: every call blocks.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The largest text response accepted (version lists).
const TEXT_LIMIT: u64 = 16 * 1024 * 1024;

/// A download that failed.
#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("{url} is not an HTTPS address; PenDevo only downloads over HTTPS.")]
    NotHttps { url: String },
    #[error("{url} answered with HTTP {status}. Try again later, or check for new versions.")]
    Status { url: String, status: u16 },
    #[error("Cannot download {url}: {message}. Check the internet connection and try again.")]
    Network { url: String, message: String },
    #[error("Cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("The download was cancelled.")]
    Cancelled,
}

/// Downloads files and version lists over HTTPS.
#[derive(Debug, Clone)]
pub struct Downloader {
    agent: ureq::Agent,
}

impl Default for Downloader {
    fn default() -> Downloader {
        Downloader::new()
    }
}

impl Downloader {
    /// Creates a downloader that refuses plain HTTP, also on redirects.
    pub fn new() -> Downloader {
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .user_agent(concat!("PenDevo/", env!("CARGO_PKG_VERSION")))
            .build();
        Downloader {
            agent: ureq::Agent::new_with_config(config),
        }
    }

    /// Downloads a small text document, such as a version list.
    ///
    /// * `url` - the HTTPS address.
    ///
    /// Returns the text.
    pub fn get_text(&self, url: &str) -> Result<String, DownloadError> {
        check_https(url)?;
        // Pages are read once, so their connection is not kept: xdebug.org's historical page
        // leaves extra bytes behind, which broke the next request on a reused connection.
        let mut response = self.call(url, true)?;
        let result = response
            .body_mut()
            .with_config()
            .limit(TEXT_LIMIT)
            .read_to_string();
        match result {
            Ok(text) => Ok(text),
            Err(error) => Err(DownloadError::Network {
                url: url.to_owned(),
                message: error.to_string(),
            }),
        }
    }

    /// Downloads a file, trying each address in turn until one answers.
    ///
    /// * `urls` - the addresses, all HTTPS.
    /// * `destination` - the file to write. It is replaced if it exists.
    /// * `progress` - called with the bytes done and the total, when the server sends it.
    /// * `cancel` - set to `true` to stop; the partial file is deleted.
    ///
    /// Returns nothing on success.
    pub fn download(
        &self,
        urls: &[String],
        destination: &Path,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        for url in urls {
            check_https(url)?;
        }
        let mut last_error = DownloadError::Network {
            url: String::new(),
            message: "no download address".to_owned(),
        };
        for url in urls {
            match self.download_one(url, destination, progress, cancel) {
                Ok(()) => return Ok(()),
                Err(DownloadError::Cancelled) => {
                    let _ = std::fs::remove_file(destination);
                    return Err(DownloadError::Cancelled);
                }
                Err(error) => {
                    let _ = std::fs::remove_file(destination);
                    last_error = error;
                }
            }
        }
        Err(last_error)
    }

    fn download_one(
        &self,
        url: &str,
        destination: &Path,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        let response = self.call(url, false)?;
        let total = response.body().content_length();
        let mut reader = response.into_body().into_reader();
        let mut file = match std::fs::File::create(destination) {
            Ok(file) => file,
            Err(source) => {
                return Err(DownloadError::Write {
                    path: destination.to_path_buf(),
                    source,
                });
            }
        };
        let mut buffer = vec![0u8; 256 * 1024];
        let mut done: u64 = 0;
        progress(0, total);
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(DownloadError::Cancelled);
            }
            let read = match reader.read(&mut buffer) {
                Ok(read) => read,
                Err(error) => {
                    return Err(DownloadError::Network {
                        url: url.to_owned(),
                        message: error.to_string(),
                    });
                }
            };
            if read == 0 {
                break;
            }
            if let Err(source) = file.write_all(&buffer[..read]) {
                return Err(DownloadError::Write {
                    path: destination.to_path_buf(),
                    source,
                });
            }
            done += read as u64;
            progress(done, total);
        }
        if let Some(expected) = total
            && done != expected
        {
            return Err(DownloadError::Network {
                url: url.to_owned(),
                message: format!("the connection ended after {done} of {expected} bytes"),
            });
        }
        if let Err(source) = file.sync_all() {
            return Err(DownloadError::Write {
                path: destination.to_path_buf(),
                source,
            });
        }
        Ok(())
    }

    /// Sends a GET request and turns anything but HTTP 200 into an error.
    fn call(
        &self,
        url: &str,
        close: bool,
    ) -> Result<ureq::http::Response<ureq::Body>, DownloadError> {
        let mut request = self.agent.get(url);
        if close {
            request = request.header("Connection", "close");
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(error) => {
                return Err(DownloadError::Network {
                    url: url.to_owned(),
                    message: error.to_string(),
                });
            }
        };
        let status = response.status().as_u16();
        if status != 200 {
            return Err(DownloadError::Status {
                url: url.to_owned(),
                status,
            });
        }
        Ok(response)
    }
}

/// Rejects anything that is not an HTTPS address.
fn check_https(url: &str) -> Result<(), DownloadError> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err(DownloadError::NotHttps {
            url: url.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_is_refused_before_any_connection() {
        let downloader = Downloader::new();
        let error = downloader.get_text("http://example.org/").unwrap_err();
        assert!(matches!(error, DownloadError::NotHttps { .. }));
        let cancel = AtomicBool::new(false);
        let urls = vec![
            "https://example.org/a.zip".to_owned(),
            "http://example.org/b.zip".to_owned(),
        ];
        let target = std::env::temp_dir().join("pendevo-never-written.zip");
        let error = downloader
            .download(&urls, &target, &mut |_, _| {}, &cancel)
            .unwrap_err();
        assert!(matches!(error, DownloadError::NotHttps { .. }));
        assert!(!target.exists());
    }
}
