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
//! Every `unsafe` block in PenDevo lives in this file and carries a `// SAFETY:` comment.

use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::mem::size_of;
use std::net::Ipv6Addr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER,
    ERROR_PIPE_CONNECTED, FILETIME, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    HANDLE_FLAG_INHERIT, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, LocalFree, NO_ERROR,
    SYSTEMTIME, SetHandleInformation, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptHashData, CERT_CONTEXT, CERT_STORE_ADD_USE_EXISTING,
    CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W, CERT_STORE_READONLY_FLAG,
    CERT_SYSTEM_STORE_CURRENT_USER, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    CertAddEncodedCertificateToStore, CertCloseStore, CertDeleteCertificateFromStore,
    CertDuplicateCertificateContext, CertEnumCertificatesInStore, CertFreeCertificateContext,
    CertOpenStore, CryptProtectData, CryptUnprotectData, HCERTSTORE, PKCS_7_ASN_ENCODING,
    X509_ASN_ENCODING,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    SECURITY_IDENTIFICATION, SYNCHRONIZE,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, CreatePipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe,
};
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
    KEY_SET_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND,
    RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegCloseKey,
    RegDeleteValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateMutexW, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
    GetExitCodeProcess, GetProcessHandleCount, GetProcessTimes, INFINITE,
    InitializeProcThreadAttributeList, OpenProcess, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOZONECHECKS, SHELLEXECUTEINFOW, ShellExecuteExW,
    ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DEVICE_NOTIFY_CALLBACK, EnumWindows, FLASHW_ALL,
    FLASHW_TIMERNOFG, FLASHWINFO, FlashWindowEx, GetWindowThreadProcessId, IDOK, IsIconic,
    IsWindowVisible, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND, MessageBoxW,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, SW_RESTORE, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    TranslateMessage, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows_sys::core::BOOL;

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

/// A Job Object that holds one service's whole process tree.
///
/// Created with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: when the last handle closes (the
/// value is dropped, or PenDevo exits or crashes), Windows kills every process in it.
/// Breakaway is never allowed and the handle is never inheritable or duplicated, so no
/// child can keep the job alive.
#[derive(Debug)]
pub struct Job {
    handle: OwnedHandle,
}

impl Job {
    /// Creates a new, empty job that kills its processes when its handle closes.
    ///
    /// Returns the job, or the OS error from `CreateJobObjectW` or `SetInformationJobObject`.
    pub fn new() -> io::Result<Job> {
        // SAFETY: null security attributes give a non-inheritable handle; a null name makes
        // an anonymous job. Both are valid arguments.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        let handle = OwnedHandle::from_raw(raw)?;

        // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        // Only kill-on-close. No breakaway flags and no process-count limits: Apache, Nginx,
        // php-cgi, npm and Composer all need grandchildren, which join the job by themselves.
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

        // SAFETY: `handle` is a valid job handle, and the pointer and size describe `limits`,
        // which lives until the call returns.
        let ok = unsafe {
            SetInformationJobObject(
                handle.raw(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Job { handle })
    }

    /// Creates a job without kill-on-close, for terminals the user opens: they keep running
    /// when PenDevo closes, like any window the user started.
    ///
    /// Returns the job, or the OS error from `CreateJobObjectW`.
    pub fn new_lasting() -> io::Result<Job> {
        // SAFETY: null security attributes give a non-inheritable handle; a null name makes
        // an anonymous job. Both are valid arguments.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        let handle = OwnedHandle::from_raw(raw)?;
        Ok(Job { handle })
    }

    /// Kills every process in the job.
    ///
    /// * `exit_code` - the exit code the killed processes report.
    ///
    /// Returns `Ok(())` once Windows accepted the request; processes may take a moment to exit.
    pub fn terminate(&self, exit_code: u32) -> io::Result<()> {
        // SAFETY: the handle is a valid job handle owned by `self`.
        let ok = unsafe { TerminateJobObject(self.handle.raw(), exit_code) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Adds a running process to this job (re-attach after an earlier session). Its
    /// children started from now on join the job by themselves; existing children must be
    /// added one by one.
    ///
    /// * `pid` - the process.
    ///
    /// Returns `Ok(())` once the process is in the job, or the OS error (the process ended,
    /// or access is denied).
    pub fn add_process(&self, pid: u32) -> io::Result<()> {
        // SAFETY: OpenProcess has no pointer arguments; a failure returns null, which
        // `from_raw` turns into an error.
        let raw = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        let process = OwnedHandle::from_raw(raw)?;
        // SAFETY: both handles are valid; the process handle has SET_QUOTA and TERMINATE
        // access, which AssignProcessToJobObject needs.
        let ok = unsafe { AssignProcessToJobObject(self.handle.raw(), process.raw()) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Returns how many processes in the job are still running.
    pub fn active_process_count(&self) -> io::Result<u32> {
        // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is a valid job handle, and the pointer and size describe `info`.
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle.raw(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast::<c_void>(),
                size_of_u32::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>(),
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.ActiveProcesses)
    }

    /// Waits until no process in the job is running.
    ///
    /// * `timeout` - how long to wait at most.
    ///
    /// Returns `true` when the job became empty, `false` when the timeout passed first.
    pub fn wait_until_empty(&self, timeout: Duration) -> io::Result<bool> {
        let started = Instant::now();
        loop {
            if self.active_process_count()? == 0 {
                return Ok(true);
            }
            if started.elapsed() >= timeout {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// How the program and its arguments are put on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandLine {
    /// Each argument is quoted with the rules of the Microsoft C runtime, so the child
    /// sees exactly these strings in its `argv`.
    Arguments(Vec<OsString>),
    /// Appended after the quoted program as written, without any re-escaping. Used for
    /// `cmd.exe /D /S /C "<line>"`, whose quoting rules differ from the C runtime's.
    Raw(OsString),
}

/// Where the child's console goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// No console window (`CREATE_NO_WINDOW`); stdout and stderr go to the log file.
    Hidden,
    /// A new console window of its own (`CREATE_NEW_CONSOLE`), for Terminal window mode.
    NewConsole,
}

/// Everything needed to start one process.
#[derive(Debug)]
pub struct SpawnRequest<'a> {
    /// Full path of the executable. It is never searched for on `PATH`.
    pub program: PathBuf,
    /// Arguments after the program.
    pub command_line: CommandLine,
    /// Working directory of the child.
    pub working_dir: PathBuf,
    /// The child's complete environment. Nothing from PenDevo's own environment is added.
    pub environment: Vec<(OsString, OsString)>,
    /// File that receives stdout and stderr, opened for append. Required for `Window::Hidden`;
    /// ignored for `Window::NewConsole`, whose output goes to its window.
    pub output_log: Option<PathBuf>,
    /// The job the child is created in.
    pub job: &'a Job,
    /// Whether the child gets a console window.
    pub window: Window,
}

/// A process started by [`spawn`]. Dropping it closes PenDevo's handle but does not stop
/// the process; the process stops when its job is terminated or closed.
#[derive(Debug)]
pub struct ChildProcess {
    process: OwnedHandle,
    pid: u32,
}

impl ChildProcess {
    /// Returns the process ID.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Blocks until the process exits.
    ///
    /// * `timeout` - how long to wait; `None` waits forever.
    ///
    /// Returns `Some(exit_code)` when the process exited, `None` when the timeout passed first.
    pub fn wait(&self, timeout: Option<Duration>) -> io::Result<Option<u32>> {
        let milliseconds = match timeout {
            Some(duration) => u32::try_from(duration.as_millis()).unwrap_or(INFINITE - 1),
            None => INFINITE,
        };
        // SAFETY: the handle is a valid process handle owned by `self`.
        let result = unsafe { WaitForSingleObject(self.process.raw(), milliseconds) };
        if result == WAIT_OBJECT_0 {
            return self.exit_code().map(Some);
        }
        if result == WAIT_TIMEOUT {
            return Ok(None);
        }
        if result == WAIT_FAILED {
            return Err(io::Error::last_os_error());
        }
        Err(io::Error::other(format!(
            "WaitForSingleObject returned unexpected value {result}"
        )))
    }

    /// Returns the exit code that Windows reports for the process. Only meaningful after
    /// [`ChildProcess::wait`] has seen the exit; a running process reports 259 (`STILL_ACTIVE`).
    fn exit_code(&self) -> io::Result<u32> {
        let mut code: u32 = 0;
        // SAFETY: the handle is a valid process handle and `code` is a valid out pointer.
        let ok = unsafe { GetExitCodeProcess(self.process.raw(), &raw mut code) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(code)
    }
}

/// Starts a process inside a job, following every rule of "Process creation on Windows".
///
/// * `request` - the program, its arguments, environment, working directory, log file and job.
///
/// Returns the started process, or the OS error that stopped it (missing program, bad
/// working directory, log file that cannot be opened).
pub fn spawn(request: &SpawnRequest) -> io::Result<ChildProcess> {
    spawn_with_stdin(request, None)
}

/// Starts a hidden process like [`spawn`], with its stdin connected to a pipe that PenDevo
/// writes (an SQL import streamed into the `mysql` client).
///
/// * `request` - the program, its arguments, environment, working directory, log file and job.
///
/// Returns the started process and the pipe's write end. Dropping the write end ends the
/// child's input; writing fails once the child has exited.
pub fn spawn_with_input(request: &SpawnRequest) -> io::Result<(ChildProcess, std::fs::File)> {
    if request.window != Window::Hidden {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "only a hidden process can read its input from PenDevo",
        ));
    }
    let mut read: HANDLE = null_mut();
    let mut write: HANDLE = null_mut();
    // SAFETY: both out pointers are valid; null security attributes give handles that are
    // not inheritable. The read end is made inheritable in `spawn_with_stdin`.
    let ok = unsafe { CreatePipe(&raw mut read, &raw mut write, null(), 1024 * 1024) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let read = OwnedHandle::from_raw(read)?;
    // SAFETY: `write` is a valid pipe handle that nothing else owns; the File takes it over
    // and closes it once.
    let write = unsafe {
        <std::fs::File as std::os::windows::io::FromRawHandle>::from_raw_handle(write.cast())
    };
    let child = spawn_with_stdin(request, Some(read))?;
    Ok((child, write))
}

/// Starts a process; see [`spawn`].
///
/// * `request` - what to start.
/// * `piped_stdin` - the read end of a pipe for stdin, or `None` for the null device.
fn spawn_with_stdin(
    request: &SpawnRequest,
    piped_stdin: Option<OwnedHandle>,
) -> io::Result<ChildProcess> {
    // Handles the child inherits. They are opened non-inheritable and switched to inheritable
    // only here; the handle list below makes sure no other child spawned at the same moment
    // picks them up. They close when this function returns.
    let mut std_handles: Option<(OwnedHandle, OwnedHandle)> = None;
    if request.window == Window::Hidden {
        let log_path = match &request.output_log {
            Some(path) => path,
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a hidden process needs an output log file",
                ));
            }
        };
        let log = open_log_for_append(log_path)?;
        let stdin = match piped_stdin {
            Some(handle) => handle,
            None => open_null_device()?,
        };
        make_inheritable(&log)?;
        make_inheritable(&stdin)?;
        std_handles = Some((stdin, log));
    }

    let mut inherited: Vec<HANDLE> = Vec::new();
    if let Some((stdin, log)) = &std_handles {
        // stdout and stderr share the log handle; the list must not hold a handle twice.
        inherited.push(stdin.raw());
        inherited.push(log.raw());
    }
    let jobs: [HANDLE; 1] = [request.job.handle.raw()];

    let attribute_count = if inherited.is_empty() { 1 } else { 2 };
    let mut attributes = AttributeList::new(attribute_count)?;
    attributes.set(
        PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
        jobs.as_ptr().cast::<c_void>(),
        size_of::<HANDLE>() * jobs.len(),
    )?;
    if !inherited.is_empty() {
        attributes.set(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            inherited.as_ptr().cast::<c_void>(),
            size_of::<HANDLE>() * inherited.len(),
        )?;
    }

    // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of_u32::<STARTUPINFOEXW>();
    startup.lpAttributeList = attributes.as_raw();
    if let Some((stdin, log)) = &std_handles {
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = stdin.raw();
        startup.StartupInfo.hStdOutput = log.raw();
        startup.StartupInfo.hStdError = log.raw();
    }

    let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
    match request.window {
        Window::Hidden => flags |= CREATE_NO_WINDOW,
        Window::NewConsole => flags |= CREATE_NEW_CONSOLE,
    }
    let inherit_handles: i32 = if inherited.is_empty() { 0 } else { 1 };

    let application = to_wide_null(request.program.as_os_str());
    let mut command_line =
        to_wide_null(&build_command_line(&request.program, &request.command_line));
    let environment = build_environment_block(&request.environment);
    let working_dir = to_wide_null(request.working_dir.as_os_str());

    // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
    let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer refers to a buffer owned by this function that outlives the call:
    // null-terminated UTF-16 strings, a writable command line (CreateProcessW may modify it),
    // a double-null-terminated UTF-16 environment block (CREATE_UNICODE_ENVIRONMENT), and a
    // STARTUPINFOEXW whose attribute list and the arrays it points to are still alive.
    let ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            inherit_handles,
            flags,
            environment.as_ptr().cast::<c_void>(),
            working_dir.as_ptr(),
            (&raw const startup).cast(),
            &raw mut info,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    // The thread handle is never used; close it right away so it cannot leak.
    let _thread = OwnedHandle::from_raw(info.hThread)?;
    let process = OwnedHandle::from_raw(info.hProcess)?;
    Ok(ChildProcess {
        process,
        pid: info.dwProcessId,
    })
}

/// Where the input and output of a program run in this process's console go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleOutput<'a> {
    /// This process's own stdin, stdout and stderr: the console the command was typed in, or
    /// the pipes of the tool that started the command.
    Inherit,
    /// No input, and stdout and stderr appended to this file (tests).
    File(&'a Path),
}

/// Everything needed to run one program in this process's console.
#[derive(Debug)]
pub struct ConsoleRequest<'a> {
    /// Full path of the executable. It is never searched for on `PATH`.
    pub program: PathBuf,
    /// Arguments after the program.
    pub command_line: CommandLine,
    /// Working directory of the child.
    pub working_dir: PathBuf,
    /// The child's complete environment. Nothing from this process's environment is added.
    pub environment: Vec<(OsString, OsString)>,
    /// Where its input and output go.
    pub output: ConsoleOutput<'a>,
}

/// Runs a program in this process's console and waits for it to end (`pendevo exec`,
/// roadmap 22.3). The program reads and writes this process's own stdin, stdout and stderr,
/// so interactive tools work, and Ctrl+C reaches it: this process ignores Ctrl+C until the
/// program has ended. The program runs in a Job Object of its own, so it ends with this
/// process when the console is closed.
///
/// * `request` - the program, its arguments, environment, working directory and output.
///
/// Returns the program's exit code, or the OS error that stopped it from starting.
pub fn run_in_console(request: &ConsoleRequest) -> io::Result<u32> {
    use windows_sys::Win32::System::Console::{
        STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
    };

    // The handles the child gets as stdin, stdout and stderr, all inheritable; `owned` closes
    // them when this function returns.
    let mut owned: Vec<OwnedHandle> = Vec::new();
    let mut standard: [HANDLE; 3] = [null_mut(); 3];
    match request.output {
        ConsoleOutput::Inherit => {
            for (slot, which) in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
                .into_iter()
                .enumerate()
            {
                if let Some(copy) = inheritable_std_handle(which)? {
                    standard[slot] = copy.raw();
                    owned.push(copy);
                }
            }
        }
        ConsoleOutput::File(path) => {
            let input = open_null_device()?;
            let log = open_log_for_append(path)?;
            make_inheritable(&input)?;
            make_inheritable(&log)?;
            standard = [input.raw(), log.raw(), log.raw()];
            owned.push(input);
            owned.push(log);
        }
    }
    let mut inherited: Vec<HANDLE> = Vec::new();
    for handle in standard {
        if !handle.is_null() && !inherited.contains(&handle) {
            inherited.push(handle);
        }
    }

    let job = Job::new()?;
    let jobs: [HANDLE; 1] = [job.handle.raw()];
    let attribute_count = if inherited.is_empty() { 1 } else { 2 };
    let mut attributes = AttributeList::new(attribute_count)?;
    attributes.set(
        PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
        jobs.as_ptr().cast::<c_void>(),
        size_of::<HANDLE>() * jobs.len(),
    )?;
    if !inherited.is_empty() {
        attributes.set(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            inherited.as_ptr().cast::<c_void>(),
            size_of::<HANDLE>() * inherited.len(),
        )?;
    }

    // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of_u32::<STARTUPINFOEXW>();
    startup.lpAttributeList = attributes.as_raw();
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = standard[0];
    startup.StartupInfo.hStdOutput = standard[1];
    startup.StartupInfo.hStdError = standard[2];

    let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
    // Without a console of this process's own (or for a file), a console program would
    // otherwise open a window of its own.
    if request.output != ConsoleOutput::Inherit || !has_console() {
        flags |= CREATE_NO_WINDOW;
    }
    let inherit_handles: i32 = if inherited.is_empty() { 0 } else { 1 };

    let application = to_wide_null(request.program.as_os_str());
    let mut command_line =
        to_wide_null(&build_command_line(&request.program, &request.command_line));
    let environment = build_environment_block(&request.environment);
    let working_dir = to_wide_null(request.working_dir.as_os_str());

    // Ctrl+C goes to every process of the console; this one keeps waiting and lets the
    // program decide. The handler is installed before the program starts, so no Ctrl+C in
    // between ends this process alone.
    // SAFETY: `ignore_ctrl_c` is a valid handler for the whole life of the process.
    let handler_set = unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl_c), 1) } != 0;

    // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
    let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer refers to a buffer owned by this function that outlives the call:
    // null-terminated UTF-16 strings, a writable command line (CreateProcessW may modify it),
    // a double-null-terminated UTF-16 environment block (CREATE_UNICODE_ENVIRONMENT), and a
    // STARTUPINFOEXW whose attribute list and the arrays it points to are still alive.
    let ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            inherit_handles,
            flags,
            environment.as_ptr().cast::<c_void>(),
            working_dir.as_ptr(),
            (&raw const startup).cast(),
            &raw mut info,
        )
    };
    let outcome = if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        // The thread handle is never used; close it right away so it cannot leak.
        let thread = OwnedHandle::from_raw(info.hThread);
        let process = OwnedHandle::from_raw(info.hProcess);
        drop(thread);
        process.and_then(|process| {
            let child = ChildProcess {
                process,
                pid: info.dwProcessId,
            };
            child
                .wait(None)?
                .ok_or_else(|| io::Error::other("the program did not end"))
        })
    };
    if handler_set {
        // SAFETY: removes the handler added above; the routine stays valid.
        unsafe {
            SetConsoleCtrlHandler(Some(ignore_ctrl_c), 0);
        }
    }
    drop(owned);
    outcome
}

/// Returns an inheritable copy of one of this process's standard handles.
///
/// * `which` - `STD_INPUT_HANDLE`, `STD_OUTPUT_HANDLE` or `STD_ERROR_HANDLE`.
///
/// Returns the copy, `None` when this process has no such handle, or the OS error.
fn inheritable_std_handle(
    which: windows_sys::Win32::System::Console::STD_HANDLE,
) -> io::Result<Option<OwnedHandle>> {
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle};
    use windows_sys::Win32::System::Console::GetStdHandle;

    // SAFETY: plain call; the handle it returns stays owned by this process.
    let raw = unsafe { GetStdHandle(which) };
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Ok(None);
    }
    let mut copy: HANDLE = null_mut();
    // SAFETY: plain call; the pseudo handle it returns needs no closing.
    let this_process = unsafe { GetCurrentProcess() };
    // SAFETY: `raw` is a valid handle of this process, `copy` a valid place for the new
    // handle; both processes are this one.
    let ok = unsafe {
        DuplicateHandle(
            this_process,
            raw,
            this_process,
            &raw mut copy,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    OwnedHandle::from_raw(copy).map(Some)
}

/// Returns whether this process has a console (with or without a window).
fn has_console() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleCP;
    // SAFETY: plain call without arguments; it returns 0 when there is no console.
    unsafe { GetConsoleCP() != 0 }
}

/// The console handler of [`run_in_console`]: Ctrl+C and Ctrl+Break are left to the program
/// that runs, so this process keeps waiting for it.
///
/// * `event` - the console event.
///
/// Returns TRUE for Ctrl+C and Ctrl+Break (handled), FALSE for the rest (closing the console,
/// logging off), which end this process as usual.
unsafe extern "system" fn ignore_ctrl_c(event: u32) -> BOOL {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    BOOL::from(event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT)
}

/// The exit code [`exit_on_ctrl_c`] ends this process with.
static CTRL_C_EXIT_CODE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Makes Ctrl+C and Ctrl+Break end this process with an exit code of its choice instead of
/// Windows' "terminated by Ctrl+C", for a command that follows output until the user stops it
/// (`pendevo logs -f`).
///
/// * `code` - the exit code, such as 0.
///
/// Returns the OS error when the handler cannot be installed.
pub fn exit_on_ctrl_c(code: i32) -> io::Result<()> {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    CTRL_C_EXIT_CODE.store(code, std::sync::atomic::Ordering::SeqCst);
    // SAFETY: `exit_after_ctrl_c` is a valid handler for the whole life of the process.
    let ok = unsafe { SetConsoleCtrlHandler(Some(exit_after_ctrl_c), 1) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The console handler of [`exit_on_ctrl_c`].
///
/// * `event` - the console event.
///
/// Ends the process on Ctrl+C and Ctrl+Break; returns FALSE for the rest, which end it as
/// usual.
unsafe extern "system" fn exit_after_ctrl_c(event: u32) -> BOOL {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
        std::process::exit(CTRL_C_EXIT_CODE.load(std::sync::atomic::Ordering::SeqCst));
    }
    0
}

/// Starts a program on its own, the way Explorer starts it: with the user's own environment
/// (not the caller's), no console window and no inherited handles, and outside the caller's
/// Job Object when Windows allows it, so it keeps running after the caller has ended. The
/// `pendevo` command opens the app in the tray this way (roadmap 22.2).
///
/// When the caller's job does not allow a process to leave it, the program starts inside that
/// job; it then ends when that job is closed (for example when the terminal that holds the
/// job closes).
///
/// * `program` - full path of the executable; its folder becomes the working directory.
/// * `arguments` - the arguments after the program.
///
/// Returns the started process, or the OS error that stopped it.
pub fn start_on_its_own(program: &Path, arguments: &[OsString]) -> io::Result<ChildProcess> {
    use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
    use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, STARTUPINFOW};

    let environment = UserEnvironment::new().ok();
    let environment_pointer = match &environment {
        Some(block) => block.pointer.cast_const(),
        // Without the user's own environment block the program gets the caller's.
        None => null(),
    };
    let application = to_wide_null(program.as_os_str());
    let working_dir = match program.parent() {
        Some(folder) => to_wide_null(folder.as_os_str()),
        None => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the program has no folder",
            ));
        }
    };
    let line = build_command_line(program, &CommandLine::Arguments(arguments.to_vec()));
    let base_flags = CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW;
    let mut last_error = io::Error::other("the program was not started");
    for flags in [base_flags | CREATE_BREAKAWAY_FROM_JOB, base_flags] {
        let mut command_line = to_wide_null(&line);
        // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
        let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
        startup.cb = size_of_u32::<STARTUPINFOW>();
        // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: every pointer refers to a buffer that outlives the call: null-terminated
        // UTF-16 strings, a writable command line, the user's environment block (or null for
        // the caller's) and a STARTUPINFOW with its size set. No handles are inherited.
        let ok = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command_line.as_mut_ptr(),
                null(),
                null(),
                0,
                flags,
                environment_pointer,
                working_dir.as_ptr(),
                &raw const startup,
                &raw mut info,
            )
        };
        if ok != 0 {
            // The thread handle is never used; close it right away so it cannot leak.
            let _thread = OwnedHandle::from_raw(info.hThread)?;
            let process = OwnedHandle::from_raw(info.hProcess)?;
            return Ok(ChildProcess {
                process,
                pid: info.dwProcessId,
            });
        }
        last_error = io::Error::last_os_error();
        // Access denied with the breakaway flag: the caller's job keeps its processes, so
        // the second round starts the program inside it.
        if last_error.raw_os_error() != Some(ERROR_ACCESS_DENIED.cast_signed()) {
            break;
        }
    }
    Err(last_error)
}

/// The current user's own environment block, as Explorer gives it to the programs it starts.
struct UserEnvironment {
    pointer: *mut c_void,
}

impl UserEnvironment {
    /// Builds the block from the user's settings (`CreateEnvironmentBlock`).
    ///
    /// Returns the block, or the OS error when the token or the block cannot be read.
    fn new() -> io::Result<UserEnvironment> {
        use windows_sys::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE};
        use windows_sys::Win32::System::Environment::CreateEnvironmentBlock;

        let mut raw_token: HANDLE = null_mut();
        // SAFETY: plain call; the pseudo handle it returns needs no closing.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: `process` is this process; `raw_token` is a valid place for the new handle.
        let opened = unsafe {
            OpenProcessToken(
                process,
                TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE,
                &raw mut raw_token,
            )
        };
        if opened == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw(raw_token)?;
        let mut pointer: *mut c_void = null_mut();
        // SAFETY: `pointer` receives a block that Windows allocates; the token is valid with
        // the access the call needs. FALSE: nothing of this process's environment is added.
        let built = unsafe { CreateEnvironmentBlock(&raw mut pointer, token.raw(), 0) };
        if built == 0 || pointer.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(UserEnvironment { pointer })
    }
}

impl Drop for UserEnvironment {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Environment::DestroyEnvironmentBlock;
        // SAFETY: the block came from CreateEnvironmentBlock and is freed exactly once here.
        unsafe {
            DestroyEnvironmentBlock(self.pointer.cast_const());
        }
    }
}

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

/// A `PROC_THREAD_ATTRIBUTE_LIST` with its backing memory. Deleted on drop.
struct AttributeList {
    // usize elements keep the buffer pointer-aligned, as the API expects.
    buffer: Vec<usize>,
}

impl AttributeList {
    /// Allocates and initializes a list with room for `count` attributes.
    fn new(count: u32) -> io::Result<AttributeList> {
        let mut size_in_bytes: usize = 0;
        // SAFETY: a null list asks only for the required size, written to `size_in_bytes`.
        // This call is documented to fail with ERROR_INSUFFICIENT_BUFFER, which is expected.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &raw mut size_in_bytes);
        }
        if size_in_bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let words = size_in_bytes.div_ceil(size_of::<usize>());
        let mut buffer: Vec<usize> = vec![0; words];
        // SAFETY: the buffer is at least `size_in_bytes` long and pointer-aligned.
        let ok = unsafe {
            InitializeProcThreadAttributeList(
                buffer.as_mut_ptr().cast(),
                count,
                0,
                &raw mut size_in_bytes,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(AttributeList { buffer })
    }

    /// Adds one attribute.
    ///
    /// * `attribute` - the `PROC_THREAD_ATTRIBUTE_*` identifier.
    /// * `value` - pointer to the attribute's data; it must stay valid until the process is created.
    /// * `size` - size of that data in bytes.
    fn set(&mut self, attribute: usize, value: *const c_void, size: usize) -> io::Result<()> {
        // SAFETY: the list was initialized in `new`; the caller keeps `value` alive and
        // `size` describes it.
        let ok = unsafe {
            UpdateProcThreadAttribute(self.as_raw(), 0, attribute, value, size, null_mut(), null())
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Returns the raw list pointer for `STARTUPINFOEXW`.
    fn as_raw(&mut self) -> *mut c_void {
        self.buffer.as_mut_ptr().cast()
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        // SAFETY: the list was initialized in `new` and is deleted exactly once.
        unsafe {
            DeleteProcThreadAttributeList(self.as_raw());
        }
    }
}

/// Opens (or creates) a log file for appending. Other programs may read, write, rename or
/// delete it while it is open, so editors can follow it and rotation never fails.
fn open_log_for_append(path: &Path) -> io::Result<OwnedHandle> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let wide = to_wide_null(path.as_os_str());
    // SAFETY: `wide` is a null-terminated UTF-16 path; null security attributes give a
    // non-inheritable handle.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_APPEND_DATA | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    OwnedHandle::from_raw(raw)
}

/// Opens the `NUL` device for reading, used as the stdin of background processes so a
/// command that asks for input gets end-of-file instead of hanging.
fn open_null_device() -> io::Result<OwnedHandle> {
    let wide = to_wide_null(OsStr::new("NUL"));
    // SAFETY: `wide` is a null-terminated UTF-16 device name; null security attributes give
    // a non-inheritable handle.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    OwnedHandle::from_raw(raw)
}

/// Marks a handle as inheritable, so it can be listed in `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.
fn make_inheritable(handle: &OwnedHandle) -> io::Result<()> {
    // SAFETY: the handle is valid and owned by the caller.
    let ok =
        unsafe { SetHandleInformation(handle.raw(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Returns the size of `T` as the `u32` that Win32 structure-size fields expect.
fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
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

/// Converts a string to null-terminated UTF-16.
fn to_wide_null(text: &OsStr) -> Vec<u16> {
    let mut wide: Vec<u16> = text.encode_wide().collect();
    wide.push(0);
    wide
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

/// Builds the full command line: the quoted program followed by its arguments.
///
/// * `program` - the executable path, always quoted as the first token.
/// * `command_line` - the arguments, quoted per argument or appended raw.
///
/// Returns the command line text without a terminating null.
pub fn build_command_line(program: &Path, command_line: &CommandLine) -> OsString {
    let mut text = OsString::new();
    // A path cannot contain a double quote, so plain quoting is always correct here.
    text.push("\"");
    text.push(program.as_os_str());
    text.push("\"");
    match command_line {
        CommandLine::Arguments(arguments) => {
            for argument in arguments {
                text.push(" ");
                text.push(quote_argument(argument));
            }
        }
        CommandLine::Raw(raw) => {
            if !raw.is_empty() {
                text.push(" ");
                text.push(raw);
            }
        }
    }
    text
}

/// Quotes one argument so the Microsoft C runtime parses it back to the same string.
///
/// * `argument` - the argument as the child should see it.
///
/// Returns the argument unchanged when it needs no quoting, otherwise wrapped in double quotes
/// with backslashes and quotes escaped.
pub fn quote_argument(argument: &OsStr) -> OsString {
    let units: Vec<u16> = argument.encode_wide().collect();
    let space = u16::from(b' ');
    let tab = u16::from(b'\t');
    let newline = u16::from(b'\n');
    let vertical_tab = 0x0b;
    let quote = u16::from(b'"');
    let backslash = u16::from(b'\\');

    let mut needs_quotes = units.is_empty();
    for unit in &units {
        if *unit == space
            || *unit == tab
            || *unit == newline
            || *unit == vertical_tab
            || *unit == quote
        {
            needs_quotes = true;
        }
    }
    if !needs_quotes {
        return argument.to_os_string();
    }

    let mut quoted: Vec<u16> = vec![quote];
    let mut pending_backslashes = 0;
    for unit in &units {
        if *unit == backslash {
            pending_backslashes += 1;
            continue;
        }
        if *unit == quote {
            // Backslashes before a quote are doubled, and the quote itself is escaped.
            for _ in 0..(pending_backslashes * 2 + 1) {
                quoted.push(backslash);
            }
        } else {
            for _ in 0..pending_backslashes {
                quoted.push(backslash);
            }
        }
        pending_backslashes = 0;
        quoted.push(*unit);
    }
    // Backslashes before the closing quote are doubled so they do not escape it.
    for _ in 0..(pending_backslashes * 2) {
        quoted.push(backslash);
    }
    quoted.push(quote);

    use std::os::windows::ffi::OsStringExt;
    OsString::from_wide(&quoted)
}

/// Builds a Unicode environment block: `NAME=value` entries sorted by name (case-insensitive,
/// as Windows expects), each null-terminated, with one extra null at the end.
///
/// * `variables` - the complete environment of the child. A later entry with the same name
///   (case-insensitive) replaces an earlier one.
///
/// Returns the block as UTF-16 code units.
pub fn build_environment_block(variables: &[(OsString, OsString)]) -> Vec<u16> {
    let mut entries: Vec<(String, &OsString, &OsString)> = Vec::new();
    for (name, value) in variables {
        let sort_key = name.to_string_lossy().to_uppercase();
        let mut replaced = false;
        for entry in entries.iter_mut() {
            if entry.0 == sort_key {
                entry.1 = name;
                entry.2 = value;
                replaced = true;
            }
        }
        if !replaced {
            entries.push((sort_key, name, value));
        }
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));

    let mut block: Vec<u16> = Vec::new();
    for (_, name, value) in entries {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    // An empty block still needs two nulls; otherwise one extra null ends the list.
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// Lists the TCP ports something listens on, on any local address (127.0.0.1, 0.0.0.0, [::],
/// a network card), for IPv4 and IPv6. Reading the table opens no socket, so unlike a test
/// bind on all addresses it never makes Windows Firewall ask about PenDevo.
///
/// Returns the ports, or the error of the IP Helper call.
pub fn listening_tcp_ports() -> io::Result<std::collections::BTreeSet<u16>> {
    let mut ports = std::collections::BTreeSet::new();
    for listener in tcp_listeners()? {
        ports.insert(listener.port);
    }
    Ok(ports)
}

/// A listening TCP socket and the process that owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listener {
    pub port: u16,
    pub pid: u32,
}

/// Lists the listening TCP sockets with their owning process, for IPv4 and IPv6
/// (`GetExtendedTcpTable` with `TCP_TABLE_OWNER_PID_LISTENER`). Only reads.
///
/// Returns the sockets, or the error of the IP Helper call.
pub fn tcp_listeners() -> io::Result<Vec<Listener>> {
    let mut listeners = Vec::new();
    for found in addressed_tcp_listeners()? {
        listeners.push(found.listener);
    }
    Ok(listeners)
}

/// Which addresses a listening socket accepts connections on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenAddress {
    /// Any IPv4 address (127.0.0.1, 0.0.0.0 or a network card).
    Ipv4,
    /// [::1] only.
    Ipv6Loopback,
    /// Another IPv6 address, such as [::], which may also take IPv4 connections.
    Ipv6Other,
}

/// A listening TCP socket with the kind of address it listens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddressedListener {
    pub listener: Listener,
    pub address: ListenAddress,
}

/// Lists the listening TCP sockets like [`tcp_listeners`], with the kind of address of each.
///
/// Returns the sockets, or the error of the IP Helper call.
pub fn addressed_tcp_listeners() -> io::Result<Vec<AddressedListener>> {
    let mut listeners = Vec::new();

    let ipv4 = listener_table(AF_INET)?;
    let header = size_of::<u32>();
    let row_size = size_of::<MIB_TCPROW_OWNER_PID>();
    let count = table_entries(&ipv4, header, row_size)?;
    let table = ipv4.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
    // SAFETY: `table` points at the start of the buffer Windows filled, so the field is in
    // bounds; only its address is taken.
    let first_row = unsafe { &raw const (*table).table }.cast::<MIB_TCPROW_OWNER_PID>();
    // SAFETY: the buffer is u32-aligned, holds the table Windows wrote, and `table_entries`
    // checked that `count` rows fit inside it.
    let rows = unsafe { std::slice::from_raw_parts(first_row, count) };
    for row in rows {
        listeners.push(AddressedListener {
            listener: Listener {
                port: port_from_network_order(row.dwLocalPort),
                pid: row.dwOwningPid,
            },
            address: ListenAddress::Ipv4,
        });
    }

    // A machine without IPv6 has no IPv6 table; that is not an error.
    if let Ok(ipv6) = listener_table(AF_INET6) {
        let row_size = size_of::<MIB_TCP6ROW_OWNER_PID>();
        let count = table_entries(&ipv6, header, row_size)?;
        let table = ipv6.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>();
        // SAFETY: as above, for the IPv6 table.
        let first_row = unsafe { &raw const (*table).table }.cast::<MIB_TCP6ROW_OWNER_PID>();
        // SAFETY: as above, for the IPv6 table.
        let rows = unsafe { std::slice::from_raw_parts(first_row, count) };
        for row in rows {
            let address = if row.ucLocalAddr == Ipv6Addr::LOCALHOST.octets() {
                ListenAddress::Ipv6Loopback
            } else {
                ListenAddress::Ipv6Other
            };
            listeners.push(AddressedListener {
                listener: Listener {
                    port: port_from_network_order(row.dwLocalPort),
                    pid: row.dwOwningPid,
                },
                address,
            });
        }
    }
    Ok(listeners)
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

/// Reads a text value (`REG_SZ`) or a list (`REG_MULTI_SZ`) below `HKEY_LOCAL_MACHINE`.
///
/// * `key` - the key path, such as `SYSTEM\\CurrentControlSet\\...`.
/// * `name` - the value name.
/// * `list` - read a `REG_MULTI_SZ` instead of a `REG_SZ`.
///
/// Returns the strings (one for `REG_SZ`), `None` when the key or value does not exist, or the
/// error of any other failure.
pub fn read_machine_strings(key: &str, name: &str, list: bool) -> io::Result<Option<Vec<String>>> {
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_MORE_DATA: u32 = 234;
    let key_wide = to_wide_null(OsStr::new(key));
    let name_wide = to_wide_null(OsStr::new(name));
    let flags = if list {
        RRF_RT_REG_MULTI_SZ
    } else {
        RRF_RT_REG_SZ
    };
    let mut buffer = vec![0u16; 512];
    loop {
        let mut size = u32::try_from(buffer.len() * 2).unwrap_or(u32::MAX);
        // SAFETY: the strings are NUL-terminated and live for the call; the buffer holds `size`
        // bytes and Windows writes at most that many.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key_wide.as_ptr(),
                name_wide.as_ptr(),
                flags,
                std::ptr::null_mut(),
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
        let mut strings = Vec::new();
        for part in buffer[..used].split(|unit| *unit == 0) {
            if !part.is_empty() {
                strings.push(String::from_utf16_lossy(part));
            }
        }
        return Ok(Some(strings));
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
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_MORE_DATA: u32 = 234;
    let (root, key) = match scope {
        PathScope::System => (HKEY_LOCAL_MACHINE, SYSTEM_ENVIRONMENT_KEY),
        PathScope::User => (HKEY_CURRENT_USER, USER_ENVIRONMENT_KEY),
    };
    let key_wide = to_wide_null(OsStr::new(key));
    let name_wide = to_wide_null(OsStr::new("Path"));
    let mut buffer = vec![0u16; 2048];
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
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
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
        let length = buffer[..used]
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(used);
        return Ok(Some(PathValue {
            text: String::from_utf16_lossy(&buffer[..length]),
            expandable: kind == REG_EXPAND_SZ,
        }));
    }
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

/// Reads the table of listening TCP sockets of one address family.
///
/// * `family` - `AF_INET` or `AF_INET6`.
///
/// Returns the raw table in a u32-aligned buffer.
fn listener_table(family: u16) -> io::Result<Vec<u32>> {
    let mut size: u32 = 0;
    let mut buffer: Vec<u32> = Vec::new();
    // The table can grow between the size query and the read, so retry a few times.
    for _ in 0..5 {
        // SAFETY: `buffer` holds at least `size` bytes (none on the first call, when only the
        // size is asked for); Windows writes at most `size` bytes and updates `size`.
        let result = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast::<c_void>(),
                &raw mut size,
                0,
                u32::from(family),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if result == NO_ERROR {
            return Ok(buffer);
        }
        if result != ERROR_INSUFFICIENT_BUFFER {
            return Err(io::Error::from_raw_os_error(result.cast_signed()));
        }
        let words = (size as usize).div_ceil(size_of::<u32>());
        buffer = vec![0; words];
    }
    Err(io::Error::other(
        "the TCP table kept growing while it was read",
    ))
}

/// Reads the row count of a table and checks that the rows fit in the buffer.
///
/// * `buffer` - the table.
/// * `header` - bytes before the first row.
/// * `row_size` - bytes per row.
///
/// Returns the row count.
fn table_entries(buffer: &[u32], header: usize, row_size: usize) -> io::Result<usize> {
    let Some(count) = buffer.first() else {
        return Ok(0);
    };
    let count = *count as usize;
    let needed = header + count * row_size;
    if needed > std::mem::size_of_val(buffer) {
        return Err(io::Error::other(
            "the TCP table is shorter than its row count",
        ));
    }
    Ok(count)
}

/// Turns the port field of a TCP table row (network byte order in the low 16 bits) into a
/// port number.
fn port_from_network_order(field: u32) -> u16 {
    let low = (field & 0xFFFF) as u16;
    u16::from_be(low)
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

/// Opens the current user's trusted root store ("Root"). Adding or removing a certificate there
/// makes Windows ask the user in its own Security Warning dialog; no UAC is needed.
///
/// * `read_only` - open it only to look.
///
/// Returns the store handle, closed with [`close_store`].
fn open_user_root_store(read_only: bool) -> io::Result<HCERTSTORE> {
    let name = to_wide_null(OsStr::new("Root"));
    let mut flags = CERT_SYSTEM_STORE_CURRENT_USER | CERT_STORE_OPEN_EXISTING_FLAG;
    if read_only {
        flags |= CERT_STORE_READONLY_FLAG;
    }
    // SAFETY: the provider is the system store provider, which takes a null-terminated wide
    // store name that outlives the call; no crypt provider handle is passed.
    let store = unsafe {
        CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            0,
            0,
            flags,
            name.as_ptr().cast::<c_void>(),
        )
    };
    if store.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(store)
}

/// Closes a store opened by [`open_user_root_store`].
///
/// * `store` - the handle.
fn close_store(store: HCERTSTORE) {
    // SAFETY: the handle came from CertOpenStore and is closed once.
    unsafe {
        CertCloseStore(store, 0);
    }
}

/// Finds a certificate in a store by its exact DER bytes.
///
/// * `store` - an open store.
/// * `der` - the certificate.
///
/// Returns a context the caller owns (free it, or pass it to `CertDeleteCertificateFromStore`),
/// or null when the store does not hold it.
fn find_encoded(store: HCERTSTORE, der: &[u8]) -> *mut CERT_CONTEXT {
    let mut current: *mut CERT_CONTEXT = null_mut();
    loop {
        // SAFETY: the store is open; passing the previous context frees it, as the API says.
        current = unsafe { CertEnumCertificatesInStore(store, current) };
        if current.is_null() {
            return null_mut();
        }
        // SAFETY: a non-null context from the enumeration points at a valid CERT_CONTEXT whose
        // encoded bytes stay valid until the context is freed.
        let context = unsafe { &*current };
        // SAFETY: as above; the bytes stay valid while `current` is not freed.
        let encoded = unsafe {
            std::slice::from_raw_parts(context.pbCertEncoded, context.cbCertEncoded as usize)
        };
        if encoded == der {
            // SAFETY: duplicating keeps the context alive; the enumeration copy is freed next.
            let found = unsafe { CertDuplicateCertificateContext(current) };
            // SAFETY: the enumeration context is freed once and not used again.
            unsafe {
                CertFreeCertificateContext(current);
            }
            return found;
        }
    }
}

/// Tells whether the current user's trusted root store holds this certificate.
///
/// * `der` - the certificate in DER.
///
/// Returns true when it is there.
pub fn is_trusted_root(der: &[u8]) -> io::Result<bool> {
    let store = open_user_root_store(true)?;
    let found = find_encoded(store, der);
    let present = !found.is_null();
    if present {
        // SAFETY: the context came from find_encoded and is freed once.
        unsafe {
            CertFreeCertificateContext(found);
        }
    }
    close_store(store);
    Ok(present)
}

/// Adds a certificate to the current user's trusted root store. Windows shows its Security
/// Warning dialog and this call waits for the user's answer.
///
/// * `der` - the certificate in DER.
///
/// Returns an error when the user says No (`ERROR_CANCELLED`) or the store refuses it.
pub fn add_trusted_root(der: &[u8]) -> io::Result<()> {
    let Ok(length) = u32::try_from(der.len()) else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    let store = open_user_root_store(false)?;
    // SAFETY: the store is open for writing and the bytes outlive the call; no context is
    // returned.
    let added = unsafe {
        CertAddEncodedCertificateToStore(
            store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            der.as_ptr(),
            length,
            CERT_STORE_ADD_USE_EXISTING,
            null_mut(),
        )
    };
    let result = if added == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    };
    close_store(store);
    result
}

/// Removes a certificate from the current user's trusted root store. Windows asks the user
/// first, and this call waits for the answer.
///
/// * `der` - the certificate in DER.
///
/// Returns true when it was removed, false when the store did not hold it, or an error when
/// the user said No or the store refused.
pub fn remove_trusted_root(der: &[u8]) -> io::Result<bool> {
    let store = open_user_root_store(false)?;
    let found = find_encoded(store, der);
    if found.is_null() {
        close_store(store);
        return Ok(false);
    }
    // SAFETY: the context came from find_encoded; the call frees it whether or not it works.
    let deleted = unsafe { CertDeleteCertificateFromStore(found) };
    let result = if deleted == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(true)
    };
    close_store(store);
    result
}

pub use tray_icon::{
    AppWindow, NotificationKind, Tray, TrayEvent, TrayEventHandler, TrayMenuSource, find_app_window,
};

/// The tray icon (roadmap milestone 16): an icon in the notification area with a tooltip, a
/// right-click menu and Windows notifications, on a thread with its own hidden window.
mod tray_icon {
    use std::cell::OnceCell;
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIM_ADD,
        NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT,
        NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, EnumWindows, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowTextW,
        GetWindowThreadProcessId, HICON, HMENU, IDI_APPLICATION, IMAGE_ICON, IsIconic,
        IsWindowVisible, LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_CHECKED, MF_GRAYED, MF_POPUP,
        MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
        RegisterWindowMessageW, SM_CXSMICON, SW_HIDE, SW_RESTORE, SW_SHOW, SendMessageW,
        SetForegroundWindow, SetMenuDefaultItem, ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
        WM_DESTROY, WM_NULL, WNDCLASSW,
    };

    use super::{size_of_u32, to_wide_null};
    use crate::sync::lock;
    use crate::tray::MenuItem;

    /// The message Windows sends for clicks on the icon.
    const WM_TRAY_ICON: u32 = WM_APP + 1;
    /// Posted by [`Tray`] when a new tooltip or notification waits.
    const WM_TRAY_UPDATE: u32 = WM_APP + 2;
    /// Sent with the keyboard (Enter on the focused icon); `NIN_SELECT | NINF_KEY`.
    const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
    /// PenDevo has one icon.
    const ICON_ID: u32 = 1;
    /// The resource id of the icon that `build.rs` puts into pendevo.exe.
    const ICON_RESOURCE: usize = 1;

    /// What happened on the icon.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TrayEvent {
        /// A left click, Enter on the icon, or a click on a notification.
        Open,
        /// A menu line was chosen, by its id.
        Chosen(u32),
    }

    /// The look of a notification.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum NotificationKind {
        Info,
        Error,
    }

    /// Builds the menu each time it opens.
    pub type TrayMenuSource = Box<dyn Fn() -> Vec<MenuItem> + Send>;
    /// Handles what happened on the icon; runs on the tray's thread.
    pub type TrayEventHandler = Box<dyn Fn(TrayEvent) + Send>;

    /// What the app asked to show and the tray's thread has not shown yet.
    #[derive(Debug, Default)]
    struct Pending {
        tooltip: Option<String>,
        notifications: Vec<(String, String, NotificationKind)>,
    }

    /// The tray icon. Dropping it removes the icon.
    #[derive(Debug)]
    pub struct Tray {
        /// The tray's hidden window, as a number so the handle can cross threads.
        window: usize,
        pending: Arc<Mutex<Pending>>,
    }

    /// What the tray's window procedure uses; lives on the tray's thread only.
    struct TrayThread {
        menu: TrayMenuSource,
        events: TrayEventHandler,
        pending: Arc<Mutex<Pending>>,
        icon: HICON,
        tooltip: std::cell::RefCell<String>,
        /// Explorer sends this after it restarts; the icon must then be added again.
        taskbar_created: u32,
    }

    thread_local! {
        static TRAY_THREAD: OnceCell<Rc<TrayThread>> = const { OnceCell::new() };
    }

    /// Turns a window number back into a handle.
    ///
    /// * `window` - the number from `expose_provenance`.
    ///
    /// Returns the handle.
    fn handle(window: usize) -> HWND {
        std::ptr::with_exposed_provenance_mut(window)
    }

    impl Tray {
        /// Adds PenDevo's icon to the tray.
        ///
        /// * `tooltip` - the first tooltip.
        /// * `menu` - builds the right-click menu each time it opens.
        /// * `events` - told about clicks and chosen menu lines.
        ///
        /// Returns the tray, or the error when the window or the icon could not be made.
        pub fn start(
            tooltip: &str,
            menu: TrayMenuSource,
            events: TrayEventHandler,
        ) -> io::Result<Tray> {
            let pending = Arc::new(Mutex::new(Pending::default()));
            let thread_pending = Arc::clone(&pending);
            let tooltip = tooltip.to_owned();
            let (ready, created) = std::sync::mpsc::channel::<io::Result<usize>>();
            std::thread::Builder::new()
                .name("pendevo-tray".to_owned())
                .spawn(move || {
                    let window = match create_window() {
                        Ok(window) => window,
                        Err(error) => {
                            let _ = ready.send(Err(error));
                            return;
                        }
                    };
                    let name = to_wide_null(OsStr::new("TaskbarCreated"));
                    // SAFETY: `name` is a NUL-terminated string that lives for the call.
                    let taskbar_created = unsafe { RegisterWindowMessageW(name.as_ptr()) };
                    let state = Rc::new(TrayThread {
                        menu,
                        events,
                        pending: thread_pending,
                        icon: load_icon(),
                        tooltip: std::cell::RefCell::new(tooltip),
                        taskbar_created,
                    });
                    TRAY_THREAD.with(|slot| {
                        let _ = slot.set(Rc::clone(&state));
                    });
                    if let Err(error) = add_icon(window, &state) {
                        // SAFETY: the window belongs to this thread and is not used again.
                        unsafe { DestroyWindow(window) };
                        let _ = ready.send(Err(error));
                        return;
                    }
                    let _ = ready.send(Ok(window.expose_provenance()));
                    run_message_loop();
                })?;
            let window = match created.recv() {
                Ok(result) => result?,
                Err(_) => return Err(io::Error::other("the tray thread ended early")),
            };
            Ok(Tray { window, pending })
        }

        /// Changes the tooltip.
        ///
        /// * `text` - the new tooltip, at most 127 characters.
        pub fn set_tooltip(&self, text: &str) {
            lock(&self.pending).tooltip = Some(text.to_owned());
            self.wake();
        }

        /// Shows a Windows notification from the icon. Clicking it reports [`TrayEvent::Open`].
        ///
        /// * `title` - the bold first line, at most 63 characters.
        /// * `text` - the message, at most 255 characters.
        /// * `kind` - the small icon next to it.
        pub fn notify(&self, title: &str, text: &str, kind: NotificationKind) {
            lock(&self.pending)
                .notifications
                .push((title.to_owned(), text.to_owned(), kind));
            self.wake();
        }

        /// Tells the tray's thread that something waits.
        fn wake(&self) {
            // SAFETY: plain call; a window that is already gone makes it fail harmlessly.
            unsafe { PostMessageW(handle(self.window), WM_TRAY_UPDATE, 0, 0) };
        }
    }

    impl Drop for Tray {
        /// Removes the icon and ends the tray's thread; waits until the icon is gone, so it does
        /// not linger in the tray after PenDevo exits.
        fn drop(&mut self) {
            // SAFETY: plain call; the window procedure handles WM_CLOSE on its own thread.
            unsafe { SendMessageW(handle(self.window), WM_CLOSE, 0, 0) };
        }
    }

    /// Registers the tray's window class (once per process) and creates its hidden window.
    ///
    /// Returns the window, or the OS error.
    fn create_window() -> io::Result<HWND> {
        let class = to_wide_null(OsStr::new("PenDevoTray"));
        // SAFETY: a null name returns this program's module handle.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        // SAFETY: WNDCLASSW is plain data for which all-zero bytes are a valid value.
        let mut description: WNDCLASSW = unsafe { std::mem::zeroed() };
        description.lpfnWndProc = Some(tray_window);
        description.hInstance = instance;
        description.lpszClassName = class.as_ptr();
        // SAFETY: `description` is filled and `class` outlives the call. A second tray in the
        // same process (tests) finds the class registered already, which is fine.
        unsafe { RegisterClassW(&raw const description) };
        // SAFETY: the class is registered; no parent, menu or parameter.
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
            return Err(io::Error::last_os_error());
        }
        Ok(window)
    }

    /// Runs the tray thread's messages until its window is destroyed.
    fn run_message_loop() {
        // SAFETY: MSG is plain data for which all-zero bytes are a valid value.
        let mut message: MSG = unsafe { std::mem::zeroed() };
        // SAFETY: `message` is writable; the loop ends when GetMessageW returns 0 or -1.
        while unsafe { GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) } > 0 {
            // SAFETY: `message` came from GetMessageW.
            unsafe { TranslateMessage(&raw const message) };
            // SAFETY: as above.
            unsafe { DispatchMessageW(&raw const message) };
        }
    }

    /// Loads PenDevo's icon at the small size the tray uses, or the standard program icon
    /// when pendevo.exe has none (tests).
    fn load_icon() -> HICON {
        // SAFETY: a null name returns this program's module handle.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        // SAFETY: plain query.
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
        // SAFETY: the name is an integer resource id, which LoadImageW accepts in place of a
        // string; a missing resource returns null.
        let icon = unsafe {
            LoadImageW(
                instance,
                std::ptr::without_provenance(ICON_RESOURCE),
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
        };
        if !icon.is_null() {
            return icon;
        }
        // SAFETY: a system icon, loaded with no module.
        unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) }
    }

    /// Returns an empty description of PenDevo's icon.
    ///
    /// * `window` - the tray's window.
    fn icon_data(window: HWND) -> NOTIFYICONDATAW {
        // SAFETY: NOTIFYICONDATAW is plain data for which all-zero bytes are a valid value.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of_u32::<NOTIFYICONDATAW>();
        data.hWnd = window;
        data.uID = ICON_ID;
        data
    }

    /// Copies text into a fixed UTF-16 field, cut to fit and NUL-terminated.
    ///
    /// * `field` - the field of NOTIFYICONDATAW.
    /// * `text` - the text.
    fn copy_text(field: &mut [u16], text: &str) {
        let room = field.len().saturating_sub(1);
        let wide: Vec<u16> = OsStr::new(text).encode_wide().take(room).collect();
        field[..wide.len()].copy_from_slice(&wide);
        field[wide.len()] = 0;
    }

    /// Adds the icon (again, after Explorer restarted) with the current tooltip.
    ///
    /// * `window` - the tray's window.
    /// * `state` - the icon and tooltip.
    ///
    /// Returns an error when Windows refused the icon.
    fn add_icon(window: HWND, state: &TrayThread) -> io::Result<()> {
        let mut data = icon_data(window);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_TRAY_ICON;
        data.hIcon = state.icon;
        copy_text(&mut data.szTip, &state.tooltip.borrow());
        // SAFETY: `data` is a filled NOTIFYICONDATAW that lives for the call.
        if unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) } == 0 {
            return Err(io::Error::other("Windows did not add the tray icon"));
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: as above; version 4 reports clicks as NIN_SELECT and WM_CONTEXTMENU.
        unsafe { Shell_NotifyIconW(NIM_SETVERSION, &raw const data) };
        Ok(())
    }

    /// Shows the tooltip and notifications that wait.
    ///
    /// * `window` - the tray's window.
    /// * `state` - where they wait.
    fn apply_pending(window: HWND, state: &TrayThread) {
        let pending = std::mem::take(&mut *lock(&state.pending));
        if let Some(tooltip) = pending.tooltip {
            let mut data = icon_data(window);
            data.uFlags = NIF_TIP | NIF_SHOWTIP;
            copy_text(&mut data.szTip, &tooltip);
            *state.tooltip.borrow_mut() = tooltip;
            // SAFETY: `data` is a filled NOTIFYICONDATAW that lives for the call.
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
        }
        for (title, text, kind) in pending.notifications {
            let mut data = icon_data(window);
            data.uFlags = NIF_INFO;
            copy_text(&mut data.szInfoTitle, &title);
            copy_text(&mut data.szInfo, &text);
            data.dwInfoFlags = match kind {
                NotificationKind::Info => NIIF_INFO,
                NotificationKind::Error => NIIF_ERROR,
            };
            // SAFETY: as above.
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
        }
    }

    /// Builds a Windows menu from menu lines.
    ///
    /// * `items` - the lines.
    ///
    /// Returns the menu, or `None` when Windows could not create it.
    fn build_menu(items: &[MenuItem]) -> Option<HMENU> {
        // SAFETY: plain call; null means failure.
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return None;
        }
        for item in items {
            match item {
                MenuItem::Action {
                    id,
                    text,
                    checked,
                    enabled,
                    default,
                } => {
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    if !*enabled {
                        flags |= MF_GRAYED;
                    }
                    let wide = to_wide_null(OsStr::new(&text.replace('&', "&&")));
                    let command = usize::try_from(*id).unwrap_or(0);
                    // SAFETY: `menu` is ours and `wide` is NUL-terminated for the call.
                    unsafe { AppendMenuW(menu, flags, command, wide.as_ptr()) };
                    if *default {
                        // SAFETY: plain call on our menu; the item was just added.
                        unsafe { SetMenuDefaultItem(menu, *id, 0) };
                    }
                }
                MenuItem::Separator => {
                    // SAFETY: plain call on our menu; a separator has no text.
                    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) };
                }
                MenuItem::Submenu {
                    text,
                    checked,
                    items,
                } => {
                    let Some(submenu) = build_menu(items) else {
                        continue;
                    };
                    let mut flags = MF_STRING | MF_POPUP;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    let wide = to_wide_null(OsStr::new(&text.replace('&', "&&")));
                    // SAFETY: as above; the menu takes the submenu over and destroys it with
                    // itself.
                    unsafe { AppendMenuW(menu, flags, submenu.addr(), wide.as_ptr()) };
                }
            }
        }
        Some(menu)
    }

    /// Opens the right-click menu at the mouse and reports the chosen line.
    ///
    /// * `window` - the tray's window, which owns the menu.
    /// * `state` - builds the menu and takes the choice.
    fn show_menu(window: HWND, state: &TrayThread) {
        let items = (state.menu)();
        let Some(menu) = build_menu(&items) else {
            return;
        };
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: `point` is writable.
        unsafe { GetCursorPos(&raw mut point) };
        // SAFETY: without the foreground the menu would not close on a click elsewhere.
        unsafe { SetForegroundWindow(window) };
        // SAFETY: `menu` and `window` are ours; TPM_RETURNCMD returns the chosen id.
        let chosen = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                window,
                std::ptr::null(),
            )
        };
        // SAFETY: destroys the menu and its submenus once; not used again.
        unsafe { DestroyMenu(menu) };
        // SAFETY: plain call; Windows asks for it so the next menu opens properly.
        unsafe { PostMessageW(window, WM_NULL, 0, 0) };
        if let Ok(id) = u32::try_from(chosen)
            && id > 0
        {
            (state.events)(TrayEvent::Chosen(id));
        }
    }

    /// The tray window's procedure.
    unsafe extern "system" fn tray_window(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let state = TRAY_THREAD.with(|slot| slot.get().map(Rc::clone));
        if let Some(state) = state {
            if message == WM_TRAY_ICON {
                // Version 4 puts the event in the low word of lparam.
                let event = u32::try_from(lparam & 0xFFFF).unwrap_or(0);
                match event {
                    WM_CONTEXTMENU => show_menu(window, &state),
                    NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => {
                        (state.events)(TrayEvent::Open);
                    }
                    _ => {}
                }
                return 0;
            }
            if message == WM_TRAY_UPDATE {
                apply_pending(window, &state);
                return 0;
            }
            if state.taskbar_created != 0 && message == state.taskbar_created {
                let _ = add_icon(window, &state);
                return 0;
            }
            if message == WM_CLOSE {
                let data = icon_data(window);
                // SAFETY: `data` names our icon; removing it once is all it needs.
                unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
                // SAFETY: the window belongs to this thread and is not used again.
                unsafe { DestroyWindow(window) };
                return 0;
            }
        }
        if message == WM_DESTROY {
            // SAFETY: plain call; ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        // SAFETY: the arguments are the ones Windows passed to this procedure.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// PenDevo's main window, as a number so it can cross threads.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct AppWindow(usize);

    impl AppWindow {
        /// Hides the window and its taskbar button.
        pub fn hide(self) {
            // SAFETY: plain call; a window that is gone makes it fail harmlessly.
            unsafe { ShowWindow(handle(self.0), SW_HIDE) };
        }

        /// Shows the window, restores it when minimised and brings it to the front.
        pub fn show(self) {
            let window = handle(self.0);
            // SAFETY: plain calls on a window handle; a window that is gone makes them fail
            // harmlessly.
            unsafe { ShowWindow(window, SW_SHOW) };
            // SAFETY: as above.
            if unsafe { IsIconic(window) } != 0 {
                // SAFETY: as above.
                unsafe { ShowWindow(window, SW_RESTORE) };
            }
            // SAFETY: as above.
            unsafe { SetForegroundWindow(window) };
        }

        /// Returns whether the window is shown (it may be minimised).
        pub fn is_visible(self) -> bool {
            // SAFETY: plain query on a window handle.
            unsafe { IsWindowVisible(handle(self.0)) != 0 }
        }
    }

    /// What the search for PenDevo's window looks for.
    struct AppWindowSearch {
        pid: u32,
        title: Vec<u16>,
        found: Option<AppWindow>,
    }

    /// Called by `EnumWindows` for each top-level window, hidden ones too; stops at the first
    /// window of the process with the title.
    unsafe extern "system" fn match_app_window(
        window: HWND,
        data: LPARAM,
    ) -> windows_sys::core::BOOL {
        // SAFETY: `data` is the address of the AppWindowSearch that `find_app_window` passed,
        // which outlives the EnumWindows call.
        let search = unsafe {
            &mut *std::ptr::with_exposed_provenance_mut::<AppWindowSearch>(data.cast_unsigned())
        };
        let mut pid = 0u32;
        // SAFETY: `window` comes from EnumWindows and `pid` is a writable u32.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid != search.pid {
            return 1;
        }
        let mut title = [0u16; 64];
        // SAFETY: the buffer holds 64 UTF-16 units and Windows writes at most that many.
        let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), 64) };
        let length = usize::try_from(length).unwrap_or(0);
        if title[..length] == search.title[..] {
            search.found = Some(AppWindow(window.expose_provenance()));
            return 0;
        }
        1
    }

    /// Finds a process's top-level window by its title, also when it is hidden.
    ///
    /// * `pid` - the process, PenDevo itself or a running PenDevo.
    /// * `title` - the exact window title, "PenDevo".
    ///
    /// Returns the window, or `None` when the process has no such window.
    pub fn find_app_window(pid: u32, title: &str) -> Option<AppWindow> {
        let mut search = AppWindowSearch {
            pid,
            title: OsStr::new(title).encode_wide().collect(),
            found: None,
        };
        let data = (&raw mut search).expose_provenance().cast_signed();
        // SAFETY: the callback only reads and writes `search`, which lives until the call
        // returns.
        unsafe { EnumWindows(Some(match_app_window), data) };
        search.found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_accepts_the_power_registration() {
        watch_power(Box::new(|_| {})).unwrap();
    }

    #[test]
    fn loopback_listeners_are_in_the_listening_table() {
        let ipv4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ipv4_port = ipv4.local_addr().unwrap().port();
        let ports = listening_tcp_ports().unwrap();
        assert!(ports.contains(&ipv4_port), "{ipv4_port} is missing");
        // Machines without IPv6 cannot bind [::1]; the IPv4 check above still ran.
        if let Ok(ipv6) = std::net::TcpListener::bind("[::1]:0") {
            let ipv6_port = ipv6.local_addr().unwrap().port();
            assert!(listening_tcp_ports().unwrap().contains(&ipv6_port));
        }
        drop(ipv4);
        assert!(!listening_tcp_ports().unwrap().contains(&ipv4_port));
    }

    #[test]
    fn an_ipv6_loopback_listener_is_told_apart() {
        // Machines without IPv6 cannot bind [::1]; nothing to check there.
        let Ok(ipv6) = std::net::TcpListener::bind("[::1]:0") else {
            return;
        };
        let port = ipv6.local_addr().unwrap().port();
        let found = addressed_tcp_listeners().unwrap();
        assert!(
            found
                .iter()
                .any(|item| item.listener.port == port
                    && item.address == ListenAddress::Ipv6Loopback)
        );
    }

    #[test]
    fn table_ports_are_read_in_network_byte_order() {
        // Port 8080 is 0x1F90; the table stores it as the bytes 1F 90, read as 0x901F.
        assert_eq!(port_from_network_order(0x0000_901F), 8080);
    }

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

    fn quoted(text: &str) -> String {
        quote_argument(OsStr::new(text))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn a_protected_secret_reads_back_and_is_not_plain_text() {
        let protected = protect_secret(b"s3cret-password").unwrap();
        assert!(!protected.windows(6).any(|part| part == b"s3cret"));
        assert_eq!(unprotect_secret(&protected).unwrap(), b"s3cret-password");
        assert!(unprotect_secret(b"not dpapi data").is_err());
    }

    #[test]
    fn plain_arguments_are_not_quoted() {
        assert_eq!(quoted("--port"), "--port");
        assert_eq!(quoted(r"C:\php\php.ini"), r"C:\php\php.ini");
    }

    #[test]
    fn arguments_with_spaces_or_quotes_are_quoted() {
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quoted(r"C:\my dir\"), r#""C:\my dir\\""#);
        assert_eq!(quoted(r#"a\"b c"#), r#""a\\\"b c""#);
    }

    #[test]
    fn raw_command_line_is_appended_unchanged() {
        let line = build_command_line(
            Path::new(r"C:\Windows\System32\cmd.exe"),
            &CommandLine::Raw(OsString::from(r#"/D /S /C "npm run dev -- -p 3000""#)),
        );
        assert_eq!(
            line.to_string_lossy(),
            r#""C:\Windows\System32\cmd.exe" /D /S /C "npm run dev -- -p 3000""#
        );
    }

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

    #[test]
    fn environment_block_is_sorted_and_double_null_terminated() {
        let block = build_environment_block(&[
            (OsString::from("b"), OsString::from("2")),
            (OsString::from("A"), OsString::from("1")),
            (OsString::from("B"), OsString::from("3")),
        ]);
        let text = String::from_utf16_lossy(&block);
        assert_eq!(text, "A=1\0B=3\0\0");
    }

    #[test]
    fn empty_environment_block_has_two_nulls() {
        assert_eq!(build_environment_block(&[]), vec![0, 0]);
    }
}

// ---------------------------------------------------------------------------------------
// The command pipe (roadmap 22.1): the running app serves the `pendevo` command over a
// named pipe that only the same Windows user can open.
// ---------------------------------------------------------------------------------------

/// The size of each direction's buffer of a command pipe instance.
const PIPE_BUFFER_BYTES: u32 = 64 * 1024;

/// Returns the current user's security identifier as text, such as `S-1-5-21-...-1001`.
///
/// Returns the SID, or the OS error when the process token cannot be read.
pub fn current_user_sid() -> io::Result<String> {
    let mut raw_token: HANDLE = null_mut();
    // SAFETY: plain call; the pseudo handle it returns needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: `process` is this process; `raw_token` is a valid place for the new handle.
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
    let descriptor = SecurityDescriptor::only_for(&sid)?;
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
