//! The update check (roadmap 27.2): reads the newest published release of PenDevo on GitHub,
//! its `pendevo-manifest.json`, and compares its version with the running one.
//!
//! PenDevo checks once a day by itself (Settings › General › Updates, on by default) and when
//! the user clicks Check for updates. Drafts and pre-releases are never offered. The check only
//! reads: nothing is downloaded until the user clicks Update and restart (step 27.3).

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::download::DownloadError;
use crate::settings::{SettingsError, read_json, write_json};
use crate::update::manifest::{MANIFEST_FILE_NAME, ReleaseManifest, parse_manifest};

/// The GitHub Releases API answer for the newest published release (drafts and pre-releases
/// left out by GitHub).
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/pencodio/pendevo/releases/latest";

/// Release pages that may be opened from an answer.
pub const RELEASE_PAGES: &str = "https://github.com/pencodio/pendevo/releases/";

/// Where the files of a release are downloaded from.
pub const RELEASE_DOWNLOADS: &str = "https://github.com/pencodio/pendevo/releases/download/";

/// How long the automatic check waits after the last one: one day, in milliseconds.
pub const CHECK_INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;

/// How long the automatic check waits after one that failed (offline, rate limit): one hour,
/// in milliseconds (owner, 2026-12-05).
pub const RETRY_AFTER_FAILURE_MS: u64 = 60 * 60 * 1000;

/// The file next to the exe that names the local release server of the self-update test
/// (`release-test` builds only).
#[cfg(feature = "release-test")]
pub const TEST_SERVER_FILE: &str = "release-test-server.txt";

/// Returns the local release server of the self-update test, such as
/// `http://127.0.0.1:18990`, read from [`TEST_SERVER_FILE`] next to the running exe.
///
/// Returns the address, or `None` when there is no such file.
#[cfg(feature = "release-test")]
fn test_server() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let text = std::fs::read_to_string(exe.parent()?.join(TEST_SERVER_FILE)).ok()?;
    let address = text.trim().trim_end_matches('/').to_owned();
    address.starts_with("http://127.0.0.1:").then_some(address)
}

/// Returns where the newest release is asked for: [`LATEST_RELEASE_URL`] (the self-update
/// test's local server in `release-test` builds).
pub fn latest_release_url() -> String {
    #[cfg(feature = "release-test")]
    if let Some(server) = test_server() {
        return format!("{server}/repos/pencodio/pendevo/releases/latest");
    }
    LATEST_RELEASE_URL.to_owned()
}

/// Returns the start of every release page: [`RELEASE_PAGES`] (or the test server's).
pub fn release_pages() -> String {
    #[cfg(feature = "release-test")]
    if let Some(server) = test_server() {
        return format!("{server}/pencodio/pendevo/releases/");
    }
    RELEASE_PAGES.to_owned()
}

/// Returns the start of every release download: [`RELEASE_DOWNLOADS`] (or the test
/// server's).
pub fn release_downloads() -> String {
    #[cfg(feature = "release-test")]
    if let Some(server) = test_server() {
        return format!("{server}/pencodio/pendevo/releases/download/");
    }
    RELEASE_DOWNLOADS.to_owned()
}

/// The release notes are cut after this many characters.
const NOTES_LIMIT: usize = 20_000;

/// The file in the data folder that keeps the update check's state between starts.
const STATE_FILE_NAME: &str = "update-check.json";

/// A published release that is newer than the running PenDevo, with what installing it needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableUpdate {
    /// The version, for example `0.3.0` (no leading `v`).
    pub version: String,
    /// The release notes, as written on GitHub (Markdown).
    pub notes: String,
    /// The day it was published, `YYYY-MM-DD`; empty when GitHub did not say.
    pub published: String,
    /// The release page on GitHub.
    pub page: String,
    /// Where the release zip is downloaded from.
    pub zip_url: String,
    /// The release manifest: the zip's name, size and SHA-256.
    pub manifest: ReleaseManifest,
}

/// Why an update check failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    /// GitHub could not be reached: offline, a firewall or a timeout.
    #[error("GitHub could not be reached ({0}). Check the internet connection and try again.")]
    Offline(String),
    /// GitHub refused the request because too many were made from this address (HTTP 403 or
    /// 429 without a token).
    #[error("GitHub has limited how often this PC may ask. Try again in an hour.")]
    RateLimited,
    /// GitHub answered with another error status.
    #[error("GitHub answered with HTTP {0}. Try again later.")]
    Status(u16),
    /// The answer or the release cannot be used, for example a release without its manifest.
    #[error("{0}")]
    NotUsable(String),
    /// The user clicked Cancel.
    #[error("The check was cancelled.")]
    Cancelled,
}

impl CheckError {
    /// Turns a download error into the reason the check failed.
    ///
    /// * `error` - what the downloader reported.
    ///
    /// Returns the check error.
    pub fn from_download(error: DownloadError) -> CheckError {
        match error {
            DownloadError::Status {
                status: 403 | 429, ..
            } => CheckError::RateLimited,
            DownloadError::Status { status, .. } => CheckError::Status(status),
            DownloadError::Network { message, .. } => CheckError::Offline(message),
            DownloadError::Stalled { seconds, .. } => {
                CheckError::Offline(format!("no answer for {seconds} seconds"))
            }
            DownloadError::Cancelled => CheckError::Cancelled,
            other => CheckError::NotUsable(other.to_string()),
        }
    }
}

/// One asset of a release, as the Releases API lists it.
#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    browser_download_url: String,
}

/// The parts of a Releases API answer the check reads.
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// A newer release found in the Releases API answer, before its manifest is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerRelease {
    /// The version, without a leading `v`.
    pub version: String,
    /// The release notes.
    pub notes: String,
    /// The day it was published, `YYYY-MM-DD`.
    pub published: String,
    /// The release page.
    pub page: String,
    /// Where `pendevo-manifest.json` is downloaded from.
    pub manifest_url: String,
    /// The release's assets: name, size and download address.
    assets: Vec<(String, u64, String)>,
}

/// A version as major, minor and patch, with a pre-release part when there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Version {
    numbers: [u64; 3],
    pre: Option<String>,
}

/// Reads a version such as `0.3.0`, `v0.3.0` or `1.0.0-beta.1` (build metadata after `+`
/// is ignored).
///
/// * `text` - the version.
///
/// Returns the version, or `None` when it is not `major.minor.patch`.
fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let text = text.split('+').next().unwrap_or(text);
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_owned())),
        None => (text, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut numbers = [0u64; 3];
    for (slot, part) in numbers.iter_mut().zip(&parts) {
        if part.is_empty() || !part.chars().all(|character| character.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(Version { numbers, pre })
}

/// Compares two versions as semantic versions: numbers first, and a pre-release before its
/// release (`1.0.0-beta` < `1.0.0`).
///
/// * `first` - a version, with or without a leading `v`.
/// * `second` - the other version.
///
/// Returns how `first` compares to `second`, or `None` when either is not a version.
pub fn compare_versions(first: &str, second: &str) -> Option<Ordering> {
    let first = parse_version(first)?;
    let second = parse_version(second)?;
    let order = first
        .numbers
        .cmp(&second.numbers)
        .then_with(|| match (&first.pre, &second.pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left), Some(right)) => compare_pre_release(left, right),
        });
    Some(order)
}

/// Compares two pre-release parts dot by dot: numbers as numbers, below words.
///
/// * `first` - a pre-release part such as `beta.2`.
/// * `second` - the other one.
///
/// Returns how `first` compares to `second`.
fn compare_pre_release(first: &str, second: &str) -> Ordering {
    let left: Vec<&str> = first.split('.').collect();
    let right: Vec<&str> = second.split('.').collect();
    for (one, other) in left.iter().zip(&right) {
        let order = match (one.parse::<u64>(), other.parse::<u64>()) {
            (Ok(one), Ok(other)) => one.cmp(&other),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => one.cmp(other),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

/// Reads the Releases API answer for the newest release.
///
/// * `json` - the answer.
/// * `current` - the running PenDevo's version.
///
/// Returns the newer release, `None` when the running version is as new or newer (or the
/// answer is a draft or a pre-release), or why the answer cannot be used.
pub fn read_latest_release(json: &str, current: &str) -> Result<Option<NewerRelease>, CheckError> {
    let release: Release = serde_json::from_str(json).map_err(|error| {
        CheckError::NotUsable(format!("GitHub's answer could not be read: {error}"))
    })?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let Some(order) = compare_versions(&release.tag_name, current) else {
        return Err(CheckError::NotUsable(format!(
            "The newest release has no version PenDevo can read (\"{}\").",
            release.tag_name
        )));
    };
    if order != Ordering::Greater {
        return Ok(None);
    }
    let version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    let Some(manifest) = release
        .assets
        .iter()
        .find(|asset| asset.name == MANIFEST_FILE_NAME)
    else {
        return Err(CheckError::NotUsable(format!(
            "PenDevo {version} has no {MANIFEST_FILE_NAME}, so it cannot be installed from PenDevo. See its release page."
        )));
    };
    if !manifest
        .browser_download_url
        .starts_with(&release_downloads())
    {
        return Err(CheckError::NotUsable(format!(
            "The {MANIFEST_FILE_NAME} of PenDevo {version} is not in the PenDevo repository."
        )));
    }
    let pages = release_pages();
    let page = if release.html_url.starts_with(&pages) {
        release.html_url.clone()
    } else {
        format!("{pages}tag/{}", release.tag_name.trim())
    };
    let mut notes = release.body.unwrap_or_default().replace("\r\n", "\n");
    if notes.chars().count() > NOTES_LIMIT {
        notes = notes.chars().take(NOTES_LIMIT).collect::<String>();
        notes.push('…');
    }
    let published = release
        .published_at
        .as_deref()
        .and_then(|date| date.get(..10))
        .unwrap_or_default()
        .to_owned();
    Ok(Some(NewerRelease {
        version,
        notes: notes.trim().to_owned(),
        published,
        page,
        manifest_url: manifest.browser_download_url.clone(),
        assets: release
            .assets
            .into_iter()
            .map(|asset| (asset.name, asset.size, asset.browser_download_url))
            .collect(),
    }))
}

/// Reads a newer release's manifest and finds the zip it names among the release's files.
///
/// * `release` - the newer release from [`read_latest_release`].
/// * `manifest_text` - the content of its `pendevo-manifest.json`.
///
/// Returns the update, or why the release cannot be installed.
pub fn read_release_manifest(
    release: NewerRelease,
    manifest_text: &str,
) -> Result<AvailableUpdate, CheckError> {
    let version = &release.version;
    let manifest = parse_manifest(manifest_text).map_err(|error| {
        CheckError::NotUsable(format!("PenDevo {version} cannot be installed: {error}."))
    })?;
    if manifest.version != *version {
        return Err(CheckError::NotUsable(format!(
            "PenDevo {version} cannot be installed: its manifest is for version {}.",
            manifest.version
        )));
    }
    let Some((_, size, url)) = release
        .assets
        .iter()
        .find(|(name, _, _)| *name == manifest.file)
    else {
        return Err(CheckError::NotUsable(format!(
            "PenDevo {version} cannot be installed: the release has no {}.",
            manifest.file
        )));
    };
    if *size != manifest.size {
        return Err(CheckError::NotUsable(format!(
            "PenDevo {version} cannot be installed: {} is {size} bytes, its manifest says {}.",
            manifest.file, manifest.size
        )));
    }
    if !url.starts_with(&release_downloads()) {
        return Err(CheckError::NotUsable(format!(
            "PenDevo {version} cannot be installed: {} is not in the PenDevo repository.",
            manifest.file
        )));
    }
    Ok(AvailableUpdate {
        version: release.version.clone(),
        notes: release.notes,
        published: release.published,
        page: release.page,
        zip_url: url.clone(),
        manifest,
    })
}

/// Runs a whole check: the Releases API, then the manifest of a newer release.
///
/// * `fetch` - reads a text over HTTPS (the downloader in the app, fixtures in tests).
/// * `current` - the running PenDevo's version.
///
/// Returns the newer release, `None` when the running PenDevo is the newest (also when no
/// release is published yet), or why the check failed.
pub fn check(
    fetch: &mut dyn FnMut(&str) -> Result<String, DownloadError>,
    current: &str,
) -> Result<Option<AvailableUpdate>, CheckError> {
    let answer = match fetch(&latest_release_url()) {
        Ok(answer) => answer,
        // No release published yet.
        Err(DownloadError::Status { status: 404, .. }) => return Ok(None),
        Err(error) => return Err(CheckError::from_download(error)),
    };
    let Some(release) = read_latest_release(&answer, current)? else {
        return Ok(None);
    };
    let manifest = fetch(&release.manifest_url).map_err(CheckError::from_download)?;
    read_release_manifest(release, &manifest).map(Some)
}

/// What the update check keeps between starts, in `<data>\\update-check.json`: when it last
/// ran, the version the user skipped, and the newer release it found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateState {
    /// When the last check started, milliseconds since 1970.
    pub last_check_ms: Option<u64>,
    /// The version the user chose Skip this version for.
    pub skipped_version: Option<String>,
    /// The newer release the last check found.
    pub available: Option<AvailableUpdate>,
    /// When the automatic check tries again after it failed, milliseconds since 1970; `None`
    /// after a check that worked. It comes before the day is over (owner, 2026-12-05).
    pub retry_at_ms: Option<u64>,
    /// When Hide for 30 days of the old build notice ends, milliseconds since 1970
    /// (roadmap 36.4).
    pub old_notice_hidden_until_ms: Option<u64>,
    /// The last check that worked and found no newer release: this PenDevo was the newest
    /// then. The old build notice stays away for 30 days after it (roadmap 36.4).
    pub up_to_date: Option<UpToDateCheck>,
}

/// A check that worked and found no newer release than the running version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpToDateCheck {
    /// The version that was the newest.
    pub version: String,
    /// When the check found it, milliseconds since 1970.
    pub at_ms: u64,
}

impl UpdateState {
    /// Returns the file the state is kept in.
    ///
    /// * `data_dir` - PenDevo's data folder.
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(STATE_FILE_NAME)
    }

    /// Reads the state. A release that is not newer than the running PenDevo (it was just
    /// installed) is forgotten.
    ///
    /// * `data_dir` - PenDevo's data folder.
    /// * `current` - the running PenDevo's version.
    ///
    /// Returns the state; an empty one when the file is missing or cannot be read.
    pub fn load(data_dir: &Path, current: &str) -> UpdateState {
        let mut state: UpdateState = match read_json(&UpdateState::path(data_dir)) {
            Ok(Some(state)) => state,
            Ok(None) => UpdateState::default(),
            Err(error) => {
                tracing::warn!("{error}; the update check starts over");
                UpdateState::default()
            }
        };
        let still_newer = state.available.as_ref().is_some_and(|update| {
            compare_versions(&update.version, current) == Some(Ordering::Greater)
        });
        if !still_newer {
            state.available = None;
        }
        // A check for another version (before an update or a rollback) says nothing about
        // this one.
        if state
            .up_to_date
            .as_ref()
            .is_some_and(|check| check.version != current)
        {
            state.up_to_date = None;
        }
        state
    }

    /// Writes the state.
    ///
    /// * `data_dir` - PenDevo's data folder.
    ///
    /// Returns what went wrong, if anything.
    pub fn save(&self, data_dir: &Path) -> Result<(), SettingsError> {
        write_json(&UpdateState::path(data_dir), self)
    }

    /// Returns whether the automatic check is due: it never ran, ran a day or more ago, failed
    /// an hour or more ago, or the clock went back.
    ///
    /// * `now_ms` - the time now, milliseconds since 1970.
    pub fn is_due(&self, now_ms: u64) -> bool {
        match self.last_check_ms {
            None => true,
            Some(last) if now_ms < last => true,
            Some(last) => {
                let retry_due = self.retry_at_ms.is_some_and(|retry| now_ms >= retry);
                retry_due || now_ms - last >= CHECK_INTERVAL_MS
            }
        }
    }

    /// Notes that an automatic check failed: the next one is due an hour from now.
    ///
    /// * `now_ms` - the time now, milliseconds since 1970.
    pub fn note_failed_check(&mut self, now_ms: u64) {
        self.retry_at_ms = Some(now_ms + RETRY_AFTER_FAILURE_MS);
    }

    /// Notes that a check worked and found no newer release than the running version.
    ///
    /// * `current` - the running PenDevo's version.
    /// * `now_ms` - the time now, milliseconds since 1970.
    pub fn note_up_to_date(&mut self, current: &str, now_ms: u64) {
        self.up_to_date = Some(UpToDateCheck {
            version: current.to_owned(),
            at_ms: now_ms,
        });
    }

    /// Returns when a check last found that this PenDevo is the newest, milliseconds since
    /// 1970.
    pub fn up_to_date_checked_ms(&self) -> Option<u64> {
        self.up_to_date.as_ref().map(|check| check.at_ms)
    }

    /// Returns the newer release to show: the one found, unless the user skipped its version.
    pub fn shown(&self) -> Option<&AvailableUpdate> {
        self.available
            .as_ref()
            .filter(|update| self.skipped_version.as_deref() != Some(update.version.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "3f2ab7c41e9d0a6b5c8e7f1d2a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d";

    fn release_json(tag: &str, prerelease: bool, with_manifest: bool) -> String {
        let manifest = if with_manifest {
            format!(
                r#",{{"name":"pendevo-manifest.json","size":180,"browser_download_url":"https://github.com/pencodio/pendevo/releases/download/{tag}/pendevo-manifest.json"}}"#
            )
        } else {
            String::new()
        };
        let version = tag.trim_start_matches('v');
        format!(
            r###"{{"tag_name":"{tag}","draft":false,"prerelease":{prerelease},"body":"## Fixes\r\n- Faster start","published_at":"2026-12-04T10:21:33Z","html_url":"https://github.com/pencodio/pendevo/releases/tag/{tag}","assets":[{{"name":"pendevo-{version}-windows-x64.zip","size":19293798,"browser_download_url":"https://github.com/pencodio/pendevo/releases/download/{tag}/pendevo-{version}-windows-x64.zip"}}{manifest}]}}"###
        )
    }

    fn manifest_json(version: &str, size: u64) -> String {
        format!(
            r#"{{"version":"{version}","file":"pendevo-{version}-windows-x64.zip","size":{size},"sha256":"{SHA}"}}"#
        )
    }

    #[test]
    fn versions_compare_as_semver() {
        assert_eq!(compare_versions("0.10.0", "0.9.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("v1.2.3", "1.2.3"), Some(Ordering::Equal));
        assert_eq!(
            compare_versions("1.0.0-beta", "1.0.0"),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_versions("1.0.0-beta.2", "1.0.0-beta.10"),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_versions("1.0.0-alpha", "1.0.0-alpha.1"),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_versions("1.0.0+build.5", "1.0.0"),
            Some(Ordering::Equal)
        );
        assert_eq!(compare_versions("1.0", "1.0.0"), None);
        assert_eq!(compare_versions("latest", "1.0.0"), None);
    }

    #[test]
    fn a_newer_release_with_its_manifest_is_offered() {
        let json = release_json("v0.3.0", false, true);
        let mut asked = Vec::new();
        let mut fetch = |url: &str| -> Result<String, DownloadError> {
            asked.push(url.to_owned());
            if url == LATEST_RELEASE_URL {
                Ok(json.clone())
            } else {
                Ok(manifest_json("0.3.0", 19293798))
            }
        };
        let update = check(&mut fetch, "0.2.0").unwrap().unwrap();
        assert_eq!(update.version, "0.3.0");
        assert_eq!(update.published, "2026-12-04");
        assert_eq!(update.notes, "## Fixes\n- Faster start");
        assert_eq!(update.manifest.size, 19293798);
        assert!(
            update
                .zip_url
                .ends_with("/v0.3.0/pendevo-0.3.0-windows-x64.zip")
        );
        assert!(update.page.ends_with("/tag/v0.3.0"));
        assert_eq!(asked.len(), 2);
        assert!(asked[1].ends_with("/v0.3.0/pendevo-manifest.json"));
    }

    #[test]
    fn the_same_or_an_older_release_and_no_release_are_up_to_date() {
        let json = release_json("v0.3.0", false, true);
        let mut asked = 0;
        let mut fetch = |_: &str| -> Result<String, DownloadError> {
            asked += 1;
            Ok(json.clone())
        };
        assert_eq!(check(&mut fetch, "0.3.0").unwrap(), None);
        assert_eq!(check(&mut fetch, "0.4.0-beta").unwrap(), None);
        // The manifest is read only for a newer release.
        assert_eq!(asked, 2);

        let mut none = |url: &str| -> Result<String, DownloadError> {
            Err(DownloadError::Status {
                url: url.to_owned(),
                status: 404,
            })
        };
        assert_eq!(check(&mut none, "0.2.0").unwrap(), None);
    }

    #[test]
    fn drafts_and_pre_releases_are_never_offered() {
        let json = release_json("v0.3.0", true, true);
        assert_eq!(read_latest_release(&json, "0.2.0").unwrap(), None);
        let draft = json.replace(r#""draft":false"#, r#""draft":true"#);
        assert_eq!(read_latest_release(&draft, "0.2.0").unwrap(), None);
    }

    #[test]
    fn offline_and_rate_limits_are_told_apart() {
        let mut limited = |url: &str| -> Result<String, DownloadError> {
            Err(DownloadError::Status {
                url: url.to_owned(),
                status: 403,
            })
        };
        assert_eq!(check(&mut limited, "0.2.0"), Err(CheckError::RateLimited));
        let mut too_many = |url: &str| -> Result<String, DownloadError> {
            Err(DownloadError::Status {
                url: url.to_owned(),
                status: 429,
            })
        };
        assert_eq!(check(&mut too_many, "0.2.0"), Err(CheckError::RateLimited));
        let mut offline = |url: &str| -> Result<String, DownloadError> {
            Err(DownloadError::Network {
                url: url.to_owned(),
                message: "no such host".to_owned(),
            })
        };
        let error = check(&mut offline, "0.2.0").unwrap_err();
        assert_eq!(error, CheckError::Offline("no such host".to_owned()));
        assert!(error.to_string().contains("internet connection"));
    }

    #[test]
    fn a_release_that_cannot_be_installed_is_a_failed_check() {
        let without = release_json("v0.3.0", false, false);
        let error = read_latest_release(&without, "0.2.0").unwrap_err();
        assert!(
            error.to_string().contains("pendevo-manifest.json"),
            "{error}"
        );

        let json = release_json("v0.3.0", false, true);
        let release = read_latest_release(&json, "0.2.0").unwrap().unwrap();
        // The manifest is for another version.
        let error = read_release_manifest(release.clone(), &manifest_json("0.2.9", 19293798));
        assert!(error.unwrap_err().to_string().contains("0.2.9"));
        // The zip on GitHub has another size than the manifest says.
        let error = read_release_manifest(release, &manifest_json("0.3.0", 5)).unwrap_err();
        assert!(error.to_string().contains("5"), "{error}");

        // An asset outside the repository is never used.
        let moved = json.replace(
            "https://github.com/pencodio/pendevo/releases/download/v0.3.0/pendevo-manifest.json",
            "https://example.com/pendevo-manifest.json",
        );
        assert!(read_latest_release(&moved, "0.2.0").is_err());
        assert!(read_latest_release("not json", "0.2.0").is_err());
    }

    #[test]
    fn the_state_is_due_once_a_day_and_hides_a_skipped_version() {
        let mut state = UpdateState::default();
        assert!(state.is_due(1_000));
        state.last_check_ms = Some(1_000);
        assert!(!state.is_due(1_000 + CHECK_INTERVAL_MS - 1));
        assert!(state.is_due(1_000 + CHECK_INTERVAL_MS));
        // A clock set back counts as due.
        assert!(state.is_due(500));
        // A failed automatic check is tried again after an hour, not a day.
        state.note_failed_check(2_000);
        assert!(!state.is_due(2_000 + RETRY_AFTER_FAILURE_MS - 1));
        assert!(state.is_due(2_000 + RETRY_AFTER_FAILURE_MS));
        state.retry_at_ms = None;
        assert!(!state.is_due(2_000 + RETRY_AFTER_FAILURE_MS));

        let json = release_json("v0.3.0", false, true);
        let release = read_latest_release(&json, "0.2.0").unwrap().unwrap();
        let update = read_release_manifest(release, &manifest_json("0.3.0", 19293798)).unwrap();
        state.available = Some(update);
        assert!(state.shown().is_some());
        state.skipped_version = Some("0.3.0".to_owned());
        assert!(state.shown().is_none());
    }

    #[test]
    fn the_state_round_trips_and_forgets_an_installed_release() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-update-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(UpdateState::load(&folder, "0.2.0"), UpdateState::default());

        let json = release_json("v0.3.0", false, true);
        let release = read_latest_release(&json, "0.2.0").unwrap().unwrap();
        let update = read_release_manifest(release, &manifest_json("0.3.0", 19293798)).unwrap();
        let state = UpdateState {
            last_check_ms: Some(42),
            skipped_version: Some("0.2.5".to_owned()),
            available: Some(update),
            retry_at_ms: Some(77),
            old_notice_hidden_until_ms: Some(1_796_040_000_000),
            up_to_date: Some(UpToDateCheck {
                version: "0.2.0".to_owned(),
                at_ms: 1_796_000_000_000,
            }),
        };
        state.save(&folder).unwrap();
        assert_eq!(UpdateState::load(&folder, "0.2.0"), state);
        // After the update to 0.3.0 the release is no longer offered, and the newest check
        // of 0.2.0 says nothing about 0.3.0.
        let after = UpdateState::load(&folder, "0.3.0");
        assert_eq!(after.available, None);
        assert_eq!(after.up_to_date, None);
        assert_eq!(after.last_check_ms, Some(42));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
