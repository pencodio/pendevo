//! `<data>\builds.json`: which folder holds which build id, and what the last scan found in
//! folders without a manifest (so they are not run again at every start).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::builds::component_folder;
use crate::builds::detect::Detection;
use crate::builds::manifest::{Manifest, read_manifest};
use crate::catalog::ComponentKind;

/// Lets one writer at a time at the registry: an install thread records its build while a scan
/// on the engine thread may write the whole file, and both go through the same `.tmp` file.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Takes [`WRITE_LOCK`]; a thread that panicked while holding it leaves it usable.
fn lock_writes() -> MutexGuard<'static, ()> {
    WRITE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Name of the registry in `<data>`.
pub const REGISTRY_FILE: &str = "builds.json";

/// A recognised build: its id and the folder name it was last seen under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownBuild {
    pub id: String,
    pub kind: ComponentKind,
    pub folder: String,
}

/// What tells a scan that a folder changed: its modification time and the size of its main
/// file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub modified: u64,
    pub main_size: Option<u64>,
}

/// The last detection of a folder that has no manifest (it could not run, or was not
/// recognised).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedFolder {
    pub kind: ComponentKind,
    pub folder: String,
    pub fingerprint: Fingerprint,
    pub detection: Detection,
}

/// The whole registry file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub builds: Vec<KnownBuild>,
    #[serde(default)]
    pub unrecognised: Vec<CachedFolder>,
}

/// Returns the registry's path: `<data>\builds.json`, next to `<data>\bin`.
///
/// * `bin` - `<data>\bin`.
pub fn registry_path(bin: &Path) -> PathBuf {
    match bin.parent() {
        Some(data) => data.join(REGISTRY_FILE),
        None => bin.join(REGISTRY_FILE),
    }
}

impl Registry {
    /// Reads the registry. A missing or broken file gives an empty registry: the next scan
    /// rebuilds it from the manifests.
    ///
    /// * `bin` - `<data>\bin`.
    pub fn load(bin: &Path) -> Registry {
        match std::fs::read_to_string(registry_path(bin)) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Registry::default(),
        }
    }

    /// Writes the registry through a temporary file.
    ///
    /// * `bin` - `<data>\bin`.
    ///
    /// Returns the error of the write, if any.
    pub fn save(&self, bin: &Path) -> io::Result<()> {
        let _writer = lock_writes();
        self.write(bin)
    }

    /// Writes the registry through a temporary file; the caller holds [`WRITE_LOCK`].
    ///
    /// * `bin` - `<data>\bin`.
    fn write(&self, bin: &Path) -> io::Result<()> {
        let path = registry_path(bin);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, &path)
    }

    /// Records a new build (after an install) and writes the registry.
    ///
    /// * `bin` - `<data>\bin`.
    /// * `known` - the build id, component and folder name.
    ///
    /// Returns the error of the write, if any.
    pub fn record(bin: &Path, known: KnownBuild) -> io::Result<()> {
        let _writer = lock_writes();
        let mut registry = Registry::load(bin);
        registry.builds.retain(|existing| existing.id != known.id);
        registry.builds.push(known);
        registry.write(bin)
    }

    /// Returns the folder name a build id was last seen under.
    ///
    /// * `id` - the build id.
    pub fn folder_of(&self, id: &str) -> Option<&KnownBuild> {
        self.builds.iter().find(|known| known.id == id)
    }
}

/// Finds a build by id: first in the folder the registry names, then in every component
/// folder (the user may have renamed it since the last scan).
///
/// * `bin` - `<data>\bin`.
/// * `id` - the build id a project or instance pins.
///
/// Returns the build folder and its manifest, or `None` when no folder holds that id.
pub fn find_build(bin: &Path, id: &str) -> Option<(PathBuf, Manifest)> {
    let registry = Registry::load(bin);
    if let Some(known) = registry.folder_of(id) {
        let folder = component_folder(bin, known.kind).join(&known.folder);
        if let Some(manifest) = read_manifest(&folder)
            && manifest.id == id
        {
            return Some((folder, manifest));
        }
    }
    for kind in ComponentKind::ALL {
        let Ok(entries) = std::fs::read_dir(component_folder(bin, kind)) else {
            continue;
        };
        for entry in entries.flatten() {
            let folder = entry.path();
            if let Some(manifest) = read_manifest(&folder)
                && manifest.id == id
            {
                return Some((folder, manifest));
            }
        }
    }
    None
}

/// Finds the folder of a build by id; see [`find_build`].
///
/// * `bin` - `<data>\bin`.
/// * `id` - the build id.
pub fn find_build_folder(bin: &Path, id: &str) -> Option<PathBuf> {
    find_build(bin, id).map(|(folder, _)| folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds::manifest::{Arch, Source, VersionSource, write_manifest};

    fn manifest(id: &str) -> Manifest {
        Manifest {
            id: id.to_owned(),
            component: ComponentKind::Php,
            version: "8.4.15".to_owned(),
            build: Some("nts".to_owned()),
            arch: Arch::X64,
            toolset: Some("vs17".to_owned()),
            source: Source::Install,
            version_source: VersionSource::Run,
            checksum: None,
            added_at: 0,
        }
    }

    /// Installs recording builds while scans write the whole file never trip over each other's
    /// temporary file, and no record is lost between installs.
    #[test]
    fn installs_and_scans_write_the_registry_one_at_a_time() {
        let root =
            std::env::temp_dir().join(format!("pendevo-registry-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let mut threads = Vec::new();
        for thread in 0..6 {
            let bin = bin.clone();
            threads.push(std::thread::spawn(move || {
                for number in 0..20 {
                    let known = KnownBuild {
                        id: format!("php-{thread}-{number}"),
                        kind: ComponentKind::Php,
                        folder: format!("php-{thread}-{number}"),
                    };
                    Registry::record(&bin, known).unwrap();
                }
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(Registry::load(&bin).builds.len(), 120);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_build_is_found_by_id_even_after_a_rename() {
        let root = std::env::temp_dir().join(format!("pendevo-registry-{}", std::process::id()));
        let bin = root.join("bin");
        let first = bin.join("php").join("php-8.4.15-nts-Win32-vs17-x64");
        std::fs::create_dir_all(&first).unwrap();
        write_manifest(&first, &manifest("php-11111111")).unwrap();
        let registry = Registry {
            builds: vec![KnownBuild {
                id: "php-11111111".to_owned(),
                kind: ComponentKind::Php,
                folder: "php-8.4.15-nts-Win32-vs17-x64".to_owned(),
            }],
            unrecognised: Vec::new(),
        };
        registry.save(&bin).unwrap();
        assert_eq!(Registry::load(&bin), registry);
        assert_eq!(find_build_folder(&bin, "php-11111111"), Some(first.clone()));

        let renamed = bin.join("php").join("php84-mine");
        std::fs::rename(&first, &renamed).unwrap();
        assert_eq!(find_build_folder(&bin, "php-11111111"), Some(renamed));
        assert_eq!(find_build_folder(&bin, "php-22222222"), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
