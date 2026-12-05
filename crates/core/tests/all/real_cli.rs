//! Roadmap 22.5 for real: the `pendevo` command (`pendevo-cli.exe`) opens a real PenDevo
//! (`pendevo.exe`) hidden in the tray when none runs, then starts, describes, reads the logs of,
//! runs PHP and Composer in, and stops a PHP project with a linked Redis instance, as a terminal
//! or an AI tool would.
//!
//! The test copies the debug builds of both programs into `target\tmp\real-cli`, so the app
//! uses the data folder next to it, never the owner's. Its `bin` is a junction to the builds
//! already in `target\tmp\real-config` (left there by the other real tests); the test skips
//! with a message when PHP, Nginx, Composer or Redis is missing. The command pipe and the
//! single-instance lock are the real ones, so the test refuses to run while a PenDevo is open.
//! The app it opened is closed at the end, also when a check fails.
//!
//! Build both programs first, then run:
//! `cargo build -p pendevo -p pendevo-cli`,
//! `cargo test -p pendevo-core --test all real_cli:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use pendevo_core::builds::{Build, list_builds, newest_build};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::command_pipe::client::{ClientError, connect_to};
use pendevo_core::command_pipe::pipe_name;
use pendevo_core::command_pipe::protocol::{Answer, Hello, Request};
use pendevo_core::databases::instance::{Instance, save_instances};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{
    CommandLine, Job, SpawnRequest, Window, create_junction, find_app_window, open_process, spawn,
    terminate_process,
};
use pendevo_core::ports::{Port, is_free};
use pendevo_core::project::Project;
use pendevo_core::settings::{CloseAction, Settings};
use serde_json::Value;

use crate::common::{http_get, root as builds_root};

/// The test project's name.
const PROJECT: &str = "cli-real";
/// The Redis instance the project starts with.
const INSTANCE: &str = "redis-cli-real";
/// The Web proxy's HTTP port in the test data folder.
const PROXY_PORT: u16 = 18180;
/// The Web proxy's HTTPS port (not set up in a new data folder; kept off 443 all the same).
const PROXY_HTTPS_PORT: u16 = 18543;
/// The project's own Nginx.
const BACKEND_PORT: u16 = 18991;
/// The project's php-cgi.
const FASTCGI_PORT: u16 = 19991;
/// The Redis instance.
const REDIS_PORT: u16 = 16391;
/// What the project's page prints.
const PAGE_TEXT: &str = "cli-real page on PHP ";

/// The folder of the test's copy of PenDevo; the app's data folder is inside it.
fn app_root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-cli")
}

/// The folder cargo builds the debug programs into.
fn debug_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .unwrap()
        .join("debug")
}

/// Runs the copied `pendevo-cli.exe` as a terminal would, and closes the PenDevo it opened
/// when dropped: every run is in one job that kills what is left in it, and the app is also
/// ended by its process ID, in case it left the job.
struct Cli {
    exe: PathBuf,
    job: Job,
    /// The opened app's process ID, once known.
    app_pid: Option<u32>,
    runs: AtomicU32,
}

/// What one run printed (stdout and stderr together) and its exit code.
struct Ran {
    code: u32,
    output: String,
}

impl Ran {
    /// Reads the output as the one JSON document of `--json`.
    fn json(&self) -> Value {
        serde_json::from_str(&self.output)
            .unwrap_or_else(|error| panic!("not one JSON document ({error}):\n{}", self.output))
    }
}

impl Cli {
    /// Runs the command in a folder and waits for it.
    ///
    /// * `arguments` - the arguments after the program name.
    /// * `folder` - the current folder.
    ///
    /// Returns the exit code and the output.
    fn run(&self, arguments: &[&str], folder: &Path) -> Ran {
        let run = self.runs.fetch_add(1, Ordering::SeqCst);
        let log = app_root().join(format!("cli-run-{run}.log"));
        let _ = std::fs::remove_file(&log);
        let child = spawn(&SpawnRequest {
            program: self.exe.clone(),
            command_line: CommandLine::Arguments(arguments.iter().map(OsString::from).collect()),
            working_dir: folder.to_path_buf(),
            environment: terminal_environment(),
            output_log: Some(log.clone()),
            job: &self.job,
            window: Window::Hidden,
        })
        .unwrap();
        let code = child
            .wait(Some(Duration::from_secs(300)))
            .unwrap()
            .unwrap_or_else(|| panic!("pendevo {} did not end in 300 s", arguments.join(" ")));
        let output = std::fs::read_to_string(&log).unwrap_or_default();
        println!(
            "> pendevo {} (in {}, exit {code})\n{}",
            arguments.join(" "),
            folder.display(),
            output.trim_end()
        );
        Ran { code, output }
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let pid = self
            .app_pid
            .or_else(|| running_app().map(|hello| hello.pid));
        if let Some(pid) = pid {
            let _ = terminate_process(pid, 1);
            if let Ok(Some(process)) = open_process(pid) {
                let _ = process.wait(Some(Duration::from_secs(10)));
            }
        }
        let _ = self.job.terminate(1);
    }
}

/// The environment of a terminal: the variables Windows programs need, without
/// `PENDEVO_HOME`.
fn terminal_environment() -> Vec<(OsString, OsString)> {
    let mut environment = Vec::new();
    for name in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "ComSpec",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "USERNAME",
        "USERDOMAIN",
        "COMPUTERNAME",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    environment
}

/// Returns the hello of the PenDevo that serves this user's command pipe, if one does.
fn running_app() -> Option<Hello> {
    let pipe = pipe_name().ok()?;
    match connect_to(&pipe).and_then(|mut connection| connection.send(&Request::Hello)) {
        Ok(Answer::Hello(hello)) => Some(hello),
        _ => None,
    }
}

/// Picks a PHP 8.4 build, or the newest PHP build.
///
/// * `bin` - the builds folder.
fn php_build(bin: &Path) -> Option<Build> {
    let series = list_builds(bin, ComponentKind::Php)
        .into_iter()
        .filter(|build| build.manifest.version.starts_with("8.4.") && build.main_file_exists())
        .max_by(|first, second| first.manifest.version.cmp(&second.manifest.version));
    series.or_else(|| newest_build(bin, ComponentKind::Php))
}

/// Makes the test's copy of PenDevo: both programs, a data folder whose `bin` points at the
/// shared builds, settings that keep off the owner's ports, the PHP project and its Redis.
///
/// * `builds_bin` - the shared builds folder.
/// * `php`, `nginx`, `redis` - the builds the project and its instance run.
///
/// Returns the app's folders.
fn make_test_copy(builds_bin: &Path, php: &Build, nginx: &Build, redis: &Build) -> Paths {
    let root = app_root();
    let paths = Paths::at(&root);
    // The junction first, so removing the old copy never reaches the shared builds.
    if paths.bin().exists() {
        std::fs::remove_dir(paths.bin()).unwrap();
    }
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    paths.create_folders().unwrap();
    std::fs::remove_dir(paths.bin()).unwrap();
    create_junction(&paths.bin(), builds_bin).unwrap();
    for program in ["pendevo.exe", "pendevo-cli.exe"] {
        std::fs::copy(debug_folder().join(program), root.join(program)).unwrap();
    }

    let mut settings = Settings::default();
    settings.proxy.port = Port(PROXY_PORT);
    settings.proxy.https_port = Port(PROXY_HTTPS_PORT);
    // As in a new PenDevo: the Web proxy starts when the app opens.
    settings.proxy.start_on_open = true;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.close_action = CloseAction::Quit;
    settings.save(paths.data()).unwrap();

    let instance: Instance = serde_json::from_value(serde_json::json!({
        "name": INSTANCE,
        "engine": "redis",
        "version": redis.manifest.id,
        "port": REDIS_PORT,
    }))
    .unwrap();
    save_instances(paths.data(), &[instance]).unwrap();

    let folder = paths.www().join(PROJECT);
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(
        folder.join("index.php"),
        format!("<?php echo '{PAGE_TEXT}' . PHP_VERSION;\n"),
    )
    .unwrap();
    let project: Project = serde_json::from_value(serde_json::json!({
        "name": PROJECT,
        "folder": folder,
        "domain": format!("{PROJECT}.localhost"),
        "aliases": [],
        "template": "blank",
        "runtime": {
            "kind": "php",
            "php": php.manifest.id,
            "web_server": { "kind": "nginx", "version": nginx.manifest.id },
            "backend_port": BACKEND_PORT,
            "fastcgi_port": FASTCGI_PORT,
            "workers": 1
        },
        "start_with": [INSTANCE]
    }))
    .unwrap();
    pendevo_core::project::save(paths.data(), &project).unwrap();
    paths
}

/// Returns the first target of a start, stop or poweroff answer with this name.
///
/// * `document` - the `--json` document.
/// * `name` - the target's name.
fn target<'a>(document: &'a Value, name: &str) -> &'a Value {
    document["result"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["name"] == name)
        .unwrap_or_else(|| panic!("no target {name} in {document}"))
}

#[test]
#[ignore = "opens a real PenDevo in the tray and runs real servers: run with --ignored"]
fn the_command_opens_pendevo_in_the_tray_and_runs_a_php_project() {
    // Refuse to meet the owner's PenDevo or data.
    assert!(
        std::env::var_os("PENDEVO_HOME").is_none(),
        "PENDEVO_HOME is set: the app would use that data folder. Unset it to run this test."
    );
    let pipe = pipe_name().unwrap();
    match connect_to(&pipe) {
        Err(ClientError::NotRunning) => {}
        _ => panic!(
            "A PenDevo is running. Quit it (tray icon > Quit PenDevo) before running this \
             test: the test opens its own PenDevo, and only one can run."
        ),
    }
    for program in ["pendevo.exe", "pendevo-cli.exe"] {
        assert!(
            debug_folder().join(program).is_file(),
            "{} is missing. Build it first: cargo build -p pendevo -p pendevo-cli",
            debug_folder().join(program).display()
        );
    }
    let builds_bin = Paths::at(&builds_root()).bin();
    let builds = (
        php_build(&builds_bin),
        newest_build(&builds_bin, ComponentKind::Nginx),
        newest_build(&builds_bin, ComponentKind::Composer),
        newest_build(&builds_bin, ComponentKind::Redis),
    );
    let (Some(php), Some(nginx), Some(composer), Some(redis)) = builds else {
        println!(
            "SKIPPED: no PHP, Nginx, Composer or Redis build in {}. Run real_services:: first \
             to install them.",
            builds_bin.display()
        );
        return;
    };
    for port in [
        PROXY_PORT,
        PROXY_HTTPS_PORT,
        BACKEND_PORT,
        FASTCGI_PORT,
        REDIS_PORT,
    ] {
        assert!(is_free(Port(port)), "port {port} is in use; free it first");
    }
    println!(
        "PHP {}, Nginx {}, Composer {}, Redis {}",
        php.manifest.version,
        nginx.manifest.version,
        composer.manifest.version,
        redis.manifest.version
    );

    let paths = make_test_copy(&builds_bin, &php, &nginx, &redis);
    let folder = paths.www().join(PROJECT);
    let inside = folder.join("src");
    let mut cli = Cli {
        exe: app_root().join("pendevo-cli.exe"),
        job: Job::new().unwrap(),
        app_pid: None,
        runs: AtomicU32::new(0),
    };

    // No PenDevo runs: the first command opens it in the tray and waits until it has loaded.
    let started = Instant::now();
    let ran = cli.run(&["list"], &inside);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(
        ran.output.contains("opening it in the tray"),
        "{}",
        ran.output
    );
    assert!(ran.output.contains(PROJECT), "{}", ran.output);
    assert!(ran.output.contains(INSTANCE), "{}", ran.output);
    println!(
        "PenDevo opened and loaded in {:.1} s",
        started.elapsed().as_secs_f32()
    );
    let hello = running_app().expect("the opened PenDevo answers on the pipe");
    cli.app_pid = Some(hello.pid);
    assert!(
        pendevo_core::single_instance::same_folder(&hello.root, &app_root()),
        "the opened PenDevo uses {}, not the test copy",
        hello.root.display()
    );
    assert!(hello.loaded);

    // It stays hidden in the tray, and outlives the command that opened it.
    let window_hidden = wait_until(Duration::from_secs(10), &|| {
        find_app_window(hello.pid, "PenDevo").is_some_and(|window| !window.is_visible())
    });
    assert!(window_hidden, "the opened PenDevo shows no window");

    // version names the running app.
    let ran = cli.run(&["version", "--json"], &inside);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let document = ran.json();
    assert_eq!(document["result"]["app"]["pid"], hello.pid);

    // start, with no name, starts the project of the current folder and its Redis.
    let ran = cli.run(&["start", "--json"], &inside);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let document = ran.json();
    assert_eq!(document["ok"], true);
    assert_eq!(document["command"], "start");
    assert_eq!(document["exit_code"], 0);
    let project = target(&document, PROJECT);
    assert_eq!(project["status"], "running", "{document}");
    let url = project["url"].as_str().unwrap().to_owned();
    assert!(
        url.contains(&format!("{PROJECT}.localhost:{PROXY_PORT}")),
        "{url}"
    );

    // Its URL answers through the Web proxy, and on its own port.
    let host = format!("{PROJECT}.localhost");
    let expected = format!("{PAGE_TEXT}{}", php.manifest.version);
    for port in [PROXY_PORT, BACKEND_PORT] {
        let response =
            http_get(Port(port), &host, "/").unwrap_or_else(|| panic!("no answer on port {port}"));
        assert_eq!(response.status, 200, "{}", response.text);
        assert!(response.text.contains(&expected), "{}", response.text);
    }

    // describe gives the URLs, ports, the PHP build and the linked Redis.
    let ran = cli.run(&["describe", PROJECT, "--json"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    let details = ran.json()["result"].clone();
    assert_eq!(details["status"], "running", "{details}");
    assert!(
        details["urls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value.as_str() == Some(url.as_str())),
        "{details}"
    );
    let ports: Vec<u64> = details["ports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|port| port["port"].as_u64().unwrap())
        .collect();
    assert!(ports.contains(&u64::from(BACKEND_PORT)), "{details}");
    assert!(ports.contains(&u64::from(FASTCGI_PORT)), "{details}");
    let php_use = details["builds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|build| build["component"] == "PHP")
        .unwrap_or_else(|| panic!("no PHP build in {details}"));
    assert_eq!(
        php_use["version"],
        php.manifest.version.as_str(),
        "{details}"
    );
    let linked = &details["databases"][0];
    assert_eq!(linked["instance"], INSTANCE, "{details}");
    assert_eq!(linked["engine"], "Redis", "{details}");
    assert_eq!(linked["port"], REDIS_PORT, "{details}");
    assert_eq!(linked["status"], "running", "{details}");
    assert!(!details["logs"].as_array().unwrap().is_empty(), "{details}");

    // describe as text, from the project folder.
    let ran = cli.run(&["describe"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(ran.output.contains(&url), "{}", ran.output);
    assert!(ran.output.contains(INSTANCE), "{}", ran.output);

    // logs --tail gives the last lines (the page request above wrote some).
    let mut lines = Vec::new();
    let found = wait_until(Duration::from_secs(20), &|| {
        let ran = cli.run(&["logs", "--tail", "5", "--json"], &inside);
        ran.code == 0
            && ran.json()["result"]["lines"]
                .as_array()
                .is_some_and(|lines| !lines.is_empty())
    });
    assert!(found, "logs --tail returned no lines");
    let ran = cli.run(&["logs", PROJECT, "--tail", "5", "--json"], &app_root());
    for line in ran.json()["result"]["lines"].as_array().unwrap() {
        assert!(
            line["source"].is_string() && line["text"].is_string(),
            "{line}"
        );
        lines.push(line.clone());
    }
    assert!(!lines.is_empty() && lines.len() <= 5, "{lines:?}");
    let ran = cli.run(&["logs", "--tail", "3"], &inside);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(!ran.output.trim().is_empty());

    // exec and the shortcuts run the project's PHP and Composer and pass the exit code back.
    let ran = cli.run(&["php", "-v"], &inside);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(
        ran.output
            .contains(&format!("PHP {}", php.manifest.version)),
        "{}",
        ran.output
    );
    let ran = cli.run(&["composer", "-V", "--no-ansi"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(ran.output.contains("Composer version"), "{}", ran.output);
    assert!(
        ran.output
            .contains(&format!("PHP version {}", php.manifest.version)),
        "{}",
        ran.output
    );
    let ran = cli.run(&["exec", "--", "php", "-v"], &inside);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(
        ran.output
            .contains(&format!("PHP {}", php.manifest.version))
    );
    let ran = cli.run(
        &["--project", PROJECT, "php", "-r", "exit(7);"],
        &app_root(),
    );
    assert_eq!(ran.code, 7, "{}", ran.output);

    // A wrong name says so, with exit code 4.
    let ran = cli.run(&["describe", "no-such-project", "--json"], &app_root());
    assert_eq!(ran.code, 4, "{}", ran.output);
    assert_eq!(ran.json()["error"]["kind"], "not_found");
    let ran = cli.run(&["start"], &app_root());
    assert_eq!(ran.code, 4, "{}", ran.output);

    // stop waits until the project has stopped; its Redis keeps running.
    let ran = cli.run(&["stop", PROJECT, "--json"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert_eq!(target(&ran.json(), PROJECT)["status"], "stopped");
    assert!(
        http_get(Port(BACKEND_PORT), &host, "/").is_none(),
        "the project's Nginx still answers after stop"
    );
    let ran = cli.run(&["list", "--json"], &app_root());
    let list = ran.json()["result"].clone();
    let redis_row = list["instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == INSTANCE)
        .unwrap()
        .clone();
    assert_eq!(redis_row["status"], "running", "{list}");

    // poweroff stops everything; PenDevo stays open.
    let ran = cli.run(&["poweroff", "--json"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert_eq!(target(&ran.json(), INSTANCE)["status"], "stopped");
    let ran = cli.run(&["list", "--json"], &app_root());
    let list = ran.json()["result"].clone();
    for row in list["projects"]
        .as_array()
        .unwrap()
        .iter()
        .chain(list["instances"].as_array().unwrap())
    {
        assert_eq!(row["status"], "stopped", "{list}");
    }
    assert!(running_app().is_some(), "PenDevo stays open after poweroff");

    // Close the app this test opened (Drop does it too when a check above fails).
    drop(cli);
    assert!(
        wait_until(Duration::from_secs(10), &|| running_app().is_none()),
        "the test's PenDevo did not close"
    );
}

/// Checks a condition until it holds or the time is up.
///
/// * `timeout` - the longest wait.
/// * `check` - the condition.
///
/// Returns whether it held in time.
fn wait_until(timeout: Duration, check: &dyn Fn() -> bool) -> bool {
    let started = Instant::now();
    loop {
        if check() {
            return true;
        }
        if started.elapsed() > timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}
