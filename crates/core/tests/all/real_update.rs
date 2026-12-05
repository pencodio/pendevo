//! Roadmap 27.3 for real: `pendevo update --yes` replaces a running PenDevo with a newer
//! build and restarts it, and goes back by itself when the new build does not start.
//!
//! Two builds of both programs with the `release-test` feature are needed: the "old" one at
//! the workspace's version and a "new" one that calls itself 9.9.9. The test copies the old
//! one into `target\\tmp\\real-update` (its data folder is next to it, never the owner's),
//! zips the new one with a `pendevo-manifest.json` as a release would, and serves both from
//! a local fake of GitHub (`release-test-server.txt` next to the exe points the
//! `release-test` build at it; plain HTTP is allowed only to 127.0.0.1 in those builds).
//!
//! 1. Rollback: `release-test-crash.txt` makes 9.9.9 end at start. `pendevo update --check`
//!    finds 9.9.9, `pendevo update` without `--yes` changes nothing (exit code 2), and
//!    `pendevo update --yes` ends with exit code 1, error kind `rolled_back`: the old files are
//!    back, the old version runs again and says why.
//! 2. Update: without the crash file, `pendevo update --yes` ends with 9.9.9 running, the
//!    `.old` files are deleted, and `pendevo version` names 9.9.9.
//!
//! When a Redis build is in the shared builds (`real_services::` installs one), a Redis
//! instance runs before each update and must run again after it.
//!
//! The command pipe and the single-instance lock are the real ones, so the test refuses to run
//! while a PenDevo is open; the PenDevo it opened is ended by its process ID at the end.
//!
//! Build both, then run (PowerShell):
//! `cargo build -p pendevo -p pendevo-cli --features pendevo/release-test --target-dir target\\release-test\\old`,
//! `$env:PENDEVO_TEST_VERSION="9.9.9"; cargo build -p pendevo -p pendevo-cli --features pendevo/release-test --target-dir target\\release-test\\new`,
//! `cargo test -p pendevo-core --test all real_update:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use pendevo_core::builds::newest_build;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::command_pipe::client::{ClientError, connect_to};
use pendevo_core::command_pipe::pipe_name;
use pendevo_core::command_pipe::protocol::{Answer, Hello, Request};
use pendevo_core::databases::instance::{Instance, save_instances};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{
    CommandLine, Job, SpawnRequest, Window, create_junction, open_process, spawn, terminate_process,
};
use pendevo_core::ports::{Port, is_free};
use pendevo_core::settings::{CloseAction, Settings};
use serde_json::Value;
use sha2::Digest;

use crate::common::root as builds_root;

/// The version the new build calls itself.
const NEW_VERSION: &str = "9.9.9";
/// The Redis instance that must run again after each update.
const INSTANCE: &str = "redis-update-real";
/// Its port.
const REDIS_PORT: u16 = 16491;
/// The Web proxy's ports in the test data folder (the proxy is not started).
const PROXY_PORT: u16 = 18280;
const PROXY_HTTPS_PORT: u16 = 18643;

/// The folder of the test's copy of PenDevo.
fn app_root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-update")
}

/// The folder the `release-test` builds are in: `target\\release-test\\<which>\\debug`.
///
/// * `which` - `old` or `new`.
fn build_folder(which: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .unwrap()
        .join("release-test")
        .join(which)
        .join("debug")
}

/// Runs the copied `pendevo-cli.exe` as a terminal would; ends the PenDevo that runs when
/// dropped.
struct Cli {
    exe: PathBuf,
    job: Job,
    runs: AtomicU32,
}

/// What one run printed and its exit code.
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
    /// Runs the command in the app's folder and waits for it.
    ///
    /// * `arguments` - the arguments after the program name.
    ///
    /// Returns the exit code and the output.
    fn run(&self, arguments: &[&str]) -> Ran {
        let run = self.runs.fetch_add(1, Ordering::SeqCst);
        let log = app_root().join(format!("cli-run-{run}.log"));
        let _ = std::fs::remove_file(&log);
        let child = spawn(&SpawnRequest {
            program: self.exe.clone(),
            command_line: CommandLine::Arguments(arguments.iter().map(OsString::from).collect()),
            working_dir: app_root(),
            environment: terminal_environment(),
            output_log: Some(log.clone()),
            job: &self.job,
            window: Window::Hidden,
        })
        .unwrap();
        let wait = Duration::from_secs(600);
        let code = child.wait(Some(wait)).unwrap().unwrap_or_else(|| {
            panic!(
                "pendevo {} did not end in {} s",
                arguments.join(" "),
                wait.as_secs()
            )
        });
        let output = std::fs::read_to_string(&log).unwrap_or_default();
        println!(
            "> pendevo {} (exit {code})\n{}",
            arguments.join(" "),
            output.trim_end()
        );
        Ran { code, output }
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        if let Some(hello) = running_app() {
            let _ = terminate_process(hello.pid, 1);
            if let Ok(Some(process)) = open_process(hello.pid) {
                let _ = process.wait(Some(Duration::from_secs(10)));
            }
        }
        let _ = self.job.terminate(1);
    }
}

/// The environment of a terminal, without `PENDEVO_HOME`.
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

/// Returns the status of an instance as `pendevo list` has it, from the running PenDevo.
///
/// * `name` - the instance.
fn instance_status(name: &str) -> Option<String> {
    let pipe = pipe_name().ok()?;
    match connect_to(&pipe).and_then(|mut connection| connection.send(&Request::List)) {
        Ok(Answer::List(list)) => list
            .instances
            .into_iter()
            .find(|instance| instance.name == name)
            .map(|instance| instance.status),
        _ => None,
    }
}

/// Waits until an instance runs in the running PenDevo.
///
/// * `name` - the instance.
fn wait_until_running(name: &str) {
    let started = Instant::now();
    loop {
        let status = instance_status(name);
        if status.as_deref() == Some("running") {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "{name} is not running again after the update: {status:?}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Returns a file's SHA-256 in lowercase hex.
///
/// * `path` - the file.
fn sha256_of(path: &Path) -> String {
    sha2::Sha256::digest(std::fs::read(path).unwrap())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Zips the new build's programs as a release zip.
///
/// * `zip` - where the zip goes.
fn make_release_zip(zip: &Path) {
    let mut writer = zip::ZipWriter::new(std::fs::File::create(zip).unwrap());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for name in ["pendevo.exe", "pendevo-cli.exe"] {
        writer.start_file(name, options).unwrap();
        writer
            .write_all(&std::fs::read(build_folder("new").join(name)).unwrap())
            .unwrap();
    }
    writer.start_file("LICENSE", options).unwrap();
    writer.write_all(b"test").unwrap();
    writer.finish().unwrap();
}

/// Serves a fake of GitHub's Releases API and release downloads for one release on
/// 127.0.0.1, until the test process ends.
///
/// * `zip` - the release zip.
///
/// Returns the server's address, `http://127.0.0.1:<port>`.
fn serve_release(zip: &Path) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let zip_bytes = std::fs::read(zip).unwrap();
    let zip_name = format!("pendevo-{NEW_VERSION}-windows-x64.zip");
    let downloads = format!("{address}/pencodio/pendevo/releases/download/v{NEW_VERSION}/");
    let manifest = serde_json::json!({
        "version": NEW_VERSION,
        "file": zip_name,
        "size": zip_bytes.len(),
        "sha256": sha256_of(zip),
    })
    .to_string();
    let latest = serde_json::json!({
        "tag_name": format!("v{NEW_VERSION}"),
        "draft": false,
        "prerelease": false,
        "body": "The self-update test's release.",
        "published_at": "2026-12-05T10:00:00Z",
        "html_url": format!("{address}/pencodio/pendevo/releases/tag/v{NEW_VERSION}"),
        "assets": [
            {
                "name": "pendevo-manifest.json",
                "size": manifest.len(),
                "browser_download_url": format!("{downloads}pendevo-manifest.json"),
            },
            {
                "name": zip_name,
                "size": zip_bytes.len(),
                "browser_download_url": format!("{downloads}{zip_name}"),
            }
        ],
    })
    .to_string();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut request_line = String::new();
            let _ = reader.read_line(&mut request_line);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
            }
            let path = request_line
                .split(' ')
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let body: Option<Vec<u8>> = if path == "/repos/pencodio/pendevo/releases/latest" {
                Some(latest.clone().into_bytes())
            } else if path.ends_with("/pendevo-manifest.json") {
                Some(manifest.clone().into_bytes())
            } else if path.ends_with(&format!("/{zip_name}")) {
                Some(zip_bytes.clone())
            } else {
                None
            };
            let _ = match body {
                Some(body) => stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .and_then(|()| stream.write_all(&body)),
                None => stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ),
            };
        }
    });
    address
}

/// Makes the test's copy of the old PenDevo: both programs, the pointer to the fake GitHub,
/// settings that keep off the owner's ports, and the Redis instance when there is a build.
///
/// * `server` - the fake GitHub's address.
///
/// Returns the app's folders and whether a Redis instance was set up.
fn make_test_copy(server: &str) -> (Paths, bool) {
    let root = app_root();
    let paths = Paths::at(&root);
    if paths.bin().exists() {
        std::fs::remove_dir(paths.bin()).unwrap();
    }
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    paths.create_folders().unwrap();
    for program in ["pendevo.exe", "pendevo-cli.exe"] {
        std::fs::copy(build_folder("old").join(program), root.join(program)).unwrap();
    }
    std::fs::write(root.join("release-test-server.txt"), server).unwrap();

    let mut settings = Settings::default();
    settings.proxy.port = Port(PROXY_PORT);
    settings.proxy.https_port = Port(PROXY_HTTPS_PORT);
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.close_action = CloseAction::Quit;
    settings.check_for_updates_daily = false;
    settings.save(paths.data()).unwrap();

    let builds_bin = Paths::at(&builds_root()).bin();
    let Some(redis) = newest_build(&builds_bin, ComponentKind::Redis) else {
        println!(
            "No Redis build in {}: the test does not check that what ran starts again.",
            builds_bin.display()
        );
        return (paths, false);
    };
    assert!(
        is_free(Port(REDIS_PORT)),
        "port {REDIS_PORT} is in use; free it first"
    );
    std::fs::remove_dir(paths.bin()).unwrap();
    create_junction(&paths.bin(), &builds_bin).unwrap();
    let instance: Instance = serde_json::from_value(serde_json::json!({
        "name": INSTANCE,
        "engine": "redis",
        "version": redis.manifest.id,
        "port": REDIS_PORT,
    }))
    .unwrap();
    save_instances(paths.data(), &[instance]).unwrap();
    (paths, true)
}

/// Returns the files an update left next to the programs.
fn left_over_files() -> Vec<String> {
    let mut left = Vec::new();
    for entry in std::fs::read_dir(app_root()).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".old") || name.ends_with(".new") || name.ends_with(".failed") {
            left.push(name);
        }
    }
    left
}

#[test]
#[ignore = "builds a release zip, opens a real PenDevo and updates it: run with --ignored"]
fn pendevo_updates_itself_and_goes_back_when_the_new_version_does_not_start() {
    assert!(
        std::env::var_os("PENDEVO_HOME").is_none(),
        "PENDEVO_HOME is set: the app would use that data folder. Unset it to run this test."
    );
    match connect_to(&pipe_name().unwrap()) {
        Err(ClientError::NotRunning) => {}
        _ => panic!(
            "A PenDevo is running. Quit it (tray icon > Quit PenDevo) before running this \
             test: the test opens its own PenDevo, and only one can run."
        ),
    }
    for which in ["old", "new"] {
        for program in ["pendevo.exe", "pendevo-cli.exe"] {
            assert!(
                build_folder(which).join(program).is_file(),
                "{} is missing. Build the release-test programs first (see this file's top).",
                build_folder(which).join(program).display()
            );
        }
    }
    let zip_folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-update-release");
    std::fs::create_dir_all(&zip_folder).unwrap();
    let zip = zip_folder.join(format!("pendevo-{NEW_VERSION}-windows-x64.zip"));
    make_release_zip(&zip);
    let server = serve_release(&zip);
    let (paths, with_redis) = make_test_copy(&server);
    let root = app_root();
    let old_app = sha256_of(&root.join("pendevo.exe"));
    let new_app = sha256_of(&build_folder("new").join("pendevo.exe"));
    assert_ne!(old_app, new_app);
    let cli = Cli {
        exe: root.join("pendevo-cli.exe"),
        job: Job::new().unwrap(),
        runs: AtomicU32::new(0),
    };

    // The check finds 9.9.9; it opens the old PenDevo in the tray first.
    let checked = cli.run(&["update", "--check", "--json"]);
    assert_eq!(checked.code, 0, "{}", checked.output);
    let old_version = running_app().expect("the opened PenDevo answers").version;
    assert_ne!(old_version, NEW_VERSION);
    assert_eq!(
        checked.json()["result"]["available"]["version"],
        NEW_VERSION,
        "{}",
        checked.output
    );
    let version = cli.run(&["version"]);
    assert!(
        version.output.contains("PenDevo 9.9.9 is available"),
        "{}",
        version.output
    );
    if with_redis {
        let started = cli.run(&["start", INSTANCE]);
        assert_eq!(started.code, 0, "{}", started.output);
    }

    // Without --yes nothing happens.
    let plan = cli.run(&["update", "--json"]);
    assert_eq!(plan.code, 2, "{}", plan.output);
    if with_redis {
        let stopped = plan.json()["error"]["message"].as_str().unwrap().to_owned();
        assert!(stopped.contains(INSTANCE), "{stopped}");
    }
    assert_eq!(sha256_of(&root.join("pendevo.exe")), old_app);

    // 1. The new version ends at start: PenDevo goes back by itself.
    std::fs::write(root.join("release-test-crash.txt"), NEW_VERSION).unwrap();
    let first_pid = running_app().unwrap().pid;
    let started = Instant::now();
    let rolled = cli.run(&["update", "--yes", "--json"]);
    assert_eq!(rolled.code, 1, "{}", rolled.output);
    let document = rolled.json();
    assert_eq!(
        document["error"]["kind"], "rolled_back",
        "{}",
        rolled.output
    );
    let message = document["error"]["message"].as_str().unwrap().to_owned();
    assert!(message.contains("exit code 13"), "{message}");
    println!("Rolled back in {:.1} s", started.elapsed().as_secs_f32());
    let back = running_app().expect("the old version runs again");
    assert_eq!(back.version, old_version);
    assert_ne!(back.pid, first_pid);
    assert_eq!(sha256_of(&root.join("pendevo.exe")), old_app);
    assert!(left_over_files().is_empty(), "{:?}", left_over_files());
    assert!(!paths.data().join("update").join("pending.json").exists());
    if with_redis {
        wait_until_running(INSTANCE);
    }
    let status = cli.run(&["update", "--json"]);
    assert_eq!(
        status.json()["result"]["rolled_back"]["failed"],
        NEW_VERSION,
        "{}",
        status.output
    );

    // 2. The new version starts: the update is done and the old files go.
    std::fs::remove_file(root.join("release-test-crash.txt")).unwrap();
    let started = Instant::now();
    let updated = cli.run(&["update", "--yes", "--json"]);
    assert_eq!(updated.code, 0, "{}", updated.output);
    assert_eq!(updated.json()["result"]["version"], NEW_VERSION);
    println!("Updated in {:.1} s", started.elapsed().as_secs_f32());
    let hello = running_app().expect("the new version runs");
    assert_eq!(hello.version, NEW_VERSION);
    assert_eq!(sha256_of(&root.join("pendevo.exe")), new_app);
    if with_redis {
        wait_until_running(INSTANCE);
    }
    let cleaned = Instant::now();
    while !left_over_files().is_empty() {
        assert!(
            cleaned.elapsed() < Duration::from_secs(150),
            "left over: {:?}",
            left_over_files()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(!paths.data().join("update").join("pending.json").exists());
    let version = cli.run(&["version", "--json"]);
    assert_eq!(version.json()["result"]["app"]["version"], NEW_VERSION);
    assert_eq!(version.json()["result"]["command_version"], NEW_VERSION);
}
