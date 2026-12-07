//! Helpers shared by the nightly tests that run real servers. Components are downloaded once
//! into `target\tmp\real-config`.

#![allow(
    dead_code,
    reason = "each test file uses only part of the shared helpers"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::download::Downloader as PageDownloader;
use pendevo_core::catalog::install::{install, install_from_file, is_installed};
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{
    CommandLine, Job, SpawnRequest, Window, process_identity, spawn,
};
use pendevo_core::ports;
use pendevo_core::ports::Port;
use pendevo_core::power::{Clock, SleepAwareClock};
use pendevo_core::project::{
    Behaviour, Commands, JsEngine, JsRuntime, NodeOptions, PhpOverrides, PhpRuntime, Project,
    ProjectId, Runtime, Template, WebServer,
};
use pendevo_core::runtime::project::{ProjectRunner, StartStep};
use pendevo_core::settings::{PortRanges, Settings, WebServerKind};
use pendevo_core::templates::{
    CreateStep, Creator, NewProject, RuntimeChoice, TemplateError, ViteFlavour, build_project,
};

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-config")
}

pub fn clock() -> Arc<dyn Clock> {
    Arc::new(SleepAwareClock::new())
}

/// Installs a release unless it is there already.
pub fn ensure_installed(paths: &Paths, release: &Release) {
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
        install(
            &Downloader::new(),
            release,
            &bin,
            &paths.downloads(),
            &mut |_| {},
            &cancel,
        )
    };
    result.unwrap_or_else(|error| panic!("{} {}: {error}", release.kind, release.version));
}

/// Picks a release: the first whose version starts with `prefix`, or the first listed.
pub fn release(catalog: &Catalog, kind: ComponentKind, prefix: &str) -> Release {
    let releases = catalog.releases(kind);
    let found = releases
        .iter()
        .find(|release| release.version.starts_with(prefix));
    (*found.unwrap_or(&releases[0])).clone()
}

pub struct Setup {
    pub paths: Paths,
    pub settings: Settings,
    pub php: Release,
    pub apache: Release,
    pub nginx: Release,
}

pub fn setup(extra: &[(ComponentKind, &str)]) -> Setup {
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
pub struct Response {
    pub status: u16,
    pub text: String,
}

pub fn http_get(port: Port, host: &str, path: &str) -> Option<Response> {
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
pub fn wait_for_page(port: Port, host: &str, expected: &str, timeout: Duration) -> Response {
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

pub fn start(runner: &ProjectRunner) {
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

/// Runs a program to its end in a hidden window inside its own job.
///
/// * `program` - the exe.
/// * `arguments` - its arguments.
/// * `working_dir` - where it runs and where its output log goes.
/// * `extra` - variables added to a small base environment (PATH has the program's folder).
/// * `timeout` - how long it may take.
///
/// Returns the exit code and the output (stdout and stderr together).
pub fn run_program(
    program: &Path,
    arguments: &[&str],
    working_dir: &Path,
    extra: &[(&str, &str)],
    timeout: Duration,
) -> (u32, String) {
    let job = Job::new().unwrap();
    std::fs::create_dir_all(working_dir).unwrap();
    let log = working_dir.join(format!(
        "run-{}-{}.log",
        program.file_stem().unwrap().to_string_lossy(),
        std::process::id()
    ));
    let _ = std::fs::remove_file(&log);
    let mut argument_list = Vec::new();
    for argument in arguments {
        argument_list.push(OsString::from(argument));
    }
    let mut path = OsString::new();
    path.push(program.parent().unwrap().as_os_str());
    path.push(";");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    let mut environment = vec![(OsString::from("PATH"), path)];
    for name in [
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    for (name, value) in extra {
        environment.push((OsString::from(name), OsString::from(value)));
    }
    let child = spawn(&SpawnRequest {
        program: program.to_path_buf(),
        command_line: CommandLine::Arguments(argument_list),
        working_dir: working_dir.to_path_buf(),
        environment,
        output_log: Some(log.clone()),
        job: &job,
        window: Window::Hidden,
    })
    .unwrap();
    let code = child.wait(Some(timeout)).unwrap().unwrap_or(u32::MAX);
    (code, std::fs::read_to_string(&log).unwrap_or_default())
}

/// Creates a project from a template, as New project does, and returns it.
///
/// * `setup` - the installed components.
/// * `new` - what New project asks for.
/// * `vite` - the Vite flavour of a Vite project.
/// * `reserved` - ports already taken by other test projects; the new ones are added.
pub fn create(
    setup: &Setup,
    new: &NewProject,
    vite: ViteFlavour,
    reserved: &mut Vec<Port>,
) -> Project {
    let (project, result) = try_create(setup, new, vite, reserved);
    if let Err(error) = result {
        panic!("creating {} failed: {error}", new.name);
    }
    project
}

/// Creates a project from a template, as New project does, for a create that may fail.
///
/// * `setup` - the installed components.
/// * `new` - what New project asks for.
/// * `vite` - the Vite flavour of a Vite project.
/// * `reserved` - ports already taken by other test projects; the new ones are added.
///
/// Returns the project as built from `new` and how the create ended.
pub fn try_create(
    setup: &Setup,
    new: &NewProject,
    vite: ViteFlavour,
    reserved: &mut Vec<Port>,
) -> (Project, Result<(), TemplateError>) {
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
    let downloader = PageDownloader::new();
    let creator = Creator {
        task: 0,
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
            let line = create_step_line(&step);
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
    (project, result)
}

/// Returns the line a test prints for a step of a create.
///
/// * `step` - the step.
pub fn create_step_line(step: &CreateStep) -> String {
    match step {
        CreateStep::Checking => "checking the latest release".to_owned(),
        CreateStep::Package(package) => format!("{package:?}")
            .split([' ', '{'])
            .next()
            .unwrap_or("")
            .to_owned(),
        CreateStep::Running { label } => label.clone(),
        CreateStep::RemovingFiles => "removing the files it made".to_owned(),
    }
}

/// Returns what New project asks for, with the folder in the test data folder.
///
/// * `name` - the project name.
/// * `template` - the template.
/// * `runtime` - PHP or JavaScript with versions.
pub fn new_project(name: &str, template: Template, runtime: RuntimeChoice) -> NewProject {
    NewProject {
        name: name.to_owned(),
        folder: root().join("www").join(name),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template,
        runtime,
    }
}

/// What Edge loaded for one page.
#[derive(Debug, Default)]
pub struct BrowserReport {
    pub requests: Vec<String>,
    pub mixed: Vec<String>,
    pub websockets: Vec<String>,
    pub logs: Vec<String>,
    pub console: Vec<String>,
    pub responses: Vec<String>,
    pub failed: Vec<String>,
}

pub fn strings(value: &serde_json::Value, key: &str) -> Vec<String> {
    let mut list = Vec::new();
    if let Some(items) = value[key].as_array() {
        for item in items {
            list.push(item.as_str().unwrap_or_default().to_owned());
        }
    }
    list
}

pub fn edge() -> PathBuf {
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

/// Opens a page in headless Edge and reports what it loaded.
///
/// * `node` - `node.exe` that runs the browser check script.
/// * `url` - the page.
/// * `seconds` - how long to watch the page.
pub fn open_in_edge(node: &Path, url: &str, seconds: u32) -> BrowserReport {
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
pub fn is_loopback(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or("");
    rest.starts_with("127.0.0.1") || rest.starts_with("[::1]") || rest.starts_with("localhost")
}

/// Waits until the engine publishes a snapshot that passes a check.
///
/// * `core` - the engine.
/// * `timeout` - how long to wait.
/// * `check` - what the snapshot must show.
///
/// Returns the first snapshot that passes, or `None` when the time is up.
pub fn poll_snapshot(
    core: &CoreHandle,
    timeout: Duration,
    check: &dyn Fn(&Snapshot) -> bool,
) -> Option<Arc<Snapshot>> {
    let started = Instant::now();
    loop {
        let snapshot = core.snapshot();
        if check(&snapshot) {
            return Some(snapshot);
        }
        if started.elapsed() > timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until the engine publishes a snapshot that passes a check, and stops the test with
/// the notices it shows when the time is up.
///
/// * `core` - the engine.
/// * `what` - what is awaited, for the panic message.
/// * `timeout` - how long to wait.
/// * `check` - what the snapshot must show.
///
/// Returns the first snapshot that passes.
pub fn wait_for_snapshot(
    core: &CoreHandle,
    what: &str,
    timeout: Duration,
    check: &dyn Fn(&Snapshot) -> bool,
) -> Arc<Snapshot> {
    if let Some(snapshot) = poll_snapshot(core, timeout, check) {
        return snapshot;
    }
    let notices: Vec<String> = core
        .snapshot()
        .notices
        .iter()
        .map(|notice| notice.text.clone())
        .collect();
    panic!("timed out waiting for {what}; notices: {notices:?}");
}

/// Returns a new, never started instance whose data, logs, config and backups folders are
/// removed.
///
/// * `paths` - the app folders.
/// * `name` - the instance name.
/// * `engine` - its engine.
/// * `version` - an installed version.
/// * `port` - its port.
/// * `config` - its config.
pub fn fresh_instance(
    paths: &Paths,
    name: &str,
    engine: Engine,
    version: &str,
    port: u16,
    config: InstanceConfig,
) -> Instance {
    let instance = Instance {
        pinned_build: None,
        name: name.to_owned(),
        engine,
        version: version.to_owned(),
        port: Port(port),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config,
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(paths.data()));
    let _ = std::fs::remove_dir_all(paths.instance_logs(name));
    let _ = std::fs::remove_dir_all(paths.instance_etc(name));
    let _ = std::fs::remove_dir_all(paths.instance_backups(name));
    instance
}

/// Waits up to 30 seconds until a process has ended, and stops the test when it still runs.
///
/// * `pid` - the process ID.
pub fn wait_for_exit(pid: u32) {
    let started = Instant::now();
    while process_identity(pid).is_ok() && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        process_identity(pid).is_err(),
        "process {pid} still runs 30 s after the stop"
    );
}

/// Sends a raw HTTP request to 127.0.0.1 and returns the whole response, headers included.
///
/// * `port` - the port.
/// * `request` - the request, headers and body.
pub fn http_raw(port: Port, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port.0)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    String::from_utf8_lossy(&response).into_owned()
}

/// Returns the `name=value` parts of every Set-Cookie header, joined for a Cookie header.
///
/// * `response` - the whole response.
pub fn cookies_of(response: &str) -> String {
    let mut cookies = Vec::new();
    for line in response.lines() {
        if let Some(value) = line.strip_prefix("Set-Cookie: ") {
            cookies.push(value.split(';').next().unwrap_or("").to_owned());
        }
    }
    cookies.join("; ")
}

/// Fetches a public address with Windows' curl.exe until it answers 200, as a visitor would,
/// retrying for 90 seconds while a new tunnel name reaches the DNS.
///
/// * `url` - the address.
///
/// Returns the body of the first 200 answer, or what the last try printed.
pub fn fetch_public(url: &str) -> Result<String, String> {
    let started = Instant::now();
    let mut last = String::new();
    while started.elapsed() < Duration::from_secs(90) {
        let output = std::process::Command::new("curl.exe")
            .args(["-s", "-S", "--max-time", "15", "-w", "\n%{http_code}", url])
            .output()
            .map_err(|error| format!("curl.exe did not run: {error}"))?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if let Some(body) = text.trim_end().strip_suffix("200") {
            return Ok(body.trim_end().to_owned());
        }
        last = format!("{text} {}", String::from_utf8_lossy(&output.stderr));
        std::thread::sleep(Duration::from_secs(3));
    }
    Err(last)
}

/// Returns a project with nothing set but its runtime: a blank template served at
/// `<name>.localhost`, no commands, no PHP or Node options and no environment variables.
///
/// * `name` - the project name.
/// * `folder` - the project folder.
/// * `runtime` - what it runs on.
pub fn blank_project(name: &str, folder: &Path, runtime: Runtime) -> Project {
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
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
        environment: BTreeMap::new(),
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        url_rewriting: Default::default(),
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
        parked: None,
    }
}

/// Returns the installed web server of a kind: the Apache or Nginx build of the setup.
///
/// * `setup` - the installed components.
/// * `kind` - Apache or Nginx.
pub fn web_server(setup: &Setup, kind: WebServerKind) -> WebServer {
    let version = match kind {
        WebServerKind::Apache => setup.apache.version.clone(),
        WebServerKind::Nginx => setup.nginx.version.clone(),
    };
    WebServer { kind, version }
}

/// Returns a PHP runtime without Node.js.
///
/// * `php` - the PHP version.
/// * `web_server` - the web server.
/// * `ports` - the backend port and the first FastCGI port.
/// * `workers` - the number of PHP workers.
pub fn php_runtime(php: &str, web_server: WebServer, ports: (u16, u16), workers: u16) -> Runtime {
    Runtime::Php(PhpRuntime {
        php: php.to_owned(),
        web_server,
        backend_port: Port(ports.0),
        fastcgi_port: Port(ports.1),
        workers,
        node: None,
    })
}

/// Returns New project's PHP choice on the setup's PHP and web server, with two workers.
///
/// * `setup` - the installed components.
/// * `kind` - Apache or Nginx.
/// * `node` - the Node.js version for the project's npm commands, if any.
pub fn php_choice(setup: &Setup, kind: WebServerKind, node: Option<String>) -> RuntimeChoice {
    RuntimeChoice::Php {
        php: setup.php.version.clone(),
        web_server: web_server(setup, kind),
        node,
        workers: 2,
    }
}

/// Returns a Node.js project with nothing else set.
///
/// * `name` - the project name.
/// * `folder` - the project folder.
/// * `version` - the Node.js version.
/// * `app_port` - the port its app listens on.
pub fn node_project(name: &str, folder: &Path, version: &str, app_port: u16) -> Project {
    let runtime = Runtime::Js(JsRuntime {
        engine: JsEngine::Node,
        version: version.to_owned(),
        app_port: Port(app_port),
    });
    blank_project(name, folder, runtime)
}

/// Waits until a port on 127.0.0.1 is free again, for example after an engine that ran the
/// Web proxy there was dropped (the engine stops its services on its own thread).
///
/// * `port` - the port.
/// * `timeout` - how long to wait before the test stops.
pub fn wait_for_free_port(port: Port, timeout: Duration) {
    let started = Instant::now();
    while !ports::is_free(port) {
        assert!(
            started.elapsed() < timeout,
            "port {port} is still in use after {timeout:?}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// An engine for a test that stops every service it runs when it goes out of scope, also
/// when the test fails, and waits until it has, as when Windows shuts down. Dropping a plain
/// handle is not enough: the engine's power and session watchers keep its command channel
/// open, so it would run on, holding its ports, until the test process ends.
pub struct TestEngine(CoreHandle);

impl TestEngine {
    /// Starts the engine on a data folder.
    ///
    /// * `paths` - the app folders.
    pub fn start(paths: Paths) -> TestEngine {
        TestEngine(pendevo_core::engine::start(paths, Arc::new(|| {})).unwrap())
    }
}

impl std::ops::Deref for TestEngine {
    type Target = CoreHandle;

    fn deref(&self) -> &CoreHandle {
        &self.0
    }
}

impl Drop for TestEngine {
    fn drop(&mut self) {
        let (done, finished) = std::sync::mpsc::channel();
        self.0.send(Command::SessionEnding(done));
        let _ = finished.recv_timeout(Duration::from_secs(120));
    }
}
