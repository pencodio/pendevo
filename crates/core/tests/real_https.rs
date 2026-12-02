//! Roadmap 12.6: local HTTPS with real servers. The Web proxy serves PHP projects on Apache and
//! Nginx over HTTPS with certificates from a PenDevo CA; Node and PHP curl reach them over
//! HTTPS and trust the CA the way PenDevo sets it up (`NODE_EXTRA_CA_CERTS`, the PHP CA file).
//! The CA is not added to Windows here (that is `real_cert_store.rs`), so no dialog shows.
//!
//! Run with `cargo test -p pendevo-core --test real_https -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::vec_init_then_push
)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use common::{Setup, clock, http_get, release, root, run_program, setup, start, wait_for_page};
use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::certs::{
    self, Authority, DEFAULT_CERT, authority_cert_path, ensure_project_cert, remove_authority,
};
use pendevo_core::paths::Paths;
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::project::{
    Behaviour, Commands, JsEngine, NodeOptions, PhpOverrides, PhpRuntime, Project, ProjectId,
    Runtime, Template, WebServer,
};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::settings::PortRanges;
use pendevo_core::settings::WebServerKind;
use pendevo_core::templates::{
    CreateStep, Creator, NewProject, RuntimeChoice, ViteFlavour, build_project,
};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const HTTP_PORT: Port = Port(18000);
const HTTPS_PORT: Port = Port(18443);

/// Removes the test CA and every certificate when the test ends, passed or not, so the other
/// real tests that share the data folder run without HTTPS.
struct CaCleanup(Paths);

impl Drop for CaCleanup {
    fn drop(&mut self) {
        let _ = remove_authority(&self.0);
        let _ = std::fs::remove_dir_all(self.0.proxy_certs());
        let _ = std::fs::remove_file(certs::trust_bundle_path(&self.0));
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
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("index.php"),
        "<?php echo 'scheme=' . ((($_SERVER['HTTPS'] ?? '') === 'on') ? 'https' : 'http') . ' host=' . $_SERVER['HTTP_HOST'] . ' project=' . getenv('PENDEVO_TEST');\n",
    )
    .unwrap();
    // PHP curl calls the other project over HTTPS through the proxy.
    std::fs::write(
        folder.join("call.php"),
        "<?php $c = curl_init($_GET['url']); curl_setopt($c, CURLOPT_RETURNTRANSFER, true); $body = curl_exec($c); echo $body === false ? 'curl error: ' . curl_error($c) : 'curl ok: ' . $body;\n",
    )
    .unwrap();
    let version = match kind {
        WebServerKind::Apache => setup.apache.version.clone(),
        WebServerKind::Nginx => setup.nginx.version.clone(),
    };
    let mut environment = BTreeMap::new();
    environment.insert("PENDEVO_TEST".to_owned(), name.to_owned());
    Project {
        schema: 1,
        name: ProjectId::new(name).unwrap(),
        folder,
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: Runtime::Php(PhpRuntime {
            php: setup.php.version.clone(),
            web_server: WebServer { kind, version },
            backend_port: Port(backend),
            fastcgi_port: Port(fastcgi),
            workers: 2,
            node: None,
        }),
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

/// The Node script that fetches a page over HTTPS from 127.0.0.1 with a given name (SNI and
/// Host), and prints whether the certificate was trusted, the status and the body.
const NODE_CLIENT: &str = r#"
const https = require('https');
const [name, port, path] = process.argv.slice(2);
const request = https.get({ host: '127.0.0.1', port: Number(port), path, servername: name, headers: { Host: name + ':' + port } }, (response) => {
  const authorized = response.socket.authorized;
  let body = '';
  response.on('data', (chunk) => { body += chunk; });
  response.on('end', () => { console.log('authorized=' + authorized + ' status=' + response.statusCode + ' body=' + body); });
});
request.on('error', (error) => { console.log('error=' + error.code + ' ' + error.message); });
"#;

fn node_fetch(node: &Path, script: &Path, name: &str, path: &str, trust: Option<&Path>) -> String {
    let ca;
    let mut extra: Vec<(&str, &str)> = Vec::new();
    if let Some(file) = trust {
        ca = file.display().to_string();
        extra.push(("NODE_EXTRA_CA_CERTS", ca.as_str()));
    }
    let port = HTTPS_PORT.0.to_string();
    let (_, output) = run_program(
        node,
        &[script.to_str().unwrap(), name, &port, path],
        script.parent().unwrap(),
        &extra,
        Duration::from_secs(60),
    );
    output.trim().to_owned()
}

#[test]
#[ignore = "downloads PHP, Apache, Nginx, Node.js and the CA bundle once; run with --ignored"]
fn projects_answer_over_https_and_trust_the_ca() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24.")]);
    let paths = setup.paths.clone();
    let _cleanup = CaCleanup(paths.clone());
    let now = time::OffsetDateTime::now_utc();
    let authority = Authority::create(now).unwrap();
    authority.save(&paths).unwrap();

    let apache = php_project(&setup, "tls-apache", WebServerKind::Apache, 18180, 19180);
    let nginx = php_project(&setup, "tls-nginx", WebServerKind::Nginx, 18181, 19190);
    let projects = vec![apache.clone(), nginx.clone()];
    for project in &projects {
        let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&project.domain));
        assert!(
            ensure_project_cert(&paths, &authority, project.name.as_str(), &names, now).unwrap()
        );
    }
    ensure_project_cert(
        &paths,
        &authority,
        DEFAULT_CERT,
        &["localhost".to_owned()],
        now,
    )
    .unwrap();

    let apache_runner = ProjectRunner::prepare(&paths, &setup.settings, &apache, clock()).unwrap();
    let nginx_runner = ProjectRunner::prepare(&paths, &setup.settings, &nginx, clock()).unwrap();
    start(&apache_runner);
    start(&nginx_runner);
    // The project's php.ini uses the CA file with the PenDevo CA in it.
    let ini = std::fs::read_to_string(
        paths
            .etc()
            .join("projects")
            .join("tls-apache")
            .join("php.ini"),
    )
    .unwrap_or_default();
    let bundle = certs::trust_bundle_path(&paths);
    assert!(
        ini.contains(&bundle.display().to_string()),
        "php.ini does not use {}:\n{ini}",
        bundle.display()
    );

    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let proxy = ProxyServer::new(&paths, &nginx_dir, HTTP_PORT, clock());
    proxy.set_https(Some(HTTPS_PORT));
    assert_eq!(
        proxy.start(&projects).unwrap().state.kind(),
        StateKind::Running
    );

    // HTTP still works, and PHP sees plain HTTP there.
    let page = wait_for_page(
        HTTP_PORT,
        "tls-apache.localhost",
        "scheme=",
        Duration::from_secs(15),
    );
    assert!(
        page.text
            .contains("scheme=http host=tls-apache.localhost project=tls-apache"),
        "{}",
        page.text
    );

    // Node with NODE_EXTRA_CA_CERTS trusts the certificates; PHP sees HTTPS on both servers.
    let catalog = Catalog::built_in().unwrap();
    let node_version = release(&catalog, ComponentKind::Node, "24.").version;
    let node = component_dir(&paths.bin(), ComponentKind::Node, &node_version).join("node.exe");
    let work = root().join("https-client");
    std::fs::create_dir_all(&work).unwrap();
    let script = work.join("fetch.js");
    std::fs::write(&script, NODE_CLIENT).unwrap();
    let ca = authority_cert_path(&paths);
    for name in ["tls-apache", "tls-nginx"] {
        let host = format!("{name}.localhost");
        let output = node_fetch(&node, &script, &host, "/", Some(&ca));
        println!("{host}: {output}");
        let expected = format!(
            "authorized=true status=200 body=scheme=https host={host}:{} project={name}",
            HTTPS_PORT
        );
        assert!(output.contains(&expected), "{host}: {output}");
    }
    // Without the CA, Node refuses the certificate: the trust comes from PenDevo's variable.
    let refused = node_fetch(&node, &script, "tls-apache.localhost", "/", None);
    assert!(refused.contains("error="), "{refused}");
    // An unknown name gets the default server with its own certificate for localhost.
    let index = node_fetch(&node, &script, "localhost", "/", Some(&ca));
    assert!(
        index.contains("authorized=true status=200") && index.contains("PenDevo projects"),
        "{index}"
    );

    // PHP curl (with the project's php.ini) calls the other project over HTTPS.
    let target = format!("https://tls-nginx.localhost:{}/", HTTPS_PORT);
    let page = http_get(
        HTTP_PORT,
        "tls-apache.localhost",
        &format!("/call.php?url={target}"),
    )
    .unwrap();
    println!("PHP curl: {}", page.text.lines().last().unwrap_or(""));
    assert!(
        page.text.contains(&format!(
            "curl ok: scheme=https host=tls-nginx.localhost:{} project=tls-nginx",
            HTTPS_PORT
        )),
        "{}",
        page.text
    );

    nginx_runner.stop();
    apache_runner.stop();
    proxy.stop();
    for port in [18180, 18181, 19180, 19190, HTTP_PORT.0, HTTPS_PORT.0] {
        assert!(ports::is_free(Port(port)), "port {port} is still in use");
    }
}

/// Builds and creates a project from a template, printing each step.
///
/// * `reserved` - ports of the projects made before, so no two get the same; this project's
///   ports are added.
fn create(setup: &Setup, new: &NewProject, vite: ViteFlavour, reserved: &mut Vec<Port>) -> Project {
    let _ = std::fs::remove_dir_all(&new.folder);
    let project = build_project(new, &PortRanges::default(), reserved, &ports::is_free).unwrap();
    reserved.push(project.backend_port());
    match &project.runtime {
        Runtime::Php(php) => {
            for offset in 0..php.workers.max(1) {
                reserved.push(Port(php.fastcgi_port.0 + offset));
            }
        }
        Runtime::Js(js) => reserved.push(js.app_port),
    }
    let downloader = Downloader::new();
    let creator = Creator {
        paths: &setup.paths,
        settings: &setup.settings,
        downloader: &downloader,
        clock: clock(),
    };
    let started = Instant::now();
    let mut last = String::new();
    let result = creator.create(
        &project,
        vite,
        &mut |step| {
            let line = match step {
                CreateStep::Checking => "checking the latest release".to_owned(),
                CreateStep::Package(step) => format!("{step:?}")
                    .split([' ', '{'])
                    .next()
                    .unwrap_or("")
                    .to_owned(),
                CreateStep::Running { label } => label,
            };
            if line != last {
                println!(
                    "[{:>5.1}s] {} {line}",
                    started.elapsed().as_secs_f32(),
                    new.name
                );
                last = line;
            }
        },
        &AtomicBool::new(false),
    );
    if let Err(error) = result {
        panic!("creating {} failed: {error}", new.name);
    }
    project
}

fn new_project(name: &str, template: Template, runtime: RuntimeChoice) -> NewProject {
    NewProject {
        name: name.to_owned(),
        folder: root().join("www").join(name),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template,
        runtime,
    }
}

/// A plain PHP page with the usual kinds of links: relative, root-relative, protocol-relative
/// and one built from $_SERVER the way older PHP code does it.
fn plain_php_with_assets(setup: &Setup, name: &str) -> Project {
    let project = php_project(setup, name, WebServerKind::Apache, 18182, 19200);
    std::fs::write(
        project.folder.join("index.php"),
        "<?php $scheme = (($_SERVER['HTTPS'] ?? '') === 'on') ? 'https' : 'http'; $base = $scheme . '://' . $_SERVER['HTTP_HOST']; ?>\n<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"><script src=\"/app.js\"></script><script src=\"<?= $base ?>/built.js\"></script></head><body><img src=\"//<?= $_SERVER['HTTP_HOST'] ?>/pixel.svg\">plain php</body></html>\n",
    )
    .unwrap();
    std::fs::write(project.folder.join("style.css"), "body { color: #222; }\n").unwrap();
    std::fs::write(project.folder.join("app.js"), "console.log('app');\n").unwrap();
    std::fs::write(project.folder.join("built.js"), "console.log('built');\n").unwrap();
    std::fs::write(
        project.folder.join("pixel.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"></svg>\n",
    )
    .unwrap();
    project
}

/// What Edge loaded for one page.
#[derive(Debug, Default)]
struct BrowserReport {
    requests: Vec<String>,
    mixed: Vec<String>,
    websockets: Vec<String>,
    logs: Vec<String>,
    console: Vec<String>,
    responses: Vec<String>,
    failed: Vec<String>,
}

fn strings(value: &serde_json::Value, key: &str) -> Vec<String> {
    let mut list = Vec::new();
    if let Some(items) = value[key].as_array() {
        for item in items {
            list.push(item.as_str().unwrap_or_default().to_owned());
        }
    }
    list
}

fn edge() -> PathBuf {
    for folder in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = std::env::var_os(folder) {
            let exe = PathBuf::from(base)
                .join("Microsoft")
                .join("Edge")
                .join("Application")
                .join("msedge.exe");
            if exe.is_file() {
                return exe;
            }
        }
    }
    panic!("Microsoft Edge is not installed");
}

fn open_in_edge(node: &Path, url: &str, seconds: u32) -> BrowserReport {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("assets")
        .join("browser-check.js");
    let work = root().join("https-browser");
    let profile = work.join("profile");
    let seconds_text = seconds.to_string();
    let (_, output) = run_program(
        node,
        &[
            script.to_str().unwrap(),
            edge().to_str().unwrap(),
            url,
            &seconds_text,
            profile.to_str().unwrap(),
        ],
        &work,
        &[],
        Duration::from_secs(u64::from(seconds) + 90),
    );
    let Some(line) = output.lines().find(|line| line.starts_with("RESULT ")) else {
        panic!("{url}: the browser check failed:\n{output}");
    };
    let value: serde_json::Value = serde_json::from_str(&line["RESULT ".len()..]).unwrap();
    BrowserReport {
        requests: strings(&value, "requests"),
        mixed: strings(&value, "mixed"),
        websockets: strings(&value, "websockets"),
        logs: strings(&value, "logs"),
        console: strings(&value, "console"),
        responses: strings(&value, "responses"),
        failed: strings(&value, "failed"),
    }
}

/// Tells whether a URL points at 127.0.0.1, [::1] or localhost.
fn is_loopback(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or("");
    rest.starts_with("127.0.0.1") || rest.starts_with("[::1]") || rest.starts_with("localhost")
}

/// Lists what is wrong with a page over HTTPS: mixed content, plain http:// or ws:// loads, and
/// a missing secure WebSocket where hot reload should run.
fn problems(report: &BrowserReport, needs_wss: bool) -> Vec<String> {
    let mut found = Vec::new();
    for item in &report.mixed {
        found.push(format!("mixed content: {item}"));
    }
    // Browsers treat loopback as secure, so a dev server on http://127.0.0.1 (Laravel's Vite
    // plugin) is not mixed content; any other plain address is.
    for url in &report.requests {
        if url.starts_with("http://") && !is_loopback(url) {
            found.push(format!("plain request: {url}"));
        }
    }
    for url in &report.websockets {
        if url.starts_with("ws://") && !is_loopback(url) {
            found.push(format!("plain WebSocket: {url}"));
        }
    }
    for line in report.logs.iter().chain(report.console.iter()) {
        if line.contains("Mixed Content") || line.contains("ERR_SSL") || line.contains("insecure") {
            found.push(format!("log: {line}"));
        }
    }
    if needs_wss
        && !report
            .websockets
            .iter()
            .any(|url| url.starts_with("wss://"))
    {
        found.push(format!(
            "no wss:// hot reload; WebSockets: {:?}",
            report.websockets
        ));
    }
    found
}

#[test]
#[ignore = "downloads PHP, Apache, Nginx, Node.js, Bun, Composer, WordPress, Laravel and npm packages, and opens Edge; run with --ignored"]
fn pages_over_https_have_no_mixed_content() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[
        (ComponentKind::Node, "24."),
        (ComponentKind::Bun, ""),
        (ComponentKind::Composer, ""),
    ]);
    let paths = setup.paths.clone();
    let _cleanup = CaCleanup(paths.clone());
    let now = time::OffsetDateTime::now_utc();
    let authority = Authority::create(now).unwrap();
    authority.save(&paths).unwrap();
    let catalog = Catalog::built_in().unwrap();
    let node_version = release(&catalog, ComponentKind::Node, "24.").version;
    let bun_version = release(&catalog, ComponentKind::Bun, "").version;
    let node_choice = RuntimeChoice::Js {
        engine: JsEngine::Node,
        version: node_version.clone(),
    };
    let bun_choice = RuntimeChoice::Js {
        engine: JsEngine::Bun,
        version: bun_version,
    };
    let php = |kind: WebServerKind, node: Option<String>| {
        let version = match kind {
            WebServerKind::Apache => setup.apache.version.clone(),
            WebServerKind::Nginx => setup.nginx.version.clone(),
        };
        RuntimeChoice::Php {
            php: setup.php.version.clone(),
            web_server: WebServer { kind, version },
            node,
            workers: 2,
        }
    };

    // (project, path to open, marker the page has once it is ready, hot reload expected)
    let mut reserved = vec![Port(18182), Port(19200), Port(19201)];
    let mut cases: Vec<(Project, &str, &str, bool)> = Vec::new();
    cases.push((
        plain_php_with_assets(&setup, "mx-php"),
        "/",
        "plain php",
        false,
    ));
    cases.push((
        create(
            &setup,
            &new_project(
                "mx-wordpress",
                Template::WordPress,
                php(WebServerKind::Nginx, None),
            ),
            ViteFlavour::React,
            &mut reserved,
        ),
        "/wp-admin/setup-config.php",
        "WordPress",
        false,
    ));
    cases.push((
        create(
            &setup,
            &new_project(
                "mx-laravel",
                Template::Laravel,
                php(WebServerKind::Apache, Some(node_version.clone())),
            ),
            ViteFlavour::React,
            &mut reserved,
        ),
        "/",
        "Laravel",
        false,
    ));
    cases.push((
        create(
            &setup,
            &new_project("mx-next", Template::NextJs, node_choice.clone()),
            ViteFlavour::React,
            &mut reserved,
        ),
        "/",
        "__next",
        true,
    ));
    cases.push((
        create(
            &setup,
            &new_project("mx-vite", Template::Vite, node_choice.clone()),
            ViteFlavour::React,
            &mut reserved,
        ),
        "/",
        "id=\"root\"",
        true,
    ));
    cases.push((
        create(
            &setup,
            &new_project("mx-vite-bun", Template::Vite, bun_choice),
            ViteFlavour::Vue,
            &mut reserved,
        ),
        "/",
        "id=\"app\"",
        true,
    ));

    let mut projects = Vec::new();
    for (project, _, _, _) in &cases {
        let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&project.domain));
        ensure_project_cert(&paths, &authority, project.name.as_str(), &names, now).unwrap();
        projects.push(project.clone());
    }
    ensure_project_cert(
        &paths,
        &authority,
        DEFAULT_CERT,
        &["localhost".to_owned()],
        now,
    )
    .unwrap();
    let mut runners = Vec::new();
    for project in &projects {
        let runner = ProjectRunner::prepare(&paths, &setup.settings, project, clock()).unwrap();
        start(&runner);
        runners.push(runner);
    }
    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let proxy = ProxyServer::new(&paths, &nginx_dir, HTTP_PORT, clock());
    proxy.set_https(Some(HTTPS_PORT));
    assert_eq!(
        proxy.start(&projects).unwrap().state.kind(),
        StateKind::Running
    );

    let node = component_dir(&paths.bin(), ComponentKind::Node, &node_version).join("node.exe");
    let mut failures = Vec::new();
    for (project, path, marker, hot_reload) in &cases {
        let host = project.domain.clone();
        // Warm up over HTTP first, so dev servers have compiled the page.
        let page = wait_for_page(HTTP_PORT, &host, marker, Duration::from_secs(180));
        if !page.text.contains(marker) && *path == "/" {
            failures.push(format!(
                "{host}: not ready: {}",
                page.text.chars().take(300).collect::<String>()
            ));
            continue;
        }
        let url = format!("https://{host}:{}{path}", HTTPS_PORT);
        let report = open_in_edge(&node, &url, if *hot_reload { 8 } else { 3 });
        println!(
            "{url}\n  requests: {}\n  websockets: {:?}",
            report.requests.len(),
            report.websockets
        );
        for line in report.logs.iter().chain(report.console.iter()) {
            println!("  log: {line}");
        }
        for line in &report.responses {
            println!("  response: {line}");
        }
        for line in &report.failed {
            println!("  failed: {line}");
        }
        let found = problems(&report, *hot_reload);
        for problem in &found {
            println!("  PROBLEM {problem}");
        }
        if !report.responses.iter().any(|line| line.starts_with("200 ")) {
            failures.push(format!("{url}: Edge got no page: {:?}", report.failed));
        }
        if project.name.as_str() == "mx-php" {
            for asset in ["style.css", "app.js", "built.js", "pixel.svg"] {
                let wanted = format!("200 https://{host}:{}/{asset}", HTTPS_PORT);
                if !report.responses.contains(&wanted) {
                    failures.push(format!(
                        "{url}: {asset} not loaded over HTTPS: {:?}",
                        report.responses
                    ));
                }
            }
        }
        for problem in found {
            failures.push(format!("{url}: {problem}"));
        }
    }
    for runner in &runners {
        runner.stop();
    }
    proxy.stop();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
