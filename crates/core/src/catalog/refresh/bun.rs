//! Bun: its GitHub release list and the official `SHASUMS256.txt` of each chosen release.

use std::sync::atomic::AtomicBool;

use super::github::{GITHUB_RELEASES, GithubRelease};
use super::{SourceError, TextSource, fetch_all, find_checksum, is_plain_version, major_minor};
use crate::catalog::{ArchiveKind, ComponentKind, Release};

/// The oldest Bun minor line offered, as (major, minor). Bun 1.0 has no Windows build.
const BUN_OLDEST_LINE: (u32, u32) = (1, 1);

/// Reads the Bun release list (one request, so the unauthenticated GitHub limit is not a
/// worry) and the official `SHASUMS256.txt` of each chosen release.
///
/// * `source` - the HTTPS client.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
pub(super) fn refresh_bun(
    source: &dyn TextSource,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, SourceError> {
    let list = source.get_text(
        "https://api.github.com/repos/oven-sh/bun/releases?per_page=100",
        cancel,
    )?;
    let choices = choose_bun_versions(&list)?;
    let mut urls = Vec::new();
    for choice in &choices {
        urls.push(choice.shasums_url.clone());
    }
    let shasums = fetch_all(source, &urls, cancel);
    let mut releases = Vec::new();
    for (choice, shasums) in choices.into_iter().zip(shasums) {
        let shasums = shasums?;
        let Some(sha256) = find_checksum(&shasums, BUN_ZIP) else {
            continue;
        };
        releases.push(bun_release(choice, sha256));
    }
    Ok(releases)
}

/// The Windows x64 zip of a Bun release.
const BUN_ZIP: &str = "bun-windows-x64.zip";

/// Builds the catalog entry of a chosen Bun release.
///
/// * `choice` - the release picked from the list.
/// * `sha256` - its zip's hash from `SHASUMS256.txt`.
///
/// Returns the release.
pub fn bun_release(choice: BunChoice, sha256: String) -> Release {
    Release {
        kind: ComponentKind::Bun,
        version: choice.version,
        build: "windows x64".to_owned(),
        urls: vec![choice.zip_url],
        sha256: Some(sha256),
        sha256_source: None,
        sha1: None,
        archived: choice.archived,
        arch: Default::default(),
        size: choice.size,
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts: false,
        end_of_life_mark: false,
        support_until: None,
        note: None,
    }
}

/// A Bun release picked from the GitHub list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BunChoice {
    pub version: String,
    /// The Windows x64 zip.
    pub zip_url: String,
    /// The zip's size in bytes, as GitHub gives it.
    pub size: Option<u64>,
    /// The release's `SHASUMS256.txt`, which holds the official hash.
    pub shasums_url: String,
    /// The newest patch of an older minor line: an archived release.
    pub archived: bool,
}

/// Picks from the GitHub release list of Bun the three newest stable releases, then the
/// newest patch of every older minor line from 1.1 up, archived. Only releases with the
/// Windows x64 zip and `SHASUMS256.txt` are taken.
///
/// * `json` - the API answer (newest first, as GitHub lists it).
///
/// Returns the releases, newest first.
pub fn choose_bun_versions(json: &str) -> Result<Vec<BunChoice>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("Bun release list: {error}"))?;
    let mut choices: Vec<BunChoice> = Vec::new();
    for item in list {
        if item.draft || item.prerelease {
            continue;
        }
        let version = item.tag_name.trim_start_matches("bun-v").to_owned();
        if !is_plain_version(&version) {
            continue;
        }
        let Some(line) = major_minor(&version) else {
            continue;
        };
        if line < BUN_OLDEST_LINE {
            continue;
        }
        let zip = item.assets.iter().find(|asset| asset.name == BUN_ZIP);
        let shasums = item
            .assets
            .iter()
            .find(|asset| asset.name == "SHASUMS256.txt");
        let (Some(zip), Some(shasums)) = (zip, shasums) else {
            continue;
        };
        let archived = choices.len() >= GITHUB_RELEASES;
        let line_known = choices
            .iter()
            .any(|choice| major_minor(&choice.version) == Some(line));
        if archived && line_known {
            continue;
        }
        choices.push(BunChoice {
            version,
            zip_url: zip.browser_download_url.clone(),
            size: zip.size,
            shasums_url: shasums.browser_download_url.clone(),
            archived,
        });
    }
    Ok(choices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::validate;

    const BUN_RELEASES: &str = r#"[
      {"tag_name": "canary", "prerelease": true, "assets": []},
      {"tag_name": "bun-v1.4.5", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.5/bun-windows-x64.zip", "size": 54437990},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.5/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.4.4", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.4/bun-windows-x64.zip"},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.4/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.4.3", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.3/bun-windows-x64.zip"},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.3/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.4.2", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.2/bun-windows-x64.zip"},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.4.2/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.3.14", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.3.14/bun-windows-x64.zip"},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.3.14/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.3.13", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.3.13/bun-windows-x64.zip"},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.3.13/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.2.23", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.2.23/bun-windows-x64.zip"}]},
      {"tag_name": "bun-v1.2.22", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.2.22/bun-windows-x64.zip"},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.2.22/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.1.45", "assets": [
        {"name": "bun-windows-x64.zip", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.1.45/bun-windows-x64.zip"},
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.1.45/SHASUMS256.txt"}]},
      {"tag_name": "bun-v1.0.36", "assets": [
        {"name": "SHASUMS256.txt", "browser_download_url": "https://github.com/oven-sh/bun/releases/download/bun-v1.0.36/SHASUMS256.txt"}]}
    ]"#;

    #[test]
    fn bun_offers_three_releases_and_the_newest_patch_of_older_lines() {
        let choices = choose_bun_versions(BUN_RELEASES).unwrap();
        let listed: Vec<(&str, bool)> = choices
            .iter()
            .map(|choice| (choice.version.as_str(), choice.archived))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("1.4.5", false),
                ("1.4.4", false),
                ("1.4.3", false),
                ("1.3.14", true),
                ("1.2.22", true),
                ("1.1.45", true),
            ]
        );
        assert_eq!(
            choices[3].shasums_url,
            "https://github.com/oven-sh/bun/releases/download/bun-v1.3.14/SHASUMS256.txt"
        );
        let shasums = "18fcc939d73a68aa9891b437f90d3f65ca6e42ca146a4461d5fc4df8f117a60b  bun-darwin-aarch64.zip\n\
            A6F3F2D2B6D5DA33BBF39D4404365A30B6F356BDB5466E34E869F6F4688CC397  bun-windows-x64.zip\n\
            e53f7ccd2f1b336010e4c1d99576425c5004cb272b1394e98b672deeaa6a0069  bun-windows-x64-baseline.zip\n";
        let sha256 = find_checksum(shasums, BUN_ZIP).unwrap();
        let release = bun_release(choices[0].clone(), sha256);
        assert_eq!(
            release.sha256.as_deref(),
            Some("a6f3f2d2b6d5da33bbf39d4404365a30b6f356bdb5466e34e869f6f4688cc397")
        );
        assert_eq!(release.size, Some(54_437_990));
        assert!(!release.archived);
        assert!(validate(&release).is_ok());
    }
}
