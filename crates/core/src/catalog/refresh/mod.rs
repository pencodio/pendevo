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

mod bun;
mod composer;
mod github;
mod mariadb;
mod mongodb;
mod node;
mod php;

pub use self::bun::{BunChoice, bun_release, choose_bun_versions};
pub use self::composer::{ComposerChoice, choose_composer_version, composer_release};
pub use self::github::{
    git_skip, git_version_of_tag, meilisearch_version_of_tag, parse_git_releases,
    parse_github_releases, parse_meilisearch_releases,
};
pub use self::mariadb::{MariadbChoice, choose_mariadb_versions, mariadb_release};
pub use self::mongodb::{
    mongodb_is_end_of_life, mongodb_skip, parse_mongodb_releases, parse_mongodb_tools,
};
pub use self::node::{NodeChoice, choose_node_versions, node_is_end_of_life, node_release};
pub use self::php::parse_php_releases;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use self::bun::refresh_bun;
use self::composer::refresh_composer;
use self::mariadb::refresh_mariadb;
use self::node::refresh_node;
use crate::catalog::download::{DownloadError, Downloader};
use crate::catalog::{ComponentKind, Release, validate};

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
pub(super) fn fetch_all(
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

/// Returns whether a version is three numbers, such as "2.10.3" (no "-RC1").
pub(super) fn is_plain_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty() && part.chars().all(|character| character.is_ascii_digit())
        })
}

/// Returns the major and minor of a version ("1.3" of "1.3.14").
pub(super) fn major_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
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

    pub(super) const PHP_SAMPLE: &str = r#"{
      "8.1": {"version": "8.1.34",
        "ts-vs16-x64": {"zip": {"path": "php-8.1.34-Win32-vs16-x64.zip", "size": "29MB", "sha256": "1111111111111111111111111111111111111111111111111111111111111111"}},
        "nts-vs16-x64": {"zip": {"path": "php-8.1.34-nts-Win32-vs16-x64.zip", "size": "29.39MB", "sha256": "9CFE246CB144076C16F5913A3EF88A474C3DD7E60F0F0C8BB95FAF68674016CC"}}},
      "8.4": {"version": "8.4.28",
        "nts-vs17-x64": {"zip": {"path": "php-8.4.28-nts-Win32-vs17-x64.zip", "size": "33.74MB", "sha256": "c1f9280588b7b6ad7b518969022f0b0175f106fab9d0639ad0e4ce7cd47ac1ed"}},
        "nts-vs17-x86": {"zip": {"path": "php-8.4.28-nts-Win32-vs17-x86.zip", "size": "30MB", "sha256": "2222222222222222222222222222222222222222222222222222222222222222"}}},
      "8.6": {"version": "8.6.0", "source": {"path": "php-8.6.0-src.zip"}}
    }"#;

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
}
