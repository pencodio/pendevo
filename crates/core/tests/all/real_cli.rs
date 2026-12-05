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
//! A second test does the same for `pendevo db` (roadmap 22.7) on a MariaDB instance: create
//! with a user, backup, export, import and drop, checked with MariaDB's own client. The two
//! tests take turns, as they share the test's PenDevo.
//!
//! A third test (roadmap 22.8) adds a PHP folder and a Node folder with `pendevo create`
//! (after a `--dry-run`), switches the PHP project between two installed PHP builds with
//! `pendevo config --php` while it runs, and deletes it with `pendevo delete --yes`.
//!
//! A fourth test (roadmap 22.9) sets a Laravel-like repo up from its own files with
//! `pendevo create --write-env` (after a `--dry-run --json`): the MariaDB instance that fits
//! its `docker-compose.yml` is reused, a Redis instance is made, the database is created and
//! `.env` is written from `.env.example`; then `pendevo db create --write-env` keeps
//! `.env.bak`.
//!
//! A fifth test (roadmap 22.10) shares the PHP project on a quick tunnel with `pendevo share
//! --yes`, opens its public URL, and ends the share with `pendevo share --stop`. It needs
//! cloudflared in the shared builds (`real_share::` installs it) and the internet; without
//! either it skips with a message.
//!
//! A sixth test (roadmap 22.11) scaffolds an Astro site with `pendevo npm create astro`
//! (non-interactive flags) on the installed Node.js, adds it with `pendevo create` on a
//! `.test` domain and starts it: `pendevo start` returns only once its URL answers, so the
//! page is fetched through the Web proxy right after. It needs the npm registry; offline it
//! skips with a message.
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
use std::sync::{Mutex, PoisonError};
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
/// The MariaDB instance of the db test.
const MARIADB: &str = "mariadb-cli-real";
/// Its port.
const MARIADB_PORT: u16 = 13391;

/// One test at a time runs the test's PenDevo: both tests use its folder and the user's
/// command pipe.
static ONE_APP: Mutex<()> = Mutex::new(());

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
        self.run_for(arguments, folder, Duration::from_secs(300))
    }

    /// Runs the command in a folder and waits for it as long as given.
    ///
    /// * `arguments` - the arguments after the program name.
    /// * `folder` - the current folder.
    /// * `wait` - how long it may take.
    ///
    /// Returns the exit code and the output.
    fn run_for(&self, arguments: &[&str], folder: &Path, wait: Duration) -> Ran {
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
        let code = child.wait(Some(wait)).unwrap().unwrap_or_else(|| {
            panic!(
                "pendevo {} did not end in {} s",
                arguments.join(" "),
                wait.as_secs()
            )
        });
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

/// Makes an instance on a build.
///
/// * `name` - the instance's name.
/// * `engine` - its engine, as `instances.json` writes it (`redis`, `mariadb`).
/// * `build` - the build it runs.
/// * `port` - its port.
fn instance_on(name: &str, engine: &str, build: &Build, port: u16) -> Instance {
    serde_json::from_value(serde_json::json!({
        "name": name,
        "engine": engine,
        "version": build.manifest.id,
        "port": port,
    }))
    .unwrap()
}

/// Makes the test's copy of PenDevo: both programs, a data folder whose `bin` points at the
/// shared builds, settings that keep off the owner's ports, the PHP project and its
/// instance.
///
/// * `builds_bin` - the shared builds folder.
/// * `php`, `nginx` - the builds the project runs.
/// * `instance` - the instance the project starts with, if any.
///
/// Returns the app's folders.
fn make_test_copy(
    builds_bin: &Path,
    php: &Build,
    nginx: &Build,
    instance: Option<Instance>,
) -> Paths {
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

    let linked: Vec<String> = instance
        .iter()
        .map(|instance| instance.name.clone())
        .collect();
    let instances: Vec<Instance> = instance.into_iter().collect();
    save_instances(paths.data(), &instances).unwrap();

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
        "start_with": linked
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
    let _one_app = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
    refuse_a_running_pendevo();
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

    let redis_instance = instance_on(INSTANCE, "redis", &redis, REDIS_PORT);
    let paths = make_test_copy(&builds_bin, &php, &nginx, Some(redis_instance));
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

/// The Nginx port of the project `pendevo create` adds.
const CREATED_PORT: u16 = 18992;

#[test]
#[ignore = "opens a real PenDevo in the tray and runs a real PHP project: run with --ignored"]
fn create_config_and_delete_work_on_installed_builds() {
    let _one_app = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
    refuse_a_running_pendevo();
    let builds_bin = Paths::at(&builds_root()).bin();
    // Two PHP builds of different versions: the config switch goes from one to the other.
    let mut phps: Vec<Build> = list_builds(&builds_bin, ComponentKind::Php)
        .into_iter()
        .filter(Build::main_file_exists)
        .collect();
    phps.sort_by(|first, second| {
        pendevo_core::catalog::compare_versions(&second.manifest.version, &first.manifest.version)
    });
    phps.dedup_by(|first, second| first.manifest.version == second.manifest.version);
    let nginx = newest_build(&builds_bin, ComponentKind::Nginx);
    let (Some(nginx), [newer, older, ..]) = (nginx, phps.as_slice()) else {
        println!(
            "SKIPPED: this test needs Nginx and two PHP versions in {}. Run real_services:: \
             and real_php_versions:: first to install them.",
            builds_bin.display()
        );
        return;
    };
    let node = newest_build(&builds_bin, ComponentKind::Node);
    println!(
        "PHP {} and {}, Nginx {}",
        older.manifest.version, newer.manifest.version, nginx.manifest.version
    );
    assert!(
        is_free(Port(CREATED_PORT)),
        "port {CREATED_PORT} is in use; free it first"
    );
    let paths = make_test_copy(&builds_bin, older, &nginx, None);
    let mut cli = Cli {
        exe: app_root().join("pendevo-cli.exe"),
        job: Job::new().unwrap(),
        app_pid: None,
        runs: AtomicU32::new(0),
    };

    // A fixture PHP folder: --dry-run names every choice and creates nothing.
    let site = app_root().join("code").join("clisite");
    std::fs::create_dir_all(&site).unwrap();
    std::fs::write(
        site.join("index.php"),
        "<?php echo 'clisite on PHP ' . PHP_VERSION;\n",
    )
    .unwrap();
    let web_server = format!("nginx@{}", nginx.manifest.version);
    let php_line = |build: &Build| {
        let mut parts = build.manifest.version.split('.');
        format!(
            "{}.{}",
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default()
        )
    };
    let port = CREATED_PORT.to_string();
    let create_site = [
        "create",
        "--php",
        older.manifest.version.as_str(),
        "--web-server",
        web_server.as_str(),
        "--port",
        port.as_str(),
    ];
    let mut dry_run: Vec<&str> = create_site.to_vec();
    dry_run.push("--dry-run");
    let ran = cli.run(&dry_run, &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    cli.app_pid = running_app().map(|hello| hello.pid);
    assert!(
        ran.output.contains("Dry run: nothing was created."),
        "{}",
        ran.output
    );
    assert!(ran.output.contains("(--php)"), "{}", ran.output);
    assert!(!ran.output.contains("download"), "{}", ran.output);
    assert!(!paths.data().join("projects").join("clisite.json").exists());

    let mut create: Vec<&str> = create_site.to_vec();
    create.push("--json");
    let ran = cli.run(&create, &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let plan = ran.json()["result"].clone();
    assert_eq!(plan["created"], true, "{plan}");
    assert_eq!(plan["name"]["value"], "clisite", "{plan}");
    let ran = cli.run(&["create", "--dry-run"], &site);
    assert_eq!(ran.code, 1, "the folder is a project now: {}", ran.output);

    // config prints the settings; --php switches a running project at once.
    let ran = cli.run(&["start", "clisite", "--timeout", "300"], &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let page = |expected: &str| {
        let response = http_get(Port(CREATED_PORT), "clisite.localhost", "/")
            .unwrap_or_else(|| panic!("no answer on port {CREATED_PORT}"));
        assert_eq!(response.status, 200, "{}", response.text);
        assert!(
            response
                .text
                .contains(&format!("clisite on PHP {expected}")),
            "{}",
            response.text
        );
    };
    page(&older.manifest.version);
    let ran = cli.run(&["config"], &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(
        ran.output.contains(&older.manifest.version),
        "{}",
        ran.output
    );
    let newer_line = php_line(newer);
    let ran = cli.run(&["config", "--php", newer_line.as_str(), "--json"], &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let config = ran.json()["result"].clone();
    assert_eq!(config["status"], "running", "{config}");
    assert!(
        config["builds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|build| build["version"] == newer.manifest.version.as_str()),
        "{config}"
    );
    page(&newer.manifest.version);
    let ran = cli.run(&["config", "--php", older.manifest.version.as_str()], &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    page(&older.manifest.version);
    let ran = cli.run(&["config", "--php", "99.1"], &site);
    assert_eq!(ran.code, 4, "{}", ran.output);

    // A fixture Node folder, on the installed Node.js.
    if let Some(node) = &node {
        let app = app_root().join("code").join("cliapp");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("package.json"),
            r#"{"name":"cliapp","scripts":{"dev":"node server.js"}}"#,
        )
        .unwrap();
        std::fs::write(app.join("server.js"), "console.log(process.env.PORT);\n").unwrap();
        let js = format!("node@{}", node.manifest.version);
        let ran = cli.run(
            &["create", "--js", js.as_str(), "--dry-run", "--json"],
            &app,
        );
        assert_eq!(ran.code, 0, "{}", ran.output);
        assert_eq!(
            ran.json()["result"]["folder_kind"],
            "node",
            "{}",
            ran.output
        );
        let ran = cli.run(&["create", "--js", js.as_str(), "--json"], &app);
        assert_eq!(ran.code, 0, "{}", ran.output);
        assert_eq!(ran.json()["result"]["created"], true, "{}", ran.output);
        let ran = cli.run(&["delete", "cliapp", "--yes"], &app_root());
        assert_eq!(ran.code, 0, "{}", ran.output);
        assert!(
            app.join("server.js").is_file(),
            "delete keeps the code folder"
        );
    } else {
        println!("No Node.js build: the Node folder part is left out.");
    }

    // delete stops the running project, then removes it; the code stays.
    let ran = cli.run(&["delete", "clisite", "--yes"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(site.join("index.php").is_file());
    assert!(
        http_get(Port(CREATED_PORT), "clisite.localhost", "/").is_none(),
        "the deleted project still answers"
    );
    let ran = cli.run(&["list", "--json"], &app_root());
    let names: Vec<String> = ran.json()["result"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(names, vec![PROJECT.to_owned()], "{}", ran.output);

    let ran = cli.run(&["poweroff"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    drop(cli);
    assert!(
        wait_until(Duration::from_secs(10), &|| running_app().is_none()),
        "the test's PenDevo did not close"
    );
}

/// The backend port of the project the repo test creates.
const REPO_PORT: u16 = 18993;

/// Returns the version line of a build: "11.8" of "11.8.3".
///
/// * `build` - the build.
fn build_line(build: &Build) -> String {
    let parts: Vec<&str> = build.manifest.version.split('.').take(2).collect();
    parts.join(".")
}

/// Reads one key of a `.env` file.
///
/// * `text` - the file's text.
/// * `key` - the key.
fn env_value(text: &str, key: &str) -> Option<String> {
    let start = format!("{key}=");
    text.lines()
        .find_map(|line| line.strip_prefix(&start))
        .map(str::to_owned)
}

#[test]
#[ignore = "opens a real PenDevo in the tray and runs a real MariaDB: run with --ignored"]
fn create_sets_a_laravel_like_repo_up_from_its_own_files() {
    let _one_app = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
    refuse_a_running_pendevo();
    let builds_bin = Paths::at(&builds_root()).bin();
    let builds = (
        php_build(&builds_bin),
        newest_build(&builds_bin, ComponentKind::Nginx),
        newest_build(&builds_bin, ComponentKind::Mariadb),
    );
    let (Some(php), Some(nginx), Some(mariadb)) = builds else {
        println!(
            "SKIPPED: no PHP, Nginx or MariaDB build in {}. Run real_services:: first to \
             install them.",
            builds_bin.display()
        );
        return;
    };
    let redis = newest_build(&builds_bin, ComponentKind::Redis);
    let client = ["mariadb.exe", "mysql.exe"]
        .iter()
        .map(|name| mariadb.folder.join("bin").join(name))
        .find(|path| path.is_file())
        .expect("MariaDB has no client");
    for port in [MARIADB_PORT, REPO_PORT] {
        assert!(is_free(Port(port)), "port {port} is in use; free it first");
    }
    println!(
        "PHP {}, Nginx {}, MariaDB {}, Redis {}",
        php.manifest.version,
        nginx.manifest.version,
        mariadb.manifest.version,
        redis
            .as_ref()
            .map_or("none (the Redis part is left out)", |build| build
                .manifest
                .version
                .as_str())
    );
    let instance = instance_on(MARIADB, "mariadb", &mariadb, MARIADB_PORT);
    let paths = make_test_copy(&builds_bin, &php, &nginx, Some(instance));
    let mut cli = Cli {
        exe: app_root().join("pendevo-cli.exe"),
        job: Job::new().unwrap(),
        app_pid: None,
        runs: AtomicU32::new(0),
    };

    // A Laravel-like repo: the PHP line of the installed build, MySQL in .env.example served
    // by the MariaDB of docker-compose.yml (the test's instance fits it), and Redis.
    let repo = app_root().join("code").join("clirepo");
    std::fs::create_dir_all(repo.join("public")).unwrap();
    let php_range = format!("~{}.0", build_line(&php));
    std::fs::write(
        repo.join("composer.json"),
        format!(
            r#"{{"require":{{"php":"{php_range}","ext-mbstring":"*","ext-pendevo_missing":"*"}}}}"#
        ),
    )
    .unwrap();
    std::fs::write(repo.join("artisan"), "<?php\n").unwrap();
    std::fs::write(
        repo.join("public").join("index.php"),
        "<?php echo 'clirepo';\n",
    )
    .unwrap();
    let redis_line = if redis.is_some() {
        "CACHE_STORE=redis\nREDIS_HOST=127.0.0.1\nREDIS_PASSWORD=null\nREDIS_PORT=6379\n"
    } else {
        ""
    };
    std::fs::write(
        repo.join(".env.example"),
        format!(
            "APP_NAME=clirepo\nAPP_KEY=\n\n# The database: keep this comment\nDB_CONNECTION=mysql\n\
             DB_HOST=127.0.0.1\nDB_PORT=3306\nDB_DATABASE=clirepo_db\nDB_USERNAME=root\n\
             DB_PASSWORD=\n\n{redis_line}MAIL_MAILER=log\nMAIL_HOST=127.0.0.1\n"
        ),
    )
    .unwrap();
    let redis_image = if redis.is_some() {
        "  cache:\n    image: redis:alpine\n"
    } else {
        ""
    };
    std::fs::write(
        repo.join("docker-compose.yml"),
        format!(
            "services:\n  db:\n    image: mariadb:{}\n{redis_image}  search:\n    image: \
             elasticsearch:8.11.0\n",
            build_line(&mariadb)
        ),
    )
    .unwrap();
    let web_server = format!("nginx@{}", nginx.manifest.version);
    let port = REPO_PORT.to_string();
    let create_repo = [
        "create",
        "--web-server",
        web_server.as_str(),
        "--port",
        port.as_str(),
        "--write-env",
    ];

    // --dry-run --json: each choice with where it came from; nothing is made or written.
    let mut dry_run: Vec<&str> = create_repo.to_vec();
    dry_run.extend(["--dry-run", "--json"]);
    let ran = cli.run(&dry_run, &repo);
    assert_eq!(ran.code, 0, "{}", ran.output);
    cli.app_pid = running_app().map(|hello| hello.pid);
    let plan = ran.json()["result"].clone();
    assert_eq!(plan["builds"][0]["component"], "PHP", "{plan}");
    assert_eq!(
        plan["builds"][0]["from"],
        format!("composer.json require {php_range}"),
        "{plan}"
    );
    assert_eq!(plan["builds"][0]["download"], false, "{plan}");
    let services = plan["services"].as_array().unwrap().clone();
    assert_eq!(services[0]["service"], "MariaDB", "{plan}");
    assert_eq!(services[0]["action"], "reuse", "{plan}");
    assert_eq!(services[0]["instance"], MARIADB, "{plan}");
    assert_eq!(services[0]["database"], "clirepo_db", "{plan}");
    if redis.is_some() {
        assert_eq!(services[1]["service"], "Redis", "{plan}");
        assert_eq!(services[1]["action"], "create", "{plan}");
        assert_eq!(services[1]["download"], false, "{plan}");
        assert_eq!(
            services[1]["from"], ".env.example CACHE_STORE=redis",
            "{plan}"
        );
    }
    // MAIL_MAILER=log: mail is left alone, so no Mailpit.
    assert!(
        services
            .iter()
            .all(|service| service["service"] != "Mailpit"),
        "{plan}"
    );
    assert_eq!(plan["env"]["written"], false, "{plan}");
    assert!(!repo.join(".env").exists(), "a dry run writes nothing");
    let text = cli.run(&dry_run[..dry_run.len() - 1], &repo);
    assert_eq!(text.code, 0, "{}", text.output);

    // The create: the MariaDB instance is reused and started, Redis is made, the database
    // is created and .env is written from .env.example.
    let mut create: Vec<&str> = create_repo.to_vec();
    create.extend(["--timeout", "600", "--json"]);
    let ran = cli.run(&create, &repo);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let plan = ran.json()["result"].clone();
    assert_eq!(plan["created"], true, "{plan}");
    // A missing extension and a service PenDevo does not provide are warnings only: the
    // project is created and the command ends with 0.
    let warnings: Vec<String> = plan["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning.as_str().unwrap().to_owned())
        .collect();
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("no extension pendevo_missing")),
        "{plan}"
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.starts_with("Not provided by PenDevo: Elasticsearch")),
        "{plan}"
    );
    assert_eq!(plan["env"]["written"], true, "{plan}");
    assert_eq!(plan["env"]["from_example"], true, "{plan}");
    let start_with: Vec<String> = plan["start_with"]["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(start_with[0], MARIADB, "{plan}");
    let ran = cli.run(&["db", "list", MARIADB, "--json"], &repo);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let databases = ran.json()["result"]["instances"][0]["databases"].clone();
    assert!(
        databases
            .as_array()
            .unwrap()
            .iter()
            .any(|database| database["name"] == "clirepo_db"),
        "{databases}"
    );
    let env = std::fs::read_to_string(repo.join(".env")).unwrap();
    assert!(env.contains("# The database: keep this comment\n"), "{env}");
    assert!(env.starts_with("APP_NAME=clirepo\nAPP_KEY=\n"), "{env}");
    assert_eq!(
        env_value(&env, "DB_CONNECTION").as_deref(),
        Some("mysql"),
        "{env}"
    );
    assert_eq!(
        env_value(&env, "DB_PORT"),
        Some(MARIADB_PORT.to_string()),
        "{env}"
    );
    assert_eq!(
        env_value(&env, "DB_DATABASE").as_deref(),
        Some("clirepo_db")
    );
    assert_eq!(
        env_value(&env, "MAIL_MAILER").as_deref(),
        Some("log"),
        "{env}"
    );
    let user = env_value(&env, "DB_USERNAME").unwrap();
    let password = env_value(&env, "DB_PASSWORD").unwrap();
    assert_eq!(user, "root", "{env}");
    let answer = mariadb_sql(&client, &user, &password, "clirepo_db", "SELECT 41 + 1;");
    assert!(answer.contains("42"), "{answer}");
    if redis.is_some() {
        let redis_instance = &start_with[1];
        let ran = cli.run(&["list", "--json"], &repo);
        let instances = ran.json()["result"]["instances"].clone();
        let made = instances
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == redis_instance.as_str())
            .unwrap_or_else(|| panic!("no {redis_instance} in {instances}"))
            .clone();
        assert_eq!(made["status"], "running", "{made}");
        let port = made["port"].as_u64().unwrap().to_string();
        assert_eq!(env_value(&env, "REDIS_PORT"), Some(port), "{env}");
    }

    // db create --write-env in the project folder: the project's only database instance,
    // and the old .env kept as .env.bak.
    let ran = cli.run(
        &["db", "create", "clirepo_more", "--write-env", "--json"],
        &repo,
    );
    assert_eq!(ran.code, 0, "{}", ran.output);
    let created = ran.json()["result"].clone();
    assert_eq!(created["instance"], MARIADB, "{created}");
    assert_eq!(created["env"]["written"], true, "{created}");
    let env = std::fs::read_to_string(repo.join(".env")).unwrap();
    assert_eq!(
        env_value(&env, "DB_DATABASE").as_deref(),
        Some("clirepo_more")
    );
    let backup = std::fs::read_to_string(repo.join(".env.bak")).unwrap();
    assert_eq!(
        env_value(&backup, "DB_DATABASE").as_deref(),
        Some("clirepo_db")
    );

    // The folder is a project now; delete it and stop everything.
    let ran = cli.run(&["create", "--dry-run"], &repo);
    assert_eq!(ran.code, 1, "{}", ran.output);
    let ran = cli.run(&["delete", "clirepo", "--yes"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    let ran = cli.run(&["poweroff"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    let _ = &paths;
    drop(cli);
    assert!(
        wait_until(Duration::from_secs(10), &|| running_app().is_none()),
        "the test's PenDevo did not close"
    );
}

/// Returns whether Cloudflare's quick tunnel service answers, so a test offline skips.
fn quick_tunnels_reachable() -> bool {
    let output = std::process::Command::new("curl.exe")
        .args([
            "-s",
            "-o",
            "NUL",
            "--max-time",
            "10",
            "-w",
            "%{http_code}",
            "https://api.trycloudflare.com/",
        ])
        .output();
    match output {
        Ok(output) => {
            let code = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            !code.is_empty() && code != "000"
        }
        Err(_) => false,
    }
}

/// Fetches a public address until it answers 200, as a visitor would.
///
/// * `url` - the address.
///
/// Returns the body, or `None` when it did not answer 200 within 90 s.
fn fetch_public(url: &str) -> Option<String> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(90) {
        let output = std::process::Command::new("curl.exe")
            .args(["-s", "--max-time", "15", "-w", "\n%{http_code}", url])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if let Some(body) = text.trim_end().strip_suffix("200") {
            return Some(body.trim_end().to_owned());
        }
        std::thread::sleep(Duration::from_secs(3));
    }
    None
}

#[test]
#[ignore = "opens a real PenDevo in the tray and a real quick tunnel on trycloudflare.com"]
fn share_gives_a_public_url_and_stop_ends_it() {
    let _one_app = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
    refuse_a_running_pendevo();
    let builds_bin = Paths::at(&builds_root()).bin();
    let builds = (
        php_build(&builds_bin),
        newest_build(&builds_bin, ComponentKind::Nginx),
        newest_build(&builds_bin, ComponentKind::Cloudflared),
    );
    let (Some(php), Some(nginx), Some(_cloudflared)) = builds else {
        println!(
            "SKIPPED: no PHP, Nginx or cloudflared build in {}. Run real_services:: and \
             real_share:: first to install them.",
            builds_bin.display()
        );
        return;
    };
    if !quick_tunnels_reachable() {
        println!("SKIPPED: https://api.trycloudflare.com cannot be reached (offline?).");
        return;
    }
    for port in [PROXY_PORT, PROXY_HTTPS_PORT, BACKEND_PORT, FASTCGI_PORT] {
        assert!(is_free(Port(port)), "port {port} is in use; free it first");
    }
    let paths = make_test_copy(&builds_bin, &php, &nginx, None);
    let folder = paths.www().join(PROJECT);
    let mut cli = Cli {
        exe: app_root().join("pendevo-cli.exe"),
        job: Job::new().unwrap(),
        app_pid: None,
        runs: AtomicU32::new(0),
    };
    let ran = cli.run(&["start", "--json"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    cli.app_pid = running_app().map(|hello| hello.pid);

    // Without --yes nothing is shared.
    let ran = cli.run(&["share", "--json"], &folder);
    assert_eq!(ran.code, 2, "{}", ran.output);
    assert_eq!(ran.json()["error"]["kind"], "usage");
    let ran = cli.run(&["list", "--json"], &folder);
    assert_eq!(
        ran.json()["result"]["projects"][0]["share_url"],
        Value::Null
    );

    // With --yes: a quick tunnel, and the URL answers with the project's page.
    let ran = cli.run(&["share", "--yes", "--json"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let shared = ran.json()["result"].clone();
    assert_eq!(shared["kind"], "quick", "{shared}");
    assert_eq!(shared["already_shared"], false, "{shared}");
    assert_eq!(
        shared["stop"],
        format!("pendevo share --stop {PROJECT}"),
        "{shared}"
    );
    let url = shared["url"].as_str().unwrap().to_owned();
    assert!(
        url.starts_with("https://") && url.ends_with(".trycloudflare.com"),
        "{shared}"
    );
    let body = fetch_public(&url).unwrap_or_else(|| panic!("{url} did not answer 200"));
    assert!(body.contains(PAGE_TEXT), "{body}");

    // list and describe give the public URL; a second share keeps it.
    let ran = cli.run(&["list", "--json"], &folder);
    assert_eq!(
        ran.json()["result"]["projects"][0]["share_url"],
        url.as_str()
    );
    let ran = cli.run(&["list"], &folder);
    assert!(ran.output.contains("SHARED AT"), "{}", ran.output);
    let ran = cli.run(&["describe", "--json"], &folder);
    assert_eq!(ran.json()["result"]["share_url"], url.as_str());
    let ran = cli.run(&["share", PROJECT, "--yes", "--json"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert_eq!(ran.json()["result"]["already_shared"], true);
    assert_eq!(ran.json()["result"]["url"], url.as_str());

    // --stop ends it, without --yes.
    let ran = cli.run(&["share", "--stop", "--json"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert_eq!(ran.json()["result"]["was_shared"], true);
    let ran = cli.run(&["list", "--json"], &folder);
    assert_eq!(
        ran.json()["result"]["projects"][0]["share_url"],
        Value::Null
    );

    let ran = cli.run(&["poweroff"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    drop(cli);
    assert!(
        wait_until(Duration::from_secs(10), &|| running_app().is_none()),
        "the test's PenDevo did not close"
    );
}

/// The Astro site's own port (its dev server).
const ASTRO_PORT: u16 = 18995;

/// Returns whether the npm registry answers, so a test offline skips.
fn npm_registry_reachable() -> bool {
    let output = std::process::Command::new("curl.exe")
        .args([
            "-s",
            "-o",
            "NUL",
            "--max-time",
            "10",
            "-w",
            "%{http_code}",
            "https://registry.npmjs.org/create-astro",
        ])
        .output();
    match output {
        Ok(output) => String::from_utf8_lossy(&output.stdout).trim() == "200",
        Err(_) => false,
    }
}

/// Picks the Node.js build for the Astro site: the newest 24.x or 22.x (LTS lines Astro
/// supports), else the newest build.
///
/// * `bin` - the builds folder.
fn astro_node(bin: &Path) -> Option<Build> {
    let lts = list_builds(bin, ComponentKind::Node)
        .into_iter()
        .filter(|build| {
            build.main_file_exists()
                && (build.manifest.version.starts_with("24.")
                    || build.manifest.version.starts_with("22."))
        })
        .max_by(|first, second| {
            pendevo_core::catalog::compare_versions(
                &first.manifest.version,
                &second.manifest.version,
            )
        });
    lts.or_else(|| newest_build(bin, ComponentKind::Node))
}

#[test]
#[ignore = "opens a real PenDevo in the tray and downloads an Astro site from npm"]
fn an_astro_site_scaffolded_with_npm_answers_once_start_returns() {
    let _one_app = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
    refuse_a_running_pendevo();
    let builds_bin = Paths::at(&builds_root()).bin();
    let builds = (
        php_build(&builds_bin),
        newest_build(&builds_bin, ComponentKind::Nginx),
        astro_node(&builds_bin),
    );
    let (Some(php), Some(nginx), Some(node)) = builds else {
        println!(
            "SKIPPED: no PHP, Nginx or Node.js build in {}. Run real_services:: and \
             real_templates:: first to install them.",
            builds_bin.display()
        );
        return;
    };
    if !npm_registry_reachable() {
        println!("SKIPPED: https://registry.npmjs.org cannot be reached (offline?).");
        return;
    }
    for port in [PROXY_PORT, PROXY_HTTPS_PORT, ASTRO_PORT] {
        assert!(is_free(Port(port)), "port {port} is in use; free it first");
    }
    println!("Node.js {}", node.manifest.version);
    let paths = make_test_copy(&builds_bin, &php, &nginx, None);
    // New projects get .test names, served by PenDevo's own DNS server; the test reaches
    // them through the Web proxy's port with the name in the Host header.
    let mut settings = Settings::load(paths.data()).unwrap();
    settings.proxy.domain_suffix = "test".to_owned();
    settings.save(paths.data()).unwrap();
    let mut cli = Cli {
        exe: app_root().join("pendevo-cli.exe"),
        job: Job::new().unwrap(),
        app_pid: None,
        runs: AtomicU32::new(0),
    };

    // Scaffold with the framework's own tool, through pendevo, without questions.
    let code = app_root().join("code");
    std::fs::create_dir_all(&code).unwrap();
    let node_version = node.manifest.version.as_str();
    let ran = cli.run_for(
        &[
            "--node",
            node_version,
            "npm",
            "create",
            "--yes",
            "astro@latest",
            "astrocli",
            "--",
            "--template",
            "minimal",
            "--install",
            "--no-git",
            "--skip-houston",
            "--yes",
        ],
        &code,
        Duration::from_secs(900),
    );
    assert_eq!(ran.code, 0, "{}", ran.output);
    let site = code.join("astrocli");
    assert!(site.join("package.json").is_file(), "{}", ran.output);
    assert!(site.join("node_modules").is_dir(), "{}", ran.output);

    // create reads the folder: a Node.js app with Astro's dev script.
    let js = format!("node@{node_version}");
    let port = ASTRO_PORT.to_string();
    let create_site = ["create", "--js", js.as_str(), "--port", port.as_str()];
    let mut dry_run: Vec<&str> = create_site.to_vec();
    dry_run.extend(["--dry-run", "--json"]);
    let ran = cli.run(&dry_run, &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    cli.app_pid = running_app().map(|hello| hello.pid);
    let plan = ran.json()["result"].clone();
    assert_eq!(plan["folder_kind"], "node", "{plan}");
    assert_eq!(plan["framework"], "Astro", "{plan}");
    let mut create: Vec<&str> = create_site.to_vec();
    create.push("--json");
    let ran = cli.run(&create, &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let plan = ran.json()["result"].clone();
    assert_eq!(plan["created"], true, "{plan}");
    assert_eq!(plan["domain"]["value"], "astrocli.test", "{plan}");

    // start returns once the URL answers: the page is there at once, with no retries.
    let ran = cli.run(&["start", "--timeout", "300", "--json"], &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let started = ran.json();
    let astro = target(&started, "astrocli");
    assert_eq!(astro["ok"], true, "{started}");
    assert_eq!(
        astro["url"],
        format!("http://astrocli.test:{PROXY_PORT}/"),
        "{started}"
    );
    let response = http_get(Port(PROXY_PORT), "astrocli.test", "/")
        .expect("the Web proxy gives no answer for astrocli.test");
    assert_eq!(response.status, 200, "{}", response.text);
    assert!(response.text.contains("Astro"), "{}", response.text);

    let ran = cli.run(&["stop"], &site);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let ran = cli.run(&["delete", "astrocli", "--yes"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(site.join("package.json").is_file(), "delete keeps the code");
    let ran = cli.run(&["poweroff"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    drop(cli);
    assert!(
        wait_until(Duration::from_secs(10), &|| running_app().is_none()),
        "the test's PenDevo did not close"
    );
}

/// Stops the test when it would meet the owner's PenDevo or data: `PENDEVO_HOME` is set, a
/// PenDevo runs, or the debug programs are not built.
fn refuse_a_running_pendevo() {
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
}

/// Runs a program of a build and waits for it.
///
/// * `program` - the program.
/// * `arguments` - its arguments.
///
/// Returns its exit code and output (stdout and stderr together).
fn run_program(program: &Path, arguments: &[&str]) -> (u32, String) {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let run = RUNS.fetch_add(1, Ordering::SeqCst);
    let log = app_root().join(format!("program-run-{run}.log"));
    let _ = std::fs::remove_file(&log);
    let job = Job::new().unwrap();
    let child = spawn(&SpawnRequest {
        program: program.to_path_buf(),
        command_line: CommandLine::Arguments(arguments.iter().map(OsString::from).collect()),
        working_dir: app_root(),
        environment: terminal_environment(),
        output_log: Some(log.clone()),
        job: &job,
        window: Window::Hidden,
    })
    .unwrap();
    let code = child
        .wait(Some(Duration::from_secs(60)))
        .unwrap()
        .unwrap_or_else(|| panic!("{} did not end in 60 s", program.display()));
    (code, std::fs::read_to_string(&log).unwrap_or_default())
}

/// Runs SQL in a MariaDB database as a user, with MariaDB's own client.
///
/// * `client` - `mariadb.exe` of the instance's build.
/// * `user` - the user.
/// * `password` - its password.
/// * `database` - the database.
/// * `sql` - the statements.
///
/// Returns the client's output; panics when it fails.
fn mariadb_sql(client: &Path, user: &str, password: &str, database: &str, sql: &str) -> String {
    let port = MARIADB_PORT.to_string();
    let password = format!("--password={password}");
    let (code, output) = run_program(
        client,
        &[
            "--host=127.0.0.1",
            "--port",
            &port,
            "--user",
            user,
            &password,
            "--batch",
            "--skip-column-names",
            "--execute",
            sql,
            database,
        ],
    );
    assert_eq!(code, 0, "{sql}: {output}");
    output
}

#[test]
#[ignore = "opens a real PenDevo in the tray and runs a real MariaDB: run with --ignored"]
fn the_db_commands_create_back_up_export_import_and_drop_a_database() {
    let _one_app = ONE_APP.lock().unwrap_or_else(PoisonError::into_inner);
    refuse_a_running_pendevo();
    let builds_bin = Paths::at(&builds_root()).bin();
    let builds = (
        php_build(&builds_bin),
        newest_build(&builds_bin, ComponentKind::Nginx),
        newest_build(&builds_bin, ComponentKind::Mariadb),
    );
    let (Some(php), Some(nginx), Some(mariadb)) = builds else {
        println!(
            "SKIPPED: no PHP, Nginx or MariaDB build in {}. Run real_services:: first to \
             install them.",
            builds_bin.display()
        );
        return;
    };
    let client = ["mariadb.exe", "mysql.exe"]
        .iter()
        .map(|name| mariadb.folder.join("bin").join(name))
        .find(|path| path.is_file());
    let Some(client) = client else {
        println!(
            "SKIPPED: MariaDB {} has no client in {}.",
            mariadb.manifest.version,
            mariadb.folder.join("bin").display()
        );
        return;
    };
    assert!(
        is_free(Port(MARIADB_PORT)),
        "port {MARIADB_PORT} is in use; free it first"
    );
    println!("MariaDB {}", mariadb.manifest.version);
    let instance = instance_on(MARIADB, "mariadb", &mariadb, MARIADB_PORT);
    let paths = make_test_copy(&builds_bin, &php, &nginx, Some(instance));
    let folder = paths.www().join(PROJECT);
    let mut cli = Cli {
        exe: app_root().join("pendevo-cli.exe"),
        job: Job::new().unwrap(),
        app_pid: None,
        runs: AtomicU32::new(0),
    };

    // A stopped instance is listed with how to start it; the first command opens PenDevo.
    let ran = cli.run(&["db", "list"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(
        ran.output
            .contains(&format!("Run `pendevo start {MARIADB}`")),
        "{}",
        ran.output
    );
    cli.app_pid = running_app().map(|hello| hello.pid);
    let ran = cli.run(&["start", MARIADB, "--timeout", "300"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);

    // create in the project folder: its only database instance, a user with a password
    // made for it, and the .env lines of Copy .env.
    let ran = cli.run(
        &["db", "create", "clidb", "--user", "cliuser", "--json"],
        &folder,
    );
    assert_eq!(ran.code, 0, "{}", ran.output);
    let created = ran.json()["result"].clone();
    assert_eq!(created["instance"], MARIADB, "{created}");
    assert_eq!(created["port"], MARIADB_PORT, "{created}");
    assert_eq!(created["database"], "clidb", "{created}");
    assert_eq!(created["user"], "cliuser", "{created}");
    let password = created["password"].as_str().unwrap().to_owned();
    assert!(password.len() >= 16, "{created}");
    let env = created["env_lines"].as_str().unwrap();
    assert!(
        env.starts_with(&format!(
            "DB_HOST=127.0.0.1\nDB_PORT={MARIADB_PORT}\nDB_USER=cliuser\nDB_PASSWORD={password}\nDB_NAME=clidb\n"
        )),
        "{env}"
    );
    // The login works, and the user can fill the database.
    mariadb_sql(
        &client,
        "cliuser",
        &password,
        "clidb",
        "CREATE TABLE items (id INT PRIMARY KEY); INSERT INTO items VALUES (42);",
    );
    let ran = cli.run(&["db", "create", "clidb", "--instance", MARIADB], &folder);
    assert_eq!(ran.code, 1, "{}", ran.output);
    assert!(ran.output.contains("already exists"), "{}", ran.output);

    let ran = cli.run(&["db", "list", MARIADB, "--json"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    let listed = ran.json()["result"]["instances"][0]["databases"].clone();
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|database| database["name"] == "clidb"),
        "{listed}"
    );

    // backup prints the backup file.
    let ran = cli.run(&["db", "backup", "clidb", "--json"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let backup = PathBuf::from(ran.json()["result"]["backup"].as_str().unwrap());
    assert!(backup.is_file(), "{}", backup.display());
    assert!(backup.starts_with(paths.backups()), "{}", backup.display());

    // export writes a backup to a file of the user's; a wrong name or a file that is there
    // already is refused.
    let exported = app_root().join("clidb-export.sql.gz");
    let _ = std::fs::remove_file(&exported);
    let ran = cli.run(
        &["db", "export", "clidb", "clidb-export.sql.gz"],
        &app_root().join("www"),
    );
    assert_eq!(
        ran.code, 4,
        "outside the project the instance must be named: {}",
        ran.output
    );
    let ran = cli.run(
        &[
            "db",
            "export",
            "clidb",
            "clidb-export.sql.gz",
            "--instance",
            MARIADB,
            "--json",
        ],
        &app_root(),
    );
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(exported.is_file());
    assert_eq!(ran.json()["result"]["file"], exported.display().to_string());
    let file = exported.display().to_string();
    let ran = cli.run(&["db", "export", "clidb", &file], &folder);
    assert_eq!(ran.code, 1, "{}", ran.output);
    assert!(ran.output.contains("exists already"), "{}", ran.output);
    let ran = cli.run(&["db", "export", "clidb", "clidb.sql"], &folder);
    assert_eq!(ran.code, 1, "{}", ran.output);
    assert!(ran.output.contains(".sql.gz"), "{}", ran.output);

    // import brings the exported rows back, after a backup made first.
    mariadb_sql(&client, "cliuser", &password, "clidb", "DELETE FROM items;");
    let ran = cli.run(
        &[
            "db",
            "import",
            "clidb",
            &file,
            "--drop-tables",
            "--yes",
            "--json",
        ],
        &folder,
    );
    assert_eq!(ran.code, 0, "{}", ran.output);
    let imported = ran.json()["result"].clone();
    let before_import = PathBuf::from(imported["backup"].as_str().unwrap());
    assert!(before_import.is_file(), "{imported}");
    let rows = mariadb_sql(
        &client,
        "cliuser",
        &password,
        "clidb",
        "SELECT id FROM items;",
    );
    assert_eq!(rows.trim(), "42", "{rows}");

    restore_keeps_the_database_safe(&cli, &client, &password, &folder, &backup);

    // drop needs --yes, and backs the database up first.
    let ran = cli.run(&["db", "drop", "clidb"], &folder);
    assert_eq!(ran.code, 2, "{}", ran.output);
    let ran = cli.run(&["db", "drop", "clidb", "--yes", "--json"], &folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let dropped = ran.json()["result"].clone();
    let before_drop = PathBuf::from(dropped["backup"].as_str().unwrap());
    assert!(before_drop.is_file(), "{dropped}");
    assert_ne!(before_drop, backup);
    assert_eq!(
        dropped["undo"][0],
        format!("pendevo db create clidb --instance {MARIADB}"),
        "{dropped}"
    );
    let ran = cli.run(&["db", "list", MARIADB, "--json"], &app_root());
    let listed = ran.json()["result"]["instances"][0]["databases"].clone();
    assert!(
        !listed
            .as_array()
            .unwrap()
            .iter()
            .any(|database| database["name"] == "clidb"),
        "{listed}"
    );
    let ran = cli.run(&["db", "backup", "clidb"], &folder);
    assert_eq!(ran.code, 4, "{}", ran.output);

    let ran = cli.run(&["poweroff"], &app_root());
    assert_eq!(ran.code, 0, "{}", ran.output);
    drop(cli);
    assert!(
        wait_until(Duration::from_secs(10), &|| running_app().is_none()),
        "the test's PenDevo did not close"
    );
}

/// The ids in `clidb.items`, in order, joined with commas.
///
/// * `client` - MariaDB's client.
/// * `password` - cliuser's password.
fn item_ids(client: &Path, password: &str) -> String {
    mariadb_sql(
        client,
        "cliuser",
        password,
        "clidb",
        "SELECT GROUP_CONCAT(id ORDER BY id) FROM items;",
    )
    .trim()
    .to_owned()
}

/// Writes a gzip file.
///
/// * `path` - the file.
/// * `text` - what it holds before compression.
fn write_gzip(path: &Path, text: &str) {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(text.as_bytes()).unwrap();
    std::fs::write(path, encoder.finish().unwrap()).unwrap();
}

/// Roadmap 22.7a on the real MariaDB: `db backups` lists the backups with their kind, `db
/// restore` by file name and with `--latest` brings rows back and names the backup made first
/// and the undo command, a corrupt file is refused with the database untouched, a dump that
/// fails part way is stopped by the trial load, and with `--quick` the failed load is rolled
/// back from the backup made first.
///
/// * `cli` - the command.
/// * `client` - MariaDB's client.
/// * `password` - cliuser's password (clidb holds the row 42).
/// * `folder` - the project folder, whose only database instance is the MariaDB.
/// * `manual` - a manual backup of clidb holding the row 42.
fn restore_keeps_the_database_safe(
    cli: &Cli,
    client: &Path,
    password: &str,
    folder: &Path,
    manual: &Path,
) {
    mariadb_sql(
        client,
        "cliuser",
        password,
        "clidb",
        "INSERT INTO items VALUES (43);",
    );
    assert_eq!(item_ids(client, password), "42,43");

    let ran = cli.run(&["db", "backups", "clidb", "--json"], folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let listed = ran.json()["result"]["backups"].clone();
    let kinds: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|backup| backup["kind"].as_str().unwrap_or("-"))
        .collect();
    assert!(kinds.contains(&"manual"), "{listed}");
    assert!(kinds.contains(&"before_import"), "{listed}");

    // A restore needs --yes.
    let manual_name = manual.file_name().unwrap().to_str().unwrap();
    let ran = cli.run(&["db", "restore", "clidb", manual_name], folder);
    assert_eq!(ran.code, 2, "{}", ran.output);

    // By file name: the rows of the manual backup come back; the backup made first and the
    // undo command are named.
    let ran = cli.run(
        &["db", "restore", "clidb", manual_name, "--yes", "--json"],
        folder,
    );
    assert_eq!(ran.code, 0, "{}", ran.output);
    let restored = ran.json()["result"].clone();
    let before_restore = PathBuf::from(restored["backup"].as_str().unwrap());
    let before_name = before_restore
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(before_name.contains("-before-restore"), "{restored}");
    assert_eq!(
        restored["undo"][0],
        format!("pendevo db restore clidb {before_name} --yes --instance {MARIADB}"),
        "{restored}"
    );
    assert_eq!(item_ids(client, password), "42");
    println!("restore by name: {}", restored["message"]);

    // --latest is the backup made before that restore: the undo.
    let ran = cli.run(&["db", "restore", "clidb", "--latest", "--yes"], folder);
    assert_eq!(ran.code, 0, "{}", ran.output);
    assert!(
        ran.output.contains("To undo: pendevo db restore clidb"),
        "{}",
        ran.output
    );
    assert_eq!(item_ids(client, password), "42,43");
    println!("restore --latest:\n{}", ran.output);

    let count_backups = || {
        let ran = cli.run(&["db", "backups", "clidb", "--json"], folder);
        ran.json()["result"]["backups"].as_array().unwrap().len()
    };
    let backups_before = count_backups();

    // A gzip cut in half is refused before anything is changed.
    let whole = std::fs::read(manual).unwrap();
    let corrupt = app_root().join("clidb-corrupt.sql.gz");
    std::fs::write(&corrupt, &whole[..whole.len() / 2]).unwrap();
    let corrupt_text = corrupt.display().to_string();
    let ran = cli.run(&["db", "restore", "clidb", &corrupt_text, "--yes"], folder);
    assert_eq!(ran.code, 1, "{}", ran.output);
    assert!(
        ran.output.contains("is not a whole gzip file"),
        "{}",
        ran.output
    );
    assert!(ran.output.contains("Nothing was changed"), "{}", ran.output);
    println!("corrupt file:\n{}", ran.output);
    assert_eq!(item_ids(client, password), "42,43");
    assert_eq!(
        count_backups(),
        backups_before,
        "no backup is made for a refused file"
    );

    // A dump that fails part way: the trial load stops it before clidb is touched.
    let failing = app_root().join("clidb-failing.sql.gz");
    write_gzip(
        &failing,
        "-- MariaDB dump 10.19  Distrib 11.8.2-MariaDB, for Win64 (AMD64)\n\
         CREATE TABLE items (id INT PRIMARY KEY);\n\
         INSERT INTO items VALUES (7);\n\
         INSERT INTO no_such_table VALUES (1);\n",
    );
    let failing_text = failing.display().to_string();
    let ran = cli.run(&["db", "restore", "clidb", &failing_text, "--yes"], folder);
    assert_eq!(ran.code, 1, "{}", ran.output);
    assert!(
        ran.output.contains("The trial load failed"),
        "{}",
        ran.output
    );
    println!("trial load:\n{}", ran.output);
    assert_eq!(item_ids(client, password), "42,43");

    // With --quick the load into clidb itself fails, and the backup made first is put back.
    let ran = cli.run(
        &["db", "restore", "clidb", &failing_text, "--yes", "--quick"],
        folder,
    );
    assert_eq!(ran.code, 1, "{}", ran.output);
    assert!(
        ran.output
            .contains("PenDevo put the backup made first back"),
        "{}",
        ran.output
    );
    println!("rolled back:\n{}", ran.output);
    assert_eq!(item_ids(client, password), "42,43");

    // The trial databases are gone.
    let ran = cli.run(&["db", "list", MARIADB, "--json"], folder);
    assert!(!ran.output.contains("__restore_check"), "{}", ran.output);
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
