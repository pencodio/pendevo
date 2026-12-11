//! The project commands: list, describe, launch, start, stop, restart, poweroff, create,
//! config, delete and share.

use std::io::Write;

use pendevo_core::command_pipe::protocol::{
    Action, Answer, ConfigChanges, Request, Target, TargetKind, TargetOutcome,
};
use serde_json::json;

use crate::args::{CreateArgs, Invocation};
use crate::launch::{ask, ask_with_progress, ensure_app, project_or_folder, unexpected};
use crate::run_db::full_path;
use crate::{Done, Failed, Setup, exit, output, secrets, to_json};

/// Carries out `pendevo list`: projects, database instances, the Web proxy and Mailpit.
///
/// * `invocation` - the command line.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_list(
    invocation: &Invocation,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let Answer::List(list) = ask(setup, &Request::List)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::list(&list),
        result: to_json(&list),
    })
}

/// Carries out `pendevo describe`: one project's details.
///
/// * `invocation` - the command line.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `show_secrets` - print the database passwords instead of hiding them.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_describe(
    invocation: &Invocation,
    project: Option<&str>,
    show_secrets: bool,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let project = project_or_folder(setup, project)?;
    let Answer::Project(mut details) = ask(setup, &Request::Describe { project })? else {
        return Err(unexpected());
    };
    let mut hid_any = false;
    if !show_secrets {
        let before = details.clone();
        secrets::hide_in_details(&mut details);
        hid_any = before != details;
    }
    let mut text = output::describe(&details);
    if hid_any {
        text.push_str(secrets::HIDDEN_NOTE);
    }
    let mut result = to_json(&details);
    secrets::mark_result(&mut result, !show_secrets);
    Ok(Done { text, result })
}

/// Carries out `pendevo launch`: opens a project in the browser.
///
/// * `invocation` - the command line.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_launch(
    invocation: &Invocation,
    project: Option<&str>,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let project = project_or_folder(setup, project)?;
    let Answer::Launched { url } = ask(setup, &Request::Launch { project })? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: format!("Opened {url}\n"),
        result: json!({ "url": url }),
    })
}

/// Carries out `pendevo start`, `stop` and `restart`, and waits for the outcome.
///
/// * `invocation` - the command line.
/// * `action` - start, stop or restart.
/// * `name` - the project, instance or service named, or `None` for the project of the
///   current folder.
/// * `all` - `--all`: every project.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_control(
    invocation: &Invocation,
    action: Action,
    name: Option<&str>,
    all: bool,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let target = if all {
        Target::AllProjects
    } else {
        match name {
            Some(name) => Target::Named {
                name: name.to_owned(),
                kind: None,
            },
            None => Target::Named {
                name: project_or_folder(setup, None)?,
                kind: Some(TargetKind::Project),
            },
        }
    };
    if !json {
        let what = match &target {
            Target::Named { name, .. } => name.clone(),
            Target::AllProjects => "every project".to_owned(),
        };
        let verb = match action {
            Action::Start => "Starting",
            Action::Stop => "Stopping",
            Action::Restart => "Restarting",
        };
        let _ = writeln!(
            err,
            "{verb} {what} (waiting up to {} s)...",
            invocation.timeout_secs
        );
    }
    let request = Request::Control {
        action,
        target,
        timeout_secs: invocation.timeout_secs,
    };
    control_answer(ask(setup, &request)?)
}

/// Carries out `pendevo poweroff`: stops everything and waits for the outcome.
///
/// * `invocation` - the command line.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_poweroff(
    invocation: &Invocation,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    if !json {
        let _ = writeln!(
            err,
            "Stopping everything (waiting up to {} s)...",
            invocation.timeout_secs
        );
    }
    let request = Request::Poweroff {
        timeout_secs: invocation.timeout_secs,
    };
    control_answer(ask(setup, &request)?)
}

/// Turns the answer of a start, stop, restart or poweroff into the command's outcome: a
/// failure when any target did not reach the state asked for.
///
/// * `answer` - the answer.
fn control_answer(answer: Answer) -> Result<Done, Failed> {
    let Answer::Control(outcome) = answer else {
        return Err(unexpected());
    };
    let text = output::outcome(&outcome);
    let result = to_json(&outcome);
    if outcome.all_ok() {
        return Ok(Done { text, result });
    }
    let not_reached: Vec<&TargetOutcome> =
        outcome.targets.iter().filter(|target| !target.ok).collect();
    let messages: Vec<&str> = not_reached
        .iter()
        .map(|target| target.message.as_str())
        .collect();
    // Only waits that ran out of time: the work goes on in PenDevo, as other commands say
    // with still_running (roadmap 42.9).
    let kind = if not_reached.iter().all(|target| target.timed_out) {
        "still_running"
    } else {
        "failed"
    };
    Err(Failed {
        code: exit::FAILED,
        kind,
        message: messages.join(" "),
        text: Some(text),
        result: Some(result),
    })
}

/// Carries out `pendevo create`: adds a folder or creates a project from a template, or
/// with `--list` prints the choices.
///
/// * `invocation` - the command line.
/// * `create` - the choices read from the command line.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_create(
    invocation: &Invocation,
    create: &CreateArgs,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    if create.list {
        let Answer::CreateChoices(choices) = ask(setup, &Request::CreateChoices)? else {
            return Err(unexpected());
        };
        return Ok(Done {
            text: output::create_choices(&choices),
            result: to_json(&choices),
        });
    }
    let mut request = create.request.clone();
    request.current = setup.folder.clone();
    if let Some(folder) = &request.folder {
        request.folder = Some(full_path(setup, folder)?);
    }
    request.timeout_secs = invocation.timeout_secs;
    if !json && !request.dry_run {
        let _ = writeln!(
            err,
            "Creating the project (waiting up to {} s)...",
            invocation.timeout_secs
        );
    }
    let answer = ask_with_progress(setup, &Request::CreateProject(Box::new(request)), json, err)?;
    let Answer::Created(plan) = answer else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::created(&plan),
        result: to_json(&plan),
    })
}

/// Carries out `pendevo config`: prints a project's settings, or changes them.
///
/// * `invocation` - the command line.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `changes` - the changes asked for; none prints the settings.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_config(
    invocation: &Invocation,
    project: Option<&str>,
    changes: &ConfigChanges,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let project = project_or_folder(setup, project)?;
    let request = Request::ProjectConfig {
        project,
        changes: changes.clone(),
        timeout_secs: invocation.timeout_secs,
    };
    let Answer::Config(config) = ask_with_progress(setup, &request, json, err)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::config(&config),
        result: to_json(&config),
    })
}

/// Carries out `pendevo live`: prints live reload's state for a PHP project, or turns it on or
/// off as the Behaviour tab's switch does (roadmap 43.6).
///
/// * `invocation` - the command line.
/// * `on` - `Some(true)` for `on`, `Some(false)` for `off`, `None` only prints.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_live(
    invocation: &Invocation,
    on: Option<bool>,
    project: Option<&str>,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let project = project_or_folder(setup, project)?;
    let Answer::Live(status) = ask(setup, &Request::Live { project, on })? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::live(&status),
        result: to_json(&status),
    })
}

/// Carries out `pendevo delete`: removes a project from PenDevo. In a parked folder its code
/// folder goes to the Recycle Bin, or with `--permanent` is deleted for good; elsewhere it is
/// kept. Databases stay (roadmap 39.6).
///
/// * `invocation` - the command line.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `permanent` - `--permanent`: delete the code folder for good after the Recycle Bin
///   refused it.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_delete(
    invocation: &Invocation,
    project: Option<&str>,
    permanent: bool,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let project = project_or_folder(setup, project)?;
    let request = Request::DeleteProject {
        project,
        permanent,
        timeout_secs: invocation.timeout_secs,
    };
    let Answer::ProjectDeleted(deleted) = ask(setup, &request)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: format!("{}\n", deleted.message),
        result: to_json(&deleted),
    })
}

/// Carries out `pendevo parked`: the parked folders, the projects each gives and the
/// subfolders skipped (roadmap 39.2).
///
/// * `invocation` - the command line.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_parked(
    invocation: &Invocation,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let Answer::Parked(list) = ask(setup, &Request::Parked)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::parked(&list),
        result: to_json(&list),
    })
}

/// Carries out `pendevo park` and `pendevo unpark` (roadmap 39.2).
///
/// * `invocation` - the command line.
/// * `park` - park the folder; `false` stops parking it.
/// * `folder` - the folder as typed, or `None` for the current folder.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_park(
    invocation: &Invocation,
    park: bool,
    folder: Option<&str>,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let folder = full_path(setup, std::path::Path::new(folder.unwrap_or(".")))?;
    let request = if park {
        Request::Park {
            folder,
            timeout_secs: invocation.timeout_secs,
        }
    } else {
        Request::Unpark {
            folder,
            timeout_secs: invocation.timeout_secs,
        }
    };
    let Answer::Parked(list) = ask(setup, &request)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::parked(&list),
        result: to_json(&list),
    })
}

/// Carries out `pendevo share`: shares a running project on the internet and waits for
/// its public address.
///
/// * `invocation` - the command line.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `hostname` - `--host`: a hostname on the connected Cloudflare account; `None` is a
///   default hostname on the connected domain, else a quick tunnel.
/// * `quick` - `--quick`: a quick tunnel even while Cloudflare is connected.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_share(
    invocation: &Invocation,
    project: Option<&str>,
    hostname: Option<&str>,
    quick: bool,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let project = project_or_folder(setup, project)?;
    if !json {
        let _ = writeln!(
            err,
            "Sharing {project} (waiting up to {} s for the public address)...",
            invocation.timeout_secs
        );
    }
    let request = Request::Share {
        project,
        hostname: hostname.map(str::to_owned),
        quick,
        timeout_secs: invocation.timeout_secs,
    };
    let Answer::Shared(shared) = ask(setup, &request)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: output::shared(&shared),
        result: to_json(&shared),
    })
}

/// Carries out `pendevo share --stop`: ends a project's share.
///
/// * `invocation` - the command line.
/// * `project` - the project named, or `None` for the project of the current folder.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_stop_share(
    invocation: &Invocation,
    project: Option<&str>,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    ensure_app(setup, invocation.json, err)?;
    let project = project_or_folder(setup, project)?;
    let request = Request::StopShare {
        project,
        timeout_secs: invocation.timeout_secs,
    };
    let Answer::ShareStopped(stopped) = ask(setup, &request)? else {
        return Err(unexpected());
    };
    Ok(Done {
        text: format!("{}\n", stopped.message),
        result: to_json(&stopped),
    })
}
