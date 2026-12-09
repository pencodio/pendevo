//! Composer: the version list of getcomposer.org and the SHA-256 of its newest 2.x release.

use std::sync::atomic::AtomicBool;

use serde::Deserialize;

use super::{SourceError, TextSource, find_checksum, is_plain_version};
use crate::catalog::{ArchiveKind, ComponentKind, Release, compare_versions};

/// Reads the Composer versions and the official `.sha256sum` of the chosen version.
///
/// * `source` - the HTTPS client.
/// * `cancel` - set to `true` to stop.
///
/// Returns the releases, or the first error, so the releases of the last check are kept.
pub(super) fn refresh_composer(
    source: &dyn TextSource,
    cancel: &AtomicBool,
) -> Result<Vec<Release>, SourceError> {
    let versions = source.get_text("https://getcomposer.org/versions", cancel)?;
    let choice = choose_composer_version(&versions)?;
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
        end_of_life_mark: choice.end_of_life,
        support_until: choice.maintenance_until,
        note: None,
    }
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
    /// getcomposer.org marks the line end of life (`eol`).
    pub end_of_life: bool,
    /// The last day of maintenance (`maintenance-until`), "YYYY-MM-DD", when one is given.
    pub maintenance_until: Option<String>,
}

/// Picks the Composer version to offer from `getcomposer.org/versions`: the newest stable
/// 2.x version. Other lines are not offered, neither 1.x (Packagist.org shut down Composer 1
/// metadata on 2025-09-01) nor the 2.2 LTS line (design updates AD).
///
/// * `versions_json` - the text of `getcomposer.org/versions`.
///
/// Returns the version, or an error when the text cannot be read or lists no stable version.
pub fn choose_composer_version(versions_json: &str) -> Result<ComposerChoice, String> {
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
    Ok(ComposerChoice {
        version: stable.version.clone(),
        lts: stable.lts,
        end_of_life: stable.eol,
        maintenance_until: stable.maintenance_until.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::validate;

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
        let choice = choose_composer_version(COMPOSER_VERSIONS).unwrap();
        assert_eq!(
            choice,
            ComposerChoice {
                version: "2.11.3".to_owned(),
                lts: false,
                end_of_life: false,
                maintenance_until: None,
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

    /// A Composer line with a maintenance date keeps it, and the mark follows the clock.
    #[test]
    fn composer_maintenance_date_becomes_the_last_day_of_support() {
        let versions = r#"{"stable": [{"path": "/download/2.2.33/composer.phar", "version": "2.2.33",
            "lts": true, "maintenance-until": "2026-12-31"}]}"#;
        let release = composer_release(choose_composer_version(versions).unwrap(), "b".repeat(64));
        assert_eq!(release.support_until.as_deref(), Some("2026-12-31"));
        assert!(!release.is_end_of_life("2026-12-31"));
        assert!(release.is_end_of_life("2027-01-01"));
        let eol = r#"{"stable": [{"path": "/download/2.0.1/composer.phar", "version": "2.0.1", "eol": true}]}"#;
        let release = composer_release(choose_composer_version(eol).unwrap(), "b".repeat(64));
        assert!(release.end_of_life_mark);
        assert!(release.is_end_of_life("2020-01-01"));
    }
}
