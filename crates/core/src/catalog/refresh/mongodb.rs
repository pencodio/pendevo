//! MongoDB: the server feed of downloads.mongodb.org and the MongoDB Database Tools feed.

use serde::Deserialize;

use super::is_plain_version;
use crate::catalog::{ArchiveKind, ComponentKind, Release, compare_versions};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::validate;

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
}
