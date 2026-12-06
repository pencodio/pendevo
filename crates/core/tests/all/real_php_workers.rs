//! Roadmap 36.9: PHP 5.6 and 7.0, whose Windows php-cgi ignores `PHP_FCGI_CHILDREN`, run one
//! php-cgi per worker on the project's port block, behind Nginx (an `upstream`) and Apache (a
//! balancer). Checked with the real builds: parallel requests, sessions across workers,
//! workers that end after `PHP_FCGI_MAX_REQUESTS`, a killed worker, Stop, a changed worker
//! count, a taken port of the block, a switch to PHP 8 and back, and the engine's records.
//!
//! PHP 5.6 needs the Visual C++ 2012 runtime (x64); without it the 5.6 cases are skipped with a
//! message. Run with
//! `cargo test -p pendevo-core --test all real_php_workers:: -- --ignored --nocapture --test-threads=1`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pendevo_core::api::{Command, ProcessKind, ProcessState};
use pendevo_core::builds::Arch;
use pendevo_core::builds::vcruntime::{is_installed, runtime_of_toolset};
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::leftovers::{self, Owner};
use pendevo_core::platform::windows::{process_identity, terminate_process};
use pendevo_core::ports::{self, Port};
use pendevo_core::process::group::ServiceGroup;
use pendevo_core::process::state::{ServiceState, StateKind};
use pendevo_core::process::supervisor::Service;
use pendevo_core::project::{Project, Runtime};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::settings::{Settings, WebServerKind};

use crate::common::{Response, TestEngine, web_server};
use crate::common::{Setup, blank_project, clock, ensure_installed, http_get, root, setup};
use crate::common::{cookies_of, http_raw, php_runtime, poll_snapshot, start, wait_for_page};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The page every test project serves: `?sleep=N` waits N seconds, `?session` counts the
/// requests of one session, and every answer names the process that served it.
const INDEX_PHP: &str = "<?php
if (isset($_GET['sleep'])) { sleep((int) $_GET['sleep']); }
if (isset($_GET['session'])) {
    session_start();
    $_SESSION['count'] = isset($_SESSION['count']) ? $_SESSION['count'] + 1 : 1;
    echo 'count=' . $_SESSION['count'] . ' ';
}
echo 'pid=' . getmypid() . ' php=' . PHP_VERSION . ' end';
";

/// Returns an old PHP build from the catalog, installed, or `None` (with a message) when its
/// Visual C++ runtime is missing.
///
/// * `setup` - the installed components.
/// * `series` - "5.6" or "7.0".
fn old_php(setup: &Setup, series: &str) -> Option<Release> {
    let catalog = Catalog::built_in().unwrap();
    let release = catalog
        .releases(ComponentKind::Php)
        .into_iter()
        .find(|release| release.version.starts_with(&format!("{series}.")))
        .unwrap_or_else(|| panic!("PHP {series} is not in the built-in catalog"))
        .clone();
    let toolset = if series == "5.6" { "VC11" } else { "VC14" };
    let runtime = runtime_of_toolset(toolset).unwrap();
    if !is_installed(runtime, Arch::X64) {
        println!(
            "SKIPPED PHP {series}: it needs the {} (x64); install it from {} and run again",
            runtime.label(),
            runtime.redistributable()
        );
        return None;
    }
    ensure_installed(&setup.paths, &release);
    Some(release)
}

/// Returns the old PHP builds whose runtime is installed: 5.6 and 7.0.
///
/// * `setup` - the installed components.
fn old_builds(setup: &Setup) -> Vec<Release> {
    let mut list = Vec::new();
    for series in ["5.6", "7.0"] {
        if let Some(release) = old_php(setup, series) {
            list.push(release);
        }
    }
    assert!(!list.is_empty(), "neither PHP 5.6 nor 7.0 can run here");
    list
}

/// Makes a test project with `index.php` in its web root.
///
/// * `name` - the project name.
/// * `php` - the PHP version.
/// * `server` - the web server.
/// * `ports` - the backend port and the first php-cgi port.
/// * `workers` - the worker count.
fn worker_project(
    setup: &Setup,
    name: &str,
    php: &str,
    server: WebServerKind,
    ports: (u16, u16),
    workers: u16,
) -> Project {
    let folder = root().join("www").join(name);
    std::fs::create_dir_all(folder.join("public")).unwrap();
    std::fs::write(folder.join("public").join("index.php"), INDEX_PHP).unwrap();
    let runtime = php_runtime(php, web_server(setup, server), ports, workers);
    let mut project = blank_project(name, &folder, runtime);
    project.web_root = "public".to_owned();
    project
}

/// Returns the php-cgi ports of a project: its whole block.
///
/// * `project` - a PHP project.
fn block(project: &Project) -> Vec<Port> {
    let Runtime::Php(php) = &project.runtime else {
        panic!("a PHP project");
    };
    (0..php.workers)
        .map(|offset| Port(php.fastcgi_port.0 + offset))
        .collect()
}

/// Returns the backend port of a PHP project.
fn backend(project: &Project) -> Port {
    let Runtime::Php(php) = &project.runtime else {
        panic!("a PHP project");
    };
    php.backend_port
}

/// Reads the PID a test page printed.
///
/// * `text` - the whole response.
fn served_by(text: &str) -> Option<u32> {
    let start = text.find("pid=")? + "pid=".len();
    let digits: String = text[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Returns whether a response is a whole answer of the test page.
fn answered(response: Option<&Response>) -> bool {
    response.is_some_and(|page| page.status == 200 && page.text.contains(" end"))
}

/// Returns the PIDs of a project's php-cgi workers, in port order.
///
/// * `runner` - the running project.
fn worker_pids(runner: &ProjectRunner) -> Vec<u32> {
    runner.services()[0]
        .service
        .pids()
        .into_iter()
        .map(|pid| pid.expect("every worker has a process"))
        .collect()
}

/// Waits until the given processes have exited and the ports are free.
///
/// * `pids` - the processes.
/// * `ports` - the ports.
fn assert_all_gone(pids: &[u32], ports_to_check: &[Port]) {
    let started = Instant::now();
    loop {
        let alive: Vec<u32> = pids
            .iter()
            .copied()
            .filter(|pid| process_identity(*pid).is_ok())
            .collect();
        let busy: Vec<Port> = ports_to_check
            .iter()
            .copied()
            .filter(|port| !ports::is_free(*port))
            .collect();
        if alive.is_empty() && busy.is_empty() {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "after the stop, PIDs {alive:?} still run and ports {busy:?} are still in use"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Sends 4 requests of 2 s at once and returns how long they took and which processes served
/// them.
///
/// * `port` - the web server's port.
fn four_slow_requests(port: Port) -> (Duration, Vec<Option<u32>>) {
    let started = Instant::now();
    let mut requests = Vec::new();
    for _ in 0..4 {
        requests.push(std::thread::spawn(move || {
            http_get(port, "127.0.0.1", "/?sleep=2")
        }));
    }
    let mut served = Vec::new();
    for request in requests {
        let page = request.join().unwrap();
        served.push(if answered(page.as_ref()) {
            page.and_then(|page| served_by(&page.text))
        } else {
            None
        });
    }
    (started.elapsed(), served)
}

/// Runs ten requests of one session in a row and returns the counts and the processes.
///
/// * `port` - the web server's port.
fn session_run(port: Port) -> (Vec<u32>, BTreeSet<u32>) {
    let mut cookie = String::new();
    let mut counts = Vec::new();
    let mut pids = BTreeSet::new();
    for _ in 0..10 {
        let mut request =
            "GET /?session HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n".to_owned();
        if !cookie.is_empty() {
            request.push_str(&format!("Cookie: {cookie}\r\n"));
        }
        request.push_str("\r\n");
        let response = http_raw(port, &request);
        if cookie.is_empty() {
            cookie = cookies_of(&response);
        }
        let count = response
            .find("count=")
            .map(|start| {
                response[start + "count=".len()..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
            })
            .and_then(|digits| digits.parse().ok())
            .unwrap_or(0);
        counts.push(count);
        if let Some(pid) = served_by(&response) {
            pids.insert(pid);
        }
    }
    (counts, pids)
}

/// Each old PHP build behind Nginx and Apache: one php-cgi per worker, each on its own port,
/// 4 slow requests at once in about 2 s, a session kept across workers, and a stop that leaves
/// no php-cgi and no port behind.
#[test]
#[ignore = "downloads PHP 5.6, 7.0, Apache and Nginx once; run with --ignored"]
fn old_php_serves_requests_in_parallel_behind_both_web_servers() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let mut problems: Vec<String> = Vec::new();
    for (index, php) in old_builds(&setup).iter().enumerate() {
        for (server_index, server) in [WebServerKind::Nginx, WebServerKind::Apache]
            .into_iter()
            .enumerate()
        {
            let number = u16::try_from(index * 2 + server_index).unwrap();
            let name = format!("real-workers-old-{number}");
            let project = worker_project(
                &setup,
                &name,
                &php.version,
                server,
                (18300 + number, 19300 + number * 10),
                4,
            );
            let label = format!("PHP {} on {server:?}", php.version);
            let runner =
                ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
            start(&runner);
            let port = backend(&project);
            wait_for_page(port, "127.0.0.1", " end", Duration::from_secs(20));

            let cgi = &runner.services()[0].service;
            let pids = worker_pids(&runner);
            let distinct: BTreeSet<u32> = pids.iter().copied().collect();
            println!(
                "{label}: {} php-cgi processes {pids:?}, {} processes in their jobs",
                cgi.members().len(),
                cgi.process_count().unwrap()
            );
            if cgi.members().len() != 4 || distinct.len() != 4 {
                problems.push(format!("{label}: workers {pids:?}, expected 4 processes"));
            }
            for (member, port) in cgi.members().iter().zip(block(&project)) {
                if member.spec().ports != vec![port] {
                    problems.push(format!("{label}: a worker is not on port {port}"));
                }
                let children = member.spec().environment.iter().any(|(name, _)| {
                    name.eq_ignore_ascii_case(OsString::from("PHP_FCGI_CHILDREN"))
                });
                if children {
                    problems.push(format!("{label}: PHP_FCGI_CHILDREN is set for a worker"));
                }
                if !ports::accepts_connections(port, Duration::from_millis(500)) {
                    problems.push(format!("{label}: nothing listens on {port}"));
                }
            }

            let (elapsed, served) = four_slow_requests(port);
            let served_pids: BTreeSet<u32> = served.iter().flatten().copied().collect();
            println!(
                "{label}: 4 requests of 2 s took {:.1} s, served by {served_pids:?}",
                elapsed.as_secs_f32()
            );
            if served.iter().any(Option::is_none) {
                problems.push(format!("{label}: not every slow request was answered"));
            }
            if elapsed > Duration::from_millis(3500) {
                problems.push(format!(
                    "{label}: 4 requests of 2 s took {:.1} s",
                    elapsed.as_secs_f32()
                ));
            }

            let (counts, session_pids) = session_run(port);
            println!("{label}: session counts {counts:?}, served by {session_pids:?}");
            if counts != (1..=10).collect::<Vec<u32>>() {
                problems.push(format!("{label}: the session counted {counts:?}"));
            }
            if session_pids.len() < 2 {
                problems.push(format!(
                    "{label}: the session ran on one worker only ({session_pids:?})"
                ));
            }

            runner.stop();
            let mut all_ports = block(&project);
            all_ports.push(port);
            assert_all_gone(&pids, &all_ports);
            assert_eq!(cgi.status().state, ServiceState::Stopped, "{label}");
            pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Returns a copy of a php-cgi group whose workers end after a number of requests, as php-cgi
/// does with `PHP_FCGI_MAX_REQUESTS`.
///
/// * `group` - the project's php-cgi.
/// * `limits` - the limit of each worker, in port order (the last one repeats).
fn with_request_limits(group: &ServiceGroup, limits: &[u32]) -> Arc<ServiceGroup> {
    let mut specs = Vec::new();
    for (index, member) in group.members().iter().enumerate() {
        let limit = limits[index.min(limits.len() - 1)];
        let mut spec = member.spec().clone();
        for (name, value) in &mut spec.environment {
            if name.eq_ignore_ascii_case(OsString::from("PHP_FCGI_MAX_REQUESTS")) {
                *value = OsString::from(limit.to_string());
            }
        }
        let label = format!("php-cgi :{}", spec.ports[0]);
        specs.push((spec, label));
    }
    if group.members().len() > 1 {
        ServiceGroup::of_workers(specs, &clock()).unwrap()
    } else {
        let (spec, _) = specs.remove(0);
        ServiceGroup::single(Service::new(spec, clock()))
    }
}

/// Sends requests one after the other and counts the answers.
///
/// * `port` - the web server's port.
/// * `count` - how many.
///
/// Returns the failed requests (number and status line) and the processes that answered.
fn sequential_requests(port: Port, count: u32) -> (Vec<String>, BTreeSet<u32>) {
    let mut failures = Vec::new();
    let mut pids = BTreeSet::new();
    for number in 1..=count {
        let page = http_get(port, "127.0.0.1", "/");
        if answered(page.as_ref()) {
            if let Some(pid) = page.and_then(|page| served_by(&page.text)) {
                pids.insert(pid);
            }
        } else {
            let line = page
                .map(|page| page.text.lines().next().unwrap_or_default().to_owned())
                .unwrap_or_else(|| "no answer".to_owned());
            failures.push(format!("request {number}: {line}"));
        }
    }
    (failures, pids)
}

/// Workers that end after `PHP_FCGI_MAX_REQUESTS` requests (set low for the test; PenDevo
/// itself sets 0) start again on their own port while the others keep serving: 1,200
/// requests in a row, none fails, behind Nginx and Apache. PHP 8 (one php-cgi whose
/// children end) is checked the same way.
#[test]
#[ignore = "downloads PHP 5.6, 7.0, Apache and Nginx once; run with --ignored"]
fn workers_that_reach_their_request_limit_start_again() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let mut builds = old_builds(&setup);
    builds.push(setup.php.clone());
    let mut problems: Vec<String> = Vec::new();
    for (index, php) in builds.iter().enumerate() {
        for (server_index, server) in [WebServerKind::Nginx, WebServerKind::Apache]
            .into_iter()
            .enumerate()
        {
            let number = u16::try_from(index * 2 + server_index).unwrap();
            let name = format!("real-workers-limit-{number}");
            let project = worker_project(
                &setup,
                &name,
                &php.version,
                server,
                (18320 + number, 19400 + number * 10),
                4,
            );
            let label = format!("PHP {} on {server:?}", php.version);
            let runner =
                ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
            let log = runner.services()[0].service.spec().log_file.clone();
            let _ = std::fs::remove_file(&log);
            // Different limits, as real workers would not all reach theirs at the same time.
            let cgi = with_request_limits(&runner.services()[0].service, &[50, 61, 73, 87]);
            let cgi_status = cgi.start().unwrap();
            assert_eq!(cgi_status.state.kind(), StateKind::Running, "{label}");
            let server_service = &runner.services()[1].service;
            assert_eq!(
                server_service.start().unwrap().state.kind(),
                StateKind::Running,
                "{label}"
            );
            let port = backend(&project);
            wait_for_page(port, "127.0.0.1", " end", Duration::from_secs(20));

            let count = if php.version.starts_with('8') {
                400
            } else {
                1200
            };
            let started = Instant::now();
            let (failures, pids) = sequential_requests(port, count);
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let restarts = text.matches("; starting it again.").count();
            println!(
                "{label}: {count} requests in {:.1} s, {} failed, {} processes answered, {restarts} worker restarts noted, group {:?}",
                started.elapsed().as_secs_f32(),
                failures.len(),
                pids.len(),
                cgi.status().state.kind()
            );
            if !failures.is_empty() {
                problems.push(format!(
                    "{label}: {} of {count} requests failed: {:?}",
                    failures.len(),
                    &failures[..failures.len().min(5)]
                ));
            }
            if cgi.members().len() > 1 {
                if pids.len() <= 4 || restarts == 0 {
                    problems.push(format!(
                        "{label}: no worker ended and came back ({} processes, {restarts} notes)",
                        pids.len()
                    ));
                }
                if text.contains("stopped unexpectedly") {
                    problems.push(format!("{label}: a worker crashed:\n{text}"));
                }
            }
            // The last request may have sent a worker to its restart.
            let settled = Instant::now();
            while cgi.status().state.kind() == StateKind::Starting
                && settled.elapsed() < Duration::from_secs(10)
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            let status = cgi.status();
            if status.state.kind() != StateKind::Running {
                problems.push(format!("{label}: php-cgi is {:?} at the end", status.state));
            }
            let pids_now: Vec<u32> = cgi.pids().into_iter().flatten().collect();
            server_service.stop().unwrap();
            cgi.stop().unwrap();
            let mut all_ports = block(&project);
            all_ports.push(port);
            assert_all_gone(&pids_now, &all_ports);
            pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A worker killed while requests run: the others keep answering, it comes back on its port
/// with a new process, and its log says so.
#[test]
#[ignore = "downloads PHP 5.6, 7.0, Apache and Nginx once; run with --ignored"]
fn a_killed_worker_comes_back_while_the_others_serve() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let mut problems: Vec<String> = Vec::new();
    for (index, php) in old_builds(&setup).iter().enumerate() {
        for (server_index, server) in [WebServerKind::Nginx, WebServerKind::Apache]
            .into_iter()
            .enumerate()
        {
            let number = u16::try_from(index * 2 + server_index).unwrap();
            let name = format!("real-workers-kill-{number}");
            let project = worker_project(
                &setup,
                &name,
                &php.version,
                server,
                (18340 + number, 19500 + number * 10),
                4,
            );
            let label = format!("PHP {} on {server:?}", php.version);
            let runner =
                ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
            let log = runner.services()[0].service.spec().log_file.clone();
            let _ = std::fs::remove_file(&log);
            start(&runner);
            let port = backend(&project);
            wait_for_page(port, "127.0.0.1", " end", Duration::from_secs(20));

            let stop = Arc::new(AtomicBool::new(false));
            let ok = Arc::new(AtomicU32::new(0));
            let failed = Arc::new(AtomicU32::new(0));
            let client = {
                let (stop, ok, failed) = (Arc::clone(&stop), Arc::clone(&ok), Arc::clone(&failed));
                std::thread::spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        if answered(http_get(port, "127.0.0.1", "/").as_ref()) {
                            ok.fetch_add(1, Ordering::SeqCst);
                        } else {
                            failed.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                })
            };
            std::thread::sleep(Duration::from_secs(1));
            let cgi = &runner.services()[0].service;
            let victim = &cgi.members()[1];
            let killed = victim.status().pid.unwrap();
            terminate_process(killed, 1).unwrap();
            let killed_at = Instant::now();
            let mut back = None;
            while killed_at.elapsed() < Duration::from_secs(15) {
                let status = victim.status();
                if status.state == ServiceState::Running && status.pid != Some(killed) {
                    back = status.pid;
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let recovery = killed_at.elapsed();
            std::thread::sleep(Duration::from_secs(2));
            stop.store(true, Ordering::SeqCst);
            client.join().unwrap();
            let (ok, failed) = (ok.load(Ordering::SeqCst), failed.load(Ordering::SeqCst));
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let victim_port = victim.spec().ports[0];
            println!(
                "{label}: worker :{victim_port} (PID {killed}) back as {back:?} after {:.2} s; {ok} requests answered, {failed} failed",
                recovery.as_secs_f32()
            );
            if back.is_none() {
                problems.push(format!("{label}: the killed worker did not come back"));
            }
            // Only a request on the killed worker at that moment may fail.
            if failed > 1 || ok < 50 {
                problems.push(format!("{label}: {ok} answered, {failed} failed"));
            }
            let note = format!(
                "PenDevo: php-cgi :{victim_port} stopped unexpectedly (exit code 1); starting it again."
            );
            if !text.contains(&note) {
                problems.push(format!("{label}: the log does not say so:\n{text}"));
            }
            if cgi.status().state != ServiceState::Running {
                problems.push(format!("{label}: php-cgi is {:?}", cgi.status().state));
            }
            if !ports::accepts_connections(victim_port, Duration::from_millis(500)) {
                problems.push(format!("{label}: nothing listens on {victim_port}"));
            }
            let pids = worker_pids(&runner);
            runner.stop();
            let mut all_ports = block(&project);
            all_ports.push(port);
            let mut gone = pids;
            gone.push(killed);
            assert_all_gone(&gone, &all_ports);
            pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Saves a change of a running project as the app does: only the affected processes restart,
/// or the whole project when it cannot keep any.
///
/// * `old` - the runner the project runs with now.
/// * `project` - the changed project.
///
/// Returns the new runner.
fn save_and_restart(setup: &Setup, old: &ProjectRunner, project: &Project) -> ProjectRunner {
    let before = old.read_inputs();
    let mut runner =
        ProjectRunner::prepare(&setup.paths, &setup.settings, project, clock()).unwrap();
    // A changed PHP version renames php-cgi, so the engine restarts the whole project.
    let Some(positions) = runner.take_over(old, &before) else {
        old.stop();
        start(&runner);
        return runner;
    };
    let old_parts: Vec<_> = positions
        .iter()
        .map(|position| Arc::clone(&old.services()[*position].service))
        .collect();
    runner.restart_parts(&old_parts, &positions).unwrap();
    runner
}

/// Runtime > Workers 4 -> 2 -> 6 changes the number of php-cgi processes after Save and
/// restart; PHP 7.0 -> 8.4 -> 7.0 switches between one process per worker and one process
/// with children; a port of the block taken by another program stops the start with the
/// plain port error and leaves nothing running.
#[test]
#[ignore = "downloads PHP 7.0, PHP 8.4 and Nginx once; run with --ignored"]
fn worker_count_php_switch_and_a_taken_port() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let php70 = old_php(&setup, "7.0").expect("PHP 7.0 runs");
    for server in [WebServerKind::Nginx, WebServerKind::Apache] {
        let offset = if server == WebServerKind::Nginx { 0 } else { 1 };
        let name = format!("real-workers-change-{offset}");
        let mut project = worker_project(
            &setup,
            &name,
            &php70.version,
            server,
            (18360 + offset, 19600 + offset * 10),
            4,
        );
        let port = backend(&project);
        let runner =
            ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
        start(&runner);
        wait_for_page(port, "127.0.0.1", " end", Duration::from_secs(20));
        assert_eq!(worker_pids(&runner).len(), 4);
        let mut every_pid = worker_pids(&runner);

        let mut runner = runner;
        for workers in [2, 6] {
            if let Runtime::Php(php) = &mut project.runtime {
                php.workers = workers;
            }
            runner = save_and_restart(&setup, &runner, &project);
            let page = wait_for_page(port, "127.0.0.1", " end", Duration::from_secs(20));
            assert!(
                page.text.contains(&format!("php={}", php70.version)),
                "{}",
                page.text
            );
            let pids = worker_pids(&runner);
            println!("{server:?}: {workers} workers -> php-cgi {pids:?}");
            assert_eq!(pids.len(), usize::from(workers));
            for port in block(&project) {
                assert!(
                    ports::accepts_connections(port, Duration::from_millis(500)),
                    "{port}"
                );
            }
            if workers == 2 {
                // The two ports given up are free again.
                assert_all_gone(&[], &[Port(19602 + offset * 10), Port(19603 + offset * 10)]);
            }
            let (elapsed, _) = four_slow_requests(port);
            let longest = if workers == 2 { 4.0 } else { 2.0 };
            println!(
                "{server:?}: 4 requests of 2 s with {workers} workers took {:.1} s",
                elapsed.as_secs_f32()
            );
            assert!(elapsed.as_secs_f32() < longest + 1.5, "{elapsed:?}");
            every_pid.extend(pids);
        }

        // PHP 8.4: one php-cgi with PHP_FCGI_CHILDREN, as before.
        if let Runtime::Php(php) = &mut project.runtime {
            php.php = setup.php.version.clone();
            php.workers = 4;
        }
        runner = save_and_restart(&setup, &runner, &project);
        let page = wait_for_page(
            port,
            "127.0.0.1",
            &format!("php={}", setup.php.version),
            Duration::from_secs(20),
        );
        assert!(page.text.contains(" end"), "{}", page.text);
        let cgi = &runner.services()[0].service;
        assert_eq!(cgi.members().len(), 1);
        let children = cgi
            .spec()
            .environment
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(OsString::from("PHP_FCGI_CHILDREN")));
        assert_eq!(
            children.map(|(_, value)| value.clone()),
            Some(OsString::from("4"))
        );
        let processes = cgi.process_count().unwrap();
        println!(
            "{server:?}: PHP {} runs one php-cgi, {processes} processes in its job",
            setup.php.version
        );
        assert!(processes >= 5, "{processes}");
        assert_all_gone(&every_pid, &[]);
        let (elapsed, _) = four_slow_requests(port);
        assert!(elapsed < Duration::from_millis(3500), "{elapsed:?}");
        every_pid.extend(cgi.pids().into_iter().flatten());

        // And back to 7.0.
        if let Runtime::Php(php) = &mut project.runtime {
            php.php = php70.version.clone();
        }
        runner = save_and_restart(&setup, &runner, &project);
        wait_for_page(
            port,
            "127.0.0.1",
            &format!("php={}", php70.version),
            Duration::from_secs(20),
        );
        assert_eq!(worker_pids(&runner).len(), 4);
        every_pid.extend(worker_pids(&runner));
        runner.stop();
        let mut all_ports = block(&project);
        all_ports.push(port);
        all_ports.push(Port(19604 + offset * 10));
        all_ports.push(Port(19605 + offset * 10));
        assert_all_gone(&every_pid, &all_ports);

        // A port inside the block taken by another program: the start stops with the plain
        // port error, and no php-cgi is left running.
        let taken = Port(19602 + offset * 10);
        let holder = std::net::TcpListener::bind(("127.0.0.1", taken.0)).unwrap();
        let runner =
            ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
        let cancel = AtomicBool::new(false);
        let error = runner.start(&mut |_| {}, &cancel).unwrap_err().to_string();
        println!("{server:?}: start with port {taken} taken: {error}");
        assert!(
            error.contains(&format!("port {taken} is in use")),
            "{error}"
        );
        let left: Vec<u32> = runner.services()[0]
            .service
            .pids()
            .into_iter()
            .flatten()
            .collect();
        let others: Vec<Port> = block(&project)
            .into_iter()
            .filter(|port| *port != taken)
            .collect();
        assert_all_gone(&left, &others);
        assert_eq!(
            runner.services()[0].service.status().state.kind(),
            StateKind::Crashed
        );
        runner.stop();
        drop(holder);
        pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
    }
}

/// Through the engine: the project runs, the Logs source names the port range, every worker
/// is recorded for Re-attach, and Stop ends every one of them.
#[test]
#[ignore = "downloads PHP 5.6 or 7.0 and Nginx once; run with --ignored"]
fn the_engine_shows_records_and_stops_every_worker() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let php = old_builds(&setup).remove(0);
    let mut settings = Settings::load(setup.paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(setup.paths.data()).unwrap();
    let project = worker_project(
        &setup,
        "real-workers-engine",
        &php.version,
        WebServerKind::Nginx,
        (18370, 19700),
        4,
    );
    pendevo_core::project::save(setup.paths.data(), &project).unwrap();
    let name = project.name.clone();
    let core = TestEngine::start(setup.paths.clone());
    core.send(Command::StartProject(name.clone()));
    let running = poll_snapshot(&core, Duration::from_secs(60), &|snapshot| {
        snapshot.projects.iter().any(|view| {
            view.project.name == name
                && view
                    .processes
                    .iter()
                    .all(|process| process.state == ProcessState::Running)
        })
    })
    .expect("the project runs");
    let view = running
        .projects
        .iter()
        .find(|view| view.project.name == name)
        .unwrap();
    let cgi = view
        .processes
        .iter()
        .find(|process| process.kind == ProcessKind::FastCgi)
        .unwrap();
    assert_eq!(cgi.port, Some(Port(19700)));
    assert_eq!(cgi.last_port, Some(Port(19703)));
    assert_eq!(cgi.workers, Some(4));
    assert_eq!(cgi.logs.len(), 2, "one php-cgi source with its two logs");

    // Every worker is recorded under its own key.
    let started = Instant::now();
    let pids = loop {
        let mut found = Vec::new();
        for record in leftovers::load(&setup.paths.run()) {
            if let Owner::Process { project, process } = &record.owner
                && project == name.as_str()
                && process.starts_with("php-cgi")
            {
                found.push((process.clone(), record.pid));
            }
        }
        if found.len() == 4 || started.elapsed() > Duration::from_secs(10) {
            break found;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let mut keys: Vec<String> = pids.iter().map(|(key, _)| key.clone()).collect();
    keys.sort();
    println!("recorded: {pids:?}");
    assert_eq!(keys, vec!["php-cgi", "php-cgi:2", "php-cgi:3", "php-cgi:4"]);

    core.send(Command::StopProject(name.clone()));
    poll_snapshot(&core, Duration::from_secs(30), &|snapshot| {
        snapshot.projects.iter().any(|view| {
            view.project.name == name
                && view
                    .processes
                    .iter()
                    .all(|process| process.state == ProcessState::Stopped)
        })
    })
    .expect("the project stops");
    let pid_list: Vec<u32> = pids.iter().map(|(_, pid)| *pid).collect();
    let mut all_ports = block(&project);
    all_ports.push(backend(&project));
    assert_all_gone(&pid_list, &all_ports);
    drop(core);
    pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
}

/// Re-attach after PenDevo was gone: every php-cgi worker left running is taken over with its
/// own PID, and Stop then ends all of them.
#[test]
#[ignore = "downloads PHP 5.6 or 7.0 and Nginx once; run with --ignored"]
fn every_worker_left_running_is_reattached() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let php = old_builds(&setup).remove(0);
    let mut settings = Settings::load(setup.paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(setup.paths.data()).unwrap();
    let project = worker_project(
        &setup,
        "real-workers-reattach",
        &php.version,
        WebServerKind::Nginx,
        (18371, 19710),
        3,
    );
    pendevo_core::project::save(setup.paths.data(), &project).unwrap();

    // The previous session: the project's processes run without automatic restarts, as a
    // PenDevo that is gone no longer restarts what it left.
    let runner = ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
    let mut old_session = Vec::new();
    let mut owned = Vec::new();
    for (key, part) in ["php-cgi", "nginx"].into_iter().zip(runner.services()) {
        for (member, service) in part.service.members().iter().enumerate() {
            let mut spec = service.spec().clone();
            spec.auto_restart = false;
            let old = Service::new(spec, clock());
            assert_eq!(old.start().unwrap().state, ServiceState::Running);
            let process = if member == 0 {
                key.to_owned()
            } else {
                format!("{key}:{}", member + 1)
            };
            owned.push((process, old.status().pid.unwrap()));
            old_session.push(old);
        }
    }
    drop(runner);
    wait_for_page(
        backend(&project),
        "127.0.0.1",
        " end",
        Duration::from_secs(10),
    );
    let mut records = Vec::new();
    for (process, pid) in &owned {
        let identity = process_identity(*pid).unwrap();
        records.push(leftovers::Record {
            owner: Owner::Process {
                project: project.name.as_str().to_owned(),
                process: process.clone(),
            },
            pid: *pid,
            created: identity.created,
            program: identity.program,
        });
    }
    leftovers::save(&setup.paths.run(), &records).unwrap();
    // Their jobs stay open until the test ends, as if PenDevo had been killed in a way that
    // did not end its services.
    std::mem::forget(old_session);

    let core = TestEngine::start(setup.paths.clone());
    poll_snapshot(&core, Duration::from_secs(10), &|snapshot| {
        snapshot.leftovers.len() == owned.len()
    })
    .expect("the leftovers are offered");
    core.send(Command::ReattachLeftovers);
    let name = project.name.clone();
    poll_snapshot(&core, Duration::from_secs(20), &|snapshot| {
        snapshot.leftovers.is_empty()
            && snapshot.projects.iter().any(|view| {
                view.project.name == name
                    && view
                        .processes
                        .iter()
                        .all(|process| process.state == ProcessState::Running)
            })
    })
    .expect("the project runs again");
    // Every worker kept its process: the records name the same PIDs again.
    let started = Instant::now();
    loop {
        let mut recorded: Vec<(String, u32)> = leftovers::load(&setup.paths.run())
            .into_iter()
            .filter_map(|record| match record.owner {
                Owner::Process { project, process } if project == name.as_str() => {
                    Some((process, record.pid))
                }
                _ => None,
            })
            .collect();
        recorded.sort();
        let mut expected = owned.clone();
        expected.sort();
        if recorded == expected {
            println!("re-attached: {recorded:?}");
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "recorded {recorded:?}, expected {expected:?}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    let page = wait_for_page(
        backend(&project),
        "127.0.0.1",
        " end",
        Duration::from_secs(5),
    );
    assert!(page.text.contains(" end"), "{}", page.text);

    core.send(Command::StopProject(name.clone()));
    poll_snapshot(&core, Duration::from_secs(30), &|snapshot| {
        snapshot.projects.iter().any(|view| {
            view.project.name == name
                && view
                    .processes
                    .iter()
                    .all(|process| process.state == ProcessState::Stopped)
        })
    })
    .expect("the project stops");
    let pids: Vec<u32> = owned.iter().map(|(_, pid)| *pid).collect();
    let mut all_ports = block(&project);
    all_ports.push(backend(&project));
    assert_all_gone(&pids, &all_ports);
    drop(core);
    pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
}
