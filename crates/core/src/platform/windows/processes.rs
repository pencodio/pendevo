//! Queries about running processes: whether one runs, its identity and job, the process
//! list, its image path and handle count, and ending a process outside PenDevo's jobs.

use std::io;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, FILETIME, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::IsProcessInJob;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessHandleCount, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};

use super::spawn::ChildProcess;
use super::{OwnedHandle, size_of_u32};

/// Checks whether a process with this ID is running right now.
///
/// * `pid` - the process ID to check. IDs are reused, so a `true` only means *some* process
///   has this ID; callers that need certainty also compare creation time and image path.
///
/// Returns `true` when such a process exists and has not exited.
pub fn process_is_running(pid: u32) -> io::Result<bool> {
    // SAFETY: OpenProcess has no pointer arguments; a failure returns null.
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        // ERROR_INVALID_PARAMETER means no process has this ID.
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER.cast_signed()) {
            return Ok(false);
        }
        return Err(error);
    }
    let handle = OwnedHandle::from_raw(raw)?;
    // SAFETY: the handle is a valid process handle opened with SYNCHRONIZE access.
    let result = unsafe { WaitForSingleObject(handle.raw(), 0) };
    if result == WAIT_TIMEOUT {
        return Ok(true);
    }
    if result == WAIT_OBJECT_0 {
        return Ok(false);
    }
    Err(io::Error::last_os_error())
}

/// Who a running process is: its program and when it started. A PID alone is not enough,
/// because Windows gives the ID of an ended process to a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessIdentity {
    /// When the process started, in 100-nanosecond steps since 1601 (a `FILETIME`).
    pub created: u64,
    /// The full path of its program.
    pub program: PathBuf,
}

/// Reads who a running process is.
///
/// * `pid` - the process.
///
/// Returns its identity, or an error when it does not run (also when it has exited but a
/// handle keeps it readable) or access is denied.
pub fn process_identity(pid: u32) -> io::Result<ProcessIdentity> {
    let program = process_image_path(pid)?;
    // SAFETY: plain call; a failure returns null, which `from_raw` turns into an error.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let process = OwnedHandle::from_raw(raw)?;
    let mut created = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exited = created;
    let mut kernel = created;
    let mut user = created;
    // SAFETY: the handle is valid with QUERY_LIMITED_INFORMATION access, and each pointer
    // is a writable FILETIME that lives until the call returns.
    let ok = unsafe {
        GetProcessTimes(
            process.raw(),
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // An ended process stays readable while someone holds a handle to it.
    if exited.dwHighDateTime != 0 || exited.dwLowDateTime != 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the process has exited",
        ));
    }
    let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Ok(ProcessIdentity { created, program })
}

/// Returns how long ago Windows created this process (`GetProcessTimes`), so the start log
/// can show the time spent before `main` (loading the program and its DLLs, slow on a cold
/// disk cache).
///
/// Returns the time, or `None` when Windows does not answer or the clock went backwards.
pub fn time_since_this_process_started() -> Option<std::time::Duration> {
    let mut created = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exited = created;
    let mut kernel = created;
    let mut user = created;
    // SAFETY: plain call; it returns a pseudo handle that needs no closing.
    let this_process = unsafe { GetCurrentProcess() };
    // SAFETY: the pseudo handle of the current process is always valid with full access, and
    // each pointer is a writable FILETIME that lives until the call returns.
    let ok = unsafe {
        GetProcessTimes(
            this_process,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    // A FILETIME counts 100-nanosecond steps since 1601; the Unix epoch is 11 644 473 600 s later.
    const UNIX_EPOCH_IN_FILETIME: u64 = 11_644_473_600 * 10_000_000;
    let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    let since_unix_epoch = created.checked_sub(UNIX_EPOCH_IN_FILETIME)?;
    let created_at = std::time::UNIX_EPOCH
        + std::time::Duration::from_nanos(since_unix_epoch.saturating_mul(100));
    std::time::SystemTime::now().duration_since(created_at).ok()
}

/// Returns whether a running process belongs to any Job Object (`IsProcessInJob`). Only
/// reads. Used by Clean up orphans: PenDevo's services and terminals all run in a job.
///
/// * `pid` - the process.
///
/// Returns the answer, or the OS error (no such process, or access is denied).
pub fn is_in_a_job(pid: u32) -> io::Result<bool> {
    // SAFETY: plain call; a failure returns null, which `from_raw` turns into an error.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let process = OwnedHandle::from_raw(raw)?;
    let mut result = 0;
    // SAFETY: the handle is valid with QUERY_LIMITED_INFORMATION access, a null job means
    // "any job", and the result pointer lives until the call returns.
    let ok = unsafe { IsProcessInJob(process.raw(), std::ptr::null_mut(), &raw mut result) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(result != 0)
}

/// Opens a handle to a running process so its exit can be waited for.
///
/// While the handle is open, Windows does not give the PID to a new process, so a later
/// check cannot be fooled by PID reuse. Used to watch processes PenDevo did not spawn
/// itself (grandchildren, and processes left over from an earlier session).
///
/// * `pid` - the process ID.
///
/// Returns the process, or `None` when no process has this ID.
pub fn open_process(pid: u32) -> io::Result<Option<ChildProcess>> {
    // SAFETY: OpenProcess has no pointer arguments; a failure returns null.
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        // ERROR_INVALID_PARAMETER means no process has this ID.
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER.cast_signed()) {
            return Ok(None);
        }
        return Err(error);
    }
    let process = OwnedHandle::from_raw(raw)?;
    Ok(Some(ChildProcess { process, pid }))
}

/// One running process, from a process snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    /// The process that started it. The parent may have exited, and its PID may be reused.
    pub parent: u32,
    /// The program's file name, such as `node.exe`.
    pub image: String,
}

/// Lists every running process with its parent (`CreateToolhelp32Snapshot`). Only reads.
///
/// Returns the processes, or the OS error.
pub fn process_list() -> io::Result<Vec<ProcessEntry>> {
    // SAFETY: valid flags; the process ID is ignored for TH32CS_SNAPPROCESS.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let snapshot = OwnedHandle::from_raw(raw)?;
    let mut list = Vec::new();
    // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of_u32::<PROCESSENTRY32W>();
    // SAFETY: the snapshot handle is valid and `entry` is a writable PROCESSENTRY32W whose
    // dwSize is set.
    let mut more = unsafe { Process32FirstW(snapshot.raw(), &raw mut entry) } != 0;
    while more {
        let length = entry
            .szExeFile
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(entry.szExeFile.len());
        list.push(ProcessEntry {
            pid: entry.th32ProcessID,
            parent: entry.th32ParentProcessID,
            image: String::from_utf16_lossy(&entry.szExeFile[..length]),
        });
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.raw(), &raw mut entry) } != 0;
    }
    Ok(list)
}

/// Returns the full path of a process's program (`QueryFullProcessImageNameW`).
///
/// * `pid` - the process.
///
/// Returns the path, or the OS error (the process ended, or access is denied).
pub fn process_image_path(pid: u32) -> io::Result<PathBuf> {
    // SAFETY: plain call; a failure returns null, which `from_raw` turns into an error.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let process = OwnedHandle::from_raw(raw)?;
    let mut size: u32 = 1024;
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: the handle is valid, the buffer holds `size` UTF-16 units and Windows updates
    // `size` to the length written.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process.raw(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &raw mut size,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(usize::try_from(size).unwrap_or(0));
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer)))
}

/// Returns how many handles a process holds now (Task Manager's "Handles" column). The soak
/// test watches PenDevo's own count to find handle leaks.
///
/// * `pid` - the process.
///
/// Returns the handle count, or an error when the process is gone or not readable.
pub fn handle_count(pid: u32) -> io::Result<u32> {
    // SAFETY: plain call; a failure returns null, which `from_raw` turns into an error.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let process = OwnedHandle::from_raw(raw)?;
    let mut count: u32 = 0;
    // SAFETY: the handle is valid and `count` is a writable u32.
    let ok = unsafe { GetProcessHandleCount(process.raw(), &raw mut count) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(count)
}

/// Ends a process that is not in one of PenDevo's jobs (Stop… for a dev server started from
/// a terminal, after the user confirmed).
///
/// * `pid` - the process.
/// * `exit_code` - the exit code it reports.
///
/// Returns `Ok(())` once Windows accepted the request.
pub fn terminate_process(pid: u32, exit_code: u32) -> io::Result<()> {
    // SAFETY: plain call; a failure returns null, which `from_raw` turns into an error.
    let raw = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    let process = OwnedHandle::from_raw(raw)?;
    // SAFETY: the handle is valid and was opened with PROCESS_TERMINATE.
    let ok = unsafe { TerminateProcess(process.raw(), exit_code) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::time::Duration;

    use crate::platform::windows::{
        CommandLine, Job, Listener, SpawnRequest, Window, spawn, tcp_listeners,
    };

    #[test]
    fn the_socket_table_and_process_list_show_this_test() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let me = std::process::id();
        let listeners = tcp_listeners().unwrap();
        assert!(listeners.contains(&Listener { port, pid: me }));
        let processes = process_list().unwrap();
        let entry = processes.iter().find(|entry| entry.pid == me).unwrap();
        assert!(entry.image.to_lowercase().ends_with(".exe"));
        let path = process_image_path(me).unwrap();
        assert!(path.is_file());
    }

    #[test]
    fn terminate_process_ends_a_process_outside_any_job() {
        let job = Job::new_lasting().unwrap();
        let request = SpawnRequest {
            program: PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32")
                .join("cmd.exe"),
            command_line: CommandLine::Raw(OsString::from("/D /C ping -n 30 127.0.0.1")),
            working_dir: std::env::temp_dir(),
            environment: std::env::vars_os().collect(),
            output_log: Some(std::env::temp_dir().join("pendevo-terminate-test.log")),
            job: &job,
            window: Window::Hidden,
        };
        let child = spawn(&request).unwrap();
        terminate_process(child.pid(), 7).unwrap();
        assert_eq!(child.wait(Some(Duration::from_secs(5))).unwrap(), Some(7));
    }
}
