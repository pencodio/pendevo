//! The registry and the environment: machine values, the PATH variable, uninstall entries,
//! the Windows version, and running a program elevated.

use std::ffi::OsStr;
use std::io;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
    KEY_SET_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND,
    RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegCloseKey,
    RegDeleteValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOZONECHECKS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

use super::{OwnedHandle, size_of_u32, to_wide_null};

/// Reads a text value (`REG_SZ`) or a list (`REG_MULTI_SZ`) below `HKEY_LOCAL_MACHINE`.
///
/// * `key` - the key path, such as `SYSTEM\\CurrentControlSet\\...`.
/// * `name` - the value name.
/// * `list` - read a `REG_MULTI_SZ` instead of a `REG_SZ`.
///
/// Returns the strings (one for `REG_SZ`), `None` when the key or value does not exist, or the
/// error of any other failure.
pub fn read_machine_strings(key: &str, name: &str, list: bool) -> io::Result<Option<Vec<String>>> {
    let flags = if list {
        RRF_RT_REG_MULTI_SZ
    } else {
        RRF_RT_REG_SZ
    };
    let Some((units, _kind)) = read_value(HKEY_LOCAL_MACHINE, key, name, flags, 512)? else {
        return Ok(None);
    };
    let mut strings = Vec::new();
    for part in units.split(|unit| *unit == 0) {
        if !part.is_empty() {
            strings.push(String::from_utf16_lossy(part));
        }
    }
    Ok(Some(strings))
}

/// Reads a value below `HKEY_CURRENT_USER` as Windows keeps it, for tests that write test
/// keys through `reg.exe`: text values unexpanded, a `REG_DWORD` as its number in decimal,
/// a list with its parts joined by line breaks.
///
/// * `key` - the key path below `HKEY_CURRENT_USER`.
/// * `name` - the value name.
///
/// Returns the text and the `REG_*` type, `None` when the value does not exist.
#[cfg(test)]
pub(crate) fn read_user_value(key: &str, name: &str) -> io::Result<Option<(String, u32)>> {
    use windows_sys::Win32::System::Registry::{REG_DWORD, REG_MULTI_SZ};
    let flags = RRF_RT_REG_SZ
        | RRF_RT_REG_EXPAND_SZ
        | RRF_RT_REG_MULTI_SZ
        | RRF_RT_REG_DWORD
        | RRF_NOEXPAND;
    let Some((units, kind)) = read_value(HKEY_CURRENT_USER, key, name, flags, 512)? else {
        return Ok(None);
    };
    let text = if kind == REG_DWORD {
        let low = u32::from(units.first().copied().unwrap_or(0));
        let high = u32::from(units.get(1).copied().unwrap_or(0));
        (low | (high << 16)).to_string()
    } else if kind == REG_MULTI_SZ {
        let parts: Vec<String> = units
            .split(|unit| *unit == 0)
            .filter(|part| !part.is_empty())
            .map(String::from_utf16_lossy)
            .collect();
        parts.join("\n")
    } else {
        let end = units
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    };
    Ok(Some((text, kind)))
}

/// Reads one registry value with `RegGetValueW`, growing the buffer until the value fits.
///
/// * `root` - the root key, such as `HKEY_LOCAL_MACHINE`.
/// * `key` - the key path below the root.
/// * `name` - the value name.
/// * `flags` - the `RRF_*` flags: the types to accept and, for example, `RRF_NOEXPAND`.
/// * `first_size` - the buffer size to try first, in UTF-16 units.
///
/// Returns the value's UTF-16 units as Windows wrote them (with their terminating nulls) and
/// its `REG_*` type, `None` when the key or value does not exist, or the error of any other
/// failure.
fn read_value(
    root: HKEY,
    key: &str,
    name: &str,
    flags: u32,
    first_size: usize,
) -> io::Result<Option<(Vec<u16>, u32)>> {
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_MORE_DATA: u32 = 234;
    let key_wide = to_wide_null(OsStr::new(key));
    let name_wide = to_wide_null(OsStr::new(name));
    let mut buffer = vec![0u16; first_size];
    loop {
        let mut size = u32::try_from(buffer.len() * 2).unwrap_or(u32::MAX);
        let mut kind: u32 = 0;
        // SAFETY: the strings are NUL-terminated and live for the call; the buffer holds
        // `size` bytes and Windows writes at most that many; `kind` is a valid out pointer.
        let status = unsafe {
            RegGetValueW(
                root,
                key_wide.as_ptr(),
                name_wide.as_ptr(),
                flags,
                &raw mut kind,
                buffer.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        if status == ERROR_MORE_DATA {
            buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
            continue;
        }
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status.cast_signed()));
        }
        let used = (size as usize / 2).min(buffer.len());
        buffer.truncate(used);
        return Ok(Some((buffer, kind)));
    }
}

/// The key of the system environment below `HKEY_LOCAL_MACHINE`.
pub const SYSTEM_ENVIRONMENT_KEY: &str =
    "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment";

/// The key of the user's own environment below `HKEY_CURRENT_USER`.
const USER_ENVIRONMENT_KEY: &str = "Environment";

/// A `Path` value as the registry keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathValue {
    /// The text, with `%VARIABLES%` not expanded.
    pub text: String,
    /// The value is a `REG_EXPAND_SZ` (the usual type), not a `REG_SZ`.
    pub expandable: bool,
}

/// Which `Path` value to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathScope {
    /// The system PATH, for every user; changing it needs administrator rights.
    System,
    /// The current user's own PATH.
    User,
}

/// Reads the system or the user `Path` value without expanding it.
///
/// * `scope` - which one.
///
/// Returns the value, `None` when there is none, or the error of any other failure.
pub fn read_path_value(scope: PathScope) -> io::Result<Option<PathValue>> {
    let (root, key) = match scope {
        PathScope::System => (HKEY_LOCAL_MACHINE, SYSTEM_ENVIRONMENT_KEY),
        PathScope::User => (HKEY_CURRENT_USER, USER_ENVIRONMENT_KEY),
    };
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let Some((units, kind)) = read_value(root, key, "Path", flags, 2048)? else {
        return Ok(None);
    };
    let length = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    Ok(Some(PathValue {
        text: String::from_utf16_lossy(&units[..length]),
        expandable: kind == REG_EXPAND_SZ,
    }))
}

/// Writes the user's own `Path` value; an empty text deletes the value. Call
/// [`broadcast_environment_change`] afterwards so new terminals see it.
///
/// * `value` - the new value, with its type.
pub fn write_user_path(value: &PathValue) -> io::Result<()> {
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    let key_wide = to_wide_null(OsStr::new(USER_ENVIRONMENT_KEY));
    let mut key: HKEY = null_mut();
    // SAFETY: the key name is NUL-terminated; `key` is a valid out pointer.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key_wide.as_ptr(),
            0,
            KEY_SET_VALUE,
            &raw mut key,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status.cast_signed()));
    }
    let name_wide = to_wide_null(OsStr::new("Path"));
    let status = if value.text.is_empty() {
        // SAFETY: `key` is open; the name is NUL-terminated.
        let deleted = unsafe { RegDeleteValueW(key, name_wide.as_ptr()) };
        if deleted == ERROR_FILE_NOT_FOUND {
            0
        } else {
            deleted
        }
    } else {
        let data = to_wide_null(OsStr::new(&value.text));
        let bytes = u32::try_from(data.len() * 2).unwrap_or(u32::MAX);
        let kind = if value.expandable {
            REG_EXPAND_SZ
        } else {
            REG_SZ
        };
        // SAFETY: `key` is open; the name and data are NUL-terminated and `bytes` long.
        unsafe {
            RegSetValueExW(
                key,
                name_wide.as_ptr(),
                0,
                kind,
                data.as_ptr().cast(),
                bytes,
            )
        }
    };
    // SAFETY: `key` was opened above and is closed once.
    unsafe {
        RegCloseKey(key);
    }
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status.cast_signed()));
    }
    Ok(())
}

/// Expands `%VARIABLES%` in a text with PenDevo's own environment, as Windows does for a
/// `REG_EXPAND_SZ` PATH. A variable that is not set stays as written.
///
/// * `text` - the text.
pub fn expand_environment(text: &str) -> String {
    let source = to_wide_null(OsStr::new(text));
    let mut buffer = vec![0u16; text.len() + 256];
    loop {
        let room = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: `source` is NUL-terminated; the buffer holds `room` UTF-16 units.
        let needed =
            unsafe { ExpandEnvironmentStringsW(source.as_ptr(), buffer.as_mut_ptr(), room) };
        if needed == 0 {
            return text.to_owned();
        }
        if needed as usize > buffer.len() {
            buffer = vec![0u16; needed as usize];
            continue;
        }
        let length = buffer
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(buffer.len());
        return String::from_utf16_lossy(&buffer[..length]);
    }
}

/// Tells Explorer and other programs that the environment changed, so terminals opened
/// afterwards get the new PATH. Programs that do not answer within five seconds are skipped.
pub fn broadcast_environment_change() {
    let area = to_wide_null(OsStr::new("Environment"));
    let mut result: usize = 0;
    // SAFETY: `area` is NUL-terminated and lives for the call; `result` is a valid out pointer.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            area.as_ptr() as LPARAM,
            SMTO_ABORTIFHUNG,
            5000,
            &raw mut result,
        );
    }
}

/// How an elevated command ended.
#[derive(Debug)]
pub enum ElevatedOutcome {
    /// It ran; the program's exit code.
    Exited(u32),
    /// The user said No to the UAC prompt.
    Cancelled,
    /// It was still running after the timeout.
    TimedOut,
}

/// Runs a program as administrator through the UAC prompt and waits for it. PenDevo itself
/// stays unelevated; this is used only for the DNS rule, after the user clicks Set up or
/// Remove (spec: "Custom domain suffix").
///
/// * `program` - the program, such as `cmd.exe`.
/// * `parameters` - its parameters.
/// * `timeout` - how long to wait for it after the prompt.
///
/// Returns how it ended, or the error of a start that failed for another reason.
pub fn run_elevated(
    program: &OsStr,
    parameters: &OsStr,
    timeout: Duration,
) -> io::Result<ElevatedOutcome> {
    const ERROR_CANCELLED: i32 = 1223;
    const SW_HIDE: i32 = 0;
    let verb = to_wide_null(OsStr::new("runas"));
    let file = to_wide_null(program);
    let arguments = to_wide_null(parameters);
    // SAFETY: SHELLEXECUTEINFOW is a plain C struct; all-zero is a valid empty value.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of_u32::<SHELLEXECUTEINFOW>();
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOZONECHECKS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = arguments.as_ptr();
    info.nShow = SW_HIDE;
    // SAFETY: `info` and the strings it points to live until the call returns.
    let ok = unsafe { ShellExecuteExW(&raw mut info) };
    if ok == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_CANCELLED) {
            return Ok(ElevatedOutcome::Cancelled);
        }
        return Err(error);
    }
    let process = OwnedHandle::from_raw(info.hProcess)?;
    let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the handle is valid and owned by `process`.
    let waited = unsafe { WaitForSingleObject(process.raw(), milliseconds) };
    if waited == WAIT_TIMEOUT {
        return Ok(ElevatedOutcome::TimedOut);
    }
    if waited != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    let mut code: u32 = 0;
    // SAFETY: as above; `code` is a valid out pointer.
    let read = unsafe { GetExitCodeProcess(process.raw(), &raw mut code) };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(ElevatedOutcome::Exited(code))
}

/// The key below which installers list their programs for Apps and features.
const UNINSTALL_KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

/// A program as its installer listed it for Apps and features (the `Uninstall` key of the
/// current user, or of the machine in its 64-bit and 32-bit views).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstalledProgram {
    /// `DisplayName`, such as "MongoDB Compass".
    pub display_name: String,
    /// `InstallLocation`, when the installer wrote one.
    pub install_location: Option<String>,
    /// `DisplayIcon`, often the program itself with an icon index (`"C:\…\app.exe",0`).
    pub display_icon: Option<String>,
}

/// Lists the programs whose `DisplayName` starts with a text, from the `Uninstall` keys of
/// the current user and of the machine (both registry views). Only reads the registry; keys
/// that cannot be read are skipped.
///
/// * `name_prefix` - the start of the display name, compared without case.
///
/// Returns the programs found, current user first.
pub fn uninstall_entries(name_prefix: &str) -> Vec<UninstalledProgram> {
    let places = [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ];
    let prefix = name_prefix.to_lowercase();
    let mut found = Vec::new();
    for (root, view) in places {
        for program in uninstall_entries_in(root, view) {
            if program.display_name.to_lowercase().starts_with(&prefix) && !found.contains(&program)
            {
                found.push(program);
            }
        }
    }
    found
}

/// Reads every program below one `Uninstall` key.
///
/// * `root` - `HKEY_CURRENT_USER` or `HKEY_LOCAL_MACHINE`.
/// * `view` - `KEY_WOW64_64KEY`, `KEY_WOW64_32KEY` or 0 for the default view.
fn uninstall_entries_in(root: HKEY, view: u32) -> Vec<UninstalledProgram> {
    let key_wide = to_wide_null(OsStr::new(UNINSTALL_KEY));
    let mut key: HKEY = null_mut();
    // SAFETY: the key name is NUL-terminated; `key` is a valid out pointer.
    let status = unsafe {
        RegOpenKeyExW(
            root,
            key_wide.as_ptr(),
            0,
            KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | view,
            &raw mut key,
        )
    };
    if status != 0 {
        return Vec::new();
    }
    let mut programs = Vec::new();
    let mut index = 0u32;
    loop {
        let mut name = vec![0u16; 256];
        let mut length = u32::try_from(name.len()).unwrap_or(u32::MAX);
        // SAFETY: `key` is open; `name` holds `length` UTF-16 units and Windows writes at most
        // that many; the other pointers may be null.
        let status = unsafe {
            RegEnumKeyExW(
                key,
                index,
                name.as_mut_ptr(),
                &raw mut length,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        index += 1;
        // ERROR_NO_MORE_ITEMS (259) ends the list; a name too long (ERROR_MORE_DATA) is no
        // installer key PenDevo looks for.
        if status == 259 {
            break;
        }
        if status != 0 {
            if index > 100_000 {
                break;
            }
            continue;
        }
        let used = (length as usize).min(name.len());
        let subkey = String::from_utf16_lossy(&name[..used]);
        let Some(display_name) = read_key_text(key, &subkey, "DisplayName") else {
            continue;
        };
        programs.push(UninstalledProgram {
            display_name,
            install_location: read_key_text(key, &subkey, "InstallLocation")
                .filter(|text| !text.trim().is_empty()),
            display_icon: read_key_text(key, &subkey, "DisplayIcon")
                .filter(|text| !text.trim().is_empty()),
        });
    }
    // SAFETY: `key` was opened above and is closed once.
    unsafe {
        RegCloseKey(key);
    }
    programs
}

/// Reads a text value (`REG_SZ`, or `REG_EXPAND_SZ` expanded) of a subkey of an open key.
///
/// * `key` - the open key.
/// * `subkey` - the subkey's name.
/// * `name` - the value's name.
///
/// Returns the text, or `None` when it cannot be read.
fn read_key_text(key: HKEY, subkey: &str, name: &str) -> Option<String> {
    const ERROR_MORE_DATA: u32 = 234;
    let subkey_wide = to_wide_null(OsStr::new(subkey));
    let name_wide = to_wide_null(OsStr::new(name));
    let mut buffer = vec![0u16; 512];
    loop {
        let mut size = u32::try_from(buffer.len() * 2).unwrap_or(u32::MAX);
        // SAFETY: `key` is open; the strings are NUL-terminated and live for the call; the
        // buffer holds `size` bytes and Windows writes at most that many.
        let status = unsafe {
            RegGetValueW(
                key,
                subkey_wide.as_ptr(),
                name_wide.as_ptr(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        if status == ERROR_MORE_DATA && buffer.len() < 32_768 {
            buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
            continue;
        }
        if status != 0 {
            return None;
        }
        let used = (size as usize / 2).min(buffer.len());
        let length = buffer[..used]
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(used);
        return Some(String::from_utf16_lossy(&buffer[..length]));
    }
}

/// The registry key that describes the Windows version.
const VERSION_KEY: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";

/// Reads a text value of the Windows version key.
fn version_text(name: &str) -> Option<String> {
    let key = to_wide_null(OsStr::new(VERSION_KEY));
    let value = to_wide_null(OsStr::new(name));
    let mut size: u32 = 512;
    let mut buffer = vec![0u16; size as usize / 2];
    // SAFETY: the strings are NUL-terminated and live for the call; the buffer holds `size`
    // bytes and Windows writes at most that many.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let length = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..length]))
}

/// Reads a number value of the Windows version key.
fn version_number(name: &str) -> Option<u32> {
    let key = to_wide_null(OsStr::new(VERSION_KEY));
    let value = to_wide_null(OsStr::new(name));
    let mut number = 0u32;
    let mut size = size_of_u32::<u32>();
    // SAFETY: as above, with a 4-byte buffer for a REG_DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut number).cast(),
            &raw mut size,
        )
    };
    if status != 0 {
        return None;
    }
    Some(number)
}

/// Returns the Windows version for a bug report, such as "Windows 11 Pro 24H2 (build
/// 26100.4061)". Windows 11 still calls itself "Windows 10" in the registry; the build number
/// tells them apart.
pub fn windows_version() -> String {
    let build = version_text("CurrentBuild").unwrap_or_default();
    let mut product = version_text("ProductName").unwrap_or_else(|| "Windows".to_owned());
    if build.parse::<u32>().unwrap_or(0) >= 22000 {
        product = product.replace("Windows 10", "Windows 11");
    }
    let mut text = product;
    if let Some(release) = version_text("DisplayVersion") {
        text.push(' ');
        text.push_str(&release);
    }
    match version_number("UBR") {
        Some(revision) => text.push_str(&format!(" (build {build}.{revision})")),
        None => text.push_str(&format!(" (build {build})")),
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_version_names_the_build() {
        let text = windows_version();
        println!("{text}");
        assert!(text.starts_with("Windows"));
        assert!(text.contains("(build "));
    }

    #[test]
    fn the_system_path_is_read_and_expanded() {
        let value = read_path_value(PathScope::System)
            .expect("read")
            .expect("Windows always has a system PATH");
        let expanded = expand_environment(&value.text);
        assert!(expanded.to_lowercase().contains("system32"), "{expanded}");
        assert!(!expanded.contains("%SystemRoot%"));
        // The user PATH may be missing; reading it must not fail.
        read_path_value(PathScope::User).expect("read the user PATH");
    }
}
