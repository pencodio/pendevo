//! The network side of the tool: pages, downloads with their SHA-256, and link checks. Pages and
//! downloads go through PenDevo's own downloader (HTTPS only); link checks use a HEAD request,
//! or a GET of the first byte when a server refuses HEAD.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::verify::sha256_file;

/// What a link check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    /// The file downloads (HTTP 2xx after any redirects).
    Alive,
    /// The server says the file is gone: HTTP 404 or 410.
    Dead(u16),
    /// Another answer or no answer; the link may work later.
    Unknown(String),
}

/// A downloaded file, deleted when this is dropped.
#[derive(Debug)]
pub struct Fetched {
    pub path: PathBuf,
    pub size: u64,
    /// SHA-256 in lowercase hex.
    pub sha256: String,
}

impl Drop for Fetched {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Reads pages, downloads files and checks links.
pub struct Net {
    downloader: Downloader,
    agent: ureq::Agent,
    /// Where downloads are written while they are checked.
    work: PathBuf,
}

impl Net {
    /// Creates the network side.
    ///
    /// * `work` - a folder for downloads; created when needed.
    pub fn new(work: &Path) -> Net {
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .user_agent(format!(
                "PenDevo-catalog-tool/{}",
                env!("CARGO_PKG_VERSION")
            ))
            .build();
        Net {
            downloader: Downloader::new(),
            agent: config.into(),
            work: work.to_path_buf(),
        }
    }

    /// Reads a page or a small file as text.
    ///
    /// * `url` - the HTTPS address.
    ///
    /// Returns the text, or a message naming the address.
    pub fn text(&self, url: &str) -> Result<String, String> {
        self.downloader
            .get_text(url)
            .map_err(|error| format!("cannot read {url}: {error}"))
    }

    /// Downloads a file and computes its SHA-256 and size.
    ///
    /// * `urls` - the addresses, tried in order.
    ///
    /// Returns the file (deleted when dropped), or a message naming the address.
    pub fn fetch(&self, urls: &[String]) -> Result<Fetched, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let first = urls.first().cloned().unwrap_or_default();
        std::fs::create_dir_all(&self.work)
            .map_err(|error| format!("cannot create {}: {error}", self.work.display()))?;
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let name = first.rsplit('/').next().unwrap_or("download");
        let path = self.work.join(format!(
            "{}-{number}-{}",
            std::process::id(),
            safe_file_name(name)
        ));
        eprintln!("downloading {first}");
        let cancel = AtomicBool::new(false);
        self.downloader
            .download(urls, &path, &mut |_, _| {}, &cancel)
            .map_err(|error| format!("cannot download {first}: {error}"))?;
        let size = std::fs::metadata(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?
            .len();
        let sha256 = match sha256_file(&path) {
            Ok(sha256) => sha256,
            Err(error) => {
                let _ = std::fs::remove_file(&path);
                return Err(format!("cannot hash {}: {error}", path.display()));
            }
        };
        Ok(Fetched { path, size, sha256 })
    }

    /// Checks that an address still gives its file: HEAD, then a GET of the first byte when
    /// the server does not answer HEAD with success.
    ///
    /// * `url` - the address.
    pub fn link_state(&self, url: &str) -> LinkState {
        let head = match self.agent.head(url).call() {
            Ok(response) => response.status().as_u16(),
            Err(error) => return LinkState::Unknown(error.to_string()),
        };
        if (200..300).contains(&head) {
            return LinkState::Alive;
        }
        let ranged = match self.agent.get(url).header("Range", "bytes=0-0").call() {
            Ok(response) => response.status().as_u16(),
            Err(error) => return LinkState::Unknown(error.to_string()),
        };
        state_of(ranged)
    }
}

/// Returns what an HTTP status says about a link.
///
/// * `status` - the final status after redirects.
pub fn state_of(status: u16) -> LinkState {
    match status {
        200..=299 => LinkState::Alive,
        404 | 410 => LinkState::Dead(status),
        other => LinkState::Unknown(format!("HTTP {other}")),
    }
}

/// Returns a file name with only letters, digits, '.', '-' and '_'.
fn safe_file_name(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_404_and_410_make_a_link_dead() {
        assert_eq!(state_of(200), LinkState::Alive);
        assert_eq!(state_of(206), LinkState::Alive);
        assert_eq!(state_of(404), LinkState::Dead(404));
        assert_eq!(state_of(410), LinkState::Dead(410));
        assert_eq!(state_of(403), LinkState::Unknown("HTTP 403".to_owned()));
        assert_eq!(state_of(503), LinkState::Unknown("HTTP 503".to_owned()));
    }

    #[test]
    fn download_names_stay_plain() {
        assert_eq!(
            safe_file_name("getfile.jsp?fileid=12"),
            "getfile.jsp_fileid_12"
        );
    }
}
