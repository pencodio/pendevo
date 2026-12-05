//! Refreshing version lists from the official sources (spec: "Version lists for PHP, Node,
//! Redis, Mailpit and Bun refresh from their official sources; Apache, Nginx and MySQL use a
//! built-in list"). Composer (getcomposer.org), MariaDB (the downloads.mariadb.org REST API),
//! MongoDB (downloads.mongodb.org), MongoDB Shell, MongoDB Database Tools, Adminer,
//! cloudflared, Git for Windows and Meilisearch are refreshed too. Node.js, Bun, MariaDB,
//! MongoDB, Git and Meilisearch offer the newest patch of some older lines as archived releases
//! (design updates AB, AD, AN and AO); Composer, MongoDB Shell and MongoDB Database Tools offer
//! only their newest release.
//!
//! Runs only when the user presses Check for new versions (or runs `pendevo components refresh`, or
//! a command needs a version PenDevo does not list yet). Every source is read at the same time.
//! The parsers are plain functions, tested with saved samples; [`refresh_kinds`] does the network
//! part.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::catalog::download::{DownloadError, Downloader};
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
/// archived releases.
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

/// The MariaDB long-term support series from 10.6 up (mariadb.org/about/#maintenance-policy).
/// The REST API gives the support type only of the series it still maintains, so this table
/// tells which end-of-life series were LTS and stay offered. Add a line for each new LTS series.
const MARIADB_LTS_SERIES: [&str; 5] = ["10.6", "10.11", "11.4", "11.8", "12.3"];

/// MongoDB server series and the last day of their support (the MongoDB Server table of
/// mongodb.com/legal/support-policy/lifecycles, checked on 2026-12-04). `current.json` lists
/// every series MongoDB still publishes, but not which of them are past their end of life, so
/// this table says it. A series past its date is marked end of life and archived; a series
/// not in the table counts as supported. Add a line for each new series.
const MONGODB_END_OF_LIFE: [(&str, &str); 8] = [
    ("4.4", "2024-02-29"),
    ("5.0", "2024-10-31"),
    ("6.0", "2025-07-31"),
    ("7.0", "2027-08-31"),
    ("8.0", "2029-10-31"),
    ("8.2", "2026-07-31"),
    ("8.3", "2029-10-31"),
    ("9.0", "2031-10-31"),
];

/// What the MongoDB server zip holds that PenDevo leaves out (about 2.1 of the 2.3 GB of
/// 8.0.38 unpacked): debug symbols, the `mongos` router and the legacy `mongo` shell (PenDevo
/// runs a single `mongod` and uses MongoDB Shell), the Compass install script and the Visual C++
/// installer.
const MONGODB_SKIP: [&str; 6] = [
    "bin/*.pdb",
    "bin/mongos.exe",
    "bin/mongo.exe",
    "bin/Install-Compass.ps1",
    "bin/vc_redist.x64.exe",
    "bin/vcredist_x64.exe",
];

/// How many Git minor lines are offered: the newest, which Git for Windows maintains, and two
/// older ones marked end of life (roadmap milestone 31).
const GIT_LINES: usize = 3;

/// What the Git for Windows `.tar.bz2` holds that PenDevo leaves out: in 2.56.1(2), the LLVM
/// and Rust compiler libraries that came into `libexec/git-core` with the build tools (about
/// 226 MB; no program of Git loads them). The HTML manual stays, so `git help <command>` opens
/// its page in the browser. Builds up to 2.55 keep everything in `mingw64`, newer ones in
/// `ucrt64`.
const GIT_SKIP: [&str; 4] = [
    "mingw64/libexec/git-core/libLLVM-*.dll",
    "ucrt64/libexec/git-core/libLLVM-*.dll",
    "mingw64/libexec/git-core/rustc_driver-*.dll",
    "ucrt64/libexec/git-core/rustc_driver-*.dll",
];

/// How many Meilisearch minor lines are offered: the newest and two older ones marked end of
/// life (roadmap milestone 18, decision 3).
const MEILISEARCH_LINES: usize = 3;

/// The Windows program attached to every Meilisearch release.
const MEILISEARCH_ASSET: &str = "meilisearch-windows-amd64.exe";

/// The components whose versions a refresh reads from official sources. The others come
/// only from the built-in catalog and the user's extra file.
pub const REFRESHED_KINDS: [ComponentKind; 14] = [
    ComponentKind::Php,
    ComponentKind::Node,
    ComponentKind::Mariadb,
    ComponentKind::Mongodb,
    ComponentKind::Redis,
    ComponentKind::Mailpit,
    ComponentKind::Bun,
    ComponentKind::Adminer,
    ComponentKind::Cloudflared,
    ComponentKind::Composer,
    ComponentKind::Mongosh,
    ComponentKind::MongodbTools,
    ComponentKind::Git,
    ComponentKind::Meilisearch,
];

/// Reads version lists over HTTPS. The real one is [`Downloader`]; unit tests give saved
/// answers instead of the network.
pub trait TextSource: Sync {
    /// Reads a small text document, giving up as soon as `cancel` is set.
    ///
    /// * `url` - the HTTPS address.
    /// * `cancel` - set to `true` to stop.
    ///
    /// Returns the text, or why it could not be read.
    fn get_text(&self, url: &str, cancel: &AtomicBool) -> Result<String, DownloadError>;
}

impl TextSource for Downloader {
    fn get_text(&self, url: &str, cancel: &AtomicBool) -> Result<String, DownloadError> {
        self.get_text_unless_cancelled(url, cancel)
    }
}

/// Why one official source could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError {
    /// What went wrong and what to do next.
    pub message: String,
    /// The source could not be reached at all (no connection, a name that does not resolve, a
    /// server that sends nothing), as against a source that answered with an error or with
    /// something PenDevo cannot read.
    pub offline: bool,
}

impl From<DownloadError> for SourceError {
    fn from(error: DownloadError) -> SourceError {
        let offline = matches!(
            error,
            DownloadError::Network { .. } | DownloadError::Stalled { .. }
        );
        SourceError {
            message: error.to_string(),
            offline,
        }
    }
}

impl From<String> for SourceError {
    fn from(message: String) -> SourceError {
        SourceError {
            message,
            offline: false,
        }
    }
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// What one official source gave.
#[derive(Debug, Clone)]
pub struct SourceOutcome {
    pub kind: ComponentKind,
    /// How long reading it took.
    pub elapsed: Duration,
    /// The releases it lists that keep the catalog rules, or why it could not be read.
    pub result: Result<Vec<Release>, SourceError>,
}

/// What a refresh found.
#[derive(Debug, Default)]
pub struct RefreshReport {
    /// Each source that was read, in the order they finished.
    pub sources: Vec<SourceOutcome>,
    /// The refresh was cancelled; nothing it found may be used.
    pub cancelled: bool,
}

impl RefreshReport {
    /// Returns every release the sources that were read gave.
    pub fn releases(&self) -> Vec<Release> {
        let mut releases = Vec::new();
        for source in &self.sources {
            if let Ok(found) = &source.result {
                releases.extend(found.iter().cloned());
            }
        }
        releases
    }

    /// Returns the sources that could not be read, with the reason.
    pub fn failures(&self) -> Vec<(ComponentKind, SourceError)> {
        let mut failures = Vec::new();
        for source in &self.sources {
            if let Err(error) = &source.result {
                failures.push((source.kind, error.clone()));
            }
        }
        failures
    }

    /// Returns the components whose source was read.
    pub fn read_kinds(&self) -> Vec<ComponentKind> {
        self.sources
            .iter()
            .filter(|source| source.result.is_ok())
            .map(|source| source.kind)
            .collect()
    }
}

/// Reads every official version list, all at the same time.
///
/// * `source` - the HTTPS client.
/// * `now_unix` - the current time in Unix seconds, for end-of-life dates.
/// * `cancel` - set to `true` to stop; the requests under way give up at once.
///
/// Returns the releases found and the sources that failed, or a report marked cancelled.
pub fn refresh(source: &dyn TextSource, now_unix: u64, cancel: &AtomicBool) -> RefreshReport {
    refresh_kinds(source, &REFRESHED_KINDS, now_unix, cancel, &mut |_| {})
}

/// Reads the official version lists of some components, all at the same time (roadmap
/// 22.8a). Components no refresh reads (see [`REFRESHED_KINDS`]) are left out.
///
/// * `source` - the HTTPS client.
/// * `kinds` - the components to read.
/// * `now_unix` - the current time in Unix seconds, for end-of-life dates.
/// * `cancel` - set to `true` to stop; the requests under way give up at once.
/// * `on_source` - called on this thread with each source as soon as it is read, in the
///   order they finish; not called after a Cancel.
///
/// Returns every source's outcome, or a report marked cancelled.
pub fn refresh_kinds(
    source: &dyn TextSource,
    kinds: &[ComponentKind],
    now_unix: u64,
    cancel: &AtomicBool,
    on_source: &mut dyn FnMut(&SourceOutcome),
) -> RefreshReport {
    let today = date_from_unix(now_unix);
    let mut wanted: Vec<ComponentKind> = Vec::new();
    for kind in kinds {
        if REFRESHED_KINDS.contains(kind) && !wanted.contains(kind) {
            wanted.push(*kind);
        }
    }
    let mut sources = Vec::new();
    std::thread::scope(|scope| {
        let (sender, receiver) = std::sync::mpsc::channel();
        for kind in &wanted {
            let sender = sender.clone();
            let today = today.as_str();
            let kind = *kind;
            scope.spawn(move || {
                let started = Instant::now();
                let result = read_source(source, kind, today, cancel).map(|releases| {
                    releases
                        .into_iter()
                        .filter(|release| validate(release).is_ok())
                        .collect()
                });
                let _ = sender.send(SourceOutcome {
                    kind,
                    elapsed: started.elapsed(),
                    result,
                });
            });
        }
        drop(sender);
        for outcome in receiver {
            if !cancel.load(Ordering::SeqCst) {
                on_source(&outcome);
            }
            sources.push(outcome);
        }
    });
    if cancel.load(Ordering::SeqCst) {
        return RefreshReport {
            sources: Vec::new(),
            cancelled: true,
        };
    }
    RefreshReport {
        sources,
        cancelled: false,
    }
}

/// Returns the GitHub repository whose release list a component's versions come from, for
/// the components read from one GitHub list without anything else.
///
/// * `kind` - the component.
fn github_repository(kind: ComponentKind) -> Option<&'static str> {
    match kind {
        ComponentKind::Redis => Some("redis-windows/redis-windows"),
        ComponentKind::Mailpit => Some("axllent/mailpit"),
        ComponentKind::Adminer => Some("vrana/adminer"),
        ComponentKind::Cloudflared => Some("cloudflare/cloudflared"),
        ComponentKind::Mongosh => Some("mongodb-js/mongosh"),
        _ => None,
    }
}

/// Returns the site a component's version list comes from, for messages: "nodejs.org".
///
/// * `kind` - the component.
pub fn source_site(kind: ComponentKind) -> &'static str {
    match kind {
        ComponentKind::Php => "windows.php.net",
        ComponentKind::Node => "nodejs.org",
        ComponentKind::Composer => "getcomposer.org",
        ComponentKind::Mariadb => "downloads.mariadb.org",
        ComponentKind::Mongodb | ComponentKind::MongodbTools => "downloads.mongodb.org",
        _ => "github.com",
    }
}

/// Reads one component's official version list.
///
/// * `source` - the HTTPS client.
/// * `kind` - the component, one of [`REFRESHED_KINDS`].
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or why the list could not be read.
fn read_source(
    source: &dyn TextSource,
    kind: ComponentKind,
    today: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, SourceError> {
    if let Some(repository) = github_repository(kind) {
        let url = format!("https://api.github.com/repos/{repository}/releases?per_page=10");
        let text = source.get_text(&url, cancel)?;
        return Ok(parse_github_releases(&text, kind)?);
    }
    match kind {
        ComponentKind::Php => {
            let text = source.get_text(
                "https://windows.php.net/downloads/releases/releases.json",
                cancel,
            )?;
            Ok(parse_php_releases(&text, today)?)
        }
        ComponentKind::Node => refresh_node(source, today, cancel),
        ComponentKind::Git => {
            let text = source.get_text(
                "https://api.github.com/repos/git-for-windows/git/releases?per_page=100",
                cancel,
            )?;
            Ok(parse_git_releases(&text)?)
        }
        ComponentKind::Meilisearch => {
            let text = source.get_text(
                "https://api.github.com/repos/meilisearch/meilisearch/releases?per_page=100",
                cancel,
            )?;
            Ok(parse_meilisearch_releases(&text)?)
        }
        ComponentKind::Bun => refresh_bun(source, cancel),
        ComponentKind::Composer => refresh_composer(source, today, cancel),
        ComponentKind::Mariadb => refresh_mariadb(source, today, cancel),
        ComponentKind::Mongodb => {
            let text = source.get_text("https://downloads.mongodb.org/current.json", cancel)?;
            Ok(parse_mongodb_releases(&text, today)?)
        }
        ComponentKind::MongodbTools => {
            let text = source.get_text(
                "https://downloads.mongodb.org/tools/db/release.json",
                cancel,
            )?;
            Ok(parse_mongodb_tools(&text)?)
        }
        other => Err(SourceError::from(format!(
            "{} comes from PenDevo's built-in list, not from an official source.",
            other.display_name()
        ))),
    }
}

/// Reads several texts at the same time, so a check that needs one small file per line
/// takes about as long as one file.
///
/// * `source` - the HTTPS client.
/// * `urls` - the addresses to read.
/// * `cancel` - set to `true` to stop.
///
/// Returns one result per address, in the same order.
fn fetch_all(
    source: &dyn TextSource,
    urls: &[String],
    cancel: &AtomicBool,
) -> Vec<Result<String, SourceError>> {
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for url in urls {
            workers
                .push(scope.spawn(move || source.get_text(url, cancel).map_err(SourceError::from)));
        }
        let mut results = Vec::new();
        for worker in workers {
            let result = match worker.join() {
                Ok(result) => result,
                Err(_) => Err(SourceError::from(
                    "reading a version list failed".to_owned(),
                )),
            };
            results.push(result);
        }
        results
    })
}

/// Reads the Node.js index and the official SHA-256 of each chosen version. The
/// `SHASUMS256.txt` files (one per major) are read at the same time, so a check with every
/// major from 10 up takes about as long as one file.
///
/// * `source` - the HTTPS client.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error; one unreadable list fails the whole source, so
/// the releases found by the last check are kept.
fn refresh_node(
    source: &dyn TextSource,
    today: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, SourceError> {
    let index = source.get_text("https://nodejs.org/dist/index.json", cancel)?;
    let choices = choose_node_versions(&index)?;
    let mut urls = Vec::new();
    for choice in &choices {
        urls.push(format!(
            "https://nodejs.org/dist/v{}/SHASUMS256.txt",
            choice.version
        ));
    }
    let shasums = fetch_all(source, &urls, cancel);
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

/// Reads the Composer versions and the official `.sha256sum` of the chosen version.
///
/// * `source` - the HTTPS client.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
fn refresh_composer(
    source: &dyn TextSource,
    today: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, SourceError> {
    let versions = source.get_text("https://getcomposer.org/versions", cancel)?;
    let choice = choose_composer_version(&versions, today)?;
    let sum_url = format!("{}.sha256sum", composer_url(&choice.version));
    let sum = source.get_text(&sum_url, cancel)?;
    let Some(sha256) = find_checksum(&sum, "composer.phar") else {
        return Ok(Vec::new());
    };
    Ok(vec![composer_release(choice, sha256)])
}

/// Returns the download address of a Composer version.
fn composer_url(version: &str) -> String {
    format!("https://getcomposer.org/download/{version}/composer.phar")
}

/// Builds the catalog entry of a chosen Composer version.
///
/// * `choice` - the version picked from the list.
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
        archived: false,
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
/// * `source` - the HTTPS client.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
fn refresh_bun(source: &dyn TextSource, cancel: &AtomicBool) -> Result<Vec<Release>, SourceError> {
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
        end_of_life: false,
        note: None,
    }
}

/// Reads the MariaDB release lists from the REST API and the files of the newest release of
/// each series, whose official SHA-256 the API gives.
///
/// * `source` - the HTTPS client.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
fn refresh_mariadb(
    source: &dyn TextSource,
    today: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, SourceError> {
    let all_releases = source.get_text(
        "https://downloads.mariadb.org/rest-api/mariadb/all-releases/?olderReleases=true",
        cancel,
    )?;
    let maintained = source.get_text("https://downloads.mariadb.org/rest-api/mariadb/", cancel)?;
    let choices = choose_mariadb_versions(&all_releases, &maintained, today)?;
    let mut urls = Vec::new();
    for choice in &choices {
        urls.push(format!(
            "https://downloads.mariadb.org/rest-api/mariadb/{}/",
            choice.version
        ));
    }
    let details = fetch_all(source, &urls, cancel);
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
    /// An older major: an archived release.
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

/// Parses a GitHub release list for Redis, Mailpit, Adminer, cloudflared or MongoDB Shell: the
/// newest stable releases that have the Windows x64 download with a published SHA-256.
///
/// MongoDB Shell comes from GitHub rather than `downloads.mongodb.com/compass/mongosh.json`:
/// on 2026-12-04 that list gave a SHA-256 for the newest Windows zip (2.14.3) that the file
/// does not have, while the GitHub digest matches it. The zip is still downloaded from
/// MongoDB's own server first; both copies are the same file.
///
/// * `json` - the API answer.
/// * `kind` - which component the list is for.
///
/// Returns up to three releases; only the newest for MongoDB Shell, which PenDevo installs
/// itself.
pub fn parse_github_releases(json: &str, kind: ComponentKind) -> Result<Vec<Release>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("{kind} release list: {error}"))?;
    let limit = if kind == ComponentKind::Mongosh {
        1
    } else {
        GITHUB_RELEASES
    };
    let mut releases = Vec::new();
    for item in list {
        if item.draft || item.prerelease || releases.len() == limit {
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
            ComponentKind::Mongosh => {
                let version = item.tag_name.trim_start_matches('v').to_owned();
                if !is_plain_version(&version) {
                    continue;
                }
                let name = format!("mongosh-{version}-win32-x64.zip");
                (version, name, "win32 x64")
            }
            ComponentKind::Php
            | ComponentKind::Apache
            | ComponentKind::Nginx
            | ComponentKind::Mysql
            | ComponentKind::Mariadb
            | ComponentKind::Postgresql
            | ComponentKind::Mongodb
            | ComponentKind::Node
            | ComponentKind::Bun
            | ComponentKind::Composer
            | ComponentKind::CaBundle
            | ComponentKind::Git
            | ComponentKind::Meilisearch
            | ComponentKind::MongodbTools => {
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
        let mut urls = Vec::new();
        if kind == ComponentKind::Mongosh {
            urls.push(format!(
                "https://downloads.mongodb.com/compass/{}",
                asset.name
            ));
        }
        urls.push(asset.browser_download_url.clone());
        releases.push(Release {
            kind,
            version,
            build: build.to_owned(),
            urls,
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

/// The Composer version picked from `getcomposer.org/versions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerChoice {
    pub version: String,
    /// getcomposer.org marks the version as long-term support.
    pub lts: bool,
    /// getcomposer.org marks the line end of life, or its maintenance date is past.
    pub end_of_life: bool,
}

/// Picks the Composer version to offer from `getcomposer.org/versions`: the newest stable
/// 2.x version. Other lines are not offered, neither 1.x (Packagist.org shut down Composer 1
/// metadata on 2025-09-01) nor the 2.2 LTS line (design updates AD).
///
/// * `versions_json` - the text of `getcomposer.org/versions`.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
///
/// Returns the version, or an error when the text cannot be read or lists no stable version.
pub fn choose_composer_version(versions_json: &str, today: &str) -> Result<ComposerChoice, String> {
    let channels: std::collections::BTreeMap<String, Vec<ComposerVersion>> =
        serde_json::from_str(versions_json)
            .map_err(|error| format!("Composer versions: {error}"))?;
    let stable = channels
        .get("stable")
        .into_iter()
        .flatten()
        .filter(|entry| is_plain_version(&entry.version) && entry.version.starts_with("2."))
        .max_by(|first, second| compare_versions(&first.version, &second.version));
    let Some(stable) = stable else {
        return Err("Composer versions: no stable version".to_owned());
    };
    let past_maintenance = stable
        .maintenance_until
        .as_deref()
        .is_some_and(|last_day| today > last_day);
    Ok(ComposerChoice {
        version: stable.version.clone(),
        lts: stable.lts,
        end_of_life: stable.eol || past_maintenance,
    })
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
    /// The series is past its end of life; it is offered only when it was an LTS series.
    pub end_of_life: bool,
    /// A long-term support series.
    pub lts: bool,
}

/// Picks the newest stable release of every maintained MariaDB series and of every end-of-life
/// LTS series from 10.6 up; end-of-life short-term and rolling series are left out. A series is
/// end of life when the API no longer lists it as maintained, or when its end-of-life date is
/// past. The API gives the support type of a maintained series; [`MARIADB_LTS_SERIES`] tells
/// which end-of-life series were LTS.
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
        let lts = match support {
            Some(known) => known.release_support_type.as_deref() == Some("Long Term Support"),
            None => MARIADB_LTS_SERIES.contains(&series.as_str()),
        };
        if end_of_life && !lts {
            continue;
        }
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

#[derive(Debug, Deserialize)]
struct MongodbFeed {
    #[serde(default)]
    versions: Vec<MongodbFeedVersion>,
}

#[derive(Debug, Deserialize)]
struct MongodbFeedVersion {
    version: String,
    #[serde(default)]
    production_release: bool,
    #[serde(default)]
    release_candidate: bool,
    #[serde(default)]
    development_release: bool,
    #[serde(default)]
    downloads: Vec<MongodbFeedDownload>,
}

#[derive(Debug, Deserialize)]
struct MongodbFeedDownload {
    #[serde(default)]
    target: String,
    #[serde(default)]
    arch: String,
    #[serde(default)]
    edition: String,
    #[serde(default)]
    archive: Option<MongodbFeedArchive>,
}

#[derive(Debug, Deserialize)]
struct MongodbFeedArchive {
    url: String,
    #[serde(default)]
    sha256: Option<String>,
}

/// Parses `downloads.mongodb.org/current.json`: the newest production release of each MongoDB
/// server series that has the Windows x86_64 zip (Community edition) with a SHA-256. Series past
/// their end of life ([`MONGODB_END_OF_LIFE`]) are marked so and archived.
///
/// * `json` - the file's text.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
///
/// Returns one release per series, newest first.
pub fn parse_mongodb_releases(json: &str, today: &str) -> Result<Vec<Release>, String> {
    let feed: MongodbFeed =
        serde_json::from_str(json).map_err(|error| format!("MongoDB release list: {error}"))?;
    let mut newest: Vec<(String, String, String)> = Vec::new();
    for entry in feed.versions {
        let usable = entry.production_release
            && !entry.release_candidate
            && !entry.development_release
            && is_plain_version(&entry.version);
        if !usable {
            continue;
        }
        let zip = entry.downloads.iter().find_map(|download| {
            let windows = download.target == "windows"
                && download.arch == "x86_64"
                && download.edition == "base";
            if !windows {
                return None;
            }
            let archive = download.archive.as_ref()?;
            let sha256 = archive.sha256.as_deref()?;
            archive
                .url
                .ends_with(".zip")
                .then(|| (archive.url.clone(), sha256.to_ascii_lowercase()))
        });
        let Some((url, sha256)) = zip else {
            continue;
        };
        let series = crate::builds::series(&entry.version);
        match newest
            .iter_mut()
            .find(|(known, _, _)| crate::builds::series(known) == series)
        {
            Some(known) => {
                if compare_versions(&entry.version, &known.0) == std::cmp::Ordering::Greater {
                    *known = (entry.version, url, sha256);
                }
            }
            None => newest.push((entry.version, url, sha256)),
        }
    }
    newest.sort_by(|first, second| compare_versions(&second.0, &first.0));
    let mut releases = Vec::new();
    for (version, url, sha256) in newest {
        let end_of_life = mongodb_is_end_of_life(&version, today);
        releases.push(Release {
            kind: ComponentKind::Mongodb,
            version,
            build: "windows x86_64".to_owned(),
            urls: vec![url],
            sha256: Some(sha256),
            sha256_source: None,
            sha1: None,
            archived: end_of_life,
            arch: Default::default(),
            size: None,
            archive: ArchiveKind::Zip,
            root: None,
            skip: mongodb_skip(),
            file_name: None,
            lts: false,
            end_of_life,
            note: None,
        });
    }
    Ok(releases)
}

/// Returns the version of a Git for Windows release tag, written the way its downloads are
/// named: "v2.56.1.windows.1" gives "2.56.1", "v2.56.1.windows.2" gives "2.56.1.2".
///
/// * `tag` - the release tag.
///
/// Returns `None` for a tag of another form, such as a release candidate.
pub fn git_version_of_tag(tag: &str) -> Option<String> {
    let rest = tag.strip_prefix('v')?;
    let (git, release) = rest.split_once(".windows.")?;
    if !is_plain_version(git)
        || release.is_empty()
        || !release.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    if release == "1" {
        Some(git.to_owned())
    } else {
        Some(format!("{git}.{release}"))
    }
}

/// Parses the GitHub release list of Git for Windows: the newest release of each of the three
/// newest minor lines that has the 64-bit `.tar.bz2` with a published SHA-256. Pre-releases
/// (release candidates and the MinGit-only security releases) are left out. The newest line is
/// listed; the two older ones are marked end of life and archived, because Git for Windows
/// maintains only its newest release.
///
/// * `json` - the API answer, newest first.
///
/// Returns the releases, newest first.
pub fn parse_git_releases(json: &str) -> Result<Vec<Release>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("Git release list: {error}"))?;
    Ok(newest_release_per_line(
        list,
        GIT_LINES,
        git_version_of_tag,
        git_release,
    ))
}

/// Picks from a GitHub release list the newest release of each of the newest minor lines, for
/// components whose source maintains only its newest line (Git for Windows, Meilisearch).
/// Drafts and pre-releases are left out, and so are releases without a usable download. The
/// newest line is listed; the older ones are marked end of life and archived.
///
/// * `list` - the GitHub releases, in the API's order.
/// * `lines` - how many minor lines to offer.
/// * `version_of_tag` - reads the version from a release tag; `None` skips the release.
/// * `release_of` - builds the catalog entry of a release and its version; `None` when it
///   has no download with a published SHA-256.
///
/// Returns the releases, newest first.
fn newest_release_per_line(
    list: Vec<GithubRelease>,
    lines: usize,
    version_of_tag: fn(&str) -> Option<String>,
    release_of: fn(&GithubRelease, &str) -> Option<Release>,
) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for item in list {
        if item.draft || item.prerelease {
            continue;
        }
        let Some(version) = version_of_tag(&item.tag_name) else {
            continue;
        };
        let Some(line) = major_minor(&version) else {
            continue;
        };
        if let Some(known) = releases
            .iter_mut()
            .find(|known| major_minor(&known.version) == Some(line))
        {
            // GitHub lists by date, so a fix release of an older line can come later in the
            // list than a newer one; the highest version of the line wins.
            if compare_versions(&version, &known.version) != std::cmp::Ordering::Greater {
                continue;
            }
            if let Some(release) = release_of(&item, &version) {
                *known = release;
            }
            continue;
        }
        if let Some(release) = release_of(&item, &version) {
            releases.push(release);
        }
    }
    releases.sort_by(|first, second| compare_versions(&second.version, &first.version));
    releases.truncate(lines);
    for (index, release) in releases.iter_mut().enumerate() {
        let older_line = index > 0;
        release.end_of_life = older_line;
        release.archived = older_line;
    }
    releases
}

/// Builds the catalog entry of one Git for Windows release from its 64-bit `.tar.bz2`.
///
/// * `item` - the GitHub release.
/// * `version` - its version, from [`git_version_of_tag`].
///
/// Returns the release, or `None` when it has no such file with a SHA-256.
fn git_release(item: &GithubRelease, version: &str) -> Option<Release> {
    let asset_name = format!("Git-{version}-64-bit.tar.bz2");
    let asset = item.assets.iter().find(|asset| asset.name == asset_name)?;
    let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    Some(Release {
        kind: ComponentKind::Git,
        version: version.to_owned(),
        build: "64-bit".to_owned(),
        urls: vec![asset.browser_download_url.clone()],
        sha256: Some(sha256.to_ascii_lowercase()),
        sha256_source: None,
        sha1: None,
        archived: false,
        arch: Default::default(),
        size: asset.size,
        archive: ArchiveKind::TarBz2,
        root: None,
        skip: git_skip(),
        file_name: None,
        lts: false,
        end_of_life: false,
        note: None,
    })
}

/// Returns what PenDevo leaves out of a Git for Windows `.tar.bz2`, for [`Release::skip`].
pub fn git_skip() -> Vec<String> {
    GIT_SKIP.iter().map(|path| (*path).to_owned()).collect()
}

/// Returns the version of a Meilisearch release tag: "v1.59.0" gives "1.59.0".
///
/// * `tag` - the release tag.
///
/// Returns `None` for a tag of another form, such as "v1.60.0-rc.1".
pub fn meilisearch_version_of_tag(tag: &str) -> Option<String> {
    let version = tag.strip_prefix('v')?;
    if is_plain_version(version) {
        Some(version.to_owned())
    } else {
        None
    }
}

/// Parses the GitHub release list of Meilisearch: the newest release of each of the three
/// newest minor lines ("1.59") that has the Windows program with a published SHA-256. The
/// newest line is listed; the two older ones are marked end of life and archived, because
/// Meilisearch fixes only its newest release (roadmap milestone 18, decision 3).
///
/// * `json` - the API answer.
///
/// Returns the releases, newest first.
pub fn parse_meilisearch_releases(json: &str) -> Result<Vec<Release>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("Meilisearch release list: {error}"))?;
    Ok(newest_release_per_line(
        list,
        MEILISEARCH_LINES,
        meilisearch_version_of_tag,
        meilisearch_release,
    ))
}

/// Builds the catalog entry of one Meilisearch release from its Windows program, which is
/// installed as `meilisearch.exe` in `<data>\bin\meilisearch\meilisearch-<version>`.
///
/// * `item` - the GitHub release.
/// * `version` - its version, from [`meilisearch_version_of_tag`].
///
/// Returns the release, or `None` when it has no such file with a SHA-256.
fn meilisearch_release(item: &GithubRelease, version: &str) -> Option<Release> {
    let asset = item
        .assets
        .iter()
        .find(|asset| asset.name == MEILISEARCH_ASSET)?;
    let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    Some(Release {
        kind: ComponentKind::Meilisearch,
        version: version.to_owned(),
        build: "windows amd64".to_owned(),
        urls: vec![asset.browser_download_url.clone()],
        sha256: Some(sha256.to_ascii_lowercase()),
        sha256_source: None,
        sha1: None,
        archived: false,
        arch: Default::default(),
        size: asset.size,
        archive: ArchiveKind::File,
        root: None,
        skip: Vec::new(),
        file_name: Some("meilisearch.exe".to_owned()),
        lts: false,
        end_of_life: false,
        note: None,
    })
}

/// Returns what PenDevo leaves out of a MongoDB server zip, for [`Release::skip`].
pub fn mongodb_skip() -> Vec<String> {
    MONGODB_SKIP.iter().map(|path| (*path).to_owned()).collect()
}

/// Returns whether a MongoDB version's series is past its end of life.
///
/// * `version` - such as "6.0.30".
/// * `today` - today's date as "YYYY-MM-DD".
pub fn mongodb_is_end_of_life(version: &str, today: &str) -> bool {
    let series = crate::builds::series(version);
    for (known, last_day) in MONGODB_END_OF_LIFE {
        if known == series {
            return today > last_day;
        }
    }
    false
}

#[derive(Debug, Deserialize)]
struct ToolsFeed {
    #[serde(default)]
    versions: Vec<ToolsFeedVersion>,
}

#[derive(Debug, Deserialize)]
struct ToolsFeedVersion {
    version: String,
    #[serde(default)]
    downloads: Vec<ToolsFeedDownload>,
}

#[derive(Debug, Deserialize)]
struct ToolsFeedDownload {
    #[serde(default)]
    name: String,
    #[serde(default)]
    arch: String,
    #[serde(default)]
    archive: Option<MongodbFeedArchive>,
}

/// Parses `downloads.mongodb.org/tools/db/release.json`: the newest MongoDB Database Tools
/// release that has the Windows x86_64 zip with a SHA-256. Only that one is offered, because
/// PenDevo installs the tools itself on the first MongoDB backup or import.
///
/// * `json` - the file's text.
///
/// Returns the release, or none when no version has the zip.
pub fn parse_mongodb_tools(json: &str) -> Result<Vec<Release>, String> {
    let feed: ToolsFeed = serde_json::from_str(json)
        .map_err(|error| format!("MongoDB Database Tools release list: {error}"))?;
    let mut best: Option<(String, String, String)> = None;
    for entry in feed.versions {
        if !is_plain_version(&entry.version) {
            continue;
        }
        let zip = entry.downloads.iter().find_map(|download| {
            if download.name != "windows" || download.arch != "x86_64" {
                return None;
            }
            let archive = download.archive.as_ref()?;
            let sha256 = archive.sha256.as_deref()?;
            archive
                .url
                .ends_with(".zip")
                .then(|| (archive.url.clone(), sha256.to_ascii_lowercase()))
        });
        let Some((url, sha256)) = zip else {
            continue;
        };
        let newer = match &best {
            Some((known, _, _)) => {
                compare_versions(&entry.version, known) == std::cmp::Ordering::Greater
            }
            None => true,
        };
        if newer {
            best = Some((entry.version, url, sha256));
        }
    }
    let Some((version, url, sha256)) = best else {
        return Ok(Vec::new());
    };
    Ok(vec![Release {
        kind: ComponentKind::MongodbTools,
        version,
        build: "windows x86_64".to_owned(),
        urls: vec![url],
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
        lts: false,
        end_of_life: false,
        note: None,
    }])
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

    /// A source for tests: answers every address with `answer`, after `delay`, and counts
    /// the addresses asked.
    struct FakeSource {
        delay: Duration,
        answer: fn(&str) -> Result<String, DownloadError>,
        asked: std::sync::Mutex<Vec<String>>,
    }

    impl FakeSource {
        fn new(delay_ms: u64, answer: fn(&str) -> Result<String, DownloadError>) -> Self {
            FakeSource {
                delay: Duration::from_millis(delay_ms),
                answer,
                asked: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    impl TextSource for FakeSource {
        fn get_text(&self, url: &str, _cancel: &AtomicBool) -> Result<String, DownloadError> {
            self.asked.lock().unwrap().push(url.to_owned());
            std::thread::sleep(self.delay);
            (self.answer)(url)
        }
    }

    fn unreachable(url: &str) -> Result<String, DownloadError> {
        Err(DownloadError::Network {
            url: url.to_owned(),
            message: "no route to host".to_owned(),
        })
    }

    #[test]
    fn a_refresh_by_kind_reads_only_those_sources() {
        let source = FakeSource::new(0, |_| Ok(PHP_SAMPLE.to_owned()));
        let mut seen = Vec::new();
        let report = refresh_kinds(
            &source,
            &[ComponentKind::Php, ComponentKind::Php, ComponentKind::Nginx],
            1_796_083_200,
            &AtomicBool::new(false),
            &mut |outcome| seen.push(outcome.kind),
        );
        // Nginx has no source to read, and PHP is read once.
        assert_eq!(seen, vec![ComponentKind::Php]);
        assert_eq!(report.read_kinds(), vec![ComponentKind::Php]);
        assert_eq!(report.releases().len(), 2);
        assert!(report.failures().is_empty());
        let asked = source.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("windows.php.net"), "{asked:?}");
    }

    #[test]
    fn the_sources_are_read_at_the_same_time() {
        let source = FakeSource::new(300, unreachable);
        let kinds = [
            ComponentKind::Php,
            ComponentKind::Composer,
            ComponentKind::Redis,
            ComponentKind::Mailpit,
            ComponentKind::Adminer,
        ];
        let started = Instant::now();
        let report = refresh_kinds(
            &source,
            &kinds,
            1_796_083_200,
            &AtomicBool::new(false),
            &mut |_| {},
        );
        // One after the other they would take 1.5 s.
        assert!(
            started.elapsed() < Duration::from_millis(1_200),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(report.sources.len(), kinds.len());
        assert!(
            report
                .sources
                .iter()
                .all(|outcome| outcome.elapsed >= Duration::from_millis(300))
        );
    }

    #[test]
    fn a_source_out_of_reach_is_told_apart_from_a_broken_list() {
        let source = FakeSource::new(0, |url| {
            if url.contains("getcomposer.org") {
                Ok("this is not a version list".to_owned())
            } else {
                unreachable(url)
            }
        });
        let report = refresh_kinds(
            &source,
            &[ComponentKind::Composer, ComponentKind::Node],
            1_796_083_200,
            &AtomicBool::new(false),
            &mut |_| {},
        );
        let failure = |kind: ComponentKind| {
            report
                .sources
                .iter()
                .find(|outcome| outcome.kind == kind)
                .and_then(|outcome| outcome.result.as_ref().err())
                .unwrap()
                .clone()
        };
        assert!(failure(ComponentKind::Node).offline);
        assert!(!failure(ComponentKind::Composer).offline);
        assert_eq!(report.failures().len(), 2);
        assert!(report.read_kinds().is_empty());
    }

    #[test]
    fn a_refresh_cancelled_while_it_reads_reports_nothing() {
        let cancel = AtomicBool::new(false);
        let source = FakeSource::new(200, unreachable);
        let mut reported = 0;
        let report = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                cancel.store(true, Ordering::SeqCst);
            });
            refresh_kinds(
                &source,
                &REFRESHED_KINDS,
                1_796_083_200,
                &cancel,
                &mut |_| reported += 1,
            )
        });
        assert!(report.cancelled);
        assert!(report.sources.is_empty());
        assert_eq!(reported, 0);
    }

    #[test]
    fn a_cancelled_refresh_reads_nothing_and_says_so() {
        let cancel = AtomicBool::new(true);
        let started = std::time::Instant::now();
        let report = refresh(&Downloader::new(), 1_796_083_200, &cancel);
        assert!(report.cancelled);
        assert!(report.sources.is_empty());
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

    /// Composer offers only the newest 2.x: not 1.10, not the 2.2 LTS line.
    #[test]
    fn composer_offers_only_the_newest_2_x() {
        let choice = choose_composer_version(COMPOSER_VERSIONS, "2026-12-03").unwrap();
        assert_eq!(
            choice,
            ComposerChoice {
                version: "2.11.3".to_owned(),
                lts: false,
                end_of_life: false,
            }
        );
        let release = composer_release(choice, "b".repeat(64));
        assert!(!release.archived);
        assert_eq!(
            release.urls,
            vec!["https://getcomposer.org/download/2.11.3/composer.phar".to_owned()]
        );
        assert_eq!(release.file_name.as_deref(), Some("composer.phar"));
        assert!(validate(&release).is_ok());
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
      "10.10": {"text": "10.10", "children": [
        {"id": "mariadb-10.10.7", "release_number": "10.10.7", "status": "stable"}]},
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

    /// MariaDB offers the maintained series and, of the end-of-life ones from 10.6 up, only the
    /// LTS series; end-of-life short-term and rolling series are left out.
    #[test]
    fn mariadb_offers_the_maintained_series_and_the_old_lts_series() {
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
                ("10.11.20", false, true),
                ("10.6.28", true, true),
            ]
        );
        let later = choose_mariadb_versions(MARIADB_ALL_RELEASES, MARIADB_MAINTAINED, "2028-02-17")
            .unwrap();
        let old_lts = later
            .iter()
            .find(|choice| choice.version == "10.11.20")
            .unwrap();
        assert!(old_lts.end_of_life, "past its end-of-life date");
        assert!(
            old_lts.lts,
            "an LTS series stays offered after its end of life"
        );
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
        assert!(choose_composer_version("", "2026-01-01").is_err());
        assert!(choose_mariadb_versions("{}", "{}", "2026-01-01").is_err());
        assert!(parse_mongodb_releases("null", "2026-01-01").is_err());
        assert!(parse_mongodb_releases(r#"{"versions": 3}"#, "2026-01-01").is_err());
        assert!(parse_mongodb_tools("null").is_err());
        assert!(parse_github_releases("{}", ComponentKind::Mongosh).is_err());
        let choice = MariadbChoice {
            version: "10.6.28".to_owned(),
            end_of_life: false,
            lts: false,
        };
        assert!(mariadb_release(choice, "<html>").is_err());
    }

    const MONGODB_SAMPLE: &str = r#"{"versions": [
      {"version": "9.1.0-rc0", "production_release": false, "release_candidate": true,
       "development_release": false, "downloads": [{"target": "windows", "arch": "x86_64",
       "edition": "base", "archive": {"url": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-9.1.0-rc0.zip",
       "sha256": "1111111111111111111111111111111111111111111111111111111111111111"}}]},
      {"version": "9.0.8", "production_release": true, "release_candidate": false,
       "development_release": false, "downloads": [
        {"target": "macos", "arch": "x86_64", "edition": "base", "archive": {
         "url": "https://fastdl.mongodb.org/osx/mongodb-macos-x86_64-9.0.8.tgz",
         "sha256": "2222222222222222222222222222222222222222222222222222222222222222"}},
        {"target": "windows", "arch": "x86_64", "edition": "enterprise", "archive": {
         "url": "https://downloads.mongodb.com/windows/mongodb-windows-x86_64-enterprise-9.0.8.zip",
         "sha256": "3333333333333333333333333333333333333333333333333333333333333333"}},
        {"target": "windows", "arch": "x86_64", "edition": "base",
         "msi": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-9.0.8-signed.msi",
         "archive": {"url": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-9.0.8.zip",
         "sha1": "6c66ede6cd6579f616cbfdee521257b1db744e38",
         "sha256": "EE18C81847EFEBD869564E8EC42CA37B0CAC7FE353C321969C5DB16C3B7E4E8E"}}]},
      {"version": "9.0.7", "production_release": true, "downloads": [{"target": "windows",
       "arch": "x86_64", "edition": "base", "archive": {
       "url": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-9.0.7.zip",
       "sha256": "4444444444444444444444444444444444444444444444444444444444444444"}}]},
      {"version": "8.2.12", "production_release": true, "downloads": [{"target": "windows",
       "arch": "x86_64", "edition": "base", "archive": {
       "url": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-8.2.12.zip",
       "sha256": "a45fca0ea0ff5dd8ab00bc10b103df33177cb519839e05f36dfe841a84cd21cd"}}]},
      {"version": "8.1.0", "production_release": false, "development_release": true,
       "downloads": [{"target": "windows", "arch": "x86_64", "edition": "base", "archive": {
       "url": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-8.1.0.zip",
       "sha256": "5555555555555555555555555555555555555555555555555555555555555555"}}]},
      {"version": "7.0.48", "production_release": true, "downloads": [{"target": "windows",
       "arch": "x86_64", "edition": "enterprise", "archive": {
       "url": "https://downloads.mongodb.com/windows/mongodb-windows-x86_64-enterprise-7.0.48.zip",
       "sha256": "6666666666666666666666666666666666666666666666666666666666666666"}}]},
      {"version": "6.0.30", "production_release": true, "downloads": [{"target": "windows",
       "arch": "x86_64", "edition": "base", "archive": {
       "url": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-6.0.30.zip"}}]},
      {"version": "4.4.32", "production_release": true, "downloads": [{"target": "windows",
       "arch": "x86_64", "edition": "base", "archive": {
       "url": "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-4.4.32.zip",
       "sha256": "0182e635d832e34edfe8c7c7f7c4d57436a2da8ba274767371366a2e94f1465d"}}]}
    ]}"#;

    /// The newest production release of each series with the Community Windows zip and its
    /// SHA-256; release candidates, development releases, the Enterprise zip and entries
    /// without a SHA-256 are never taken (milestone 17).
    #[test]
    fn mongodb_takes_the_newest_windows_zip_of_each_series() {
        let releases = parse_mongodb_releases(MONGODB_SAMPLE, "2026-12-04").unwrap();
        let listed: Vec<(&str, bool, bool)> = releases
            .iter()
            .map(|release| {
                (
                    release.version.as_str(),
                    release.end_of_life,
                    release.archived,
                )
            })
            .collect();
        assert_eq!(
            listed,
            vec![
                ("9.0.8", false, false),
                ("8.2.12", true, true),
                ("4.4.32", true, true),
            ]
        );
        let newest = &releases[0];
        assert_eq!(
            newest.urls,
            vec!["https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-9.0.8.zip"]
        );
        assert_eq!(
            newest.sha256.as_deref(),
            Some("ee18c81847efebd869564e8ec42ca37b0cac7fe353c321969c5db16c3b7e4e8e")
        );
        assert_eq!(newest.kind, ComponentKind::Mongodb);
        assert!(newest.skip.contains(&"bin/*.pdb".to_owned()));
        assert!(newest.skip.contains(&"bin/mongos.exe".to_owned()));
        for release in &releases {
            assert_eq!(validate(release), Ok(()), "{}", release.version);
        }
        assert!(parse_mongodb_releases("{ not json", "2026-12-04").is_err());
    }

    #[test]
    fn mongodb_end_of_life_follows_the_support_table() {
        assert!(!mongodb_is_end_of_life("8.2.12", "2026-07-31"));
        assert!(mongodb_is_end_of_life("8.2.12", "2026-08-01"));
        assert!(mongodb_is_end_of_life("6.0.30", "2026-12-04"));
        assert!(!mongodb_is_end_of_life("7.0.48", "2026-12-04"));
        assert!(mongodb_is_end_of_life("7.0.48", "2027-09-01"));
        assert!(!mongodb_is_end_of_life("8.0.38", "2026-12-04"));
        assert!(
            !mongodb_is_end_of_life("9.1.2", "2040-01-01"),
            "a series the table does not know counts as supported"
        );
    }

    const MONGODB_TOOLS_SAMPLE: &str = r#"{"versions": [
      {"version": "100.20.1", "downloads": [
        {"name": "rhel88", "arch": "x86_64", "archive": {
         "url": "https://fastdl.mongodb.org/tools/db/mongodb-database-tools-rhel88-x86_64-100.20.1.tgz",
         "sha256": "69de03f21d1c5db46b7082dd7929086d8b53ab3e3294b7c7c49402681a5e49f0"}},
        {"name": "windows", "arch": "x86_64", "archive": {
         "url": "https://fastdl.mongodb.org/tools/db/mongodb-database-tools-windows-x86_64-100.20.1.zip",
         "md5": "130889b571da31de48dd5a6627ff916c",
         "sha256": "5a1a8aa2c87ca0685ffdcad403601b110d495d44afe579473b8f75ec46621c80"},
         "package": {"url": "https://fastdl.mongodb.org/tools/db/mongodb-database-tools-windows-x86_64-100.20.1.msi",
         "sha256": "25a1ed6c860d876f0e14a507ff885d4da7f3cd47ac2cc97e2212c4a576fdc09a"}}]},
      {"version": "100.19.0", "downloads": [{"name": "windows", "arch": "x86_64", "archive": {
         "url": "https://fastdl.mongodb.org/tools/db/mongodb-database-tools-windows-x86_64-100.19.0.zip",
         "sha256": "7777777777777777777777777777777777777777777777777777777777777777"}}]},
      {"version": "100.21.0", "downloads": [{"name": "windows", "arch": "x86_64", "archive": {
         "url": "https://fastdl.mongodb.org/tools/db/mongodb-database-tools-windows-x86_64-100.21.0.zip"}}]}
    ]}"#;

    /// Only the newest Database Tools release with the Windows zip and its SHA-256: PenDevo
    /// installs it itself.
    #[test]
    fn mongodb_tools_take_the_newest_windows_zip() {
        let releases = parse_mongodb_tools(MONGODB_TOOLS_SAMPLE).unwrap();
        assert_eq!(releases.len(), 1);
        let tools = &releases[0];
        assert_eq!(tools.kind, ComponentKind::MongodbTools);
        assert_eq!(tools.version, "100.20.1");
        assert_eq!(
            tools.urls,
            vec![
                "https://fastdl.mongodb.org/tools/db/mongodb-database-tools-windows-x86_64-100.20.1.zip"
            ]
        );
        assert_eq!(
            tools.sha256.as_deref(),
            Some("5a1a8aa2c87ca0685ffdcad403601b110d495d44afe579473b8f75ec46621c80")
        );
        assert_eq!(validate(tools), Ok(()));
        assert!(
            parse_mongodb_tools(r#"{"versions": []}"#)
                .unwrap()
                .is_empty()
        );
    }

    /// The newest stable MongoDB Shell from GitHub, downloaded from MongoDB's server first and
    /// GitHub second, checked against GitHub's digest.
    #[test]
    fn mongosh_takes_only_the_newest_github_release() {
        let sample = r#"[
          {"tag_name": "v2.15.0-beta.0", "prerelease": true, "assets": []},
          {"tag_name": "v2.14.3", "assets": [
            {"name": "mongosh-2.14.3-win32-x64.zip", "size": 63471516,
             "browser_download_url": "https://github.com/mongodb-js/mongosh/releases/download/v2.14.3/mongosh-2.14.3-win32-x64.zip",
             "digest": "sha256:f45e7dd80269c436300e6c8501c13a3f482d8dca47dc2c363c083c939120bcf0"},
            {"name": "mongosh-2.14.3-win32-x64.zip.sig", "size": 833,
             "browser_download_url": "https://github.com/mongodb-js/mongosh/releases/download/v2.14.3/mongosh-2.14.3-win32-x64.zip.sig",
             "digest": "sha256:2bab1a29706127e6db798611676388b4ce6ae718f35c0a6573f383cd4783ccef"}]},
          {"tag_name": "v2.14.2", "assets": [
            {"name": "mongosh-2.14.2-win32-x64.zip", "size": 63452225,
             "browser_download_url": "https://github.com/mongodb-js/mongosh/releases/download/v2.14.2/mongosh-2.14.2-win32-x64.zip",
             "digest": "sha256:93072fa3466fdd309c3e40ec0b1e8b805a90ef7e455868320117b3d2c756a4bc"}]}
        ]"#;
        let releases = parse_github_releases(sample, ComponentKind::Mongosh).unwrap();
        assert_eq!(releases.len(), 1);
        let shell = &releases[0];
        assert_eq!(shell.version, "2.14.3");
        assert_eq!(
            shell.urls,
            vec![
                "https://downloads.mongodb.com/compass/mongosh-2.14.3-win32-x64.zip",
                "https://github.com/mongodb-js/mongosh/releases/download/v2.14.3/mongosh-2.14.3-win32-x64.zip",
            ]
        );
        assert_eq!(
            shell.sha256.as_deref(),
            Some("f45e7dd80269c436300e6c8501c13a3f482d8dca47dc2c363c083c939120bcf0")
        );
        assert_eq!(shell.size, Some(63_471_516));
        assert_eq!(validate(shell), Ok(()));
    }

    /// A trimmed copy of the git-for-windows/git release list of 2026-12-04: a release
    /// candidate, two Windows releases of 2.56.1, MinGit-only security releases (pre-releases
    /// without the full build), a release whose file has no digest, and four minor lines.
    const GIT_SAMPLE: &str = r#"[
      {"tag_name": "v2.98.0-rc0.windows.1", "prerelease": true, "draft": false, "assets": [
        {"name": "Git-2.98.0-rc0-64-bit.tar.bz2", "size": 207805291,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.98.0-rc0.windows.1/Git-2.98.0-rc0-64-bit.tar.bz2",
         "digest": "sha256:135661f0c96a622a25c598fc18b678422525d1908ecedd690eabafeaf18c1192"}]},
      {"tag_name": "v2.56.1.windows.2", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.56.1.2-64-bit.exe", "size": 1, "browser_download_url": "https://github.com/x/Git-2.56.1.2-64-bit.exe", "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"},
        {"name": "Git-2.56.1.2-64-bit.tar.bz2", "size": 207515373,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/Git-2.56.1.2-64-bit.tar.bz2",
         "digest": "sha256:72AF905D9B890C0D3F9D5107DAD790CC9A6218D9FD66514556CB790E5EA91875"}]},
      {"tag_name": "v2.56.1.windows.1", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.56.1-64-bit.tar.bz2", "size": 124091126,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.1/Git-2.56.1-64-bit.tar.bz2",
         "digest": "sha256:d7d89e69855f00e73d957b513c49538a420c465c84b9d212cf1add400eecdf54"}]},
      {"tag_name": "v2.55.0.windows.5", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.55.0.5-64-bit.tar.bz2", "size": 117482532,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.55.0.windows.5/Git-2.55.0.5-64-bit.tar.bz2",
         "digest": "sha256:58fdf5679db11901697d2257cd076c8cdc49d64fe641b3e64ad158f1c5bf9b8d"}]},
      {"tag_name": "v2.53.0.windows.4", "prerelease": true, "draft": false, "assets": [
        {"name": "MinGit-2.53.0.4-64-bit.zip", "size": 1, "browser_download_url": "https://github.com/x/MinGit-2.53.0.4-64-bit.zip", "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222"}]},
      {"tag_name": "v2.55.0.windows.4", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.55.0.4-64-bit.tar.bz2", "size": 122177105,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.55.0.windows.4/Git-2.55.0.4-64-bit.tar.bz2",
         "digest": "sha256:5c22d52d59bc5d46a47ef5bd3d071723ee014eed219fb6337444acd0dcb8b910"}]},
      {"tag_name": "v2.54.0.windows.3", "prerelease": true, "draft": false, "assets": []},
      {"tag_name": "v2.54.1.windows.1", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.54.1-64-bit.tar.bz2", "size": 116824890,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.54.1.windows.1/Git-2.54.1-64-bit.tar.bz2"}]},
      {"tag_name": "v2.54.0.windows.1", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.54.0-64-bit.tar.bz2", "size": 116824890,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.54.0.windows.1/Git-2.54.0-64-bit.tar.bz2",
         "digest": "sha256:e1819cee60d09793dde322cdb1170e03663c41cd9265cf45246219fc5e6aeecd"}]},
      {"tag_name": "v2.53.0.windows.3", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.53.0.3-64-bit.tar.bz2", "size": 120938800,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.53.0.windows.3/Git-2.53.0.3-64-bit.tar.bz2",
         "digest": "sha256:1661f02e85a7901ad7920e2a358ee3772ed9066b00d8590bf2d9046ef10aa8b2"}]}
    ]"#;

    #[test]
    fn git_tags_become_the_versions_of_the_download_names() {
        assert_eq!(
            git_version_of_tag("v2.56.1.windows.1").as_deref(),
            Some("2.56.1")
        );
        assert_eq!(
            git_version_of_tag("v2.56.1.windows.2").as_deref(),
            Some("2.56.1.2")
        );
        assert_eq!(git_version_of_tag("v2.98.0-rc0.windows.1"), None);
        assert_eq!(git_version_of_tag("untagged-8231769e9b878a01c378"), None);
        assert_eq!(git_version_of_tag("v2.56.1.windows."), None);
    }

    #[test]
    fn git_offers_the_newest_release_of_three_lines_and_marks_the_older_two() {
        let releases = parse_git_releases(GIT_SAMPLE).unwrap();
        let versions: Vec<&str> = releases
            .iter()
            .map(|release| release.version.as_str())
            .collect();
        // 2.54.1 has no digest, so 2.54.0 stands for its line; 2.53 is a fourth line.
        assert_eq!(versions, ["2.56.1.2", "2.55.0.5", "2.54.0"]);
        let newest = &releases[0];
        assert!(!newest.end_of_life && !newest.archived);
        assert_eq!(
            newest.sha256.as_deref(),
            Some("72af905d9b890c0d3f9d5107dad790cc9a6218d9fd66514556cb790e5ea91875")
        );
        assert_eq!(newest.archive, ArchiveKind::TarBz2);
        assert_eq!(newest.size, Some(207_515_373));
        assert_eq!(newest.skip, git_skip());
        assert!(newest.urls[0].ends_with("/v2.56.1.windows.2/Git-2.56.1.2-64-bit.tar.bz2"));
        for older in &releases[1..] {
            assert!(older.end_of_life && older.archived, "{}", older.version);
        }
        for release in &releases {
            assert_eq!(release.kind, ComponentKind::Git);
            assert!(validate(release).is_ok(), "{}", release.version);
        }
        assert!(parse_git_releases("{}").is_err());
    }

    /// A trimmed copy of the meilisearch/meilisearch release list of 2026-12-04 (in the API's
    /// order, so 1.55.1 comes after 1.56.1), with a release candidate, a draft, a release
    /// without the Windows program and one whose program has no digest added.
    const MEILISEARCH_SAMPLE: &str = r#"[
      {"tag_name": "v1.60.0-rc.0", "prerelease": true, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-windows-amd64.exe", "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"}]},
      {"tag_name": "v1.60.0", "prerelease": false, "draft": true, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-windows-amd64.exe", "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222"}]},
      {"tag_name": "v1.59.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-linux-amd64", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-linux-amd64", "digest": "sha256:3333333333333333333333333333333333333333333333333333333333333333"},
        {"name": "meilisearch-windows-amd64.exe", "size": 353376768,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.59.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:3CB7767A8BD6CFC83270FE7F01ABDBC0159CAC5E1ADA6446AA2E9D51A3B54868"}]},
      {"tag_name": "v1.58.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-windows-amd64.exe"}]},
      {"tag_name": "v1.58.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353333248,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.58.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:9199197db4a260ca079296de89364a1e2e725703dcefc44340c36f62d3bcf8fe"}]},
      {"tag_name": "v1.57.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-linux-amd64", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-linux-amd64", "digest": "sha256:4444444444444444444444444444444444444444444444444444444444444444"}]},
      {"tag_name": "v1.57.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353078784,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.57.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:032cd009e73a16ff77bbbf1fc911a03d6f8672f57e02d8a43310c63732bf6888"}]},
      {"tag_name": "v1.56.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353019904,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.56.1/meilisearch-windows-amd64.exe",
         "digest": "sha256:ac6d2506cafe862c93a6add533e125a19852339ec21303413120bde84aad3a48"}]},
      {"tag_name": "v1.55.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 352871424,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.55.1/meilisearch-windows-amd64.exe",
         "digest": "sha256:5e1d2937c4d959e57910526ae6fd5b5204f72b8b4578fc49f0cbda1ea7e7c567"}]},
      {"tag_name": "v1.56.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353011200,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.56.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:916591c45ca5be5eeb6981f68d987032f90a557a182fc7bdfdb011b869b90578"}]},
      {"tag_name": "prototype-beta-1", "prerelease": false, "draft": false, "assets": []}
    ]"#;

    #[test]
    fn meilisearch_tags_become_plain_versions() {
        assert_eq!(
            meilisearch_version_of_tag("v1.59.0").as_deref(),
            Some("1.59.0")
        );
        assert_eq!(meilisearch_version_of_tag("v1.60.0-rc.0"), None);
        assert_eq!(meilisearch_version_of_tag("prototype-beta-1"), None);
        assert_eq!(meilisearch_version_of_tag("1.59.0"), None);
    }

    #[test]
    fn meilisearch_offers_the_newest_release_of_three_lines_and_marks_the_older_two() {
        let releases = parse_meilisearch_releases(MEILISEARCH_SAMPLE).unwrap();
        let versions: Vec<&str> = releases
            .iter()
            .map(|release| release.version.as_str())
            .collect();
        // 1.58.1 has no digest and 1.57.1 no Windows program, so 1.58.0 and 1.57.0 stand for
        // their lines; 1.56 is a fourth line.
        assert_eq!(versions, ["1.59.0", "1.58.0", "1.57.0"]);
        let newest = &releases[0];
        assert!(!newest.end_of_life && !newest.archived);
        assert_eq!(
            newest.sha256.as_deref(),
            Some("3cb7767a8bd6cfc83270fe7f01abdbc0159cac5e1ada6446aa2e9d51a3b54868")
        );
        assert_eq!(newest.archive, ArchiveKind::File);
        assert_eq!(newest.file_name.as_deref(), Some("meilisearch.exe"));
        assert_eq!(newest.size, Some(353_376_768));
        assert!(newest.urls[0].ends_with("/v1.59.0/meilisearch-windows-amd64.exe"));
        for older in &releases[1..] {
            assert!(older.end_of_life && older.archived, "{}", older.version);
        }
        for release in &releases {
            assert_eq!(release.kind, ComponentKind::Meilisearch);
            assert!(validate(release).is_ok(), "{}", release.version);
        }
        assert!(parse_meilisearch_releases("{}").is_err());
    }

    #[test]
    fn a_fix_release_listed_after_a_newer_line_still_wins_its_line() {
        // In the API's order 1.55.1 comes after 1.56.1 and before 1.56.0.
        let list: Vec<GithubRelease> = serde_json::from_str(MEILISEARCH_SAMPLE).unwrap();
        let releases =
            newest_release_per_line(list, 5, meilisearch_version_of_tag, meilisearch_release);
        let versions: Vec<&str> = releases
            .iter()
            .map(|release| release.version.as_str())
            .collect();
        assert_eq!(versions, ["1.59.0", "1.58.0", "1.57.0", "1.56.1", "1.55.1"]);
        let end_of_life: Vec<bool> = releases.iter().map(|release| release.end_of_life).collect();
        assert_eq!(end_of_life, [false, true, true, true, true]);
    }
}
