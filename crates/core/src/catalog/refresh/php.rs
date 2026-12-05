//! PHP for Windows: the release list of windows.php.net (`releases.json`).

use serde_json::Value;

use crate::catalog::{ArchiveKind, ComponentKind, Release};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::refresh::tests::PHP_SAMPLE;
    use crate::catalog::validate;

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
}
