//! `pendevo logs` (with `-f`) and `pendevo exec` with the tool shortcuts.

use std::io::Write;

use pendevo_core::command_pipe::client::connect_to;
use pendevo_core::command_pipe::launcher::app_paths;
use pendevo_core::command_pipe::protocol::{Answer, LogEntry, Request, TargetKind};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{ConsoleOutput, exit_on_ctrl_c};
use pendevo_core::runtime::exec::{self, ExecCommand, ExecError, LooseBuilds};

use crate::args::Invocation;
use crate::launch::{
    another_copy_note, ask, client_failure, ensure_app, own_root, pipe, project_or_folder,
    running_app, unexpected,
};
use crate::{Done, Failed, Setup, exit, output, to_json};

/// Builds the log request of `pendevo logs`.
///
/// * `setup` - the setup.
/// * `name` - the project, instance or service named, or `None` for the project of the
///   current folder.
/// * `tail` - how many of the last lines to send first.
/// * `follow` - send every new line after them.
///
/// Returns the request, or the failure of a folder outside every project.
pub(crate) fn logs_request(
    setup: &Setup,
    name: Option<&str>,
    tail: usize,
    follow: bool,
) -> Result<Request, Failed> {
    let (name, kind) = match name {
        Some(name) => (name.to_owned(), None),
        None => (project_or_folder(setup, None)?, Some(TargetKind::Project)),
    };
    Ok(Request::Logs {
        name,
        kind,
        tail,
        follow,
    })
}

/// Carries out `pendevo logs -f`: prints the last lines, then each new line as it comes,
/// until PenDevo ends the follow or the user presses Ctrl+C (exit code 0). With `--json`
/// each line is one JSON object on a line of its own.
///
/// * `invocation` - the command line.
/// * `name` - the project, instance or service named, if any.
/// * `tail` - how many of the last lines to print first.
/// * `setup` - the setup.
/// * `out` - stdout, for the log lines.
/// * `err` - stderr, for progress lines.
///
/// Returns when the follow has ended, or the failure.
pub(crate) fn follow_logs(
    invocation: &Invocation,
    name: Option<&str>,
    tail: usize,
    setup: &Setup,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let request = logs_request(setup, name, tail, true)?;
    let mut connection = connect_to(pipe(setup)?).map_err(client_failure)?;
    let Answer::Logs(first) = connection.send(&request).map_err(client_failure)? else {
        return Err(unexpected());
    };
    // Ctrl+C is how a follow ends: it is not a failure.
    let _ = exit_on_ctrl_c(0);
    let target = match &request {
        Request::Logs { name, .. } => name.clone(),
        _ => String::new(),
    };
    if !json {
        let _ = writeln!(err, "Following the logs of {target}. Press Ctrl+C to stop.");
    }
    let mut width = 0;
    for line in &first.lines {
        if !print_followed(out, line, json, &mut width) {
            return Ok(());
        }
    }
    loop {
        match connection.next_log_line() {
            Ok(Some(line)) => {
                if !print_followed(out, &line, json, &mut width) {
                    return Ok(());
                }
            }
            Ok(None) => {
                if !json {
                    let _ = writeln!(
                        err,
                        "PenDevo ended the follow: it is closing, or {target} was removed."
                    );
                }
                return Ok(());
            }
            Err(error) => return Err(client_failure(error)),
        }
    }
}

/// Prints one followed log line at once: as text aligned after the widest log name so far,
/// or as one JSON object on its own line.
///
/// * `out` - stdout.
/// * `line` - the line.
/// * `json` - print JSON.
/// * `width` - the widest log name so far; updated.
///
/// Returns `false` when stdout is closed (the reader has gone), so the follow ends.
fn print_followed(out: &mut dyn Write, line: &LogEntry, json: bool, width: &mut usize) -> bool {
    let text = if json {
        format!("{}\n", crate::ascii_json(&to_json(line).to_string()))
    } else {
        *width = (*width).max(line.source.chars().count());
        output::log_line(line, *width)
    };
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .is_ok()
}

/// Carries out `pendevo exec` and the tool shortcuts: finds the project in the data folder of
/// the running PenDevo (else the one this command came with), prepares the command with the
/// project's environment and runs it in this console.
///
/// * `setup` - the setup.
/// * `project` - the project named with `--project`, if any.
/// * `builds` - the builds of `--php`, `--node` and `--bun`.
/// * `command` - what to run.
/// * `err` - stderr, for the note that the running PenDevo is another copy.
///
/// Returns the command's exit code, or the failure that kept it from running.
pub(crate) fn run_exec(
    setup: &Setup,
    project: Option<&str>,
    builds: &LooseBuilds,
    command: &ExecCommand,
    err: &mut dyn Write,
) -> Result<u32, Failed> {
    // The running PenDevo's data folder when one runs, also when it is another copy than this
    // command's (roadmap 42.11): the projects are the ones it shows.
    let running = match &setup.app_paths {
        Some(_) => None,
        None => running_app(setup),
    };
    if let Some(hello) = &running
        && let Some(note) = another_copy_note(&hello.root, own_root(setup).as_deref())
    {
        let _ = write!(err, "{note}");
    }
    let paths = match (&setup.app_paths, running) {
        (Some(paths), _) => paths.clone(),
        (None, Some(hello)) => Paths::at(&hello.root),
        (None, None) => {
            let Some(command_exe) = &setup.command_exe else {
                return Err(Failed::new(
                    exit::FAILED,
                    "failed",
                    "Cannot find PenDevo's data folder. Run the pendevo command that came with \
                     PenDevo.",
                ));
            };
            app_paths(command_exe).map_err(|error| {
                Failed::new(
                    exit::FAILED,
                    "failed",
                    format!(
                        "Cannot find PenDevo's data folder: {error}. Run the pendevo command \
                         that came with PenDevo."
                    ),
                )
            })?
        }
    };
    let folder = setup.folder.as_deref();
    let prepared = if builds.is_empty() {
        match exec::prepare_from_data(&paths, project, folder, command) {
            // Outside every project: the Settings › Defaults builds (roadmap 22.8).
            Err(ExecError::ProjectNotFound(_)) if project.is_none() => {
                exec::prepare_outside_from_data(&paths, builds, folder, command)
            }
            other => other,
        }
    } else {
        exec::prepare_outside_from_data(&paths, builds, folder, command)
    }
    .map_err(exec_failure)?;
    exec::run(&prepared, ConsoleOutput::Inherit).map_err(|error| {
        Failed::new(
            exit::FAILED,
            "failed",
            format!(
                "Cannot start {}: {error}. Check that the build is complete, or run Rescan on \
                 PenDevo's Components page.",
                prepared.program.display()
            ),
        )
    })
}

/// Turns an exec error into a failure with its exit code.
///
/// * `error` - the error.
fn exec_failure(error: ExecError) -> Failed {
    let (code, kind) = match &error {
        ExecError::ProjectNotFound(_) => (exit::NOT_FOUND, "not_found"),
        ExecError::NoBuild(_) => (exit::FAILED, "no_build"),
        ExecError::ProgramNotFound(_) => (exit::FAILED, "program_not_found"),
        ExecError::Failed(_) => (exit::FAILED, "failed"),
    };
    Failed::new(code, kind, error.to_string())
}

/// Carries out `pendevo logs` without `-f`: prints the last log lines.
///
/// * `invocation` - the command line.
/// * `name` - the project, instance or service named, or `None` for the project of the
///   current folder.
/// * `tail` - how many of the last lines to print.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_logs(
    invocation: &Invocation,
    name: Option<&str>,
    tail: usize,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let request = logs_request(setup, name, tail, false)?;
    let Answer::Logs(lines) = ask(setup, &request)? else {
        return Err(unexpected());
    };
    if lines.lines.is_empty() && !json {
        let _ = writeln!(err, "No log lines yet.");
    }
    Ok(Done {
        text: output::log_text(&lines.lines),
        result: to_json(&lines),
    })
}
