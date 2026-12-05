//! The desktop session: the single-instance mutex, message boxes, finding and flashing
//! windows, power and session-end notices, the local time and the crash dialog.

use std::ffi::OsStr;
use std::io;

use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, SYSTEMTIME, WPARAM,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
};
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DEVICE_NOTIFY_CALLBACK, EnumWindows, FLASHW_ALL,
    FLASHW_TIMERNOFG, FLASHWINFO, FlashWindowEx, GetWindowThreadProcessId, IDOK, IsIconic,
    IsWindowVisible, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND, MessageBoxW,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    TranslateMessage, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
};
use windows_sys::core::BOOL;

use super::{OwnedHandle, size_of_u32, to_wide_null};

/// A local date and time, to the minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

/// Returns the current date and time in the machine's time zone, for file names the user
/// reads (backups).
pub fn local_time_now() -> LocalTime {
    // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
    let mut time: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: `time` is a valid, writable SYSTEMTIME that GetLocalTime fills in.
    unsafe { GetLocalTime(&raw mut time) };
    LocalTime {
        year: time.wYear,
        month: time.wMonth,
        day: time.wDay,
        hour: time.wHour,
        minute: time.wMinute,
    }
}

/// Keeps a crashed PenDevo from waiting on the Windows Error Reporting dialog, which would
/// keep its Job Objects (and so every service) alive. Call once at startup.
///
/// Child processes inherit the mode, so a build that misses a DLL (an old PHP without its
/// Visual C++ runtime) fails at once with an exit code instead of showing a "DLL was not
/// found" box that blocks the version check or a start.
pub fn disable_crash_dialog() {
    // SAFETY: SetErrorMode only changes a flag of the calling process.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}

/// A named mutex held for as long as the value lives (the single-instance lock).
#[derive(Debug)]
pub struct NamedMutex {
    _handle: OwnedHandle,
}

/// Creates a named mutex, or opens it when another process already created it.
///
/// * `name` - the mutex name, such as `Local\\PenDevo-<hash>`.
///
/// Returns the mutex and whether this process created it, or the OS error.
pub fn named_mutex(name: &str) -> io::Result<(NamedMutex, bool)> {
    let wide = to_wide_null(OsStr::new(name));
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that lives for the call; no security
    // attributes and no initial owner.
    let raw = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    // SAFETY: plain call, read right after CreateMutexW as its documentation asks.
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let handle = OwnedHandle::from_raw(raw)?;
    Ok((NamedMutex { _handle: handle }, !already_exists))
}

/// Shows a Windows message box before the app window exists.
///
/// * `title` - the box title.
/// * `text` - the message.
/// * `with_cancel` - show OK and Cancel; otherwise only OK.
///
/// Returns `true` when the user pressed OK.
pub fn ask_ok_cancel(title: &str, text: &str, with_cancel: bool) -> bool {
    let title = to_wide_null(OsStr::new(title));
    let text = to_wide_null(OsStr::new(text));
    let buttons = if with_cancel { MB_OKCANCEL } else { MB_OK };
    // SAFETY: both strings are NUL-terminated UTF-16 that live for the call; no owner window.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            buttons | MB_ICONINFORMATION | MB_SETFOREGROUND,
        )
    };
    answer == IDOK
}

/// What the window search collects.
struct WindowSearch<'a> {
    pids: &'a [u32],
    found: HWND,
}

/// Called by `EnumWindows` for each top-level window; stops at the first visible window of
/// one of the processes.
unsafe extern "system" fn match_window(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the address of the WindowSearch that `bring_window_to_front` passed,
    // which outlives the EnumWindows call.
    let search = unsafe { &mut *(data as *mut WindowSearch) };
    let mut pid = 0u32;
    // SAFETY: `window` comes from EnumWindows and `pid` is a writable u32.
    unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
    // SAFETY: plain query on a window handle from EnumWindows.
    let visible = unsafe { IsWindowVisible(window) } != 0;
    if visible && search.pids.contains(&pid) {
        search.found = window;
        return 0;
    }
    1
}

/// Brings the first visible top-level window of one of the processes to the front (spec:
/// Bring window to front). A console window belongs to its shell or to its `conhost.exe`;
/// a tab in Windows Terminal belongs to neither and is not found.
///
/// * `pids` - the shell and the processes below it.
///
/// Returns whether a window was found.
pub fn bring_window_to_front(pids: &[u32]) -> bool {
    let mut search = WindowSearch {
        pids,
        found: std::ptr::null_mut(),
    };
    // SAFETY: the callback only reads and writes `search`, which lives until the call returns.
    unsafe { EnumWindows(Some(match_window), &raw mut search as LPARAM) };
    if search.found.is_null() {
        return false;
    }
    let window = search.found;
    // SAFETY: plain call with no pointers.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    // SAFETY: the calls below take the window handle found above; a window that closed in
    // between makes them fail, which is harmless.
    if unsafe { IsIconic(window) } != 0 {
        // SAFETY: as above.
        unsafe { ShowWindow(window, SW_RESTORE) };
    }
    // SAFETY: as above.
    unsafe { SetForegroundWindow(window) };
    true
}

/// A change of the machine's power state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerChange {
    /// The PC is going to sleep or hibernate.
    Suspend,
    /// The PC woke up.
    Resume,
}

/// What [`watch_power`] calls for each change.
pub type PowerCallback = Box<dyn Fn(PowerChange) + Send + Sync>;

/// Called by Windows for each suspend and resume.
unsafe extern "system" fn power_changed(
    context: *const std::ffi::c_void,
    kind: u32,
    _setting: *const std::ffi::c_void,
) -> u32 {
    // SAFETY: `context` is the PowerCallback that `watch_power` leaked, which lives until
    // the process ends.
    let callback = unsafe { &*(context as *const PowerCallback) };
    match kind {
        PBT_APMSUSPEND => callback(PowerChange::Suspend),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => callback(PowerChange::Resume),
        _ => {}
    }
    0
}

/// Calls `callback` when the PC goes to sleep and when it wakes up (spec: "Sleep and
/// resume"), for the rest of the process's life. Uses a power notification callback instead
/// of the window's `WM_POWERBROADCAST`, so the core needs no window.
///
/// * `callback` - called on a Windows thread for each change.
///
/// Returns an error when Windows refused the registration.
pub fn watch_power(callback: PowerCallback) -> io::Result<()> {
    let context = Box::into_raw(Box::new(callback));
    let parameters = Box::into_raw(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(power_changed),
        Context: context.cast(),
    }));
    let mut registration: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `parameters` points to a filled DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS that is never
    // freed on success, and `registration` is writable.
    let result = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            parameters.cast(),
            &raw mut registration,
        )
    };
    if result != 0 {
        // SAFETY: both boxes came from Box::into_raw above and Windows did not keep them.
        drop(unsafe { Box::from_raw(parameters) });
        // SAFETY: as above.
        drop(unsafe { Box::from_raw(context) });
        return Err(io::Error::from_raw_os_error(result.cast_signed()));
    }
    Ok(())
}

/// Flashes the taskbar button of a process's window until it comes to the front (spec:
/// a crash while the window is in the background).
///
/// * `pid` - the process that owns the window, PenDevo itself.
///
/// Returns whether a window was found.
pub fn flash_window(pid: u32) -> bool {
    let pids = [pid];
    let mut search = WindowSearch {
        pids: &pids,
        found: std::ptr::null_mut(),
    };
    // SAFETY: the callback only reads and writes `search`, which lives until the call returns.
    unsafe { EnumWindows(Some(match_window), &raw mut search as LPARAM) };
    if search.found.is_null() {
        return false;
    }
    let info = FLASHWINFO {
        cbSize: size_of_u32::<FLASHWINFO>(),
        hwnd: search.found,
        dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: `info` is a filled FLASHWINFO that lives for the call.
    unsafe { FlashWindowEx(&raw const info) };
    true
}

/// Called once when Windows logs off or shuts down; it returns when the services stopped.
pub type SessionEndCallback = Box<dyn Fn() + Send + Sync>;

/// The callback of the session-end window; set once by [`watch_session_end`].
static SESSION_END: std::sync::OnceLock<SessionEndCallback> = std::sync::OnceLock::new();

/// The session-end window's procedure. `WM_QUERYENDSESSION` asks Windows to wait with a
/// reason the user sees; `WM_ENDSESSION` runs the callback before Windows goes on.
unsafe extern "system" fn session_window(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_QUERYENDSESSION => {
            let reason = to_wide_null(OsStr::new(
                "PenDevo is stopping its services (MySQL shuts down cleanly).",
            ));
            // SAFETY: `window` is this thread's window and `reason` lives for the call.
            unsafe { ShutdownBlockReasonCreate(window, reason.as_ptr()) };
            1
        }
        WM_ENDSESSION => {
            if wparam != 0
                && let Some(callback) = SESSION_END.get()
            {
                callback();
            }
            // SAFETY: `window` is this thread's window.
            unsafe { ShutdownBlockReasonDestroy(window) };
            0
        }
        // SAFETY: the arguments are the ones Windows passed in.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Calls `callback` when Windows logs off or shuts down (spec: "Handle `WM_QUERYENDSESSION`
/// / session end: stop MySQL gracefully"). A hidden top-level window on its own thread
/// receives the messages; message-only windows do not get them. Call it once.
///
/// * `callback` - stops the services; Windows waits until it returns.
///
/// Returns an error when the window cannot be created.
pub fn watch_session_end(callback: SessionEndCallback) -> io::Result<()> {
    if SESSION_END.set(callback).is_err() {
        return Ok(());
    }
    let (ready, created) = std::sync::mpsc::channel::<io::Result<()>>();
    std::thread::Builder::new()
        .name("pendevo-session-end".to_owned())
        .spawn(move || {
            let class = to_wide_null(OsStr::new("PenDevoSessionEnd"));
            // SAFETY: a null name returns this program's module handle.
            let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
            // SAFETY: WNDCLASSW is plain data for which all-zero bytes are a valid value.
            let mut description: WNDCLASSW = unsafe { std::mem::zeroed() };
            description.lpfnWndProc = Some(session_window);
            description.hInstance = instance;
            description.lpszClassName = class.as_ptr();
            // SAFETY: `description` is filled and `class` outlives the window.
            if unsafe { RegisterClassW(&raw const description) } == 0 {
                let _ = ready.send(Err(io::Error::last_os_error()));
                return;
            }
            // SAFETY: the class was registered above; no parent, menu or parameter.
            let window = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    class.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                )
            };
            if window.is_null() {
                let _ = ready.send(Err(io::Error::last_os_error()));
                return;
            }
            let _ = ready.send(Ok(()));
            // SAFETY: MSG is plain data for which all-zero bytes are a valid value.
            let mut message: MSG = unsafe { std::mem::zeroed() };
            // SAFETY: `message` is writable; the loop ends when GetMessageW returns 0 or -1.
            while unsafe { GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) } > 0 {
                // SAFETY: `message` came from GetMessageW.
                unsafe { TranslateMessage(&raw const message) };
                // SAFETY: as above.
                unsafe { DispatchMessageW(&raw const message) };
            }
        })?;
    match created.recv() {
        Ok(result) => result,
        Err(_) => Err(io::Error::other("the session-end thread ended early")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_accepts_the_power_registration() {
        watch_power(Box::new(|_| {})).unwrap();
    }
}
