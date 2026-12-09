//! Scanning `<data>\bin` (design updates E). Runs at start, when Components opens and on
//! Rescan.
//!
//! * A folder with a manifest is only read; its main file must still exist.
//! * A folder without one is recognised (see [`crate::builds::detect`]); when its version is
//!   found and it runs, a manifest is written with `source: "hand"`.
//! * Two folders with the same id (a copied folder): the one at the recorded path keeps it,
//!   the other gets a new id.
//! * A folder whose manifest was deleted keeps the id `builds.json` recorded for its name,
//!   unless another folder of the component holds that id now, so its projects and instances
//!   still find it.
//! * Folders from older PenDevo versions (`bin\php\8.4.15` with `.pendevo-installed.json`)
//!   get a manifest; the caller re-pins projects and instances from version to id.
//!
//! PenDevo never renames or deletes a user's folder here; only its own `.tmp-*` folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Deserialize;

use crate::builds::detect::{Detection, Detector, Health};
use crate::builds::manifest::{
    Arch, Manifest, Source, VersionSource, new_id, read_manifest, write_manifest,
};
use crate::builds::names::guess_from_folder_name;
use crate::builds::registry::{CachedFolder, Fingerprint, KnownBuild, Registry};
use crate::builds::{component_folder, main_file};
use crate::catalog::{ComponentKind, compare_versions};

/// The marker file older PenDevo versions wrote into `bin\<kind>\<version>`.
pub const LEGACY_MARKER: &str = ".pendevo-installed.json";

/// Folders that start with this are unfinished installs.
pub const TEMPORARY_PREFIX: &str = ".tmp-";

/// One folder found in `bin`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundBuild {
    pub kind: ComponentKind,
    pub folder: PathBuf,
    /// The folder name, shown in mono under the version.
    pub folder_name: String,
    /// Set for a build projects can use: recognised, with its manifest written.
    pub manifest: Option<Manifest>,
    /// The version and build for display, and whether it can be used.
    pub detection: Detection,
    /// The version the folder name says, when it differs from the real one
    /// ("Folder name says 8.4.14").
    pub folder_name_says: Option<String>,
}

impl FoundBuild {
    /// Returns the build id, for a recognised build.
    pub fn id(&self) -> Option<&str> {
        self.manifest.as_ref().map(|manifest| manifest.id.as_str())
    }
}

/// A folder from an older PenDevo that now has a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migrated {
    pub kind: ComponentKind,
    /// The old folder name, which was also the version projects pinned.
    pub version: String,
    pub id: String,
}

/// What a scan found.
#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    pub builds: Vec<FoundBuild>,
    pub migrated: Vec<Migrated>,
    /// Manifests or the registry that could not be written.
    pub errors: Vec<String>,
    /// The build folders looked at (the start's log line).
    pub folders: usize,
    /// The folders that were run to recognise them (the start's log line).
    pub detected: usize,
    /// The scan stopped early (PenDevo closed during its start): the list is not complete and
    /// the registry was not written.
    pub stopped: bool,
}

/// What the old marker file held.
#[derive(Debug, Deserialize)]
struct LegacyMarker {
    version: String,
    #[serde(default)]
    build: String,
    #[serde(default)]
    sha256: Option<String>,
}

/// Removes unfinished installs: `.tmp-*` folders in each component folder and the old
/// `bin\.staging` folder. Run at start.
///
/// * `bin` - `<data>\bin`.
pub fn clean_temporary_folders(bin: &Path) {
    let _ = std::fs::remove_dir_all(bin.join(".staging"));
    for kind in ComponentKind::ALL {
        let Ok(entries) = std::fs::read_dir(component_folder(bin, kind)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(TEMPORARY_PREFIX) && entry.path().is_dir() {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Returns what tells a scan that a folder changed.
///
/// * `kind` - the component.
/// * `folder` - the build folder.
fn fingerprint(kind: ComponentKind, folder: &Path) -> Fingerprint {
    let modified = std::fs::metadata(folder)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let main_size = std::fs::metadata(folder.join(main_file(kind)))
        .ok()
        .map(|metadata| metadata.len());
    Fingerprint {
        modified,
        main_size,
    }
}

/// Reads build words such as "NTS x64 VS17" (an old marker, or a catalog release).
///
/// * `text` - the words.
///
/// Returns the build ("nts" or "ts"), the toolset ("vs17") and the processor (x64 unless
/// the words say x86).
pub fn legacy_build_words(text: &str) -> (Option<String>, Option<String>, Arch) {
    let mut build = None;
    let mut toolset = None;
    let mut arch = Arch::X64;
    for word in text.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if lower == "nts" || lower == "ts" {
            build = Some(lower);
        } else if lower == "x86" {
            arch = Arch::X86;
        } else if lower.starts_with("vs") || lower.starts_with("vc") {
            toolset = Some(lower);
        }
    }
    (build, toolset, arch)
}

/// Lists the build folders of one component, sorted by name. Hidden and temporary folders
/// are skipped.
fn folders_of(bin: &Path, kind: ComponentKind) -> Vec<(String, PathBuf)> {
    let mut list = Vec::new();
    let Ok(entries) = std::fs::read_dir(component_folder(bin, kind)) else {
        return list;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !path.is_dir() || name.starts_with('.') {
            continue;
        }
        list.push((name, path));
    }
    list.sort();
    list
}

/// Returns the detection that a manifest stands for.
///
/// * `manifest` - the manifest.
/// * `main_exists` - whether the main file is still there.
fn detection_of_manifest(manifest: &Manifest, main_exists: bool) -> Detection {
    Detection {
        version: Some(manifest.version.clone()),
        build: manifest.build.clone(),
        toolset: manifest.toolset.clone(),
        arch: Some(manifest.arch),
        version_source: Some(manifest.version_source),
        health: if main_exists {
            Health::Ready
        } else {
            Health::MainFileMissing
        },
    }
}

/// Scans every component folder of `bin`.
///
/// * `bin` - `<data>\bin`.
/// * `detector` - recognises folders without a manifest.
/// * `now` - the time, Unix seconds, for `added_at`.
/// * `redetect` - Rescan: recognise folders without a manifest again even when they did
///   not change (a Visual C++ runtime may have been installed since).
///
/// Returns every folder found; the registry is updated on disk.
pub fn scan(bin: &Path, detector: &dyn Detector, now: u64, redetect: bool) -> ScanReport {
    scan_reporting(bin, detector, now, redetect, &mut |_, _| true)
}

/// Does [`scan`] and reports each build folder before it is read.
///
/// * `bin` - `<data>\bin`.
/// * `detector` - recognises folders without a manifest.
/// * `now` - the time, Unix seconds, for `added_at`.
/// * `redetect` - recognise folders without a manifest again even when they did not change.
/// * `on_folder` - called before each folder with the folders done and all folders; returning
///   `false` stops the scan there (the report is then marked `stopped`).
///
/// Returns every folder found; the registry is updated on disk unless the scan stopped.
pub fn scan_reporting(
    bin: &Path,
    detector: &dyn Detector,
    now: u64,
    redetect: bool,
    on_folder: &mut dyn FnMut(usize, usize) -> bool,
) -> ScanReport {
    let old_registry = Registry::load(bin);
    let mut report = ScanReport::default();
    let mut registry = Registry::default();
    // A recognised PHP, so Composer can be asked its version.
    let mut php_for_composer: Option<PathBuf> = None;
    let mut folders_by_kind = Vec::new();
    for kind in ComponentKind::ALL {
        folders_by_kind.push((kind, folders_of(bin, kind)));
    }
    let total: usize = folders_by_kind
        .iter()
        .map(|(_, folders)| folders.len())
        .sum();

    for (kind, folders) in folders_by_kind {
        let mut found_here: Vec<FoundBuild> = Vec::new();
        // Read every manifest of the component first, so a folder that lost its manifest
        // only takes back its recorded id when no other folder holds it.
        let mut manifests: Vec<Option<Manifest>> = Vec::new();
        let mut held_ids: HashSet<String> = HashSet::new();
        for (_, folder) in &folders {
            let manifest = read_manifest(folder);
            if let Some(manifest) = &manifest {
                held_ids.insert(manifest.id.clone());
            }
            manifests.push(manifest);
        }
        for ((name, folder), mut manifest) in folders.into_iter().zip(manifests) {
            if !on_folder(report.folders, total) {
                report.stopped = true;
                return report;
            }
            report.folders += 1;
            let main_exists = folder.join(main_file(kind)).is_file();

            if manifest.is_none()
                && let Some(migrated) = migrate_legacy(kind, &name, &folder, now)
            {
                match write_manifest(&folder, &migrated) {
                    Ok(()) => {
                        let _ = std::fs::remove_file(folder.join(LEGACY_MARKER));
                        report.migrated.push(Migrated {
                            kind,
                            version: name.clone(),
                            id: migrated.id.clone(),
                        });
                        manifest = Some(migrated);
                    }
                    Err(error) => report.errors.push(format!(
                        "Cannot write the manifest of {}: {error}",
                        folder.display()
                    )),
                }
            }

            if let Some(manifest) = manifest {
                found_here.push(FoundBuild {
                    kind,
                    folder_name: name,
                    folder,
                    detection: detection_of_manifest(&manifest, main_exists),
                    manifest: Some(manifest),
                    folder_name_says: None,
                });
                continue;
            }

            let print = fingerprint(kind, &folder);
            let cached = old_registry.unrecognised.iter().find(|cached| {
                cached.kind == kind && cached.folder == name && cached.fingerprint == print
            });
            let detection = match cached {
                Some(cached) if !redetect => cached.detection.clone(),
                _ => {
                    let php = if kind == ComponentKind::Composer {
                        php_for_composer.as_deref()
                    } else {
                        None
                    };
                    report.detected += 1;
                    detector.detect(kind, &folder, php)
                }
            };

            let mut written = None;
            if let Health::Ready = detection.health
                && let Some(version) = detection.version.clone()
                && let Some(version_source) = detection.version_source
            {
                let new = Manifest {
                    id: recorded_id(&old_registry, kind, &name, &held_ids)
                        .unwrap_or_else(|| new_id(kind)),
                    component: kind,
                    version,
                    build: detection.build.clone(),
                    arch: detection.arch.unwrap_or(Arch::X64),
                    toolset: detection.toolset.clone(),
                    source: Source::Hand,
                    version_source,
                    checksum: None,
                    added_at: now,
                };
                match write_manifest(&folder, &new) {
                    Ok(()) => written = Some(new),
                    Err(error) => report.errors.push(format!(
                        "Cannot write the manifest of {}: {error}",
                        folder.display()
                    )),
                }
            }
            if written.is_none() {
                registry.unrecognised.push(CachedFolder {
                    kind,
                    folder: name.clone(),
                    fingerprint: print,
                    detection: detection.clone(),
                });
            }
            found_here.push(FoundBuild {
                kind,
                folder_name: name,
                folder,
                detection,
                manifest: written,
                folder_name_says: None,
            });
        }

        give_copies_new_ids(&mut found_here, &old_registry, now, &mut report);
        for found in &mut found_here {
            found.folder_name_says = folder_name_disagrees(found);
            if let Some(manifest) = &found.manifest {
                registry.builds.push(KnownBuild {
                    id: manifest.id.clone(),
                    kind,
                    folder: found.folder_name.clone(),
                });
            }
        }
        if kind == ComponentKind::Php {
            php_for_composer = newest_ready_php(&found_here);
        }
        report.builds.extend(found_here);
    }

    if registry != old_registry
        && let Err(error) = registry.save(bin)
    {
        report
            .errors
            .push(format!("Cannot write the build list: {error}"));
    }
    report
}

/// Returns the id `builds.json` recorded for a folder that has no manifest now, so a deleted
/// manifest does not cut the folder off from its projects and instances.
///
/// * `old_registry` - the registry from before this scan.
/// * `kind` - the component.
/// * `name` - the folder name.
/// * `held_ids` - the ids the component's manifests hold now.
///
/// Returns the recorded id, or `None` when there is none or another folder holds it.
fn recorded_id(
    old_registry: &Registry,
    kind: ComponentKind,
    name: &str,
    held_ids: &HashSet<String>,
) -> Option<String> {
    let known = old_registry
        .builds
        .iter()
        .find(|known| known.kind == kind && known.folder == name)?;
    if held_ids.contains(&known.id) {
        return None;
    }
    Some(known.id.clone())
}

/// Turns an old marker folder into a manifest.
fn migrate_legacy(kind: ComponentKind, name: &str, folder: &Path, now: u64) -> Option<Manifest> {
    let text = std::fs::read_to_string(folder.join(LEGACY_MARKER)).ok()?;
    let marker: LegacyMarker = serde_json::from_str(&text).ok()?;
    let (build, toolset, arch) = legacy_build_words(&marker.build);
    let version = if marker.version.is_empty() {
        name.to_owned()
    } else {
        marker.version
    };
    Some(Manifest {
        id: new_id(kind),
        component: kind,
        version,
        build: if kind == ComponentKind::Php {
            build
        } else {
            None
        },
        arch,
        toolset: if kind == ComponentKind::Php {
            toolset
        } else {
            None
        },
        source: Source::Install,
        version_source: VersionSource::Run,
        checksum: marker.sha256.map(|hash| format!("sha256:{hash}")),
        added_at: now,
    })
}

/// Gives a new id to folders that copy another folder's manifest. The folder at the path
/// the registry recorded keeps the id; without a record, the first folder by name does.
fn give_copies_new_ids(
    found: &mut [FoundBuild],
    old_registry: &Registry,
    now: u64,
    report: &mut ScanReport,
) {
    let mut by_id: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, build) in found.iter().enumerate() {
        if let Some(id) = build.id() {
            by_id.entry(id.to_owned()).or_default().push(index);
        }
    }
    for (id, indexes) in by_id {
        if indexes.len() < 2 {
            continue;
        }
        let recorded = old_registry
            .folder_of(&id)
            .map(|known| known.folder.clone());
        let keeper = indexes
            .iter()
            .copied()
            .find(|index| Some(&found[*index].folder_name) == recorded.as_ref())
            .unwrap_or(indexes[0]);
        for index in indexes {
            if index == keeper {
                continue;
            }
            let build = &mut found[index];
            let Some(manifest) = &mut build.manifest else {
                continue;
            };
            manifest.id = new_id(build.kind);
            manifest.source = Source::Hand;
            manifest.added_at = now;
            if let Err(error) = write_manifest(&build.folder, manifest) {
                report.errors.push(format!(
                    "Cannot write the manifest of {}: {error}",
                    build.folder.display()
                ));
            }
        }
    }
}

/// Returns the version the folder name says when it differs from the recognised one.
fn folder_name_disagrees(found: &FoundBuild) -> Option<String> {
    if found.detection.version_source == Some(VersionSource::Name) {
        return None;
    }
    let version = found.detection.version.as_ref()?;
    let guess = guess_from_folder_name(found.kind, &found.folder_name)?;
    if &guess.version == version {
        None
    } else {
        Some(guess.version)
    }
}

/// Returns `php.exe` of the newest usable PHP build.
fn newest_ready_php(found: &[FoundBuild]) -> Option<PathBuf> {
    let mut best: Option<(&str, PathBuf)> = None;
    for build in found {
        let Some(manifest) = &build.manifest else {
            continue;
        };
        let php = build.folder.join("php.exe");
        if build.detection.health != Health::Ready || !php.is_file() {
            continue;
        }
        let newer = match &best {
            Some((version, _)) => compare_versions(&manifest.version, version).is_gt(),
            None => true,
        };
        if newer {
            best = Some((&manifest.version, php));
        }
    }
    best.map(|(_, php)| php)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::builds::detect::RunOutput;
    use crate::builds::detect::detect_with;

    /// Prints a fixed PHP version for every PHP folder and counts the runs.
    struct FakeDetector {
        runs: Cell<u32>,
        prints: String,
    }

    impl Detector for FakeDetector {
        fn detect(&self, kind: ComponentKind, folder: &Path, php: Option<&Path>) -> Detection {
            self.runs.set(self.runs.get() + 1);
            let text = self.prints.clone();
            let run = move |_: &Path, _: &[String]| -> Option<RunOutput> {
                Some(RunOutput {
                    exit_code: Some(0),
                    text: text.clone(),
                })
            };
            let all_installed = |_: &str, _: Arch| true;
            detect_with(kind, folder, php, &run, &all_installed)
        }
    }

    fn fake(prints: &str) -> FakeDetector {
        FakeDetector {
            runs: Cell::new(0),
            prints: prints.to_owned(),
        }
    }

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pendevo-scan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bin")).unwrap();
        root
    }

    fn php_folder(bin: &Path, name: &str) -> PathBuf {
        let folder = bin.join("php").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("php-cgi.exe"), "fake").unwrap();
        folder
    }

    const PHP_8415: &str = "PHP 8.4.15 (cgi-fcgi) (built: Nov 20 2025) (NTS Visual C++ 2022 x64)";

    #[test]
    fn a_hand_copied_build_gets_a_manifest_and_is_not_run_again() {
        let root = root("hand");
        let bin = root.join("bin");
        let folder = php_folder(&bin, "php84-custom-pecl");
        let detector = fake(PHP_8415);
        let report = scan(&bin, &detector, 100, false);
        assert_eq!(report.builds.len(), 1);
        let manifest = report.builds[0].manifest.clone().unwrap();
        assert_eq!(manifest.version, "8.4.15");
        assert_eq!(manifest.source, Source::Hand);
        assert_eq!(read_manifest(&folder), Some(manifest.clone()));

        let again = scan(&bin, &detector, 200, true);
        assert_eq!(
            detector.runs.get(),
            1,
            "a folder with a manifest is only read"
        );
        assert_eq!(again.builds[0].id(), Some(manifest.id.as_str()));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn two_folders_of_the_same_version_are_two_builds() {
        let root = root("same-version");
        let bin = root.join("bin");
        php_folder(&bin, "php-8.4.15-nts-Win32-vs17-x64");
        php_folder(&bin, "php84-custom-pecl");
        let report = scan(&bin, &fake(PHP_8415), 100, false);
        let ids: Vec<&str> = report
            .builds
            .iter()
            .filter_map(|build| build.id())
            .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_copied_folder_gets_a_new_id_and_the_original_keeps_its_own() {
        let root = root("copy");
        let bin = root.join("bin");
        let original = php_folder(&bin, "php-8.4.15-nts-Win32-vs17-x64");
        let detector = fake(PHP_8415);
        let first = scan(&bin, &detector, 100, false);
        let id = first.builds[0].id().unwrap().to_owned();

        // The user copies the folder, manifest and all, under a name sorted before it.
        let copy = php_folder(&bin, "a-copy-of-php");
        let manifest = read_manifest(&original).unwrap();
        write_manifest(&copy, &manifest).unwrap();

        let second = scan(&bin, &detector, 200, false);
        assert_eq!(read_manifest(&original).unwrap().id, id);
        let copied = read_manifest(&copy).unwrap();
        assert_ne!(copied.id, id);
        assert_eq!(copied.source, Source::Hand);
        assert_eq!(
            second
                .builds
                .iter()
                .filter(|build| build.id().is_some())
                .count(),
            2
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn folders_that_are_not_builds_are_listed_without_a_manifest() {
        let root = root("unknown");
        let bin = root.join("bin");
        std::fs::create_dir_all(bin.join("php").join("xampp")).unwrap();
        std::fs::create_dir_all(bin.join("php").join(".tmp-php-8.5.12")).unwrap();
        let detector = fake("");
        let report = scan(&bin, &detector, 100, false);
        assert_eq!(report.builds.len(), 1, "temporary folders are skipped");
        assert_eq!(report.builds[0].manifest, None);
        assert!(matches!(
            report.builds[0].detection.health,
            Health::NotRecognised { .. }
        ));

        // Not run again at the next start while the folder is unchanged; Rescan runs it.
        scan(&bin, &detector, 200, false);
        assert_eq!(detector.runs.get(), 1);
        scan(&bin, &detector, 300, true);
        assert_eq!(detector.runs.get(), 2);

        clean_temporary_folders(&bin);
        assert!(!bin.join("php").join(".tmp-php-8.5.12").exists());
        assert!(
            bin.join("php").join("xampp").exists(),
            "user folders are never deleted"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_version_folders_are_migrated() {
        let root = root("legacy");
        let bin = root.join("bin");
        let folder = php_folder(&bin, "8.4.15");
        std::fs::write(
            folder.join(LEGACY_MARKER),
            r#"{"kind": "php", "version": "8.4.15", "build": "NTS x64 VS17", "sha256": "ab"}"#,
        )
        .unwrap();
        let detector = fake("");
        let report = scan(&bin, &detector, 100, false);
        assert_eq!(detector.runs.get(), 0);
        let manifest = read_manifest(&folder).unwrap();
        assert_eq!(manifest.source, Source::Install);
        assert_eq!(manifest.build.as_deref(), Some("nts"));
        assert_eq!(manifest.toolset.as_deref(), Some("vs17"));
        assert_eq!(manifest.checksum.as_deref(), Some("sha256:ab"));
        assert_eq!(
            report.migrated,
            vec![Migrated {
                kind: ComponentKind::Php,
                version: "8.4.15".to_owned(),
                id: manifest.id
            }]
        );
        assert!(!folder.join(LEGACY_MARKER).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_build_whose_program_is_gone_is_marked() {
        let root = root("gone");
        let bin = root.join("bin");
        let folder = php_folder(&bin, "php-8.4.15-nts-Win32-vs17-x64");
        scan(&bin, &fake(PHP_8415), 100, false);
        std::fs::remove_file(folder.join("php-cgi.exe")).unwrap();
        let report = scan(&bin, &fake(PHP_8415), 200, false);
        assert_eq!(report.builds[0].detection.health, Health::MainFileMissing);
        assert!(report.builds[0].manifest.is_some());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_deleted_manifest_gives_the_folder_its_old_id_back() {
        let root = root("deleted-manifest");
        let bin = root.join("bin");
        let folder = php_folder(&bin, "php-8.4.15-nts-Win32-vs17-x64");
        let detector = fake(PHP_8415);
        let first = scan(&bin, &detector, 100, false);
        let id = first.builds[0].id().unwrap().to_owned();

        std::fs::remove_file(folder.join(crate::builds::manifest::MANIFEST_FILE)).unwrap();
        let second = scan(&bin, &detector, 200, false);
        assert_eq!(second.builds[0].id(), Some(id.as_str()));
        assert_eq!(read_manifest(&folder).unwrap().id, id);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_deleted_manifest_and_registry_give_a_new_id() {
        let root = root("deleted-both");
        let bin = root.join("bin");
        let folder = php_folder(&bin, "php-8.4.15-nts-Win32-vs17-x64");
        let detector = fake(PHP_8415);
        let first = scan(&bin, &detector, 100, false);
        let id = first.builds[0].id().unwrap().to_owned();

        std::fs::remove_file(folder.join(crate::builds::manifest::MANIFEST_FILE)).unwrap();
        std::fs::remove_file(crate::builds::registry::registry_path(&bin)).unwrap();
        let second = scan(&bin, &detector, 200, false);
        let new = second.builds[0].id().unwrap();
        assert_ne!(new, id);
        assert_eq!(read_manifest(&folder).unwrap().id, new);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_deleted_manifest_does_not_take_an_id_a_copy_holds() {
        let root = root("deleted-copied");
        let bin = root.join("bin");
        let original = php_folder(&bin, "php-8.4.15-nts-Win32-vs17-x64");
        let detector = fake(PHP_8415);
        let first = scan(&bin, &detector, 100, false);
        let id = first.builds[0].id().unwrap().to_owned();

        // The user copies the folder, then deletes the original's manifest.
        let copy = php_folder(&bin, "php84-copy");
        write_manifest(&copy, &read_manifest(&original).unwrap()).unwrap();
        std::fs::remove_file(original.join(crate::builds::manifest::MANIFEST_FILE)).unwrap();

        scan(&bin, &detector, 200, false);
        assert_eq!(read_manifest(&copy).unwrap().id, id);
        assert_ne!(read_manifest(&original).unwrap().id, id);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_different_folder_name_is_noted() {
        let root = root("says");
        let bin = root.join("bin");
        php_folder(&bin, "php-8.4.14-nts-Win32-vs17-x64");
        let report = scan(&bin, &fake(PHP_8415), 100, false);
        assert_eq!(report.builds[0].folder_name_says.as_deref(), Some("8.4.14"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
