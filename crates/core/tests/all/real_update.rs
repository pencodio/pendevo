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
//! 3. Oldest kept build (roadmap 36.5, docs/update-contract.md): the oldest kept PenDevo
//!    (the commit or tag in `tests/samples/release-0.1/oldest-kept-build.txt`, built from its own
//!    source) with the first release's data folder sample updates itself to this workspace's
//!    code (9.9.9): the new version runs, and the projects, instances and settings are still
//!    there with nothing lost.
//!
//! When a Redis build is in the shared builds (`real_services::` installs one), a Redis
//! instance runs before each update and must run again after it.
//!
//! The command pipe and the single-instance lock are the real ones, so the test refuses to run
//! while a PenDevo is open; the PenDevo it opened is ended by its process ID at the end.
//!
//! Build the three (old, new and the oldest kept build, into `target\\release-test`), then run
//! (PowerShell):
//! `powershell -ExecutionPolicy Bypass -File scripts/build-update-test.ps1`,
//! `cargo test -p pendevo-core --test all real_update:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pendevo_core::builds::newest_build;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::command_pipe::client::connect_to;
use pendevo_core::command_pipe::pipe_name;
use pendevo_core::command_pipe::protocol::{Answer, Request};
use pendevo_core::databases::instance::{Instance, save_instances};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::create_junction;
use pendevo_core::ports::{Port, is_free};
use serde_json::Value;
use sha2::Digest;

use crate::cli_support::{
    Cli, fresh_app_folder, refuse_a_running_pendevo, running_app, test_settings,
};
use crate::common::root as builds_root;
use crate::release_samples::{assert_nothing_lost, sample_data};

/// The tests share the command pipe and the single-instance lock: one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The version the new build calls itself.
const NEW_VERSION: &str = "9.9.9";
/// The Redis instance that must run again after each update.
const INSTANCE: &str = "redis-update-real";
/// Its port.
const REDIS_PORT: u16 = 16491;
/// The Web proxy's ports in the test data folder (the proxy is not started).
const PROXY_PORT: u16 = 18280;
const PROXY_HTTPS_PORT: u16 = 18643;
/// How long one `pendevo` command may take; an update downloads and restarts the app.
const UPDATE_WAIT: Duration = Duration::from_secs(600);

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
    let paths = fresh_app_folder(&root);
    for program in ["pendevo.exe", "pendevo-cli.exe"] {
        std::fs::copy(build_folder("old").join(program), root.join(program)).unwrap();
    }
    std::fs::write(root.join("release-test-server.txt"), server).unwrap();

    let mut settings = test_settings(PROXY_PORT, PROXY_HTTPS_PORT);
    settings.proxy.start_on_open = false;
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
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    refuse_a_running_pendevo();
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
    let cli = Cli::new(&root);

    // The check finds 9.9.9; it opens the old PenDevo in the tray first.
    let checked = cli.run_for(&["update", "--check", "--json"], &root, UPDATE_WAIT);
    assert_eq!(checked.code, 0, "{}", checked.output);
    let old_version = running_app().expect("the opened PenDevo answers").version;
    assert_ne!(old_version, NEW_VERSION);
    assert_eq!(
        checked.json()["result"]["available"]["version"],
        NEW_VERSION,
        "{}",
        checked.output
    );
    let version = cli.run_for(&["version"], &root, UPDATE_WAIT);
    assert!(
        version.output.contains("PenDevo 9.9.9 is available"),
        "{}",
        version.output
    );
    if with_redis {
        let started = cli.run_for(&["start", INSTANCE], &root, UPDATE_WAIT);
        assert_eq!(started.code, 0, "{}", started.output);
    }

    // Without --yes nothing happens.
    let plan = cli.run_for(&["update", "--json"], &root, UPDATE_WAIT);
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
    let rolled = cli.run_for(&["update", "--yes", "--json"], &root, UPDATE_WAIT);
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
    let status = cli.run_for(&["update", "--json"], &root, UPDATE_WAIT);
    assert_eq!(
        status.json()["result"]["rolled_back"]["failed"],
        NEW_VERSION,
        "{}",
        status.output
    );

    // 2. The new version starts: the update is done and the old files go.
    std::fs::remove_file(root.join("release-test-crash.txt")).unwrap();
    let started = Instant::now();
    let updated = cli.run_for(&["update", "--yes", "--json"], &root, UPDATE_WAIT);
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
    let version = cli.run_for(&["version", "--json"], &root, UPDATE_WAIT);
    assert_eq!(version.json()["result"]["app"]["version"], NEW_VERSION);
    assert_eq!(version.json()["result"]["command_version"], NEW_VERSION);
}

/// The folder of the test's copy of the oldest kept build.
fn oldest_root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-update-oldest")
}

/// Reads a JSON file.
///
/// * `path` - the file.
fn read_json_file(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Writes a JSON file as PenDevo does (pretty, no byte order mark).
///
/// * `path` - the file.
/// * `value` - what to write.
fn write_json_file(path: &Path, value: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(value).unwrap()).unwrap();
}

/// Makes the test's copy of the oldest kept build with the first release's data folder sample,
/// changed only where a test copy must differ: the Web proxy and the update check off and on
/// the test's ports, nothing started at open, closing quits, and the project folders in the
/// copy's `www`.
///
/// * `server` - the fake GitHub's address.
///
/// Returns the app's folders and the project files as the old version reads them.
fn make_oldest_copy(server: &str) -> (Paths, Vec<(String, Value)>) {
    let root = oldest_root();
    let paths = fresh_app_folder(&root);
    for program in ["pendevo.exe", "pendevo-cli.exe"] {
        std::fs::copy(build_folder("oldest").join(program), root.join(program)).unwrap();
    }
    std::fs::write(root.join("release-test-server.txt"), server).unwrap();

    let sample = sample_data();
    let data = paths.data();
    for file in ["builds.json", "catalog.cache.json", "update-check.json"] {
        std::fs::copy(sample.join(file), data.join(file)).unwrap();
    }

    let mut settings = read_json_file(&sample.join("settings.json"));
    settings["projects_folder"] = Value::from(paths.www().to_string_lossy().into_owned());
    settings["proxy"]["port"] = Value::from(PROXY_PORT);
    settings["proxy"]["https_port"] = Value::from(PROXY_HTTPS_PORT);
    settings["proxy"]["start_on_open"] = Value::from(false);
    settings["mailpit_start_on_open"] = Value::from(false);
    settings["restart_running_projects"] = Value::from(false);
    settings["close_action"] = Value::from("quit");
    settings["check_for_updates_daily"] = Value::from(false);
    write_json_file(&data.join("settings.json"), &settings);

    let mut instances = read_json_file(&sample.join("instances.json"));
    for instance in instances["instances"].as_array_mut().unwrap() {
        instance["start_on_open"] = Value::from(false);
    }
    write_json_file(&data.join("instances.json"), &instances);

    let mut projects = Vec::new();
    for name in ["shop", "web"] {
        let file = format!("projects/{name}/project.json");
        let mut project = read_json_file(&sample.join(&file));
        let folder = paths.www().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        project["folder"] = Value::from(folder.to_string_lossy().into_owned());
        write_json_file(&data.join(&file), &project);
        projects.push((file, project));
    }
    (paths, projects)
}

/// Returns the project and instance names `pendevo list --json` shows.
///
/// * `cli` - the test copy's command.
/// * `root` - the test copy's folder.
fn listed_names(cli: &Cli, root: &Path) -> (Vec<String>, Vec<String>) {
    let ran = cli.run_for(&["list", "--json"], root, UPDATE_WAIT);
    assert_eq!(ran.code, 0, "{}", ran.output);
    let list = ran.json()["result"].clone();
    let names = |rows: &Value| -> Vec<String> {
        let mut names: Vec<String> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        names.sort();
        names
    };
    (names(&list["projects"]), names(&list["instances"]))
}

#[test]
#[ignore = "builds a release zip, opens the oldest kept PenDevo and updates it: run with --ignored"]
fn the_oldest_kept_build_updates_itself_to_this_one_and_keeps_the_projects() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    refuse_a_running_pendevo();
    for which in ["oldest", "new"] {
        for program in ["pendevo.exe", "pendevo-cli.exe"] {
            assert!(
                build_folder(which).join(program).is_file(),
                "{} is missing. Build the release-test programs first (see this file's top).",
                build_folder(which).join(program).display()
            );
        }
    }
    let zip_folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-update-oldest-release");
    std::fs::create_dir_all(&zip_folder).unwrap();
    let zip = zip_folder.join(format!("pendevo-{NEW_VERSION}-windows-x64.zip"));
    make_release_zip(&zip);
    let server = serve_release(&zip);
    let (paths, projects) = make_oldest_copy(&server);
    let root = oldest_root();
    let new_app = sha256_of(&build_folder("new").join("pendevo.exe"));
    let cli = Cli::new(&root);

    // The oldest build finds 9.9.9 and shows the sample's projects and instances.
    let checked = cli.run_for(&["update", "--check", "--json"], &root, UPDATE_WAIT);
    assert_eq!(checked.code, 0, "{}", checked.output);
    assert_eq!(
        checked.json()["result"]["available"]["version"],
        NEW_VERSION,
        "{}",
        checked.output
    );
    let oldest = running_app().expect("the oldest build answers");
    assert_ne!(oldest.version, NEW_VERSION);
    println!("Oldest kept build: PenDevo {}", oldest.version);
    let before = listed_names(&cli, &root);
    assert_eq!(before.0, ["shop", "web"]);
    assert_eq!(before.1, ["mysql-main", "redis-cache"]);

    // The update, run by the oldest build's own code.
    let started = Instant::now();
    let updated = cli.run_for(&["update", "--yes", "--json"], &root, UPDATE_WAIT);
    assert_eq!(updated.code, 0, "{}", updated.output);
    assert_eq!(updated.json()["result"]["version"], NEW_VERSION);
    println!("Updated in {:.1} s", started.elapsed().as_secs_f32());
    let hello = running_app().expect("the new version runs");
    assert_eq!(hello.version, NEW_VERSION);
    assert_eq!(sha256_of(&root.join("pendevo.exe")), new_app);
    let cleaned = Instant::now();
    loop {
        let left: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| {
                name.ends_with(".old") || name.ends_with(".new") || name.ends_with(".failed")
            })
            .collect();
        if left.is_empty() {
            break;
        }
        assert!(
            cleaned.elapsed() < Duration::from_secs(150),
            "left over: {left:?}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }

    // The new version shows the same projects and instances, and their files lost nothing.
    let after = listed_names(&cli, &root);
    assert_eq!(after, before);
    let version = cli.run_for(&["version", "--json"], &root, UPDATE_WAIT);
    assert_eq!(version.json()["result"]["app"]["version"], NEW_VERSION);
    for (file, old) in &projects {
        assert_nothing_lost(file, old, &read_json_file(&paths.data().join(file)));
    }
    let settings = read_json_file(&paths.data().join("settings.json"));
    assert_eq!(settings["editor"], "code", "{settings}");
    assert_eq!(settings["defaults"]["php"], "php-1a2b3c4d", "{settings}");
}
