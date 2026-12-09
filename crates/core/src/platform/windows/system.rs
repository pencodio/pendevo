//! Windows' own folders and the DLL search limits (security review M2 and L5): every system
//! program PenDevo starts (`cmd.exe`, `reg.exe`, `sc.exe`, `explorer.exe`, ...) is named by its
//! full path in Windows' folders, never by a bare name that a folder on PATH or the current
//! folder could answer.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemDirectoryW, GetSystemWindowsDirectoryW,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, SetThreadPriority,
    THREAD_MODE_BACKGROUND_BEGIN,
};

use super::{OwnedHandle, size_of_u32};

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

/// Puts the calling thread in background mode: lower CPU, disk and memory priority, so its
/// work never competes with the window or the services. For a thread that only warms caches.
///
/// Returns an error when Windows refused the change; the thread then runs at normal priority.
pub fn run_this_thread_in_background() -> io::Result<()> {
    // SAFETY: GetCurrentThread takes no arguments and returns a pseudo handle that needs no
    // closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the pseudo handle names the calling thread, and THREAD_MODE_BACKGROUND_BEGIN is
    // valid for it.
    let changed = unsafe { SetThreadPriority(thread, THREAD_MODE_BACKGROUND_BEGIN) };
    if changed == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Returns whether this process runs as administrator (an elevated token). PenDevo is never
/// meant to run elevated, so the `pendevo` command does not open it from such a terminal
/// (roadmap 42.11).
///
/// Returns the answer, or the OS error when the token cannot be read.
pub fn this_process_is_elevated() -> io::Result<bool> {
    // SAFETY: plain call; the pseudo handle it returns needs no closing.
    let process = unsafe { GetCurrentProcess() };
    let mut raw_token: HANDLE = std::ptr::null_mut();
    // SAFETY: `process` is the current process's pseudo handle; `raw_token` is a valid place
    // for the new handle.
    let opened = unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw_token) };
    if opened == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = OwnedHandle::from_raw(raw_token)?;
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut written: u32 = 0;
    // SAFETY: `elevation` is a writable TOKEN_ELEVATION of the size given, alive for the call.
    let read = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of_u32::<TOKEN_ELEVATION>(),
            &raw mut written,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(elevation.TokenIsElevated != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test runner is a normal terminal's child; the call answers either way.
    #[test]
    fn the_elevation_of_this_process_can_be_read() {
        assert!(this_process_is_elevated().is_ok());
    }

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

    #[test]
    fn a_thread_can_run_in_the_background() {
        let result = std::thread::spawn(run_this_thread_in_background)
            .join()
            .unwrap();
        assert!(result.is_ok(), "{result:?}");
    }
}
