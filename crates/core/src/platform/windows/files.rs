//! Files and data: directory junctions, opening with the Windows shell, free disk space,
//! SHA-1 of a file, and secrets protected with DPAPI.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{GENERIC_WRITE, LocalFree};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptHashData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    CryptProtectData, CryptUnprotectData,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::{OwnedHandle, to_wide_null};

/// Returns the bytes the current user may still write on the drive that holds a folder, for
/// the free space check before a restore, an import that drops tables, or a drop.
///
/// * `folder` - an existing folder on the drive.
///
/// Returns the free bytes, or the error Windows gave.
pub fn free_disk_bytes(folder: &Path) -> io::Result<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide = to_wide_null(folder.as_os_str());
    let mut available: u64 = 0;
    // SAFETY: `wide` is a null-terminated UTF-16 path that outlives the call; `available` is
    // a valid, writable u64, and the two totals the function may skip are passed as null.
    let done =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &raw mut available, null_mut(), null_mut()) };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
}

/// Makes a new directory junction: `link` becomes a folder that shows the content of
/// `target`. A junction needs no admin rights; removing it (`std::fs::remove_dir`) leaves the
/// target untouched.
///
/// * `link` - the junction to create; it must not exist yet.
/// * `target` - the folder it points at, on a local drive.
///
/// Returns an error when the folder cannot be created or Windows refuses the junction; the
/// half-made folder is removed again.
pub fn create_junction(link: &Path, target: &Path) -> io::Result<()> {
    /// `FSCTL_SET_REPARSE_POINT` from `winioctl.h`.
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    /// `IO_REPARSE_TAG_MOUNT_POINT` from `winnt.h`: the tag of a junction.
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    let buffer = junction_buffer(target, IO_REPARSE_TAG_MOUNT_POINT)?;
    let length = u32::try_from(buffer.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the target path is too long"))?;
    std::fs::create_dir(link)?;
    let wide = to_wide_null(link.as_os_str());
    // SAFETY: `wide` is a null-terminated UTF-16 path; null security attributes give a
    // non-inheritable handle.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    let handle = match OwnedHandle::from_raw(raw) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = std::fs::remove_dir(link);
            return Err(error);
        }
    };
    let mut returned: u32 = 0;
    // SAFETY: the handle is a folder opened for writing; the input buffer holds `length`
    // bytes and lives for the call; no output buffer is passed.
    let ok = unsafe {
        DeviceIoControl(
            handle.raw(),
            FSCTL_SET_REPARSE_POINT,
            buffer.as_ptr().cast(),
            length,
            null_mut(),
            0,
            &raw mut returned,
            null_mut(),
        )
    };
    if ok == 0 {
        let error = io::Error::last_os_error();
        drop(handle);
        let _ = std::fs::remove_dir(link);
        return Err(error);
    }
    Ok(())
}

/// Builds the `REPARSE_DATA_BUFFER` of a junction: the tag, then the target as Windows
/// reads it (`\??\C:\...`) and as it is shown (`C:\...`), each ending in a NUL.
///
/// * `target` - the folder the junction points at.
/// * `tag` - the reparse tag of a junction.
///
/// Returns the bytes, or an error for a path that is not on a local drive or is too long.
fn junction_buffer(target: &Path, tag: u32) -> io::Result<Vec<u8>> {
    let absolute = std::path::absolute(target)?;
    let text = absolute.to_string_lossy().into_owned();
    let plain = text.strip_prefix("\\\\?\\").unwrap_or(&text).to_owned();
    if plain.starts_with("\\\\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a junction can only point at a folder on a local drive",
        ));
    }
    let print: Vec<u16> = OsStr::new(&plain).encode_wide().collect();
    let mut substitute: Vec<u16> = OsStr::new("\\??\\").encode_wide().collect();
    substitute.extend_from_slice(&print);
    let too_long = || io::Error::new(io::ErrorKind::InvalidInput, "the target path is too long");
    let substitute_bytes = u16::try_from(substitute.len() * 2).map_err(|_| too_long())?;
    let print_bytes = u16::try_from(print.len() * 2).map_err(|_| too_long())?;
    // Four u16 offsets and lengths, then both names with their NUL.
    let data_length = 8u32 + u32::from(substitute_bytes) + 2 + u32::from(print_bytes) + 2;
    let data_length = u16::try_from(data_length).map_err(|_| too_long())?;
    let mut buffer: Vec<u8> = Vec::with_capacity(8 + usize::from(data_length));
    buffer.extend_from_slice(&tag.to_le_bytes());
    buffer.extend_from_slice(&data_length.to_le_bytes());
    buffer.extend_from_slice(&0u16.to_le_bytes());
    buffer.extend_from_slice(&0u16.to_le_bytes());
    buffer.extend_from_slice(&substitute_bytes.to_le_bytes());
    buffer.extend_from_slice(&(substitute_bytes + 2).to_le_bytes());
    buffer.extend_from_slice(&print_bytes.to_le_bytes());
    for unit in substitute.iter().chain([0u16].iter()) {
        buffer.extend_from_slice(&unit.to_le_bytes());
    }
    for unit in print.iter().chain([0u16].iter()) {
        buffer.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(buffer)
}

/// Opens a file, folder or address with its default program, or runs a program with
/// parameters, through the Windows shell (Explorer, the browser, the editor).
///
/// * `file` - the file, folder, address or program.
/// * `parameters` - the program's parameters, or `None`.
///
/// Returns an error when the shell could not open it.
pub fn shell_open(file: &OsStr, parameters: Option<&OsStr>) -> io::Result<()> {
    let operation = to_wide_null(OsStr::new("open"));
    let file_wide = to_wide_null(file);
    let parameters_wide = parameters.map(to_wide_null);
    let parameters_pointer = match &parameters_wide {
        Some(wide) => wide.as_ptr(),
        None => null(),
    };
    // SAFETY: every string is null-terminated UTF-16 that lives until the call returns; a
    // null window handle and a null directory are allowed.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            file_wide.as_ptr(),
            parameters_pointer,
            null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value above 32 on success.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Encrypts a secret (a database password) with Windows DPAPI for the current user, so only
/// this Windows account on this machine can read it back.
///
/// * `secret` - the bytes to protect.
///
/// Returns the encrypted bytes.
pub fn protect_secret(secret: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob_for(secret)?;
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: `input` points to `secret`, which outlives the call; the other pointers are null
    // (optional); on success Windows allocates `output` with LocalAlloc, freed in take_blob.
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(take_blob(output))
}

/// Decrypts bytes made by [`protect_secret`] under the same Windows account.
///
/// * `protected` - the encrypted bytes.
///
/// Returns the original secret.
pub fn unprotect_secret(protected: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob_for(protected)?;
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: as in protect_secret; the description out pointer is null, so none is returned.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(take_blob(output))
}

/// Returns the SHA-1 of a file as lowercase hex, computed by Windows (CNG). Only for checking
/// downloads whose source publishes nothing stronger (WordPress); PenDevo's own checks use
/// SHA-256.
///
/// * `path` - the file.
pub fn sha1_file(path: &Path) -> io::Result<String> {
    let never = std::sync::atomic::AtomicBool::new(false);
    let hash = sha1_file_unless_cancelled(path, &never)?;
    Ok(hash.unwrap_or_default())
}

/// Computes the SHA-1 of a file like [`sha1_file`] and stops early when asked to.
///
/// * `path` - the file.
/// * `cancel` - set to `true` to stop.
///
/// Returns the hash as lowercase hex, or `None` when it was cancelled.
pub fn sha1_file_unless_cancelled(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> io::Result<Option<String>> {
    let mut hash: BCRYPT_HASH_HANDLE = null_mut();
    // SAFETY: the SHA-1 pseudo-handle needs no open provider; `hash` receives a new handle
    // that is destroyed below on every path; no secret and no caller-owned hash object.
    let status = unsafe {
        BCryptCreateHash(
            BCRYPT_SHA1_ALG_HANDLE,
            &mut hash,
            null_mut(),
            0,
            null(),
            0,
            0,
        )
    };
    if status < 0 {
        return Err(io::Error::other(format!(
            "BCryptCreateHash failed: {status:#x}"
        )));
    }
    let result = hash_file_into(hash, path, cancel);
    // SAFETY: `hash` was created above and is destroyed exactly once.
    unsafe {
        BCryptDestroyHash(hash);
    }
    result
}

/// Feeds a file into a CNG hash and returns the digest as hex, or `None` when `cancel` was
/// set before the end.
fn hash_file_into(
    hash: BCRYPT_HASH_HANDLE,
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> io::Result<Option<String>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(None);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let length = u32::try_from(read).map_err(io::Error::other)?;
        // SAFETY: `buffer[..read]` is initialised and outlives the call; CNG only reads it.
        let status = unsafe { BCryptHashData(hash, buffer.as_ptr(), length, 0) };
        if status < 0 {
            return Err(io::Error::other(format!(
                "BCryptHashData failed: {status:#x}"
            )));
        }
    }
    let mut digest = [0u8; 20];
    // SAFETY: `digest` is exactly the SHA-1 output size and is written by CNG only.
    let status = unsafe { BCryptFinishHash(hash, digest.as_mut_ptr(), 20, 0) };
    if status < 0 {
        return Err(io::Error::other(format!(
            "BCryptFinishHash failed: {status:#x}"
        )));
    }
    let mut hex = String::new();
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    Ok(Some(hex))
}

/// Describes a byte slice for DPAPI. DPAPI never writes through the input pointer.
fn blob_for(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    let Ok(length) = u32::try_from(bytes.len()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "secret too large",
        ));
    };
    Ok(CRYPT_INTEGER_BLOB {
        cbData: length,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// Copies a DPAPI output blob into a Vec and frees the Windows allocation.
fn take_blob(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: on success DPAPI returns `cbData` readable bytes at `pbData`.
    let bytes = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec();
    // SAFETY: `pbData` was allocated by DPAPI with LocalAlloc and is freed exactly once here.
    unsafe {
        LocalFree(blob.pbData.cast());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_the_known_answer() {
        let file = std::env::temp_dir().join(format!("pendevo-sha1-{}.txt", std::process::id()));
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(
            sha1_file(&file).unwrap(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_protected_secret_reads_back_and_is_not_plain_text() {
        let protected = protect_secret(b"s3cret-password").unwrap();
        assert!(!protected.windows(6).any(|part| part == b"s3cret"));
        assert_eq!(unprotect_secret(&protected).unwrap(), b"s3cret-password");
        assert!(unprotect_secret(b"not dpapi data").is_err());
    }
}
