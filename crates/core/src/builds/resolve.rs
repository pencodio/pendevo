//! Turning what a project or instance pins into a build folder.
//!
//! A pin is a build id ("php-3f9a1c2e"). Projects made by older PenDevo versions, and
//! projects whose component is still being installed, pin a version ("8.4.15") instead; such
//! a pin resolves to an installed build of that version, and the engine then rewrites it to
//! the build's id (design updates D: "pin by id").

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::builds::component_folder;
use crate::builds::main_file;
use crate::builds::manifest::{Manifest, Source, read_manifest};
use crate::builds::names::guess_from_folder_name;
use crate::builds::registry::{Registry, find_build};
use crate::catalog::{ComponentKind, compare_versions};

/// A recognised build: its folder and manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    pub folder: PathBuf,
    pub manifest: Manifest,
}

impl Build {
    /// Returns whether the program PenDevo runs is still in the folder.
    pub fn main_file_exists(&self) -> bool {
        self.folder
            .join(main_file(self.manifest.component))
            .is_file()
    }
}

/// Lists the recognised builds of one component (folders with a manifest), sorted by folder
/// name.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
pub fn list_builds(bin: &Path, kind: ComponentKind) -> Vec<Build> {
    let mut builds = Vec::new();
    let Ok(entries) = std::fs::read_dir(component_folder(bin, kind)) else {
        return builds;
    };
    let mut folders: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        folders.push(entry.path());
    }
    folders.sort();
    for folder in folders {
        if let Some(manifest) = read_manifest(&folder)
            && manifest.component == kind
        {
            builds.push(Build { folder, manifest });
        }
    }
    builds
}

/// Returns whether a pin is a build id of a component rather than a version.
///
/// * `kind` - the component.
/// * `pin` - the pin.
pub fn is_build_id(kind: ComponentKind, pin: &str) -> bool {
    pin.starts_with(&format!("{}-", kind.folder_name()))
}

/// Finds the build a pin names.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - a build id, or a version from an older project.
///
/// Returns the build, or `None` when it is missing. A version pin picks a build of that
/// version installed by PenDevo first, then any build of it.
pub fn resolve(bin: &Path, kind: ComponentKind, pin: &str) -> Option<Build> {
    if pin.is_empty() {
        return None;
    }
    if is_build_id(kind, pin) {
        let (folder, manifest) = find_build(bin, pin)?;
        if manifest.component != kind {
            return None;
        }
        return Some(Build { folder, manifest });
    }
    let mut same_version: Vec<Build> = Vec::new();
    for build in list_builds(bin, kind) {
        if build.manifest.version == pin {
            same_version.push(build);
        }
    }
    let installed = same_version
        .iter()
        .position(|build| build.manifest.source == Source::Install);
    match installed {
        Some(index) => Some(same_version.swap_remove(index)),
        None => same_version.into_iter().next(),
    }
}

/// Returns the build id for a pin: the id itself, or the id of the build a version pin
/// resolves to.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - the pin.
///
/// Returns `None` when nothing is installed for it.
pub fn id_for_pin(bin: &Path, kind: ComponentKind, pin: &str) -> Option<String> {
    resolve(bin, kind, pin).map(|build| build.manifest.id)
}

/// Returns the version to show for a pin: the build's version, or the pin itself when the
/// build is missing.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - the pin.
pub fn version_of_pin(bin: &Path, kind: ComponentKind, pin: &str) -> String {
    match resolve(bin, kind, pin) {
        Some(build) => build.manifest.version,
        None => pin.to_owned(),
    }
}

/// What PenDevo remembers of a pinned build, saved next to the pin in projects, instances and
/// the Web proxy settings, so a build whose folder is gone can still be named ("PHP 8.4.15
/// missing"), installed again or found again by its folder name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PinnedBuild {
    /// The build's version ("8.4.15"); empty when it was never known.
    #[serde(default)]
    pub version: String,
    /// The build's folder name under `bin\<component>`.
    #[serde(default)]
    pub folder: String,
}

/// Returns the version and folder name of the build a pin names: read from its manifest when
/// the build is there, else from the folder name `builds.json` last recorded for the id.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - a build id; a version pin gives `None`.
///
/// Returns what is known, or `None` when nothing is.
pub fn describe_pin(bin: &Path, kind: ComponentKind, pin: &str) -> Option<PinnedBuild> {
    if !is_build_id(kind, pin) {
        return None;
    }
    if let Some(build) = resolve(bin, kind, pin) {
        let folder = build
            .folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Some(PinnedBuild {
            version: build.manifest.version,
            folder,
        });
    }
    let registry = Registry::load(bin);
    let known = registry.folder_of(pin)?;
    if known.kind != kind {
        return None;
    }
    let version = guess_from_folder_name(kind, &known.folder)
        .map(|guess| guess.version)
        .unwrap_or_default();
    Some(PinnedBuild {
        version,
        folder: known.folder.clone(),
    })
}

/// Finds a build again by the folder name and version remembered for a pin whose id no
/// folder holds any more (its manifest and `builds.json` were both deleted).
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pinned` - what was remembered of the build.
///
/// Returns the id of the build in that folder when its version is the same.
pub fn find_by_folder(bin: &Path, kind: ComponentKind, pinned: &PinnedBuild) -> Option<String> {
    if pinned.folder.is_empty() || pinned.version.is_empty() {
        return None;
    }
    let folder = component_folder(bin, kind).join(&pinned.folder);
    let manifest = read_manifest(&folder)?;
    if manifest.component == kind && manifest.version == pinned.version {
        Some(manifest.id)
    } else {
        None
    }
}

/// Returns the newest usable build of a component: the highest version whose main file is
/// there, preferring builds PenDevo installed when two share a version.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
pub fn newest_build(bin: &Path, kind: ComponentKind) -> Option<Build> {
    let mut best: Option<Build> = None;
    for build in list_builds(bin, kind) {
        if !build.main_file_exists() {
            continue;
        }
        let better = match &best {
            None => true,
            Some(current) => {
                let order = compare_versions(&build.manifest.version, &current.manifest.version);
                order.is_gt()
                    || (order.is_eq()
                        && build.manifest.source == Source::Install
                        && current.manifest.source != Source::Install)
            }
        };
        if better {
            best = Some(build);
        }
    }
    best
}

/// Lists the versions installed for a component, each once, in no particular order.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
pub fn installed_versions(bin: &Path, kind: ComponentKind) -> Vec<String> {
    let mut versions: Vec<String> = Vec::new();
    for build in list_builds(bin, kind) {
        if !versions.contains(&build.manifest.version) {
            versions.push(build.manifest.version);
        }
    }
    versions
}

/// Makes a build folder with a manifest and an empty main file, for tests.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `folder_name` - the folder name.
/// * `version` - the version in the manifest.
///
/// Returns the build.
#[cfg(test)]
pub fn fake_build(bin: &Path, kind: ComponentKind, folder_name: &str, version: &str) -> Build {
    use crate::builds::manifest::{Arch, VersionSource, new_id, write_manifest};
    let folder = component_folder(bin, kind).join(folder_name);
    let main = folder.join(main_file(kind));
    if let Some(parent) = main.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&main, "fake").unwrap();
    let manifest = Manifest {
        id: new_id(kind),
        component: kind,
        version: version.to_owned(),
        build: None,
        arch: Arch::X64,
        toolset: None,
        source: Source::Install,
        version_source: VersionSource::Run,
        checksum: None,
        added_at: 0,
    };
    write_manifest(&folder, &manifest).unwrap();
    Build { folder, manifest }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds::manifest::{Arch, VersionSource, write_manifest};

    fn add(bin: &Path, folder: &str, id: &str, version: &str, source: Source) -> PathBuf {
        let path = bin.join("php").join(folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("php-cgi.exe"), "fake").unwrap();
        let manifest = Manifest {
            id: id.to_owned(),
            component: ComponentKind::Php,
            version: version.to_owned(),
            build: Some("nts".to_owned()),
            arch: Arch::X64,
            toolset: None,
            source,
            version_source: VersionSource::Run,
            checksum: None,
            added_at: 0,
        };
        write_manifest(&path, &manifest).unwrap();
        path
    }

    #[test]
    fn pins_resolve_by_id_and_old_version_pins_prefer_installed_builds() {
        let root = std::env::temp_dir().join(format!("pendevo-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("bin");
        let custom = add(
            &bin,
            "php84-custom-pecl",
            "php-aaaaaaaa",
            "8.4.15",
            Source::Hand,
        );
        let official = add(
            &bin,
            "php-8.4.15-nts-Win32-vs17-x64",
            "php-bbbbbbbb",
            "8.4.15",
            Source::Install,
        );
        add(
            &bin,
            "php-8.5.13",
            "php-cccccccc",
            "8.5.13",
            Source::Install,
        );

        assert_eq!(
            resolve(&bin, ComponentKind::Php, "php-aaaaaaaa")
                .unwrap()
                .folder,
            custom
        );
        assert_eq!(
            resolve(&bin, ComponentKind::Php, "8.4.15").unwrap().folder,
            official
        );
        assert_eq!(
            id_for_pin(&bin, ComponentKind::Php, "8.4.15").as_deref(),
            Some("php-bbbbbbbb")
        );
        assert_eq!(resolve(&bin, ComponentKind::Php, "php-dddddddd"), None);
        assert_eq!(resolve(&bin, ComponentKind::Nginx, "php-aaaaaaaa"), None);
        assert_eq!(
            version_of_pin(&bin, ComponentKind::Php, "php-cccccccc"),
            "8.5.13"
        );
        assert_eq!(
            newest_build(&bin, ComponentKind::Php).unwrap().manifest.id,
            "php-cccccccc"
        );
        let mut versions = installed_versions(&bin, ComponentKind::Php);
        versions.sort();
        assert_eq!(versions, vec!["8.4.15", "8.5.13"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_pin_is_described_and_found_again_by_its_folder() {
        let root = std::env::temp_dir().join(format!("pendevo-describe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("bin");
        add(
            &bin,
            "php-8.4.15-nts-Win32-vs17-x64",
            "php-aaaaaaaa",
            "8.4.15",
            Source::Install,
        );
        let described = describe_pin(&bin, ComponentKind::Php, "php-aaaaaaaa").unwrap();
        assert_eq!(described.version, "8.4.15");
        assert_eq!(described.folder, "php-8.4.15-nts-Win32-vs17-x64");
        assert_eq!(describe_pin(&bin, ComponentKind::Php, "8.4.15"), None);

        // The folder lost its manifest and was given a new id: found again by folder name.
        add(
            &bin,
            "php-8.4.15-nts-Win32-vs17-x64",
            "php-bbbbbbbb",
            "8.4.15",
            Source::Hand,
        );
        assert_eq!(
            find_by_folder(&bin, ComponentKind::Php, &described).as_deref(),
            Some("php-bbbbbbbb")
        );
        let other_version = PinnedBuild {
            version: "8.4.14".to_owned(),
            folder: described.folder,
        };
        assert_eq!(
            find_by_folder(&bin, ComponentKind::Php, &other_version),
            None
        );

        // A deleted folder is still named from the folder name builds.json recorded.
        crate::builds::registry::Registry::record(
            &bin,
            crate::builds::registry::KnownBuild {
                id: "php-cccccccc".to_owned(),
                kind: ComponentKind::Php,
                folder: "php-8.3.28-nts-Win32-vs16-x64".to_owned(),
            },
        )
        .unwrap();
        let gone = describe_pin(&bin, ComponentKind::Php, "php-cccccccc").unwrap();
        assert_eq!(gone.version, "8.3.28");
        assert_eq!(gone.folder, "php-8.3.28-nts-Win32-vs16-x64");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
