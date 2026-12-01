//! Copy diagnostics and Check for updates (spec: Settings → Network and logs).

use super::{Core, Event};
use crate::api::{ClipboardText, NoticeLevel, OpenTarget};
use crate::catalog::compare_versions;
use crate::catalog::download::DownloadError;
use crate::diagnostics::{Machine, log_errors, report};
use crate::platform::windows::windows_version;

/// The GitHub Releases API of the PenDevo repository.
const LATEST_RELEASE: &str = "https://api.github.com/repos/pencodio/pendevo/releases/latest";
/// Release pages that may be opened from the answer.
const RELEASE_PAGES: &str = "https://github.com/pencodio/pendevo/releases/";

/// A published release that is newer than this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NewRelease {
    pub version: String,
    pub page: String,
}

/// Reads the answer of the Releases API.
///
/// * `json` - the answer.
/// * `current` - this build's version.
///
/// Returns the newer release, `None` when this build is the newest, or why the answer is
/// not usable.
pub(super) fn newer_release(json: &str, current: &str) -> Result<Option<NewRelease>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("The answer is not JSON: {error}"))?;
    let Some(tag) = value.get("tag_name").and_then(|tag| tag.as_str()) else {
        return Err("The answer has no version.".to_owned());
    };
    let version = tag.trim_start_matches(['v', 'V']).to_owned();
    if compare_versions(&version, current) != std::cmp::Ordering::Greater {
        return Ok(None);
    }
    let page = match value.get("html_url").and_then(|url| url.as_str()) {
        Some(url) if url.starts_with(RELEASE_PAGES) => url.to_owned(),
        _ => format!("{RELEASE_PAGES}latest"),
    };
    Ok(Some(NewRelease { version, page }))
}

impl Core {
    /// Builds the diagnostics report from the latest snapshot and hands it to the UI.
    ///
    /// * `scaling_percent` - the display scaling the window sees.
    pub(super) fn copy_diagnostics(&mut self, scaling_percent: Option<u32>) {
        self.publish();
        let snapshot = match self.slot.read() {
            Ok(guard) => std::sync::Arc::clone(&guard),
            Err(poisoned) => std::sync::Arc::clone(&poisoned.into_inner()),
        };
        let machine = Machine {
            windows: windows_version(),
            scaling_percent,
        };
        let text = report(&snapshot, &machine, &log_errors(&self.paths.app_log()));
        self.clipboard_id += 1;
        self.clipboard = Some(ClipboardText {
            id: self.clipboard_id,
            text,
        });
        self.notify(
            NoticeLevel::Success,
            "Diagnostics copied to the clipboard. Passwords, environment values and database names are left out.".to_owned(),
        );
    }

    /// Asks GitHub for the newest PenDevo release, on a worker thread. Runs only when the
    /// user clicks Check for updates; nothing is downloaded.
    pub(super) fn check_for_updates(&mut self) {
        if self.checking_updates {
            return;
        }
        self.checking_updates = true;
        let downloader = self.downloader.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = match downloader.get_text(LATEST_RELEASE) {
                Ok(json) => newer_release(&json, env!("CARGO_PKG_VERSION")),
                Err(DownloadError::Status { status: 404, .. }) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            let _ = events.send(Event::UpdateChecked { result });
        });
    }

    /// Tells the user what the update check found, and opens the release page of a newer
    /// release.
    ///
    /// * `result` - the newer release, none, or why the check failed.
    pub(super) fn on_update_checked(&mut self, result: Result<Option<NewRelease>, String>) {
        self.checking_updates = false;
        match result {
            Ok(Some(release)) => {
                self.notify(
                    NoticeLevel::Info,
                    format!(
                        "PenDevo {} is available. Its release page is open in your browser.",
                        release.version
                    ),
                );
                self.open(OpenTarget::Url(release.page));
            }
            Ok(None) => self.notify(
                NoticeLevel::Success,
                format!(
                    "PenDevo {} is the newest version.",
                    env!("CARGO_PKG_VERSION")
                ),
            ),
            Err(message) => self.notify(
                NoticeLevel::Error,
                format!("Cannot check for updates: {message}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_tag_is_reported() {
        let answer = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/pencodio/pendevo/releases/tag/v0.2.0"}"#;
        let release = newer_release(answer, "0.1.0").unwrap().unwrap();
        assert_eq!(release.version, "0.2.0");
        assert!(release.page.ends_with("/tag/v0.2.0"));
        assert_eq!(newer_release(answer, "0.2.0").unwrap(), None);
        assert_eq!(newer_release(answer, "0.10.0").unwrap(), None);

        // A page outside the repository is never opened.
        let odd = r#"{"tag_name":"9.0.0","html_url":"https://example.com/x"}"#;
        let release = newer_release(odd, "0.1.0").unwrap().unwrap();
        assert_eq!(
            release.page,
            "https://github.com/pencodio/pendevo/releases/latest"
        );
        assert!(newer_release("{}", "0.1.0").is_err());
    }
}
