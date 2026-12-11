//! The app's side of the command pipe (roadmap 22.1): one thread waits for clients, and each
//! connection is answered on its own thread from the engine's snapshot.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, OpenTarget, Snapshot};
use crate::clock::now_ms;
use crate::command_pipe::answers::{
    describe, find_project, last_lines, list, log_files, project_for_folder, proxy_url, resolve,
};
use crate::command_pipe::check::checked_snapshot;
use crate::command_pipe::components::{
    component_list, install_component, php_extensions, refresh_catalog, rescan,
};
use crate::command_pipe::control::{control, poweroff};
use crate::command_pipe::databases::{
    NewDatabaseRequest, TaskRequest, create_database, database_backups, database_list,
    database_task, delete_backup, restore_database, write_database_env,
};
use crate::command_pipe::parked::{park, parked_list, unpark};
use crate::command_pipe::projects::{
    create_choices, create_project, delete_project, project_config, project_live,
};
use crate::command_pipe::protocol::{
    Answer, Failure, FailureKind, Hello, LogEntry, LogLines, PROTOCOL, Progress, Reply, ReplyLine,
    Request, RequestLine, TargetKind,
};
use crate::command_pipe::share::{share_project, stop_share};
use crate::command_pipe::update::{check_for_updates, install_update, update_status};
use crate::logs::tail::MAX_LINES;
use crate::platform::windows::{listen_pipe, open_pipe, pipe_closed};
use crate::sync::lock;

/// The longest request line read; anything longer is not a request of this protocol.
const MAX_REQUEST_BYTES: u64 = 64 * 1024;

/// How long a request waits for the app to finish loading.
const LOAD_WAIT: Duration = Duration::from_secs(120);

/// How often a followed log is checked for new lines.
const FOLLOW_POLL: Duration = Duration::from_millis(250);

/// How long the server waits after a failed accept before it tries again.
const ACCEPT_RETRY: Duration = Duration::from_secs(1);

/// The running command pipe. It stops taking clients when dropped; connections being
/// answered finish on their own.
#[derive(Debug)]
pub struct PipeServer {
    name: String,
    stop: Arc<AtomicBool>,
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // The listening thread waits for a client: one more connection wakes it up.
        let _ = open_pipe(&self.name);
    }
}

/// Serves the current user's command pipe for the running app.
///
/// * `core` - the handle to the engine.
///
/// Returns the server, or the OS error (for example when another program already serves
/// the pipe).
pub fn serve(core: CoreHandle) -> std::io::Result<PipeServer> {
    serve_named(&super::pipe_name()?, core)
}

/// Serves a command pipe of the given name, so tests never meet a real PenDevo.
///
/// * `name` - the pipe name.
/// * `core` - the handle to the engine.
///
/// Returns the server, or the OS error.
pub fn serve_named(name: &str, core: CoreHandle) -> std::io::Result<PipeServer> {
    let mut listener = listen_pipe(name)?;
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("pendevo-command-pipe".to_owned())
        .spawn(move || {
            loop {
                let accepted = listener.accept();
                if thread_stop.load(Ordering::SeqCst) {
                    return;
                }
                match accepted {
                    Ok(pipe) => {
                        let core = core.clone();
                        let spawned = std::thread::Builder::new()
                            .name("pendevo-command".to_owned())
                            .spawn(move || serve_connection(pipe, &core));
                        if let Err(error) = spawned {
                            tracing::warn!("cannot answer a pendevo command: {error}");
                        }
                    }
                    Err(error) => {
                        tracing::warn!("the command pipe cannot take a client: {error}");
                        std::thread::sleep(ACCEPT_RETRY);
                    }
                }
            }
        })?;
    Ok(PipeServer {
        name: name.to_owned(),
        stop,
    })
}

/// Answers one connection: reads its request line and writes the reply, or for a followed
/// log every new line until the client goes.
///
/// * `pipe` - the connection.
/// * `core` - the handle to the engine.
fn serve_connection(pipe: File, core: &CoreHandle) {
    let Ok(reading) = pipe.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reading.take(MAX_REQUEST_BYTES));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut writer = pipe;
    // Every wait below ends when the client goes (roadmap 42.3).
    let _watch = super::ClientWatch::start(&writer);
    match read_request(&line) {
        Err(failure) => {
            let _ = write_reply(&mut writer, Reply::Failure(failure));
        }
        Ok(Request::Logs {
            name,
            kind,
            tail,
            follow: true,
        }) => follow_logs(&mut writer, core, &name, kind, tail),
        Ok(request) => {
            let mut send_progress = |progress: Progress| {
                let _ = write_reply(&mut writer, Reply::Progress(progress));
            };
            let reply = match answer_with_progress(core, request, &mut send_progress) {
                Ok(answer) => Reply::Answer(answer),
                Err(failure) => Reply::Failure(failure),
            };
            let _ = write_reply(&mut writer, reply);
        }
    }
    // Waits until the client has read everything before the connection closes.
    let _ = writer.sync_all();
}

/// Reads a request line and checks its protocol version.
///
/// * `line` - the line the client sent.
///
/// Returns the request, or the failure to send back.
pub(super) fn read_request(line: &str) -> Result<Request, Failure> {
    let value: serde_json::Value = serde_json::from_str(line.trim()).map_err(|error| {
        Failure::new(
            FailureKind::BadRequest,
            format!(
                "PenDevo could not read the request: {error}. Use the pendevo command that \
                 came with the running PenDevo."
            ),
        )
    })?;
    let protocol = value.get("protocol").and_then(serde_json::Value::as_u64);
    if protocol != Some(u64::from(PROTOCOL)) {
        let theirs = match protocol {
            Some(protocol) => format!("protocol {protocol}"),
            None => "no protocol version".to_owned(),
        };
        return Err(Failure::new(
            FailureKind::ProtocolMismatch,
            format!(
                "This pendevo command speaks {theirs}, but the running PenDevo {} speaks \
                 protocol {PROTOCOL}. Use the pendevo command that came with the running \
                 PenDevo, or quit PenDevo and start the new one.",
                crate::VERSION
            ),
        ));
    }
    let line: RequestLine = serde_json::from_value(value).map_err(|error| {
        Failure::new(
            FailureKind::BadRequest,
            format!(
                "PenDevo {} does not know this request: {error}. Use the pendevo command \
                 that came with it.",
                crate::VERSION
            ),
        )
    })?;
    Ok(line.request)
}

/// Writes one reply line.
///
/// * `writer` - the connection.
/// * `reply` - the reply.
///
/// Returns the write error, for example when the client has gone.
fn write_reply(writer: &mut File, reply: Reply) -> std::io::Result<()> {
    let line = ReplyLine {
        protocol: PROTOCOL,
        reply,
    };
    let mut text = serde_json::to_string(&line).map_err(std::io::Error::other)?;
    text.push('\n');
    writer.write_all(text.as_bytes())
}

/// Returns who answers: PenDevo's version, process and folder, and whether it has loaded.
///
/// * `snapshot` - the engine's latest snapshot.
pub(super) fn hello(snapshot: &Snapshot) -> Hello {
    let load_failed = snapshot
        .loading
        .as_ref()
        .and_then(|loading| loading.failed.clone());
    Hello {
        protocol: PROTOCOL,
        version: crate::VERSION.to_owned(),
        pid: std::process::id(),
        root: snapshot.folders.root.clone(),
        loaded: snapshot.loading.is_none(),
        load_failed,
        opening: snapshot.opening.clone(),
    }
}

/// Waits until the engine has loaded and returns its snapshot.
///
/// * `core` - the handle to the engine.
/// * `wait` - the longest wait.
///
/// Returns the first full snapshot, or a failure when the load failed, did not end in time
/// or the app is closing.
pub(super) fn wait_until_loaded(core: &CoreHandle, wait: Duration) -> Result<Snapshot, Failure> {
    let started = Instant::now();
    loop {
        let snapshot = core.snapshot();
        match &snapshot.loading {
            Some(loading) => {
                if let Some(failed) = &loading.failed {
                    return Err(Failure::new(
                        FailureKind::NotLoaded,
                        format!("{failed} Open PenDevo to see why."),
                    ));
                }
            }
            None => {
                if snapshot.closing.is_some() {
                    return Err(closing_failure());
                }
                return Ok((*snapshot).clone());
            }
        }
        if started.elapsed() >= wait || super::client_gone() {
            return Err(Failure::new(
                FailureKind::NotLoaded,
                format!(
                    "PenDevo is still loading after {} s. Try again in a moment.",
                    wait.as_secs()
                ),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Returns the failure of a request that comes while PenDevo closes.
pub(super) fn closing_failure() -> Failure {
    Failure::new(
        FailureKind::Closing,
        "PenDevo is closing and stops its services. Start it again once it has closed.",
    )
}

/// Carries out a request that gets one answer, handing the steps of long work (downloads)
/// to `progress` before the answer.
///
/// * `core` - the handle to the engine.
/// * `request` - the request.
/// * `progress` - where progress lines go.
///
/// Returns the answer, or why it was not carried out.
pub(super) fn answer_with_progress(
    core: &CoreHandle,
    request: Request,
    progress: &mut dyn FnMut(Progress),
) -> Result<Answer, Failure> {
    if request == Request::Hello {
        return Ok(Answer::Hello(hello(&core.snapshot())));
    }
    if request == Request::UpdateStatus {
        return Ok(Answer::Update(Box::new(update_status(&core.snapshot()))));
    }
    let snapshot = wait_until_loaded(core, LOAD_WAIT)?;
    match request {
        Request::Hello => Ok(Answer::Hello(hello(&snapshot))),
        Request::UpdateStatus => Ok(Answer::Update(Box::new(update_status(&snapshot)))),
        Request::CheckForUpdates {
            timeout_secs,
            keep_skipped,
        } => check_for_updates(core, Duration::from_secs(timeout_secs), keep_skipped)
            .map(|status| Answer::Update(Box::new(status))),
        Request::InstallUpdate {
            version,
            timeout_secs,
        } => install_update(
            core,
            &snapshot,
            &version,
            Duration::from_secs(timeout_secs),
            progress,
        )
        .map(|status| Answer::Update(Box::new(status))),
        Request::List => Ok(Answer::List(list(&snapshot))),
        Request::Describe { project } => {
            let checked = checked_snapshot(core, &snapshot, &project);
            describe(&checked, &project).map(|details| Answer::Project(Box::new(details)))
        }
        Request::FindProject { folder } => {
            project_for_folder(&snapshot, &folder).map(|project| Answer::Found { project })
        }
        Request::Control {
            action,
            target,
            timeout_secs,
        } => control(
            core,
            &snapshot,
            action,
            &target,
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::Control),
        Request::Poweroff { timeout_secs } => Ok(Answer::Control(poweroff(
            core,
            &snapshot,
            Duration::from_secs(timeout_secs),
        ))),
        Request::Logs {
            name, kind, tail, ..
        } => {
            let target = resolve(&snapshot, &name, kind)?;
            let lines = last_lines(&log_files(&snapshot, &target), tail.min(MAX_LINES));
            Ok(Answer::Logs(LogLines { lines }))
        }
        Request::DatabaseList { instance } => {
            database_list(&snapshot, instance.as_deref()).map(Answer::Databases)
        }
        Request::CreateDatabase {
            target,
            charset,
            collation,
            user,
            password,
            default_user,
            write_env,
            timeout_secs,
        } => {
            let project = match (&target.project, write_env) {
                (Some(project), true) => Some(project.clone()),
                (None, true) => {
                    return Err(Failure::new(
                        FailureKind::Refused,
                        "--write-env writes the .env of the project of the current folder: run \
                         the command in the project folder.",
                    ));
                }
                (_, false) => None,
            };
            if let Some(project) = &project {
                find_project(&snapshot, project)?;
            }
            let mut created = create_database(
                core,
                &snapshot,
                &target,
                &NewDatabaseRequest {
                    charset: charset.as_deref(),
                    collation: collation.as_deref(),
                    user: user.as_deref(),
                    password: password.as_deref(),
                    default_user,
                },
                Duration::from_secs(timeout_secs),
            )?;
            if let Some(project) = &project {
                write_database_env(&core.snapshot(), project, &mut created)?;
            }
            Ok(Answer::DatabaseCreated(Box::new(created)))
        }
        Request::DropDatabase {
            target,
            timeout_secs,
        } => database_task(
            core,
            &snapshot,
            &target,
            &TaskRequest::Drop,
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::DatabaseTask),
        Request::BackupDatabase {
            target,
            timeout_secs,
        } => database_task(
            core,
            &snapshot,
            &target,
            &TaskRequest::Backup,
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::DatabaseTask),
        Request::ImportDatabase {
            target,
            file,
            backup_first,
            drop_tables,
            quick,
            user,
            timeout_secs,
        } => database_task(
            core,
            &snapshot,
            &target,
            &TaskRequest::Import {
                file,
                backup_first,
                drop_tables,
                quick,
                user,
            },
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::DatabaseTask),
        Request::RestoreDatabase {
            target,
            source,
            quick,
            user,
            timeout_secs,
        } => restore_database(
            core,
            &snapshot,
            &target,
            &source,
            quick,
            user,
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::DatabaseTask),
        Request::DatabaseBackups {
            instance,
            project,
            database,
        } => database_backups(
            &snapshot,
            instance.as_deref(),
            project.as_deref(),
            database.as_deref(),
        )
        .map(Answer::Backups),
        Request::DeleteBackup {
            instance,
            project,
            file,
            path,
            timeout_secs,
        } => delete_backup(
            core,
            &snapshot,
            instance.as_deref(),
            project.as_deref(),
            &file,
            &path,
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::BackupDeleted),
        Request::ExportDatabase {
            target,
            file,
            timeout_secs,
        } => database_task(
            core,
            &snapshot,
            &target,
            &TaskRequest::Export { file },
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::DatabaseTask),
        Request::CreateChoices => Ok(Answer::CreateChoices(create_choices(&snapshot))),
        Request::CreateProject(request) => create_project(core, &snapshot, &request, progress)
            .map(|plan| Answer::Created(Box::new(plan))),
        Request::ProjectConfig {
            project,
            changes,
            timeout_secs,
        } => project_config(
            core,
            &snapshot,
            &project,
            &changes,
            Duration::from_secs(timeout_secs),
            progress,
        )
        .map(|config| Answer::Config(Box::new(config))),
        Request::Live { project, on } => {
            project_live(core, &snapshot, &project, on).map(|status| Answer::Live(Box::new(status)))
        }
        Request::DeleteProject {
            permanent,
            project,
            timeout_secs,
        } => delete_project(
            core,
            &snapshot,
            &project,
            permanent,
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::ProjectDeleted),
        Request::Parked => Ok(Answer::Parked(parked_list(&snapshot, false, String::new()))),
        Request::Park {
            folder,
            timeout_secs,
        } => park(core, &snapshot, &folder, Duration::from_secs(timeout_secs)).map(Answer::Parked),
        Request::Unpark {
            folder,
            timeout_secs,
        } => {
            unpark(core, &snapshot, &folder, Duration::from_secs(timeout_secs)).map(Answer::Parked)
        }
        Request::ComponentList { kind } => Ok(Answer::Components(component_list(&snapshot, kind))),
        Request::InstallComponent {
            kind,
            version,
            timeout_secs,
        } => install_component(
            core,
            &snapshot,
            kind,
            &version,
            Duration::from_secs(timeout_secs),
            progress,
        )
        .map(Answer::ComponentInstalled),
        Request::RescanComponents { timeout_secs } => {
            rescan(core, Duration::from_secs(timeout_secs)).map(Answer::Rescanned)
        }
        Request::RefreshCatalog {
            kinds,
            timeout_secs,
        } => refresh_catalog(core, &kinds, Duration::from_secs(timeout_secs), progress)
            .map(Answer::CatalogChecked),
        Request::PhpExtensions {
            project,
            change,
            timeout_secs,
        } => php_extensions(
            core,
            &snapshot,
            &project,
            change.as_ref(),
            Duration::from_secs(timeout_secs),
            progress,
        )
        .map(Answer::Extensions),
        Request::Share {
            project,
            hostname,
            quick,
            timeout_secs,
        } => share_project(
            core,
            &snapshot,
            &project,
            hostname.as_deref(),
            quick,
            Duration::from_secs(timeout_secs),
        )
        .map(Answer::Shared),
        Request::StopShare {
            project,
            timeout_secs,
        } => stop_share(core, &snapshot, &project, Duration::from_secs(timeout_secs))
            .map(Answer::ShareStopped),
        Request::Launch { project } => {
            let view = find_project(&snapshot, &project)?;
            let url = proxy_url(&snapshot, &view.project.domain);
            core.send(Command::Open(OpenTarget::Url(url.clone())));
            Ok(Answer::Launched { url })
        }
    }
}

/// Sends the last log lines of a target, then each new line until the client closes the
/// pipe, the target is gone or PenDevo closes.
///
/// * `writer` - the connection.
/// * `core` - the handle to the engine.
/// * `name` - the project, instance or service.
/// * `kind` - what `name` is, when the client knows.
/// * `tail` - how many of the last lines to send first.
fn follow_logs(
    writer: &mut File,
    core: &CoreHandle,
    name: &str,
    kind: Option<TargetKind>,
    tail: usize,
) {
    let snapshot = match wait_until_loaded(core, LOAD_WAIT) {
        Ok(snapshot) => snapshot,
        Err(failure) => {
            let _ = write_reply(writer, Reply::Failure(failure));
            return;
        }
    };
    let target = match resolve(&snapshot, name, kind) {
        Ok(target) => target,
        Err(failure) => {
            let _ = write_reply(writer, Reply::Failure(failure));
            return;
        }
    };
    let started_ms = now_ms();
    let files = log_files(&snapshot, &target);
    let mut seen: HashMap<PathBuf, u64> = HashMap::new();
    for file in &files {
        seen.insert(file.path.clone(), file.added());
    }
    let lines = last_lines(&files, tail.min(MAX_LINES));
    if write_reply(writer, Reply::Answer(Answer::Logs(LogLines { lines }))).is_err() {
        return;
    }
    loop {
        std::thread::sleep(FOLLOW_POLL);
        if pipe_closed(writer) {
            return;
        }
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return;
        }
        let gone = match target.kind {
            TargetKind::Project => find_project(&snapshot, &target.name).is_err(),
            TargetKind::Instance => !snapshot
                .instances
                .iter()
                .any(|view| view.name() == target.name),
            TargetKind::Service => false,
        };
        if gone {
            return;
        }
        let mut new_lines: Vec<LogEntry> = Vec::new();
        for file in log_files(&snapshot, &target) {
            let buffer = lock(&file.buffer);
            let added = buffer.added();
            let lines = buffer.lines();
            match seen.get(&file.path) {
                Some(before) => {
                    let count =
                        usize::try_from(added.saturating_sub(*before)).unwrap_or(usize::MAX);
                    let skip = lines.len().saturating_sub(count);
                    for line in lines.iter().skip(skip) {
                        new_lines.push(entry(line));
                    }
                }
                // A log that appeared while following (a process that started since).
                None => {
                    for line in lines.iter().filter(|line| line.time_ms >= started_ms) {
                        new_lines.push(entry(line));
                    }
                }
            }
            seen.insert(file.path.clone(), added);
        }
        new_lines.sort_by_key(|line| line.time_ms);
        for line in new_lines {
            if write_reply(writer, Reply::Log(line)).is_err() {
                return;
            }
        }
    }
}

/// Turns a buffered log line into a log entry.
///
/// * `line` - the line.
fn entry(line: &crate::logs::tail::LogLine) -> LogEntry {
    LogEntry {
        time_ms: line.time_ms,
        source: line.source.to_string(),
        text: line.line.text(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_of_another_protocol_is_refused_with_what_to_do() {
        let failure = read_request(r#"{"protocol":99,"request":{"type":"list"}}"#).unwrap_err();
        assert_eq!(failure.kind, FailureKind::ProtocolMismatch);
        assert!(
            failure.message.contains("protocol 99"),
            "{}",
            failure.message
        );
        assert!(failure.message.contains("came with"), "{}", failure.message);
        let failure = read_request(r#"{"request":{"type":"list"}}"#).unwrap_err();
        assert_eq!(failure.kind, FailureKind::ProtocolMismatch);
    }

    #[test]
    fn an_unknown_or_broken_request_is_a_bad_request() {
        let failure = read_request(r#"{"protocol":1,"request":{"type":"dance"}}"#).unwrap_err();
        assert_eq!(failure.kind, FailureKind::BadRequest);
        let failure = read_request("not json").unwrap_err();
        assert_eq!(failure.kind, FailureKind::BadRequest);
        assert_eq!(
            read_request(r#"{"protocol":1,"request":{"type":"list"}}"#).unwrap(),
            Request::List
        );
    }

    #[test]
    fn hello_says_whether_the_app_has_loaded() {
        let loading = Snapshot {
            loading: Some(crate::api::StartProgress::default()),
            ..Snapshot::default()
        };
        assert!(!hello(&loading).loaded);
        let loaded = hello(&Snapshot::default());
        assert!(loaded.loaded);
        assert_eq!(loaded.protocol, PROTOCOL);
        assert_eq!(loaded.pid, std::process::id());
    }
}
