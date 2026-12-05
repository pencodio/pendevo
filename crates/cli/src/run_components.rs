//! `pendevo components`: list, install, rescan and refresh.

use std::io::Write;

use pendevo_core::command_pipe::client::connect_to;
use pendevo_core::command_pipe::protocol::{
    Answer, CatalogCheck, ExtensionChange, Progress, Request, SourceLine,
};
use serde_json::{Value, json};

use crate::args::{ComponentsCommand, ExtAction, Invocation};
use crate::launch::{
    ask, ask_with_progress, client_failure, ensure_app, pipe, project_or_folder, unexpected,
};
use crate::{Done, Failed, Setup, exit, output, to_json};

/// Carries out `pendevo components list`, `install` and `rescan` (`refresh` prints as it
/// goes, see [`refresh`]).
///
/// * `invocation` - the command line.
/// * `components` - the components command.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_components(
    invocation: &Invocation,
    components: &ComponentsCommand,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    match components {
        ComponentsCommand::List { kind } => {
            let Answer::Components(list) = ask(setup, &Request::ComponentList { kind: *kind })?
            else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::components(&list, kind.is_some()),
                result: to_json(&list),
            })
        }
        ComponentsCommand::Install { kind, version } => {
            if !json {
                let _ = writeln!(
                    err,
                    "Installing {} {version} (waiting up to {} s)...",
                    kind.display_name(),
                    invocation.timeout_secs
                );
            }
            let request = Request::InstallComponent {
                kind: *kind,
                version: version.clone(),
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::ComponentInstalled(installed) =
                ask_with_progress(setup, &request, json, err)?
            else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::installed_build(&installed),
                result: to_json(&installed),
            })
        }
        ComponentsCommand::Rescan => {
            let request = Request::RescanComponents {
                timeout_secs: invocation.timeout_secs,
            };
            let Answer::Rescanned(outcome) = ask(setup, &request)? else {
                return Err(unexpected());
            };
            Ok(Done {
                text: output::rescanned(&outcome),
                result: to_json(&outcome),
            })
        }
        // `run` carries refresh out itself: it prints each source as it is read.
        ComponentsCommand::Refresh { .. } => Err(Failed::new(
            exit::FAILED,
            "failed",
            "components refresh runs in `run`; this is a bug in the pendevo command.",
        )),
    }
}

/// Returns a source of a check as `--json` gives it, with `seconds` instead of
/// milliseconds.
///
/// * `line` - the source.
fn source_json(line: &SourceLine) -> Value {
    json!({
        "kind": line.kind,
        "name": line.name,
        "status": line.status,
        "seconds": seconds(line.millis),
        "new_versions": line.new_versions,
        "newest": line.newest,
        "error": line.error.as_ref().map(to_json),
    })
}

/// Returns milliseconds as seconds with one decimal, for `--json`.
///
/// * `millis` - the time.
fn seconds(millis: u64) -> f64 {
    (millis / 100) as f64 / 10.0
}

/// Carries out `pendevo components refresh`: prints each source on stdout as soon as it is
/// read (not with `--json`), and returns the summary, or a failure when a source could not
/// be read.
///
/// * `invocation` - the command line.
/// * `kinds` - the components; empty checks every one.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `out` - stdout, for the source lines.
/// * `err` - stderr, for progress lines.
pub(crate) fn refresh(
    invocation: &Invocation,
    kinds: &[pendevo_core::catalog::ComponentKind],
    setup: &Setup,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let request = Request::RefreshCatalog {
        kinds: kinds.to_vec(),
        timeout_secs: invocation.timeout_secs,
    };
    let mut print = |progress: &Progress| {
        if json {
            return;
        }
        let _ = writeln!(out, "{}", progress.step);
    };
    let answer = connect_to(pipe(setup)?)
        .and_then(|mut connection| connection.send_with_progress(&request, &mut print))
        .map_err(client_failure)?;
    let Answer::CatalogChecked(check) = answer else {
        return Err(unexpected());
    };
    check_outcome(&check)
}

/// Turns the end of a check into the command's outcome: the summary line and the `--json`
/// result, and exit code 1 when a source could not be read.
///
/// * `check` - the end of the check.
fn check_outcome(check: &CatalogCheck) -> Result<Done, Failed> {
    let text = output::check_summary(check);
    let sources: Vec<Value> = check.sources.iter().map(source_json).collect();
    let result = json!({
        "sources": sources,
        "seconds": seconds(check.millis),
        "new_versions": check.new_versions,
        "failed": check.failed,
    });
    let failures: Vec<&SourceLine> = check
        .sources
        .iter()
        .filter(|line| line.error.is_some())
        .collect();
    if failures.is_empty() {
        return Ok(Done { text, result });
    }
    let all_offline = failures.iter().all(|line| {
        line.error
            .as_ref()
            .is_some_and(|error| error.kind == "offline")
    });
    let messages: Vec<String> = failures
        .iter()
        .map(|line| {
            let reason = line
                .error
                .as_ref()
                .map(|error| error.message.clone())
                .unwrap_or_default();
            format!("{}: {reason}", line.name)
        })
        .collect();
    Err(Failed {
        code: exit::FAILED,
        kind: if all_offline {
            "offline"
        } else {
            "source_failed"
        },
        message: format!(
            "Could not check {} of the sources; the others were saved. {}",
            failures.len(),
            messages.join(" ")
        ),
        text: Some(text),
        result: Some(result),
    })
}

/// Carries out `pendevo ext`: lists the PHP extensions of a project's build, or turns one
/// on or off.
///
/// * `invocation` - the command line.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `action` - list, enable or disable.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_ext(
    invocation: &Invocation,
    project: Option<&str>,
    action: &ExtAction,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let project = project_or_folder(setup, project)?;
    let change = match action {
        ExtAction::List => None,
        ExtAction::Enable(name) => Some(ExtensionChange {
            name: name.clone(),
            on: true,
        }),
        ExtAction::Disable(name) => Some(ExtensionChange {
            name: name.clone(),
            on: false,
        }),
    };
    let request = Request::PhpExtensions {
        project,
        change,
        timeout_secs: invocation.timeout_secs,
    };
    let Answer::Extensions(list) = ask_with_progress(setup, &request, json, err)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::extensions(&list),
        result: to_json(&list),
    })
}
