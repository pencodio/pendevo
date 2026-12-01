//! The Microsoft Visual C++ runtimes that builds need (design updates E and G.7). PenDevo
//! never installs a runtime; it names the missing one and links to Microsoft's page.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::builds::manifest::Arch;

/// Microsoft's page with every supported Visual C++ Redistributable.
pub const DOWNLOAD_PAGE: &str =
    "https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist";

/// One Visual C++ runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VcRuntime {
    Vc2008,
    Vc2010,
    Vc2012,
    Vc2013,
    /// 2015, 2017, 2019 and 2022 share one runtime.
    Vc2015To2022,
}

impl VcRuntime {
    /// Every runtime, oldest first.
    pub const ALL: [VcRuntime; 5] = [
        VcRuntime::Vc2008,
        VcRuntime::Vc2010,
        VcRuntime::Vc2012,
        VcRuntime::Vc2013,
        VcRuntime::Vc2015To2022,
    ];

    /// Returns the name of the Microsoft download: "Visual C++ 2012 Redistributable".
    pub fn redistributable(self) -> &'static str {
        match self {
            VcRuntime::Vc2008 => "Visual C++ 2008 Redistributable",
            VcRuntime::Vc2010 => "Visual C++ 2010 Redistributable",
            VcRuntime::Vc2012 => "Visual C++ 2012 Redistributable",
            VcRuntime::Vc2013 => "Visual C++ 2013 Redistributable",
            VcRuntime::Vc2015To2022 => "Visual C++ 2015–2022 Redistributable",
        }
    }

    /// Returns the name shown to the user: "VC++ 2012" or "VC++ 2015–2022".
    pub fn label(self) -> &'static str {
        match self {
            VcRuntime::Vc2008 => "VC++ 2008",
            VcRuntime::Vc2010 => "VC++ 2010",
            VcRuntime::Vc2012 => "VC++ 2012",
            VcRuntime::Vc2013 => "VC++ 2013",
            VcRuntime::Vc2015To2022 => "VC++ 2015–2022",
        }
    }

    /// Returns the DLL that shows the runtime is installed.
    pub fn dll(self) -> &'static str {
        match self {
            VcRuntime::Vc2008 => "msvcr90.dll",
            VcRuntime::Vc2010 => "msvcr100.dll",
            VcRuntime::Vc2012 => "msvcr110.dll",
            VcRuntime::Vc2013 => "msvcr120.dll",
            VcRuntime::Vc2015To2022 => "vcruntime140.dll",
        }
    }
}

/// Maps a DLL a build imports to the runtime that ships it.
///
/// * `dll` - the DLL name, any case.
///
/// Returns the runtime, or `None` for a DLL that is not part of one.
pub fn runtime_of_dll(dll: &str) -> Option<VcRuntime> {
    let lower = dll.to_ascii_lowercase();
    match lower.as_str() {
        "msvcr90.dll" | "msvcp90.dll" => Some(VcRuntime::Vc2008),
        "msvcr100.dll" | "msvcp100.dll" => Some(VcRuntime::Vc2010),
        "msvcr110.dll" | "msvcp110.dll" => Some(VcRuntime::Vc2012),
        "msvcr120.dll" | "msvcp120.dll" => Some(VcRuntime::Vc2013),
        "vcruntime140.dll" | "vcruntime140_1.dll" | "msvcp140.dll" | "msvcp140_1.dll"
        | "msvcp140_2.dll" | "concrt140.dll" => Some(VcRuntime::Vc2015To2022),
        _ => None,
    }
}

/// Maps the toolset in a PHP download name to the runtime it needs.
///
/// * `toolset` - "vs17", "vs16", "vc15", "vc14", "VC11", "VC9" (any case).
pub fn runtime_of_toolset(toolset: &str) -> Option<VcRuntime> {
    match toolset.to_ascii_lowercase().as_str() {
        "vc9" => Some(VcRuntime::Vc2008),
        "vc10" => Some(VcRuntime::Vc2010),
        "vc11" => Some(VcRuntime::Vc2012),
        "vc12" => Some(VcRuntime::Vc2013),
        "vc14" | "vc15" | "vs16" | "vs17" => Some(VcRuntime::Vc2015To2022),
        _ => None,
    }
}

/// Returns the Windows folder that holds system DLLs of one processor: `System32` for x64
/// and `SysWOW64` for x86 (PenDevo is a 64-bit program, so no folder redirection applies).
///
/// * `arch` - the processor.
pub fn system_folder(arch: Arch) -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    let name = match arch {
        Arch::X64 => "System32",
        Arch::X86 => "SysWOW64",
    };
    Some(Path::new(&root).join(name))
}

/// Returns whether a runtime is installed for a processor.
///
/// * `runtime` - the runtime.
/// * `arch` - the processor.
pub fn is_installed(runtime: VcRuntime, arch: Arch) -> bool {
    dll_in_windows(runtime.dll(), arch)
}

/// Finds a runtime DLL that a build imports but that is neither in the build's folder nor
/// installed in Windows.
///
/// * `folder` - the folder of the exe (Windows looks there first).
/// * `imports` - DLLs imported by the exe and by the DLLs next to it.
/// * `arch` - the build's processor.
/// * `installed` - tells whether a DLL is installed in Windows; [`dll_in_windows`] in the
///   app, a fake in tests.
///
/// Returns the missing DLL and its runtime, if any.
pub fn missing_runtime(
    folder: &Path,
    imports: &[String],
    arch: Arch,
    installed: &dyn Fn(&str, Arch) -> bool,
) -> Option<(String, VcRuntime)> {
    for dll in imports {
        let Some(runtime) = runtime_of_dll(dll) else {
            continue;
        };
        if folder.join(dll).is_file() || installed(dll, arch) {
            continue;
        }
        return Some((dll.clone(), runtime));
    }
    None
}

/// Returns whether a DLL is in the Windows folder of a processor.
///
/// * `dll` - the DLL name.
/// * `arch` - the processor.
pub fn dll_in_windows(dll: &str, arch: Arch) -> bool {
    match system_folder(arch) {
        Some(folder) => folder.join(dll).is_file(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dlls_map_to_their_runtime() {
        assert_eq!(runtime_of_dll("MSVCR90.dll"), Some(VcRuntime::Vc2008));
        assert_eq!(runtime_of_dll("msvcr110.dll"), Some(VcRuntime::Vc2012));
        assert_eq!(runtime_of_dll("msvcr120.dll"), Some(VcRuntime::Vc2013));
        assert_eq!(
            runtime_of_dll("VCRUNTIME140.dll"),
            Some(VcRuntime::Vc2015To2022)
        );
        assert_eq!(
            runtime_of_dll("vcruntime140_1.dll"),
            Some(VcRuntime::Vc2015To2022)
        );
        assert_eq!(runtime_of_dll("kernel32.dll"), None);
        assert_eq!(VcRuntime::Vc2012.label(), "VC++ 2012");
    }

    #[test]
    fn toolsets_map_to_their_runtime() {
        assert_eq!(runtime_of_toolset("VC11"), Some(VcRuntime::Vc2012));
        assert_eq!(runtime_of_toolset("vc15"), Some(VcRuntime::Vc2015To2022));
        assert_eq!(runtime_of_toolset("vs17"), Some(VcRuntime::Vc2015To2022));
        assert_eq!(runtime_of_toolset("vc9"), Some(VcRuntime::Vc2008));
        assert_eq!(runtime_of_toolset("gcc"), None);
    }

    #[test]
    fn a_runtime_dll_next_to_the_exe_or_in_windows_is_not_missing() {
        let folder = std::env::temp_dir().join(format!("pendevo-vcrt-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let imports = vec![
            "kernel32.dll".to_owned(),
            "msvcr110.dll".to_owned(),
            "vcruntime140.dll".to_owned(),
        ];
        let only_2015 = |dll: &str, _arch: Arch| dll == "vcruntime140.dll";
        assert_eq!(
            missing_runtime(&folder, &imports, Arch::X86, &only_2015),
            Some(("msvcr110.dll".to_owned(), VcRuntime::Vc2012))
        );
        std::fs::write(folder.join("msvcr110.dll"), "copy").unwrap();
        assert_eq!(
            missing_runtime(&folder, &imports, Arch::X86, &only_2015),
            None
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
