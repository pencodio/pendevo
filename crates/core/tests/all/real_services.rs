//! Milestone 5 "done when", with the real servers (spec: "Integration with real services",
//! the nightly test):
//! - a PHP page is served through Apache, through Nginx and through `<name>.localhost` on
//!   the Web proxy;
//! - MySQL keeps its data across a restart (and stops gracefully);
//! - a Next.js folder without `node_modules` installs and serves on its port with one
//!   Start, and hot reload works through the domain;
//! - Redis and Mailpit start and stop.
//!
//! The components are downloaded once into `target\tmp\real-config` (shared with
//! `real_config.rs`); the Next.js test also downloads npm packages. Run with
//! `cargo test -p pendevo-core --test all real_services:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pendevo_core::builds::list_builds;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::admin;
use pendevo_core::databases::import_user::ImportUser;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::process::supervisor::Service;
use pendevo_core::project::{
    Commands, InstallStep, JsEngine, JsRuntime, PhpRuntime, ProcessCommand, Project, Runtime,
    Template, WebServer,
};
use pendevo_core::runtime::env::Environment;
use pendevo_core::runtime::mysql::{
    ImportInput, MysqlServer, dump_database, error_log, import_sql, known_collations,
    list_databases, run_sql,
};
use pendevo_core::runtime::oneshot::{self, OneShot};
use pendevo_core::runtime::project::{ProjectRunner, arguments};
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::runtime::shared::{adminer_spec, mailpit_spec, redis_spec};
use pendevo_core::runtime::write_dns_preload;
use pendevo_core::services::proxy::ExtraRoute;
use pendevo_core::settings::WebServerKind;

use crate::common::wait_for_snapshot;
use crate::common::{Setup, clock, http_get, release, root, setup, start, wait_for_page};
use crate::common::{blank_project, php_runtime, web_server};
use crate::common::{cookies_of, http_raw};

/// The tests share one data folder and the proxy folder in it, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Release checklist: `PHP_FCGI_CHILDREN` works on every bundled PHP build. Each build runs
/// behind Nginx with 4 workers and answers 4 slow requests (2 s each) at the same time: with
/// one worker they would take 8 s. Downloads every PHP build once.
#[test]
#[ignore = "downloads every PHP build once; run with --ignored"]
fn every_php_build_serves_four_requests_in_parallel() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let catalog = Catalog::built_in().unwrap();
    let mut problems: Vec<String> = Vec::new();

    for (index, php) in catalog.releases(ComponentKind::Php).into_iter().enumerate() {
        crate::common::ensure_installed(&setup.paths, php);
        let offset = u16::try_from(index).unwrap();
        let backend = Port(18200 + offset);
        let fastcgi = Port(19200 + offset * 10);
        let name = format!("real-workers-{index}");
        let folder = root().join("www").join(&name);
        std::fs::create_dir_all(folder.join("public")).unwrap();
        std::fs::write(
            folder.join("public").join("index.php"),
            "<?php sleep(2); echo 'slow page on PHP ' . PHP_VERSION;\n",
        )
        .unwrap();
        let mut project = base_project(
            &name,
            &folder,
            Runtime::Php(PhpRuntime {
                php: php.version.clone(),
                web_server: WebServer {
                    kind: WebServerKind::Nginx,
                    version: setup.nginx.version.clone(),
                },
                backend_port: backend,
                fastcgi_port: fastcgi,
                workers: 4,
                node: None,
            }),
        );
        project.web_root = "public".to_owned();
        let runner =
            ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
        start(&runner);
        wait_for_page(backend, "127.0.0.1", "slow page", Duration::from_secs(20));

        let processes = runner.services()[0].service.process_count().unwrap();
        let started = Instant::now();
        let mut requests = Vec::new();
        for _ in 0..4 {
            requests.push(std::thread::spawn(move || {
                http_get(backend, "127.0.0.1", "/")
            }));
        }
        let mut answered = 0;
        for request in requests {
            if let Some(page) = request.join().unwrap()
                && page.text.contains("slow page")
            {
                answered += 1;
            }
        }
        let elapsed = started.elapsed();
        runner.stop();

        println!(
            "PHP {}: {processes} processes in the php-cgi job, 4 requests of 2 s answered {answered} in {:.1} s",
            php.version,
            elapsed.as_secs_f32()
        );
        if processes < 5 {
            problems.push(format!(
                "PHP {}: only {processes} processes in the job",
                php.version
            ));
        }
        if answered != 4 {
            problems.push(format!(
                "PHP {}: {answered} of 4 requests answered",
                php.version
            ));
        }
        if elapsed > Duration::from_secs(6) {
            problems.push(format!(
                "PHP {}: 4 requests took {:.1} s, so they did not run in parallel",
                php.version,
                elapsed.as_secs_f32()
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Runs one client of the `*.localhost` matrix and returns what it printed on one line.
///
/// * `program` - the executable.
/// * `args` - its arguments.
/// * `environment` - its whole environment.
/// * `folder` - the working folder.
/// * `log` - the file its output goes to.
///
/// Returns the output, or the error when it could not run.
fn matrix_client(
    program: &Path,
    args: &[&str],
    environment: &Environment,
    folder: &Path,
    log: &Path,
) -> String {
    let _ = std::fs::remove_file(log);
    let result = oneshot::run(
        &OneShot {
            program: program.to_path_buf(),
            command_line: arguments(args),
            working_dir: folder.to_path_buf(),
            environment: environment.to_list(),
            log_file: log.to_path_buf(),
            timeout: Duration::from_secs(60),
        },
        None,
    );
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let mut line = String::new();
    for part in text.lines() {
        let part = part.trim();
        if part.is_empty() || part.starts_with('[') && part.contains("PenDevo") {
            continue;
        }
        if !line.is_empty() {
            line.push_str(" | ");
        }
        line.push_str(part);
    }
    match result {
        Ok(_) => line,
        Err(error) => format!("could not run: {error} {line}"),
    }
}

/// Release checklist: server-side resolution of `*.localhost` on this machine. A server
/// listens on 127.0.0.1 only and each client asks for `shop-api.localhost`: Node `fetch`,
/// `http.get` and axios with and without the DNS preload, Bun with and without it, PHP curl
/// and `file_get_contents` on every bundled PHP build, and `curl.exe`. Prints the table that
/// goes into the README. Only the cases PenDevo promises (Node with the preload) must pass;
/// the rest are covered by the Hint and Copy internal URL.
#[test]
#[ignore = "downloads Node.js, Bun, every PHP build and axios; run with --ignored"]
fn server_side_localhost_matrix() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24."), (ComponentKind::Bun, "")]);
    let catalog = Catalog::built_in().unwrap();
    for php in catalog.releases(ComponentKind::Php) {
        crate::common::ensure_installed(&setup.paths, php);
    }

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(
                b"HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 15\r\n\r\nhello from ipv4",
            );
        }
    });
    let url = format!("http://shop-api.localhost:{port}/");
    let folder = root().join("www").join("real-localhost-matrix");
    std::fs::create_dir_all(&folder).unwrap();
    let log = setup.paths.run().join("localhost-matrix.log");
    let mut rows: Vec<(String, String)> = Vec::new();

    // Node: the project's environment has the preload; the plain one has only Node on PATH.
    let node = release(&catalog, ComponentKind::Node, "24.");
    let node_dir = component_dir(&setup.paths.bin(), ComponentKind::Node, &node.version);
    let node_exe = node_dir.join("node.exe");
    let mut node_project = base_project(
        "real-localhost-matrix",
        &folder,
        Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: node.version.clone(),
            app_port: Port(13007),
        }),
    );
    let with_preload =
        ProjectRunner::terminal_environment(&setup.paths, &setup.settings, &node_project).unwrap();
    node_project.node.resolve_localhost = false;
    let without_preload =
        ProjectRunner::terminal_environment(&setup.paths, &setup.settings, &node_project).unwrap();
    if !folder.join("node_modules").join("axios").is_dir() {
        let npm = node_dir
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join("npm-cli.js");
        let npm_text = npm.to_string_lossy().into_owned();
        std::fs::write(folder.join("package.json"), "{\"private\": true}\n").unwrap();
        let output = matrix_client(
            &node_exe,
            &[&npm_text, "install", "axios", "--no-audit", "--no-fund"],
            &without_preload,
            &folder,
            &log,
        );
        println!("npm install axios: {output}");
    }
    let node_scripts = [
        (
            "fetch",
            format!(
                "fetch('{url}').then(function (r) {{ return r.text(); }}).then(function (t) {{ console.log(t); }}).catch(function (e) {{ console.log('FAILED ' + (e.cause ? e.cause.code || e.cause.message : e.message)); }});"
            ),
        ),
        (
            "http.get",
            format!(
                "require('http').get('{url}', function (res) {{ let body = ''; res.on('data', function (c) {{ body += c; }}); res.on('end', function () {{ console.log(body); }}); }}).on('error', function (e) {{ console.log('FAILED ' + e.code); }});"
            ),
        ),
        (
            "axios",
            format!(
                "require('axios').get('{url}').then(function (r) {{ console.log(r.data); }}).catch(function (e) {{ console.log('FAILED ' + e.code); }});"
            ),
        ),
    ];
    for (name, script) in &node_scripts {
        for (label, environment) in [
            ("with the preload", &with_preload),
            ("without the preload", &without_preload),
        ] {
            let output = matrix_client(&node_exe, &["-e", script], environment, &folder, &log);
            rows.push((format!("Node {} {name}, {label}", node.version), output));
        }
    }

    // Bun: its fetch with no preload, with --preload and with BUN_OPTIONS.
    let bun = release(&catalog, ComponentKind::Bun, "");
    let bun_exe =
        component_dir(&setup.paths.bin(), ComponentKind::Bun, &bun.version).join("bun.exe");
    let preload = write_dns_preload(&setup.paths).unwrap();
    let preload_text = preload.to_string_lossy().into_owned();
    let bun_fetch = node_scripts[0].1.clone();
    let output = matrix_client(
        &bun_exe,
        &["-e", &bun_fetch],
        &without_preload,
        &folder,
        &log,
    );
    rows.push((format!("Bun {} fetch, no preload", bun.version), output));
    let output = matrix_client(
        &bun_exe,
        &["--preload", &preload_text, "-e", &bun_fetch],
        &without_preload,
        &folder,
        &log,
    );
    rows.push((format!("Bun {} fetch, --preload", bun.version), output));
    let mut bun_options = without_preload;
    bun_options.set("BUN_OPTIONS", format!("--preload \"{preload_text}\""));
    let output = matrix_client(&bun_exe, &["-e", &bun_fetch], &bun_options, &folder, &log);
    rows.push((
        format!("Bun {} fetch, BUN_OPTIONS=--preload", bun.version),
        output,
    ));
    let bun_http = node_scripts[1].1.clone();
    let output = matrix_client(&bun_exe, &["-e", &bun_http], &bun_options, &folder, &log);
    rows.push((
        format!("Bun {} http.get, BUN_OPTIONS=--preload", bun.version),
        output,
    ));

    // PHP: curl and file_get_contents on every bundled build, with only the curl extension.
    let system = Environment::from_system();
    for php in catalog.releases(ComponentKind::Php) {
        let php_dir = component_dir(&setup.paths.bin(), ComponentKind::Php, &php.version);
        let php_exe = php_dir.join("php.exe");
        let extension_dir = format!("extension_dir={}", php_dir.join("ext").display());
        let curl = format!(
            "$c = curl_init('{url}'); curl_setopt($c, CURLOPT_RETURNTRANSFER, true); curl_setopt($c, CURLOPT_CONNECTTIMEOUT, 5); $r = curl_exec($c); echo $r === false ? 'FAILED ' . curl_error($c) : $r;"
        );
        let streams = format!(
            "$r = @file_get_contents('{url}'); echo $r === false ? 'FAILED ' . error_get_last()['message'] : $r;"
        );
        let base = [
            "-n",
            "-d",
            &extension_dir,
            "-d",
            "extension=curl",
            "-d",
            "default_socket_timeout=5",
            "-r",
        ];
        let mut curl_args: Vec<&str> = base.to_vec();
        curl_args.push(&curl);
        let output = matrix_client(&php_exe, &curl_args, &system, &folder, &log);
        rows.push((format!("PHP {} curl", php.version), output));
        let mut stream_args: Vec<&str> = base.to_vec();
        stream_args.push(&streams);
        let output = matrix_client(&php_exe, &stream_args, &system, &folder, &log);
        rows.push((format!("PHP {} file_get_contents", php.version), output));
    }

    // curl.exe from Windows.
    let curl_exe = Path::new(r"C:\Windows\System32\curl.exe");
    let output = matrix_client(
        curl_exe,
        &["-s", "-S", "-m", "5", &url],
        &system,
        &folder,
        &log,
    );
    rows.push(("curl.exe (Windows)".to_owned(), output));

    println!("| Client | Result |");
    println!("|---|---|");
    let mut problems = Vec::new();
    for (client, output) in &rows {
        let works = output.contains("hello from ipv4");
        let result = if works {
            "works".to_owned()
        } else {
            format!("fails: {output}")
        };
        println!("| {client} | {result} |");
        if client.starts_with("Node") && client.ends_with("with the preload") && !works {
            problems.push(format!("{client}: {output}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Opens a WebSocket like a browser on the page would, and returns the first answer.
fn websocket_handshake(port: Port, host: &str, path: &str) -> String {
    let mut socket = TcpStream::connect(("127.0.0.1", port.0)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let handshake = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    socket.write_all(handshake.as_bytes()).unwrap();
    let mut buffer = [0u8; 1024];
    match socket.read(&mut buffer) {
        Ok(read) => String::from_utf8_lossy(&buffer[..read]).into_owned(),
        Err(error) => format!("no answer: {error}"),
    }
}

/// Sends one inline Redis command and returns the raw reply.
fn redis_command(port: Port, command: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port.0)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .write_all(format!("{command}\r\n").as_bytes())
        .unwrap();
    let mut buffer = [0u8; 256];
    let read = stream.read(&mut buffer).unwrap();
    String::from_utf8_lossy(&buffer[..read]).into_owned()
}

fn base_project(name: &str, folder: &Path, runtime: Runtime) -> Project {
    let mut project = blank_project(name, folder, runtime);
    project
        .environment
        .insert("PENDEVO_TEST".to_owned(), name.to_owned());
    project
}

fn php_project(
    setup: &Setup,
    name: &str,
    kind: WebServerKind,
    backend: u16,
    fastcgi: u16,
) -> Project {
    let folder = root().join("www").join(name);
    std::fs::create_dir_all(folder.join("public")).unwrap();
    std::fs::write(
        folder.join("public").join("index.php"),
        "<?php echo 'hello from ' . getenv('PENDEVO_TEST') . ' on PHP ' . PHP_VERSION . ' via ' . PHP_SAPI;\n",
    )
    .unwrap();
    let runtime = php_runtime(
        &setup.php.version,
        web_server(setup, kind),
        (backend, fastcgi),
        4,
    );
    let mut project = base_project(name, &folder, runtime);
    project.web_root = "public".to_owned();
    project.template = Template::Laravel;
    project
}

#[test]
#[ignore = "downloads PHP, Apache, Nginx and the CA bundle once; run with --ignored"]
fn php_is_served_through_both_web_servers_and_the_proxy() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let apache_project = php_project(&setup, "real-apache", WebServerKind::Apache, 18080, 19100);
    let nginx_project = php_project(&setup, "real-nginx", WebServerKind::Nginx, 18081, 19110);
    let apache =
        ProjectRunner::prepare(&setup.paths, &setup.settings, &apache_project, clock()).unwrap();
    let nginx =
        ProjectRunner::prepare(&setup.paths, &setup.settings, &nginx_project, clock()).unwrap();
    start(&apache);
    start(&nginx);

    let page = wait_for_page(Port(18080), "127.0.0.1", "hello", Duration::from_secs(10));
    assert_eq!(page.status, 200, "{}", page.text);
    assert!(
        page.text.contains("hello from real-apache on PHP 8.4"),
        "{}",
        page.text
    );
    assert!(page.text.contains("via cgi-fcgi"), "{}", page.text);
    let page = wait_for_page(Port(18081), "127.0.0.1", "hello", Duration::from_secs(10));
    assert_eq!(page.status, 200, "{}", page.text);
    assert!(
        page.text.contains("hello from real-nginx on PHP 8.4"),
        "{}",
        page.text
    );

    // Spec: "Verify the worker count in tests (process count in the job)".
    let cgi = &apache.services()[0];
    let count = cgi.service.process_count().unwrap();
    println!("php-cgi job with PHP_FCGI_CHILDREN=4 holds {count} processes");
    assert!(
        count >= 5,
        "PHP_FCGI_CHILDREN had no effect: {count} processes"
    );

    // The Web proxy, on a high port so the test needs no free port 80.
    let proxy_port = Port(18000);
    let nginx_dir = component_dir(
        &setup.paths.bin(),
        ComponentKind::Nginx,
        &setup.nginx.version,
    );
    let proxy = ProxyServer::new(&setup.paths, &nginx_dir, proxy_port, clock());
    let projects = vec![apache_project.clone(), nginx_project.clone()];
    assert_eq!(
        proxy.start(&projects).unwrap().state.kind(),
        StateKind::Running
    );
    let page = wait_for_page(
        proxy_port,
        "real-apache.localhost",
        "hello",
        Duration::from_secs(10),
    );
    assert!(
        page.text.contains("hello from real-apache"),
        "{}",
        page.text
    );
    let page = wait_for_page(
        proxy_port,
        "real-nginx.localhost",
        "hello",
        Duration::from_secs(10),
    );
    assert!(page.text.contains("hello from real-nginx"), "{}", page.text);
    let page = http_get(proxy_port, "unknown.localhost", "/").unwrap();
    assert!(page.text.contains("PenDevo projects"), "{}", page.text);
    // [::1] answers too, for programs that try it first (Node 18). Skipped without IPv6.
    if std::net::TcpListener::bind("[::1]:0").is_ok() {
        assert_eq!(proxy.take_ipv6_warning(), None);
        let address = std::net::SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, proxy_port.0));
        let answer = ipv6_get(address, "real-nginx.localhost");
        assert!(answer.contains("hello from real-nginx"), "{answer}");
        // With Node 18 in the test data (bin\node\18.x), check the program itself.
        if let Some(output) = node18_get(&setup.paths, proxy_port, "real-nginx.localhost") {
            assert!(
                output.contains("hello from real-nginx"),
                "Node 18: {output}"
            );
        }
    }

    // A route change goes through the queue: test, then reload.
    let mut with_alias = apache_project.clone();
    with_alias
        .aliases
        .push("www.real-apache.localhost".to_owned());
    let first = proxy.update(vec![apache_project, nginx_project.clone()]);
    let second = proxy.update(vec![with_alias, nginx_project]);
    assert_eq!(second.wait(Duration::from_secs(30)), Some(Ok(())));
    assert_eq!(first.wait(Duration::from_secs(1)), Some(Ok(())));
    let page = wait_for_page(
        proxy_port,
        "www.real-apache.localhost",
        "hello from real-apache",
        Duration::from_secs(10),
    );
    assert!(
        page.text.contains("hello from real-apache"),
        "{}",
        page.text
    );

    // A stopped project gets the built-in 502 page.
    nginx.stop();
    let page = http_get(proxy_port, "real-nginx.localhost", "/").unwrap();
    assert_eq!(page.status, 502, "{}", page.text);
    assert!(
        page.text.contains("This project is not running"),
        "{}",
        page.text
    );

    apache.stop();
    proxy.stop();
    for port in [18080, 18081, 19100, 19110, 18000] {
        assert!(ports::is_free(Port(port)), "port {port} is still in use");
    }

    // Another program on [::1] only: the proxy still starts, on 127.0.0.1, with a warning.
    if let Ok(holder) = std::net::TcpListener::bind(("::1", proxy_port.0)) {
        assert_eq!(
            proxy.start(&projects).unwrap().state.kind(),
            StateKind::Running
        );
        let warning = proxy.take_ipv6_warning().unwrap_or_default();
        assert!(warning.contains("[::1]"), "{warning}");
        let page = http_get(proxy_port, "unknown.localhost", "/").unwrap();
        assert!(page.text.contains("PenDevo projects"), "{}", page.text);
        // Node 18 tries only [::1] and reaches the holder instead of the proxy (the holder never
        // answers, so it times out), which is why the user is warned.
        if let Some(output) = node18_get(&setup.paths, proxy_port, "unknown.localhost") {
            assert!(!output.contains("PenDevo projects"), "Node 18: {output}");
        }
        proxy.stop();
        drop(holder);
        assert!(ports::is_free(proxy_port));
    }
}

#[test]
#[ignore = "downloads PHP and Nginx once; run with --ignored"]
fn a_saved_change_restarts_only_the_affected_processes() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let mut project = php_project(&setup, "real-partial", WebServerKind::Nginx, 18082, 19120);
    std::fs::write(
        project.folder.join("public").join("index.php"),
        "<?php echo 'limit ' . ini_get('memory_limit');\n",
    )
    .unwrap();
    project.commands.processes = vec![ProcessCommand {
        name: "worker".to_owned(),
        command: "ping -n 600 127.0.0.1 >nul".to_owned(),
        auto_restart: false,
    }];
    project.php.memory_limit = Some("128M".to_owned());
    let first = ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
    start(&first);
    let page = wait_for_page(Port(18082), "127.0.0.1", "limit", Duration::from_secs(10));
    assert!(page.text.contains("limit 128M"), "{}", page.text);
    let pids = |runner: &ProjectRunner| -> Vec<Option<u32>> {
        runner
            .services()
            .iter()
            .map(|part| part.service.status().pid)
            .collect()
    };
    let before_pids = pids(&first);

    // Saving without a change that runs keeps every process.
    let before = first.read_inputs();
    let mut same =
        ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
    assert_eq!(same.take_over(&first, &before), Some(Vec::new()));
    assert_eq!(pids(&same), before_pids);

    // A PHP override changes php.ini: php-cgi and the worker (PHPRC) restart, Nginx stays.
    project.php.memory_limit = Some("256M".to_owned());
    let before = same.read_inputs();
    let mut changed =
        ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
    let positions = changed.take_over(&same, &before).unwrap();
    assert_eq!(positions, vec![0, 2], "php-cgi and the worker");
    let old_parts: Vec<_> = positions
        .iter()
        .map(|position| std::sync::Arc::clone(&same.services()[*position].service))
        .collect();
    changed.restart_parts(&old_parts, &positions).unwrap();
    let after_pids = pids(&changed);
    assert_eq!(after_pids[1], before_pids[1], "Nginx kept running");
    assert_ne!(after_pids[0], before_pids[0], "php-cgi restarted");
    assert_ne!(after_pids[2], before_pids[2], "the worker restarted");
    for part in changed.services() {
        assert_eq!(
            part.service.status().state.kind(),
            StateKind::Running,
            "{}",
            part.name
        );
    }
    for part in &old_parts {
        assert_eq!(part.status().state.kind(), StateKind::Stopped);
    }
    let page = wait_for_page(
        Port(18082),
        "127.0.0.1",
        "limit 256M",
        Duration::from_secs(10),
    );
    assert!(page.text.contains("limit 256M"), "{}", page.text);
    changed.stop();
}

/// Closing PenDevo while MySQL starts: the closing waits for the start, then stops MySQL
/// cleanly, and the data survives. Prints the timings.
#[test]
#[ignore = "downloads MySQL once; run with --ignored"]
fn mysql_closing_while_it_starts_stops_it_cleanly() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Mysql, "8.4.")]);
    let catalog = Catalog::built_in().unwrap();
    let mysql = release(&catalog, ComponentKind::Mysql, "8.4.");
    let mut instance = Instance {
        pinned_build: None,
        name: "mysql-closing-test".to_owned(),
        engine: Engine::Mysql,
        version: mysql.version,
        port: Port(13317),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let _ = std::fs::remove_dir_all(setup.paths.instance_logs(&instance.name));
    let log_path = error_log(&setup.paths, &instance);
    let shutdowns = || {
        std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .matches("Shutdown complete")
            .count()
    };

    // The first start makes the data folder; then a table to check the data with.
    let mut first = MysqlServer::new(&setup.paths, clock());
    let started = Instant::now();
    first.start(&mut instance).unwrap();
    println!(
        "first start (initialize + start): {:.1}s",
        started.elapsed().as_secs_f32()
    );
    run_sql(
        &setup.paths,
        &instance,
        "CREATE DATABASE closing_test;
CREATE TABLE closing_test.t (id INT PRIMARY KEY);
INSERT INTO closing_test.t VALUES (7);",
    )
    .unwrap();
    first.stop().unwrap();
    let clean_stops = shutdowns();
    assert!(clean_stops >= 1);

    // The closing as the owner chose it: the stop waits for the start, then stops cleanly.
    let server = std::sync::Arc::new(Mutex::new(MysqlServer::new(&setup.paths, clock())));
    let starter = std::sync::Arc::clone(&server);
    let mut start_instance = instance.clone();
    let started = Instant::now();
    let start_thread = std::thread::spawn(move || {
        let result = starter.lock().unwrap().start(&mut start_instance);
        (result, started.elapsed())
    });
    std::thread::sleep(Duration::from_millis(500));
    let quit = Instant::now();
    // Waits for the start (the lock), then stops.
    let status = server.lock().unwrap().stop().unwrap();
    let (result, start_took) = start_thread.join().unwrap();
    println!(
        "quit during start: start took {:.1}s, quit to stopped {:.1}s",
        start_took.as_secs_f32(),
        quit.elapsed().as_secs_f32()
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(status.state.kind(), StateKind::Stopped);
    assert_eq!(shutdowns(), clean_stops + 1, "the stop was not clean");
    assert!(ports::is_free(instance.port));

    // The data is intact.
    let mut last = MysqlServer::new(&setup.paths, clock());
    last.start(&mut instance).unwrap();
    let rows = run_sql(&setup.paths, &instance, "SELECT id FROM closing_test.t;").unwrap();
    assert_eq!(rows.trim(), "7");
    last.stop().unwrap();
}

#[test]
#[ignore = "downloads MySQL once; run with --ignored"]
fn mysql_keeps_its_data_across_a_restart() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Mysql, "8.4.")]);
    let catalog = Catalog::built_in().unwrap();
    let mysql = release(&catalog, ComponentKind::Mysql, "8.4.");
    let mut instance = Instance {
        pinned_build: None,
        name: "mysql-test".to_owned(),
        engine: Engine::Mysql,
        version: mysql.version,
        port: Port(13307),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    // Start from nothing, so the first start initializes the data folder.
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let _ = std::fs::remove_dir_all(setup.paths.instance_logs(&instance.name));
    let mut server = MysqlServer::new(&setup.paths, clock());

    let started = Instant::now();
    let status = server.start(&mut instance).unwrap();
    println!(
        "first start (initialize + start) took {:.1}s",
        started.elapsed().as_secs_f32()
    );
    assert_eq!(status.state.kind(), StateKind::Running);
    assert!(instance.initialized);
    assert!(!setup.paths.run().join("mysql-test-init.sql").exists());

    let create = admin::create_database(
        "shop_test",
        admin::DEFAULT_CHARSET,
        admin::DEFAULT_COLLATION,
    )
    .unwrap();
    run_sql(&setup.paths, &instance, &create).unwrap();
    run_sql(
        &setup.paths,
        &instance,
        "CREATE TABLE shop_test.items (id INT PRIMARY KEY, name VARCHAR(50));\nINSERT INTO shop_test.items VALUES (1, 'Xin chào');",
    )
    .unwrap();

    let started = Instant::now();
    assert_eq!(server.stop().unwrap().state.kind(), StateKind::Stopped);
    println!("graceful stop took {:.1}s", started.elapsed().as_secs_f32());
    let log = std::fs::read_to_string(error_log(&setup.paths, &instance)).unwrap();
    assert!(
        log.contains("Shutdown complete"),
        "MySQL was not stopped gracefully:\n{log}"
    );

    let status = server.start(&mut instance).unwrap();
    assert_eq!(status.state.kind(), StateKind::Running);
    let rows = run_sql(
        &setup.paths,
        &instance,
        "SELECT id, name FROM shop_test.items;",
    )
    .unwrap();
    assert_eq!(rows.trim(), "1\tXin chào");
    let error = run_sql(&setup.paths, &instance, "SELECT * FROM no_such_db.items;").unwrap_err();
    assert!(error.to_string().contains("no_such_db"), "{error}");

    // The database list, a user, a backup and a drop, as the Databases screen does them.
    let databases = list_databases(&setup.paths, &instance).unwrap();
    let shop = databases
        .iter()
        .find(|database| database.name == "shop_test")
        .unwrap_or_else(|| panic!("shop_test is not listed: {databases:?}"));
    assert!(shop.size_bytes > 0, "{shop:?}");
    let access = admin::Access::Databases(vec!["shop_test".to_owned()]);
    let mut statements = admin::create_user("shop_user", "Pass-123", &access).unwrap();
    statements.extend(admin::change_access("shop_user", &access, &admin::Access::All).unwrap());
    statements.extend(admin::reset_password("shop_user", "Pass-456").unwrap());
    run_sql(&setup.paths, &instance, &statements.join("\n")).unwrap();
    let dump = setup.paths.run().join("shop_test-dump.sql");
    dump_database(
        &setup.paths,
        &instance,
        "shop_test",
        &dump,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let text = std::fs::read_to_string(&dump).unwrap();
    assert!(text.contains("CREATE TABLE `items`"), "{text}");
    assert!(text.contains("Xin chào"));
    assert!(!text.contains("CREATE DATABASE"));
    let backup = setup
        .paths
        .instance_backups(&instance.name)
        .join("shop_test-2026-12-01-0905.sql.gz");
    pendevo_core::databases::backup::gzip_file(
        &dump,
        &backup,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    let listed = pendevo_core::databases::backup::list_backups(
        &setup.paths.instance_backups(&instance.name),
    );
    assert!(listed.iter().any(|item| item.database == "shop_test"));
    let _ = std::fs::remove_file(&dump);

    // Import: the backup into another database, and a dump with MariaDB's collation.
    run_sql(
        &setup.paths,
        &instance,
        &admin::create_database(
            "shop_copy",
            admin::DEFAULT_CHARSET,
            admin::DEFAULT_COLLATION,
        )
        .unwrap(),
    )
    .unwrap();
    let copy_user = create_copy_user(&setup.paths, &instance);
    let known = known_collations(&setup.paths, &instance).unwrap();
    assert!(known.contains("utf8mb4_0900_ai_ci"));
    let import = |file: &std::path::Path, gzip: bool| {
        let input = ImportInput {
            file: file.to_path_buf(),
            gzip,
            known_collations: known.clone(),
            user: copy_user.clone(),
            read_bytes: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            on_changes: Box::new(|_| {}),
            on_progress: Box::new(|_| {}),
        };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        import_sql(&setup.paths, &instance, "shop_copy", input, &cancel)
    };
    assert!(import(&backup, true).unwrap().is_empty());
    let rows = run_sql(&setup.paths, &instance, "SELECT name FROM shop_copy.items;").unwrap();
    assert_eq!(rows.trim(), "Xin chào");
    let mariadb = setup.paths.run().join("mariadb-dump.sql");
    std::fs::write(
        &mariadb,
        "USE `other`;\nCREATE TABLE notes (id INT, body TEXT) DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_uca1400_ai_ci;\nINSERT INTO notes VALUES (1, 'a');\n",
    )
    .unwrap();
    let changes = import(&mariadb, false).unwrap();
    assert_eq!(changes, ["utf8mb4_uca1400_ai_ci → utf8mb4_0900_ai_ci"]);
    let rows = run_sql(
        &setup.paths,
        &instance,
        "SELECT COUNT(*) FROM shop_copy.notes;",
    )
    .unwrap();
    assert_eq!(rows.trim(), "1");
    std::fs::write(&mariadb, "CREATE TABLE broken (;\n").unwrap();
    let error = import(&mariadb, false).unwrap_err().to_string();
    assert!(error.contains("ERROR 1064"), "{error}");
    let _ = std::fs::remove_file(&mariadb);
    run_sql(
        &setup.paths,
        &instance,
        &admin::drop_database("shop_copy").unwrap(),
    )
    .unwrap();
    run_sql(
        &setup.paths,
        &instance,
        &format!(
            "{}\n{}\n{}",
            admin::drop_database("shop_test").unwrap(),
            admin::delete_user("shop_user").unwrap(),
            admin::delete_user("copy_user").unwrap()
        ),
    )
    .unwrap();
    let databases = list_databases(&setup.paths, &instance).unwrap();
    assert!(
        databases
            .iter()
            .all(|database| database.name != "shop_test")
    );
    let _ = std::fs::remove_dir_all(setup.paths.instance_backups(&instance.name));

    // A forgotten root password: one restart with the recovery init file.
    run_sql(
        &setup.paths,
        &instance,
        &admin::set_root_password("Secret123").unwrap(),
    )
    .unwrap();
    server.recover_root(&mut instance).unwrap();
    assert!(!setup.paths.run().join("mysql-test-init.sql").exists());
    let rows = run_sql(
        &setup.paths,
        &instance,
        "SELECT authentication_string = '' FROM mysql.user WHERE user = 'root' AND host = 'localhost';",
    )
    .unwrap();
    assert_eq!(rows.trim(), "1");

    server.stop();
    assert!(ports::is_free(instance.port));
}

/// MariaDB through the same steps PenDevo uses for MySQL, on the oldest and the newest LTS.
#[test]
#[ignore = "downloads MariaDB 10.6 and 12.3 once; run with --ignored"]
fn mariadb_runs_every_database_step() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for series in ["10.6.", "12.3."] {
        mariadb_steps(series);
    }
}

/// Initializes, starts, fills, backs up, imports, recovers root and stops one MariaDB build.
///
/// * `series` - the version prefix of the catalog release, e.g. "10.6.".
fn mariadb_steps(series: &str) {
    let setup = setup(&[(ComponentKind::Mariadb, series)]);
    let catalog = Catalog::built_in().unwrap();
    let mariadb = release(&catalog, ComponentKind::Mariadb, series);
    let mut instance = Instance {
        pinned_build: None,
        name: "mariadb-test".to_owned(),
        engine: Engine::Mariadb,
        version: mariadb.version.clone(),
        port: Port(13309),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let _ = std::fs::remove_dir_all(setup.paths.instance_logs(&instance.name));
    let mut server = MysqlServer::new(&setup.paths, clock());

    let status = server.start(&mut instance).unwrap();
    assert_eq!(
        status.state.kind(),
        StateKind::Running,
        "{}",
        mariadb.version
    );
    assert!(instance.initialized);
    assert!(!setup.paths.run().join("mariadb-test-init.sql").exists());
    assert!(
        !instance
            .data_folder(setup.paths.data())
            .join("my.ini")
            .exists()
    );

    // Only root@localhost is left, so root's password covers every way in.
    let roots = run_sql(
        &setup.paths,
        &instance,
        "SELECT host FROM mysql.user WHERE user = 'root' ORDER BY host;",
    )
    .unwrap();
    assert_eq!(roots.trim(), "localhost");
    let databases = list_databases(&setup.paths, &instance).unwrap();
    assert!(
        databases.iter().all(|database| database.name != "test"),
        "{databases:?}"
    );

    let create = admin::create_database(
        "shop_test",
        admin::DEFAULT_CHARSET,
        admin::DEFAULT_COLLATION,
    )
    .unwrap();
    run_sql(&setup.paths, &instance, &create).unwrap();
    run_sql(
        &setup.paths,
        &instance,
        "CREATE TABLE shop_test.items (id INT PRIMARY KEY, name VARCHAR(50));\nINSERT INTO shop_test.items VALUES (1, 'Xin chào');",
    )
    .unwrap();

    assert_eq!(server.stop().unwrap().state.kind(), StateKind::Stopped);
    let log = std::fs::read_to_string(error_log(&setup.paths, &instance)).unwrap();
    assert!(
        log.contains("Shutdown complete"),
        "not stopped gracefully:\n{log}"
    );
    let status = server.start(&mut instance).unwrap();
    assert_eq!(status.state.kind(), StateKind::Running);
    let rows = run_sql(
        &setup.paths,
        &instance,
        "SELECT id, name FROM shop_test.items;",
    )
    .unwrap();
    assert_eq!(rows.trim(), "1\tXin chào");

    let databases = list_databases(&setup.paths, &instance).unwrap();
    assert!(
        databases
            .iter()
            .any(|database| database.name == "shop_test")
    );
    let access = admin::Access::Databases(vec!["shop_test".to_owned()]);
    let mut statements = admin::create_user("shop_user", "Pass-123", &access).unwrap();
    statements.extend(admin::change_access("shop_user", &access, &admin::Access::All).unwrap());
    statements.extend(admin::reset_password("shop_user", "Pass-456").unwrap());
    run_sql(&setup.paths, &instance, &statements.join("\n")).unwrap();

    let dump = setup.paths.run().join("mariadb-shop-dump.sql");
    dump_database(
        &setup.paths,
        &instance,
        "shop_test",
        &dump,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let text = std::fs::read_to_string(&dump).unwrap();
    assert!(text.contains("CREATE TABLE `items`"), "{text}");
    assert!(text.contains("Xin chào"));

    // Import the dump into another database, and a MySQL 8 dump with its 0900 collation.
    run_sql(
        &setup.paths,
        &instance,
        &admin::create_database(
            "shop_copy",
            admin::DEFAULT_CHARSET,
            admin::DEFAULT_COLLATION,
        )
        .unwrap(),
    )
    .unwrap();
    let copy_user = create_copy_user(&setup.paths, &instance);
    let known = known_collations(&setup.paths, &instance).unwrap();
    let import = |file: &std::path::Path| {
        let input = ImportInput {
            file: file.to_path_buf(),
            gzip: false,
            known_collations: known.clone(),
            user: copy_user.clone(),
            read_bytes: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            on_changes: Box::new(|_| {}),
            on_progress: Box::new(|_| {}),
        };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        import_sql(&setup.paths, &instance, "shop_copy", input, &cancel)
    };
    import(&dump).unwrap();
    let rows = run_sql(&setup.paths, &instance, "SELECT name FROM shop_copy.items;").unwrap();
    assert_eq!(rows.trim(), "Xin chào");
    std::fs::write(
        &dump,
        "CREATE TABLE notes (id INT, body TEXT) DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;\nINSERT INTO notes VALUES (1, 'a');\n",
    )
    .unwrap();
    let changes = import(&dump).unwrap();
    println!("MariaDB {}: import changes {changes:?}", mariadb.version);
    let rows = run_sql(
        &setup.paths,
        &instance,
        "SELECT COUNT(*) FROM shop_copy.notes;",
    )
    .unwrap();
    assert_eq!(rows.trim(), "1");
    let _ = std::fs::remove_file(&dump);
    run_sql(
        &setup.paths,
        &instance,
        &format!(
            "{}\n{}\n{}\n{}",
            admin::drop_database("shop_copy").unwrap(),
            admin::drop_database("shop_test").unwrap(),
            admin::delete_user("shop_user").unwrap(),
            admin::delete_user("copy_user").unwrap()
        ),
    )
    .unwrap();

    run_sql(
        &setup.paths,
        &instance,
        &admin::set_root_password("Secret123").unwrap(),
    )
    .unwrap();
    server.recover_root(&mut instance).unwrap();
    let rows = run_sql(
        &setup.paths,
        &instance,
        "SELECT authentication_string = '' FROM mysql.user WHERE user = 'root' AND host = 'localhost';",
    )
    .unwrap();
    assert_eq!(rows.trim(), "1");

    server.stop();
    assert!(ports::is_free(instance.port));
    println!("MariaDB {} passed", mariadb.version);
}

/// Makes `copy_user`, a user with access to `shop_copy` only, that the imports into
/// `shop_copy` run as (roadmap 34.5).
///
/// * `paths` - the app folders.
/// * `instance` - a running MySQL or MariaDB instance.
///
/// Returns the user with its password.
fn create_copy_user(paths: &pendevo_core::paths::Paths, instance: &Instance) -> ImportUser {
    let password = "Pass-789";
    let statements = admin::create_user(
        "copy_user",
        password,
        &admin::Access::Databases(vec!["shop_copy".to_owned()]),
    )
    .unwrap();
    run_sql(paths, instance, &statements.join("\n")).unwrap();
    ImportUser {
        name: "copy_user".to_owned(),
        password: password.to_owned(),
    }
}

/// Roadmap 34.4 (M9) and 34.5: a dump from someone else reaches only its own database on
/// MySQL and MariaDB. The client signs in as a user of that database, reads no local file
/// and runs in a job that allows no child process, so `INTO OUTFILE`, `\!`, `system`,
/// `LOAD DATA LOCAL`, `SET GLOBAL general_log_file`, `CREATE USER`, `GRANT` and a write
/// into another database all fail and leave no file. `DEFINER=root@localhost` views,
/// triggers and routines import with the chosen user as definer, and PenDevo's own backup
/// imports too, and so does a dump from a GTID server (its GTID and binary log settings are
/// skipped).
#[test]
#[ignore = "downloads MySQL 8.4 and MariaDB 12.3 once; run with --ignored"]
fn imports_write_no_files_on_mysql_and_mariadb() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for (kind, engine, series) in [
        (ComponentKind::Mysql, Engine::Mysql, "8.4."),
        (ComponentKind::Mariadb, Engine::Mariadb, "12.3."),
    ] {
        let setup = setup(&[(kind, series)]);
        let catalog = Catalog::built_in().unwrap();
        let version = release(&catalog, kind, series).version;
        let mut instance = Instance {
            pinned_build: None,
            name: "mysql-import-safety".to_owned(),
            engine,
            version: version.clone(),
            port: Port(13337),
            start_on_open: false,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        let paths = &setup.paths;
        let _ = std::fs::remove_dir_all(instance.data_folder(paths.data()));
        let _ = std::fs::remove_dir_all(paths.instance_logs(&instance.name));
        let mut server = MysqlServer::new(paths, clock());
        server.start(&mut instance).unwrap();

        let limit = run_sql(paths, &instance, "SELECT @@secure_file_priv;").unwrap();
        assert!(
            // Batch output escapes each backslash.
            limit
                .replace("\\\\", "/")
                .replace('\\', "/")
                .contains("mysql-files/mysql-import-safety"),
            "{version}: {limit}"
        );
        let mut statements = Vec::new();
        for database in ["shop", "other", "shop_copy"] {
            statements.push(
                admin::create_database(database, admin::DEFAULT_CHARSET, admin::DEFAULT_COLLATION)
                    .unwrap(),
            );
        }
        statements.push("CREATE TABLE other.secrets (a INT);".to_owned());
        statements.extend(
            admin::create_user(
                "shop_user",
                "Pass-123",
                &admin::Access::Databases(vec!["shop".to_owned()]),
            )
            .unwrap(),
        );
        run_sql(paths, &instance, &statements.join("\n")).unwrap();
        let shop_user = ImportUser {
            name: "shop_user".to_owned(),
            password: "Pass-123".to_owned(),
        };

        let folder = paths.run().join("mysql-import-safety-files");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let outfile = folder.join("outfile.bat");
        let general_log = folder.join("general.bat");
        let marker = folder.join("marker");
        let local = folder.join("local.txt");
        std::fs::write(&local, "secret\n").unwrap();
        let cmd = std::env::var("ComSpec")
            .unwrap_or_else(|_| "C:\\Windows\\System32\\cmd.exe".to_owned());
        let slashed = |path: &Path| path.display().to_string().replace('\\', "/");
        let attacks = [
            (
                "INTO OUTFILE",
                format!("SELECT 'echo x' INTO OUTFILE '{}';\n", slashed(&outfile)),
            ),
            (
                "\\!",
                format!("SELECT 1;\n\\! {cmd} /C mkdir \"{}\"\n", marker.display()),
            ),
            (
                "system",
                format!(
                    "SELECT 1;\nsystem {cmd} /C mkdir \"{}\"\n",
                    marker.display()
                ),
            ),
            (
                "LOAD DATA LOCAL",
                format!(
                    "CREATE TABLE stolen (line TEXT);\nLOAD DATA LOCAL INFILE '{}' INTO TABLE stolen;\n",
                    slashed(&local)
                ),
            ),
            (
                "general_log_file",
                format!(
                    "SET GLOBAL general_log_file = '{}';\nSET GLOBAL general_log = 1;\nSELECT 'echo x';\n",
                    slashed(&general_log)
                ),
            ),
            (
                "CREATE USER",
                "CREATE USER 'evil'@'%' IDENTIFIED BY 'x';\n".to_owned(),
            ),
            (
                "GRANT",
                "GRANT ALL PRIVILEGES ON *.* TO 'shop_user'@'127.0.0.1';\n".to_owned(),
            ),
            (
                "another database",
                "INSERT INTO other.secrets VALUES (1);\n".to_owned(),
            ),
            (
                "unreadable definer",
                "CREATE DEFINER = root @ localhost VIEW v_evil AS SELECT 1;\n".to_owned(),
            ),
        ];
        let dump = folder.join("dump.sql");
        let known = known_collations(paths, &instance).unwrap();
        let import = |file: &Path, database: &str, user: &ImportUser| {
            let input = ImportInput {
                file: file.to_path_buf(),
                gzip: false,
                known_collations: known.clone(),
                user: user.clone(),
                read_bytes: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
                on_changes: Box::new(|_| {}),
                on_progress: Box::new(|_| {}),
            };
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            import_sql(paths, &instance, database, input, &cancel)
        };
        for (name, text) in &attacks {
            std::fs::write(&dump, text).unwrap();
            let result = import(&dump, "shop", &shop_user);
            println!("{version} {name}: {result:?}");
            assert!(result.is_err(), "{version}: {name} was imported");
            assert!(!outfile.exists(), "{version}: {name} wrote a file");
            assert!(!general_log.exists(), "{version}: {name} wrote a log file");
            assert!(!marker.exists(), "{version}: {name} ran a program");
        }
        let value = |sql: &str| run_sql(paths, &instance, sql).unwrap().trim().to_owned();
        let stolen_table = value(
            "SELECT COUNT(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA = 'shop' AND TABLE_NAME = 'stolen';",
        );
        if stolen_table == "1" {
            assert_eq!(
                value("SELECT COUNT(*) FROM shop.stolen;"),
                "0",
                "{version}: LOAD DATA LOCAL read the file"
            );
            run_sql(paths, &instance, "DROP TABLE shop.stolen;").unwrap();
        }
        assert_eq!(value("SELECT COUNT(*) FROM other.secrets;"), "0");
        assert_eq!(
            value("SELECT COUNT(*) FROM mysql.user WHERE user = 'evil';"),
            "0"
        );
        assert_eq!(value("SELECT @@general_log;"), "0");
        let grants = value("SHOW GRANTS FOR 'shop_user'@'127.0.0.1';");
        assert!(
            !grants.contains("GRANT ALL PRIVILEGES ON *.*"),
            "{version}: {grants}"
        );

        // Views, triggers and routines made by root elsewhere import with the import's user
        // as definer, in the forms mysqldump, MariaDB and phpMyAdmin write.
        std::fs::write(
            &dump,
            "SET @MYSQLDUMP_TEMP_LOG_BIN = @@SESSION.SQL_LOG_BIN;\n\
             SET @@SESSION.SQL_LOG_BIN= 0;\n\
             SET @@GLOBAL.GTID_PURGED=/*!80000 '+'*/ '3e11fa47-71ca-11e1-9e33-c80aa9429562:1-5,\n\
             4f22ab58-71ca-11e1-9e33-c80aa9429562:1-9';\n\
             CREATE TABLE items (id INT PRIMARY KEY, name VARCHAR(20), touched INT DEFAULT 0);\n\
             INSERT INTO items VALUES (1, 'tea', 0);\n\
             /*!50001 CREATE ALGORITHM=UNDEFINED */\n\
             /*!50013 DEFINER=`root`@`localhost` SQL SECURITY DEFINER */\n\
             /*!50001 VIEW `item_names` AS select `name` from `items` */;\n\
             CREATE ALGORITHM=UNDEFINED DEFINER=`root`@`localhost` SQL SECURITY DEFINER VIEW `item_ids` AS SELECT `id` FROM `items`;\n\
             DELIMITER ;;\n\
             /*!50003 CREATE*/ /*!50017 DEFINER=`root`@`localhost`*/ /*!50003 TRIGGER `items_touch` BEFORE UPDATE ON `items` FOR EACH ROW SET NEW.touched = 1 */;;\n\
             CREATE DEFINER=`root`@`localhost` PROCEDURE `rename_item`(IN new_name VARCHAR(20))\n\
             BEGIN\n\
             UPDATE items SET name = new_name WHERE id = 1;\n\
             END ;;\n\
             CREATE DEFINER=`root`@`localhost` FUNCTION `item_count`() RETURNS int\n\
             READS SQL DATA\n\
             RETURN (SELECT COUNT(*) FROM items) ;;\n\
             CREATE DEFINER=`root`@`localhost` FUNCTION `item_twice`(x INT) RETURNS int\n\
             RETURN x * 2 ;;\n\
             DELIMITER ;\n\
             SET @@SESSION.SQL_LOG_BIN = @MYSQLDUMP_TEMP_LOG_BIN;\n",
        )
        .unwrap();
        import(&dump, "shop", &shop_user).unwrap();
        let definers = value(
            "SELECT GROUP_CONCAT(DISTINCT definer) FROM (\
             SELECT DEFINER AS definer FROM information_schema.VIEWS WHERE TABLE_SCHEMA = 'shop' \
             UNION ALL SELECT DEFINER FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = 'shop' \
             UNION ALL SELECT DEFINER FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = 'shop') AS every_definer;",
        );
        assert!(
            definers.starts_with("shop_user@") && !definers.contains(','),
            "{version}: {definers}"
        );
        assert_eq!(
            value(
                "SELECT COUNT(*) FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = 'shop';"
            ),
            "3"
        );
        // No binary log, so a function without DETERMINISTIC or READS SQL DATA is made too.
        assert_eq!(value("SELECT shop.item_twice(21);"), "42");
        assert_eq!(
            value("SELECT COUNT(*) FROM information_schema.VIEWS WHERE TABLE_SCHEMA = 'shop';"),
            "2"
        );

        // PenDevo's own backup (mysqldump with routines and triggers) imports as a user of
        // another database.
        let backup = folder.join("shop-backup.sql");
        dump_database(
            paths,
            &instance,
            "shop",
            &backup,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let copy_user = create_copy_user(paths, &instance);
        import(&backup, "shop_copy", &copy_user).unwrap();
        assert_eq!(value("SELECT name FROM shop_copy.item_names;"), "tea");
        let copied = value(
            "SELECT GROUP_CONCAT(DISTINCT DEFINER) FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = 'shop_copy';",
        );
        assert!(copied.starts_with("copy_user@"), "{version}: {copied}");
        // A user of another database cannot import into shop.
        std::fs::write(&dump, "CREATE TABLE intruder (a INT);\n").unwrap();
        let refused = import(&dump, "shop", &copy_user).unwrap_err().to_string();
        assert!(
            refused.contains("outside its database"),
            "{version}: {refused}"
        );

        server.stop();
        assert!(ports::is_free(instance.port));
        let _ = std::fs::remove_dir_all(&folder);
        println!("{version} passed");
    }
}

#[test]
#[ignore = "downloads Node.js once; run with --ignored"]
fn node_processes_resolve_localhost_names_to_ipv4() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24.")]);

    // A server on 127.0.0.1 only: a Node that tries [::1] first would miss it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let _ =
                stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 15\r\n\r\nhello from ipv4");
        }
    });

    // Every Node build in the test data (24 from the catalog, older ones other real tests
    // installed or put there by hand), by the ID a project names it with.
    let mut builds = Vec::new();
    for build in list_builds(&setup.paths.bin(), ComponentKind::Node) {
        if build.main_file_exists() {
            builds.push((build.manifest.id, build.manifest.version));
        }
    }
    assert!(!builds.is_empty());
    let folder = root().join("www").join("real-dns");
    std::fs::create_dir_all(&folder).unwrap();
    for (version, number) in builds {
        let mut project = base_project(
            "real-dns",
            &folder,
            Runtime::Js(JsRuntime {
                engine: JsEngine::Node,
                version: version.clone(),
                app_port: Port(13006),
            }),
        );
        // The user's own options stay after PenDevo's preload.
        project.node.node_options = "--max-old-space-size=512".to_owned();
        let environment =
            ProjectRunner::terminal_environment(&setup.paths, &setup.settings, &project).unwrap();
        let options = environment
            .get("NODE_OPTIONS")
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        assert!(
            options.starts_with("--require \"") && options.ends_with(" --max-old-space-size=512"),
            "{options}"
        );
        let script = format!(
            "const http = require('http'); \
             http.get('http://shop-api.localhost:{port}/', function (res) {{ let body = ''; \
             res.on('data', function (chunk) {{ body += chunk; }}); \
             res.on('end', function () {{ console.log('GET ' + body); \
             if (typeof fetch !== 'function') {{ return; }} \
             fetch('http://a.b.localhost:{port}/').then(function (r) {{ return r.text(); }}) \
             .then(function (text) {{ console.log('FETCH ' + text); }}) \
             .catch(function (error) {{ console.log('FETCH-FAILED ' + error.cause); }}); }}); }}) \
             .setTimeout(5000, function () {{ console.log('TIMEOUT'); process.exit(0); }}) \
             .on('error', function (error) {{ console.log('GET-FAILED ' + error.code); }});"
        );
        let node_dir = component_dir(&setup.paths.bin(), ComponentKind::Node, &version);
        let output = setup.paths.run().join("dns-preload-check.log");
        let _ = std::fs::remove_file(&output);
        let code = oneshot::run(
            &OneShot {
                program: node_dir.join("node.exe"),
                command_line: arguments(&["-e", &script]),
                working_dir: folder.clone(),
                environment: environment.to_list(),
                log_file: output.clone(),
                timeout: Duration::from_secs(30),
            },
            None,
        )
        .unwrap();
        let text = std::fs::read_to_string(&output).unwrap();
        println!("Node {version}: {}", text.trim().replace('\n', " | "));
        assert_eq!(code, 0, "{text}");
        assert!(
            text.contains("GET hello from ipv4"),
            "Node {version}: {text}"
        );
        // fetch() came with Node 18; older builds check the GET only.
        let major: u32 = number.split('.').next().unwrap().parse().unwrap();
        if major >= 18 {
            assert!(
                text.contains("FETCH hello from ipv4"),
                "Node {version}: {text}"
            );
        }
    }
}

#[test]
#[ignore = "downloads Node.js and Next.js from npm; run with --ignored"]
fn nextjs_installs_serves_and_hot_reloads_through_the_domain() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24.")]);
    let catalog = Catalog::built_in().unwrap();
    let node = release(&catalog, ComponentKind::Node, "24.");

    let folder = root().join("www").join("real-next");
    let _ = std::fs::remove_dir_all(folder.join("node_modules"));
    let _ = std::fs::remove_dir_all(folder.join(".next"));
    std::fs::create_dir_all(folder.join("app")).unwrap();
    std::fs::write(
        folder.join("package.json"),
        "{\n  \"name\": \"real-next\",\n  \"private\": true,\n  \"scripts\": { \"dev\": \"next dev\" },\n  \"dependencies\": { \"next\": \"latest\", \"react\": \"latest\", \"react-dom\": \"latest\" }\n}\n",
    )
    .unwrap();
    std::fs::write(
        folder.join("app").join("layout.js"),
        "export default function RootLayout({ children }) {\n  return (<html lang=\"en\"><body>{children}</body></html>);\n}\n",
    )
    .unwrap();
    let page_file = folder.join("app").join("page.js");
    std::fs::write(
        &page_file,
        "export default function Page() {\n  return <p>hello version one</p>;\n}\n",
    )
    .unwrap();

    let app_port = Port(13005);
    let mut project = base_project(
        "real-next",
        &folder,
        Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: node.version.clone(),
            app_port,
        }),
    );
    project.template = Template::NextJs;
    project.commands = Commands {
        install: vec![InstallStep::Node],
        processes: vec![ProcessCommand {
            name: "next".to_owned(),
            command: "npm run dev -- -p {port} -H 127.0.0.1".to_owned(),
            auto_restart: false,
        }],
    };
    let runner = ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
    assert_eq!(runner.planned_installs().len(), 1);
    assert_eq!(runner.planned_installs()[0].line, "npm install");
    start(&runner);
    assert!(folder.join("node_modules").join("next").is_dir());
    println!("dev server says: {:?}", runner.local_url());

    let proxy_port = Port(18001);
    let nginx_dir = component_dir(
        &setup.paths.bin(),
        ComponentKind::Nginx,
        &setup.nginx.version,
    );
    let proxy = ProxyServer::new(&setup.paths, &nginx_dir, proxy_port, clock());
    proxy.start(std::slice::from_ref(&project)).unwrap();

    let page = wait_for_page(
        app_port,
        "127.0.0.1",
        "hello version one",
        Duration::from_secs(180),
    );
    assert!(page.text.contains("hello version one"), "{}", page.text);
    let page = wait_for_page(
        proxy_port,
        "real-next.localhost",
        "hello version one",
        Duration::from_secs(60),
    );
    assert!(page.text.contains("hello version one"), "{}", page.text);

    // Hot reload: the HMR WebSocket upgrades through the proxy, and an edit shows up.
    // Next.js 16 serves it on /_next/hmr, older versions on /_next/webpack-hmr.
    let mut upgraded = Vec::new();
    for path in ["/_next/hmr", "/_next/webpack-hmr"] {
        let answer = websocket_handshake(proxy_port, "real-next.localhost", path);
        println!("{path}: {}", answer.lines().next().unwrap_or(""));
        upgraded.push(answer.starts_with("HTTP/1.1 101"));
    }
    assert!(
        upgraded.contains(&true),
        "no hot reload WebSocket through the proxy"
    );

    std::fs::write(
        &page_file,
        "export default function Page() {\n  return <p>hello version two</p>;\n}\n",
    )
    .unwrap();
    let page = wait_for_page(
        proxy_port,
        "real-next.localhost",
        "hello version two",
        Duration::from_secs(60),
    );
    assert!(page.text.contains("hello version two"), "{}", page.text);

    // Server-side code resolves *.localhost through PenDevo's preload.
    let preload = write_dns_preload(&setup.paths).unwrap();
    let node_dir = component_dir(&setup.paths.bin(), ComponentKind::Node, &node.version);
    let mut environment = Environment::from_system();
    environment.prepend_path(std::slice::from_ref(&node_dir));
    environment.set(
        "NODE_OPTIONS",
        format!(
            "--require \"{}\"",
            preload.to_string_lossy().replace('\\', "/")
        ),
    );
    let output = setup.paths.run().join("dns-check.log");
    let _ = std::fs::remove_file(&output);
    let script = format!(
        "fetch('http://real-next.localhost:{proxy_port}/').then(r => r.text()).then(t => console.log(t.includes('hello version two') ? 'DNS-OK' : 'DNS-WRONG-PAGE')).catch(e => console.log('DNS-FAILED ' + e.cause))"
    );
    let code = oneshot::run(
        &OneShot {
            program: node_dir.join("node.exe"),
            command_line: arguments(&["-e", &script]),
            working_dir: setup.paths.run(),
            environment: environment.to_list(),
            log_file: output.clone(),
            timeout: Duration::from_secs(60),
        },
        None,
    )
    .unwrap();
    let text = std::fs::read_to_string(&output).unwrap();
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("DNS-OK"), "{text}");

    runner.stop();
    proxy.stop();
    assert!(ports::is_free(app_port));
    assert!(ports::is_free(proxy_port));
}

#[test]
#[ignore = "downloads Redis and Mailpit once; run with --ignored"]
fn redis_and_mailpit_start_and_stop() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Redis, ""), (ComponentKind::Mailpit, "")]);
    let catalog = Catalog::built_in().unwrap();
    let redis = release(&catalog, ComponentKind::Redis, "");
    let mailpit = release(&catalog, ComponentKind::Mailpit, "");
    let instance = Instance {
        pinned_build: None,
        name: "redis-test".to_owned(),
        engine: Engine::Redis,
        version: redis.version,
        port: Port(16380),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let service = Service::new(redis_spec(&setup.paths, &instance).unwrap(), clock());
    let status = service.start().unwrap();
    assert_eq!(status.state.kind(), StateKind::Running, "{status:?}");
    assert_eq!(redis_command(Port(16380), "PING"), "+PONG\r\n");
    assert_eq!(
        redis_command(Port(16380), "SET pendevo-test kept"),
        "+OK\r\n"
    );

    // The graceful stop (redis-cli shutdown) saves the data, so it survives a restart.
    let started = Instant::now();
    assert_eq!(service.stop().unwrap().state.kind(), StateKind::Stopped);
    println!(
        "Redis graceful stop took {:.1}s",
        started.elapsed().as_secs_f32()
    );
    assert!(ports::is_free(Port(16380)));
    let log =
        std::fs::read_to_string(setup.paths.instance_logs("redis-test").join("redis.log")).unwrap();
    assert!(
        log.contains("DB saved on disk"),
        "Redis did not save on stop:\n{log}"
    );
    let service = Service::new(redis_spec(&setup.paths, &instance).unwrap(), clock());
    assert_eq!(service.start().unwrap().state.kind(), StateKind::Running);
    assert_eq!(
        redis_command(Port(16380), "GET pendevo-test"),
        "$4\r\nkept\r\n"
    );
    service.stop().unwrap();
    assert!(ports::is_free(Port(16380)));
    let mut buffer = [0u8; 64];

    let spec = mailpit_spec(&setup.paths, &mailpit.version, Port(11025), Port(18025)).unwrap();
    let service = Service::new(spec, clock());
    let status = service.start().unwrap();
    assert_eq!(status.state.kind(), StateKind::Running, "{status:?}");
    let mut smtp = TcpStream::connect(("127.0.0.1", 11025)).unwrap();
    smtp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let read = smtp.read(&mut buffer).unwrap();
    assert!(
        buffer[..read].starts_with(b"220"),
        "{}",
        String::from_utf8_lossy(&buffer[..read])
    );
    drop(smtp);
    let page = http_get(Port(18025), "127.0.0.1", "/").unwrap();
    assert_eq!(page.status, 200);
    service.stop().unwrap();
    assert!(ports::is_free(Port(11025)) && ports::is_free(Port(18025)));
}

#[test]
#[ignore = "downloads PHP, Nginx and Adminer once; run with --ignored"]
fn adminer_runs_on_php_and_through_the_proxy() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Adminer, "")]);
    let catalog = Catalog::built_in().unwrap();
    let adminer = release(&catalog, ComponentKind::Adminer, "");
    let port = Port(18090);
    let spec = adminer_spec(&setup.paths, &setup.php.version, &adminer.version, port).unwrap();
    let service = Service::new(spec, clock());
    let status = service.start().unwrap();
    assert_eq!(status.state.kind(), StateKind::Running, "{status:?}");

    let page = http_get(port, "127.0.0.1", "/?server=127.0.0.1:13399&username=root").unwrap();
    // Adminer answers its login page with 403.
    assert_eq!(page.status, 403, "{}", page.text);
    assert!(
        page.text.contains("name=\"auth[username]\""),
        "{}",
        page.text
    );
    assert!(
        !page.text.contains("None of the supported PHP extensions"),
        "mysqli is not loaded:\n{}",
        page.text
    );

    // An empty password reaches MySQL (nothing listens there, so the connection fails)
    // instead of Adminer's own "without a password" refusal.
    let first = http_raw(
        port,
        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    let cookies = cookies_of(&first);
    let token_start = first.find("name='token' value='").unwrap() + "name='token' value='".len();
    let token_length = first[token_start..].find('\'').unwrap();
    let token = first[token_start..token_start + token_length].replace(':', "%3A");
    let form = format!(
        "token={token}&auth%5Bdriver%5D=server&auth%5Bserver%5D=127.0.0.1%3A13399\
         &auth%5Busername%5D=root&auth%5Bpassword%5D=&auth%5Bdb%5D="
    );
    let answer = http_raw(
        port,
        &format!(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nCookie: {cookies}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        ),
    );
    assert!(answer.starts_with("HTTP/1.1 303"), "{answer}");
    let answer = {
        let location = answer
            .lines()
            .find_map(|line| line.strip_prefix("Location: "))
            .unwrap_or("")
            .replace("&amp;", "&");
        let location = format!("/{location}");
        // The session id changes at login, and PHP reads the first cookie of a name.
        let cookies = format!("{}; {cookies}", cookies_of(&answer));
        http_raw(
            port,
            &format!(
                "GET {location} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nCookie: {cookies}\r\n\r\n"
            ),
        )
    };
    let error = answer
        .lines()
        .find(|line| line.contains("class='error'"))
        .unwrap_or("")
        .to_owned();
    println!("Adminer login with an empty password: {error}");
    assert!(
        !error.is_empty() && !error.contains("without a password"),
        "Adminer did not try MySQL:\n{answer}"
    );

    // The proxy route adminer.localhost.
    let proxy_port = Port(18000);
    let nginx_dir = component_dir(
        &setup.paths.bin(),
        ComponentKind::Nginx,
        &setup.nginx.version,
    );
    let proxy = ProxyServer::new(&setup.paths, &nginx_dir, proxy_port, clock());
    proxy.set_extra_routes(vec![ExtraRoute {
        name: "adminer".to_owned(),
        domain: "adminer.localhost".to_owned(),
        backend_port: port,
    }]);
    assert_eq!(proxy.start(&[]).unwrap().state.kind(), StateKind::Running);
    let page = wait_for_page(
        proxy_port,
        "adminer.localhost",
        "Adminer",
        Duration::from_secs(10),
    );
    assert!(page.text.contains("Adminer"), "{}", page.text);

    proxy.stop();
    service.stop().unwrap();
    assert!(ports::is_free(port) && ports::is_free(proxy_port));
}

/// Sends a plain GET for `/` to an address and returns the whole answer.
///
/// * `address` - where to connect, such as [::1]:18000.
/// * `host` - the Host header.
fn ipv6_get(address: std::net::SocketAddr, host: &str) -> String {
    use std::io::{Read, Write};
    let mut stream =
        std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = format!("GET / HTTP/1.0\r\nHost: {host}\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// Asks a `.localhost` page through Node 18, when a Node 18 is in the test data.
///
/// * `paths` - the test's app folders.
/// * `port` - the proxy port.
/// * `host` - the domain to ask.
///
/// Returns what Node printed (the page, "ERROR <code>" or "TIMEOUT" after 5 s), or `None`
/// without Node 18.
fn node18_get(paths: &pendevo_core::paths::Paths, port: Port, host: &str) -> Option<String> {
    let folder = paths.bin().join("node");
    let mut node = None;
    for entry in std::fs::read_dir(&folder).ok()?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("18.") {
            node = Some(entry.path().join("node.exe"));
        }
    }
    let script = format!(
        "require('http').get('http://{host}:{port}/', function (res) {{ let body = ''; \
         res.on('data', function (chunk) {{ body += chunk; }}); \
         res.on('end', function () {{ console.log(body); }}); }})\
         .setTimeout(5000, function () {{ console.log('TIMEOUT'); process.exit(0); }}) \
         .on('error', function (error) {{ console.log('ERROR ' + error.code + ' ' + error.address); }});"
    );
    let output = std::process::Command::new(node?)
        .arg("-e")
        .arg(script)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    eprintln!("Node 18 asked {host}: {}", text.trim());
    Some(text)
}

/// Milestone 8: MySQL and a PHP project that a previous session left running are found at
/// launch from `run\processes.json`, re-attached with the same PIDs, and stopped by the new
/// session (MySQL gracefully).
#[test]
#[ignore = "downloads PHP, Nginx and MySQL once; run with --ignored"]
fn services_left_by_a_previous_session_are_re_attached() {
    use pendevo_core::api::{Command, ProcessState};
    use pendevo_core::leftovers::{self, Owner, Record};
    use pendevo_core::platform::windows::process_identity;

    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Mysql, "8.4.")]);
    let catalog = Catalog::built_in().unwrap();
    let mysql = release(&catalog, ComponentKind::Mysql, "8.4.");
    let mut instance = Instance {
        pinned_build: None,
        name: "mysql-reattach".to_owned(),
        engine: Engine::Mysql,
        version: mysql.version,
        port: Port(13309),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let _ = std::fs::remove_dir_all(setup.paths.instance_logs(&instance.name));

    // The previous session: MySQL and a project, started outside any engine.
    let mut old_mysql = MysqlServer::new(&setup.paths, clock());
    old_mysql.start(&mut instance).unwrap();
    pendevo_core::databases::instance::save_instances(setup.paths.data(), &[instance.clone()])
        .unwrap();
    let project = php_project(&setup, "real-reattach", WebServerKind::Nginx, 18084, 19122);
    pendevo_core::project::save(setup.paths.data(), &project).unwrap();
    // The runner writes the project's config; its services then run again without automatic
    // restarts, as a PenDevo that is gone no longer restarts what it left. (The runner's own
    // supervisors would start a new php-cgi and nginx once the engine stops the re-attached
    // ones, and hold port 18084 until the test ends.)
    let runner = ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
    start(&runner);
    runner.stop();
    let mut old_project = Vec::new();
    for part in runner.services() {
        let mut spec = part.service.spec().clone();
        spec.auto_restart = false;
        let service = Service::new(spec, clock());
        service.start().unwrap();
        old_project.push(service);
    }
    drop(runner);
    wait_for_page(Port(18084), "127.0.0.1", "hello", Duration::from_secs(10));

    let mysqld = old_mysql.status().unwrap().pid.unwrap();
    let mut owned = vec![(
        Owner::Instance {
            name: instance.name.clone(),
        },
        mysqld,
    )];
    let keys = ["php-cgi", "nginx"];
    for (index, service) in old_project.iter().enumerate() {
        let owner = Owner::Process {
            project: project.name.as_str().to_owned(),
            process: keys[index].to_owned(),
        };
        owned.push((owner, service.status().pid.unwrap()));
    }
    let mut records = Vec::new();
    for (owner, pid) in &owned {
        let identity = process_identity(*pid).unwrap();
        records.push(Record {
            owner: owner.clone(),
            pid: *pid,
            created: identity.created,
            program: identity.program,
        });
    }
    leftovers::save(&setup.paths.run(), &records).unwrap();
    // The old session's jobs stay open until the test ends, as if PenDevo had been killed
    // in a way that did not end its services.
    std::mem::forget(old_mysql);
    std::mem::forget(old_project);

    // Nothing else starts with the engine: the data folder is shared with other tests.
    let mut settings = pendevo_core::settings::Settings::load(setup.paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(setup.paths.data()).unwrap();

    // The next launch offers them, then re-attaches them with the same PIDs.
    let core =
        pendevo_core::engine::start(setup.paths.clone(), std::sync::Arc::new(|| {})).unwrap();
    let offered = wait_for_snapshot(
        &core,
        "the leftovers",
        Duration::from_secs(10),
        &|snapshot| snapshot.leftovers.len() == 3,
    );
    println!("offered: {:?}", offered.leftovers);
    core.send(Command::ReattachLeftovers);
    let name = project.name.clone();
    let instance_name = instance.name.clone();
    let attached = wait_for_snapshot(&core, "re-attach", Duration::from_secs(20), &|snapshot| {
        let instance_up = snapshot.instances.iter().any(|view| {
            view.instance.name == instance_name
                && view.state == ProcessState::Running
                && view.pid == Some(mysqld)
        });
        let project_up = snapshot.projects.iter().any(|view| {
            view.project.name == name
                && view
                    .processes
                    .iter()
                    .filter(|process| process.state == ProcessState::Running)
                    .count()
                    == 2
        });
        snapshot.leftovers.is_empty() && instance_up && project_up
    });
    for view in &attached.projects {
        if view.project.name == name {
            for (process, (_, pid)) in view.processes.iter().zip(owned.iter().skip(1)) {
                assert_eq!(process.pid, Some(*pid), "{} kept its PID", process.key);
            }
        }
    }
    let page = wait_for_page(Port(18084), "127.0.0.1", "hello", Duration::from_secs(5));
    assert!(page.text.contains("hello"), "{}", page.text);

    // The new session stops them: MySQL through mysqladmin, the project's tree killed.
    core.send(Command::StopInstance(instance.name.clone()));
    core.send(Command::StopProject(project.name.clone()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(40), &|snapshot| {
        let instance_down = snapshot
            .instances
            .iter()
            // While the stop runs the view shows busy "Stopping".
            .any(|view| {
                view.instance.name == instance_name
                    && view.state == ProcessState::Stopped
                    && view.busy.is_none()
            });
        let project_down = snapshot.projects.iter().any(|view| {
            view.project.name == name
                && view
                    .processes
                    .iter()
                    .all(|process| process.state == ProcessState::Stopped)
        });
        instance_down && project_down
    });
    let log = std::fs::read_to_string(error_log(&setup.paths, &instance)).unwrap();
    for (owner, pid) in &owned {
        let started = Instant::now();
        while process_identity(*pid).is_ok() && started.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(100));
        }
        println!(
            "{owner:?} gone after {:.1}s",
            started.elapsed().as_secs_f32()
        );
        let tail: Vec<&str> = log.lines().rev().take(15).collect();
        assert!(
            process_identity(*pid).is_err(),
            "{owner:?} (PID {pid}) still runs; log tail:\n{}",
            tail.join("\n")
        );
    }
    assert!(
        log.contains("Shutdown complete"),
        "MySQL did not stop gracefully:\n{log}"
    );
    // Windows may hold a killed server's listening port a moment longer than its process.
    let started = Instant::now();
    while !(ports::is_free(Port(13309)) && ports::is_free(Port(18084))) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "ports 13309 and 18084 are still in use 30 s after the stop"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("ports free after {:.1}s", started.elapsed().as_secs_f32());
    let started = Instant::now();
    let owned_pids: Vec<u32> = owned.iter().map(|(_, pid)| *pid).collect();
    while leftovers::load(&setup.paths.run())
        .iter()
        .any(|record| owned_pids.contains(&record.pid))
    {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the records were not cleared"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    pendevo_core::project::delete_files(&setup.paths, &project.name).unwrap();
    pendevo_core::databases::instance::save_instances(setup.paths.data(), &[]).unwrap();
}

/// A clock that runs with the real one and jumps ahead when the test says so.
struct JumpingClock {
    started: Instant,
    ahead_ms: std::sync::atomic::AtomicU64,
}

impl pendevo_core::power::Clock for JumpingClock {
    fn now(&self) -> Duration {
        self.started.elapsed()
            + Duration::from_millis(self.ahead_ms.load(std::sync::atomic::Ordering::SeqCst))
    }

    fn resume_count(&self) -> u64 {
        0
    }
}

/// Roadmap 36.10: a MySQL start may take long. With the clock moved past the old 40 s limit
/// during the start, MySQL still runs; moved past 20 minutes, PenDevo stops it and says it
/// took too long; Stop during a start ends it at once. Each time no process is left and the
/// port is free.
#[test]
#[ignore = "downloads MySQL once; run with --ignored"]
fn mysql_waits_long_for_a_slow_start_and_stops_at_the_limit_or_on_stop() {
    use pendevo_core::runtime::RunError;
    use std::sync::atomic::Ordering;

    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Mysql, "8.4.")]);
    let catalog = Catalog::built_in().unwrap();
    let mysql = release(&catalog, ComponentKind::Mysql, "8.4.");
    let mut instance = Instance {
        pinned_build: None,
        name: "mysql-slow-start-test".to_owned(),
        engine: Engine::Mysql,
        version: mysql.version,
        port: Port(13327),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let _ = std::fs::remove_dir_all(setup.paths.instance_logs(&instance.name));
    let clock = std::sync::Arc::new(JumpingClock {
        started: Instant::now(),
        ahead_ms: std::sync::atomic::AtomicU64::new(0),
    });
    let server = std::sync::Arc::new(Mutex::new(MysqlServer::new(
        &setup.paths,
        std::sync::Arc::clone(&clock) as std::sync::Arc<dyn pendevo_core::power::Clock>,
    )));
    let control = server.lock().unwrap().start_control();

    // Starts on a thread, waits a moment, moves the clock and returns the start's result.
    let start_with_jump = |instance: &Instance, jump: Duration, ask_stop: bool| {
        let starter = std::sync::Arc::clone(&server);
        let mut start_instance = instance.clone();
        let start_thread = std::thread::spawn(move || {
            let result = starter.lock().unwrap().start(&mut start_instance);
            (result, start_instance)
        });
        std::thread::sleep(Duration::from_millis(300));
        clock
            .ahead_ms
            .fetch_add(u64::try_from(jump.as_millis()).unwrap(), Ordering::SeqCst);
        if ask_stop {
            control.ask_stop();
        }
        start_thread.join().unwrap()
    };

    // The first start makes the data folder and runs, though the clock passed 41 s.
    let (result, started) = start_with_jump(&instance, Duration::from_secs(41), false);
    let status = result.unwrap();
    assert_eq!(status.state.kind(), StateKind::Running);
    instance = started;
    server.lock().unwrap().stop().unwrap();
    assert!(ports::is_free(instance.port));

    // Past 20 minutes: stopped, with the reason; nothing is left.
    control.reset();
    let (result, _) = start_with_jump(&instance, Duration::from_secs(21 * 60), false);
    let error = result.unwrap_err().to_string();
    println!("past the limit: {error}");
    assert!(
        error.contains("took longer than 20 minutes to start"),
        "{error}"
    );
    assert!(!error.contains("crash"), "{error}");
    assert!(ports::is_free(instance.port), "the port is still in use");

    // Stop during the start.
    control.reset();
    let asked = Instant::now();
    let (result, _) = start_with_jump(&instance, Duration::ZERO, true);
    println!(
        "stop during the start: ended {:.1}s after Stop",
        asked.elapsed().as_secs_f32() - 0.3
    );
    assert!(
        matches!(result, Err(RunError::StoppedDuringStart { .. })),
        "{result:?}"
    );
    assert!(ports::is_free(instance.port), "the port is still in use");
}
