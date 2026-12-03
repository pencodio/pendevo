//! Soak test (spec: "Soak / chaos" and the release checklist): 10 PHP projects run for a long
//! time while a random service process is killed every few seconds. Each kill must be noticed
//! and the service restarted with a new PID, the page must answer again, PenDevo's own handle
//! count must not grow, and after Stop no orphan process may be left.
//!
//! Takes 2 hours by default. Run it only on purpose:
//! `cargo test -p pendevo-core --test all real_soak:: -- --ignored --nocapture`.
//! `PENDEVO_SOAK_MINUTES` changes the length (for a short trial run) and
//! `PENDEVO_SOAK_KILL_SECS` the time between kills (default 20).

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pendevo_core::api::{Command, CoreHandle, ProcessState, Snapshot};
use pendevo_core::platform::windows::{handle_count, process_identity, terminate_process};
use pendevo_core::ports::{self, Port};
use pendevo_core::project::{
    Behaviour, Commands, NodeOptions, PhpOverrides, PhpRuntime, Project, ProjectId, Runtime,
    Template, WebServer,
};
use pendevo_core::settings::{Settings, WebServerKind};

use crate::common::{http_get, root, setup};

/// How many projects run at once.
const PROJECTS: u16 = 10;

/// Reads a whole number from the environment, or uses the default.
///
/// * `name` - the variable.
/// * `default` - used when the variable is missing or not a number.
///
/// Returns the number.
fn number_from_environment(name: &str, default: u64) -> u64 {
    match std::env::var(name) {
        Ok(text) => text.trim().parse().unwrap_or(default),
        Err(_) => default,
    }
}

/// A random number from the standard library's hasher seed, so the test needs no extra crate.
///
/// * `below` - the result is smaller than this (at least 1).
///
/// Returns a number from 0 to `below - 1`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the numbers only seed and reduce a hash, so dropping high bits is fine"
)]
fn random_below(below: usize) -> usize {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(Instant::now().elapsed().as_nanos() as u64);
    (hasher.finish() % below.max(1) as u64) as usize
}

/// Waits until the snapshot passes `check` or the time is up.
///
/// * `core` - the engine.
/// * `timeout` - how long to wait.
/// * `check` - what the snapshot must show.
///
/// Returns the first snapshot that passes, or None after the timeout.
fn wait_for(
    core: &CoreHandle,
    timeout: Duration,
    check: impl Fn(&Snapshot) -> bool,
) -> Option<Arc<Snapshot>> {
    let started = Instant::now();
    while started.elapsed() < timeout {
        let snapshot = core.snapshot();
        if check(&snapshot) {
            return Some(snapshot);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

/// Returns true when every process of the project runs.
///
/// * `snapshot` - the engine's snapshot.
/// * `name` - the project.
fn project_runs(snapshot: &Snapshot, name: &ProjectId) -> bool {
    snapshot.projects.iter().any(|view| {
        view.project.name == *name
            && !view.processes.is_empty()
            && view
                .processes
                .iter()
                .all(|process| process.state == ProcessState::Running && process.pid.is_some())
    })
}

/// A PHP project that restarts its services after a crash.
///
/// * `index` - its number, which picks the name, the ports and the web server.
/// * `php` - the PHP version.
/// * `apache` - the Apache version.
/// * `nginx` - the Nginx version.
///
/// Returns the project, with its folder and `index.php` written.
fn soak_project(index: u16, php: &str, apache: &str, nginx: &str) -> Project {
    let name = format!("real-soak-{index}");
    let folder = root().join("www").join(&name);
    std::fs::create_dir_all(folder.join("public")).unwrap();
    std::fs::write(
        folder.join("public").join("index.php"),
        "<?php echo 'soak page ' . getenv('PENDEVO_TEST');\n",
    )
    .unwrap();
    let web_server = if index.is_multiple_of(2) {
        WebServer {
            kind: WebServerKind::Nginx,
            version: nginx.to_owned(),
        }
    } else {
        WebServer {
            kind: WebServerKind::Apache,
            version: apache.to_owned(),
        }
    };
    let mut environment = BTreeMap::new();
    environment.insert("PENDEVO_TEST".to_owned(), name.clone());
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name: ProjectId::new(&name).unwrap(),
        folder,
        web_root: "public".to_owned(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: Runtime::Php(PhpRuntime {
            php: php.to_owned(),
            web_server,
            backend_port: Port(18400 + index),
            fastcgi_port: Port(19400 + index * 10),
            workers: 4,
            node: None,
        }),
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment,
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour {
            restart_on_crash: true,
            ..Behaviour::default()
        },
        xdebug: false,
        needs_reinstall: false,
    }
}

/// Requests the project's page until it answers or the time is up.
///
/// * `port` - the project's web server port.
/// * `expected` - text the page must contain.
/// * `timeout` - how long to try.
///
/// Returns true when the page answered.
fn page_answers(port: Port, expected: &str, timeout: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if let Some(page) = http_get(port, "127.0.0.1", "/")
            && page.text.contains(expected)
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    false
}

#[test]
#[ignore = "runs 2 hours by default; run only on purpose with --ignored"]
fn ten_projects_survive_random_kills() {
    let minutes = number_from_environment("PENDEVO_SOAK_MINUTES", 120);
    let kill_every = Duration::from_secs(number_from_environment("PENDEVO_SOAK_KILL_SECS", 20));
    let setup = setup(&[]);

    // Nothing else starts with the engine: the data folder is shared with other tests.
    let mut settings = Settings::load(setup.paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(setup.paths.data()).unwrap();

    let mut projects = Vec::new();
    for index in 0..PROJECTS {
        let project = soak_project(
            index,
            &setup.php.version,
            &setup.apache.version,
            &setup.nginx.version,
        );
        pendevo_core::project::save(setup.paths.data(), &project).unwrap();
        projects.push(project);
    }

    let core = pendevo_core::engine::start(setup.paths.clone(), Arc::new(|| {})).unwrap();
    for project in &projects {
        core.send(Command::StartProject(project.name.clone()));
    }
    let names: Vec<ProjectId> = projects
        .iter()
        .map(|project| project.name.clone())
        .collect();
    let all_up = wait_for(&core, Duration::from_secs(120), |snapshot| {
        names.iter().all(|name| project_runs(snapshot, name))
    });
    assert!(all_up.is_some(), "the 10 projects did not all start");
    println!("{PROJECTS} projects running; soak for {minutes} min, a kill every {kill_every:?}");

    let own_pid = std::process::id();
    let mut handles_at_start: Option<u32> = None;
    let mut handles_max = 0;
    let mut kills: u32 = 0;
    let mut recovery_max = Duration::ZERO;
    let mut killed_pids = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    let started = Instant::now();
    let deadline = Duration::from_secs(minutes * 60);

    while started.elapsed() < deadline {
        std::thread::sleep(kill_every);
        let project = &projects[random_below(projects.len())];
        let snapshot = core.snapshot();
        let Some(view) = snapshot
            .projects
            .iter()
            .find(|view| view.project.name == project.name)
        else {
            problems.push(format!("{} is missing from the snapshot", project.name));
            continue;
        };
        let process = &view.processes[random_below(view.processes.len())];
        let Some(pid) = process.pid else {
            problems.push(format!(
                "{} {} has no PID before the kill",
                project.name, process.key
            ));
            continue;
        };
        let key = process.key.clone();
        if let Err(error) = terminate_process(pid, 1) {
            problems.push(format!("could not kill {} {key}: {error}", project.name));
            continue;
        }
        kills += 1;
        killed_pids.push(pid);
        let killed_at = Instant::now();

        // The kill is noticed and the service restarts with a new PID.
        let name = project.name.clone();
        let restarted = wait_for(&core, Duration::from_secs(60), |snapshot| {
            project_runs(snapshot, &name)
                && snapshot.projects.iter().any(|view| {
                    view.project.name == name
                        && view
                            .processes
                            .iter()
                            .any(|process| process.key == key && process.pid != Some(pid))
                })
        });
        let Runtime::Php(php) = &project.runtime else {
            continue;
        };
        let answered = page_answers(php.backend_port, "soak page", Duration::from_secs(30));
        let recovery = killed_at.elapsed();
        recovery_max = recovery_max.max(recovery);
        if restarted.is_none() {
            problems.push(format!(
                "{name} {key} (PID {pid}) did not restart within 60 s"
            ));
        } else if !answered {
            problems.push(format!("{name} did not answer after {key} restarted"));
        }

        let handles = handle_count(own_pid).unwrap();
        handles_max = handles_max.max(handles);
        // The first minutes open log files and threads for good; measure from there.
        if handles_at_start.is_none() && started.elapsed() > Duration::from_secs(60) {
            handles_at_start = Some(handles);
        }
        if kills.is_multiple_of(10) {
            println!(
                "[{:>6.1} min] {kills} kills, slowest recovery {:.1} s, handles {handles}",
                started.elapsed().as_secs_f32() / 60.0,
                recovery_max.as_secs_f32()
            );
        }
    }

    let handles_at_end = handle_count(own_pid).unwrap();
    println!(
        "{kills} kills in {minutes} min, slowest recovery {:.1} s, handles {:?} -> {handles_at_end} (max {handles_max})",
        recovery_max.as_secs_f32(),
        handles_at_start
    );
    if let Some(at_start) = handles_at_start {
        let allowed = at_start + (at_start / 5).max(200);
        if handles_at_end > allowed {
            problems.push(format!(
                "handle count grew from {at_start} to {handles_at_end} (allowed {allowed})"
            ));
        }
    }

    // Stop everything: no process may be left, not the killed ones and no orphan under bin.
    for project in &projects {
        core.send(Command::StopProject(project.name.clone()));
    }
    let stopped = wait_for(&core, Duration::from_secs(60), |snapshot| {
        names.iter().all(|name| {
            snapshot.projects.iter().any(|view| {
                view.project.name == *name
                    && view
                        .processes
                        .iter()
                        .all(|process| process.state == ProcessState::Stopped)
            })
        })
    });
    if stopped.is_none() {
        problems.push("the projects did not all stop within 60 s".to_owned());
    }
    for pid in &killed_pids {
        if process_identity(*pid).is_ok() {
            problems.push(format!("killed PID {pid} still runs"));
        }
    }
    core.send(Command::FindOrphans);
    let found = wait_for(&core, Duration::from_secs(20), |snapshot| {
        snapshot.orphans.is_some()
    });
    match found.and_then(|snapshot| snapshot.orphans.clone()) {
        Some(orphans) if !orphans.is_empty() => {
            problems.push(format!("orphan processes after Stop: {orphans:?}"));
        }
        Some(_) => {}
        None => problems.push("the orphan search did not answer".to_owned()),
    }
    for project in &projects {
        if let Runtime::Php(php) = &project.runtime {
            for port in [php.backend_port, php.fastcgi_port] {
                if !ports::is_free(port) {
                    problems.push(format!("port {port} is still in use after Stop"));
                }
            }
        }
    }

    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    for project in &projects {
        pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
        let _ = std::fs::remove_dir_all(Path::new(&project.folder));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Kills the main process of a running Apache or Nginx project and checks that it restarts by
/// itself. Found by the soak test: web servers used to stay Crashed. Prints the process states
/// and the end of each log.
#[test]
#[ignore = "needs PHP, Apache and Nginx; run with --ignored"]
fn a_killed_web_server_restarts() {
    let setup = setup(&[]);
    let mut settings = Settings::load(setup.paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(setup.paths.data()).unwrap();

    // Index 1 runs Apache, index 0 runs Nginx.
    let projects = [
        soak_project(
            31,
            &setup.php.version,
            &setup.apache.version,
            &setup.nginx.version,
        ),
        soak_project(
            30,
            &setup.php.version,
            &setup.apache.version,
            &setup.nginx.version,
        ),
    ];
    for project in &projects {
        pendevo_core::project::save(setup.paths.data(), project).unwrap();
    }
    let core = pendevo_core::engine::start(setup.paths.clone(), Arc::new(|| {})).unwrap();
    let mut problems = Vec::new();
    for project in &projects {
        core.send(Command::StartProject(project.name.clone()));
        let name = project.name.clone();
        let up = wait_for(&core, Duration::from_secs(60), |snapshot| {
            project_runs(snapshot, &name)
        });
        assert!(up.is_some(), "{name} did not start");
        let snapshot = core.snapshot();
        let view = snapshot
            .projects
            .iter()
            .find(|view| view.project.name == name)
            .unwrap();
        let web = view
            .processes
            .iter()
            .find(|process| process.key != "php-cgi")
            .unwrap();
        let key = web.key.clone();
        let pid = web.pid.unwrap();
        println!("{name}: killing {key} (PID {pid})");
        terminate_process(pid, 1).unwrap();
        let restarted = wait_for(&core, Duration::from_secs(45), |snapshot| {
            project_runs(snapshot, &name)
                && snapshot.projects.iter().any(|view| {
                    view.project.name == name
                        && view
                            .processes
                            .iter()
                            .any(|process| process.key == key && process.pid != Some(pid))
                })
        });
        let snapshot = core.snapshot();
        let view = snapshot
            .projects
            .iter()
            .find(|view| view.project.name == name)
            .unwrap();
        for process in &view.processes {
            println!(
                "  {} {:?} PID {:?}",
                process.key, process.state, process.pid
            );
            for log in &process.logs {
                let text = std::fs::read_to_string(&log.path).unwrap_or_default();
                let tail: Vec<&str> = text.lines().rev().take(8).collect();
                println!("    {} (last lines, newest first):", log.path.display());
                for line in tail {
                    println!("      {line}");
                }
            }
        }
        if restarted.is_none() {
            problems.push(format!("{name} {key} did not restart"));
        }
        core.send(Command::StopProject(name.clone()));
        wait_for(&core, Duration::from_secs(30), |snapshot| {
            snapshot.projects.iter().any(|view| {
                view.project.name == name
                    && view
                        .processes
                        .iter()
                        .all(|process| process.state == ProcessState::Stopped)
            })
        });
    }
    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    for project in &projects {
        pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
        let _ = std::fs::remove_dir_all(&project.folder);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
