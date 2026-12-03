//! Refreshing version lists from the official sources (spec: "Version lists for PHP, Node,
//! Redis, Mailpit and Bun refresh from their official sources; Apache, Nginx and MySQL use a
//! built-in list"). Composer (getcomposer.org), MariaDB (the downloads.mariadb.org REST API),
//! Adminer and cloudflared are refreshed too. Node.js, Bun, Composer and MariaDB offer the
//! newest patch of each older line as an archived release (design updates AB and AD).
//!
//! Runs only when the user presses Check for new versions. The parsers are plain functions,
//! tested with saved samples; [`refresh`] does the network part.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use serde_json::Value;

use crate::catalog::download::Downloader;
use crate::catalog::{ArchiveKind, ComponentKind, Release, compare_versions, validate};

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

/// How many Node.js LTS lines are offered besides the newest release. The other majors are
/// listed as older versions (shown with "Show older versions").
const NODE_LTS_LINES: usize = 3;

/// The oldest Node.js major offered.
const NODE_OLDEST_MAJOR: u32 = 10;

/// Node.js majors and the last day of their support (the official release schedule,
/// github.com/nodejs/Release, schedule.json). A major past its date is marked end of life.
/// Add a line for each new major.
const NODE_END_OF_LIFE: [(u32, &str); 18] = [
    (10, "2021-04-30"),
    (11, "2019-06-01"),
    (12, "2022-04-30"),
    (13, "2020-06-01"),
    (14, "2023-04-30"),
    (15, "2021-06-01"),
    (16, "2023-09-11"),
    (17, "2022-06-01"),
    (18, "2025-04-30"),
    (19, "2023-06-01"),
    (20, "2026-04-30"),
    (21, "2024-06-01"),
    (22, "2027-04-30"),
    (23, "2025-06-01"),
    (24, "2028-04-30"),
    (25, "2026-06-01"),
    (26, "2029-04-30"),
    (27, "2030-04-30"),
];

/// How many releases are taken from a GitHub release list. For Bun these are the listed
/// releases; the older minor lines come as archived releases.
const GITHUB_RELEASES: usize = 3;

/// The oldest Bun minor line offered, as (major, minor). Bun 1.0 has no Windows build.
const BUN_OLDEST_LINE: (u32, u32) = (1, 1);

/// The oldest MariaDB series offered, as (major, minor).
const MARIADB_OLDEST_SERIES: (u32, u32) = (10, 6);

/// The components whose versions a refresh reads from official sources. The others come
/// only from the built-in catalog and the user's extra file.
pub const REFRESHED_KINDS: [ComponentKind; 9] = [
    ComponentKind::Php,
    ComponentKind::Node,
    ComponentKind::Mariadb,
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
        refresh_node(downloader, &today, cancel),
    );
    if cancel.load(Ordering::SeqCst) {
        return cancelled;
    }

    let github_sources = [
        (ComponentKind::Redis, "redis-windows/redis-windows"),
        (ComponentKind::Mailpit, "axllent/mailpit"),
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
        ComponentKind::Bun,
        refresh_bun(downloader, cancel),
    );
    if cancel.load(Ordering::SeqCst) {
        return cancelled;
    }

    add(
        &mut report,
        ComponentKind::Composer,
        refresh_composer(downloader, &today, cancel),
    );
    if cancel.load(Ordering::SeqCst) {
        return cancelled;
    }

    add(
        &mut report,
        ComponentKind::Mariadb,
        refresh_mariadb(downloader, &today, cancel),
    );
    if cancel.load(Ordering::SeqCst) {
        return cancelled;
    }
    report
}

/// Reads several texts at the same time, so a check that needs one small file per line
/// takes about as long as one file.
///
/// * `downloader` - the HTTPS client.
/// * `urls` - the addresses to read.
/// * `cancel` - set to `true` to stop.
///
/// Returns one result per address, in the same order.
fn fetch_all(
    downloader: &Downloader,
    urls: &[String],
    cancel: &AtomicBool,
) -> Vec<Result<String, String>> {
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for url in urls {
            workers.push(scope.spawn(move || {
                downloader
                    .get_text_unless_cancelled(url, cancel)
                    .map_err(|error| error.to_string())
            }));
        }
        let mut results = Vec::new();
        for worker in workers {
            let result = match worker.join() {
                Ok(result) => result,
                Err(_) => Err("reading a version list failed".to_owned()),
            };
            results.push(result);
        }
        results
    })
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

/// Reads the Node.js index and the official SHA-256 of each chosen version. The
/// `SHASUMS256.txt` files (one per major) are read at the same time, so a check with every
/// major from 10 up takes about as long as one file.
///
/// * `downloader` - the HTTPS client.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error; one unreadable list fails the whole source, so
/// the releases found by the last check are kept.
fn refresh_node(
    downloader: &Downloader,
    today: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, String> {
    let index = downloader
        .get_text_unless_cancelled("https://nodejs.org/dist/index.json", cancel)
        .map_err(|error| error.to_string())?;
    let choices = choose_node_versions(&index)?;
    let mut urls = Vec::new();
    for choice in &choices {
        urls.push(format!(
            "https://nodejs.org/dist/v{}/SHASUMS256.txt",
            choice.version
        ));
    }
    let shasums = fetch_all(downloader, &urls, cancel);
    let mut releases = Vec::new();
    for (choice, shasums) in choices.into_iter().zip(shasums) {
        let shasums = shasums?;
        let file_name = format!("node-v{}-win-x64.zip", choice.version);
        let Some(sha256) = find_checksum(&shasums, &file_name) else {
            continue;
        };
        releases.push(node_release(choice, sha256, today));
    }
    Ok(releases)
}

/// Builds the catalog entry of a chosen Node.js version.
///
/// * `choice` - the version picked from the index.
/// * `sha256` - its zip's hash from `SHASUMS256.txt`.
/// * `today` - today's date as "YYYY-MM-DD", for the end-of-life mark.
///
/// Returns the release.
pub fn node_release(choice: NodeChoice, sha256: String, today: &str) -> Release {
    let file_name = format!("node-v{}-win-x64.zip", choice.version);
    Release {
        kind: ComponentKind::Node,
        end_of_life: node_is_end_of_life(&choice.version, today),
        urls: vec![format!(
            "https://nodejs.org/dist/v{}/{file_name}",
            choice.version
        )],
        version: choice.version,
        build: "win x64".to_owned(),
        sha256: Some(sha256),
        sha256_source: None,
        sha1: None,
        archived: choice.archived,
        arch: Default::default(),
        size: None,
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts: choice.lts_name.is_some(),
        note: choice.lts_name,
    }
}

/// Reads the Composer versions, the list of every Composer download and the official
/// `.sha256sum` of each chosen version.
///
/// * `downloader` - the HTTPS client.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
fn refresh_composer(
    downloader: &Downloader,
    today: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, String> {
    let versions = downloader
        .get_text_unless_cancelled("https://getcomposer.org/versions", cancel)
        .map_err(|error| error.to_string())?;
    let download_page = downloader
        .get_text_unless_cancelled("https://getcomposer.org/download/", cancel)
        .map_err(|error| error.to_string())?;
    let choices = choose_composer_versions(&versions, &download_page, today)?;
    let mut urls = Vec::new();
    for choice in &choices {
        urls.push(format!("{}.sha256sum", composer_url(&choice.version)));
    }
    let sums = fetch_all(downloader, &urls, cancel);
    let mut releases = Vec::new();
    for (choice, sum) in choices.into_iter().zip(sums) {
        let sum = sum?;
        let Some(sha256) = find_checksum(&sum, "composer.phar") else {
            continue;
        };
        releases.push(composer_release(choice, sha256));
    }
    Ok(releases)
}

/// Returns the download address of a Composer version.
fn composer_url(version: &str) -> String {
    format!("https://getcomposer.org/download/{version}/composer.phar")
}

/// Builds the catalog entry of a chosen Composer version.
///
/// * `choice` - the version picked from the lists.
/// * `sha256` - its phar's hash from `.sha256sum`.
///
/// Returns the release.
pub fn composer_release(choice: ComposerChoice, sha256: String) -> Release {
    Release {
        kind: ComponentKind::Composer,
        urls: vec![composer_url(&choice.version)],
        version: choice.version,
        build: "phar".to_owned(),
        sha256: Some(sha256),
        sha256_source: None,
        sha1: None,
        archived: choice.archived,
        arch: Default::default(),
        size: None,
        archive: ArchiveKind::File,
        root: None,
        skip: Vec::new(),
        file_name: Some("composer.phar".to_owned()),
        lts: choice.lts,
        end_of_life: choice.end_of_life,
        note: None,
    }
}

/// Reads the Bun release list (one request, so the unauthenticated GitHub limit is not a
/// worry) and the official `SHASUMS256.txt` of each chosen release.
///
/// * `downloader` - the HTTPS client.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
fn refresh_bun(downloader: &Downloader, cancel: &AtomicBool) -> Result<Vec<Release>, String> {
    let list = downloader
        .get_text_unless_cancelled(
            "https://api.github.com/repos/oven-sh/bun/releases?per_page=100",
            cancel,
        )
        .map_err(|error| error.to_string())?;
    let choices = choose_bun_versions(&list)?;
    let mut urls = Vec::new();
    for choice in &choices {
        urls.push(choice.shasums_url.clone());
    }
    let shasums = fetch_all(downloader, &urls, cancel);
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
        end_of_life: false,
        note: None,
    }
}

/// Reads the MariaDB release lists from the REST API and the files of the newest release of
/// each series, whose official SHA-256 the API gives.
///
/// * `downloader` - the HTTPS client.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
fn refresh_mariadb(
    downloader: &Downloader,
    today: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, String> {
    let all_releases = downloader
        .get_text_unless_cancelled(
            "https://downloads.mariadb.org/rest-api/mariadb/all-releases/?olderReleases=true",
            cancel,
        )
        .map_err(|error| error.to_string())?;
    let maintained = downloader
        .get_text_unless_cancelled("https://downloads.mariadb.org/rest-api/mariadb/", cancel)
        .map_err(|error| error.to_string())?;
    let choices = choose_mariadb_versions(&all_releases, &maintained, today)?;
    let mut urls = Vec::new();
    for choice in &choices {
        urls.push(format!(
            "https://downloads.mariadb.org/rest-api/mariadb/{}/",
            choice.version
        ));
    }
    let details = fetch_all(downloader, &urls, cancel);
    let mut releases = Vec::new();
    for (choice, details) in choices.into_iter().zip(details) {
        let details = details?;
        if let Some(release) = mariadb_release(choice, &details)? {
            releases.push(release);
        }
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

/// Returns whether a Node.js version's major is past its end of support.
///
/// * `version` - such as "18.20.8".
/// * `today` - today's date as "YYYY-MM-DD".
pub fn node_is_end_of_life(version: &str, today: &str) -> bool {
    let major = node_major(version);
    for (known, last_day) in NODE_END_OF_LIFE {
        if Some(known) == major {
            return today > last_day;
        }
    }
    false
}

/// Returns the major of a Node.js version ("18" of "18.20.8").
fn node_major(version: &str) -> Option<u32> {
    version.split('.').next()?.parse().ok()
}

/// A Node.js version picked from the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeChoice {
    pub version: String,
    /// The LTS code name, such as "Krypton", for LTS releases.
    pub lts_name: Option<String>,
    /// An older major, listed only with "Show older versions".
    pub archived: bool,
}

#[derive(Debug, Deserialize)]
struct NodeIndexEntry {
    version: String,
    lts: Value,
    #[serde(default)]
    files: Vec<String>,
}

/// Picks from `nodejs.org/dist/index.json` the newest version of every major from 10 up
/// that has a Windows x64 zip. The newest release and the latest LTS lines are listed as
/// usual; the other majors are marked archived.
///
/// * `json` - the index's text (newest first, as nodejs.org publishes it).
///
/// Returns the versions without the leading "v", newest first.
pub fn choose_node_versions(json: &str) -> Result<Vec<NodeChoice>, String> {
    let entries: Vec<NodeIndexEntry> =
        serde_json::from_str(json).map_err(|error| format!("Node.js index: {error}"))?;
    let mut choices: Vec<NodeChoice> = Vec::new();
    let mut seen_majors: Vec<u32> = Vec::new();
    let mut lts_lines = 0;
    for entry in entries {
        let version = entry.version.trim_start_matches('v').to_owned();
        // Pre-releases ("27.0.0-alpha.0") are never offered.
        if version.contains('-') || !entry.files.iter().any(|file| file == "win-x64-zip") {
            continue;
        }
        let Some(major) = node_major(&version) else {
            continue;
        };
        if major < NODE_OLDEST_MAJOR || seen_majors.contains(&major) {
            continue;
        }
        seen_majors.push(major);
        let lts_name = entry.lts.as_str().map(str::to_owned);
        let is_newest = choices.is_empty();
        let archived = if lts_name.is_some() && lts_lines < NODE_LTS_LINES {
            lts_lines += 1;
            false
        } else {
            !is_newest
        };
        choices.push(NodeChoice {
            version,
            lts_name,
            archived,
        });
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

/// Parses a GitHub release list for Redis, Mailpit, Adminer or cloudflared: the newest stable releases that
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
            | ComponentKind::Bun
            | ComponentKind::Composer
            | ComponentKind::CaBundle => {
                return Err(format!("{kind} is not refreshed from this list"));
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
struct ComposerVersion {
    version: String,
    #[serde(default)]
    lts: bool,
    #[serde(default)]
    eol: bool,
    #[serde(default, rename = "maintenance-until")]
    maintenance_until: Option<String>,
}

/// A Composer version picked from the lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerChoice {
    pub version: String,
    /// An older minor line, listed only with "Show older versions".
    pub archived: bool,
    /// The long-term support line (2.2).
    pub lts: bool,
    /// getcomposer.org marks the line end of life, or its maintenance date is past.
    pub end_of_life: bool,
}

/// Picks the Composer versions to offer: the stable versions of `getcomposer.org/versions`
/// (the newest and the LTS line) as listed releases, then the newest patch of every other
/// 2.x minor line from the download page and the last 1.x release, archived.
///
/// * `versions_json` - the text of `getcomposer.org/versions`.
/// * `download_page` - the HTML of `getcomposer.org/download/`, which links every version.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
///
/// Returns the versions, newest first.
pub fn choose_composer_versions(
    versions_json: &str,
    download_page: &str,
    today: &str,
) -> Result<Vec<ComposerChoice>, String> {
    let channels: std::collections::BTreeMap<String, Vec<ComposerVersion>> =
        serde_json::from_str(versions_json)
            .map_err(|error| format!("Composer versions: {error}"))?;
    let mut choices: Vec<ComposerChoice> = Vec::new();
    let mut add_version = |entry: &ComposerVersion, archived: bool| {
        let known = choices.iter().any(|choice| {
            crate::builds::series(&choice.version) == crate::builds::series(&entry.version)
        });
        if known || !is_plain_version(&entry.version) {
            return;
        }
        let past_maintenance = entry
            .maintenance_until
            .as_deref()
            .is_some_and(|last_day| today > last_day);
        choices.push(ComposerChoice {
            version: entry.version.clone(),
            archived,
            lts: entry.lts,
            end_of_life: entry.eol || past_maintenance,
        });
    };
    if let Some(stable) = channels.get("stable") {
        for entry in stable {
            add_version(entry, false);
        }
    }
    if let Some(version_one) = channels.get("1") {
        for entry in version_one {
            add_version(entry, true);
        }
    }
    for version in newest_patch_per_line(&composer_download_versions(download_page)) {
        if version.starts_with("2.") {
            let entry = ComposerVersion {
                version,
                lts: false,
                eol: false,
                maintenance_until: None,
            };
            add_version(&entry, true);
        }
    }
    if choices.is_empty() {
        return Err("Composer versions: no stable version".to_owned());
    }
    choices.sort_by(|first, second| compare_versions(&second.version, &first.version));
    Ok(choices)
}

/// Returns the versions the Composer download page links to
/// (`/download/2.10.3/composer.phar`), pre-releases left out.
fn composer_download_versions(page: &str) -> Vec<String> {
    let mut versions = Vec::new();
    for piece in page.split("/download/").skip(1) {
        let Some((version, rest)) = piece.split_once('/') else {
            continue;
        };
        if rest.starts_with("composer.phar\"") && is_plain_version(version) {
            versions.push(version.to_owned());
        }
    }
    versions
}

/// Returns whether a version is three numbers, such as "2.10.3" (no "-RC1").
fn is_plain_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty() && part.chars().all(|character| character.is_ascii_digit())
        })
}

/// Returns the major and minor of a version ("1.3" of "1.3.14").
fn major_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Returns the newest patch of each minor line, newest line first.
///
/// * `versions` - plain versions in any order.
fn newest_patch_per_line(versions: &[String]) -> Vec<String> {
    let mut newest: Vec<String> = Vec::new();
    for version in versions {
        let line = major_minor(version);
        match newest.iter_mut().find(|known| major_minor(known) == line) {
            Some(known) => {
                if compare_versions(version, known) == std::cmp::Ordering::Greater {
                    *known = version.clone();
                }
            }
            None => newest.push(version.clone()),
        }
    }
    newest.sort_by(|first, second| compare_versions(second, first));
    newest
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
    /// The newest patch of an older minor line, listed only with "Show older versions".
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

#[derive(Debug, Deserialize)]
struct MariadbAllReleases {
    releases: std::collections::BTreeMap<String, MariadbReleaseGroup>,
}

#[derive(Debug, Deserialize)]
struct MariadbReleaseGroup {
    #[serde(default)]
    children: Vec<MariadbReleaseEntry>,
}

#[derive(Debug, Deserialize)]
struct MariadbReleaseEntry {
    release_number: String,
    #[serde(default)]
    status: String,
}

#[derive(Debug, Deserialize)]
struct MariadbMaintained {
    major_releases: Vec<MariadbSeries>,
}

#[derive(Debug, Deserialize)]
struct MariadbSeries {
    release_id: String,
    #[serde(default)]
    release_support_type: Option<String>,
    #[serde(default)]
    release_eol_date: Option<String>,
}

/// A MariaDB version picked from the REST API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MariadbChoice {
    pub version: String,
    /// The series is past its end of life, so it is listed only with "Show older versions".
    pub end_of_life: bool,
    /// A long-term support series.
    pub lts: bool,
}

/// Picks the newest stable release of every MariaDB series from 10.6 up. A series is end of
/// life when the API no longer lists it as maintained, or when its end-of-life date is past.
///
/// * `all_releases` - the text of `rest-api/mariadb/all-releases/?olderReleases=true`.
/// * `maintained` - the text of `rest-api/mariadb/`: the maintained series and their support.
/// * `today` - today's date as "YYYY-MM-DD".
///
/// Returns one version per series, newest first.
pub fn choose_mariadb_versions(
    all_releases: &str,
    maintained: &str,
    today: &str,
) -> Result<Vec<MariadbChoice>, String> {
    let all: MariadbAllReleases = serde_json::from_str(all_releases)
        .map_err(|error| format!("MariaDB release list: {error}"))?;
    let maintained: MariadbMaintained = serde_json::from_str(maintained)
        .map_err(|error| format!("MariaDB series list: {error}"))?;
    let mut stable = Vec::new();
    for group in all.releases.values() {
        for entry in &group.children {
            let usable = entry.status == "stable"
                && is_plain_version(&entry.release_number)
                && major_minor(&entry.release_number)
                    .is_some_and(|series| series >= MARIADB_OLDEST_SERIES);
            if usable {
                stable.push(entry.release_number.clone());
            }
        }
    }
    let mut choices = Vec::new();
    for version in newest_patch_per_line(&stable) {
        let series = crate::builds::series(&version);
        let support = maintained
            .major_releases
            .iter()
            .find(|known| known.release_id == series);
        let end_of_life = match support {
            Some(known) => known
                .release_eol_date
                .as_deref()
                .is_some_and(|last_day| today > last_day),
            None => true,
        };
        let lts = support.is_some_and(|known| {
            known.release_support_type.as_deref() == Some("Long Term Support")
        });
        choices.push(MariadbChoice {
            version,
            end_of_life,
            lts,
        });
    }
    Ok(choices)
}

/// Builds the catalog entry of a chosen MariaDB version from its release details.
///
/// * `choice` - the version picked from the lists.
/// * `details` - the text of `rest-api/mariadb/<version>/`, with the files and their hashes.
///
/// Returns the release, or `None` when the version has no Windows x64 zip with a SHA-256.
pub fn mariadb_release(choice: MariadbChoice, details: &str) -> Result<Option<Release>, String> {
    let root: Value = serde_json::from_str(details)
        .map_err(|error| format!("MariaDB {}: {error}", choice.version))?;
    let file_name = format!("mariadb-{}-winx64.zip", choice.version);
    let files = root
        .get("release_data")
        .and_then(|data| data.get(&choice.version))
        .and_then(|release| release.get("files"))
        .and_then(Value::as_array);
    let Some(files) = files else {
        return Ok(None);
    };
    let sha256 = files
        .iter()
        .find(|file| file.get("file_name").and_then(Value::as_str) == Some(file_name.as_str()))
        .and_then(|file| file.get("checksum"))
        .and_then(|checksum| checksum.get("sha256sum"))
        .and_then(Value::as_str);
    let Some(sha256) = sha256 else {
        return Ok(None);
    };
    let version = choice.version;
    Ok(Some(Release {
        kind: ComponentKind::Mariadb,
        urls: vec![
            format!("https://downloads.mariadb.org/rest-api/mariadb/{version}/{file_name}"),
            format!("https://archive.mariadb.org/mariadb-{version}/winx64-packages/{file_name}"),
        ],
        version,
        build: "winx64".to_owned(),
        sha256: Some(sha256.to_ascii_lowercase()),
        sha256_source: None,
        sha1: None,
        archived: choice.end_of_life,
        arch: Default::default(),
        size: None,
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts: choice.lts,
        end_of_life: choice.end_of_life,
        note: None,
    }))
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
    fn node_offers_the_newest_patch_of_every_major_from_10() {
        let sample = r#"[
          {"version": "v27.0.0-alpha.0", "lts": false, "files": ["win-x64-zip"]},
          {"version": "v26.13.1", "lts": "Lithium", "files": ["win-x64-zip", "win-x64-msi"]},
          {"version": "v26.13.0", "lts": "Lithium", "files": ["win-x64-zip"]},
          {"version": "v25.9.0", "lts": false, "files": ["win-x64-zip"]},
          {"version": "v24.22.3", "lts": "Krypton", "files": ["win-x64-zip"]},
          {"version": "v22.30.0", "lts": "Jod", "files": ["win-x64-zip"]},
          {"version": "v20.40.0", "lts": "Iron", "files": ["win-x64-zip"]},
          {"version": "v18.20.1", "lts": "Hydrogen", "files": ["win-x64-zip"]},
          {"version": "v18.20.0", "lts": "Hydrogen", "files": ["win-x64-zip"]},
          {"version": "v17.9.1", "lts": false, "files": ["win-x64-msi"]},
          {"version": "v10.24.1", "lts": "Dubnium", "files": ["win-x64-zip"]},
          {"version": "v9.11.2", "lts": false, "files": ["win-x64-zip"]}
        ]"#;
        let choices = choose_node_versions(sample).unwrap();
        let listed: Vec<(&str, bool)> = choices
            .iter()
            .map(|choice| (choice.version.as_str(), choice.archived))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("26.13.1", false),
                ("25.9.0", true),
                ("24.22.3", false),
                ("22.30.0", false),
                ("20.40.0", true),
                ("18.20.1", true),
                ("10.24.1", true),
            ]
        );
        assert_eq!(choices[0].lts_name.as_deref(), Some("Lithium"));
        assert_eq!(choices[1].lts_name, None);
    }

    #[test]
    fn node_releases_carry_the_archived_flag_and_end_of_life() {
        let choices = choose_node_versions(NODE_SAMPLE).unwrap();
        let today = "2026-12-03";
        let mut releases = Vec::new();
        for choice in choices {
            releases.push(node_release(choice, "a".repeat(64), today));
        }
        let marks: Vec<(&str, bool, bool)> = releases
            .iter()
            .map(|release| {
                (
                    release.version.as_str(),
                    release.archived,
                    release.end_of_life,
                )
            })
            .collect();
        assert_eq!(
            marks,
            vec![
                ("26.13.1", false, false),
                ("25.9.0", true, true),
                ("24.22.3", false, false),
                ("22.30.0", false, false),
                ("20.40.0", true, true),
                ("18.20.0", true, true),
            ]
        );
        assert_eq!(
            releases[0].urls,
            vec!["https://nodejs.org/dist/v26.13.1/node-v26.13.1-win-x64.zip".to_owned()]
        );
        assert!(releases[0].lts);
        assert_eq!(releases[0].note.as_deref(), Some("Lithium"));
        for release in &releases {
            assert!(validate(release).is_ok());
        }
    }

    #[test]
    fn node_end_of_life_follows_the_release_schedule() {
        assert!(!node_is_end_of_life("20.40.0", "2026-04-30"));
        assert!(node_is_end_of_life("20.40.0", "2026-05-01"));
        assert!(node_is_end_of_life("10.24.1", "2026-12-03"));
        assert!(!node_is_end_of_life("24.22.3", "2026-12-03"));
        assert!(
            !node_is_end_of_life("40.0.0", "2040-01-01"),
            "a major missing from the schedule is not marked"
        );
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
                lts_name: None,
                archived: false,
            }
        );
        assert_eq!(choices[1].version, "26.13.1");
        assert!(!choices[1].archived);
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
        let cloudflared = r#"[{"tag_name": "2026.11.2", "assets": [
            {"name": "cloudflared-windows-386.exe", "browser_download_url": "https://github.com/c386.exe", "digest": "sha256:272154d4b8a83a2a9bd55502ab27e721838c42772396751eb5a5fc4739c9f23a"},
            {"name": "cloudflared-windows-amd64.exe", "browser_download_url": "https://github.com/c.exe", "size": 55470800, "digest": "sha256:555b46c85582461d189cac30d14ad05480d612613801be9f110b8ce08c5b2113"}]}]"#;
        let found = parse_github_releases(cloudflared, ComponentKind::Cloudflared).unwrap();
        assert_eq!(found[0].version, "2026.11.2");
        assert_eq!(found[0].urls, vec!["https://github.com/c.exe".to_owned()]);
        assert_eq!(found[0].archive, ArchiveKind::File);
        assert_eq!(found[0].file_name.as_deref(), Some("cloudflared.exe"));
    }

    const COMPOSER_VERSIONS: &str = r#"{
      "stable": [
        {"path": "/download/2.11.3/composer.phar", "version": "2.11.3", "lts": false, "maintenance": "bugfix", "maintenance-until": null},
        {"path": "/download/2.2.33/composer.phar", "version": "2.2.33", "lts": true, "maintenance": "critical-security", "maintenance-until": "2026-12-31"}],
      "preview": [{"path": "/download/2.12.0-RC1/composer.phar", "version": "2.12.0-RC1"}],
      "snapshot": [{"path": "/composer.phar", "version": "7d519e57e48c87bb871431940b7cd2564571fca4"}],
      "2.2": [{"path": "/download/2.2.33/composer.phar", "version": "2.2.33", "lts": true, "maintenance-until": "2026-12-31"}],
      "1": [{"path": "/download/1.10.28/composer.phar", "version": "1.10.28", "lts": false, "maintenance": "eol", "maintenance-until": "2026-05-30", "eol": true}]
    }"#;

    const COMPOSER_DOWNLOAD_PAGE: &str = r#"<table>
      <tr><td><a href="/download/2.12.0-RC1/composer.phar" title="Download version 2.12.0-RC1">2.12.0-RC1</a></td>
        <td><a href="/download/2.12.0-RC1/composer.phar.sha256sum">sha256</a></td></tr>
      <tr><td><a href="/download/2.11.3/composer.phar" title="Download version 2.11.3">2.11.3</a></td>
        <td><a href="/download/2.11.3/composer.phar.sha256sum">sha256</a></td></tr>
      <tr><td><a href="/download/2.10.3/composer.phar">2.10.3</a></td></tr>
      <tr><td><a href="/download/2.10.2/composer.phar">2.10.2</a></td></tr>
      <tr><td><a href="/download/2.9.8/composer.phar">2.9.8</a></td></tr>
      <tr><td><a href="/download/2.2.33/composer.phar">2.2.33</a></td></tr>
      <tr><td><a href="/download/2.2.9/composer.phar">2.2.9</a></td></tr>
      <tr><td><a href="/download/2.0.14/composer.phar">2.0.14</a></td></tr>
      <tr><td><a href="/download/2.0.0-alpha1/composer.phar">2.0.0-alpha1</a></td></tr>
      <tr><td><a href="/download/1.10.28/composer.phar">1.10.28</a></td></tr>
      <tr><td><a href="/download/1.9.3/composer.phar">1.9.3</a></td></tr>
    </table>"#;

    #[test]
    fn composer_offers_the_newest_patch_of_every_minor_line() {
        let choices =
            choose_composer_versions(COMPOSER_VERSIONS, COMPOSER_DOWNLOAD_PAGE, "2026-12-03")
                .unwrap();
        let listed: Vec<(&str, bool, bool, bool)> = choices
            .iter()
            .map(|choice| {
                (
                    choice.version.as_str(),
                    choice.archived,
                    choice.lts,
                    choice.end_of_life,
                )
            })
            .collect();
        assert_eq!(
            listed,
            vec![
                ("2.11.3", false, false, false),
                ("2.10.3", true, false, false),
                ("2.9.8", true, false, false),
                ("2.2.33", false, true, false),
                ("2.0.14", true, false, false),
                ("1.10.28", true, false, true),
            ]
        );
        let release = composer_release(choices[0].clone(), "b".repeat(64));
        assert_eq!(
            release.urls,
            vec!["https://getcomposer.org/download/2.11.3/composer.phar".to_owned()]
        );
        assert_eq!(release.file_name.as_deref(), Some("composer.phar"));
        assert!(validate(&release).is_ok());
    }

    #[test]
    fn composer_lts_line_ends_after_its_maintenance_date() {
        let choices =
            choose_composer_versions(COMPOSER_VERSIONS, COMPOSER_DOWNLOAD_PAGE, "2027-01-01")
                .unwrap();
        let lts = choices
            .iter()
            .find(|choice| choice.version == "2.2.33")
            .unwrap();
        assert!(lts.end_of_life);
        assert!(!lts.archived, "the stable list still names it");
    }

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

    const MARIADB_ALL_RELEASES: &str = r#"{"releases": {
      "13.2": {"text": "13.2", "children": [
        {"id": "mariadb-13.2.1", "release_number": "13.2.1", "status": "rc"}]},
      "13.1": {"text": "13.1", "children": [
        {"id": "mariadb-13.1.2", "release_number": "13.1.2", "status": "stable"},
        {"id": "mariadb-13.1.1", "release_number": "13.1.1", "status": "rc"}]},
      "12.3": {"text": "12.3", "children": [
        {"id": "mariadb-12.3.4", "release_number": "12.3.4", "status": "stable"},
        {"id": "mariadb-12.3.3", "release_number": "12.3.3", "status": "stable"}]},
      "11 Rolling": {"text": "11 Rolling", "children": [
        {"id": "mariadb-11.7.2", "release_number": "11.7.2", "status": "stable"},
        {"id": "mariadb-11.6.2", "release_number": "11.6.2", "status": "stable"}]},
      "MariaDB preview": {"text": "MariaDB preview", "children": [
        {"id": "mariadb-12.1.0", "release_number": "12.1.0", "status": "preview"}]},
      "11.6 Vector": {"text": "11.6 Vector", "children": [
        {"id": "mariadb-11.6.0-vector", "release_number": "11.6.0 Vector", "status": "preview"}]},
      "10.11": {"text": "10.11", "children": [
        {"id": "mariadb-10.11.20", "release_number": "10.11.20", "status": "stable"},
        {"id": "mariadb-10.11.9", "release_number": "10.11.9", "status": "stable"}]},
      "10.6": {"text": "10.6", "children": [
        {"id": "mariadb-10.6.28", "release_number": "10.6.28", "status": "stable"}]},
      "10.5": {"text": "10.5", "children": [
        {"id": "mariadb-10.5.29", "release_number": "10.5.29", "status": "stable"}]}
    }}"#;

    const MARIADB_MAINTAINED: &str = r#"{"major_releases": [
      {"release_id": "13.2", "release_name": "13.2", "release_status": "RC", "release_support_type": "Rolling", "release_eol_date": null},
      {"release_id": "13.1", "release_name": "13.1", "release_status": "Stable", "release_support_type": "Rolling", "release_eol_date": null},
      {"release_id": "12.3", "release_name": "12.3", "release_status": "Stable", "release_support_type": "Long Term Support", "release_eol_date": "2029-06-12"},
      {"release_id": "10.11", "release_name": "10.11", "release_status": "Stable", "release_support_type": "Long Term Support", "release_eol_date": "2028-02-16"}
    ]}"#;

    #[test]
    fn mariadb_offers_the_newest_stable_patch_of_every_series_from_10_6() {
        let choices =
            choose_mariadb_versions(MARIADB_ALL_RELEASES, MARIADB_MAINTAINED, "2026-12-03")
                .unwrap();
        let listed: Vec<(&str, bool, bool)> = choices
            .iter()
            .map(|choice| (choice.version.as_str(), choice.end_of_life, choice.lts))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("13.1.2", false, false),
                ("12.3.4", false, true),
                ("11.7.2", true, false),
                ("11.6.2", true, false),
                ("10.11.20", false, true),
                ("10.6.28", true, false),
            ]
        );
        let later = choose_mariadb_versions(MARIADB_ALL_RELEASES, MARIADB_MAINTAINED, "2028-02-17")
            .unwrap();
        let old_lts = later
            .iter()
            .find(|choice| choice.version == "10.11.20")
            .unwrap();
        assert!(old_lts.end_of_life, "past its end-of-life date");
    }

    #[test]
    fn mariadb_hash_comes_from_the_release_files() {
        let details = r#"{"release_data": {"10.6.28": {"release_id": "10.6.28", "files": [
          {"file_name": "mariadb-10.6.28-winx64.msi", "os": "Windows", "checksum": {"sha256sum": "1111111111111111111111111111111111111111111111111111111111111111"}},
          {"file_name": "galera-26.4.24/", "checksum": {"sha256sum": null}},
          {"file_name": "mariadb-10.6.28-winx64.zip", "os": "Windows", "checksum": {"md5sum": "add16d2d145c964f41b8fdf19b718181", "sha256sum": "694721F01B2BD90C6FA08EA39B2DD9053F408D44AFE30651D595DD423D622F26"}}
        ]}}}"#;
        let choice = MariadbChoice {
            version: "10.6.28".to_owned(),
            end_of_life: true,
            lts: false,
        };
        let release = mariadb_release(choice.clone(), details).unwrap().unwrap();
        assert_eq!(
            release.sha256.as_deref(),
            Some("694721f01b2bd90c6fa08ea39b2dd9053f408d44afe30651d595dd423d622f26")
        );
        assert_eq!(
            release.urls[0],
            "https://downloads.mariadb.org/rest-api/mariadb/10.6.28/mariadb-10.6.28-winx64.zip"
        );
        assert!(release.archived);
        assert!(release.end_of_life);
        assert!(validate(&release).is_ok());

        let no_zip = r#"{"release_data": {"10.6.28": {"files": []}}}"#;
        assert_eq!(mariadb_release(choice, no_zip).unwrap(), None);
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
        assert!(parse_github_releases("null", ComponentKind::Mailpit).is_err());
        assert!(choose_bun_versions("null").is_err());
        assert!(choose_composer_versions("", "", "2026-01-01").is_err());
        assert!(choose_mariadb_versions("{}", "{}", "2026-01-01").is_err());
        let choice = MariadbChoice {
            version: "10.6.28".to_owned(),
            end_of_life: false,
            lts: false,
        };
        assert!(mariadb_release(choice, "<html>").is_err());
    }
}
