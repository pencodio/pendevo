//! Refreshing version lists from the official sources (spec: "Version lists for PHP, Node,
//! Redis, Mailpit and Bun refresh from their official sources; Apache, Nginx and MySQL use a
//! built-in list"). Composer is refreshed too, from getcomposer.org.
//!
//! Runs only when the user presses Check for new versions. The parsers are plain functions,
//! tested with saved samples; [`refresh`] does the network part.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use serde_json::Value;

use crate::catalog::download::Downloader;
use crate::catalog::{ArchiveKind, ComponentKind, Release, validate};

/// PHP release series and the last day of their security support (php.net/supported-versions).
/// A series past its date is marked end of life. Add a line for each new series.
const PHP_END_OF_LIFE: [(&str, &str); 11] = [
    ("7.1", "2019-12-01"),
    ("7.2", "2020-11-30"),
    ("7.3", "2021-12-06"),
    ("7.4", "2022-11-28"),
    ("8.0", "2023-11-26"),
    ("8.1", "2025-12-31"),
    ("8.2", "2026-12-31"),
    ("8.3", "2027-12-31"),
    ("8.4", "2028-12-31"),
    ("8.5", "2029-12-31"),
    ("8.6", "2030-12-31"),
];

/// How many Node.js LTS lines are offered besides the newest release.
const NODE_LTS_LINES: usize = 3;

/// How many releases are taken from a GitHub release list.
const GITHUB_RELEASES: usize = 3;

/// The components whose versions a refresh reads from official sources. The others come
/// only from the built-in catalog and the user's extra file.
pub const REFRESHED_KINDS: [ComponentKind; 8] = [
    ComponentKind::Php,
    ComponentKind::Node,
    ComponentKind::Redis,
    ComponentKind::Mailpit,
    ComponentKind::Bun,
    ComponentKind::Adminer,
    ComponentKind::Cloudflared,
    ComponentKind::Composer,
];

/// What a refresh found.
#[derive(Debug, Default)]
pub struct RefreshReport {
    pub releases: Vec<Release>,
    /// Sources that could not be read, with the reason. The other sources still count.
    pub failures: Vec<(ComponentKind, String)>,
    /// The refresh was cancelled; the releases found so far must not be used.
    pub cancelled: bool,
}

/// Reads every official version list.
///
/// * `downloader` - the HTTPS client.
/// * `now_unix` - the current time in Unix seconds, for PHP end-of-life dates.
/// * `cancel` - set to `true` to stop; the request under way gives up at once.
///
/// Returns the releases found and the sources that failed, or a report marked cancelled.
pub fn refresh(downloader: &Downloader, now_unix: u64, cancel: &AtomicBool) -> RefreshReport {
    let cancelled = RefreshReport {
        cancelled: true,
        ..RefreshReport::default()
    };
    let mut report = RefreshReport::default();
    let today = date_from_unix(now_unix);

    let php = downloader
        .get_text_unless_cancelled(
            "https://windows.php.net/downloads/releases/releases.json",
            cancel,
        )
        .map_err(|error| error.to_string())
        .and_then(|text| parse_php_releases(&text, &today));
    add(&mut report, ComponentKind::Php, php);
    if cancel.load(Ordering::SeqCst) {
        return cancelled;
    }

    add(
        &mut report,
        ComponentKind::Node,
        refresh_node(downloader, cancel),
    );
    if cancel.load(Ordering::SeqCst) {
        return cancelled;
    }

    let github_sources = [
        (ComponentKind::Redis, "redis-windows/redis-windows"),
        (ComponentKind::Mailpit, "axllent/mailpit"),
        (ComponentKind::Bun, "oven-sh/bun"),
        (ComponentKind::Adminer, "vrana/adminer"),
        (ComponentKind::Cloudflared, "cloudflare/cloudflared"),
    ];
    for (kind, repository) in github_sources {
        let url = format!("https://api.github.com/repos/{repository}/releases?per_page=10");
        let releases = downloader
            .get_text_unless_cancelled(&url, cancel)
            .map_err(|error| error.to_string())
            .and_then(|text| parse_github_releases(&text, kind));
        add(&mut report, kind, releases);
        if cancel.load(Ordering::SeqCst) {
            return cancelled;
        }
    }

    add(
        &mut report,
        ComponentKind::Composer,
        refresh_composer(downloader, cancel),
    );
    if cancel.load(Ordering::SeqCst) {
        return cancelled;
    }
    report
}

/// Adds one source's result to the report, dropping entries that break the catalog rules.
fn add(report: &mut RefreshReport, kind: ComponentKind, result: Result<Vec<Release>, String>) {
    match result {
        Ok(releases) => {
            for release in releases {
                if validate(&release).is_ok() {
                    report.releases.push(release);
                }
            }
        }
        Err(message) => report.failures.push((kind, message)),
    }
}

fn refresh_node(downloader: &Downloader, cancel: &AtomicBool) -> Result<Vec<Release>, String> {
    let index = downloader
        .get_text_unless_cancelled("https://nodejs.org/dist/index.json", cancel)
        .map_err(|error| error.to_string())?;
    let mut releases = Vec::new();
    for choice in choose_node_versions(&index)? {
        let shasums_url = format!("https://nodejs.org/dist/v{}/SHASUMS256.txt", choice.version);
        let shasums = downloader
            .get_text_unless_cancelled(&shasums_url, cancel)
            .map_err(|error| error.to_string())?;
        let file_name = format!("node-v{}-win-x64.zip", choice.version);
        let Some(sha256) = find_checksum(&shasums, &file_name) else {
            continue;
        };
        releases.push(Release {
            kind: ComponentKind::Node,
            version: choice.version.clone(),
            build: "win x64".to_owned(),
            urls: vec![format!(
                "https://nodejs.org/dist/v{}/{file_name}",
                choice.version
            )],
            sha256: Some(sha256),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Default::default(),
            size: None,
            archive: ArchiveKind::Zip,
            root: None,
            skip: Vec::new(),
            file_name: None,
            lts: choice.lts_name.is_some(),
            end_of_life: false,
            note: choice.lts_name,
        });
    }
    Ok(releases)
}

fn refresh_composer(downloader: &Downloader, cancel: &AtomicBool) -> Result<Vec<Release>, String> {
    let versions = downloader
        .get_text_unless_cancelled("https://getcomposer.org/versions", cancel)
        .map_err(|error| error.to_string())?;
    let mut releases = Vec::new();
    for version in parse_composer_versions(&versions)? {
        let base = format!("https://getcomposer.org/download/{version}/composer.phar");
        let sha_text = downloader
            .get_text_unless_cancelled(&format!("{base}.sha256sum"), cancel)
            .map_err(|error| error.to_string())?;
        let Some(sha256) = find_checksum(&sha_text, "composer.phar") else {
            continue;
        };
        releases.push(Release {
            kind: ComponentKind::Composer,
            version,
            build: "phar".to_owned(),
            urls: vec![base],
            sha256: Some(sha256),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Default::default(),
            size: None,
            archive: ArchiveKind::File,
            root: None,
            skip: Vec::new(),
            file_name: Some("composer.phar".to_owned()),
            lts: false,
            end_of_life: false,
            note: None,
        });
    }
    Ok(releases)
}

/// Parses `windows.php.net/downloads/releases/releases.json`: the newest Non Thread Safe
/// x64 build of each series.
///
/// * `json` - the file's text.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
///
/// Returns one release per series.
pub fn parse_php_releases(json: &str, today: &str) -> Result<Vec<Release>, String> {
    let root: Value =
        serde_json::from_str(json).map_err(|error| format!("PHP release list: {error}"))?;
    let Some(series_map) = root.as_object() else {
        return Err("PHP release list: not a JSON object".to_owned());
    };
    let mut releases = Vec::new();
    for (series, details) in series_map {
        let Some(version) = details.get("version").and_then(Value::as_str) else {
            continue;
        };
        let Some(fields) = details.as_object() else {
            continue;
        };
        for (build_key, build) in fields {
            // "nts-vs17-x64": Non Thread Safe, the build php-cgi needs, compiled with VS17.
            let parts: Vec<&str> = build_key.split('-').collect();
            if parts.len() != 3 || parts[0] != "nts" || parts[2] != "x64" {
                continue;
            }
            let Some(zip) = build.get("zip") else {
                continue;
            };
            let (Some(path), Some(sha256)) = (
                zip.get("path").and_then(Value::as_str),
                zip.get("sha256").and_then(Value::as_str),
            ) else {
                continue;
            };
            let size = zip
                .get("size")
                .and_then(Value::as_str)
                .and_then(parse_megabytes);
            releases.push(Release {
                kind: ComponentKind::Php,
                version: version.to_owned(),
                build: format!("NTS x64 {}", parts[1].to_ascii_uppercase()),
                urls: vec![
                    format!("https://windows.php.net/downloads/releases/{path}"),
                    format!("https://windows.php.net/downloads/releases/archives/{path}"),
                ],
                sha256: Some(sha256.to_ascii_lowercase()),
                sha256_source: None,
                sha1: None,
                archived: false,
                arch: Default::default(),
                size,
                archive: ArchiveKind::Zip,
                root: None,
                skip: Vec::new(),
                file_name: None,
                lts: false,
                end_of_life: php_is_end_of_life(series, today),
                note: None,
            });
            break;
        }
    }
    Ok(releases)
}

/// Returns whether a PHP series is past its end of security support.
fn php_is_end_of_life(series: &str, today: &str) -> bool {
    for (known, last_day) in PHP_END_OF_LIFE {
        if known == series {
            return today > last_day;
        }
    }
    false
}

/// Parses sizes such as "33.74MB" into bytes.
fn parse_megabytes(text: &str) -> Option<u64> {
    let number: f64 = text.trim().trim_end_matches("MB").parse().ok()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    let bytes = (number * 1024.0 * 1024.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is finite and not negative, and a float-to-integer cast saturates"
    )]
    let bytes = bytes as u64;
    Some(bytes)
}

/// A Node.js version picked from the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeChoice {
    pub version: String,
    /// The LTS code name, such as "Krypton", for LTS releases.
    pub lts_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NodeIndexEntry {
    version: String,
    lts: Value,
    #[serde(default)]
    files: Vec<String>,
}

/// Picks from `nodejs.org/dist/index.json` the newest release and the newest version of
/// each of the latest LTS lines, all with a Windows x64 zip.
///
/// * `json` - the index's text (newest first, as nodejs.org publishes it).
///
/// Returns the versions without the leading "v".
pub fn choose_node_versions(json: &str) -> Result<Vec<NodeChoice>, String> {
    let entries: Vec<NodeIndexEntry> =
        serde_json::from_str(json).map_err(|error| format!("Node.js index: {error}"))?;
    let mut choices: Vec<NodeChoice> = Vec::new();
    let mut seen_majors: Vec<String> = Vec::new();
    let mut lts_lines = 0;
    for entry in entries {
        let version = entry.version.trim_start_matches('v').to_owned();
        // Pre-releases ("27.0.0-alpha.0") are never offered.
        if version.contains('-') || !entry.files.iter().any(|file| file == "win-x64-zip") {
            continue;
        }
        let major = version.split('.').next().unwrap_or_default().to_owned();
        if seen_majors.contains(&major) {
            continue;
        }
        seen_majors.push(major);
        let lts_name = entry.lts.as_str().map(str::to_owned);
        let is_newest = choices.is_empty();
        if lts_name.is_some() {
            if lts_lines == NODE_LTS_LINES {
                continue;
            }
            lts_lines += 1;
        } else if !is_newest {
            continue;
        }
        choices.push(NodeChoice { version, lts_name });
    }
    Ok(choices)
}

/// Finds a file's hash in a "hash  file" list (`SHASUMS256.txt`, `.sha256sum`).
///
/// * `text` - the list.
/// * `file_name` - the file to look for.
///
/// Returns the hash in lowercase.
pub fn find_checksum(text: &str, file_name: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        if name.trim_start_matches('*') == file_name {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
    /// "sha256:<hex>", published by GitHub for every asset.
    digest: Option<String>,
}

/// Parses a GitHub release list for Redis, Mailpit or Bun: the newest stable releases that
/// have the Windows x64 zip with a published SHA-256.
///
/// * `json` - the API answer.
/// * `kind` - which component the list is for.
///
/// Returns up to three releases.
pub fn parse_github_releases(json: &str, kind: ComponentKind) -> Result<Vec<Release>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("{kind} release list: {error}"))?;
    let mut releases = Vec::new();
    for item in list {
        if item.draft || item.prerelease || releases.len() == GITHUB_RELEASES {
            continue;
        }
        let mut archive = ArchiveKind::Zip;
        let mut file_name = None;
        let (version, asset_name, build) = match kind {
            ComponentKind::Redis => {
                let version = item.tag_name.clone();
                let name = format!("Redis-{version}-Windows-x64-msys2.zip");
                (version, name, "x64 msys2 (redis-windows)")
            }
            ComponentKind::Adminer => {
                // The build with every driver (MySQL and PostgreSQL) and every language.
                let version = item.tag_name.trim_start_matches('v').to_owned();
                let name = format!("adminer-{version}.php");
                archive = ArchiveKind::File;
                file_name = Some("adminer.php".to_owned());
                (version, name, "All drivers, all languages")
            }
            ComponentKind::Mailpit => (
                item.tag_name.trim_start_matches('v').to_owned(),
                "mailpit-windows-amd64.zip".to_owned(),
                "windows amd64",
            ),
            ComponentKind::Bun => (
                item.tag_name.trim_start_matches("bun-v").to_owned(),
                "bun-windows-x64.zip".to_owned(),
                "windows x64",
            ),
            ComponentKind::Cloudflared => {
                // A single exe, saved under a name without the platform.
                archive = ArchiveKind::File;
                file_name = Some("cloudflared.exe".to_owned());
                (
                    item.tag_name.clone(),
                    "cloudflared-windows-amd64.exe".to_owned(),
                    "windows amd64",
                )
            }
            ComponentKind::Php
            | ComponentKind::Apache
            | ComponentKind::Nginx
            | ComponentKind::Mysql
            | ComponentKind::Mariadb
            | ComponentKind::Postgresql
            | ComponentKind::Node
            | ComponentKind::Composer
            | ComponentKind::CaBundle => {
                return Err(format!("{kind} is not refreshed from GitHub"));
            }
        };
        let Some(asset) = item.assets.iter().find(|asset| asset.name == asset_name) else {
            continue;
        };
        let Some(sha256) = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
        else {
            continue;
        };
        releases.push(Release {
            kind,
            version,
            build: build.to_owned(),
            urls: vec![asset.browser_download_url.clone()],
            sha256: Some(sha256.to_ascii_lowercase()),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Default::default(),
            size: asset.size,
            archive,
            root: None,
            skip: Vec::new(),
            file_name,
            lts: false,
            end_of_life: false,
            note: None,
        });
    }
    Ok(releases)
}

#[derive(Debug, Deserialize)]
struct ComposerVersions {
    #[serde(default)]
    stable: Vec<ComposerVersion>,
}

#[derive(Debug, Deserialize)]
struct ComposerVersion {
    version: String,
}

/// Parses `getcomposer.org/versions`: the stable versions (the newest and the LTS line).
///
/// * `json` - the file's text.
///
/// Returns the version numbers.
pub fn parse_composer_versions(json: &str) -> Result<Vec<String>, String> {
    let versions: ComposerVersions =
        serde_json::from_str(json).map_err(|error| format!("Composer versions: {error}"))?;
    let mut list = Vec::new();
    for entry in versions.stable {
        if !list.contains(&entry.version) {
            list.push(entry.version);
        }
    }
    Ok(list)
}

/// Turns Unix seconds into a "YYYY-MM-DD" date (UTC).
///
/// * `seconds` - seconds since 1970-01-01.
///
/// Returns the date.
pub fn date_from_unix(seconds: u64) -> String {
    // Howard Hinnant's days-to-civil algorithm.
    // Dividing by 86 400 keeps the day count far below i64::MAX.
    let days = (seconds / 86_400).cast_signed() + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_refresh_reads_nothing_and_says_so() {
        let cancel = AtomicBool::new(true);
        let started = std::time::Instant::now();
        let report = refresh(&Downloader::new(), 1_796_083_200, &cancel);
        assert!(report.cancelled);
        assert!(report.releases.is_empty());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }

    const PHP_SAMPLE: &str = r#"{
      "8.1": {"version": "8.1.34",
        "ts-vs16-x64": {"zip": {"path": "php-8.1.34-Win32-vs16-x64.zip", "size": "29MB", "sha256": "1111111111111111111111111111111111111111111111111111111111111111"}},
        "nts-vs16-x64": {"zip": {"path": "php-8.1.34-nts-Win32-vs16-x64.zip", "size": "29.39MB", "sha256": "9CFE246CB144076C16F5913A3EF88A474C3DD7E60F0F0C8BB95FAF68674016CC"}}},
      "8.4": {"version": "8.4.28",
        "nts-vs17-x64": {"zip": {"path": "php-8.4.28-nts-Win32-vs17-x64.zip", "size": "33.74MB", "sha256": "c1f9280588b7b6ad7b518969022f0b0175f106fab9d0639ad0e4ce7cd47ac1ed"}},
        "nts-vs17-x86": {"zip": {"path": "php-8.4.28-nts-Win32-vs17-x86.zip", "size": "30MB", "sha256": "2222222222222222222222222222222222222222222222222222222222222222"}}},
      "8.6": {"version": "8.6.0", "source": {"path": "php-8.6.0-src.zip"}}
    }"#;

    #[test]
    fn php_takes_the_nts_x64_build_of_each_series() {
        let releases = parse_php_releases(PHP_SAMPLE, "2026-11-30").unwrap();
        assert_eq!(releases.len(), 2);
        let php81 = releases
            .iter()
            .find(|release| release.version == "8.1.34")
            .unwrap();
        assert_eq!(php81.build, "NTS x64 VS16");
        assert!(php81.urls[0].ends_with("/releases/php-8.1.34-nts-Win32-vs16-x64.zip"));
        assert!(php81.urls[1].contains("/archives/"));
        assert_eq!(
            php81.sha256.as_deref(),
            Some("9cfe246cb144076c16f5913a3ef88a474c3dd7e60f0f0c8bb95faf68674016cc")
        );
        assert!(php81.end_of_life);
        let php84 = releases
            .iter()
            .find(|release| release.version == "8.4.28")
            .unwrap();
        assert!(!php84.end_of_life);
        assert_eq!(php84.size, Some(35_378_954));
        for release in &releases {
            assert!(validate(release).is_ok());
        }
    }

    #[test]
    fn php_end_of_life_follows_the_date() {
        assert!(!php_is_end_of_life("8.2", "2026-12-31"));
        assert!(php_is_end_of_life("8.2", "2027-01-01"));
        assert!(
            !php_is_end_of_life("9.0", "2040-01-01"),
            "unknown series are not marked"
        );
    }

    const NODE_SAMPLE: &str = r#"[
      {"version": "v27.0.0-alpha.0", "lts": false, "files": ["win-x64-zip"]},
      {"version": "v26.13.1", "lts": "Lithium", "files": ["win-x64-zip", "win-x64-msi"]},
      {"version": "v26.13.0", "lts": "Lithium", "files": ["win-x64-zip"]},
      {"version": "v25.9.0", "lts": false, "files": ["win-x64-zip"]},
      {"version": "v24.22.3", "lts": "Krypton", "files": ["win-x64-zip"]},
      {"version": "v22.30.0", "lts": "Jod", "files": ["win-x64-zip"]},
      {"version": "v20.40.0", "lts": "Iron", "files": ["win-x64-zip"]},
      {"version": "v18.20.0", "lts": "Hydrogen", "files": ["win-x64-zip"]}
    ]"#;

    #[test]
    fn node_offers_the_newest_release_and_three_lts_lines() {
        let choices = choose_node_versions(NODE_SAMPLE).unwrap();
        let versions: Vec<&str> = choices
            .iter()
            .map(|choice| choice.version.as_str())
            .collect();
        assert_eq!(versions, vec!["26.13.1", "24.22.3", "22.30.0"]);
        assert_eq!(choices[0].lts_name.as_deref(), Some("Lithium"));
    }

    #[test]
    fn node_offers_a_newer_current_line_before_the_lts_lines() {
        let sample = r#"[
          {"version": "v27.1.0", "lts": false, "files": ["win-x64-zip"]},
          {"version": "v26.13.1", "lts": "Lithium", "files": ["win-x64-zip"]}
        ]"#;
        let choices = choose_node_versions(sample).unwrap();
        assert_eq!(
            choices[0],
            NodeChoice {
                version: "27.1.0".to_owned(),
                lts_name: None
            }
        );
        assert_eq!(choices[1].version, "26.13.1");
    }

    #[test]
    fn checksums_are_found_by_file_name() {
        let text = "aaaa  node-v26.13.1-x64.msi\nBBBB  node-v26.13.1-win-x64.zip\n";
        assert_eq!(
            find_checksum(text, "node-v26.13.1-win-x64.zip").as_deref(),
            Some("bbbb")
        );
        assert_eq!(
            find_checksum("cccc *composer.phar", "composer.phar").as_deref(),
            Some("cccc")
        );
        assert_eq!(find_checksum(text, "missing.zip"), None);
    }

    #[test]
    fn github_lists_skip_prereleases_and_assets_without_a_digest() {
        let sample = r#"[
          {"tag_name": "v1.35.0-beta", "prerelease": true, "assets": []},
          {"tag_name": "v1.34.0", "assets": [
            {"name": "mailpit-windows-amd64.zip", "browser_download_url": "https://github.com/axllent/mailpit/releases/download/v1.34.0/mailpit-windows-amd64.zip", "size": 100, "digest": "sha256:8f080d41374bf22686606374a0a483c8563c1bf29ae078179792392ff8c911d7"},
            {"name": "mailpit-linux-amd64.tar.gz", "browser_download_url": "https://example.org/x", "digest": "sha256:00"}]},
          {"tag_name": "v1.33.0", "assets": [
            {"name": "mailpit-windows-amd64.zip", "browser_download_url": "https://github.com/x.zip"}]}
        ]"#;
        let releases = parse_github_releases(sample, ComponentKind::Mailpit).unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].version, "1.34.0");
        assert_eq!(releases[0].size, Some(100));
    }

    #[test]
    fn github_asset_names_follow_each_project() {
        let redis = r#"[{"tag_name": "8.12.0", "assets": [{"name": "Redis-8.12.0-Windows-x64-msys2.zip",
            "browser_download_url": "https://github.com/r.zip", "digest": "sha256:867e67057399f016ca836379cfffba4f7ba6aeb410227f85c465071235f83140"}]}]"#;
        assert_eq!(
            parse_github_releases(redis, ComponentKind::Redis).unwrap()[0].version,
            "8.12.0"
        );
        let bun = r#"[{"tag_name": "bun-v1.4.5", "assets": [{"name": "bun-windows-x64.zip",
            "browser_download_url": "https://github.com/b.zip", "digest": "sha256:815ab45ec7f549abf87e6869584b506eab088e24225683957b7e150b47d6de30"}]}]"#;
        assert_eq!(
            parse_github_releases(bun, ComponentKind::Bun).unwrap()[0].version,
            "1.4.5"
        );
        let cloudflared = r#"[{"tag_name": "2026.11.2", "assets": [
            {"name": "cloudflared-windows-386.exe", "browser_download_url": "https://github.com/c386.exe", "digest": "sha256:272154d4b8a83a2a9bd55502ab27e721838c42772396751eb5a5fc4739c9f23a"},
            {"name": "cloudflared-windows-amd64.exe", "browser_download_url": "https://github.com/c.exe", "size": 55470800, "digest": "sha256:555b46c85582461d189cac30d14ad05480d612613801be9f110b8ce08c5b2113"}]}]"#;
        let found = parse_github_releases(cloudflared, ComponentKind::Cloudflared).unwrap();
        assert_eq!(found[0].version, "2026.11.2");
        assert_eq!(found[0].urls, vec!["https://github.com/c.exe".to_owned()]);
        assert_eq!(found[0].archive, ArchiveKind::File);
        assert_eq!(found[0].file_name.as_deref(), Some("cloudflared.exe"));
    }

    #[test]
    fn composer_versions_are_the_stable_list() {
        let sample = r#"{"stable": [{"path": "/download/2.11.3/composer.phar", "version": "2.11.3"},
            {"path": "/download/2.2.33/composer.phar", "version": "2.2.33"}],
            "preview": [{"version": "2.12.0-RC1"}]}"#;
        assert_eq!(
            parse_composer_versions(sample).unwrap(),
            vec!["2.11.3", "2.2.33"]
        );
    }

    #[test]
    fn unix_time_becomes_a_date() {
        assert_eq!(date_from_unix(0), "1970-01-01");
        assert_eq!(date_from_unix(951_782_400), "2000-02-29");
        assert_eq!(date_from_unix(1_796_083_200), "2026-12-01");
    }

    #[test]
    fn broken_lists_are_errors_not_panics() {
        assert!(parse_php_releases("[]", "2026-01-01").is_err());
        assert!(choose_node_versions("{}").is_err());
        assert!(parse_github_releases("null", ComponentKind::Bun).is_err());
        assert!(parse_composer_versions("").is_err());
    }
}
