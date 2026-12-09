//! The 14 components the app refreshes (PHP, Node.js, MariaDB, MongoDB, ...), through
//! PenDevo's own refresh code: the catalog gets what a Check for new versions finds. Older PHP
//! series that `releases.json` no longer lists stay (see `php_archives`).

use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::refresh::{self, source_site};
use pendevo_core::catalog::{ComponentKind, Release, compare_versions};

use crate::catalog_doc::CatalogDoc;
use crate::json::Json;
use crate::lifecycle_tables;
use crate::report::Report;

/// Reads every official source and puts what it found into the catalog.
///
/// * `document` - the catalog.
/// * `report` - where changes and errors go.
pub fn update(document: &mut CatalogDoc, report: &mut Report) {
    eprintln!(
        "refreshing the {} refreshed components",
        refresh::REFRESHED_KINDS.len()
    );
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let found = refresh::refresh(&Downloader::new(), now, &AtomicBool::new(false));
    for (kind, error) in found.failures() {
        report.error(format!(
            "{} ({}): {}",
            kind.display_name(),
            source_site(kind),
            error.message
        ));
    }
    let mut sources: Vec<_> = found
        .sources
        .iter()
        .filter_map(|source| {
            source
                .result
                .as_ref()
                .ok()
                .map(|releases| (source.kind, releases.clone()))
        })
        .collect();
    sources.sort_by_key(|(kind, _)| *kind);
    for (kind, releases) in sources {
        if releases.is_empty() {
            report.error(format!(
                "{} ({}): the source listed no release",
                kind.display_name(),
                source_site(kind)
            ));
            continue;
        }
        let releases = for_built_in_catalog(kind, releases, &document.releases());
        let refreshed_lines: Vec<String> = releases
            .iter()
            .map(|release| crate::catalog_doc::line(kind, &release.version))
            .collect();
        let keep = |release: &Release| {
            kind == ComponentKind::Php
                && !refreshed_lines.contains(&crate::catalog_doc::line(kind, &release.version))
        };
        document.replace_kind(kind, &releases, &keep, report);
    }
}

/// Returns what the built-in catalog keeps of a refreshed list: only the newest release of Git
/// and Meilisearch (roadmap milestone 18: the older lines come only from Check for new
/// versions), and the exact size already pinned for a file whose SHA-256 did not change (some
/// sources give a rounded size, such as PHP's "33.74MB").
///
/// * `kind` - the component.
/// * `releases` - what the refresh found.
/// * `current` - the catalog's releases now.
pub fn for_built_in_catalog(
    kind: ComponentKind,
    releases: Vec<Release>,
    current: &[Release],
) -> Vec<Release> {
    let mut releases = releases;
    if matches!(kind, ComponentKind::Git | ComponentKind::Meilisearch) {
        releases.sort_by(|first, second| compare_versions(&second.version, &first.version));
        releases.truncate(1);
    }
    for release in &mut releases {
        let pinned = current.iter().find(|known| {
            known.kind == release.kind
                && known.version == release.version
                && known.arch == release.arch
                && known.sha256 == release.sha256
        });
        if let Some(known) = pinned
            && known.size.is_some()
        {
            release.size = known.size;
        }
    }
    releases
}

/// Gives every PHP, Node.js and MongoDB entry that has a last day of support the day the
/// end-of-life tables now give for its series.
///
/// * `document` - the catalog.
/// * `lifecycle` - `assets/lifecycle.json` as updated in this run.
/// * `report` - where changes go.
pub fn sync_support_until(document: &mut CatalogDoc, lifecycle: &Json, report: &mut Report) {
    for index in 0..document.len() {
        let Ok(mut release) = document.release_at(index) else {
            continue;
        };
        let key = match release.kind {
            ComponentKind::Php => "php",
            ComponentKind::Node => "node",
            ComponentKind::Mongodb => "mongodb",
            _ => continue,
        };
        let Some(current) = release.support_until.clone() else {
            continue;
        };
        let series = crate::catalog_doc::line(release.kind, &release.version);
        if let Some(day) = lifecycle_tables::last_day(lifecycle, key, &series)
            && day != current
        {
            release.support_until = Some(day);
            document.replace(index, &release, report);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_catalog_keeps_the_newest_git_and_pinned_sizes() {
        let catalog = CatalogDoc::parse(include_str!("../../../assets/catalog.json")).unwrap();
        let current = catalog.releases();
        let git = current
            .iter()
            .find(|release| release.kind == ComponentKind::Git)
            .unwrap()
            .clone();
        let mut older = git.clone();
        older.version = "2.10.0".to_owned();
        let kept = for_built_in_catalog(ComponentKind::Git, vec![older, git.clone()], &current);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].version, git.version);
        let php = current
            .iter()
            .find(|release| release.kind == ComponentKind::Php && release.sha256_source.is_none())
            .unwrap()
            .clone();
        let mut rounded = php.clone();
        rounded.size = Some(1);
        let kept = for_built_in_catalog(ComponentKind::Php, vec![rounded.clone()], &current);
        assert_eq!(kept[0].size, php.size);
        rounded.sha256 = Some("f".repeat(64));
        let kept = for_built_in_catalog(ComponentKind::Php, vec![rounded], &current);
        assert_eq!(
            kept[0].size,
            Some(1),
            "a new file keeps the size its source gives"
        );
    }

    #[test]
    fn last_days_follow_the_updated_tables() {
        let mut catalog = CatalogDoc::parse(include_str!("../../../assets/catalog.json")).unwrap();
        let mut lifecycle =
            lifecycle_tables::parse(include_str!("../../../assets/lifecycle.json")).unwrap();
        let mut report = Report::default();
        sync_support_until(&mut catalog, &lifecycle, &mut report);
        assert!(report.changes.is_empty(), "{:?}", report.changes);
        if let Some(table) = lifecycle
            .get_mut("php")
            .and_then(|php| php.get_mut("last_day"))
        {
            table.set("8.2", Json::text("2027-06-30"));
        }
        sync_support_until(&mut catalog, &lifecycle, &mut report);
        assert_eq!(report.changes.len(), 1, "{:?}", report.changes);
        assert!(
            report.changes[0].text.starts_with("PHP 8.2."),
            "{:?}",
            report.changes
        );
        assert!(
            report.changes[0].text.ends_with("support_until"),
            "{:?}",
            report.changes
        );
    }
}
