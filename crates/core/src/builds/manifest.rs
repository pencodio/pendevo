//! The `pendevo.json` file in each build folder (design updates D.3). It is the source of
//! truth for what a folder holds; the folder name is only used to guess when it is missing.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::catalog::ComponentKind;

/// Name of the manifest inside a build folder.
pub const MANIFEST_FILE: &str = "pendevo.json";

/// The processor a build is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    #[default]
    X64,
    X86,
}

impl Arch {
    /// Returns the name shown to the user: "x64" or "x86".
    pub fn label(self) -> &'static str {
        match self {
            Arch::X64 => "x64",
            Arch::X86 => "x86",
        }
    }
}

/// How a build came into `bin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Downloaded by Install component.
    Install,
    /// Copied into `bin` by the user and recognised by a scan.
    Hand,
}

/// Where the version in the manifest came from (design updates F).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionSource {
    /// The program printed it (`php -n -v` and the like).
    Run,
    /// Read from the version resource of the exe or DLL.
    Pe,
    /// Guessed from the folder or file name.
    Name,
}

/// What `pendevo.json` records about one build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Random, written once when the build is first recognised. Projects pin this id.
    pub id: String,
    pub component: ComponentKind,
    pub version: String,
    /// "nts" or "ts" (PHP only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    pub arch: Arch,
    /// The compiler, such as "vs17", "vc15" or "VC11" (PHP only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolset: Option<String>,
    pub source: Source,
    pub version_source: VersionSource,
    /// "sha256:<hex>" or "sha1:<hex>" of the download, when it was installed by PenDevo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum: Option<String>,
    /// When the build was recognised, Unix seconds.
    pub added_at: u64,
}

impl Manifest {
    /// Returns the build shown in the Build column: "NTS x64" for PHP, "x64" for the rest.
    pub fn build_label(&self) -> String {
        build_label(self.build.as_deref(), Some(self.arch))
    }
}

/// Returns the text of the Build column.
///
/// * `build` - "nts" or "ts", if known.
/// * `arch` - the processor, if known.
///
/// Returns for example "NTS x64", "x64" or an empty string.
pub fn build_label(build: Option<&str>, arch: Option<Arch>) -> String {
    let mut parts = Vec::new();
    if let Some(build) = build {
        parts.push(build.to_ascii_uppercase());
    }
    if let Some(arch) = arch {
        parts.push(arch.label().to_owned());
    }
    parts.join(" ")
}

/// Reads the manifest of a build folder.
///
/// * `folder` - the build folder.
///
/// Returns the manifest, or `None` when there is none or it cannot be read.
pub fn read_manifest(folder: &Path) -> Option<Manifest> {
    let text = std::fs::read_to_string(folder.join(MANIFEST_FILE)).ok()?;
    let manifest: Manifest = serde_json::from_str(&text).ok()?;
    if manifest.id.is_empty() || manifest.version.is_empty() {
        return None;
    }
    Some(manifest)
}

/// Writes the manifest of a build folder through a temporary file, so a crash never leaves
/// half a manifest behind.
///
/// * `folder` - the build folder.
/// * `manifest` - what to write.
///
/// Returns the error of the write, if any.
pub fn write_manifest(folder: &Path, manifest: &Manifest) -> io::Result<()> {
    let text = serde_json::to_string_pretty(manifest).map_err(io::Error::other)?;
    let path = folder.join(MANIFEST_FILE);
    let temporary = folder.join(format!("{MANIFEST_FILE}.tmp"));
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, &path)
}

/// Makes a new random build id, such as "php-3f9a1c2e".
///
/// * `kind` - the component; its folder name starts the id so project files stay readable.
///
/// Returns the id.
pub fn new_id(kind: ComponentKind) -> String {
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_err() {
        // Never seen on Windows; the time still gives a usable id.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.subsec_nanos())
            .unwrap_or(0);
        bytes = nanos.to_le_bytes();
    }
    let mut hex = String::new();
    for byte in bytes {
        hex.push_str(&format!("{byte:02x}"));
    }
    format!("{}-{hex}", kind.folder_name())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest {
            id: "php-0a1b2c3d".to_owned(),
            component: ComponentKind::Php,
            version: "8.4.15".to_owned(),
            build: Some("nts".to_owned()),
            arch: Arch::X64,
            toolset: Some("vs17".to_owned()),
            source: Source::Hand,
            version_source: VersionSource::Run,
            checksum: None,
            added_at: 1_800_000_000,
        }
    }

    #[test]
    fn a_manifest_round_trips() {
        let folder = std::env::temp_dir().join(format!("pendevo-manifest-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        write_manifest(&folder, &manifest()).unwrap();
        assert_eq!(read_manifest(&folder), Some(manifest()));
        let text = std::fs::read_to_string(folder.join(MANIFEST_FILE)).unwrap();
        assert!(text.contains("\"source\": \"hand\""), "{text}");
        assert!(text.contains("\"version_source\": \"run\""), "{text}");
        std::fs::write(folder.join(MANIFEST_FILE), "{ broken").unwrap();
        assert_eq!(read_manifest(&folder), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn ids_start_with_the_component_and_differ() {
        let first = new_id(ComponentKind::Php);
        let second = new_id(ComponentKind::Php);
        assert!(first.starts_with("php-") && first.len() == 12, "{first}");
        assert_ne!(first, second);
    }

    #[test]
    fn the_build_column_reads_well() {
        assert_eq!(manifest().build_label(), "NTS x64");
        assert_eq!(build_label(None, Some(Arch::X86)), "x86");
        assert_eq!(build_label(None, None), "");
    }
}
