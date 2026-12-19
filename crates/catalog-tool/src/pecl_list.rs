//! The pinned PECL builds of `assets/pecl.json`. Builds from downloads.php.net have no published
//! checksum, so each new one is downloaded and its SHA-256 computed when it is pinned; the
//! `mongodb` builds from mongodb/mongo-php-driver's GitHub releases take GitHub's digest of the
//! asset. One build per extension and PHP series, NTS x64: the newest stable version that has a
//! build for that series. A series older than the oldest pinned one is not added, and an
//! extension pinned from GitHub takes new series only from GitHub.

use std::sync::LazyLock;

use pendevo_core::catalog::compare_versions;
use regex::Regex;

use crate::json::{self, Json};
use crate::net::Net;
use crate::patterns::pattern;
use crate::report::Report;

/// The file, relative to the repository.
pub const FILE: &str = "assets/pecl.json";
/// Where PHP for Windows publishes PECL builds.
pub const RELEASES: &str = "https://downloads.php.net/~windows/pecl/releases/";
/// The GitHub project of the mongodb extension.
pub const MONGODB_DRIVER: &str = "mongodb/mongo-php-driver";

static VERSION_FOLDER: LazyLock<Regex> = LazyLock::new(|| pattern(r#"href="(\d+\.\d+\.\d+)/""#));

/// Reads an extension's folder listing: its stable versions (no RC, alpha or beta), newest
/// first.
///
/// * `html` - the listing.
pub fn parse_versions(html: &str) -> Result<Vec<String>, String> {
    let mut versions: Vec<String> = VERSION_FOLDER
        .captures_iter(html)
        .map(|captures| captures[1].to_owned())
        .collect();
    versions.sort_by(|first, second| compare_versions(second, first));
    versions.dedup();
    if versions.is_empty() {
        return Err("the folder lists no stable version any more".to_owned());
    }
    Ok(versions)
}

/// One NTS x64 build in a version folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeclZip {
    /// The PHP series, "8.4".
    pub series: String,
    pub file_name: String,
}

/// Reads a version folder's listing: the NTS x64 build for each PHP series.
///
/// * `html` - the listing.
/// * `extension` - "redis".
/// * `version` - "6.3.0".
pub fn parse_version_folder(html: &str, extension: &str, version: &str) -> Vec<PeclZip> {
    let text = format!(
        r#"href="(php_{}-{}-(\d+\.\d+)-nts-(?:vc|vs)\d+-x64\.zip)""#,
        regex::escape(extension),
        regex::escape(version)
    );
    let Ok(zip) = Regex::new(&text) else {
        return Vec::new();
    };
    zip.captures_iter(html)
        .map(|captures| PeclZip {
            series: captures[2].to_owned(),
            file_name: captures[1].to_owned(),
        })
        .collect()
}

/// One build of the mongodb extension on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubBuild {
    pub version: String,
    pub series: String,
    pub file_name: String,
    /// GitHub's digest of the asset, lowercase hex.
    pub sha256: String,
    pub size: u64,
}

static DRIVER_ZIP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^php_mongodb-(\d+\.\d+\.\d+)-(\d+\.\d+)-nts-(?:vc|vs)\d+-x86_64\.zip$")
});

/// Reads mongo-php-driver's GitHub release list: the NTS x64 Windows builds of the newest
/// stable release that has any, each with GitHub's SHA-256 digest.
///
/// * `json` - the API answer.
pub fn parse_driver_releases(json: &str) -> Result<Vec<GithubBuild>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("not JSON: {error}"))?;
    let releases = value
        .as_array()
        .ok_or("the release list is not a JSON list")?;
    let mut best: Option<(String, Vec<GithubBuild>)> = None;
    for release in releases {
        let flag = |name: &str| {
            release
                .get(name)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        };
        if flag("draft") || flag("prerelease") {
            continue;
        }
        let Some(tag) = release.get("tag_name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let mut builds = Vec::new();
        for asset in release
            .get("assets")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = asset
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let Some(captures) = DRIVER_ZIP.captures(name) else {
                continue;
            };
            if captures[1] != *tag {
                continue;
            }
            let Some(sha256) = asset
                .get("digest")
                .and_then(serde_json::Value::as_str)
                .and_then(|digest| digest.strip_prefix("sha256:"))
            else {
                continue;
            };
            let Some(size) = asset.get("size").and_then(serde_json::Value::as_u64) else {
                continue;
            };
            builds.push(GithubBuild {
                version: tag.to_owned(),
                series: captures[2].to_owned(),
                file_name: name.to_owned(),
                sha256: sha256.to_ascii_lowercase(),
                size,
            });
        }
        if builds.is_empty() {
            continue;
        }
        let newer = match &best {
            Some((known, _)) => compare_versions(tag, known).is_gt(),
            None => true,
        };
        if newer {
            best = Some((tag.to_owned(), builds));
        }
    }
    best.map(|(_, builds)| builds)
        .ok_or_else(|| "no stable release has Windows builds with a digest".to_owned())
}

/// One build as the file lists it.
#[derive(Debug, Clone)]
struct Pinned {
    index: usize,
    version: String,
    series: String,
    github: bool,
}

/// Returns the pinned builds of one extension.
fn pinned(document: &Json, extension: &str) -> Vec<Pinned> {
    let mut list = Vec::new();
    let builds = document
        .get("builds")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, build) in builds.iter().enumerate() {
        if build.get("extension").and_then(Json::as_str) != Some(extension) {
            continue;
        }
        let text = |key: &str| {
            build
                .get(key)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        list.push(Pinned {
            index,
            version: text("version"),
            series: text("series"),
            github: text("host") == "github",
        });
    }
    list
}

/// Returns the extensions in the file, in file order.
fn extensions(document: &Json) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for build in document
        .get("builds")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(name) = build.get("extension").and_then(Json::as_str)
            && !names.iter().any(|known| known == name)
        {
            names.push(name.to_owned());
        }
    }
    names
}

/// Puts a build in place of the pinned build of its series, or after the extension's last
/// build, and notes it.
fn put(
    document: &mut Json,
    extension: &str,
    series: &str,
    entry: Json,
    version: &str,
    report: &mut Report,
) {
    let existing = pinned(document, extension);
    let same = existing
        .iter()
        .find(|build| build.series == series)
        .cloned();
    let place_after = existing.last().map(|build| build.index + 1);
    let Some(builds) = document.get_mut("builds").and_then(Json::as_array_mut) else {
        return;
    };
    match same {
        Some(old) => {
            report.changed(
                FILE,
                format!("{extension} for PHP {series}: {} -> {version}", old.version),
            );
            if let Some(slot) = builds.get_mut(old.index) {
                *slot = entry;
            }
        }
        None => {
            report.added(FILE, format!("{extension} {version} for PHP {series}"));
            let place = place_after.unwrap_or(builds.len()).min(builds.len());
            builds.insert(place, entry);
        }
    }
}

/// Returns whether a build for this series should be taken: newer than what is pinned, or a
/// new series not older than the oldest pinned one.
fn wanted(existing: &[Pinned], series: &str, version: &str, github: bool) -> bool {
    match existing.iter().find(|build| build.series == series) {
        Some(build) => build.github == github && compare_versions(version, &build.version).is_gt(),
        None => {
            let has_github = existing.iter().any(|build| build.github);
            if has_github != github {
                return false;
            }
            let oldest = existing
                .iter()
                .map(|build| build.series.as_str())
                .min_by(|first, second| compare_versions(first, second));
            oldest.is_none_or(|oldest| compare_versions(series, oldest).is_ge())
        }
    }
}

/// Returns a downloads.php.net build as a file entry.
fn php_net_entry(
    extension: &str,
    version: &str,
    series: &str,
    file_name: &str,
    sha256: &str,
    size: u64,
) -> Json {
    let mut entry = Json::object();
    entry.set("extension", Json::text(extension));
    entry.set("version", Json::text(version));
    entry.set("series", Json::text(series));
    entry.set("file_name", Json::text(file_name));
    entry.set("sha256", Json::text(sha256));
    entry.set("size_bytes", Json::Number(size.into()));
    entry.set("host", Json::text("php_net"));
    entry
}

/// Returns a GitHub build of the mongodb extension as a file entry.
fn github_entry(build: &GithubBuild) -> Json {
    let mut entry = php_net_entry(
        "mongodb",
        &build.version,
        &build.series,
        &build.file_name,
        &build.sha256,
        build.size,
    );
    entry.set("host", Json::text("github"));
    entry.set("repository", Json::text(MONGODB_DRIVER));
    entry.set("dll", Json::text(&build.file_name.replace(".zip", ".dll")));
    entry
}

/// Checks the builds and pins the newer ones; a page that cannot be read is an error.
///
/// * `net` - the network.
/// * `document` - `assets/pecl.json`.
/// * `report` - where changes and errors go.
pub fn update(net: &Net, document: &mut Json, report: &mut Report) {
    eprintln!("checking PECL builds");
    for extension in extensions(document) {
        if let Err(message) = update_php_net(net, document, &extension, report) {
            report.error(format!("PECL {extension} (downloads.php.net): {message}"));
        }
        if pinned(document, &extension)
            .iter()
            .any(|build| build.github)
            && let Err(message) = update_github(net, document, report)
        {
            report.error(format!("PECL {extension} (GitHub): {message}"));
        }
    }
}

fn update_php_net(
    net: &Net,
    document: &mut Json,
    extension: &str,
    report: &mut Report,
) -> Result<(), String> {
    let folder = format!("{RELEASES}{extension}/");
    let versions = parse_versions(&net.text(&folder)?)?;
    let Some(newest) = versions.first() else {
        return Ok(());
    };
    let listing = net.text(&format!("{folder}{newest}/"))?;
    for zip in parse_version_folder(&listing, extension, newest) {
        if !wanted(&pinned(document, extension), &zip.series, newest, false) {
            continue;
        }
        let url = format!("{folder}{newest}/{}", zip.file_name);
        let fetched = net.fetch(std::slice::from_ref(&url))?;
        let dll = format!("php_{extension}.dll");
        if !crate::archive::zip_names(&fetched.path)?.contains(&dll) {
            return Err(format!("{url} has no {dll}"));
        }
        let entry = php_net_entry(
            extension,
            newest,
            &zip.series,
            &zip.file_name,
            &fetched.sha256,
            fetched.size,
        );
        put(document, extension, &zip.series, entry, newest, report);
    }
    Ok(())
}

fn update_github(net: &Net, document: &mut Json, report: &mut Report) -> Result<(), String> {
    let url = format!("https://api.github.com/repos/{MONGODB_DRIVER}/releases?per_page=30");
    for build in parse_driver_releases(&net.text(&url)?)? {
        if wanted(
            &pinned(document, "mongodb"),
            &build.series,
            &build.version,
            true,
        ) {
            put(
                document,
                "mongodb",
                &build.series,
                github_entry(&build),
                &build.version,
                report,
            );
        }
    }
    Ok(())
}

/// Reads the file's text.
///
/// * `text` - the file.
pub fn parse(text: &str) -> Result<Json, String> {
    json::parse(text).map_err(|error| format!("{FILE}: {error}"))
}

/// Returns every pinned build's download address with a name for messages.
///
/// * `document` - the file.
pub fn links(document: &Json) -> Vec<(usize, String, String)> {
    let mut list = Vec::new();
    for (index, build) in document
        .get("builds")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let text = |key: &str| {
            build
                .get(key)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let url = if text("host") == "github" {
            format!(
                "https://github.com/{}/releases/download/{}/{}",
                text("repository"),
                text("version"),
                text("file_name")
            )
        } else {
            format!(
                "{RELEASES}{}/{}/{}",
                text("extension"),
                text("version"),
                text("file_name")
            )
        };
        list.push((
            index,
            format!(
                "PECL {} {} for PHP {}",
                text("extension"),
                text("version"),
                text("series")
            ),
            url,
        ));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = include_str!("../samples/pecl-redis.html");
    const VERSION: &str = include_str!("../samples/pecl-redis-6.3.0.html");
    const DRIVER: &str = include_str!("../samples/github-mongo-php-driver.json");
    /// Newer than any version in assets/pecl.json, which the catalog workflow rewrites.
    const NEWER: &str = "99.0.0";

    #[test]
    fn the_newest_stable_version_and_its_nts_x64_builds_are_read() {
        let versions = parse_versions(FOLDER).unwrap();
        assert_eq!(versions[0], "6.3.0");
        assert!(!versions.iter().any(|version| version.contains("RC")));
        let zips = parse_version_folder(VERSION, "redis", "6.3.0");
        let series: Vec<&str> = zips.iter().map(|zip| zip.series.as_str()).collect();
        assert_eq!(
            series,
            vec!["7.4", "8.0", "8.1", "8.2", "8.3", "8.4", "8.5"]
        );
        assert_eq!(zips[5].file_name, "php_redis-6.3.0-8.4-nts-vs17-x64.zip");
        assert!(parse_versions("<a href=\"6.4.0RC1/\">").is_err());
    }

    #[test]
    fn the_newest_driver_release_gives_its_builds_with_digests() {
        let builds = parse_driver_releases(DRIVER).unwrap();
        assert!(!builds.is_empty());
        assert!(
            builds.iter().all(|build| build.version == "2.5.10"),
            "{builds:?}"
        );
        let php84 = builds.iter().find(|build| build.series == "8.4").unwrap();
        assert_eq!(
            php84.file_name,
            "php_mongodb-2.5.10-8.4-nts-vs17-x86_64.zip"
        );
        assert_eq!(php84.sha256.len(), 64);
        assert!(parse_driver_releases("{}").is_err());
    }

    #[test]
    fn a_build_is_taken_only_when_newer_or_a_new_series_from_the_same_host() {
        let document = parse(include_str!("../../../assets/pecl.json")).unwrap();
        let redis = pinned(&document, "redis");
        let redis_84 = redis.iter().find(|build| build.series == "8.4").unwrap();
        assert!(
            !wanted(&redis, "8.4", &redis_84.version, false),
            "already pinned"
        );
        assert!(wanted(&redis, "8.4", NEWER, false));
        assert!(wanted(&redis, "8.6", NEWER, false), "a new series");
        assert!(
            !wanted(&redis, "7.3", NEWER, false),
            "older than the oldest pinned"
        );
        let mongodb = pinned(&document, "mongodb");
        assert!(!wanted(&mongodb, "8.4", NEWER, false), "pinned from GitHub");
        assert!(wanted(&mongodb, "8.4", NEWER, true));
        assert!(
            !wanted(&mongodb, "8.7", NEWER, false),
            "new series come from GitHub"
        );
        assert!(wanted(&mongodb, "8.7", NEWER, true));
    }

    #[test]
    fn a_newer_build_replaces_its_series_in_place() {
        let mut document = parse(include_str!("../../../assets/pecl.json")).unwrap();
        let mut report = Report::default();
        let entry = php_net_entry(
            "redis",
            NEWER,
            "8.4",
            "php_redis-99.0.0-8.4-nts-vs17-x64.zip",
            &"a".repeat(64),
            10,
        );
        put(&mut document, "redis", "8.4", entry, NEWER, &mut report);
        let entry = php_net_entry(
            "redis",
            NEWER,
            "8.6",
            "php_redis-99.0.0-8.6-nts-vs18-x64.zip",
            &"b".repeat(64),
            11,
        );
        put(&mut document, "redis", "8.6", entry, NEWER, &mut report);
        let redis = pinned(&document, "redis");
        assert_eq!(redis.len(), 8);
        assert_eq!(redis[5].version, NEWER);
        assert_eq!(redis[7].series, "8.6");
        assert_eq!(redis[7].index, 7, "after the last redis build");
        assert_eq!(report.changes.len(), 2);
        let links = links(&document);
        assert_eq!(
            links[5].2,
            "https://downloads.php.net/~windows/pecl/releases/redis/99.0.0/php_redis-99.0.0-8.4-nts-vs17-x64.zip"
        );
        assert!(
            links
                .last()
                .unwrap()
                .2
                .starts_with("https://github.com/mongodb/mongo-php-driver/releases/download/")
        );
    }
}
