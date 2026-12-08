//! Windows' own folders and the DLL search limits (security review M2 and L5): every system
//! program PenDevo starts (`cmd.exe`, `reg.exe`, `sc.exe`, `explorer.exe`, ...) is named by its
//! full path in Windows' folders, never by a bare name that a folder on PATH or the current
//! folder could answer.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemDirectoryW, GetSystemWindowsDirectoryW,
};

/// Reads a folder through one of the `Get...DirectoryW` calls.
///
/// * `read` - the call: it fills the buffer and returns the length, or the size needed.
///
/// Returns the folder, or `None` when Windows did not say.
fn read_folder(read: unsafe extern "system" fn(*mut u16, u32) -> u32) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 260];
    loop {
        let capacity = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: the buffer holds `capacity` writable UTF-16 units.
        let length = unsafe { read(buffer.as_mut_ptr(), capacity) };
        let length = usize::try_from(length).unwrap_or(0);
        if length == 0 {
            return None;
        }
        if length < buffer.len() {
            buffer.truncate(length);
            return Some(PathBuf::from(OsString::from_wide(&buffer)));
        }
        // The value says how many units (with the NUL) the folder needs.
        buffer = vec![0u16; length + 1];
    }
}

/// Returns Windows' `System32` folder, as `GetSystemDirectoryW` gives it.
pub fn system_folder() -> PathBuf {
    read_folder(GetSystemDirectoryW).unwrap_or_else(|| {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from("C:\\Windows"));
        PathBuf::from(root).join("System32")
    })
}

/// Returns the full path of a program in Windows' `System32` folder.
///
/// * `name` - the file name, such as `cmd.exe`.
pub fn system_program(name: &str) -> PathBuf {
    system_folder().join(name)
}

/// Returns the full path of a program in the Windows folder itself, such as `explorer.exe`.
///
/// * `name` - the file name.
pub fn windows_program(name: &str) -> PathBuf {
    let folder = read_folder(GetSystemWindowsDirectoryW).unwrap_or_else(|| {
        PathBuf::from(
            std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from("C:\\Windows")),
        )
    });
    folder.join(name)
}

/// Limits where this process loads DLLs from to Windows' `System32` folder, so a DLL planted
/// next to the exe or in the current folder is never loaded (security review L5). Call it
/// first thing in `main`, before any thread or window starts.
///
/// Returns the OS error when Windows refused.
pub fn limit_dll_search() -> io::Result<()> {
    // SAFETY: plain call with a valid flag; it changes only this process's search order.
    let ok = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_programs_are_in_windows_folders() {
        let cmd = system_program("cmd.exe");
        assert!(cmd.is_absolute(), "{}", cmd.display());
        assert!(cmd.is_file(), "{}", cmd.display());
        assert!(
            cmd.parent()
                .is_some_and(|folder| folder.ends_with("System32") || folder.ends_with("system32")),
            "{}",
            cmd.display()
        );
        assert!(system_program("reg.exe").is_file());
        assert!(system_program("sc.exe").is_file());
        assert!(windows_program("explorer.exe").is_file());
    }
}
