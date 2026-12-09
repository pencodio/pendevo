//! Starting processes: Job Objects, the `CreateProcessW` wrapper with its attribute list,
//! running a command in the console, Ctrl+C handling, starting a program on its own, and the
//! command line and environment block of a child.

use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    GENERIC_READ, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_ALWAYS, OPEN_EXISTING, SYNCHRONIZE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, OpenProcess, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_TERMINATE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::core::BOOL;

use super::{OwnedHandle, size_of_u32, to_wide_null};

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
        // Only kill-on-close. No breakaway flags and no process-count limits: Apache, Nginx,
        // php-cgi, npm and Composer all need grandchildren, which join the job by themselves.
        Job::with_limits(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0)
    }

    /// Creates a job like [`Job::new`] that holds one process at most: the program started
    /// in it cannot start a program of its own (`psql` or `mysql` reading a dump from
    /// someone else).
    ///
    /// Returns the job, or the OS error from `CreateJobObjectW` or `SetInformationJobObject`.
    pub fn new_single_process() -> io::Result<Job> {
        Job::with_limits(
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            1,
        )
    }

    /// Creates an empty job with the given limits.
    ///
    /// * `flags` - the `JOB_OBJECT_LIMIT_…` flags.
    /// * `active_processes` - the most processes at once; read only with
    ///   `JOB_OBJECT_LIMIT_ACTIVE_PROCESS`.
    ///
    /// Returns the job, or the OS error from `CreateJobObjectW` or `SetInformationJobObject`.
    fn with_limits(flags: u32, active_processes: u32) -> io::Result<Job> {
        // SAFETY: null security attributes give a non-inheritable handle; a null name makes
        // an anonymous job. Both are valid arguments.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        let handle = OwnedHandle::from_raw(raw)?;

        // SAFETY: the structure is plain data for which all-zero bytes are a valid value.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = flags;
        limits.BasicLimitInformation.ActiveProcessLimit = active_processes;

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
    pub(super) process: OwnedHandle,
    pub(super) pid: u32,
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

    let mut attributes = AttributeList::with_job_and_handles(&jobs, &inherited)?;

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
    let mut attributes = AttributeList::with_job_and_handles(&jobs, &inherited)?;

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

/// The line [`exit_on_ctrl_c_with_note`] prints to stderr before the process ends.
static CTRL_C_NOTE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Makes Ctrl+C and Ctrl+Break print a line to stderr, then end this process with an exit
/// code of its choice, for a command that waits for work that goes on without it (`pendevo db
/// import`: "the import goes on in PenDevo").
///
/// * `code` - the exit code.
/// * `note` - the line to print, without its line break.
///
/// Returns the OS error when the handler cannot be installed.
pub fn exit_on_ctrl_c_with_note(code: i32, note: String) -> io::Result<()> {
    *CTRL_C_NOTE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(note);
    exit_on_ctrl_c(code)
}

/// The console handler of [`exit_on_ctrl_c`].
///
/// * `event` - the console event.
///
/// Ends the process on Ctrl+C and Ctrl+Break; returns FALSE for the rest, which end it as
/// usual.
unsafe extern "system" fn exit_after_ctrl_c(event: u32) -> BOOL {
    use std::io::Write;
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
        let note = CTRL_C_NOTE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(note) = note {
            let mut err = std::io::stderr();
            let _ = writeln!(err);
            let _ = writeln!(err, "{note}");
            let _ = err.flush();
        }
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

    /// Makes the list every child gets: the Job Object it starts in and, when there are any,
    /// the only handles it inherits.
    ///
    /// * `jobs` - the job handles; the slice must stay alive until the process is created.
    /// * `inherited` - the handles the child inherits, each once, or empty to inherit none;
    ///   the slice must stay alive until the process is created.
    ///
    /// Returns the list, or the OS error.
    fn with_job_and_handles(jobs: &[HANDLE], inherited: &[HANDLE]) -> io::Result<AttributeList> {
        let attribute_count = if inherited.is_empty() { 1 } else { 2 };
        let mut attributes = AttributeList::new(attribute_count)?;
        attributes.set(
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            jobs.as_ptr().cast::<c_void>(),
            std::mem::size_of_val(jobs),
        )?;
        if !inherited.is_empty() {
            attributes.set(
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                inherited.as_ptr().cast::<c_void>(),
                std::mem::size_of_val(inherited),
            )?;
        }
        Ok(attributes)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn quoted(text: &str) -> String {
        quote_argument(OsStr::new(text))
            .to_string_lossy()
            .into_owned()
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
