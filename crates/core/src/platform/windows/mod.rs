//! Windows process primitives: Job Objects, a `CreateProcessW` wrapper and a few
//! process queries.
//!
//! Rules from the spec ("Process creation on Windows") that this module enforces:
//! - Every child is created already inside its Job Object (`PROC_THREAD_ATTRIBUTE_JOB_LIST`),
//!   never suspended and assigned afterwards.
//! - Jobs kill their processes when the last handle closes, never allow breakaway, and their
//!   handle is never inheritable, so an app crash takes every service down with it.
//! - The one exception to "created inside its job": a process left over from an earlier
//!   PenDevo session is added to a new job when the user re-attaches it (`Job::add_process`).
//! - A child inherits only its stdin, stdout and stderr (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`).
//! - Output goes straight to a log file opened for append, so the app is never in the path.
//! - The environment block is built explicitly for each child.
//!
//! Every `unsafe` block in PenDevo lives in this folder and carries a `// SAFETY:` comment.

mod cert_store;
mod desktop;
mod files;
mod network;
mod pipes;
mod processes;
mod recycle;
mod registry;
mod spawn;
mod system;
mod tray_icon;

pub use cert_store::{add_trusted_root, is_trusted_root, remove_trusted_root};
pub use desktop::{
    LocalTime, NamedMutex, PowerCallback, PowerChange, SessionEndCallback, ask_ok_cancel,
    bring_window_to_front, disable_crash_dialog, flash_window, local_time_now, named_mutex,
    watch_power, watch_session_end,
};
pub use files::{
    create_junction, free_disk_bytes, protect_secret, sha1_file, sha1_file_unless_cancelled,
    shell_open, unprotect_secret,
};
pub use network::{
    AddressedListener, ListenAddress, Listener, addressed_tcp_listeners, listening_tcp_ports,
    tcp_listeners,
};
pub use pipes::{
    PipeListener, account_name, current_user_sid, listen_pipe, listen_pipe_only_for, open_pipe,
    pipe_closed, pipe_server_process, process_user_sid,
};
pub use processes::{
    ProcessEntry, ProcessIdentity, handle_count, is_in_a_job, open_process, process_identity,
    process_image_path, process_is_running, process_list, terminate_process,
    time_since_this_process_started,
};
pub use recycle::{RecycleOutcome, move_to_recycle_bin, move_without_drive_check};
#[cfg(test)]
pub(crate) use registry::read_user_value;
pub use registry::{
    ElevatedOutcome, PathScope, PathValue, SYSTEM_ENVIRONMENT_KEY, UninstalledProgram,
    broadcast_environment_change, expand_environment, read_machine_strings, read_path_value,
    run_elevated, uninstall_entries, windows_version, write_user_path,
};
pub use spawn::{
    ChildProcess, CommandLine, ConsoleOutput, ConsoleRequest, Job, SpawnRequest, Window,
    build_command_line, build_environment_block, exit_on_ctrl_c, exit_on_ctrl_c_with_note,
    quote_argument, run_in_console, spawn, spawn_with_input, start_on_its_own,
};
pub use system::{
    limit_dll_search, run_this_thread_in_background, system_folder, system_program,
    this_process_is_elevated, windows_program,
};
pub use tray_icon::{
    AppWindow, NotificationKind, Tray, TrayEvent, TrayEventHandler, TrayMenuSource, find_app_window,
};

use std::ffi::OsStr;
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};

/// A kernel handle that PenDevo owns. It is closed exactly once, when the value is dropped,
/// so no error path can leak it.
#[derive(Debug)]
pub struct OwnedHandle {
    raw: HANDLE,
}

// SAFETY: a Windows kernel handle is a process-wide token that any thread may use; the
// kernel objects behind our handles (jobs, processes, files) are safe to use from any thread.
unsafe impl Send for OwnedHandle {}
// SAFETY: see above; every method only passes the handle to thread-safe kernel calls.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Takes ownership of a handle returned by a Win32 call.
    ///
    /// * `raw` - the handle; null and `INVALID_HANDLE_VALUE` are treated as failure.
    ///
    /// Returns the owned handle, or the last OS error when the handle is not valid.
    fn from_raw(raw: HANDLE) -> io::Result<OwnedHandle> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle { raw })
    }

    /// Returns the raw handle for passing to a Win32 call. The handle stays owned by `self`.
    fn raw(&self) -> HANDLE {
        self.raw
    }
}

impl OwnedHandle {
    /// Hands the handle over to a `File`, which closes it when dropped.
    ///
    /// Returns the file.
    fn into_file(self) -> std::fs::File {
        use std::os::windows::io::FromRawHandle;
        let raw = self.raw;
        std::mem::forget(self);
        // SAFETY: `raw` is a valid handle that only this value owned; `forget` keeps it
        // open, so the File becomes its only owner and closes it once.
        unsafe { std::fs::File::from_raw_handle(raw) }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `raw` is a valid handle owned only by this value (checked in `from_raw`),
        // and Drop runs once, so it is closed exactly once.
        unsafe {
            CloseHandle(self.raw);
        }
    }
}

/// Returns the size of `T` as the `u32` that Win32 structure-size fields expect.
fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

/// Converts a string to null-terminated UTF-16.
fn to_wide_null(text: &OsStr) -> Vec<u16> {
    let mut wide: Vec<u16> = text.encode_wide().collect();
    wide.push(0);
    wide
}
