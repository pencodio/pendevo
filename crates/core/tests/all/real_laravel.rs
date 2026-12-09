//! Roadmap 29.5: a Laravel project with Node.js, for real. The create builds its CSS and JS
//! once (public/build) and adds no Vite process; the page and its built CSS load over local
//! HTTPS (set up as in real_https.rs: a test CA and the Web proxy with HTTPS on, the CA not
//! added to Windows). Then `npm run dev` runs in the project's terminal environment: the
//! HTTPS page loads the Vite client and CSS from the dev server, and a change to
//! resources/css/app.css reaches the open page in headless Edge without a reload, on
//! `.localhost` and on a custom suffix (`.test`). Stopping Vite gives the stale
//! `public/hot` warning through the engine, and Remove brings back the built CSS. On PHP 8.1
//! the create fails at `composer create-project` (Composer blocks every Laravel 10 for its
//! security advisories): the error names the create log, and no project is saved.
//!
//! Run with `cargo test -p pendevo-core --test all real_laravel:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::wait_for_snapshot;
use crate::common::{
    BrowserReport, Setup, clock, create, ensure_installed, http_get, new_project, open_in_edge,
    release, root, setup, start, strings, try_create, wait_for_page,
};
use crate::real_https::{CaCleanup, HTTP_PORT, HTTPS_PORT, NODE_CLIENT, node_fetch};
use crate::real_share::project_view;
use pendevo_core::api::{Command, ProjectStatus, ProjectWarning};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind, Release, compare_versions};
use pendevo_core::certs::{Authority, DEFAULT_CERT, authority_cert_path, ensure_project_cert};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};
use pendevo_core::process::state::StateKind;
use pendevo_core::project::{Project, Runtime, Template, WebServer};
use pendevo_core::runtime::RunError;
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::settings::{Settings, WebServerKind};
use pendevo_core::templates::{CREATE_LOG, RuntimeChoice, TemplateError, ViteFlavour};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The outline colour the rule that hot-reload-check.js adds to resources/css/app.css gives.
const HOT_COLOR: &str = "rgb(1, 2, 3)";

/// `npm run dev` started by the test in its own job; only that process tree is killed.
struct DevServer {
    job: Job,
    pid: u32,
    log: PathBuf,
}

impl DevServer {
    /// Starts `npm run dev` in the project folder with the project's terminal environment,
    /// as a user does in the terminal PenDevo opens.
    ///
    /// * `paths` - the data folder.
    /// * `settings` - the settings (the domain suffix).
    /// * `project` - the Laravel project.
    ///
    /// Returns the running dev server.
    fn start(paths: &Paths, settings: &Settings, project: &Project) -> DevServer {
        let Runtime::Php(php) = &project.runtime else {
            panic!("not a PHP project");
        };
        let node_version = php.node.clone().expect("the project has a Node.js");
        let node_dir = component_dir(&paths.bin(), ComponentKind::Node, &node_version);
        let npm = node_dir
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join("npm-cli.js");
        let environment = ProjectRunner::terminal_environment(paths, settings, project).unwrap();
        let log = root().join(format!("{}-vite.log", project.name.as_str()));
        let _ = std::fs::remove_file(&log);
        let job = Job::new().unwrap();
        let child = spawn(&SpawnRequest {
            program: node_dir.join("node.exe"),
            command_line: CommandLine::Arguments(vec![
                npm.into_os_string(),
                "run".into(),
                "dev".into(),
            ]),
            working_dir: project.folder.clone(),
            environment: environment.to_list(),
            output_log: Some(log.clone()),
            job: &job,
            window: Window::Hidden,
        })
        .unwrap();
        let pid = child.pid();
        println!("npm run dev started, pid {pid}");
        DevServer { job, pid, log }
    }

    /// Returns what the dev server printed so far.
    fn output(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Kills the dev server and the processes below it, like closing its terminal window:
    /// Vite gets no chance to delete `public/hot`.
    fn stop(&self) {
        let _ = self.job.terminate(1);
        let _ = self.job.wait_until_empty(Duration::from_secs(10));
        println!("npm run dev stopped, pid {}", self.pid);
    }
}

impl Drop for DevServer {
    fn drop(&mut self) {
        let _ = self.job.terminate(1);
    }
}

/// Waits for Vite's `public/hot` file and returns the address in it.
///
/// * `folder` - the project folder.
/// * `dev` - the dev server, for its output when the file never comes.
fn wait_for_hot(folder: &Path, dev: &DevServer) -> String {
    let file = folder.join("public").join("hot");
    let started = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(&file)
            && !text.trim().is_empty()
        {
            println!(
                "public/hot after {:.1}s: {}",
                started.elapsed().as_secs_f32(),
                text.trim()
            );
            return text.trim().to_owned();
        }
        if started.elapsed() > Duration::from_secs(120) {
            panic!("no public/hot; npm run dev printed:\n{}", dev.output());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// What headless Edge saw while the CSS file changed (tests/assets/hot-reload-check.js).
#[derive(Debug, Default)]
struct HotReport {
    page: BrowserReport,
    loaded: bool,
    before: String,
    after: String,
    /// Milliseconds from the file change to the new colour on the page.
    hot_ms: Option<u64>,
    /// The page navigated again or lost its script state: a reload, not a hot update.
    reloaded: bool,
}

/// Opens a page in headless Edge, changes the CSS file and watches the page.
///
/// * `node` - `node.exe` that runs the check script.
/// * `url` - the page.
/// * `css` - resources/css/app.css; the script puts it back as it was.
/// * `resolver_rules` - Edge's `--host-resolver-rules`, for names Windows does not resolve.
fn hot_reload_in_edge(node: &Path, url: &str, css: &Path, resolver_rules: &str) -> HotReport {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("assets")
        .join("hot-reload-check.js");
    let work = root().join("laravel-browser");
    let profile = work.join("profile");
    let original = std::fs::read_to_string(css).unwrap();
    let (_, output) = crate::common::run_program(
        node,
        &[
            script.to_str().unwrap(),
            crate::common::edge().to_str().unwrap(),
            url,
            profile.to_str().unwrap(),
            css.to_str().unwrap(),
            resolver_rules,
        ],
        &work,
        &[],
        Duration::from_secs(180),
    );
    // The script puts the file back; make sure, so the next case starts clean.
    std::fs::write(css, original).unwrap();
    let Some(line) = output.lines().find(|line| line.starts_with("RESULT ")) else {
        panic!("{url}: the hot reload check failed:\n{output}");
    };
    let value: serde_json::Value = serde_json::from_str(&line["RESULT ".len()..]).unwrap();
    HotReport {
        page: BrowserReport {
            requests: strings(&value, "requests"),
            mixed: strings(&value, "mixed"),
            websockets: strings(&value, "websockets"),
            logs: strings(&value, "logs"),
            console: strings(&value, "console"),
            responses: strings(&value, "responses"),
            failed: strings(&value, "failed"),
        },
        loaded: value["loaded"].as_bool().unwrap_or(false),
        before: value["before"].as_str().unwrap_or_default().to_owned(),
        after: value["after"].as_str().unwrap_or_default().to_owned(),
        hot_ms: value["hotMs"].as_u64(),
        reloaded: value["reloaded"].as_bool().unwrap_or(true),
    }
}

/// Lists what is wrong with a page in dev mode: mixed content, failed loads, CORS or mixed
/// content in the logs, no Vite client or CSS from the dev server, no hot reload socket, and
/// a CSS change that did not reach the page by hot reload.
///
/// * `report` - what Edge saw.
/// * `dev` - the dev server's address from `public/hot`.
fn hot_problems(report: &HotReport, dev: &str) -> Vec<String> {
    let mut found = Vec::new();
    let page = &report.page;
    if !report.loaded {
        found.push("the page never fired its load event".to_owned());
    }
    for item in &page.mixed {
        found.push(format!("mixed content: {item}"));
    }
    for item in &page.failed {
        found.push(format!("failed load: {item}"));
    }
    for line in page.logs.iter().chain(page.console.iter()) {
        let lower = line.to_lowercase();
        if lower.contains("mixed content")
            || lower.contains("cors")
            || lower.contains("cross-origin")
            || lower.contains("blocked")
        {
            found.push(format!("log: {line}"));
        }
    }
    let client = format!("{dev}/@vite/client");
    if !page
        .responses
        .iter()
        .any(|line| line == &format!("200 {client}"))
    {
        found.push(format!("the Vite client did not load from {client}"));
    }
    let css = format!("{dev}/resources/css/app.css");
    if !page
        .responses
        .iter()
        .any(|line| line.starts_with("200 ") && line.contains(&css))
    {
        found.push(format!("app.css did not load from {css}"));
    }
    let socket = dev.replacen("http://", "ws://", 1);
    if !page.websockets.iter().any(|url| url.starts_with(&socket)) {
        found.push(format!(
            "no hot reload socket to {socket}: {:?}",
            page.websockets
        ));
    }
    match report.hot_ms {
        None => found.push(format!(
            "the CSS change did not reach the page: outline colour {} before, {} after",
            report.before, report.after
        )),
        Some(_) if report.reloaded => {
            found.push("the page reloaded instead of a hot update".to_owned());
        }
        Some(_) if report.after != HOT_COLOR => {
            found.push(format!("the page shows outline colour {}", report.after));
        }
        Some(_) => {}
    }
    found
}

/// Returns the newest PHP release in the built-in catalog.
fn newest_php(catalog: &Catalog) -> Release {
    let mut releases = catalog.releases(ComponentKind::Php);
    releases.sort_by(|first, second| compare_versions(&second.version, &first.version));
    releases[0].clone()
}

/// What New project asks for a Laravel project on Apache.
///
/// * `setup` - the installed components.
/// * `php` - the PHP version.
/// * `node` - the Node.js version.
fn laravel_choice(setup: &Setup, php: &str, node: &str) -> RuntimeChoice {
    RuntimeChoice::Php {
        php: php.to_owned(),
        web_server: WebServer {
            kind: WebServerKind::Apache,
            version: setup.apache.version.clone(),
        },
        node: Some(node.to_owned()),
        workers: 2,
    }
}

/// Returns the version of a package in composer.lock, such as "v12.40.2".
///
/// * `folder` - the project folder.
/// * `name` - the package.
fn locked_version(folder: &Path, name: &str) -> String {
    let text = std::fs::read_to_string(folder.join("composer.lock")).unwrap();
    let lock: serde_json::Value = serde_json::from_str(&text).unwrap();
    let packages = lock["packages"].as_array().unwrap();
    let package = packages
        .iter()
        .find(|package| package["name"] == name)
        .unwrap_or_else(|| panic!("{name} is not in composer.lock"));
    package["version"].as_str().unwrap().to_owned()
}

/// Returns the first `/build/assets/…css` address in a page.
///
/// * `html` - the page.
fn built_css(html: &str) -> Option<String> {
    for (start, _) in html.match_indices("/build/assets/") {
        let rest = &html[start..];
        let Some(end) = rest.find(['"', '\'']) else {
            continue;
        };
        let path = &rest[..end];
        if path.ends_with(".css") {
            return Some(path.to_owned());
        }
    }
    None
}

/// The tools the HTTPS checks use.
struct Client {
    node: PathBuf,
    script: PathBuf,
    ca: PathBuf,
}

/// Starts the project and the Web proxy with HTTPS, checks the built page over HTTPS, then runs
/// `npm run dev` and checks the dev page and hot reload in Edge. Problems are added to
/// `failures`; everything is stopped at the end.
///
/// * `paths` - the data folder.
/// * `settings` - the settings, with the domain suffix of this case.
/// * `project` - the Laravel project, its domain on that suffix.
/// * `nginx_dir` - the proxy's Nginx.
/// * `client` - Node and the HTTPS fetch script.
/// * `resolver_rules` - Edge's host resolver rules for this suffix.
/// * `failures` - collects what went wrong.
fn check_https_and_hot_reload(
    paths: &Paths,
    settings: &Settings,
    project: &Project,
    nginx_dir: &Path,
    client: &Client,
    resolver_rules: &str,
    failures: &mut Vec<String>,
) {
    let host = project.domain.clone();
    let started = Instant::now();
    let runner = ProjectRunner::prepare(paths, settings, project, clock()).unwrap();
    start(&runner);
    let proxy = ProxyServer::new(paths, nginx_dir, HTTP_PORT, clock());
    proxy.set_https(Some(HTTPS_PORT));
    assert_eq!(
        proxy
            .start(std::slice::from_ref(project))
            .unwrap()
            .state
            .kind(),
        StateKind::Running
    );
    wait_for_page(HTTP_PORT, &host, "Laravel", Duration::from_secs(60));

    // The built page over HTTPS: its CSS comes from /build/assets on the same https:// origin.
    let origin = format!("https://{host}:{HTTPS_PORT}");
    let page = node_fetch(&client.node, &client.script, &host, "/", Some(&client.ca));
    if !page.starts_with("authorized=true status=200") {
        failures.push(format!(
            "{origin}: built page: {}",
            page.chars().take(300).collect::<String>()
        ));
    }
    if page.contains("@vite/client") {
        failures.push(format!("{origin}: the built page names the Vite client"));
    }
    match built_css(&page) {
        Some(css) => {
            if !page.contains(&format!("{origin}{css}")) {
                failures.push(format!("{origin}: the built CSS is not on {origin}: {css}"));
            }
            let answer = node_fetch(&client.node, &client.script, &host, &css, Some(&client.ca));
            println!(
                "{origin}{css}: {}",
                answer.chars().take(90).collect::<String>()
            );
            if !answer.starts_with("authorized=true status=200") || answer.len() < 200 {
                failures.push(format!(
                    "{origin}{css}: {}",
                    answer.chars().take(200).collect::<String>()
                ));
            }
            // Edge loads the built CSS over HTTPS (Edge resolves *.localhost by itself).
            if host.ends_with(".localhost") {
                let report = open_in_edge(&client.node, &format!("{origin}/"), 3);
                let wanted = format!("200 {origin}{css}");
                if !report.responses.contains(&wanted) {
                    failures.push(format!(
                        "{origin}: Edge did not load {css}: {:?} {:?}",
                        report.responses, report.failed
                    ));
                }
                for item in &report.mixed {
                    failures.push(format!("{origin}: built page mixed content: {item}"));
                }
            }
        }
        None => failures.push(format!(
            "{origin}: no /build/assets CSS in the page: {}",
            page.chars().take(600).collect::<String>()
        )),
    }
    println!(
        "[{:>5.1}s] {origin}: built page checked",
        started.elapsed().as_secs_f32()
    );

    // npm run dev in the project's terminal environment.
    let dev = DevServer::start(paths, settings, project);
    let dev_address = wait_for_hot(&project.folder, &dev);
    let page = node_fetch(&client.node, &client.script, &host, "/", Some(&client.ca));
    if !page.contains(&format!("{dev_address}/@vite/client")) {
        failures.push(format!(
            "{origin}: the page does not load {dev_address}/@vite/client: {}",
            page.chars().take(600).collect::<String>()
        ));
    }
    let css = project.folder.join("resources").join("css").join("app.css");
    let report = hot_reload_in_edge(&client.node, &format!("{origin}/"), &css, resolver_rules);
    println!(
        "{origin} (dev): {} requests, websockets {:?}, outline {} -> {}, hot reload {:?} ms, reloaded {}",
        report.page.requests.len(),
        report.page.websockets,
        report.before,
        report.after,
        report.hot_ms,
        report.reloaded
    );
    for line in &report.page.responses {
        if !line.contains("/node_modules/") {
            println!("  response: {line}");
        }
    }
    for line in report.page.logs.iter().chain(report.page.console.iter()) {
        println!("  log: {line}");
    }
    for line in &report.page.failed {
        println!("  failed: {line}");
    }
    for problem in hot_problems(&report, &dev_address) {
        println!("  PROBLEM {problem}");
        failures.push(format!("{origin} (dev): {problem}"));
    }
    dev.stop();
    if failures.iter().any(|line| line.contains("(dev)")) {
        println!("npm run dev printed:\n{}", dev.output());
    }
    drop(dev);
    let _ = std::fs::remove_file(project.folder.join("public").join("hot"));
    runner.stop();
    proxy.stop();
    println!("[{:>5.1}s] {origin}: done", started.elapsed().as_secs_f32());
}

#[test]
#[ignore = "downloads PHP, Node.js, Composer, Laravel and npm packages, runs Vite and opens Edge; run with --ignored"]
fn laravel_over_https_with_vite_hot_reload() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let test_started = Instant::now();
    let setup = setup(&[(ComponentKind::Node, "24."), (ComponentKind::Composer, "")]);
    let paths = setup.paths.clone();
    let catalog = Catalog::built_in().unwrap();
    let php = newest_php(&catalog);
    ensure_installed(&paths, &php);
    let node = release(&catalog, ComponentKind::Node, "24.");
    println!("PHP {}, Node.js {}", php.version, node.version);
    let _cleanup = CaCleanup(paths.clone());
    let now = time::OffsetDateTime::now_utc();
    let authority = Authority::create(now, "test").unwrap();
    authority.save(&paths).unwrap();

    // 1. Create: public/build exists and no Vite process is added.
    let name = "lv-hot";
    let mut reserved = Vec::new();
    let new = new_project(
        name,
        Template::Laravel,
        laravel_choice(&setup, &php.version, &node.version),
    );
    let created = Instant::now();
    let mut project = create(&setup, &new, ViteFlavour::React, &mut reserved);
    println!(
        "created in {:.1}s: Laravel {}",
        created.elapsed().as_secs_f32(),
        locked_version(&project.folder, "laravel/framework")
    );
    assert!(
        project
            .folder
            .join("public")
            .join("build")
            .join("manifest.json")
            .is_file(),
        "no public/build/manifest.json"
    );
    assert!(
        project.commands.processes.is_empty(),
        "{:?}",
        project.commands.processes
    );
    pendevo_core::project::save(paths.data(), &project).unwrap();

    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let work = root().join("laravel-client");
    std::fs::create_dir_all(&work).unwrap();
    let script = work.join("fetch.js");
    std::fs::write(&script, NODE_CLIENT).unwrap();
    let client = Client {
        node: component_dir(&paths.bin(), ComponentKind::Node, &node.version).join("node.exe"),
        script,
        ca: authority_cert_path(&paths),
    };
    ensure_project_cert(
        &paths,
        &authority,
        DEFAULT_CERT,
        &["localhost".to_owned()],
        now,
    )
    .unwrap();
    let mut failures = Vec::new();

    // 1 and 2. On .localhost: HTTPS with the built CSS, then npm run dev and hot reload.
    let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&project.domain));
    ensure_project_cert(&paths, &authority, name, &names, now).unwrap();
    check_https_and_hot_reload(
        &paths,
        &setup.settings,
        &project,
        &nginx_dir,
        &client,
        "",
        &mut failures,
    );

    // 3. The same on a custom suffix: <name>.test. Windows does not resolve it here (that is
    // the DNS rule of real_dns_rule.rs), so Edge maps *.test to 127.0.0.1 itself.
    let mut test_settings = setup.settings.clone();
    test_settings.proxy.domain_suffix = "test".to_owned();
    let mut test_project = project.clone();
    test_project.domain = format!("{name}.test");
    let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&test_project.domain));
    ensure_project_cert(&paths, &authority, name, &names, now).unwrap();
    check_https_and_hot_reload(
        &paths,
        &test_settings,
        &test_project,
        &nginx_dir,
        &client,
        "MAP *.test 127.0.0.1",
        &mut failures,
    );

    // 4. Through the engine: a stopped Vite leaves public/hot, the row warns, Remove fixes it.
    let mut settings = Settings::load(paths.data()).unwrap();
    settings.proxy.port = HTTP_PORT;
    settings.proxy.https_port = HTTPS_PORT;
    settings.proxy.start_on_open = false;
    settings.proxy.domain_suffix = "localhost".to_owned();
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();
    project.domain = format!("{name}.localhost");
    pendevo_core::project::save(paths.data(), &project).unwrap();
    let core = pendevo_core::engine::start(paths.clone(), Arc::new(|| {})).unwrap();
    let id = project.name.clone();
    core.send(Command::StartProject(id.clone()));
    wait_for_snapshot(
        &core,
        "the project",
        Duration::from_secs(180),
        &|snapshot| {
            project_view(snapshot, name).is_some_and(|view| view.status == ProjectStatus::Running)
        },
    );
    let host = project.domain.clone();
    let dev = DevServer::start(&paths, &settings, &project);
    let dev_address = wait_for_hot(&project.folder, &dev);
    let page = http_get(project.backend_port(), &host, "/").unwrap();
    assert!(
        page.text.contains(&format!("{dev_address}/@vite/client")),
        "{}",
        page.text
    );
    // A Vite that answers gives no warning (two scans of public/hot).
    std::thread::sleep(Duration::from_secs(5));
    let snapshot = core.snapshot();
    assert_eq!(project_view(&snapshot, name).unwrap().warning, None);
    dev.stop();
    drop(dev);
    let stopped = Instant::now();
    let hot = project.folder.join("public").join("hot");
    assert!(hot.is_file(), "the killed Vite removed public/hot");
    let snapshot = wait_for_snapshot(
        &core,
        "the stale public/hot warning",
        Duration::from_secs(30),
        &|snapshot| {
            project_view(snapshot, name)
                .is_some_and(|view| view.warning == Some(ProjectWarning::StaleViteHot))
        },
    );
    println!(
        "stale public/hot warning {:.1}s after Vite stopped",
        stopped.elapsed().as_secs_f32()
    );
    let footer = snapshot.footer.as_ref().map(|notice| notice.text.clone());
    assert_eq!(footer.as_deref(), Some("lv-hot has a stale public/hot"));
    core.send(Command::RemoveViteHot(id.clone()));
    wait_for_snapshot(
        &core,
        "the warning to go",
        Duration::from_secs(10),
        &|snapshot| project_view(snapshot, name).is_some_and(|view| view.warning.is_none()),
    );
    assert!(!hot.exists(), "public/hot stays");
    let page = http_get(project.backend_port(), &host, "/").unwrap();
    assert!(page.text.contains("/build/assets/"), "{}", page.text);
    assert!(!page.text.contains("@vite/client"), "{}", page.text);
    core.send(Command::StopProject(id));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(60), &|snapshot| {
        project_view(snapshot, name).is_some_and(|view| view.status == ProjectStatus::Stopped)
    });
    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(paths.data().join("projects").join(name));
    println!("whole test: {:.1}s", test_started.elapsed().as_secs_f32());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "downloads PHP 8.1, Node.js and Composer, runs composer create-project; run with --ignored"]
fn laravel_on_php_8_1_fails_cleanly_at_composer() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24."), (ComponentKind::Composer, "")]);
    let catalog = Catalog::built_in().unwrap();
    let php = release(&catalog, ComponentKind::Php, "8.1.");
    assert!(php.version.starts_with("8.1."), "no PHP 8.1 in the catalog");
    ensure_installed(&setup.paths, &php);
    let node = release(&catalog, ComponentKind::Node, "24.");
    let name = "lv-php81";
    // A project saved by an earlier run would hide whether this create saved one.
    let _ = std::fs::remove_dir_all(setup.paths.data().join("projects").join(name));
    let new = new_project(
        name,
        Template::Laravel,
        laravel_choice(&setup, &php.version, &node.version),
    );
    let created = Instant::now();
    let (project, result) = try_create(&setup, &new, ViteFlavour::React, &mut Vec::new());
    let error = result.expect_err("Laravel was created on PHP 8.1");
    let message = error.to_string();
    println!(
        "failed after {:.1}s; the user sees: {message}",
        created.elapsed().as_secs_f32()
    );

    // The error names the failed step and the create log, like other failed create steps.
    let TemplateError::Run(RunError::InstallFailed { step, log, .. }) = &error else {
        panic!("not a failed step: {error:?}");
    };
    assert_eq!(step, "composer create-project laravel/laravel");
    assert!(message.contains(&log.display().to_string()), "{message}");
    assert_eq!(log.file_name().unwrap(), CREATE_LOG);
    let output = std::fs::read_to_string(log).unwrap();
    println!("create.log:\n{output}");
    assert!(
        output.contains("security advisories"),
        "the log does not say Composer refused the packages:\n{output}"
    );

    // Nothing is saved as a project, and the folder stays as the failed step left it.
    let (projects, _) = pendevo_core::project::load_all(setup.paths.data());
    assert!(
        projects.iter().all(|saved| saved.name.as_str() != name),
        "the failed create saved {name}"
    );
    assert!(
        project.folder.is_dir(),
        "the failed create removed its folder"
    );
    let left: Vec<String> = std::fs::read_dir(&project.folder)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    println!("left in {}: {}", project.folder.display(), left.join(", "));
}
