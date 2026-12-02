//! Milestone 14 with the real `cloudflared` from GitHub: it installs and reports its version; a
//! quick tunnel passes the visitor's `Host`; a PHP project shared through the engine answers
//! at its public address with HTTPS on, and the tunnel ends when the project stops.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test real_share -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Read, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pendevo_core::builds::list_builds;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::process::supervisor::Service;
use pendevo_core::runtime::tunnel::{
    QUICK_ADDRESS_TIMEOUT, log_length, quick_tunnel_spec, share_log, wait_for_quick_address,
};

mod common;

use common::{clock, ensure_installed, root, setup};

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use pendevo_core::api::{Command, CoreHandle, ProjectStatus, ShareRequest, ShareState, Snapshot};
use pendevo_core::project::{
    Behaviour, Commands, NodeOptions, PhpOverrides, PhpRuntime, Project, ProjectId, Runtime,
    Template, WebServer,
};
use pendevo_core::services::proxy::ProxyFolders;
use pendevo_core::settings::WebServerKind;

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "downloads cloudflared (55 MB) unless it is cached"]
fn cloudflared_installs_and_reports_its_version() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let releases = catalog.releases(ComponentKind::Cloudflared);
    assert_eq!(releases.len(), 1);
    ensure_installed(&paths, releases[0]);
    let builds = list_builds(&paths.bin(), ComponentKind::Cloudflared);
    let build = builds
        .iter()
        .find(|build| build.manifest.version == releases[0].version)
        .unwrap_or_else(|| panic!("cloudflared {} is not listed", releases[0].version));
    let program = build.folder.join("cloudflared.exe");
    assert!(program.is_file());
    let output = std::process::Command::new(&program)
        .arg("--version")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains(&releases[0].version),
        "cloudflared --version printed: {text}"
    );
}

/// Starts a tiny HTTP server on 127.0.0.1 that answers every request with the `Host` and
/// `X-Forwarded-Proto` it received.
///
/// Returns the port and a flag that stops the server.
fn echo_server() -> (u16, std::sync::Arc<AtomicBool>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&stop);
    std::thread::spawn(move || {
        while !flag.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut buffer = [0u8; 8192];
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let mut host = String::new();
                    let mut proto = String::new();
                    for line in request.lines() {
                        let lower = line.to_ascii_lowercase();
                        if let Some(value) = lower.strip_prefix("host:") {
                            host = value.trim().to_owned();
                        }
                        if let Some(value) = lower.strip_prefix("x-forwarded-proto:") {
                            proto = value.trim().to_owned();
                        }
                    }
                    let body = format!("host={host};proto={proto}");
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    });
    (port, stop)
}

/// Fetches a public URL with Windows' curl.exe, retrying while Cloudflare's DNS learns the
/// new name.
///
/// * `url` - the address.
///
/// Returns the body of the first 200 answer.
fn fetch_public(url: &str) -> String {
    let started = std::time::Instant::now();
    let mut last = String::new();
    while started.elapsed() < Duration::from_secs(90) {
        let output = std::process::Command::new("curl.exe")
            .args(["-s", "-S", "--max-time", "15", "-w", "\n%{http_code}", url])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if text.trim_end().ends_with("200") {
            let body = text
                .trim_end()
                .trim_end_matches("200")
                .trim_end()
                .to_owned();
            return body;
        }
        last = format!("{text} {}", String::from_utf8_lossy(&output.stderr));
        std::thread::sleep(Duration::from_secs(3));
    }
    panic!("{url} did not answer 200: {last}");
}

#[test]
#[ignore = "opens a real quick tunnel on trycloudflare.com"]
fn a_quick_tunnel_passes_the_public_host() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let release = catalog.releases(ComponentKind::Cloudflared)[0];
    ensure_installed(&paths, release);
    let program = list_builds(&paths.bin(), ComponentKind::Cloudflared)
        .into_iter()
        .find(|build| build.manifest.version == release.version)
        .unwrap()
        .folder
        .join("cloudflared.exe");
    let (port, stop) = echo_server();
    let spec = quick_tunnel_spec(&paths, &program, "echo", Port(port));
    std::fs::create_dir_all(&spec.working_dir).unwrap();
    std::fs::create_dir_all(paths.share_logs()).unwrap();
    let log = share_log(&paths, "echo");
    let from = log_length(&log);
    let service = Service::new(spec, clock());
    service.start().unwrap();
    let address = wait_for_quick_address(&service, &log, from, QUICK_ADDRESS_TIMEOUT).unwrap();
    println!("quick tunnel: {address}");
    let body = fetch_public(&address);
    println!("answer: {body}");
    let host = address.trim_start_matches("https://");
    assert!(body.contains(&format!("host={host}")), "{body}");
    assert!(body.contains("proto=https"), "{body}");
    service.stop().unwrap();
    stop.store(true, Ordering::SeqCst);
}

/// Waits until a snapshot passes a check.
///
/// * `core` - the engine.
/// * `what` - what is waited for, for the panic message.
/// * `timeout` - how long to wait.
/// * `check` - the check.
///
/// Returns the snapshot that passed.
fn wait_for_snapshot(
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
            let mut notices = Vec::new();
            for notice in &snapshot.notices {
                notices.push(notice.text.clone());
            }
            panic!("timed out waiting for {what}; notices: {notices:?}");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Returns a project's view from a snapshot.
///
/// * `snapshot` - the snapshot.
/// * `name` - the project.
fn project_view<'a>(
    snapshot: &'a Snapshot,
    name: &str,
) -> Option<&'a pendevo_core::api::ProjectView> {
    snapshot.projects.iter().find(|view| view.name() == name)
}

#[test]
#[ignore = "opens a real quick tunnel on trycloudflare.com through the engine"]
fn a_php_project_is_shared_through_the_engine_and_stops_with_it() {
    share_php_through_engine(ShareRequest::Quick);
}

#[test]
#[ignore = "waits up to 10 minutes for the owner to log in to Cloudflare in the browser"]
fn cloudflare_connects_with_the_owners_account() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Cloudflared, "")]);
    let core = pendevo_core::engine::start(setup.paths.clone(), Arc::new(|| {})).unwrap();
    if core.snapshot().cloudflare.connected {
        println!("already connected: {:?}", core.snapshot().cloudflare);
        return;
    }
    core.send(Command::ConnectCloudflare);
    let snapshot = wait_for_snapshot(&core, "the login", Duration::from_secs(660), &|snapshot| {
        snapshot.cloudflare.connected
            || (snapshot.cloudflare.task.is_none() && !snapshot.notices.is_empty())
    });
    println!("{:?}", snapshot.cloudflare);
    assert!(snapshot.cloudflare.connected, "{:?}", snapshot.notices);
    assert!(
        snapshot
            .cloudflare
            .tunnel
            .as_deref()
            .unwrap()
            .starts_with("pendevo-")
    );
}

#[test]
#[ignore = "shares on the owner's Cloudflare domain; run cloudflare_connects_with_the_owners_account first"]
fn a_php_project_is_shared_on_the_owners_domain() {
    let paths = Paths::at(&root());
    let account = pendevo_core::runtime::cloudflare::load_account(&paths)
        .expect("Cloudflare is not connected in the test data folder");
    let domain = account.domain.expect("the account has no domain");
    share_php_through_engine(ShareRequest::Named {
        hostname: format!("share-php.{domain}"),
    });
}

/// Shares a plain PHP project through the engine, checks that the public address answers
/// with HTTPS on and the public host, then stops the project and checks the share ended.
///
/// * `request` - a quick or a named tunnel.
fn share_php_through_engine(request: ShareRequest) {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Cloudflared, "")]);
    let paths = setup.paths.clone();
    let name = "share-php";
    let folder = root().join("www").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("index.php"),
        "<?php echo 'scheme=' . ((($_SERVER['HTTPS'] ?? '') === 'on') ? 'https' : 'http') . ' host=' . $_SERVER['HTTP_HOST'];\n",
    )
    .unwrap();
    let project = Project {
        schema: 1,
        name: ProjectId::new(name).unwrap(),
        folder,
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: Runtime::Php(PhpRuntime {
            php: setup.php.version.clone(),
            web_server: WebServer {
                kind: WebServerKind::Apache,
                version: setup.apache.version.clone(),
            },
            backend_port: Port(18190),
            fastcgi_port: Port(19192),
            workers: 2,
            node: None,
        }),
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment: BTreeMap::new(),
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    };
    pendevo_core::project::save(paths.data(), &project).unwrap();
    let mut settings = pendevo_core::settings::Settings::load(paths.data()).unwrap();
    settings.proxy.port = Port(18000);
    settings.proxy.start_on_open = true;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();

    let core = pendevo_core::engine::start(paths.clone(), Arc::new(|| {})).unwrap();
    wait_for_snapshot(
        &core,
        "the Web proxy",
        Duration::from_secs(30),
        &|snapshot| snapshot.proxy.state == pendevo_core::api::ProcessState::Running,
    );
    let id = ProjectId::new(name).unwrap();
    core.send(Command::StartProject(id.clone()));
    wait_for_snapshot(&core, "the project", Duration::from_secs(60), &|snapshot| {
        project_view(snapshot, name).is_some_and(|view| view.status == ProjectStatus::Running)
    });
    core.send(Command::StartShare {
        project: id.clone(),
        request,
    });
    let snapshot = wait_for_snapshot(&core, "the share", Duration::from_secs(60), &|snapshot| {
        project_view(snapshot, name)
            .and_then(|view| view.share.as_ref())
            .is_some_and(|share| share.state == ShareState::Live)
    });
    let url = project_view(&snapshot, name)
        .unwrap()
        .share
        .as_ref()
        .unwrap()
        .url
        .clone()
        .unwrap();
    println!("shared at {url}");
    let folders = ProxyFolders::of(&paths);
    let route_file = folders.share_file(name);
    let started = Instant::now();
    while !route_file.is_file() && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(route_file.is_file(), "no share route");
    let body = fetch_public(&url);
    println!("answer: {body}");
    let host = url.trim_start_matches("https://");
    assert_eq!(body, format!("scheme=https host={host}"));

    core.send(Command::StopProject(id));
    wait_for_snapshot(
        &core,
        "the share to end",
        Duration::from_secs(30),
        &|snapshot| project_view(snapshot, name).is_some_and(|view| view.share.is_none()),
    );
    let started = Instant::now();
    while route_file.exists() && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!route_file.exists(), "the share route stays");
    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(paths.data().join("projects").join(name));
}
