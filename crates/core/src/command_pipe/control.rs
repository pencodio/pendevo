//! Start, stop and restart over the command pipe, and poweroff (roadmap 22.1). Each sends the
//! command the UI sends for the same button and then watches the snapshot until the target
//! is Running, Stopped or Crashed, or the time is up. A project that was started or restarted
//! is reported only once its address answers HTTP (roadmap 22.11).

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, ProjectStatus, Snapshot};
use std::sync::Arc;

use crate::command_pipe::answers::{
    MAILPIT, Observation, PROXY, Phase, Resolved, direct_url, failure_log_files, find_project,
    last_lines, observe, project_problems, project_status_word, resolve, service_status_word,
    target_url, url_note,
};
use crate::command_pipe::check::checked_snapshot;
use crate::command_pipe::protocol::{
    Action, ControlOutcome, Failure, Target, TargetKind, TargetOutcome,
};
use crate::http_check::wait_for_answer;
use crate::project::ProjectId;

/// How often the snapshot is checked while waiting.
const POLL: Duration = Duration::from_millis(100);

/// How long a project that answered may take to show as running in the engine.
const ENGINE_SETTLE: Duration = Duration::from_secs(5);

/// How many log lines a failed start sends along.
const FAILURE_LOG_LINES: usize = 20;

/// How long a failure waits before it reads the logs, so the log tails have read the last
/// lines the process wrote.
const LOG_SETTLE: Duration = Duration::from_millis(300);

/// What the wait makes of one snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    /// Not there yet.
    Wait,
    /// Reached the state asked for.
    Reached,
    /// Crashed or failed to start.
    Failed,
}

/// Decides whether a start, stop or restart has ended.
///
/// * `action` - what was asked; a restart of something not running counts as a start.
/// * `before` - the target before the command was sent.
/// * `now` - the target now.
/// * `changed` - something about the target changed since the command was sent (its
///   state, start time or error, or a new notice names it), so a crash now is not an old one.
/// * `seen_moving` - the target was seen starting or stopping since the command was sent.
///
/// Returns the decision.
pub(super) fn decide(
    action: Action,
    before: &Observation,
    now: &Observation,
    changed: bool,
    seen_moving: bool,
) -> Decision {
    match action {
        Action::Start => match now.phase {
            Phase::Up => Decision::Reached,
            Phase::Crashed if changed => Decision::Failed,
            // Stopped again before it ran: a failed start, or someone pressed Stop.
            Phase::Down if seen_moving => Decision::Failed,
            _ => Decision::Wait,
        },
        Action::Restart => match now.phase {
            Phase::Up if seen_moving || now.started_ms != before.started_ms => Decision::Reached,
            Phase::Crashed if changed => Decision::Failed,
            _ => Decision::Wait,
        },
        Action::Stop => match now.phase {
            Phase::Down => Decision::Reached,
            _ => Decision::Wait,
        },
    }
}

/// Carries out a control request.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `action` - start, stop or restart.
/// * `target` - one name, or every project.
/// * `timeout` - how long to wait for the outcome.
///
/// Returns one outcome per target, or a not-found failure for an unknown name.
pub(super) fn control(
    core: &CoreHandle,
    snapshot: &Snapshot,
    action: Action,
    target: &Target,
    timeout: Duration,
) -> Result<ControlOutcome, Failure> {
    let targets = match target {
        Target::Named { name, kind } => vec![resolve(snapshot, name, *kind)?],
        Target::AllProjects => snapshot
            .projects
            .iter()
            .map(|view| Resolved {
                kind: TargetKind::Project,
                name: view.name().to_owned(),
            })
            .collect(),
    };
    let deadline = crate::command_pipe::deadline_after(timeout);
    // `--all` leaves out what it cannot act on and says so (roadmap 42.9): a project started
    // from a terminal, one without a start command.
    let (skipped, targets): (Vec<Resolved>, Vec<Resolved>) = match target {
        Target::AllProjects => targets
            .into_iter()
            .partition(|target| refusal(snapshot, target, action).is_some()),
        Target::Named { .. } => (Vec::new(), targets),
    };
    let mut outcomes = run_all(core, &targets, action, deadline, timeout);
    for target in &skipped {
        outcomes.push(skipped_outcome(snapshot, target, action));
    }
    Ok(ControlOutcome {
        action: action.word().to_owned(),
        targets: outcomes,
    })
}

/// Returns the outcome of a project `--all` left out, with why.
///
/// * `snapshot` - the snapshot.
/// * `target` - the project.
/// * `action` - what was asked.
fn skipped_outcome(snapshot: &Snapshot, target: &Resolved, action: Action) -> TargetOutcome {
    let status = observe(snapshot, target)
        .map(|observation| observation.status)
        .unwrap_or_default();
    let reason = refusal(snapshot, target, action).unwrap_or_default();
    let mut done = outcome(
        target,
        true,
        &status,
        format!("Skipped {}: {reason}", target.name),
    );
    done.skipped = true;
    done
}

/// Stops every project, then every database instance, Mailpit and the Web proxy, as Stop
/// does for each; the app stays open. Only what is not stopped yet is listed.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `timeout` - how long to wait for everything to stop.
///
/// Returns one outcome per project, instance or service that was stopped.
pub(super) fn poweroff(
    core: &CoreHandle,
    snapshot: &Snapshot,
    timeout: Duration,
) -> ControlOutcome {
    let deadline = crate::command_pipe::deadline_after(timeout);
    let mut projects = Vec::new();
    for view in &snapshot.projects {
        // A process started from a terminal is not PenDevo's to stop.
        if view.status == crate::api::ProjectStatus::InTerminal {
            continue;
        }
        projects.push(Resolved {
            kind: TargetKind::Project,
            name: view.name().to_owned(),
        });
    }
    let projects = still_up(snapshot, projects);
    let mut targets = run_all(core, &projects, Action::Stop, deadline, timeout);

    let snapshot = core.snapshot();
    let mut others = Vec::new();
    for view in &snapshot.instances {
        others.push(Resolved {
            kind: TargetKind::Instance,
            name: view.name().to_owned(),
        });
    }
    for name in [MAILPIT, PROXY] {
        others.push(Resolved {
            kind: TargetKind::Service,
            name: name.to_owned(),
        });
    }
    let others = still_up(&snapshot, others);
    targets.extend(run_all(core, &others, Action::Stop, deadline, timeout));
    ControlOutcome {
        action: "poweroff".to_owned(),
        targets,
    }
}

/// Keeps the targets that are not stopped.
///
/// * `snapshot` - the snapshot.
/// * `targets` - the targets.
fn still_up(snapshot: &Snapshot, targets: Vec<Resolved>) -> Vec<Resolved> {
    targets
        .into_iter()
        .filter(|target| {
            observe(snapshot, target).is_some_and(|observation| observation.phase != Phase::Down)
        })
        .collect()
}

/// Acts on several targets at once and waits for all of them.
///
/// * `core` - the handle to the engine.
/// * `targets` - the targets.
/// * `action` - start, stop or restart.
/// * `deadline` - when the wait ends.
/// * `timeout` - the whole wait, for messages.
///
/// Returns the outcomes in the order of `targets`.
fn run_all(
    core: &CoreHandle,
    targets: &[Resolved],
    action: Action,
    deadline: Instant,
    timeout: Duration,
) -> Vec<TargetOutcome> {
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for target in targets {
            let client = crate::command_pipe::current_client();
            handles.push(scope.spawn(move || {
                let _watch = crate::command_pipe::ClientWatch::adopt(client);
                control_one(core, target, action, deadline, timeout)
            }));
        }
        let mut outcomes = Vec::new();
        for (handle, target) in handles.into_iter().zip(targets) {
            match handle.join() {
                Ok(outcome) => outcomes.push(outcome),
                Err(_) => outcomes.push(outcome(
                    target,
                    false,
                    "unknown",
                    format!(
                        "PenDevo could not {} {}. Run `pendevo logs {}` to see why, then run \
                         the command again.",
                        action.word(),
                        target.name,
                        target.name
                    ),
                )),
            }
        }
        outcomes
    })
}

/// Makes an outcome without an address or log lines.
///
/// * `target` - the target.
/// * `ok` - it reached the state asked for.
/// * `status` - its status.
/// * `message` - what happened.
fn outcome(target: &Resolved, ok: bool, status: &str, message: String) -> TargetOutcome {
    TargetOutcome {
        name: target.name.clone(),
        kind: target.kind,
        ok,
        status: status.to_owned(),
        message,
        url: None,
        direct_url: None,
        url_note: None,
        log_lines: Vec::new(),
        problems: Vec::new(),
        skipped: false,
        timed_out: false,
    }
}

/// Fills in the addresses of a target that runs: the address through the Web proxy, and
/// for a project its own address and why the proxy's does not answer, if it does not.
///
/// * `snapshot` - the snapshot that shows it running.
/// * `target` - the target.
/// * `done` - its outcome.
fn add_addresses(snapshot: &Snapshot, target: &Resolved, done: &mut TargetOutcome) {
    done.url = target_url(snapshot, target);
    if target.kind == TargetKind::Project
        && let Ok(view) = find_project(snapshot, &target.name)
    {
        done.direct_url = Some(direct_url(&view.project));
        done.url_note = url_note(snapshot, &view.project);
    }
}

/// Waits while the Web proxy starts or stops, so a project that runs is reported with the
/// proxy's outcome: the proxy starts with a project (design updates AR) and may still be
/// starting when the project runs.
///
/// * `core` - the handle to the engine.
/// * `deadline` - when the wait ends.
///
/// Returns the latest snapshot.
fn wait_for_proxy(core: &CoreHandle, deadline: Instant) -> Arc<Snapshot> {
    loop {
        let snapshot = core.snapshot();
        let proxy = Resolved {
            kind: TargetKind::Service,
            name: PROXY.to_owned(),
        };
        let moving = observe(&snapshot, &proxy)
            .is_some_and(|observation| observation.phase == Phase::Moving);
        if !moving || crate::command_pipe::time_is_up(deadline) {
            return snapshot;
        }
        std::thread::sleep(POLL);
    }
}

/// Returns why the app does not do this for the target, as the UI's disabled buttons say.
///
/// * `snapshot` - the snapshot.
/// * `target` - the target.
/// * `action` - start, stop or restart.
///
/// Returns the reason, or `None` when the action can go ahead.
fn refusal(snapshot: &Snapshot, target: &Resolved, action: Action) -> Option<String> {
    let starts = action != Action::Stop;
    match target.kind {
        TargetKind::Project => {
            let view = snapshot
                .projects
                .iter()
                .find(|view| view.name() == target.name)?;
            match view.status {
                crate::api::ProjectStatus::NotSetUp if starts => Some(format!(
                    "{} has no start command yet. Open it in PenDevo and choose one.",
                    target.name
                )),
                crate::api::ProjectStatus::InTerminal if action != Action::Start => {
                    let process = match &view.terminal_process {
                        Some(process) => format!(" ({}, PID {})", process.image, process.pid),
                        None => String::new(),
                    };
                    Some(format!(
                        "{} is served by a process started from a terminal{process}. Stop it in \
                         that terminal.",
                        target.name
                    ))
                }
                _ => None,
            }
        }
        TargetKind::Instance => None,
        TargetKind::Service => {
            let service = if target.name == PROXY {
                &snapshot.proxy
            } else {
                &snapshot.mailpit
            };
            if service.version.is_some() || !starts {
                return None;
            }
            let (label, kind) = if target.name == PROXY {
                ("The Web proxy", crate::catalog::ComponentKind::Nginx)
            } else {
                ("Mailpit", crate::catalog::ComponentKind::Mailpit)
            };
            Some(format!(
                "{label} is not installed. Install it on the Components page of PenDevo, or \
                 with `{}`.",
                crate::command_pipe::components::install_command(snapshot, kind)
            ))
        }
    }
}

/// Returns the commands the UI sends for an action on a target.
///
/// * `target` - the target.
/// * `action` - start, stop or restart (a restart of the Web proxy is a stop and a start,
///   handled by the caller).
fn commands(target: &Resolved, action: Action) -> Vec<Command> {
    match target.kind {
        TargetKind::Project => {
            let Ok(id) = ProjectId::new(&target.name) else {
                return Vec::new();
            };
            vec![match action {
                Action::Start => Command::StartProject(id),
                Action::Stop => Command::StopProject(id),
                Action::Restart => Command::RestartProject(id),
            }]
        }
        TargetKind::Instance => {
            let name = target.name.clone();
            vec![match action {
                Action::Start => Command::StartInstance(name),
                Action::Stop => Command::StopInstance(name),
                Action::Restart => Command::RestartInstance(name),
            }]
        }
        TargetKind::Service if target.name == PROXY => match action {
            Action::Start => vec![Command::StartProxy],
            Action::Stop => vec![Command::StopProxy],
            Action::Restart => Vec::new(),
        },
        TargetKind::Service => vec![match action {
            Action::Start => Command::StartMailpit,
            Action::Stop => Command::StopMailpit,
            Action::Restart => Command::RestartMailpit,
        }],
    }
}

/// Waits until a target that starts, stops or is busy has settled.
///
/// * `core` - the handle to the engine.
/// * `target` - the target.
/// * `deadline` - when the wait ends.
/// * `timeout` - the whole wait, for messages.
///
/// Returns where it stands, or the outcome when it is gone or did not settle in time.
fn settle(
    core: &CoreHandle,
    target: &Resolved,
    deadline: Instant,
    timeout: Duration,
) -> Result<Observation, Box<TargetOutcome>> {
    loop {
        let snapshot = core.snapshot();
        let Some(observation) = observe(&snapshot, target) else {
            return Err(Box::new(outcome(
                target,
                false,
                "missing",
                format!(
                    "{} is gone: it was deleted or removed. Run `pendevo list` to see what \
                     is there.",
                    target.name
                ),
            )));
        };
        if observation.phase != Phase::Moving {
            return Ok(observation);
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(Box::new(timed_out(target, &observation, timeout)));
        }
        std::thread::sleep(POLL);
    }
}

/// Returns whether a stop is sent at once to a target that is starting: a database instance
/// that initializes, starts or restarts, which the engine stops mid-start (roadmap 42.7).
/// Every other target that is busy is waited for first.
///
/// * `target` - the target.
/// * `action` - what was asked.
/// * `now` - where it stands.
fn stops_while_starting(target: &Resolved, action: Action, now: &Observation) -> bool {
    action == Action::Stop
        && target.kind == TargetKind::Instance
        && matches!(
            now.status.as_str(),
            "initializing" | "starting" | "restarting"
        )
}

/// Returns the outcome of a wait that ran out of time.
///
/// * `target` - the target.
/// * `observation` - where it stands.
/// * `timeout` - the whole wait.
fn timed_out(target: &Resolved, observation: &Observation, timeout: Duration) -> TargetOutcome {
    let mut done = outcome(
        target,
        false,
        &observation.status,
        format!(
            "{} is still {} after {} s; it goes on in PenDevo. Run `pendevo logs {}` to see \
             what it does, or wait and check `pendevo list`.",
            target.name,
            observation.status.replace('_', " "),
            timeout.as_secs(),
            target.name
        ),
    );
    done.timed_out = true;
    done
}

/// Starts, stops or restarts one target and waits for the outcome. A project that did not
/// start or restart gets what needs a look in it, checked once more (roadmap 37.5).
///
/// * `core` - the handle to the engine.
/// * `target` - the target.
/// * `action` - start, stop or restart.
/// * `deadline` - when the wait ends.
/// * `timeout` - the whole wait, for messages.
///
/// Returns the outcome.
fn control_one(
    core: &CoreHandle,
    target: &Resolved,
    action: Action,
    deadline: Instant,
    timeout: Duration,
) -> TargetOutcome {
    let mut done = act_on_one(core, target, action, deadline, timeout);
    if !done.ok && action != Action::Stop && target.kind == TargetKind::Project {
        let snapshot = checked_snapshot(core, &core.snapshot(), &target.name);
        if let Ok(view) = find_project(&snapshot, &target.name) {
            done.problems = project_problems(view);
        }
    }
    done
}

/// Starts, stops or restarts one target and waits for the outcome, without the problems.
///
/// * `core` - the handle to the engine.
/// * `target` - the target.
/// * `action` - start, stop or restart.
/// * `deadline` - when the wait ends.
/// * `timeout` - the whole wait, for messages.
///
/// Returns the outcome.
fn act_on_one(
    core: &CoreHandle,
    target: &Resolved,
    action: Action,
    deadline: Instant,
    timeout: Duration,
) -> TargetOutcome {
    if let Some(reason) = refusal(&core.snapshot(), target, action) {
        let status = observe(&core.snapshot(), target)
            .map(|observation| observation.status)
            .unwrap_or_default();
        return outcome(target, false, &status, reason);
    }
    // Stop of a database instance that is starting stops it at once, as Stop in the app
    // does, instead of waiting for the start to end (roadmap 42.7).
    let stops_a_start =
        observe(&core.snapshot(), target).filter(|now| stops_while_starting(target, action, now));
    let before = match stops_a_start {
        Some(now) => now,
        None => match settle(core, target, deadline, timeout) {
            Ok(before) => before,
            Err(outcome) => return *outcome,
        },
    };
    let action = if action == Action::Restart && before.phase != Phase::Up {
        Action::Start
    } else {
        action
    };
    match (action, before.phase) {
        (Action::Start, Phase::Up) => {
            let mut done = outcome(
                target,
                true,
                &before.status,
                format!("{} was already running.", target.name),
            );
            let snapshot = wait_for_proxy(core, deadline);
            add_addresses(&snapshot, target, &mut done);
            return wait_until_answering(core, target, deadline, timeout, done);
        }
        (Action::Stop, Phase::Down) => {
            return outcome(
                target,
                true,
                &before.status,
                format!("{} was already stopped.", target.name),
            );
        }
        _ => {}
    }
    // The Web proxy has no Restart button: it is stopped and started again.
    if action == Action::Restart && target.kind == TargetKind::Service && target.name == PROXY {
        let stopped = act_on_one(core, target, Action::Stop, deadline, timeout);
        if !stopped.ok {
            return stopped;
        }
        let mut started = act_on_one(core, target, Action::Start, deadline, timeout);
        if started.ok {
            started.message = format!("{} restarted and is running.", target.name);
        }
        return started;
    }

    let notice_mark = core
        .snapshot()
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0);
    for command in commands(target, action) {
        core.send(command);
    }
    let mut changed = false;
    let mut seen_moving = false;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return outcome(
                target,
                false,
                &before.status,
                "PenDevo is closing and stops its services. Start PenDevo again once it has \
                 closed, then run the command again."
                    .to_owned(),
            );
        }
        let Some(now) = observe(&snapshot, target) else {
            return outcome(
                target,
                false,
                "missing",
                format!(
                    "{} is gone: it was deleted or removed. Run `pendevo list` to see what \
                     is there.",
                    target.name
                ),
            );
        };
        let noticed = snapshot
            .notices
            .iter()
            .any(|notice| notice.id > notice_mark && notice.text.contains(&target.name));
        changed = changed || now != before || noticed;
        seen_moving = seen_moving || now.phase == Phase::Moving;
        match decide(action, &before, &now, changed, seen_moving) {
            Decision::Reached => {
                let snapshot = if target.kind == TargetKind::Project {
                    wait_for_proxy(core, deadline)
                } else {
                    snapshot
                };
                let done = reached(&snapshot, target, action, &now);
                if action == Action::Stop {
                    return done;
                }
                return wait_until_answering(core, target, deadline, timeout, done);
            }
            Decision::Failed => return failed(core, target, &now),
            Decision::Wait => {}
        }
        if crate::command_pipe::time_is_up(deadline) {
            return timed_out(target, &now, timeout);
        }
    }
}

/// Returns the outcome of a target that reached the state asked for.
///
/// * `snapshot` - the snapshot that shows it.
/// * `target` - the target.
/// * `action` - what was asked.
/// * `now` - where it stands.
fn reached(
    snapshot: &Snapshot,
    target: &Resolved,
    action: Action,
    now: &Observation,
) -> TargetOutcome {
    let message = match action {
        Action::Start => format!("{} is running.", target.name),
        Action::Restart => format!("{} restarted and is running.", target.name),
        Action::Stop => format!("{} is stopped.", target.name),
    };
    let mut done = outcome(target, true, &now.status, message);
    if action != Action::Stop {
        add_addresses(snapshot, target, &mut done);
    }
    done
}

/// Waits until a project that runs answers HTTP: first its own web server or dev server,
/// then the Web proxy when it runs, so the address the command prints opens at once. Any
/// HTTP status counts as an answer. Other targets and failed outcomes pass through.
///
/// * `core` - the handle to the engine.
/// * `target` - the target.
/// * `deadline` - when the wait ends.
/// * `timeout` - the whole wait, for messages.
/// * `done` - the outcome of the start or restart.
///
/// Returns the outcome, turned into a failure with the last log lines when an address gave
/// no HTTP answer in time.
fn wait_until_answering(
    core: &CoreHandle,
    target: &Resolved,
    deadline: Instant,
    timeout: Duration,
    mut done: TargetOutcome,
) -> TargetOutcome {
    if target.kind != TargetKind::Project || !done.ok {
        return done;
    }
    let snapshot = core.snapshot();
    let Ok(view) = find_project(&snapshot, &target.name) else {
        return done;
    };
    let host = view.project.domain.clone();
    let direct = direct_url(&view.project);
    let backend = SocketAddr::from(([127, 0, 0, 1], view.project.backend_port().0));
    // A project that crashes or stops meanwhile ends the wait, and so does a client that has
    // gone; a short busy spell does not.
    let runs = || {
        !crate::command_pipe::client_gone()
            && observe(&core.snapshot(), target).is_some_and(|observation| {
                observation.phase != Phase::Crashed && observation.phase != Phase::Down
            })
    };
    if wait_for_answer(backend, &host, deadline, &runs).is_none() {
        if let Some(now) = observe(&core.snapshot(), target)
            && (now.phase == Phase::Crashed || now.phase == Phase::Down)
        {
            return failed(core, target, &now);
        }
        let message = format!(
            "{name} runs, but {direct} gave no HTTP answer within {seconds} s. Run \
             `pendevo logs {name}` to see what it does. A dev server that builds the page \
             on its first request may need longer: `pendevo start {name} --timeout 300`.",
            name = target.name,
            seconds = timeout.as_secs()
        );
        return not_answering(&snapshot, target, done, message);
    }
    if service_status_word(&snapshot.proxy) == "running" {
        let mut proxy_ports = vec![snapshot.settings.proxy.port];
        if snapshot.https.is_on() {
            // No TLS needed: Nginx answers plain HTTP on its HTTPS port with a 400.
            proxy_ports.push(snapshot.https.port);
        }
        let all_answer = proxy_ports.iter().all(|port| {
            let proxy = SocketAddr::from(([127, 0, 0, 1], port.0));
            wait_for_answer(proxy, &host, deadline, &runs).is_some()
        });
        if !all_answer {
            let url = done.url.clone().unwrap_or_else(|| host.clone());
            let message = format!(
                "{name} answers on {direct}, but {url} through the Web proxy gave no HTTP \
                 answer within {seconds} s. Open {direct} instead, and run \
                 `pendevo logs proxy` to see why.",
                name = target.name,
                seconds = timeout.as_secs()
            );
            return not_answering(&snapshot, target, done, message);
        }
    }
    // The engine's own check may not have its answer yet: this answer ends it, and the
    // command returns once the engine shows the project as running.
    if let Ok(id) = ProjectId::new(&target.name) {
        core.send(Command::HttpAnswered(id));
    }
    let settle = Instant::now() + ENGINE_SETTLE;
    loop {
        if let Some(now) = observe(&core.snapshot(), target)
            && now.status != project_status_word(ProjectStatus::Starting)
        {
            done.status = now.status;
            break;
        }
        if Instant::now() >= settle {
            break;
        }
        std::thread::sleep(POLL);
    }
    done
}

/// Turns the outcome of a project that runs into a failure because an address gave no HTTP
/// answer, with the last log lines.
///
/// * `snapshot` - the snapshot, for the log files.
/// * `target` - the target.
/// * `done` - the outcome so far.
/// * `message` - what did not answer and what to do next.
fn not_answering(
    snapshot: &Snapshot,
    target: &Resolved,
    mut done: TargetOutcome,
    message: String,
) -> TargetOutcome {
    done.ok = false;
    done.message = message;
    done.log_lines = last_lines(&failure_log_files(snapshot, target), FAILURE_LOG_LINES);
    done
}

/// Returns the outcome of a crash or a failed start, with the last log lines.
///
/// * `core` - the handle to the engine.
/// * `target` - the target.
/// * `now` - where it stands.
fn failed(core: &CoreHandle, target: &Resolved, now: &Observation) -> TargetOutcome {
    std::thread::sleep(LOG_SETTLE);
    let snapshot = core.snapshot();
    let what = match &now.error {
        Some(error) => format!("{} did not start: {error}", target.name),
        None if now.phase == Phase::Down => format!("{} stopped before it ran.", target.name),
        None => format!("{} crashed.", target.name),
    };
    let mut done = outcome(
        target,
        false,
        &now.status,
        format!(
            "{what} The last log lines are below; fix the cause and run `pendevo start {}` \
             again.",
            target.name
        ),
    );
    done.log_lines = last_lines(&failure_log_files(&snapshot, target), FAILURE_LOG_LINES);
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(phase: Phase, started_ms: Option<u64>) -> Observation {
        Observation {
            phase,
            status: String::new(),
            started_ms,
            error: None,
        }
    }

    /// `--all` skips a project started from a terminal (stop, restart) and one without a start
    /// command (start, restart), and says why (roadmap 42.9); a wait that runs out is marked,
    /// so the command reports still_running.
    #[test]
    fn all_skips_what_it_cannot_act_on() {
        use crate::api::ProjectStatus;
        use crate::command_pipe::answers::tests::project;
        let snapshot = Snapshot {
            projects: vec![
                project("shell", ProjectStatus::InTerminal),
                project("draft", ProjectStatus::NotSetUp),
                project("shop", ProjectStatus::Running),
            ],
            ..Snapshot::default()
        };
        let target = |name: &str| Resolved {
            kind: TargetKind::Project,
            name: name.to_owned(),
        };
        assert!(refusal(&snapshot, &target("shell"), Action::Stop).is_some());
        assert!(refusal(&snapshot, &target("shell"), Action::Start).is_none());
        assert!(refusal(&snapshot, &target("draft"), Action::Start).is_some());
        assert!(refusal(&snapshot, &target("draft"), Action::Stop).is_none());
        assert!(refusal(&snapshot, &target("shop"), Action::Restart).is_none());
        let skipped = skipped_outcome(&snapshot, &target("draft"), Action::Restart);
        assert!(skipped.ok && skipped.skipped);
        assert!(
            skipped
                .message
                .starts_with("Skipped draft: draft has no start command"),
            "{}",
            skipped.message
        );
        let observation = Observation {
            phase: Phase::Moving,
            status: "starting".to_owned(),
            started_ms: None,
            error: None,
        };
        let late = timed_out(&target("shop"), &observation, Duration::from_secs(5));
        assert!(late.timed_out && !late.ok);
        assert!(
            late.message.contains("it goes on in PenDevo"),
            "{}",
            late.message
        );
    }

    /// `pendevo stop` of a database instance that is starting stops it at once (roadmap
    /// 42.7); a project, or an instance that is stopping, is waited for first.
    #[test]
    fn stop_of_a_starting_instance_is_sent_at_once() {
        let instance = Resolved {
            kind: TargetKind::Instance,
            name: "mysql-8.4".to_owned(),
        };
        let project = Resolved {
            kind: TargetKind::Project,
            name: "shop".to_owned(),
        };
        let with = |status: &str| Observation {
            phase: Phase::Moving,
            status: status.to_owned(),
            started_ms: None,
            error: None,
        };
        for status in ["initializing", "starting", "restarting"] {
            assert!(stops_while_starting(&instance, Action::Stop, &with(status)));
        }
        assert!(!stops_while_starting(
            &instance,
            Action::Stop,
            &with("stopping")
        ));
        assert!(!stops_while_starting(
            &instance,
            Action::Start,
            &with("starting")
        ));
        assert!(!stops_while_starting(
            &project,
            Action::Stop,
            &with("starting")
        ));
    }

    #[test]
    fn a_start_ends_running_or_with_a_new_crash() {
        let stopped = seen(Phase::Down, None);
        assert_eq!(
            decide(
                Action::Start,
                &stopped,
                &seen(Phase::Up, Some(5)),
                true,
                true
            ),
            Decision::Reached
        );
        assert_eq!(
            decide(Action::Start, &stopped, &stopped, false, false),
            Decision::Wait
        );
        assert_eq!(
            decide(Action::Start, &stopped, &stopped, true, true),
            Decision::Failed,
            "stopped again after it started"
        );
        // A crash from before the command is not this start's outcome.
        let crashed = seen(Phase::Crashed, Some(1));
        assert_eq!(
            decide(Action::Start, &crashed, &crashed, false, false),
            Decision::Wait
        );
        assert_eq!(
            decide(Action::Start, &crashed, &crashed, true, false),
            Decision::Failed
        );
    }

    #[test]
    fn a_restart_ends_only_after_a_new_start() {
        let running = seen(Phase::Up, Some(1));
        assert_eq!(
            decide(Action::Restart, &running, &running, false, false),
            Decision::Wait
        );
        assert_eq!(
            decide(
                Action::Restart,
                &running,
                &seen(Phase::Up, Some(2)),
                true,
                false
            ),
            Decision::Reached
        );
        assert_eq!(
            decide(Action::Restart, &running, &running, true, true),
            Decision::Reached
        );
        assert_eq!(
            decide(
                Action::Restart,
                &running,
                &seen(Phase::Crashed, Some(2)),
                true,
                true
            ),
            Decision::Failed
        );
    }

    #[test]
    fn a_stop_ends_once_stopped() {
        let running = seen(Phase::Up, Some(1));
        assert_eq!(
            decide(Action::Stop, &running, &running, false, false),
            Decision::Wait
        );
        assert_eq!(
            decide(
                Action::Stop,
                &running,
                &seen(Phase::Down, Some(1)),
                true,
                true
            ),
            Decision::Reached
        );
    }
}
