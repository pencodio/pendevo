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
//! `cargo test -p pendevo-core --test real_services -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::{component_dir, install, install_from_file, is_installed};
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::databases::admin;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::paths::Paths;
use pendevo_core::ports::{self, Port};
use pendevo_core::power::{Clock, SleepAwareClock};
use pendevo_core::process::state::StateKind;
use pendevo_core::process::supervisor::Service;
use pendevo_core::project::{
    Behaviour, Commands, InstallStep, JsEngine, JsRuntime, NodeOptions, PhpOverrides, PhpRuntime,
    ProcessCommand, Project, ProjectId, Runtime, Template, WebServer,
};
use pendevo_core::runtime::env::Environment;
use pendevo_core::runtime::mysql::{MysqlServer, error_log, run_sql};
use pendevo_core::runtime::oneshot::{self, OneShot};
use pendevo_core::runtime::project::{ProjectRunner, StartStep, arguments};
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::runtime::shared::{mailpit_spec, redis_spec};
use pendevo_core::runtime::write_dns_preload;
use pendevo_core::settings::{DatabaseSettings, Settings, WebServerKind};

/// The tests share one data folder and the proxy folder in it, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-config")
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(SleepAwareClock::new())
}

/// Installs a release unless it is there already.
fn ensure_installed(paths: &Paths, release: &Release) {
    let bin = paths.bin();
    if is_installed(&bin, release.kind, &release.version) {
        return;
    }
    let cancel = AtomicBool::new(false);
    let cached = root().join("downloads-cache").join(format!(
        "{}-{}.zip",
        release.kind.folder_name(),
        release.version
    ));
    let result = if cached.is_file() {
        install_from_file(&cached, release, &bin, &mut |_| {}, &cancel)
    } else {
        install(&Downloader::new(), release, &bin, &mut |_| {}, &cancel)
    };
    result.unwrap_or_else(|error| panic!("{} {}: {error}", release.kind, release.version));
}

/// Picks a release: the first whose version starts with `prefix`, or the first listed.
fn release(catalog: &Catalog, kind: ComponentKind, prefix: &str) -> Release {
    let releases = catalog.releases(kind);
    let found = releases
        .iter()
        .find(|release| release.version.starts_with(prefix));
    (*found.unwrap_or(&releases[0])).clone()
}

struct Setup {
    paths: Paths,
    settings: Settings,
    php: Release,
    apache: Release,
    nginx: Release,
}

fn setup(extra: &[(ComponentKind, &str)]) -> Setup {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let php = release(&catalog, ComponentKind::Php, "8.4.");
    let apache = release(&catalog, ComponentKind::Apache, "");
    let nginx = catalog
        .releases(ComponentKind::Nginx)
        .into_iter()
        .find(|release| release.build.contains("stable"))
        .unwrap()
        .clone();
    let ca_bundle = release(&catalog, ComponentKind::CaBundle, "");
    for item in [&php, &apache, &nginx, &ca_bundle] {
        ensure_installed(&paths, item);
    }
    for (kind, prefix) in extra {
        ensure_installed(&paths, &release(&catalog, *kind, prefix));
    }
    Setup {
        paths,
        settings: Settings::default(),
        php,
        apache,
        nginx,
    }
}

/// An HTTP response read with a plain socket, so any Host header can be sent.
struct Response {
    status: u16,
    text: String,
}

fn http_get(port: Port, host: &str, path: &str) -> Option<Response> {
    let mut stream = TcpStream::connect(("127.0.0.1", port.0)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .ok()?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: text/html\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let status = text.split(' ').nth(1)?.parse().ok()?;
    Some(Response { status, text })
}

/// Requests a page until its body contains `expected` or the time is up.
fn wait_for_page(port: Port, host: &str, expected: &str, timeout: Duration) -> Response {
    let started = Instant::now();
    loop {
        let response = http_get(port, host, "/");
        if let Some(response) = response {
            if response.text.contains(expected) || started.elapsed() > timeout {
                return response;
            }
        } else if started.elapsed() > timeout {
            panic!("no answer from 127.0.0.1:{port} for {host}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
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
    let mut environment = BTreeMap::new();
    environment.insert("PENDEVO_TEST".to_owned(), name.to_owned());
    Project {
        schema: 1,
        name: ProjectId::new(name).unwrap(),
        folder: folder.to_path_buf(),
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime,
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment,
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    }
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
    let version = match kind {
        WebServerKind::Apache => setup.apache.version.clone(),
        WebServerKind::Nginx => setup.nginx.version.clone(),
    };
    let mut project = base_project(
        name,
        &folder,
        Runtime::Php(PhpRuntime {
            php: setup.php.version.clone(),
            web_server: WebServer { kind, version },
            backend_port: Port(backend),
            fastcgi_port: Port(fastcgi),
            workers: 4,
        }),
    );
    project.web_root = "public".to_owned();
    project.template = Template::Laravel;
    project
}

fn start(runner: &ProjectRunner) {
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let result = runner.start(
        &mut |step| match step {
            StartStep::Installing { step, total, label } => {
                println!(
                    "[{:>5.1}s] step {step} of {total}: {label}",
                    started.elapsed().as_secs_f32()
                );
            }
            StartStep::Starting { name } => {
                println!(
                    "[{:>5.1}s] starting {name}",
                    started.elapsed().as_secs_f32()
                );
            }
        },
        &cancel,
    );
    if let Err(error) = result {
        panic!("start failed: {error}");
    }
    println!("[{:>5.1}s] running", started.elapsed().as_secs_f32());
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

    // A route change goes through the queue: test, then reload.
    let mut with_alias = apache_project.clone();
    with_alias
        .aliases
        .push("www.real-apache.localhost".to_owned());
    let first = proxy.update(vec![apache_project.clone(), nginx_project.clone()]);
    let second = proxy.update(vec![with_alias, nginx_project.clone()]);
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
        name: "mysql-test".to_owned(),
        engine: Engine::Mysql,
        version: mysql.version.clone(),
        port: Port(13307),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
    };
    // Start from nothing, so the first start initializes the data folder.
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let _ = std::fs::remove_dir_all(setup.paths.logs().join(&instance.name));
    let options = DatabaseSettings::default();
    let mut server = MysqlServer::new(&setup.paths, clock());

    let started = Instant::now();
    let status = server.start(&mut instance, &options).unwrap();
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

    let status = server.start(&mut instance, &options).unwrap();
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

    // A forgotten root password: one restart with the recovery init file.
    run_sql(
        &setup.paths,
        &instance,
        &admin::set_root_password("Secret123").unwrap(),
    )
    .unwrap();
    server.recover_root(&mut instance, &options).unwrap();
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
        name: "redis-test".to_owned(),
        engine: Engine::Redis,
        version: redis.version.clone(),
        port: Port(16380),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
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
        std::fs::read_to_string(setup.paths.logs().join("redis-test").join("redis.log")).unwrap();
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
