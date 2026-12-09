//! Older PHP series (owner, 2026-12-06): the last patch of each series from 5.6 that
//! windows.php.net's `releases.json` no longer lists, from its archive folder. The archive
//! publishes no SHA-256 a program can match to a file, so PenDevo computes it when the file is
//! pinned (`sha256_source` "pendevo"). Non Thread Safe x64, or x86 where a series has no x64.

use std::sync::LazyLock;

use pendevo_core::builds::Arch;
use pendevo_core::catalog::{ArchiveKind, ComponentKind, Release, compare_versions, lifecycle};
use regex::Regex;

use crate::catalog_doc::CatalogDoc;
use crate::net::Net;
use crate::patterns::pattern;
use crate::pin::pin;
use crate::report::Report;

/// The archive folder of PHP for Windows.
pub const ARCHIVES: &str = "https://windows.php.net/downloads/releases/archives/";
/// The list of the series windows.php.net still offers.
pub const RELEASES_JSON: &str = "https://windows.php.net/downloads/releases/releases.json";
/// The oldest series offered.
const OLDEST_SERIES: &str = "5.6";

/// One NTS zip in the archive folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveZip {
    /// "5.6.40".
    pub version: String,
    /// "VC11", "vc15", "vs16" as the file name writes it.
    pub toolset: String,
    pub arch: Arch,
    pub file_name: String,
}

static NTS_ZIP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"href="(php-(\d+\.\d+\.\d+)-nts-Win32-((?i:vc|vs)\d+)-(x64|x86)\.zip)""#)
});

/// Reads the archive folder's listing: every NTS zip.
///
/// * `html` - the listing.
pub fn parse_archive_listing(html: &str) -> Result<Vec<ArchiveZip>, String> {
    let mut zips = Vec::new();
    for captures in NTS_ZIP.captures_iter(html) {
        let arch = if &captures[4] == "x86" {
            Arch::X86
        } else {
            Arch::X64
        };
        zips.push(ArchiveZip {
            version: captures[2].to_owned(),
            toolset: captures[3].to_owned(),
            arch,
            file_name: captures[1].to_owned(),
        });
    }
    if zips.is_empty() {
        return Err("the PHP archive folder lists no NTS zip any more".to_owned());
    }
    Ok(zips)
}

/// Reads the series `releases.json` lists ("8.4"), which the app's own refresh offers.
///
/// * `json` - the file.
pub fn parse_current_series(json: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("releases.json: {error}"))?;
    let map = value
        .as_object()
        .ok_or("releases.json is not a JSON object")?;
    Ok(map.keys().cloned().collect())
}

/// Picks the last patch of each older series: from 5.6, not offered by `releases.json`; x64
/// when the series has it, else x86.
///
/// * `zips` - the archive's NTS zips.
/// * `current` - the series `releases.json` lists.
///
/// Returns one zip per series, oldest series first.
pub fn choose_older(zips: &[ArchiveZip], current: &[String]) -> Vec<ArchiveZip> {
    let mut chosen: Vec<ArchiveZip> = Vec::new();
    for zip in zips {
        let series = pendevo_core::builds::series(&zip.version);
        if compare_versions(&series, OLDEST_SERIES).is_lt() || current.contains(&series) {
            continue;
        }
        let place = chosen
            .iter()
            .position(|known| pendevo_core::builds::series(&known.version) == series);
        match place {
            None => chosen.push(zip.clone()),
            Some(index) => {
                let known = &chosen[index];
                let newer = compare_versions(&zip.version, &known.version).is_gt();
                let same_better_arch = zip.version == known.version
                    && zip.arch == Arch::X64
                    && known.arch == Arch::X86;
                if newer || same_better_arch {
                    chosen[index] = zip.clone();
                }
            }
        }
    }
    chosen.sort_by(|first, second| compare_versions(&first.version, &second.version));
    chosen
}

/// Returns the catalog entry of an archived zip, before it is pinned.
///
/// * `zip` - the zip.
pub fn release_of(zip: &ArchiveZip) -> Release {
    Release {
        kind: ComponentKind::Php,
        version: zip.version.clone(),
        build: format!(
            "NTS {} {}",
            zip.arch.label(),
            zip.toolset.to_ascii_uppercase()
        ),
        urls: vec![format!("{ARCHIVES}{}", zip.file_name)],
        sha256: None,
        sha256_source: Some("pendevo".to_owned()),
        sha1: None,
        arch: zip.arch,
        size: None,
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts: false,
        end_of_life_mark: false,
        support_until: lifecycle::last_day(ComponentKind::Php, &zip.version).map(str::to_owned),
        note: None,
        archived: false,
    }
}

/// Pins the older PHP series the catalog does not have yet.
///
/// * `net` - the network.
/// * `document` - the catalog.
/// * `report` - where changes and errors go.
pub fn update(net: &Net, document: &mut CatalogDoc, report: &mut Report) {
    eprintln!("checking older PHP series");
    if let Err(message) = try_update(net, document, report) {
        report.error(format!("PHP archives: {message}"));
    }
}

fn try_update(net: &Net, document: &mut CatalogDoc, report: &mut Report) -> Result<(), String> {
    let current = parse_current_series(&net.text(RELEASES_JSON)?)?;
    let zips = parse_archive_listing(&net.text(ARCHIVES)?)?;
    let known = document.clone();
    for zip in choose_older(&zips, &current) {
        if document
            .find(ComponentKind::Php, &zip.version, zip.arch)
            .is_some()
        {
            continue;
        }
        let mut release = release_of(&zip);
        match pin(net, &known, &mut release, None) {
            Ok(()) => document.put(&release, report),
            Err(message) => report.error(format!("PHP {}: {message}", zip.version)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = include_str!("../samples/php-archives.html");

    #[test]
    fn the_last_patch_of_each_older_series_is_chosen() {
        let zips = parse_archive_listing(LISTING).unwrap();
        assert!(zips.iter().all(|zip| zip.file_name.contains("-nts-")));
        let current: Vec<String> = ["7.4", "8.0", "8.1"]
            .iter()
            .map(|series| (*series).to_owned())
            .collect();
        let chosen = choose_older(&zips, &current);
        let names: Vec<&str> = chosen.iter().map(|zip| zip.file_name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "php-5.6.40-nts-Win32-VC11-x64.zip",
                "php-7.0.33-nts-Win32-VC14-x64.zip",
                "php-7.1.33-nts-Win32-VC14-x64.zip",
                "php-7.2.34-nts-Win32-VC15-x64.zip",
                "php-7.3.33-nts-Win32-VC15-x64.zip",
            ]
        );
        let release = release_of(&chosen[0]);
        assert_eq!(release.build, "NTS x64 VC11");
        assert_eq!(
            release.urls,
            vec![
                "https://windows.php.net/downloads/releases/archives/php-5.6.40-nts-Win32-VC11-x64.zip"
            ]
        );
        assert_eq!(release.sha256_source.as_deref(), Some("pendevo"));
        assert_eq!(release.support_until.as_deref(), Some("2018-12-31"));
        assert!(parse_archive_listing("<html></html>").is_err());
    }

    #[test]
    fn a_series_without_x64_takes_x86() {
        let zips = parse_archive_listing(
            r#"<a href="php-5.6.1-nts-Win32-VC11-x86.zip"> <a href="php-5.6.2-nts-Win32-VC11-x86.zip">"#,
        )
        .unwrap();
        let chosen = choose_older(&zips, &[]);
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].version, "5.6.2");
        assert_eq!(chosen[0].arch, Arch::X86);
        assert_eq!(release_of(&chosen[0]).build, "NTS x86 VC11");
    }

    #[test]
    fn the_series_of_releases_json_are_read() {
        let series = parse_current_series(r#"{"7.4": {"version": "7.4.33"}, "8.5": {}}"#).unwrap();
        assert_eq!(series, vec!["7.4", "8.5"]);
        assert!(parse_current_series("[]").is_err());
    }
}
