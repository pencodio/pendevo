//! Node.js: the index of nodejs.org and the official `SHASUMS256.txt` of each chosen version.

use std::sync::atomic::AtomicBool;

use serde::Deserialize;
use serde_json::Value;

use super::{SourceError, TextSource, fetch_all, find_checksum};
use crate::catalog::{ArchiveKind, ComponentKind, Release};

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
pub(super) fn refresh_node(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::validate;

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
}
