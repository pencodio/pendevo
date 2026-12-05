//! Milestone 30 with a real MySQL and a real Apache: a PHP project that starts with a MySQL
//! instance starts it first and waits until it runs before its web server starts; stopping the
//! project leaves the instance running; removing the instance deletes its data folder, keeps
//! its backups and unlinks it from the project.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test all real_links:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use pendevo_core::api::{
    Command, CoreHandle, CreateProject, InstanceView, ProcessKind, ProcessState, ProjectStatus,
    ProjectView, RuntimeRequest, Snapshot, TaskKind, TaskState,
};
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::instance::{Engine, save_instances};
use pendevo_core::ports::Port;
use pendevo_core::project::{ProjectId, Template};
use pendevo_core::settings::{Settings, WebServerKind};
use pendevo_core::templates::ViteFlavour;

use crate::common::{release, root, setup};

/// The instance the project starts with.
const INSTANCE: &str = "mysql-linked";
/// The project.
const PROJECT: &str = "linked-php";

/// Waits until the engine publishes a snapshot that passes a check.
///
/// * `core` - the engine.
/// * `what` - what is awaited, for the panic message.
/// * `timeout` - how long to wait.
/// * `check` - what the snapshot must show.
///
/// Returns the first snapshot that passes.
fn wait_for(
    core: &CoreHandle,
    what: &str,
    timeout: Duration,
    check: &dyn Fn(&Snapshot) -> bool,
) -> Arc<Snapshot> {
    let started = Instant::now();
    loop {
        let snapshot = core.snapshot();
        if check(&snapshot) {
            return snapshot;
        }
        if started.elapsed() > timeout {
            let notices: Vec<String> = snapshot
                .notices
                .iter()
                .map(|notice| notice.text.clone())
                .collect();
            panic!("timed out waiting for {what}; notices: {notices:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Returns the instance's view from a snapshot.
///
/// * `snapshot` - the snapshot.
fn instance(snapshot: &Snapshot) -> Option<&InstanceView> {
    snapshot
        .instances
        .iter()
        .find(|view| view.instance.name == INSTANCE)
}

/// Returns the project's view from a snapshot.
///
/// * `snapshot` - the snapshot.
fn project(snapshot: &Snapshot) -> Option<&ProjectView> {
    snapshot.projects.iter().find(|view| view.name() == PROJECT)
}

/// Tells whether the instance runs with nothing under way.
///
/// * `snapshot` - the snapshot.
fn instance_runs(snapshot: &Snapshot) -> bool {
    instance(snapshot)
        .is_some_and(|view| view.state == ProcessState::Running && view.busy.is_none())
}

/// Tells whether the instance is stopped with nothing under way.
///
/// * `snapshot` - the snapshot.
fn instance_stopped(snapshot: &Snapshot) -> bool {
    instance(snapshot)
        .is_some_and(|view| view.state == ProcessState::Stopped && view.busy.is_none())
}

/// Returns the state of the project's web server, if the project has one.
///
/// * `snapshot` - the snapshot.
fn web_server_state(snapshot: &Snapshot) -> Option<ProcessState> {
    project(snapshot)?
        .processes
        .iter()
        .find(|process| process.kind == ProcessKind::WebServer)
        .map(|process| process.state.clone())
}

/// The whole path through the engine: a Blank PHP project created with Start with a MySQL
/// instance starts that instance first, its web server only once MySQL runs; Stop leaves MySQL
/// running; Remove instance deletes the data folder, keeps the backups and unlinks the project.
#[test]
#[ignore = "downloads PHP, Apache and MySQL 8.4 unless they are cached"]
fn a_project_starts_its_mysql_first_and_remove_instance_unlinks_it() {
    let setup = setup(&[(ComponentKind::Mysql, "8.4.")]);
    let catalog = Catalog::built_in().unwrap();
    let mysql = release(&catalog, ComponentKind::Mysql, "8.4.");
    let paths = setup.paths.clone();
    let project_id = ProjectId::new(PROJECT).unwrap();
    let project_folder = root().join("www").join(PROJECT);
    let data_folder = paths.data().join("databases").join(INSTANCE);
    let backups = paths.instance_backups(INSTANCE);
    let _ = std::fs::remove_dir_all(&data_folder);
    let _ = std::fs::remove_dir_all(paths.instance_logs(INSTANCE));
    let _ = std::fs::remove_dir_all(paths.instance_etc(INSTANCE));
    let _ = std::fs::remove_dir_all(&backups);
    let _ = std::fs::remove_dir_all(&project_folder);
    let _ = pendevo_core::project::delete_files(&paths, &project_id);
    save_instances(paths.data(), &[]).unwrap();
    // Nothing else starts with the engine: the data folder is shared with other tests.
    let mut settings = Settings::load(paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();

    let core = pendevo_core::engine::start(paths.clone(), Arc::new(|| {})).unwrap();

    // The instance: its first start makes the data folder; then it is stopped again.
    core.send(Command::AddInstance {
        engine: Engine::Mysql,
        name: INSTANCE.to_owned(),
        version: mysql.version,
        port: Some(Port(13361)),
        start_on_open: false,
    });
    wait_for(
        &core,
        "the first start",
        Duration::from_secs(180),
        &instance_runs,
    );
    core.send(Command::CreateDatabase {
        instance: INSTANCE.to_owned(),
        name: "shop".to_owned(),
        charset: "utf8mb4".to_owned(),
        collation: "utf8mb4_0900_ai_ci".to_owned(),
        user: None,
    });
    wait_for(
        &core,
        "the database",
        Duration::from_secs(30),
        &|snapshot| {
            instance(snapshot).is_some_and(|view| {
                view.databases
                    .iter()
                    .any(|database| database.name == "shop")
            })
        },
    );
    core.send(Command::BackupDatabase {
        instance: INSTANCE.to_owned(),
        name: "shop".to_owned(),
    });
    let snapshot = wait_for(&core, "the backup", Duration::from_secs(60), &|snapshot| {
        instance(snapshot).is_some_and(|view| !view.backups.is_empty())
    });
    let backup = instance(&snapshot).unwrap().backups[0].path.clone();
    assert!(backup.starts_with(&backups), "{}", backup.display());
    core.send(Command::StopInstance(INSTANCE.to_owned()));
    wait_for(
        &core,
        "the stop",
        Duration::from_secs(60),
        &instance_stopped,
    );

    // The project, created as New project does with Start with the instance.
    core.send(Command::CreateProject(CreateProject {
        name: PROJECT.to_owned(),
        folder: project_folder.clone(),
        domain: format!("{PROJECT}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: RuntimeRequest::Php {
            php: setup.php.version.clone(),
            web_server: WebServerKind::Apache,
            web_server_version: setup.apache.version,
            node: None,
        },
        commands: None,
        vite: ViteFlavour::default(),
        port: Some(Port(18295)),
        open_terminal: false,
        start_with: vec![INSTANCE.to_owned()],
        web_root: None,
    }));
    let snapshot = wait_for(
        &core,
        "the project",
        Duration::from_secs(300),
        &|snapshot| {
            project(snapshot).is_some()
                || snapshot.tasks.iter().any(|task| {
                    matches!(&task.kind, TaskKind::CreateProject { name } if name == PROJECT)
                        && task.state != TaskState::Running
                })
        },
    );
    let created = project(&snapshot)
        .unwrap_or_else(|| panic!("the project was not created: {:?}", snapshot.tasks));
    assert_eq!(created.project.start_with, [INSTANCE]);
    assert_eq!(
        instance(&snapshot).unwrap().linked_by,
        std::slice::from_ref(&project_id)
    );

    // Start: the instance first, the web server only once it runs.
    assert!(instance_stopped(&core.snapshot()));
    core.send(Command::StartProject(project_id.clone()));
    let started = Instant::now();
    let mut saw_waiting = false;
    let mut instance_running_at = None;
    let mut web_server_up_at = None;
    loop {
        let snapshot = core.snapshot();
        let view = project(&snapshot).unwrap();
        if view.waiting_for.as_deref() == Some(INSTANCE) {
            saw_waiting = true;
        }
        if let Some(error) = &view.error {
            panic!("the project did not start: {error}");
        }
        let elapsed = started.elapsed();
        let running = instance(&snapshot).unwrap().state == ProcessState::Running;
        if running && instance_running_at.is_none() {
            instance_running_at = Some(elapsed);
        }
        let web_server = web_server_state(&snapshot).unwrap();
        if web_server.is_up() {
            assert!(
                running,
                "the web server is {web_server:?} while the instance is {:?}",
                instance(&snapshot).unwrap().state
            );
            if web_server_up_at.is_none() {
                web_server_up_at = Some(elapsed);
            }
        }
        if view.status == ProjectStatus::Running && web_server == ProcessState::Running {
            break;
        }
        assert!(
            elapsed < Duration::from_secs(120),
            "the project did not run: {:?}, web server {web_server:?}",
            view.status
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    println!(
        "instance running after {:?}, web server up after {:?}",
        instance_running_at.unwrap(),
        web_server_up_at.unwrap()
    );
    assert!(
        saw_waiting,
        "the project never showed it waited for {INSTANCE}"
    );
    assert!(instance_running_at.unwrap() <= web_server_up_at.unwrap());

    // Stop: the instance keeps running.
    core.send(Command::StopProject(project_id.clone()));
    wait_for(
        &core,
        "the project stop",
        Duration::from_secs(60),
        &|snapshot| project(snapshot).is_some_and(|view| view.status == ProjectStatus::Stopped),
    );
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        instance_runs(&core.snapshot()),
        "the instance stopped with the project"
    );

    // Remove instance: data folder gone, backups kept, the project unlinked.
    core.send(Command::RemoveInstance {
        instance: INSTANCE.to_owned(),
    });
    let snapshot = wait_for(&core, "the removal", Duration::from_secs(90), &|snapshot| {
        instance(snapshot).is_none()
    });
    assert!(!data_folder.exists(), "the data folder stays");
    assert!(!paths.instance_logs(INSTANCE).exists(), "the logs stay");
    assert!(!paths.instance_etc(INSTANCE).exists(), "the config stays");
    assert!(backup.is_file(), "the backup was deleted");
    assert!(project(&snapshot).unwrap().project.start_with.is_empty());
    let (saved, _) = pendevo_core::project::load_all(paths.data());
    let saved = saved
        .iter()
        .find(|project| project.name == project_id)
        .unwrap();
    assert!(saved.start_with.is_empty(), "{:?}", saved.start_with);

    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    pendevo_core::project::delete_files(&paths, &project_id).unwrap();
    let _ = std::fs::remove_dir_all(&project_folder);
    let _ = std::fs::remove_dir_all(&backups);
}
