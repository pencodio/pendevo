//! MariaDB: the REST API of downloads.mariadb.org, for the maintained series and the older
//! LTS series.

use std::sync::atomic::AtomicBool;

use serde::Deserialize;
use serde_json::Value;

use super::{SourceError, TextSource, fetch_all, is_plain_version, major_minor};
use crate::catalog::{ArchiveKind, ComponentKind, Release, compare_versions};

/// The oldest MariaDB series offered, as (major, minor).
const MARIADB_OLDEST_SERIES: (u32, u32) = (10, 6);

/// The MariaDB long-term support series from 10.6 up (mariadb.org/about/#maintenance-policy).
/// The REST API gives the support type only of the series it still maintains, so this table
/// tells which end-of-life series were LTS and stay offered. Add a line for each new LTS series.
const MARIADB_LTS_SERIES: [&str; 5] = ["10.6", "10.11", "11.4", "11.8", "12.3"];

/// Reads the MariaDB release lists from the REST API and the files of the newest release of
/// each series, whose official SHA-256 the API gives.
///
/// * `source` - the HTTPS client.
/// * `today` - today's date as "YYYY-MM-DD", for end-of-life marks.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
pub(super) fn refresh_mariadb(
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
    /// The API no longer lists the series as maintained: end of life without a date. Such a
    /// series is offered only when it was an LTS series.
    pub end_of_life: bool,
    /// The last day of support the API gives for a maintained series (`release_eol_date`).
    pub support_until: Option<String>,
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
        let support_until = support.and_then(|known| known.release_eol_date.clone());
        let past_last_day = support_until
            .as_deref()
            .is_some_and(|last_day| crate::catalog::lifecycle::is_past(today, last_day));
        let end_of_life = support.is_none();
        let lts = match support {
            Some(known) => known.release_support_type.as_deref() == Some("Long Term Support"),
            None => MARIADB_LTS_SERIES.contains(&series.as_str()),
        };
        if (end_of_life || past_last_day) && !lts {
            continue;
        }
        choices.push(MariadbChoice {
            version,
            end_of_life,
            support_until,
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
        end_of_life_mark: choice.end_of_life,
        support_until: choice.support_until,
        note: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::validate;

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
        assert_eq!(
            old_lts.support_until.as_deref(),
            Some("2028-02-16"),
            "the date stays with the release, which is end of life once it is past"
        );
        assert!(!old_lts.end_of_life, "still listed by the API");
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
            support_until: None,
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
        assert!(release.end_of_life_mark);
        assert!(release.is_end_of_life("2020-01-01"));
        assert!(validate(&release).is_ok());

        let no_zip = r#"{"release_data": {"10.6.28": {"files": []}}}"#;
        assert_eq!(mariadb_release(choice, no_zip).unwrap(), None);
    }
}
