//! `assets/catalog.json` as a list of entries in file order: read, changed entry by entry and
//! written back, so only the entries that changed show in the pull request.

use pendevo_core::builds::Arch;
use pendevo_core::catalog::{ArchiveKind, ComponentKind, Release, validate};

use crate::json::{self, Json};
use crate::report::Report;

/// The catalog file, relative to the repository.
pub const FILE: &str = "assets/catalog.json";

/// The catalog file being updated.
#[derive(Debug, Clone)]
pub struct CatalogDoc {
    root: Json,
}

impl CatalogDoc {
    /// Reads the catalog text.
    ///
    /// * `text` - the file's text.
    ///
    /// Returns the document, or why it cannot be read (broken JSON, an entry PenDevo would
    /// refuse).
    pub fn parse(text: &str) -> Result<CatalogDoc, String> {
        let root = json::parse(text).map_err(|error| format!("{FILE}: {error}"))?;
        if root.get("releases").and_then(Json::as_array).is_none() {
            return Err(format!("{FILE} has no \"releases\" list"));
        }
        let document = CatalogDoc { root };
        for index in 0..document.len() {
            document.release_at(index)?;
        }
        Ok(document)
    }

    /// Returns the file's text.
    pub fn to_text(&self) -> String {
        json::to_text(&self.root)
    }

    fn entries(&self) -> &[Json] {
        self.root
            .get("releases")
            .and_then(Json::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    fn entries_mut(&mut self) -> Option<&mut Vec<Json>> {
        self.root.get_mut("releases").and_then(Json::as_array_mut)
    }

    /// Returns how many entries there are.
    pub fn len(&self) -> usize {
        self.entries().len()
    }

    /// Returns one entry as a release.
    ///
    /// * `index` - the entry's place in the file.
    pub fn release_at(&self, index: usize) -> Result<Release, String> {
        let Some(entry) = self.entries().get(index) else {
            return Err(format!("{FILE}: no entry {index}"));
        };
        let release: Release = serde_json::from_value(entry.to_value())
            .map_err(|error| format!("{FILE}: entry {index}: {error}"))?;
        validate(&release).map_err(|message| {
            format!("{FILE}: {} {}: {message}", release.kind, release.version)
        })?;
        Ok(release)
    }

    /// Returns every entry as a release, in file order. Entries were checked when the file was
    /// read, so none is left out.
    pub fn releases(&self) -> Vec<Release> {
        (0..self.len())
            .filter_map(|index| self.release_at(index).ok())
            .collect()
    }

    /// Returns the places of the entries of one component, in file order.
    ///
    /// * `kind` - the component.
    pub fn indexes_of(&self, kind: ComponentKind) -> Vec<usize> {
        let releases = self.releases();
        (0..releases.len())
            .filter(|index| releases[*index].kind == kind)
            .collect()
    }

    /// Returns the place of the entry with this component, version and processor.
    ///
    /// * `kind` - the component.
    /// * `version` - the version.
    /// * `arch` - the processor.
    pub fn find(&self, kind: ComponentKind, version: &str, arch: Arch) -> Option<usize> {
        self.releases().iter().position(|release| {
            release.kind == kind && release.version == version && release.arch == arch
        })
    }

    /// Returns a pinned file: the SHA-256, its source and the size of an entry of this
    /// component whose first address is `url`, so a file already pinned is not downloaded
    /// again.
    ///
    /// * `kind` - the component.
    /// * `url` - the download address.
    pub fn pinned(&self, kind: ComponentKind, url: &str) -> Option<Release> {
        self.releases().into_iter().find(|release| {
            release.kind == kind
                && release.urls.iter().any(|known| known == url)
                && release.sha256.is_some()
                && release.size.is_some()
        })
    }

    /// Puts a release in place of the entry at `index` and notes it: a change when the
    /// version stays, else a removal and an addition. Nothing happens when they are the same.
    ///
    /// * `index` - the entry to replace.
    /// * `release` - the new release.
    /// * `report` - where the change is noted.
    pub fn replace(&mut self, index: usize, release: &Release, report: &mut Report) {
        let Ok(old) = self.release_at(index) else {
            return;
        };
        if old == *release {
            return;
        }
        if old.version == release.version && old.arch == release.arch {
            report.changed(
                FILE,
                format!(
                    "{}: {}",
                    describe(release),
                    changed_fields(&old, release).join(", ")
                ),
            );
        } else {
            report.removed(FILE, describe(&old));
            report.added(FILE, added_text(release));
        }
        if let Some(entries) = self.entries_mut()
            && let Some(slot) = entries.get_mut(index)
        {
            *slot = release_entry(release);
        }
    }

    /// Adds a release after the last entry of its component (at the end when there is none),
    /// or in place of the entry with the same version and processor.
    ///
    /// * `release` - the release.
    /// * `report` - where the change is noted.
    pub fn put(&mut self, release: &Release, report: &mut Report) {
        if let Some(index) = self.find(release.kind, &release.version, release.arch) {
            self.replace(index, release, report);
            return;
        }
        let place = match self.indexes_of(release.kind).last() {
            Some(last) => last + 1,
            None => self.len(),
        };
        report.added(FILE, added_text(release));
        if let Some(entries) = self.entries_mut() {
            entries.insert(place, release_entry(release));
        }
    }

    /// Removes the entry at `index` and notes it.
    ///
    /// * `index` - the entry.
    /// * `why` - added to the note, such as "every link is dead".
    /// * `report` - where the change is noted.
    pub fn remove(&mut self, index: usize, why: &str, report: &mut Report) {
        if let Ok(old) = self.release_at(index) {
            report.removed(FILE, format!("{} ({why})", describe(&old)));
        }
        if let Some(entries) = self.entries_mut()
            && index < entries.len()
        {
            entries.remove(index);
        }
    }

    /// Changes the addresses of the entry at `index` without a note (the caller notes why).
    ///
    /// * `index` - the entry.
    /// * `urls` - the new addresses.
    pub fn set_urls(&mut self, index: usize, urls: &[String]) {
        if let Some(entries) = self.entries_mut()
            && let Some(entry) = entries.get_mut(index)
        {
            entry.set(
                "urls",
                Json::Array(urls.iter().map(|url| Json::text(url)).collect()),
            );
        }
    }

    /// Sets the entries of one component to a new list, as a refresh found it. An entry with
    /// the same version and processor is replaced in its place; a new release takes the place
    /// of an entry of the same line that goes; other new releases go after the component's last
    /// entry. Entries the new list does not have are removed unless `keep` says so.
    ///
    /// * `kind` - the component.
    /// * `new` - its releases.
    /// * `keep` - returns true for an entry to keep although the new list does not have it.
    /// * `report` - where the changes are noted.
    pub fn replace_kind(
        &mut self,
        kind: ComponentKind,
        new: &[Release],
        keep: &dyn Fn(&Release) -> bool,
        report: &mut Report,
    ) {
        let in_new = |release: &Release| {
            new.iter().any(|candidate| {
                candidate.version == release.version && candidate.arch == release.arch
            })
        };
        let mut going: Vec<(String, Arch)> = Vec::new();
        for release in self.releases() {
            if release.kind == kind && !in_new(&release) && !keep(&release) {
                going.push((release.version.clone(), release.arch));
            }
        }
        for release in new {
            if self.find(kind, &release.version, release.arch).is_some() {
                self.put(release, report);
                continue;
            }
            let same_line = going.iter().position(|(version, arch)| {
                *arch == release.arch && line(kind, version) == line(kind, &release.version)
            });
            if let Some(position) = same_line {
                let (version, arch) = going.remove(position);
                if let Some(index) = self.find(kind, &version, arch) {
                    self.replace(index, release, report);
                    continue;
                }
            }
            self.put(release, report);
        }
        for (version, arch) in going {
            if let Some(index) = self.find(kind, &version, arch) {
                self.remove(index, "no longer listed by its source", report);
            }
        }
    }
}

/// Returns the line a version belongs to: the major version of Node.js, else major.minor.
///
/// * `kind` - the component.
/// * `version` - the version.
pub fn line(kind: ComponentKind, version: &str) -> String {
    match kind {
        ComponentKind::Node => version.split('.').next().unwrap_or_default().to_owned(),
        _ => pendevo_core::builds::series(version),
    }
}

/// Returns how a release is named in the summary: "PHP 5.6.40 (NTS x64 VC11)".
///
/// * `release` - the release.
pub fn describe(release: &Release) -> String {
    let mut text = format!("{} {}", release.kind.display_name(), release.version);
    if !release.build.is_empty() {
        text.push_str(&format!(" ({})", release.build));
    }
    if release.arch != Arch::X64 && !release.build.contains(release.arch.label()) {
        text.push_str(&format!(" {}", release.arch.label()));
    }
    text
}

/// Returns the summary line of an added release, saying where its SHA-256 comes from.
fn added_text(release: &Release) -> String {
    let source = if release.sha256_source.as_deref() == Some("pendevo") {
        "SHA-256 computed by PenDevo (the source publishes none)"
    } else {
        "official SHA-256"
    };
    format!("{}, {source}", describe(release))
}

/// Returns the names of the fields that differ between two releases.
fn changed_fields(old: &Release, new: &Release) -> Vec<String> {
    let old_value = serde_json::to_value(old).unwrap_or_default();
    let new_value = serde_json::to_value(new).unwrap_or_default();
    let mut names = Vec::new();
    if let (Some(old_map), Some(new_map)) = (old_value.as_object(), new_value.as_object()) {
        for (name, value) in new_map {
            if old_map.get(name) != Some(value) {
                names.push(name.clone());
            }
        }
        for name in old_map.keys() {
            if !new_map.contains_key(name) {
                names.push(name.clone());
            }
        }
    }
    names
}

/// Returns a release as a catalog entry, with the keys in the order the file uses and only the
/// fields the file writes: the processor only when it is not x64, `end_of_life` only when
/// no last day of support is known.
///
/// * `release` - the release.
pub fn release_entry(release: &Release) -> Json {
    let mut entry = Json::object();
    let kind = serde_json::to_value(release.kind).unwrap_or_default();
    entry.set("kind", Json::from_value(&kind));
    entry.set("version", Json::text(&release.version));
    entry.set("build", Json::text(&release.build));
    if release.arch != Arch::X64 {
        entry.set("arch", Json::text(release.arch.label()));
    }
    entry.set(
        "urls",
        Json::Array(release.urls.iter().map(|url| Json::text(url)).collect()),
    );
    match &release.sha256 {
        Some(sha256) => entry.set("sha256", Json::text(sha256)),
        None => entry.set("sha256", Json::Null),
    }
    if let Some(sha1) = &release.sha1 {
        entry.set("sha1", Json::text(sha1));
    }
    match release.size {
        Some(size) => entry.set("size", Json::Number(size.into())),
        None => entry.set("size", Json::Null),
    }
    let archive = match release.archive {
        ArchiveKind::Zip => "zip",
        ArchiveKind::File => "file",
        ArchiveKind::TarBz2 => "tar_bz2",
    };
    entry.set("archive", Json::text(archive));
    if let Some(source) = &release.sha256_source {
        entry.set("sha256_source", Json::text(source));
    }
    if let Some(root) = &release.root {
        entry.set("root", Json::text(root));
    }
    if !release.skip.is_empty() {
        entry.set(
            "skip",
            Json::Array(release.skip.iter().map(|path| Json::text(path)).collect()),
        );
    }
    if let Some(file_name) = &release.file_name {
        entry.set("file_name", Json::text(file_name));
    }
    entry.set("lts", Json::Bool(release.lts));
    if release.support_until.is_none() || release.end_of_life_mark {
        entry.set("end_of_life", Json::Bool(release.end_of_life_mark));
    }
    if let Some(day) = &release.support_until {
        entry.set("support_until", Json::text(day));
    }
    if let Some(note) = &release.note {
        entry.set("note", Json::text(note));
    }
    if release.archived {
        entry.set("archived", Json::Bool(true));
    }
    entry
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SMALL: &str = r#"{
  "schema": 1,
  "releases": [
    {
      "kind": "nginx",
      "version": "1.30.8",
      "build": "stable",
      "urls": [
        "https://nginx.org/download/nginx-1.30.8.zip"
      ],
      "sha256": "1111111111111111111111111111111111111111111111111111111111111111",
      "size": 100,
      "archive": "zip",
      "sha256_source": "pendevo",
      "lts": false,
      "end_of_life": false
    },
    {
      "kind": "nginx",
      "version": "1.28.3",
      "build": "legacy",
      "urls": [
        "https://nginx.org/download/nginx-1.28.3.zip"
      ],
      "sha256": "2222222222222222222222222222222222222222222222222222222222222222",
      "size": 90,
      "archive": "zip",
      "sha256_source": "pendevo",
      "lts": false,
      "end_of_life": false
    },
    {
      "kind": "bun",
      "version": "1.4.5",
      "build": "windows x64",
      "urls": [
        "https://github.com/oven-sh/bun/releases/download/bun-v1.4.5/bun-windows-x64.zip"
      ],
      "sha256": "3333333333333333333333333333333333333333333333333333333333333333",
      "size": 80,
      "archive": "zip",
      "lts": false,
      "end_of_life": false
    }
  ]
}
"#;

    /// Every entry of the real catalog is written by `release_entry` exactly as the file has
    /// it, apart from the entries written by hand with a key order or field of their own, so a
    /// replaced entry shows as a change only in the fields that changed.
    #[test]
    fn entries_are_written_like_the_file_writes_them() {
        let text = include_str!("../../../assets/catalog.json").replace("\r\n", "\n");
        let document = CatalogDoc::parse(&text).unwrap();
        let mut same = 0;
        for index in 0..document.len() {
            let release = document.release_at(index).unwrap();
            if release_entry(&release) == document.entries()[index] {
                same += 1;
            }
        }
        assert!(
            same * 10 >= document.len() * 9,
            "{same} of {}",
            document.len()
        );
    }

    #[test]
    fn a_refreshed_list_replaces_the_line_in_place_and_keeps_other_entries() {
        let mut document = CatalogDoc::parse(SMALL).unwrap();
        let mut report = Report::default();
        let mut stable = document.release_at(0).unwrap();
        stable.version = "1.30.9".to_owned();
        stable.urls = vec!["https://nginx.org/download/nginx-1.30.9.zip".to_owned()];
        let mut mainline = stable.clone();
        mainline.version = "1.31.0".to_owned();
        mainline.build = "mainline".to_owned();
        document.replace_kind(
            ComponentKind::Nginx,
            &[stable, mainline],
            &|release| release.build == "legacy",
            &mut report,
        );
        let versions: Vec<String> = document
            .releases()
            .iter()
            .map(|release| release.version.clone())
            .collect();
        assert_eq!(versions, vec!["1.30.9", "1.28.3", "1.31.0", "1.4.5"]);
        let added: Vec<&str> = report
            .changes
            .iter()
            .filter(|change| change.kind == crate::report::ChangeKind::Added)
            .map(|change| change.text.as_str())
            .collect();
        assert_eq!(added.len(), 2, "{added:?}");
        assert_eq!(
            report
                .changes
                .iter()
                .filter(|change| change.kind == crate::report::ChangeKind::Removed)
                .count(),
            1
        );
    }

    #[test]
    fn an_unchanged_list_changes_nothing_and_a_new_hash_is_a_change() {
        let mut document = CatalogDoc::parse(SMALL).unwrap();
        let mut report = Report::default();
        let bun = document.release_at(2).unwrap();
        document.replace_kind(
            ComponentKind::Bun,
            std::slice::from_ref(&bun),
            &|_| false,
            &mut report,
        );
        assert!(report.changes.is_empty());
        assert_eq!(document.to_text(), SMALL);
        let mut rebuilt = bun;
        rebuilt.sha256 = Some("4".repeat(64));
        document.replace_kind(ComponentKind::Bun, &[rebuilt], &|_| false, &mut report);
        assert_eq!(report.changes.len(), 1);
        assert_eq!(report.changes[0].text, "Bun 1.4.5 (windows x64): sha256");
    }

    #[test]
    fn pinned_files_are_found_by_address() {
        let document = CatalogDoc::parse(SMALL).unwrap();
        let pinned = document
            .pinned(
                ComponentKind::Nginx,
                "https://nginx.org/download/nginx-1.28.3.zip",
            )
            .unwrap();
        assert_eq!(pinned.size, Some(90));
        assert!(
            document
                .pinned(
                    ComponentKind::Nginx,
                    "https://nginx.org/download/nginx-1.28.4.zip"
                )
                .is_none()
        );
    }
}
