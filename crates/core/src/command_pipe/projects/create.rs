//! Running a create: the downloads it needs, the services it starts, the Create project
//! command, and what happens once the project exists.

use std::path::Path;
use std::time::{Duration, Instant};

use super::plan::{CreateWork, InstanceStep, ServiceWork};
use super::plan_create::plan_create;
use super::versions::{create_versions, first_rule_fits};
use super::{POLL, ProgressSender, SCAN_WAIT};
use crate::api::{
    Command, CoreHandle, InstanceStatus, NoticeLevel, Snapshot, Task, TaskKind, TaskState,
};
use crate::catalog::{ComponentKind, Release};
use crate::command_pipe::answers::instance_version;
use crate::command_pipe::components::{check_sources, php_extensions, refresh_missing};
use crate::command_pipe::databases::{NewDatabaseRequest, create_database};
use crate::command_pipe::protocol::{
    CreatePlan, CreateRequest, DatabaseTarget, EnvPlan, ExtensionChange, Failure, FailureKind,
    Progress,
};
use crate::command_pipe::server::closing_failure;
use crate::command_pipe::{failed, newest_notice, refused, still_running};
use crate::databases::connection::{Login, login_for};
use crate::databases::instance::Engine;
use crate::project::Template;
use crate::templates::choices::{pick_in_range, template_from_word, version_matches};
use crate::templates::env_file::{
    database_values, mailpit_values, meilisearch_values, redis_values, write_env,
};
use crate::templates::repo::{ServiceKind, read_repo};
use crate::templates::versions::VersionRange;

/// Creates a project as New project does, after working it out, and waits until it is
/// created: downloads first, then the template's files, then the save.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `request` - what the command asked for.
/// * `progress` - where progress lines go.
///
/// Returns the plan, created or (for a dry run) not, or why the project was not created.
pub(in crate::command_pipe) fn create_project(
    core: &CoreHandle,
    snapshot: &Snapshot,
    request: &CreateRequest,
    progress: &mut dyn FnMut(Progress),
) -> Result<CreatePlan, Failure> {
    // A version PenDevo does not list yet: its source is checked once first (roadmap 22.8a).
    let wait = Duration::from_secs(request.timeout_secs.max(1));
    let fresh = refresh_missing(core, snapshot, &create_versions(request), wait, progress)?;
    // The same for the ranges the repo asks for (roadmap 22.9).
    let missing = repo_versions_missing(&fresh, request);
    let fresh = check_sources(core, &fresh, &missing, wait, progress)?;
    let snapshot = &fresh;
    let CreateWork {
        mut plan,
        create,
        downloads,
        services,
        mailpit,
        extensions,
        db_connection,
    } = plan_create(snapshot, request)?;
    let name = plan.name.value.clone();
    if request.dry_run {
        let mut names: Vec<String> = downloads
            .iter()
            .map(|release| format!("{} {}", release.kind.display_name(), release.version))
            .collect();
        for service in &plan.services {
            if service.download
                && let Some(version) = &service.version
            {
                names.push(format!("{} {version}", service.service));
            }
        }
        let fetch = if names.is_empty() {
            String::new()
        } else {
            format!(" It would download {} first.", names.join(", "))
        };
        let ask = if plan.questions.is_empty() {
            String::new()
        } else {
            " It is refused until the questions are answered.".to_owned()
        };
        plan.message = format!(
            "Dry run: nothing was created. pendevo create without --dry-run creates \
             {name}.{fetch}{ask}"
        );
        plan.next = vec![without_dry_run(request)];
        return Ok(plan);
    }
    if !plan.questions.is_empty() {
        return Err(refused(format!(
            "{} Nothing was created; pendevo create --dry-run shows the whole plan.",
            plan.questions.join(" ")
        )));
    }
    let timeout = Duration::from_secs(request.timeout_secs.max(1));
    let deadline = crate::command_pipe::deadline_after(timeout);
    // The instances first, so the project's Start with names instances that exist.
    for service in &services {
        prepare_instance(core, service, deadline, progress)?;
    }
    if let Some(release) = &mailpit {
        prepare_mailpit(core, release.as_ref(), deadline, progress)?;
    }
    let task_mark = core
        .snapshot()
        .tasks
        .iter()
        .map(|task| task.id)
        .max()
        .unwrap_or(0);
    core.send(Command::CreateProject(create));
    let mut sender = ProgressSender::default();
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        let is_ours = |task: &&crate::api::Task| {
            task.id > task_mark
                && matches!(&task.kind, TaskKind::CreateProject { name: task_name } if *task_name == name)
        };
        let task = snapshot
            .tasks
            .iter()
            .find(is_ours)
            .or_else(|| snapshot.ended_creates.iter().find(is_ours));
        if let Some(task) = task {
            match &task.state {
                TaskState::Running => {
                    sender.send(&task.step, task.done_bytes, task.total_bytes, progress);
                }
                TaskState::Done => break,
                TaskState::Failed { message } => {
                    return Err(failed(format!("{name} was not created: {message}")));
                }
                TaskState::Cancelled => {
                    return Err(failed(format!(
                        "The create of {name} was cancelled in PenDevo."
                    )));
                }
            }
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(format!(
                "{name} is still being created after {} s; PenDevo goes on with it. Run \
                 pendevo describe {name} in a moment, or give a longer --timeout.",
                timeout.as_secs()
            )));
        }
    }
    plan.created = true;
    let folder = plan.folder.value.clone();
    let after = AfterCreate {
        project: &name,
        folder: &folder,
        services: &services,
        mailpit: mailpit.is_some(),
        extensions: &extensions,
        db_connection: db_connection.as_deref(),
        write_env: request.write_env,
        timeout,
    };
    let (warnings, env) = finish_create(core, &after, progress)?;
    plan.warnings.extend(warnings);
    if env.is_some() {
        plan.env = env;
    }
    plan.message = format!(
        "Project {name} created. Its code folder is {}.",
        plan.folder.value.display()
    );
    plan.next = vec![
        format!("pendevo start {name}"),
        format!("pendevo describe {name}"),
    ];
    Ok(plan)
}

/// Returns the components whose repo ranges nothing PenDevo lists fits yet, with the range,
/// so their sources are checked once before the create is worked out (roadmap 22.9).
///
/// * `snapshot` - the components and instances.
/// * `request` - what the command asked for; typed versions are not the repo's.
fn repo_versions_missing(
    snapshot: &Snapshot,
    request: &CreateRequest,
) -> Vec<(ComponentKind, String)> {
    let existing = request
        .template
        .as_deref()
        .is_none_or(|word| template_from_word(word) == Some(Template::Existing));
    let folder = request.folder.clone().or_else(|| request.current.clone());
    let Some(folder) = folder.filter(|folder| existing && folder.is_dir()) else {
        return Vec::new();
    };
    let needs = read_repo(&folder);
    let mut missing = Vec::new();
    let typed_js = request.js.as_ref().is_some_and(|js| js.version.is_some());
    let checks = [
        (ComponentKind::Php, &needs.php, request.php.is_some()),
        (
            ComponentKind::Node,
            &needs.node,
            request.node.is_some() || typed_js,
        ),
        (
            ComponentKind::Bun,
            &needs.bun,
            request.bun.is_some() || typed_js,
        ),
    ];
    for (kind, rules, typed) in checks {
        if !typed && !first_rule_fits(snapshot, kind, rules) {
            missing.push((kind, rules[0].describe()));
        }
    }
    if request.start_with.is_none() {
        for need in &needs.services {
            let (ServiceKind::Instance(engine), Some(line)) = (need.kind, &need.version) else {
                continue;
            };
            let fits = snapshot.instances.iter().any(|view| {
                view.instance.engine == engine
                    && version_matches(&instance_version(snapshot, view), line)
            });
            let range = VersionRange::line(line).unwrap_or_else(|_| VersionRange::any());
            let allows = |version: &str| range.allows(version);
            let found = pick_in_range(&snapshot.components, engine.component(), &allows, None);
            if !fits && found.is_none() {
                missing.push((engine.component(), line.clone()));
            }
        }
    }
    missing
}

/// Waits until an instance runs.
///
/// * `core` - the handle to the engine.
/// * `name` - the instance.
/// * `mark` - the newest notice before the command, to find an error notice about it.
/// * `deadline` - when the wait ends.
///
/// Returns once it runs, or why it does not.
fn wait_running(
    core: &CoreHandle,
    name: &str,
    mark: u64,
    deadline: Instant,
) -> Result<(), Failure> {
    let mut seen_busy = false;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        let refused_notice = snapshot.notices.iter().find(|notice| {
            notice.id > mark && notice.level == NoticeLevel::Error && notice.text.contains(name)
        });
        match snapshot.instances.iter().find(|view| view.name() == name) {
            Some(view) => match view.status {
                InstanceStatus::Running => return Ok(()),
                InstanceStatus::Crashed => {
                    return Err(failed(format!(
                        "The instance {name} crashed while starting. Run pendevo logs {name} to \
                         see why, fix the cause, then run the command again."
                    )));
                }
                InstanceStatus::Stopped if seen_busy => {
                    return Err(failed(format!(
                        "The instance {name} stopped while starting. Run pendevo logs {name} to \
                         see why, fix the cause, then run the command again."
                    )));
                }
                InstanceStatus::Stopped => {}
                _ => seen_busy = true,
            },
            None => {
                if let Some(notice) = refused_notice {
                    return Err(failed(format!(
                        "The instance {name} was not added: {}",
                        notice.text
                    )));
                }
            }
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(format!(
                "The instance {name} is still starting; PenDevo goes on with it. Run the command \
                 again in a moment with --start-with {name}, or give a longer --timeout."
            )));
        }
    }
}

/// Gets an instance of a create ready: a new one is added on its build (downloaded first
/// when needed) and started; a reused one is started when a database is made on it.
///
/// * `core` - the handle to the engine.
/// * `service` - the instance's work.
/// * `deadline` - when the wait ends.
/// * `progress` - where progress lines go.
///
/// Returns once it is ready, or why it is not.
fn prepare_instance(
    core: &CoreHandle,
    service: &ServiceWork,
    deadline: Instant,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    let mark = newest_notice(&core.snapshot());
    match &service.step {
        InstanceStep::Reuse { name } => {
            if service.database.is_none() {
                return Ok(());
            }
            let snapshot = core.snapshot();
            let running = snapshot
                .instances
                .iter()
                .any(|view| view.name() == name && view.status == InstanceStatus::Running);
            if running {
                return Ok(());
            }
            progress(Progress {
                step: format!("Starting {name}"),
                done_bytes: 0,
                total_bytes: None,
                source: None,
            });
            core.send(Command::StartInstance(name.clone()));
            wait_running(core, name, mark, deadline)
        }
        InstanceStep::Create {
            engine,
            name,
            build,
        } => {
            let pin = match &build.download {
                Some(release) => install_release(core, release, deadline, progress)?,
                None => build.pin.clone(),
            };
            progress(Progress {
                step: format!(
                    "Adding the {} {} instance {name}",
                    engine.display_name(),
                    build.version
                ),
                done_bytes: 0,
                total_bytes: None,
                source: None,
            });
            let mark = newest_notice(&core.snapshot());
            core.send(Command::AddInstance {
                engine: *engine,
                name: name.clone(),
                version: pin,
                port: None,
                start_on_open: false,
            });
            wait_running(core, name, mark, deadline)
        }
    }
}

/// Gets Mailpit ready: installed first when it is not, then started when it is not running.
///
/// * `core` - the handle to the engine.
/// * `release` - the release to install, when Mailpit is not installed.
/// * `deadline` - when the wait ends.
/// * `progress` - where progress lines go.
fn prepare_mailpit(
    core: &CoreHandle,
    release: Option<&Release>,
    deadline: Instant,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    if let Some(release) = release {
        install_release(core, release, deadline, progress)?;
    }
    let snapshot = core.snapshot();
    if snapshot.mailpit.pid.is_none() && !snapshot.mailpit.busy {
        core.send(Command::StartMailpit);
    }
    Ok(())
}

/// What happens after the project of a create is saved.
struct AfterCreate<'a> {
    project: &'a str,
    folder: &'a Path,
    services: &'a [ServiceWork],
    mailpit: bool,
    extensions: &'a [String],
    db_connection: Option<&'a str>,
    write_env: bool,
    timeout: Duration,
}

/// Finishes a create from the repo (roadmap 22.9): makes the database, turns the required
/// PHP extensions on as `pendevo ext enable` does, and with `--write-env` writes the
/// connection lines into `.env`. The project exists by then, so what fails here becomes a
/// warning with the command that does it by hand, not a failure.
///
/// * `core` - the handle to the engine.
/// * `after` - what to do.
/// * `progress` - where progress lines go.
///
/// Returns the warnings and the `.env` written, or a failure only when PenDevo closes.
fn finish_create(
    core: &CoreHandle,
    after: &AfterCreate<'_>,
    progress: &mut dyn FnMut(Progress),
) -> Result<(Vec<String>, Option<EnvPlan>), Failure> {
    let mut warnings = Vec::new();
    let mut values: Vec<(String, String)> = Vec::new();
    let project = after.project;
    for service in after.services {
        let name = service.name();
        if let Some(database) = &service.database {
            let snapshot = core.snapshot();
            let exists = snapshot
                .instances
                .iter()
                .find(|view| view.name() == name)
                .is_some_and(|view| view.databases.iter().any(|known| &known.name == database));
            if !exists {
                progress(Progress {
                    step: format!("Creating database {database} on {name}"),
                    done_bytes: 0,
                    total_bytes: None,
                    source: None,
                });
                let target = DatabaseTarget {
                    database: database.clone(),
                    instance: Some(name.to_owned()),
                    project: None,
                };
                let request = NewDatabaseRequest {
                    charset: None,
                    collation: None,
                    user: None,
                    password: None,
                    default_user: false,
                };
                if let Err(failure) =
                    create_database(core, &snapshot, &target, &request, after.timeout)
                {
                    if failure.kind == FailureKind::Closing {
                        return Err(failure);
                    }
                    warnings.push(format!(
                        "The database {database} was not created: {} Run pendevo db create \
                         {database} --instance {name} --write-env in the project folder.",
                        failure.message
                    ));
                    continue;
                }
            }
        }
        let snapshot = core.snapshot();
        let Some(view) = snapshot.instances.iter().find(|view| view.name() == name) else {
            continue;
        };
        let instance = &view.instance;
        match service.engine {
            Engine::Redis => {
                let login = login_for(instance, None, true);
                values.extend(redis_values(instance.port, &login.password));
            }
            Engine::Meilisearch => {
                let key = instance
                    .default_password()
                    .and_then(|secret| secret.reveal().ok())
                    .unwrap_or_default();
                values.extend(meilisearch_values(instance.port, &key));
            }
            _ => {
                if let Some(database) = &service.database {
                    let login: Login = login_for(instance, Some(database), true);
                    values.extend(database_values(
                        instance,
                        &login,
                        database,
                        after.db_connection,
                    ));
                }
            }
        }
    }
    if after.mailpit {
        let snapshot = core.snapshot();
        let smtp = snapshot
            .mailpit
            .port
            .unwrap_or(snapshot.settings.ports.mailpit_smtp);
        values.extend(mailpit_values(smtp));
    }
    for extension in after.extensions {
        let change = ExtensionChange {
            name: extension.clone(),
            on: true,
        };
        let snapshot = core.snapshot();
        if let Err(failure) = php_extensions(
            core,
            &snapshot,
            project,
            Some(&change),
            after.timeout,
            progress,
        ) {
            if failure.kind == FailureKind::Closing {
                return Err(failure);
            }
            warnings.push(format!(
                "The PHP extension {extension} was not turned on: {} Run pendevo ext enable \
                 {extension} in the project folder.",
                failure.message
            ));
        }
    }
    if !after.write_env {
        return Ok((warnings, None));
    }
    if values.is_empty() && !after.folder.join(".env.example").is_file() {
        warnings.push(
            "--write-env had nothing to write: the folder has no .env.example and the project \
             gets no database or service."
                .to_owned(),
        );
        return Ok((warnings, None));
    }
    match write_env(after.folder, &values) {
        Ok(written) => Ok((
            warnings,
            Some(EnvPlan {
                file: written.file,
                from_example: written.from_example,
                backup: written.backup,
                keys: written.keys,
                written: true,
            }),
        )),
        Err(message) => {
            warnings.push(format!("The .env was not written: {message}"));
            Ok((warnings, None))
        }
    }
}

/// Returns the command line that creates what a dry run showed.
///
/// * `request` - the dry run's request.
fn without_dry_run(request: &CreateRequest) -> String {
    let mut words = vec!["pendevo create".to_owned()];
    let mut add = |option: &str, value: &Option<String>| {
        if let Some(value) = value {
            let quoted = if value.contains(' ') {
                format!("\"{value}\"")
            } else {
                value.clone()
            };
            words.push(format!("{option} {quoted}"));
        }
    };
    add("--template", &request.template);
    add("--name", &request.name);
    add(
        "--folder",
        &request
            .folder
            .as_ref()
            .map(|folder| folder.display().to_string()),
    );
    add("--php", &request.php);
    add("--web-server", &request.web_server);
    add("--node", &request.node);
    add(
        "--js",
        &request.js.as_ref().map(|js| match &js.version {
            Some(version) => format!("{}@{version}", js.engine),
            None => js.engine.clone(),
        }),
    );
    add("--bun", &request.bun);
    add("--domain", &request.domain);
    add("--port", &request.port.map(|port| port.to_string()));
    add(
        "--start-with",
        &request.start_with.as_ref().map(|names| {
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(",")
            }
        }),
    );
    add("--command", &request.command);
    add("--web-root", &request.web_root);
    add("--vite", &request.vite);
    if request.write_env {
        words.push("--write-env".to_owned());
    }
    words.join(" ")
}

/// Installs a release as Install on the Components page does and waits until its build can
/// be used.
///
/// * `core` - the handle to the engine.
/// * `release` - the release.
/// * `deadline` - when the wait ends.
/// * `progress` - where progress lines go.
///
/// Returns the new build's id, or why it was not installed.
pub(in crate::command_pipe) fn install_release(
    core: &CoreHandle,
    release: &Release,
    deadline: Instant,
    progress: &mut dyn FnMut(Progress),
) -> Result<String, Failure> {
    let label = format!("{} {}", release.kind.display_name(), release.version);
    let usable_id = |snapshot: &Snapshot| {
        snapshot
            .components
            .usable_builds(release.kind)
            .into_iter()
            .find(|build| build.version == release.version)
            .and_then(|build| build.id.clone())
    };
    if let Some(id) = usable_id(&core.snapshot()) {
        return Ok(id);
    }
    let is_this = |task: &Task| {
        matches!(&task.kind, TaskKind::Install { kind, version, arch }
            if *kind == release.kind && *version == release.version && *arch == release.arch)
    };
    let running = |snapshot: &Snapshot| {
        snapshot
            .tasks
            .iter()
            .find(|task| task.state == TaskState::Running && is_this(task))
            .map(|task| task.id)
    };
    // A download of this build that runs already (started in the app) is followed; otherwise
    // the install is sent with a request id and its own task is followed (roadmap 42.5).
    let mut followed = running(&core.snapshot());
    let sent = match followed {
        Some(_) => None,
        None => {
            let (sent, command) = Command::Install {
                kind: release.kind,
                version: release.version.clone(),
                arch: release.arch,
            }
            .tracked();
            core.send(command);
            Some(sent)
        }
    };
    let mut sender = ProgressSender::default();
    let mut seen = false;
    let mut ended_at: Option<Instant> = None;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if let Some(id) = usable_id(&snapshot) {
            return Ok(id);
        }
        if followed.is_none()
            && let Some(outcome) = sent.and_then(|sent| snapshot.request_outcome(sent))
        {
            followed = snapshot
                .tasks
                .iter()
                .find(|task| outcome.tasks.contains(&task.id) && is_this(task))
                .map(|task| task.id)
                .or_else(|| outcome.tasks.first().copied())
                .or_else(|| running(&snapshot));
            if followed.is_none() {
                let why = outcome
                    .refused
                    .clone()
                    .unwrap_or_else(|| "PenDevo did not start its download.".to_owned());
                return Err(failed(format!("{label} was not installed: {why}")));
            }
        }
        let task = followed.and_then(|id| snapshot.tasks.iter().find(|task| task.id == id));
        match task.map(|task| (&task.state, task)) {
            Some((TaskState::Running, task)) => {
                seen = true;
                let step = format!("{} {label}", task.step);
                sender.send(&step, task.done_bytes, task.total_bytes, progress);
            }
            Some((TaskState::Failed { message }, _)) => {
                return Err(failed(format!("{label} could not be installed: {message}")));
            }
            Some((TaskState::Cancelled, _)) => {
                return Err(failed(format!(
                    "The download of {label} was cancelled in PenDevo."
                )));
            }
            Some((TaskState::Done, _)) => {
                seen = true;
                ended_at.get_or_insert_with(Instant::now);
            }
            None if seen => {
                ended_at.get_or_insert_with(Instant::now);
            }
            None => {}
        }
        if ended_at.is_some_and(|ended| ended.elapsed() >= SCAN_WAIT) {
            return Err(failed(format!(
                "{label} was installed, but PenDevo does not list it as usable. Check it on \
                 PenDevo's Components page, then run the command again."
            )));
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(format!(
                "The download of {label} is still running; PenDevo goes on with it. Run the \
                 command again once it is done, or give a longer --timeout."
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dry_run_names_the_command_that_creates_it() {
        let request = CreateRequest {
            template: Some("laravel".to_owned()),
            php: Some("8.3".to_owned()),
            command: Some("php artisan serve --port {port}".to_owned()),
            start_with: Some(Vec::new()),
            dry_run: true,
            ..CreateRequest::default()
        };
        assert_eq!(
            without_dry_run(&request),
            "pendevo create --template laravel --php 8.3 --start-with none --command \"php \
             artisan serve --port {port}\""
        );
    }

    /// A release of Redis for the install tests.
    fn redis() -> Release {
        Release {
            kind: ComponentKind::Redis,
            version: "8.2.1".to_owned(),
            build: String::new(),
            urls: vec!["https://example.org/redis.zip".to_owned()],
            sha256: Some("a".repeat(64)),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Default::default(),
            size: None,
            archive: crate::catalog::ArchiveKind::Zip,
            root: None,
            skip: Vec::new(),
            file_name: None,
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        }
    }

    /// An install of a build the app is downloading already follows that download: nothing is
    /// sent, and its end is the command's end (roadmap 42.5).
    #[test]
    fn an_install_follows_a_download_that_runs_already() {
        let release = redis();
        let snapshot = Snapshot {
            tasks: vec![Task {
                id: 4,
                kind: TaskKind::Install {
                    kind: release.kind,
                    version: release.version.clone(),
                    arch: release.arch,
                },
                step: "Downloading".to_owned(),
                done_bytes: 0,
                total_bytes: None,
                state: TaskState::Running,
            }],
            ..Snapshot::default()
        };
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(snapshot)));
        let (sender, receiver) = std::sync::mpsc::channel();
        let core = CoreHandle::new(sender, std::sync::Arc::clone(&slot));
        let deadline = Instant::now() + Duration::from_millis(300);
        let failure = install_release(&core, &release, deadline, &mut |_| {}).unwrap_err();
        assert_eq!(failure.kind, crate::command_pipe::FailureKind::StillRunning);
        assert!(receiver.try_recv().is_err(), "no second install is sent");

        // The followed download fails while the command waits: the command says so at once.
        let mut failed_snapshot = (**slot.read().unwrap()).clone();
        failed_snapshot.tasks[0].state = TaskState::Failed {
            message: "the checksum does not match.".to_owned(),
        };
        let later = std::sync::Arc::clone(&slot);
        let engine = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            *later.write().unwrap() = std::sync::Arc::new(failed_snapshot);
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let failure = install_release(&core, &release, deadline, &mut |_| {}).unwrap_err();
        engine.join().unwrap();
        assert!(receiver.try_recv().is_err(), "no second install is sent");
        assert!(
            failure.message.contains("does not match"),
            "{}",
            failure.message
        );
    }

    /// An install the engine refuses ends at once with the engine's words, not at the timeout.
    #[test]
    fn a_refused_install_ends_with_the_reason() {
        let release = redis();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            Snapshot::default(),
        )));
        let (sender, receiver) = std::sync::mpsc::channel();
        let core = CoreHandle::new(sender, std::sync::Arc::clone(&slot));
        let engine = std::thread::spawn(move || {
            let Ok(Command::Tracked { request, .. }) = receiver.recv() else {
                panic!("the install is sent with a request id");
            };
            let answered = Snapshot {
                requests: vec![crate::api::RequestOutcome {
                    request,
                    tasks: Vec::new(),
                    refused: Some("Redis 8.2.1 is not in the catalog.".to_owned()),
                }],
                ..Snapshot::default()
            };
            *slot.write().unwrap() = std::sync::Arc::new(answered);
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        let failure = install_release(&core, &release, deadline, &mut |_| {}).unwrap_err();
        engine.join().unwrap();
        assert_eq!(
            failure.message,
            "Redis 8.2.1 was not installed: Redis 8.2.1 is not in the catalog."
        );
    }
}
