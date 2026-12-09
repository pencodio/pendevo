//! Reading an exe or DLL without running it (design updates F, way b): the processor from
//! the PE header's Machine field, the version from its version resource, and the DLLs it
//! imports (to name a missing Visual C++ runtime).

use std::path::Path;

use pelite::PeFile;

use crate::builds::manifest::Arch;

/// `IMAGE_FILE_MACHINE_AMD64`.
const MACHINE_X64: u16 = 0x8664;
/// `IMAGE_FILE_MACHINE_I386`.
const MACHINE_X86: u16 = 0x014c;

/// What the PE file says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PeFacts {
    /// `None` for a processor PenDevo does not run (ARM64).
    pub arch: Option<Arch>,
    /// "8.4.15" from FileVersion (or ProductVersion when FileVersion is empty).
    pub version: Option<String>,
    /// Imported DLL names in lower case, such as "vcruntime140.dll".
    pub imports: Vec<String>,
}

/// Maps the PE Machine field to a processor.
///
/// * `machine` - the field.
///
/// Returns x64 for 0x8664, x86 for 0x14c, and `None` for anything else.
pub fn arch_of_machine(machine: u16) -> Option<Arch> {
    match machine {
        MACHINE_X64 => Some(Arch::X64),
        MACHINE_X86 => Some(Arch::X86),
        _ => None,
    }
}

/// Writes the first three parts of a version resource: "8.4.15".
///
/// * `major`, `minor`, `patch` - the parts.
///
/// Returns `None` when every part is zero (an empty resource).
fn version_text(major: u16, minor: u16, patch: u16) -> Option<String> {
    if major == 0 && minor == 0 && patch == 0 {
        return None;
    }
    Some(format!("{major}.{minor}.{patch}"))
}

/// Reads an exe or DLL.
///
/// * `path` - the file.
///
/// Returns what it says, or `None` when it cannot be read or is not a PE file.
pub fn read_pe(path: &Path) -> Option<PeFacts> {
    let bytes = std::fs::read(path).ok()?;
    let file = PeFile::from_bytes(&bytes).ok()?;
    let arch = arch_of_machine(file.file_header().Machine);
    let mut version = None;
    if let Ok(resources) = file.resources()
        && let Ok(info) = resources.version_info()
        && let Some(fixed) = info.fixed()
    {
        let file_version = &fixed.dwFileVersion;
        let product_version = &fixed.dwProductVersion;
        version = version_text(file_version.Major, file_version.Minor, file_version.Patch).or_else(
            || {
                version_text(
                    product_version.Major,
                    product_version.Minor,
                    product_version.Patch,
                )
            },
        );
    }
    let mut imports = Vec::new();
    if let Ok(table) = file.imports() {
        for descriptor in table {
            if let Ok(name) = descriptor.dll_name()
                && let Ok(name) = name.to_str()
            {
                imports.push(name.to_ascii_lowercase());
            }
        }
    }
    Some(PeFacts {
        arch,
        version,
        imports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machine_field_gives_the_processor() {
        assert_eq!(arch_of_machine(0x8664), Some(Arch::X64));
        assert_eq!(arch_of_machine(0x14c), Some(Arch::X86));
        assert_eq!(arch_of_machine(0xaa64), None);
    }

    #[test]
    fn empty_versions_are_ignored() {
        assert_eq!(version_text(8, 4, 15).as_deref(), Some("8.4.15"));
        assert_eq!(version_text(0, 0, 0), None);
    }

    #[test]
    fn a_64_bit_windows_exe_is_read() {
        let system_root = std::env::var("SystemRoot").unwrap();
        let notepad = Path::new(&system_root).join("System32").join("notepad.exe");
        let facts = read_pe(&notepad).unwrap();
        assert_eq!(facts.arch, Some(Arch::X64));
        assert!(facts.version.is_some(), "{facts:?}");
        assert!(!facts.imports.is_empty(), "{facts:?}");
    }

    #[test]
    fn a_32_bit_windows_exe_is_read() {
        let system_root = std::env::var("SystemRoot").unwrap();
        let notepad = Path::new(&system_root).join("SysWOW64").join("notepad.exe");
        if !notepad.is_file() {
            return;
        }
        assert_eq!(read_pe(&notepad).unwrap().arch, Some(Arch::X86));
    }

    #[test]
    fn this_test_exe_lists_its_imports() {
        let facts = read_pe(&std::env::current_exe().unwrap()).unwrap();
        assert!(
            facts.imports.iter().any(|name| name == "kernel32.dll"),
            "{facts:?}"
        );
    }

    #[test]
    fn a_file_that_is_not_pe_gives_nothing() {
        let file = std::env::temp_dir().join(format!("pendevo-not-pe-{}.exe", std::process::id()));
        std::fs::write(&file, "MZ but not really").unwrap();
        assert_eq!(read_pe(&file), None);
        std::fs::remove_file(&file).unwrap();
    }
}
