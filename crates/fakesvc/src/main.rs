//! `fakesvc`: a fake service for PenDevo's integration tests (see "Testing strategy").
//!
//! Each flag makes it behave like one kind of real service, so lifecycle bugs can be
//! reproduced without PHP, MySQL or Node:
//!
//! ```text
//! --listen <port>        accept TCP connections on 127.0.0.1:<port>
//! --listen-delay <ms>    wait <ms> before opening the --listen port, like a slow start
//! --exit-after <ms>      exit after <ms> milliseconds (default: run until killed)
//! --code <n>             exit code used by --exit-after (default 0)
//! --crash-on-start       exit at once with code 3, like a service that fails to start
//! --children <n>         start <n> child processes that run until killed (grandchildren of the caller)
//! --pid-file <path>      write this process's PID and its children's PIDs, one per line
//! --print <n>            print <n> numbered lines to stdout and to stderr
//! --print-forever        print numbered lines until killed
//! --interval <ms>        pause between printed lines (default 0)
//! --print-env <name>     print <name>=<value>, or <name>=<unset>
//! --echo-args            print every argument after this flag on its own line, then exit
//! --stop-file <path>     exit with code 0 as soon as <path> exists, like a clean shutdown
//! --touch <path>         create <path> and exit, like a "please shut down" command
//! --supervise            start a copy of itself with the remaining flags inside a PenDevo Job
//!                        Object and wait; killing this process must kill that whole tree
//! ```

use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode};
use std::time::Duration;

/// Options parsed from the command line.
#[derive(Debug, Default)]
struct Options {
    listen: Option<u16>,
    listen_delay: u64,
    exit_after: Option<u64>,
    code: u8,
    crash_on_start: bool,
    children: u32,
    pid_file: Option<PathBuf>,
    print: u64,
    print_forever: bool,
    interval: u64,
    print_env: Vec<String>,
    stop_file: Option<PathBuf>,
    touch: Option<PathBuf>,
    echo_args: Option<Vec<String>>,
    supervise: bool,
    /// Flags after --supervise, passed on to the supervised copy.
    supervised_flags: Vec<String>,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse(&arguments) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("fakesvc: {message}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("fakesvc: {message}");
            ExitCode::from(1)
        }
    }
}

/// Parses the command line.
///
/// * `arguments` - the arguments without the program name.
///
/// Returns the options, or a message naming the flag that was wrong.
fn parse(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut index = 0;
    while index < arguments.len() {
        let flag = arguments[index].as_str();
        match flag {
            "--crash-on-start" => options.crash_on_start = true,
            "--print-forever" => options.print_forever = true,
            "--echo-args" => {
                options.echo_args = Some(arguments[index + 1..].to_vec());
                return Ok(options);
            }
            "--supervise" => {
                options.supervise = true;
                options.supervised_flags = arguments[index + 1..].to_vec();
                // The pid file belongs to the supervised copy, but the test runner also
                // needs it to know where to look, so it is read here as well.
                let rest = parse(&options.supervised_flags)?;
                options.pid_file = rest.pid_file;
                return Ok(options);
            }
            _ => {
                let value = match arguments.get(index + 1) {
                    Some(value) => value.as_str(),
                    None => return Err(format!("{flag} needs a value")),
                };
                match flag {
                    "--listen" => options.listen = Some(number(flag, value)?),
                    "--listen-delay" => options.listen_delay = number(flag, value)?,
                    "--exit-after" => options.exit_after = Some(number(flag, value)?),
                    "--code" => options.code = number(flag, value)?,
                    "--children" => options.children = number(flag, value)?,
                    "--pid-file" => options.pid_file = Some(PathBuf::from(value)),
                    "--print" => options.print = number(flag, value)?,
                    "--interval" => options.interval = number(flag, value)?,
                    "--print-env" => options.print_env.push(value.to_owned()),
                    "--stop-file" => options.stop_file = Some(PathBuf::from(value)),
                    "--touch" => options.touch = Some(PathBuf::from(value)),
                    _ => return Err(format!("unknown flag {flag}")),
                }
                index += 1;
            }
        }
        index += 1;
    }
    Ok(options)
}

/// Parses a flag's numeric value.
///
/// * `flag` - the flag name, used in the error message.
/// * `value` - the text to parse.
///
/// Returns the number, or a message naming the flag.
fn number<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, String> {
    match value.parse::<T>() {
        Ok(parsed) => Ok(parsed),
        Err(_) => Err(format!("{flag} expects a number, got {value:?}")),
    }
}

/// Does what the options ask for.
///
/// * `options` - the parsed command line.
///
/// Returns the exit code, or a message when something failed.
fn run(options: &Options) -> Result<u8, String> {
    if let Some(arguments) = &options.echo_args {
        for argument in arguments {
            println!("{argument}");
        }
        return Ok(0);
    }
    if options.supervise {
        return supervise(options);
    }
    if let Some(path) = &options.touch {
        if let Err(error) = std::fs::write(path, "stop") {
            return Err(format!("cannot write {}: {error}", path.display()));
        }
        return Ok(0);
    }
    if options.crash_on_start {
        eprintln!("fakesvc: crashing on start");
        return Ok(3);
    }

    for name in &options.print_env {
        match std::env::var_os(name) {
            Some(value) => println!("{name}={}", value.to_string_lossy()),
            None => println!("{name}=<unset>"),
        }
    }

    // Keep the listener alive for the whole run; connections are accepted and dropped.
    let mut _listener: Option<TcpListener> = None;
    if let Some(port) = options.listen {
        std::thread::sleep(Duration::from_millis(options.listen_delay));
        let listener = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => listener,
            Err(error) => return Err(format!("cannot listen on 127.0.0.1:{port}: {error}")),
        };
        let accepting = match listener.try_clone() {
            Ok(accepting) => accepting,
            Err(error) => return Err(format!("cannot clone the listener: {error}")),
        };
        std::thread::spawn(move || {
            for connection in accepting.incoming() {
                drop(connection);
            }
        });
        _listener = Some(listener);
    }

    let mut children: Vec<Child> = Vec::new();
    for _ in 0..options.children {
        children.push(start_child()?);
    }
    if let Some(path) = &options.pid_file {
        let mut pids = vec![std::process::id()];
        for child in &children {
            pids.push(child.id());
        }
        write_pid_file(path, &pids)?;
    }

    let mut line = 0;
    while line < options.print || options.print_forever {
        line += 1;
        println!("out {line}");
        eprintln!("err {line}");
        if options.interval > 0 {
            std::thread::sleep(Duration::from_millis(options.interval));
        }
    }
    let _ = std::io::stdout().flush();

    match options.exit_after {
        Some(milliseconds) => {
            std::thread::sleep(Duration::from_millis(milliseconds));
            Ok(options.code)
        }
        None => loop {
            if let Some(path) = &options.stop_file
                && path.exists()
            {
                println!("stopping gracefully");
                let _ = std::io::stdout().flush();
                return Ok(0);
            }
            std::thread::sleep(Duration::from_millis(50));
        },
    }
}

/// Starts one child that runs until it is killed.
///
/// Returns the child, or a message when it could not start.
fn start_child() -> Result<Child, String> {
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => return Err(format!("cannot find own executable: {error}")),
    };
    match Command::new(program).spawn() {
        Ok(child) => Ok(child),
        Err(error) => Err(format!("cannot start a child: {error}")),
    }
}

/// Writes PIDs to a file, one per line, through a temporary file so a reader never sees a
/// half-written list.
///
/// * `path` - the file to write.
/// * `pids` - the process IDs.
///
/// Returns a message when the file could not be written.
fn write_pid_file(path: &PathBuf, pids: &[u32]) -> Result<(), String> {
    let mut text = String::new();
    for pid in pids {
        text.push_str(&pid.to_string());
        text.push('\n');
    }
    let temporary = path.with_extension("tmp");
    if let Err(error) = std::fs::write(&temporary, text) {
        return Err(format!("cannot write {}: {error}", temporary.display()));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        return Err(format!("cannot rename to {}: {error}", path.display()));
    }
    Ok(())
}

/// Starts a copy of itself inside a PenDevo Job Object and waits for it. Used to check
/// that killing the supervising process kills the whole tree it started.
///
/// * `options` - the parsed command line; `supervised_flags` go to the copy.
///
/// Returns the copy's exit code, or a message when it could not be started.
#[cfg(windows)]
fn supervise(options: &Options) -> Result<u8, String> {
    use pendevo_core::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};
    use std::ffi::OsString;

    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => return Err(format!("cannot find own executable: {error}")),
    };
    let working_dir = match std::env::current_dir() {
        Ok(directory) => directory,
        Err(error) => return Err(format!("cannot read the working directory: {error}")),
    };
    let log = match &options.pid_file {
        Some(path) => path.with_extension("log"),
        None => working_dir.join("fakesvc-supervised.log"),
    };
    let mut arguments: Vec<OsString> = Vec::new();
    for flag in &options.supervised_flags {
        arguments.push(OsString::from(flag));
    }
    let mut environment: Vec<(OsString, OsString)> = Vec::new();
    for (name, value) in std::env::vars_os() {
        environment.push((name, value));
    }

    let job = match Job::new() {
        Ok(job) => job,
        Err(error) => return Err(format!("cannot create a job: {error}")),
    };
    let request = SpawnRequest {
        program,
        command_line: CommandLine::Arguments(arguments),
        working_dir,
        environment,
        output_log: Some(log),
        job: &job,
        window: Window::Hidden,
    };
    let child = match spawn(&request) {
        Ok(child) => child,
        Err(error) => return Err(format!("cannot start the supervised copy: {error}")),
    };
    match child.wait(None) {
        Ok(Some(code)) => Ok(u8::try_from(code).unwrap_or(1)),
        Ok(None) => Ok(1),
        Err(error) => Err(format!("cannot wait for the supervised copy: {error}")),
    }
}

/// `--supervise` needs Job Objects, which exist only on Windows.
#[cfg(not(windows))]
fn supervise(_options: &Options) -> Result<u8, String> {
    Err("--supervise is only available on Windows".to_owned())
}
