//! The command pipe (roadmap 22.1): the running app serves the `pendevo` command over a
//! named pipe that only the same Windows user can open.

use std::ffi::OsStr;
use std::io;
use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, LookupAccountSidW, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{OwnedHandle, size_of_u32, to_wide_null};

/// The size of each direction's buffer of a command pipe instance.
const PIPE_BUFFER_BYTES: u32 = 64 * 1024;

/// Returns the current user's security identifier as text, such as `S-1-5-21-...-1001`.
///
/// Returns the SID, or the OS error when the process token cannot be read.
pub fn current_user_sid() -> io::Result<String> {
    // SAFETY: plain call; the pseudo handle it returns needs no closing.
    let process = unsafe { GetCurrentProcess() };
    user_sid_of(process)
}

/// Returns the security identifier of the user another process runs as.
///
/// * `pid` - the process.
///
/// Returns the SID as text, or the OS error (access is denied for a process of another
/// account, or the process ended).
pub fn process_user_sid(pid: u32) -> io::Result<String> {
    // SAFETY: plain call; a failure returns null, which `from_raw` turns into an error.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let process = OwnedHandle::from_raw(raw)?;
    user_sid_of(process.raw())
}

/// Returns the account name of a SID, such as `DESKTOP-7Q2\guest`.
///
/// * `sid` - the SID as text.
///
/// Returns the name, or `None` when Windows does not know it.
pub fn account_name(sid: &str) -> Option<String> {
    let wide = to_wide_null(OsStr::new(sid));
    let mut raw_sid: PSID = null_mut();
    // SAFETY: `wide` is NUL-terminated; `raw_sid` receives a LocalAlloc'ed SID.
    let converted = unsafe { ConvertStringSidToSidW(wide.as_ptr(), &raw mut raw_sid) };
    if converted == 0 || raw_sid.is_null() {
        return None;
    }
    let mut name = vec![0u16; 256];
    let mut domain = vec![0u16; 256];
    let mut name_length = u32::try_from(name.len()).unwrap_or(0);
    let mut domain_length = u32::try_from(domain.len()).unwrap_or(0);
    let mut use_kind: SID_NAME_USE = 0;
    // SAFETY: `raw_sid` is a valid SID; both buffers hold the lengths given.
    let found = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            raw_sid,
            name.as_mut_ptr(),
            &raw mut name_length,
            domain.as_mut_ptr(),
            &raw mut domain_length,
            &raw mut use_kind,
        )
    };
    // SAFETY: `raw_sid` was allocated by ConvertStringSidToSidW and is freed once here.
    unsafe {
        LocalFree(raw_sid.cast());
    }
    if found == 0 {
        return None;
    }
    name.truncate(usize::try_from(name_length).unwrap_or(0));
    domain.truncate(usize::try_from(domain_length).unwrap_or(0));
    let name = String::from_utf16_lossy(&name);
    let domain = String::from_utf16_lossy(&domain);
    if domain.is_empty() {
        Some(name)
    } else {
        Some(format!("{domain}\\{name}"))
    }
}

/// Returns the security identifier of the user a process token belongs to.
///
/// * `process` - an open process handle with query rights.
///
/// Returns the SID as text, or the OS error.
fn user_sid_of(process: HANDLE) -> io::Result<String> {
    let mut raw_token: HANDLE = null_mut();
    // SAFETY: `process` is a valid process handle; `raw_token` is a valid place for the new
    // handle.
    let opened = unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw_token) };
    if opened == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = OwnedHandle::from_raw(raw_token)?;
    let mut needed: u32 = 0;
    // SAFETY: a size query: no buffer and a zero length, `needed` receives the size.
    let _ = unsafe { GetTokenInformation(token.raw(), TokenUser, null_mut(), 0, &raw mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    // u64 elements keep the buffer aligned for TOKEN_USER and the SID behind it.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buffer` holds at least `needed` writable bytes for the call.
    let read = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &raw mut needed,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    let user = buffer.as_ptr().cast::<TOKEN_USER>();
    // SAFETY: the call wrote a TOKEN_USER at the start of the aligned buffer, which lives
    // until the end of this function.
    let sid = unsafe { (*user).User.Sid };
    let mut text: windows_sys::core::PWSTR = null_mut();
    // SAFETY: `sid` points into `buffer`, which is still alive; `text` receives a string
    // that Windows allocates with LocalAlloc.
    let converted = unsafe { ConvertSidToStringSidW(sid, &raw mut text) };
    if converted == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = wide_text(text);
    // SAFETY: `text` was allocated with LocalAlloc by ConvertSidToStringSidW and is freed
    // exactly once here.
    unsafe {
        LocalFree(text.cast());
    }
    Ok(result)
}

/// Reads a NUL-terminated UTF-16 string that Windows returned.
///
/// * `text` - the string; it must be NUL-terminated.
///
/// Returns the text, with invalid UTF-16 replaced.
fn wide_text(text: *const u16) -> String {
    let mut length = 0usize;
    loop {
        // SAFETY: the string is NUL-terminated, so every index up to the NUL is inside it.
        let unit = unsafe { *text.wrapping_add(length) };
        if unit == 0 {
            break;
        }
        length += 1;
    }
    // SAFETY: the `length` units before the NUL were just read one by one.
    let units = unsafe { std::slice::from_raw_parts(text, length) };
    String::from_utf16_lossy(units)
}

/// A security descriptor that Windows allocated; freed when dropped.
#[derive(Debug)]
struct SecurityDescriptor {
    raw: PSECURITY_DESCRIPTOR,
}

// SAFETY: the descriptor is a plain memory block that is only read after it was made; no
// thread writes to it.
unsafe impl Send for SecurityDescriptor {}

impl SecurityDescriptor {
    /// Makes a descriptor whose only rule gives one user full access: no one else, not even
    /// administrators or SYSTEM, can open the object.
    ///
    /// * `sid` - the user's SID as text.
    ///
    /// Returns the descriptor, or the OS error.
    fn only_for(sid: &str) -> io::Result<SecurityDescriptor> {
        // A protected DACL (P) with one entry: Allow (A) Generic All (GA) to the user.
        let sddl = to_wide_null(OsStr::new(&format!("D:P(A;;GA;;;{sid})")));
        let mut raw: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `sddl` is NUL-terminated UTF-16 that lives for the call; `raw` receives a
        // LocalAlloc'ed descriptor; the size is not asked for.
        let made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &raw mut raw,
                null_mut(),
            )
        };
        if made == 0 || raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(SecurityDescriptor { raw })
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: `raw` was allocated with LocalAlloc by
        // ConvertStringSecurityDescriptorToSecurityDescriptorW and Drop runs once.
        unsafe {
            LocalFree(self.raw.cast());
        }
    }
}

/// The server side of a command pipe: hands out one connection per client.
///
/// Every instance of the pipe can be opened only by the current Windows user, and clients on
/// other computers are refused.
#[derive(Debug)]
pub struct PipeListener {
    name: Vec<u16>,
    descriptor: SecurityDescriptor,
    /// The instance the next client connects to; it exists before `accept` is called, so a
    /// client never finds the pipe missing while the app runs.
    next: Option<OwnedHandle>,
}

/// Creates the first instance of a command pipe. Fails when the pipe exists already, so no
/// other process can serve it in PenDevo's place.
///
/// * `name` - the pipe name, such as `\\.\pipe\PenDevo-<SID>`.
///
/// Returns the listener, or the OS error (access denied when the pipe exists).
pub fn listen_pipe(name: &str) -> io::Result<PipeListener> {
    let sid = current_user_sid()?;
    listen_pipe_only_for(name, &sid)
}

/// Creates the first instance of a pipe that only one user may open. [`listen_pipe`] uses the
/// current user; tests pass another SID to stand in for a pipe another account holds.
///
/// * `name` - the pipe name.
/// * `sid` - the user who may open it, as text.
///
/// Returns the listener, or the OS error.
pub fn listen_pipe_only_for(name: &str, sid: &str) -> io::Result<PipeListener> {
    let descriptor = SecurityDescriptor::only_for(sid)?;
    let wide = to_wide_null(OsStr::new(name));
    let first = create_pipe_instance(&wide, &descriptor, true)?;
    Ok(PipeListener {
        name: wide,
        descriptor,
        next: Some(first),
    })
}

/// Creates one instance of a command pipe.
///
/// * `name` - the NUL-terminated pipe name.
/// * `descriptor` - who may open it.
/// * `first` - fail when the pipe exists already.
///
/// Returns the instance, or the OS error.
fn create_pipe_instance(
    name: &[u16],
    descriptor: &SecurityDescriptor,
    first: bool,
) -> io::Result<OwnedHandle> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of_u32::<SECURITY_ATTRIBUTES>(),
        lpSecurityDescriptor: descriptor.raw,
        bInheritHandle: 0,
    };
    let mut open_mode = PIPE_ACCESS_DUPLEX;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: `name` is NUL-terminated UTF-16 and `attributes` points to a descriptor that
    // outlives the call; the handle is not inheritable.
    let raw = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            pipe_mode,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUFFER_BYTES,
            PIPE_BUFFER_BYTES,
            0,
            &raw const attributes,
        )
    };
    OwnedHandle::from_raw(raw)
}

impl PipeListener {
    /// Waits until a client opens the pipe and returns that connection. Another instance is
    /// made right away for the next client.
    ///
    /// Returns the connection as a file to read and write, or the OS error.
    pub fn accept(&mut self) -> io::Result<std::fs::File> {
        let instance = match self.next.take() {
            Some(instance) => instance,
            None => create_pipe_instance(&self.name, &self.descriptor, false)?,
        };
        // SAFETY: `instance` is a valid pipe handle opened for blocking (not overlapped) use.
        let connected = unsafe { ConnectNamedPipe(instance.raw(), null_mut()) };
        if connected == 0 {
            let error = io::Error::last_os_error();
            // A client that opened the pipe between its creation and this call is connected.
            if error.raw_os_error() != Some(ERROR_PIPE_CONNECTED.cast_signed()) {
                self.next = Some(instance);
                return Err(error);
            }
        }
        self.next = create_pipe_instance(&self.name, &self.descriptor, false).ok();
        Ok(instance.into_file())
    }
}

/// Opens the client side of a command pipe. The server may only identify this process, not
/// act as it.
///
/// * `name` - the pipe name.
///
/// Returns the connection, or the OS error: `NotFound` when no one serves the pipe, error
/// 231 (all instances busy) when the server has no free instance yet.
pub fn open_pipe(name: &str) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(name)
}

/// Returns the process that serves a pipe the caller opened as a client.
///
/// * `pipe` - the client end.
///
/// Returns the server's process id, or the OS error.
pub fn pipe_server_process(pipe: &std::fs::File) -> io::Result<u32> {
    use std::os::windows::io::AsRawHandle;
    let mut pid: u32 = 0;
    // SAFETY: `pipe` is an open pipe handle and `pid` is a writable u32.
    let ok = unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &raw mut pid) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// Returns whether the other end of a pipe connection has gone.
///
/// * `pipe` - the connection.
pub fn pipe_closed(pipe: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    let mut available: u32 = 0;
    // SAFETY: `pipe` is an open pipe handle; only the count of waiting bytes is asked for.
    let peeked = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &raw mut available,
            null_mut(),
        )
    };
    peeked == 0
}
