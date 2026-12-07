//! Roadmap step 18.2 for real: the newest Meilisearch of the built-in catalog downloads from
//! GitHub, passes its SHA-256 check, lands as one program in `bin\meilisearch\meilisearch-<version>`,
//! prints its version, and PenDevo recognises the build when it scans `bin`. Step 18.3: an
//! instance starts with the Config fields, keeps its data through a stop (also one that cuts
//! off an indexing task) and is re-attached; the master key turns on and off with the
//! dashboard working both ways; a dump is made and restored, with Back up first, on a stopped
//! instance too, and a bad dump puts the data as it was back. Step 18.5: the same through the
//! engine's commands (Add instance, Stop and Start, the master key switch in Config, Backup,
//! Restore with Back up first and from a file, a bad dump, Remove instance); a newer build of
//! the same line chosen in Config upgrades the data (`--upgrade-db`); and a Laravel project with
//! Laravel Scout imports and searches through an instance with the master key on. Step 34.7:
//! an instance made with the key off turns it on once at its first start after the update.
//!
//! Meilisearch (about 353 MB) is downloaded once into `target\tmp\real-config`. Run with
//! `cargo test -p pendevo-core --test all real_meilisearch:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pendevo_core::api::{
    BackupInfo, BackupReason, Command, CoreHandle, InstanceStatus, InstanceView, MeilisearchKey,
    NoticeAction, NoticeLevel, PasswordChange, ProcessState, SearchKeyState, Snapshot, TaskKind,
    TaskState,
};
use pendevo_core::builds::detect::{Detector, Health, SystemDetector};
use pendevo_core::builds::list_builds;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::verify::sha256_file;
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::databases::backup::{
    MEILISEARCH_BACKUP_SUFFIX, MEILISEARCH_DUMP_NAME, list_backups, new_backup_path,
};
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::connection::meilisearch_env_lines;
use pendevo_core::databases::instance::{
    Engine, Instance, load_instances, save_instances, version_line,
};
use pendevo_core::databases::secret::Secret;
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{
    CommandLine, Job, SpawnRequest, Window, local_time_now, spawn,
};
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::project::{Template, WebServer};
use pendevo_core::runtime::meilisearch::{
    MeilisearchServer, is_meilisearch_dump, list_indexes, make_dump, master_key,
    not_a_dump_message, read_search_key,
};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::services::meilisearch::{
    meilisearch_config_path, meilisearch_dump_dir, meilisearch_log,
};
use pendevo_core::settings::{Settings, WebServerKind};
use pendevo_core::templates::{RuntimeChoice, ViteFlavour};

use crate::common::wait_for_snapshot;
use crate::common::{
    clock, create, ensure_installed, http_get, new_project, release, root, run_program, setup,
    start,
};
use crate::common::{fresh_instance, wait_for_exit};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "downloads Meilisearch (about 353 MB)"]
fn the_newest_meilisearch_installs_as_one_program_and_runs() {
    let catalog = Catalog::built_in().unwrap();
    let meilisearch = release(&catalog, ComponentKind::Meilisearch, "");
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let started = Instant::now();
    ensure_installed(&paths, &meilisearch);
    println!(
        "Meilisearch {} ready in {:.0} s",
        meilisearch.version,
        started.elapsed().as_secs_f32()
    );

    let folder = component_dir(
        &paths.bin(),
        ComponentKind::Meilisearch,
        &meilisearch.version,
    );
    println!("installed in {}", folder.display());
    assert_eq!(
        folder.file_name().unwrap().to_string_lossy(),
        format!("meilisearch-{}", meilisearch.version)
    );
    let program = folder.join("meilisearch.exe");
    assert!(program.is_file(), "meilisearch.exe is missing");

    // The program in place is the file GitHub published, byte for byte.
    let expected = meilisearch.sha256.clone().unwrap();
    assert_eq!(sha256_file(&program).unwrap(), expected);
    assert_eq!(
        std::fs::metadata(&program).unwrap().len(),
        meilisearch.size.unwrap()
    );

    let work = paths.run().join("real-meilisearch");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let (code, output) = run_program(
        &program,
        &["--version"],
        &work,
        &[],
        Duration::from_secs(60),
    );
    println!("> meilisearch --version\n{}", output.trim_end());
    assert_eq!(code, 0, "{output}");
    assert!(
        output.contains(&format!("meilisearch {}", meilisearch.version)),
        "{output}"
    );

    // PenDevo recognises the build when it scans bin.
    let detector = SystemDetector { work_dir: work };
    let detection = detector.detect(ComponentKind::Meilisearch, &folder, None);
    println!("{detection:?}");
    assert_eq!(detection.health, Health::Ready);
    assert_eq!(
        detection.version.as_deref(),
        Some(meilisearch.version.as_str())
    );
}

/// Installs the newest Meilisearch of the catalog.
///
/// Returns the app folders and the installed version.
fn meilisearch_setup() -> (Paths, String) {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let meilisearch = release(&catalog, ComponentKind::Meilisearch, "");
    ensure_installed(&paths, &meilisearch);
    (paths, meilisearch.version)
}

/// Returns a new, never started Meilisearch instance with its master key off, whose folders
/// are removed.
///
/// * `paths` - the app folders.
/// * `name` - the instance name.
/// * `version` - an installed version.
/// * `port` - its port.
fn fresh_meilisearch(paths: &Paths, name: &str, version: &str, port: u16) -> Instance {
    let instance = fresh_instance(
        paths,
        name,
        Engine::Meilisearch,
        version,
        port,
        InstanceConfig {
            master_key: false,
            ..InstanceConfig::default()
        },
    );
    let data = instance.data_folder(paths.data());
    for folder in [
        with_name_suffix(&data, ".before-restore"),
        with_name_suffix(&data, ".replaced"),
        meilisearch_dump_dir(paths, &instance),
    ] {
        let _ = std::fs::remove_dir_all(folder);
    }
    instance
}

/// Returns a folder's path with text added to its name.
fn with_name_suffix(folder: &Path, suffix: &str) -> PathBuf {
    let mut name = folder.file_name().unwrap().to_os_string();
    name.push(suffix);
    folder.with_file_name(name)
}

/// Sends a request to an instance the way a project does.
///
/// * `instance` - a running instance.
/// * `method` - "GET", "POST" or "PUT".
/// * `path` - the path.
/// * `key` - the key sent as a bearer token, or `None`.
/// * `body` - a JSON body for a POST or PUT.
///
/// Returns the status code and the body.
fn call(
    instance: &Instance,
    method: &str,
    path: &str,
    key: Option<&str>,
    body: Option<&str>,
) -> (u16, String) {
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let url = format!("http://127.0.0.1:{}{path}", instance.port.0);
    let authorization = key.map(|key| format!("Bearer {key}"));
    let result = match method {
        "POST" => {
            let mut request = agent.post(&url).header("Content-Type", "application/json");
            if let Some(value) = &authorization {
                request = request.header("Authorization", value);
            }
            request.send(body.unwrap_or("").as_bytes())
        }
        "PUT" => {
            let mut request = agent.put(&url).header("Content-Type", "application/json");
            if let Some(value) = &authorization {
                request = request.header("Authorization", value);
            }
            request.send(body.unwrap_or("").as_bytes())
        }
        _ => {
            let mut request = agent.get(&url);
            if let Some(value) = &authorization {
                request = request.header("Authorization", value);
            }
            request.call()
        }
    };
    let mut response = result.unwrap();
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_string()
        .unwrap();
    (status, text)
}

/// Adds documents to an index and returns the task's uid.
fn add_documents(instance: &Instance, key: Option<&str>, index: &str, documents: &str) -> u64 {
    let (status, text) = call(
        instance,
        "POST",
        &format!("/indexes/{index}/documents"),
        key,
        Some(documents),
    );
    assert_eq!(status, 202, "{text}");
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["taskUid"].as_u64().unwrap()
}

/// Returns a task's status, such as "processing" or "succeeded".
fn task_status(instance: &Instance, key: Option<&str>, task: u64) -> String {
    let (status, text) = call(instance, "GET", &format!("/tasks/{task}"), key, None);
    assert_eq!(status, 200, "{text}");
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["status"].as_str().unwrap().to_owned()
}

/// Waits until a task has a status other than the given ones.
fn wait_for_task(instance: &Instance, key: Option<&str>, task: u64, while_in: &[&str]) -> String {
    let started = Instant::now();
    loop {
        let status = task_status(instance, key, task);
        if !while_in.contains(&status.as_str()) || started.elapsed() > Duration::from_secs(300) {
            return status;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Returns the instance's indexes and document counts as "name=count" pairs.
fn index_counts(instance: &Instance) -> Vec<String> {
    list_indexes(instance)
        .unwrap()
        .into_iter()
        .map(|index| format!("{}={}", index.name, index.documents))
        .collect()
}

/// Returns `count` documents as JSON.
fn many_documents(count: u32) -> String {
    let mut list = Vec::new();
    for id in 0..count {
        list.push(serde_json::json!({
            "id": id,
            "title": format!("Movie number {id} with some words like alpha beta gamma delta"),
            "year": 1900 + id % 120,
        }));
    }
    serde_json::Value::Array(list).to_string()
}

/// Returns a new backup path in the instance's backup folder.
fn backup_path(paths: &Paths, instance: &Instance, reason: BackupReason) -> PathBuf {
    new_backup_path(
        &paths.instance_backups(&instance.name),
        MEILISEARCH_DUMP_NAME,
        &local_time_now(),
        reason,
        MEILISEARCH_BACKUP_SUFFIX,
    )
}

#[test]
#[ignore = "downloads Meilisearch (about 353 MB) unless installed"]
fn an_instance_keeps_its_data_through_a_stop_and_is_re_attached() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = meilisearch_setup();
    let paths = &paths;
    let mut instance = fresh_meilisearch(paths, "meilisearch-real-start", &version, 7951);
    instance.config.max_indexing_memory = "512 MiB".to_owned();
    instance.config.max_indexing_threads = "2".to_owned();
    let mut server = MeilisearchServer::new(paths, clock());
    server.start(&mut instance).unwrap();
    assert!(instance.initialized);
    let data = instance.data_folder(paths.data());
    assert_eq!(
        std::fs::read_to_string(data.join("VERSION"))
            .unwrap()
            .trim(),
        version,
        "the data folder is in data\\databases\\<instance>"
    );
    let config = std::fs::read_to_string(meilisearch_config_path(paths, &instance)).unwrap();
    println!("{config}");
    assert!(
        config.contains("max_indexing_memory = \"536870912\""),
        "{config}"
    );
    assert!(config.contains("max_indexing_threads = 2"), "{config}");
    let (status, text) = call(&instance, "GET", "/version", None, None);
    assert_eq!(status, 200, "{text}");
    assert!(
        text.contains(&format!("\"pkgVersion\":\"{version}\"")),
        "{text}"
    );
    assert!(index_counts(&instance).is_empty());

    let task = add_documents(
        &instance,
        None,
        "movies",
        r#"[{"id":1,"title":"Alpha"},{"id":2,"title":"Beta"}]"#,
    );
    assert_eq!(
        wait_for_task(&instance, None, task, &["enqueued", "processing"]),
        "succeeded"
    );
    assert_eq!(index_counts(&instance), ["movies=2"]);

    // A stop is a kill, and a kill keeps everything: also a batch cut off while it is indexed,
    // which runs again at the next start.
    let big = add_documents(&instance, None, "big", &many_documents(100_000));
    assert_eq!(
        wait_for_task(&instance, None, big, &["enqueued"]),
        "processing"
    );
    let pid = server.status().unwrap().pid.unwrap();
    server.stop().unwrap();
    wait_for_exit(pid);
    assert!(ports::is_free(instance.port));
    server.start(&mut instance).unwrap();
    assert_eq!(
        wait_for_task(&instance, None, big, &["enqueued", "processing"]),
        "succeeded"
    );
    assert_eq!(index_counts(&instance), ["big=100000", "movies=2"]);

    // A Meilisearch left by an earlier PenDevo session is taken over and stopped.
    let pid = server.status().unwrap().pid.unwrap();
    std::mem::forget(server);
    let mut adopted = MeilisearchServer::new(paths, clock());
    let status = adopted.adopt(&instance, pid).unwrap();
    assert_eq!(status.state.kind(), StateKind::Running);
    assert_eq!(status.pid, Some(pid));
    assert_eq!(index_counts(&instance), ["big=100000", "movies=2"]);
    adopted.stop().unwrap();
    wait_for_exit(pid);
    assert!(ports::is_free(instance.port));
    adopted.start(&mut instance).unwrap();
    assert_eq!(index_counts(&instance), ["big=100000", "movies=2"]);
    adopted.stop().unwrap();
}

#[test]
#[ignore = "downloads Meilisearch (about 353 MB) unless installed"]
fn the_master_key_turns_on_and_off_and_the_dashboard_works_both_ways() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = meilisearch_setup();
    let paths = &paths;
    let mut instance = fresh_meilisearch(paths, "meilisearch-real-key", &version, 7952);
    let mut server = MeilisearchServer::new(paths, clock());
    server.start(&mut instance).unwrap();

    // Off: anyone on this computer reads and writes without a key; the dashboard is there.
    let task = add_documents(&instance, None, "books", r#"[{"id":1,"title":"Dune"}]"#);
    assert_eq!(
        wait_for_task(&instance, None, task, &["enqueued", "processing"]),
        "succeeded"
    );
    let (status, page) = call(&instance, "GET", "/", None, None);
    assert_eq!(status, 200);
    assert!(
        page.contains("<html") || page.contains("<!DOCTYPE"),
        "{page}"
    );

    // On: every request but /health needs the key; PenDevo's own reads send it.
    let key = "PenDevoTestKey0123456789";
    instance.config.master_key = true;
    instance.config.master_key_secret = Some(Secret::protect(key).unwrap());
    server.stop().unwrap();
    let log_start = std::fs::metadata(meilisearch_log(paths, &instance))
        .unwrap()
        .len();
    server.start(&mut instance).unwrap();
    let (status, text) = call(&instance, "GET", "/indexes", None, None);
    assert_eq!(status, 401, "{text}");
    let (status, text) = call(
        &instance,
        "GET",
        "/indexes",
        Some("wrong-key-0123456789"),
        None,
    );
    assert_eq!(status, 403, "{text}");
    let (status, text) = call(&instance, "GET", "/indexes", Some(key), None);
    assert_eq!(status, 200, "{text}");
    assert_eq!(index_counts(&instance), ["books=1"]);
    let (status, _) = call(&instance, "GET", "/health", None, None);
    assert_eq!(status, 200);
    // The development environment keeps the dashboard with the key on.
    let (status, page) = call(&instance, "GET", "/", None, None);
    assert_eq!(status, 200, "the dashboard is still served");
    assert!(
        page.contains("<html") || page.contains("<!DOCTYPE"),
        "{page}"
    );
    let task = add_documents(
        &instance,
        Some(key),
        "books",
        r#"[{"id":2,"title":"Emma"}]"#,
    );
    assert_eq!(
        wait_for_task(&instance, Some(key), task, &["enqueued", "processing"]),
        "succeeded"
    );
    let log = std::fs::read(meilisearch_log(paths, &instance)).unwrap();
    let added = String::from_utf8_lossy(&log[usize::try_from(log_start).unwrap()..]).into_owned();
    assert!(added.contains("development"), "{added}");
    assert!(!added.contains(key), "the key is never written to the log");
    let config = std::fs::read_to_string(meilisearch_config_path(paths, &instance)).unwrap();
    assert!(
        !config.contains(key),
        "the key is never written to config.toml"
    );

    // Off again: the data stays and no key is needed; the stored key is kept.
    instance.config.master_key = false;
    server.stop().unwrap();
    server.start(&mut instance).unwrap();
    let (status, text) = call(&instance, "GET", "/indexes", None, None);
    assert_eq!(status, 200, "{text}");
    assert_eq!(index_counts(&instance), ["books=2"]);
    assert!(instance.config.master_key_secret.is_some());

    // On once more with the same key: projects keep working.
    instance.config.master_key = true;
    server.stop().unwrap();
    server.start(&mut instance).unwrap();
    let (status, text) = call(
        &instance,
        "GET",
        "/indexes/books/documents/2",
        Some(key),
        None,
    );
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("Emma"), "{text}");
    server.stop().unwrap();
}

#[test]
#[ignore = "downloads Meilisearch (about 353 MB) unless installed"]
fn a_dump_is_restored_and_a_bad_one_puts_the_data_back() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = meilisearch_setup();
    let paths = &paths;
    let mut instance = fresh_meilisearch(paths, "meilisearch-real-dump", &version, 7953);
    let key = "PenDevoDumpKey0123456789";
    instance.config.master_key = true;
    instance.config.master_key_secret = Some(Secret::protect(key).unwrap());
    let mut server = MeilisearchServer::new(paths, clock());
    server.start(&mut instance).unwrap();
    let task = add_documents(
        &instance,
        Some(key),
        "movies",
        r#"[{"id":1,"title":"Alpha"},{"id":2,"title":"Beta"}]"#,
    );
    assert_eq!(
        wait_for_task(&instance, Some(key), task, &["enqueued", "processing"]),
        "succeeded"
    );
    let (status, text) = call(
        &instance,
        "PUT",
        "/indexes/movies/settings/searchable-attributes",
        Some(key),
        Some(r#"["title"]"#),
    );
    assert_eq!(status, 202, "{text}");

    // Backup makes a dump of every index into the backup folder.
    let manual = backup_path(paths, &instance, BackupReason::Manual);
    make_dump(paths, &instance, &manual).unwrap();
    assert!(manual.is_file());
    // The check before a Restore takes a real dump (design updates AP.7).
    assert!(is_meilisearch_dump(&manual));
    let name = manual.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("dump-") && name.ends_with("-manual.dump"),
        "{name}"
    );
    assert_eq!(
        std::fs::read_dir(meilisearch_dump_dir(paths, &instance))
            .unwrap()
            .count(),
        0,
        "the dump was moved, not copied"
    );
    let listed = list_backups(&paths.instance_backups(&instance.name));
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].reason, Some(BackupReason::Manual));

    // Data added after the dump is replaced by Restore; Back up first keeps it in a dump.
    let task = add_documents(
        &instance,
        Some(key),
        "books",
        r#"[{"id":1,"title":"Dune"}]"#,
    );
    assert_eq!(
        wait_for_task(&instance, Some(key), task, &["enqueued", "processing"]),
        "succeeded"
    );
    assert_eq!(index_counts(&instance), ["books=1", "movies=2"]);
    let before = backup_path(paths, &instance, BackupReason::BeforeRestore);
    let started = Instant::now();
    server
        .restore(&mut instance, &manual, Some(&before))
        .unwrap();
    println!("restored in {:.1} s", started.elapsed().as_secs_f32());
    assert_eq!(index_counts(&instance), ["movies=2"]);
    let (status, text) = call(
        &instance,
        "GET",
        "/indexes/movies/settings/searchable-attributes",
        Some(key),
        None,
    );
    assert_eq!(status, 200, "{text}");
    assert_eq!(text, r#"["title"]"#, "the settings came back too");
    assert!(before.is_file());
    let data = instance.data_folder(paths.data());
    assert!(!with_name_suffix(&data, ".before-restore").exists());
    assert!(!with_name_suffix(&data, ".replaced").exists());

    // A bad dump: the import fails and the data as it was is back, the server running.
    let bad = paths
        .instance_backups(&instance.name)
        .join("dump-2026-01-01-0000-manual.dump");
    std::fs::write(&bad, b"this is not a dump").unwrap();
    assert!(!is_meilisearch_dump(&bad));
    let error = server
        .restore(&mut instance, &bad, None)
        .unwrap_err()
        .to_string();
    println!("bad dump: {error}");
    assert!(
        error.contains("the data as it was before is back"),
        "{error}"
    );
    assert!(server.is_running());
    assert_eq!(index_counts(&instance), ["movies=2"]);
    assert!(!with_name_suffix(&data, ".before-restore").exists());

    // Restore on a stopped instance starts it with the dump made before the restore.
    server.stop().unwrap();
    server.restore(&mut instance, &before, None).unwrap();
    assert!(server.is_running());
    assert_eq!(index_counts(&instance), ["books=1", "movies=2"]);

    // A bad dump on a stopped instance leaves it stopped with its data.
    server.stop().unwrap();
    assert!(server.restore(&mut instance, &bad, None).is_err());
    assert!(!server.is_running());
    server.start(&mut instance).unwrap();
    assert_eq!(index_counts(&instance), ["books=1", "movies=2"]);
    server.stop().unwrap();

    // A never started instance takes a dump as its first data.
    let mut empty = fresh_meilisearch(paths, "meilisearch-real-dump-new", &version, 7954);
    let mut other = MeilisearchServer::new(paths, clock());
    other.restore(&mut empty, &manual, None).unwrap();
    assert!(empty.initialized);
    empty.config.master_key = true;
    empty.config.master_key_secret = Some(Secret::protect(key).unwrap());
    // The dump keeps the keys of the instance it came from, not its master key; PenDevo
    // reads the new instance without one.
    other.stop().unwrap();
    empty.config.master_key = false;
    other.start(&mut empty).unwrap();
    assert_eq!(index_counts(&empty), ["movies=2"]);
    other.stop().unwrap();
}

/// The instance of the engine test.
const ENGINE_INSTANCE: &str = "meilisearch-real-engine";

/// The instance of the build change test.
const UPGRADE_INSTANCE: &str = "meilisearch-real-upgrade";

/// Returns the texts of the toasts in a snapshot.
fn notice_texts(snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .notices
        .iter()
        .map(|notice| notice.text.clone())
        .collect()
}

/// Returns an instance of a snapshot by name.
fn view<'a>(snapshot: &'a Snapshot, name: &str) -> Option<&'a InstanceView> {
    snapshot
        .instances
        .iter()
        .find(|view| view.instance.name == name)
}

/// Tells whether an instance runs with nothing under way.
fn runs(snapshot: &Snapshot, name: &str) -> bool {
    view(snapshot, name)
        .is_some_and(|view| view.state == ProcessState::Running && view.busy.is_none())
}

/// Tells whether an instance is stopped with nothing under way.
fn stopped(snapshot: &Snapshot, name: &str) -> bool {
    view(snapshot, name)
        .is_some_and(|view| view.state == ProcessState::Stopped && view.busy.is_none())
}

/// Asks the engine for an instance's indexes until it lists the expected ones.
///
/// * `core` - the running engine.
/// * `name` - a running Meilisearch instance.
/// * `expected` - "name=count" pairs, sorted by name.
fn wait_for_indexes(core: &CoreHandle, name: &str, expected: &[&str]) {
    let started = Instant::now();
    loop {
        core.send(Command::ReadIndexes(name.to_owned()));
        std::thread::sleep(Duration::from_millis(300));
        let snapshot = core.snapshot();
        let listed: Vec<String> = view(&snapshot, name)
            .map(|view| {
                view.indexes
                    .iter()
                    .map(|index| format!("{}={}", index.name, index.documents))
                    .collect()
            })
            .unwrap_or_default();
        if listed == expected {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "{name} lists {listed:?}, not {expected:?}"
        );
    }
}

/// Asks the engine for an instance's backups until it lists `count` of them.
///
/// Returns the backups, newest first.
fn wait_for_backups(core: &CoreHandle, name: &str, count: usize) -> Vec<BackupInfo> {
    let started = Instant::now();
    loop {
        core.send(Command::ReadBackups(name.to_owned()));
        std::thread::sleep(Duration::from_millis(300));
        let snapshot = core.snapshot();
        let backups = view(&snapshot, name)
            .map(|view| view.backups.clone())
            .unwrap_or_default();
        if backups.len() == count {
            return backups;
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "{name} has {} backups, not {count}; notices: {:?}",
            backups.len(),
            notice_texts(&snapshot)
        );
    }
}

/// Writes a gzip-compressed tar archive with a `metadata.json` that Meilisearch cannot read,
/// so the check before a Restore lets it through and the import fails.
///
/// * `path` - where to write it.
fn write_broken_dump(path: &Path) {
    let file = std::fs::File::create(path).unwrap();
    let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let body = b"not meilisearch data";
    let mut header = tar::Header::new_gnu();
    header.set_size(body.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "metadata.json", &body[..])
        .unwrap();
    builder.into_inner().unwrap().finish().unwrap();
}

/// Sends a Restore and waits for its toast, checking the instance shows "Restoring" on the
/// way.
///
/// * `core` - the running engine.
/// * `dump` - the `.dump` file.
/// * `backup_first` - Back up first.
///
/// Returns the toast's text.
fn restore(core: &CoreHandle, dump: &Path, backup_first: bool) -> String {
    let before = core.snapshot().notices.len();
    core.send(Command::RestoreInstance {
        instance: ENGINE_INSTANCE.to_owned(),
        dump: dump.to_path_buf(),
        backup_first,
    });
    let started = Instant::now();
    let mut saw_restoring = false;
    loop {
        let snapshot = core.snapshot();
        if view(&snapshot, ENGINE_INSTANCE)
            .is_some_and(|view| view.status == InstanceStatus::Restoring)
        {
            saw_restoring = true;
        }
        let ended = snapshot.notices.iter().skip(before).find(|notice| {
            notice.text.contains("Restored ") || notice.text.contains("was not restored")
        });
        if let Some(notice) = ended
            && view(&snapshot, ENGINE_INSTANCE).is_some_and(|view| view.busy.is_none())
        {
            assert!(saw_restoring, "the instance never showed Restoring");
            println!(
                "restore of {} ended after {:.1} s: {}",
                dump.display(),
                started.elapsed().as_secs_f32(),
                notice.text
            );
            return notice.text.clone();
        }
        assert!(
            started.elapsed() < Duration::from_secs(180),
            "the restore did not end; notices: {:?}",
            notice_texts(&snapshot)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Saves an instance's Config with the master key switch on or off, and waits until the
/// running instance has restarted with it.
///
/// Returns the instance as the engine keeps it.
fn set_master_key(core: &CoreHandle, name: &str, on: bool) -> Instance {
    let snapshot = core.snapshot();
    let mut config = view(&snapshot, name).unwrap().instance.config.clone();
    config.master_key = on;
    core.send(Command::SetInstanceConfig {
        instance: name.to_owned(),
        config,
        password: PasswordChange::Keep,
        build: None,
    });
    let snapshot = wait_for_snapshot(
        core,
        "the restart with the master key switch",
        Duration::from_secs(60),
        &|snapshot| {
            runs(snapshot, name)
                && view(snapshot, name).is_some_and(|view| view.instance.config.master_key == on)
        },
    );
    let instance = view(&snapshot, name).unwrap().instance.clone();
    // The answer without a key tells the restart has happened.
    let expected = if on { 401 } else { 200 };
    let started = Instant::now();
    loop {
        let (status, _) = call(&instance, "GET", "/indexes", None, None);
        if status == expected {
            return instance;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "GET /indexes without a key gives {status}, not {expected}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Starts the engine on the test data folder with no instances and nothing started on open.
fn start_engine(paths: &Paths) -> CoreHandle {
    save_instances(paths.data(), &[]).unwrap();
    start_engine_as_saved(paths)
}

/// Starts the engine on the test data folder with the instances saved there and nothing
/// started on open.
fn start_engine_as_saved(paths: &Paths) -> CoreHandle {
    let mut settings = Settings::load(paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();
    pendevo_core::engine::start(paths.clone(), Arc::new(|| {})).unwrap()
}

/// Removes an instance's folders left by an earlier run.
fn clear_instance_folders(paths: &Paths, name: &str) {
    let data = paths.data().join("databases").join(name);
    for folder in [
        with_name_suffix(&data, ".before-restore"),
        with_name_suffix(&data, ".replaced"),
        data,
        paths.instance_logs(name),
        paths.instance_etc(name),
        paths.instance_backups(name),
        paths.run().join("meilisearch-dumps").join(name),
    ] {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// The whole Meilisearch path through the engine's commands (step 18.4): Add instance starts
/// it; Stop and Start keep the data; the master key switch in Config restarts it with a key
/// PenDevo makes, off again without one, and on again with the same key; Backup makes a dump;
/// Restore with Back up first replaces the data and keeps a dump of it; Restore from a file
/// outside the backup folder; a bad dump puts the data as it was back; Remove instance.
#[test]
#[ignore = "downloads Meilisearch (about 353 MB) unless installed"]
fn the_engine_runs_meilisearch_through_commands() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = meilisearch_setup();
    clear_instance_folders(&paths, ENGINE_INSTANCE);
    let core = start_engine(&paths);

    // Add instance: the first start makes the data folder.
    core.send(Command::AddInstance {
        engine: Engine::Meilisearch,
        name: ENGINE_INSTANCE.to_owned(),
        version,
        port: Some(Port(7955)),
        start_on_open: false,
    });
    let snapshot = wait_for_snapshot(
        &core,
        "the first start",
        Duration::from_secs(60),
        &|snapshot| runs(snapshot, ENGINE_INSTANCE),
    );
    let instance = view(&snapshot, ENGINE_INSTANCE).unwrap().instance.clone();
    assert!(instance.initialized);
    assert!(
        instance.config.master_key,
        "the master key is on by default"
    );
    let (status, _) = call(&instance, "GET", "/indexes", None, None);
    assert_eq!(status, 401, "a request without the key is refused");
    let instance = set_master_key(&core, ENGINE_INSTANCE, false);
    let task = add_documents(
        &instance,
        None,
        "movies",
        r#"[{"id":1,"title":"Alpha"},{"id":2,"title":"Beta"}]"#,
    );
    assert_eq!(
        wait_for_task(&instance, None, task, &["enqueued", "processing"]),
        "succeeded"
    );
    wait_for_indexes(&core, ENGINE_INSTANCE, &["movies=2"]);

    // Stop and Start keep the data.
    core.send(Command::StopInstance(ENGINE_INSTANCE.to_owned()));
    let snapshot = wait_for_snapshot(&core, "the stop", Duration::from_secs(30), &|snapshot| {
        stopped(snapshot, ENGINE_INSTANCE)
    });
    assert!(
        view(&snapshot, ENGINE_INSTANCE).unwrap().indexes.is_empty(),
        "a stopped instance lists no indexes"
    );
    assert!(ports::is_free(instance.port));
    core.send(Command::StartInstance(ENGINE_INSTANCE.to_owned()));
    wait_for_snapshot(&core, "the start", Duration::from_secs(60), &|snapshot| {
        runs(snapshot, ENGINE_INSTANCE)
    });
    wait_for_indexes(&core, ENGINE_INSTANCE, &["movies=2"]);

    // Master key on: PenDevo makes the key, and a request without it is refused.
    let secured = set_master_key(&core, ENGINE_INSTANCE, true);
    let key = secured
        .config
        .master_key_secret
        .clone()
        .expect("PenDevo made a key")
        .reveal()
        .unwrap();
    assert!(key.len() >= 16, "Meilisearch asks for 16 bytes or more");
    let (status, text) = call(&secured, "GET", "/indexes", Some(&key), None);
    assert_eq!(status, 200, "{text}");
    wait_for_indexes(&core, ENGINE_INSTANCE, &["movies=2"]);

    // Off: no key needed, and the key is kept.
    let open = set_master_key(&core, ENGINE_INSTANCE, false);
    assert!(
        open.config.master_key_secret.is_some(),
        "the key is kept while off"
    );
    wait_for_indexes(&core, ENGINE_INSTANCE, &["movies=2"]);

    // On again: the same key comes back, so projects' .env lines keep working.
    let again = set_master_key(&core, ENGINE_INSTANCE, true);
    assert_eq!(
        again
            .config
            .master_key_secret
            .clone()
            .unwrap()
            .reveal()
            .unwrap(),
        key
    );
    let (status, text) = call(
        &again,
        "GET",
        "/indexes/movies/documents/2",
        Some(&key),
        None,
    );
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("Beta"), "{text}");

    // Backup makes a dump in the backup folder.
    core.send(Command::BackupInstance(ENGINE_INSTANCE.to_owned()));
    let backups = wait_for_backups(&core, ENGINE_INSTANCE, 1);
    let manual = backups[0].path.clone();
    assert_eq!(backups[0].reason, Some(BackupReason::Manual));
    assert!(
        manual.starts_with(paths.instance_backups(ENGINE_INSTANCE)),
        "{}",
        manual.display()
    );
    let snapshot = wait_for_snapshot(
        &core,
        "the backup task",
        Duration::from_secs(30),
        &|snapshot| {
            !snapshot.tasks.iter().any(|task| {
            matches!(&task.kind, TaskKind::Backup { instance, .. } if instance == ENGINE_INSTANCE)
                && task.state == TaskState::Running
        })
        },
    );
    assert!(
        notice_texts(&snapshot)
            .iter()
            .any(|text| text.starts_with(&format!("Backed up {ENGINE_INSTANCE} to dump-"))),
        "{:?}",
        notice_texts(&snapshot)
    );

    // Data added after the dump; Restore with Back up first replaces it and keeps a dump of it.
    let task = add_documents(&again, Some(&key), "books", r#"[{"id":1,"title":"Dune"}]"#);
    assert_eq!(
        wait_for_task(&again, Some(&key), task, &["enqueued", "processing"]),
        "succeeded"
    );
    wait_for_indexes(&core, ENGINE_INSTANCE, &["books=1", "movies=2"]);
    let text = restore(&core, &manual, true);
    assert!(
        text.starts_with(&format!("Restored {ENGINE_INSTANCE} from dump-")),
        "{text}"
    );
    assert!(runs(&core.snapshot(), ENGINE_INSTANCE));
    wait_for_indexes(&core, ENGINE_INSTANCE, &["movies=2"]);
    let backups = wait_for_backups(&core, ENGINE_INSTANCE, 2);
    let before = backups
        .iter()
        .find(|backup| backup.reason == Some(BackupReason::BeforeRestore))
        .expect("Back up first made a dump")
        .path
        .clone();
    // The master key still works after the restore.
    let (status, text) = call(&again, "GET", "/indexes", Some(&key), None);
    assert_eq!(status, 200, "{text}");

    // Restore from file…: a dump picked outside the backup folder.
    let picked_folder = root().join("meilisearch-picked");
    let _ = std::fs::remove_dir_all(&picked_folder);
    std::fs::create_dir_all(&picked_folder).unwrap();
    let picked = picked_folder.join("from-another-computer.dump");
    std::fs::copy(&before, &picked).unwrap();
    let text = restore(&core, &picked, false);
    assert_eq!(
        text,
        format!("Restored {ENGINE_INSTANCE} from from-another-computer.dump.")
    );
    wait_for_indexes(&core, ENGINE_INSTANCE, &["books=1", "movies=2"]);
    assert_eq!(
        wait_for_backups(&core, ENGINE_INSTANCE, 2).len(),
        2,
        "no Back up first, no new dump"
    );

    // A file that is not a dump is refused before anything changes (design updates AP.7).
    let text_file = picked_folder.join("notes.dump");
    std::fs::write(&text_file, b"this is not a dump").unwrap();
    let notices_before = core.snapshot().notices.len();
    core.send(Command::RestoreInstance {
        instance: ENGINE_INSTANCE.to_owned(),
        dump: text_file.clone(),
        backup_first: true,
    });
    let refused = not_a_dump_message(&text_file);
    wait_for_snapshot(&core, "the refusal", Duration::from_secs(10), &|snapshot| {
        snapshot
            .notices
            .iter()
            .skip(notices_before)
            .any(|notice| notice.text == refused)
    });
    let snapshot = core.snapshot();
    assert!(runs(&snapshot, ENGINE_INSTANCE));
    assert!(view(&snapshot, ENGINE_INSTANCE).is_some_and(|view| view.busy.is_none()));
    assert_eq!(
        wait_for_backups(&core, ENGINE_INSTANCE, 2).len(),
        2,
        "no dump before a refused restore"
    );

    // A broken dump (an archive with a metadata.json Meilisearch cannot read): the import fails, the
    // data as it was is back and the instance runs.
    let bad = picked_folder.join("broken.dump");
    write_broken_dump(&bad);
    let text = restore(&core, &bad, false);
    assert!(
        text.starts_with(&format!("{ENGINE_INSTANCE} was not restored.")),
        "{text}"
    );
    assert!(text.contains("the data as it was before is back"), "{text}");
    assert!(runs(&core.snapshot(), ENGINE_INSTANCE));
    wait_for_indexes(&core, ENGINE_INSTANCE, &["books=1", "movies=2"]);

    // Restore on a stopped instance leaves it running with the dump's data.
    core.send(Command::StopInstance(ENGINE_INSTANCE.to_owned()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(30), &|snapshot| {
        stopped(snapshot, ENGINE_INSTANCE)
    });
    let text = restore(&core, &manual, false);
    assert!(text.starts_with("Restored "), "{text}");
    assert!(runs(&core.snapshot(), ENGINE_INSTANCE));
    wait_for_indexes(&core, ENGINE_INSTANCE, &["movies=2"]);

    // Remove instance: the data folder goes, the dumps stay.
    core.send(Command::RemoveInstance {
        instance: ENGINE_INSTANCE.to_owned(),
    });
    wait_for_snapshot(&core, "the removal", Duration::from_secs(60), &|snapshot| {
        view(snapshot, ENGINE_INSTANCE).is_none()
    });
    assert!(
        !paths
            .data()
            .join("databases")
            .join(ENGINE_INSTANCE)
            .exists()
    );
    assert!(
        manual.is_file() && before.is_file(),
        "the dumps were deleted"
    );
    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(paths.instance_backups(ENGINE_INSTANCE));
    let _ = std::fs::remove_dir_all(&picked_folder);
}

/// Returns the catalog entry of a Meilisearch release with its SHA-256 from GitHub's asset
/// digest, for a build the built-in catalog does not list.
///
/// * `version` - the version, such as "1.56.1".
/// * `sha256` - the digest GitHub shows for `meilisearch-windows-amd64.exe`.
/// * `size` - its size in bytes.
fn meilisearch_release(version: &str, sha256: &str, size: u64) -> Release {
    let mut release = Catalog::built_in()
        .unwrap()
        .releases(ComponentKind::Meilisearch)[0]
        .clone();
    release.version = version.to_owned();
    release.urls = vec![format!(
        "https://github.com/meilisearch/meilisearch/releases/download/v{version}/meilisearch-windows-amd64.exe"
    )];
    release.sha256 = Some(sha256.to_owned());
    release.size = Some(size);
    release.end_of_life_mark = false;
    release
}

/// Returns the id of the installed Meilisearch build of a version.
fn build_id(paths: &Paths, version: &str) -> String {
    list_builds(&paths.bin(), ComponentKind::Meilisearch)
        .into_iter()
        .find(|build| build.manifest.version == version)
        .unwrap_or_else(|| panic!("Meilisearch {version} is not installed"))
        .manifest
        .id
}

/// Saves a new build in a stopped instance's Config, as dialog 2.8s does.
fn change_build(core: &CoreHandle, paths: &Paths, version: &str) {
    let snapshot = core.snapshot();
    let config = view(&snapshot, UPGRADE_INSTANCE)
        .unwrap()
        .instance
        .config
        .clone();
    let before = snapshot.notices.len();
    core.send(Command::SetInstanceConfig {
        instance: UPGRADE_INSTANCE.to_owned(),
        config,
        password: PasswordChange::Keep,
        build: Some(build_id(paths, version)),
    });
    let snapshot = wait_for_snapshot(
        core,
        "the saved build",
        Duration::from_secs(30),
        &|snapshot| snapshot.notices.len() > before,
    );
    let text = &snapshot.notices.last().unwrap().text;
    assert!(text.starts_with("Saved the config"), "{text}");
}

/// A newer build of the same line (1.56.1 to 1.56.2), chosen in Config, opens the data with
/// `--upgrade-db`: the data stays and its folder now belongs to the newer build. Going back
/// to the older build is refused at the start with a message that says what to do.
#[test]
#[ignore = "downloads Meilisearch 1.56.1 and 1.56.2 (about 353 MB each) unless installed"]
fn a_newer_build_of_the_same_line_upgrades_the_data() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let older = meilisearch_release(
        "1.56.1",
        "ac6d2506cafe862c93a6add533e125a19852339ec21303413120bde84aad3a48",
        353_019_904,
    );
    let newer = meilisearch_release(
        "1.56.2",
        "9434f678eeebc2d65418d4aa7b09dc99a5ccd0851927fbc0627cb23d011c1da9",
        353_019_392,
    );
    let started = Instant::now();
    ensure_installed(&paths, &older);
    ensure_installed(&paths, &newer);
    println!(
        "Meilisearch 1.56.1 and 1.56.2 ready in {} s",
        started.elapsed().as_secs()
    );
    clear_instance_folders(&paths, UPGRADE_INSTANCE);
    let core = start_engine(&paths);
    core.send(Command::AddInstance {
        engine: Engine::Meilisearch,
        name: UPGRADE_INSTANCE.to_owned(),
        version: older.version,
        port: Some(Port(7957)),
        start_on_open: false,
    });
    let snapshot = wait_for_snapshot(
        &core,
        "the first start",
        Duration::from_secs(60),
        &|snapshot| runs(snapshot, UPGRADE_INSTANCE),
    );
    let instance = view(&snapshot, UPGRADE_INSTANCE).unwrap().instance.clone();
    // The master key is on from Add instance (design updates BG.1).
    let key = master_key(&instance).unwrap().expect("the key is on");
    let task = add_documents(
        &instance,
        Some(&key),
        "movies",
        r#"[{"id":1,"title":"Alpha"},{"id":2,"title":"Beta"}]"#,
    );
    assert_eq!(
        wait_for_task(&instance, Some(&key), task, &["enqueued", "processing"]),
        "succeeded"
    );
    let data = paths.data().join("databases").join(UPGRADE_INSTANCE);
    let data_version = || {
        std::fs::read_to_string(data.join("VERSION"))
            .unwrap()
            .trim()
            .to_owned()
    };
    assert_eq!(data_version(), "1.56.1");
    core.send(Command::StopInstance(UPGRADE_INSTANCE.to_owned()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(30), &|snapshot| {
        stopped(snapshot, UPGRADE_INSTANCE)
    });

    // The newer build upgrades the data folder as it starts.
    change_build(&core, &paths, "1.56.2");
    core.send(Command::StartInstance(UPGRADE_INSTANCE.to_owned()));
    let snapshot = wait_for_snapshot(
        &core,
        "the upgrade start",
        Duration::from_secs(120),
        &|snapshot| runs(snapshot, UPGRADE_INSTANCE),
    );
    let upgraded = view(&snapshot, UPGRADE_INSTANCE).unwrap().instance.clone();
    let (status, text) = call(&upgraded, "GET", "/version", Some(&key), None);
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("\"pkgVersion\":\"1.56.2\""), "{text}");
    assert_eq!(data_version(), "1.56.2");
    wait_for_indexes(&core, UPGRADE_INSTANCE, &["movies=2"]);
    let (status, text) = call(
        &upgraded,
        "GET",
        "/indexes/movies/documents/2",
        Some(&key),
        None,
    );
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("Beta"), "{text}");
    core.send(Command::StopInstance(UPGRADE_INSTANCE.to_owned()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(30), &|snapshot| {
        stopped(snapshot, UPGRADE_INSTANCE)
    });

    // Back to the older build: the start is refused and the data is left alone.
    change_build(&core, &paths, "1.56.1");
    let before = core.snapshot().notices.len();
    core.send(Command::StartInstance(UPGRADE_INSTANCE.to_owned()));
    let snapshot = wait_for_snapshot(
        &core,
        "the refused start",
        Duration::from_secs(60),
        &|snapshot| {
            stopped(snapshot, UPGRADE_INSTANCE)
                && snapshot
                    .notices
                    .iter()
                    .skip(before)
                    .any(|notice| notice.text.contains("cannot start"))
        },
    );
    let refused = snapshot
        .notices
        .iter()
        .skip(before)
        .find(|notice| notice.text.contains("cannot start"))
        .unwrap()
        .text
        .clone();
    println!("refused: {refused}");
    assert!(
        refused.contains("written by Meilisearch 1.56.2"),
        "{refused}"
    );
    assert_eq!(data_version(), "1.56.2");

    core.send(Command::RemoveInstance {
        instance: UPGRADE_INSTANCE.to_owned(),
    });
    wait_for_snapshot(&core, "the removal", Duration::from_secs(60), &|snapshot| {
        view(snapshot, UPGRADE_INSTANCE).is_none()
    });
    drop(core);
}

/// The Laravel project of the Scout test.
const SCOUT_PROJECT: &str = "meili-scout";

/// The instance of the Scout test.
const SCOUT_INSTANCE: &str = "meilisearch-real-scout";

/// A searchable model for the Scout test.
const BOOK_MODEL: &str = r#"<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Laravel\Scout\Searchable;

class Book extends Model
{
    use Searchable;

    protected $fillable = ['title', 'author'];
}
"#;

/// The table of the searchable model.
const BOOK_MIGRATION: &str = r#"<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('books', function (Blueprint $table) {
            $table->id();
            $table->string('title');
            $table->string('author');
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('books');
    }
};
"#;

/// Adds three books without sending them to Meilisearch, so `scout:import` has to.
const SEED_BOOKS: &str = r#"<?php

require __DIR__.'/vendor/autoload.php';
$app = require __DIR__.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

App\Models\Book::withoutSyncingToSearch(function () {
    App\Models\Book::query()->delete();
    App\Models\Book::create(['title' => 'Dune', 'author' => 'Frank Herbert']);
    App\Models\Book::create(['title' => 'Frankenstein', 'author' => 'Mary Shelley']);
    App\Models\Book::create(['title' => 'Emma', 'author' => 'Jane Austen']);
});
echo 'books: '.App\Models\Book::count();
"#;

/// Saves one more book the usual way: Scout sends it to Meilisearch as it is saved.
const ADD_BOOK: &str = r#"<?php

require __DIR__.'/vendor/autoload.php';
$app = require __DIR__.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

App\Models\Book::create(['title' => 'Persuasion', 'author' => 'Jane Austen']);
echo 'books: '.App\Models\Book::count();
"#;

/// A page that searches the books with Scout and returns the titles as JSON.
const SEARCH_ROUTE: &str = r#"

Route::get('/books/search', function (Illuminate\Http\Request $request) {
    return App\Models\Book::search($request->query('q', ''))->get()->pluck('title');
});
"#;

/// Runs a PHP command in a project folder with the environment of the project's terminal
/// (its PHP first on PATH, its php.ini through PHPRC), as a user does in the terminal PenDevo
/// opens.
///
/// * `environment` - the project's terminal environment.
/// * `php` - the project's `php.exe`.
/// * `arguments` - the arguments after `php`.
/// * `folder` - the project folder.
/// * `timeout` - how long it may take.
///
/// Returns the output; a non-zero exit fails the test.
fn php_in_project(
    environment: &[(OsString, OsString)],
    php: &Path,
    arguments: &[&str],
    folder: &Path,
    timeout: Duration,
) -> String {
    let job = Job::new().unwrap();
    let log = root().join(format!("{SCOUT_PROJECT}-php.log"));
    let _ = std::fs::remove_file(&log);
    let child = spawn(&SpawnRequest {
        program: php.to_path_buf(),
        command_line: CommandLine::Arguments(arguments.iter().map(OsString::from).collect()),
        working_dir: folder.to_path_buf(),
        environment: environment.to_vec(),
        output_log: Some(log.clone()),
        job: &job,
        window: Window::Hidden,
    })
    .unwrap();
    let started = Instant::now();
    let code = child.wait(Some(timeout)).unwrap().unwrap_or(u32::MAX);
    let output = std::fs::read_to_string(&log).unwrap_or_default();
    println!(
        "> php {} ({:.1} s, exit {code})\n{}",
        arguments.join(" "),
        started.elapsed().as_secs_f32(),
        output.trim_end()
    );
    assert_eq!(code, 0, "php {} failed:\n{output}", arguments.join(" "));
    output
}

/// Searches the books through the project's page until the titles match.
///
/// * `port` - the project's web server port.
/// * `query` - the search words.
/// * `expected` - the JSON body the page should give.
fn wait_for_search(port: Port, query: &str, expected: &str) {
    let host = format!("{SCOUT_PROJECT}.localhost");
    let path = format!("/books/search?q={query}");
    let started = Instant::now();
    loop {
        let response = http_get(port, &host, &path).expect("the project answers");
        let body = response
            .text
            .split_once("\r\n\r\n")
            .map(|(_, body)| body.trim().to_owned())
            .unwrap_or_default();
        if response.status == 200 && body.contains(expected) {
            println!("{path}: {body}");
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "{path} gave {}:\n{}",
            response.status,
            response.text
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// A Laravel project with Laravel Scout (`laravel/scout` and `meilisearch/meilisearch-php`)
/// searches through a PenDevo Meilisearch instance with the master key on, using the PHP and
/// Composer PenDevo installs: the `.env` lines are the ones Copy .env gives,
/// `php artisan scout:import` fills the index, a page of the running project gets search
/// results back (a typo too), and a model saved later is found as well.
#[test]
#[ignore = "downloads PHP, Node.js, Composer, Laravel with Scout and Meilisearch unless cached"]
fn a_laravel_scout_project_searches_with_the_master_key_on() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24."), (ComponentKind::Composer, "")]);
    let paths = &setup.paths;
    let (_, version) = meilisearch_setup();
    let catalog = Catalog::built_in().unwrap();
    let node = release(&catalog, ComponentKind::Node, "24.");
    let composer = release(&catalog, ComponentKind::Composer, "");

    // The instance, with the master key on.
    let key = "PenDevoScoutKey0123456789";
    let mut instance = fresh_meilisearch(paths, SCOUT_INSTANCE, &version, 7958);
    instance.config.master_key = true;
    instance.config.master_key_secret = Some(Secret::protect(key).unwrap());
    let mut server = MeilisearchServer::new(paths, clock());
    server.start(&mut instance).unwrap();
    let (status, _) = call(&instance, "GET", "/indexes", None, None);
    assert_eq!(status, 401, "the key is on");

    // A new Laravel project, then Scout and the Meilisearch client with Composer.
    let project = create(
        &setup,
        &new_project(
            SCOUT_PROJECT,
            Template::Laravel,
            RuntimeChoice::Php {
                php: setup.php.version.clone(),
                web_server: WebServer {
                    kind: WebServerKind::Apache,
                    version: setup.apache.version.clone(),
                },
                node: Some(node.version),
                workers: 2,
            },
        ),
        ViteFlavour::default(),
        &mut Vec::new(),
    );
    let folder = project.folder.clone();
    let environment = ProjectRunner::terminal_environment(paths, &setup.settings, &project)
        .unwrap()
        .to_list();
    let php = component_dir(&paths.bin(), ComponentKind::Php, &setup.php.version).join("php.exe");
    let composer_phar = component_dir(&paths.bin(), ComponentKind::Composer, &composer.version)
        .join("composer.phar");
    let composer_phar = composer_phar.to_string_lossy().into_owned();
    php_in_project(
        &environment,
        &php,
        &[
            &composer_phar,
            "require",
            "laravel/scout",
            "meilisearch/meilisearch-php",
            "--no-interaction",
            "--no-progress",
        ],
        &folder,
        Duration::from_secs(600),
    );

    // The .env lines of Copy .env, a searchable model and its table.
    let mut env = std::fs::read_to_string(folder.join(".env")).unwrap();
    env.push_str(&format!(
        "\nSCOUT_DRIVER=meilisearch\nMEILISEARCH_HOST=http://127.0.0.1:{}\nMEILISEARCH_KEY={key}\n",
        instance.port.0
    ));
    std::fs::write(folder.join(".env"), env).unwrap();
    std::fs::write(
        folder.join("app").join("Models").join("Book.php"),
        BOOK_MODEL,
    )
    .unwrap();
    std::fs::write(
        folder
            .join("database")
            .join("migrations")
            .join("2026_12_04_000000_create_books_table.php"),
        BOOK_MIGRATION,
    )
    .unwrap();
    let mut routes = std::fs::read_to_string(folder.join("routes").join("web.php")).unwrap();
    routes.push_str(SEARCH_ROUTE);
    std::fs::write(folder.join("routes").join("web.php"), routes).unwrap();
    std::fs::write(folder.join("seed-books.php"), SEED_BOOKS).unwrap();
    std::fs::write(folder.join("add-book.php"), ADD_BOOK).unwrap();
    let timeout = Duration::from_secs(120);
    php_in_project(
        &environment,
        &php,
        &["artisan", "migrate", "--force"],
        &folder,
        timeout,
    );
    let seeded = php_in_project(&environment, &php, &["seed-books.php"], &folder, timeout);
    assert!(seeded.contains("books: 3"), "{seeded}");
    assert!(index_counts(&instance).is_empty(), "nothing was sent yet");

    // scout:import sends the books to Meilisearch.
    let imported = php_in_project(
        &environment,
        &php,
        &["artisan", "scout:import", "App\\Models\\Book"],
        &folder,
        timeout,
    );
    assert!(
        imported.contains("All [App\\Models\\Book] records have been imported"),
        "{imported}"
    );
    let started = Instant::now();
    while index_counts(&instance) != ["books=3"] {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "{:?}",
            index_counts(&instance)
        );
        std::thread::sleep(Duration::from_millis(200));
    }

    // The running project searches through its page.
    let runner = ProjectRunner::prepare(paths, &setup.settings, &project, clock()).unwrap();
    start(&runner);
    let port = project.backend_port();
    wait_for_search(port, "dune", r#"["Dune"]"#);
    wait_for_search(port, "frankenstien", "Frankenstein");
    wait_for_search(port, "austen", r#"["Emma"]"#);

    // A book saved later is sent as it is saved.
    let added = php_in_project(&environment, &php, &["add-book.php"], &folder, timeout);
    assert!(added.contains("books: 4"), "{added}");
    wait_for_search(port, "austen", "Persuasion");
    runner.stop();
    server.stop().unwrap();
}

/// The instance of the key-on test.
const KEY_ON_INSTANCE: &str = "meilisearch-real-key-on";

/// Returns the id of the engine's latest clipboard text, or 0.
fn clipboard_id(core: &CoreHandle) -> u64 {
    core.snapshot()
        .clipboard
        .as_ref()
        .map_or(0, |clipboard| clipboard.id)
}

/// Waits until the engine has handed a new text to the UI for the clipboard, and returns it.
///
/// * `core` - the running engine.
/// * `after` - the id of the clipboard text before the copy was asked.
fn wait_for_clipboard(core: &CoreHandle, after: u64) -> String {
    let snapshot = wait_for_snapshot(core, "the copy", Duration::from_secs(30), &|snapshot| {
        snapshot
            .clipboard
            .as_ref()
            .is_some_and(|clipboard| clipboard.id > after)
    });
    snapshot.clipboard.as_ref().unwrap().text.clone()
}

/// Writes `instances.json` as the PenDevo before step 34.7 wrote it: the instance with its
/// master key off and no `master_key_update_done` field.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn save_as_before_the_update(paths: &Paths, instance: &Instance) {
    save_instances(paths.data(), std::slice::from_ref(instance)).unwrap();
    let file = paths.data().join("instances.json");
    let mut saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let config = saved["instances"][0]["config"].as_object_mut().unwrap();
    assert_eq!(config["master_key"], serde_json::json!(false));
    assert!(config.remove("master_key_update_done").is_some());
    std::fs::write(&file, saved.to_string()).unwrap();
}

/// Step 34.7 (security review M4, design updates BG): an instance made and filled with the
/// master key off before the update turns the key on at its first start after it, once, with
/// the Copy .env toast. Then a request without a key gets 401; the Copy key menu's search key
/// is Meilisearch's default one and can search but not write; Copy .env carries the key; and
/// after the owner turns the key off again, the next start leaves it off and says nothing.
#[test]
#[ignore = "downloads Meilisearch (about 353 MB) unless installed"]
fn an_instance_without_a_key_gets_it_once_at_its_next_start() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = meilisearch_setup();
    clear_instance_folders(&paths, KEY_ON_INSTANCE);

    // Before the update: the instance runs with the key off and gets documents.
    let mut old = fresh_meilisearch(&paths, KEY_ON_INSTANCE, &version, 7959);
    let mut server = MeilisearchServer::new(&paths, clock());
    server.start(&mut old).unwrap();
    let task = add_documents(
        &old,
        None,
        "movies",
        r#"[{"id":1,"title":"Alpha"},{"id":2,"title":"Beta"}]"#,
    );
    assert_eq!(
        wait_for_task(&old, None, task, &["enqueued", "processing"]),
        "succeeded"
    );
    let pid = server.status().unwrap().pid.unwrap();
    server.stop().unwrap();
    wait_for_exit(pid);
    save_as_before_the_update(&paths, &old);
    let core = start_engine_as_saved(&paths);

    // The first start after the update turns the key on, with the one-time toast.
    core.send(Command::StartInstance(KEY_ON_INSTANCE.to_owned()));
    let snapshot = wait_for_snapshot(&core, "the start", Duration::from_secs(60), &|snapshot| {
        runs(snapshot, KEY_ON_INSTANCE)
    });
    let instance = view(&snapshot, KEY_ON_INSTANCE).unwrap().instance.clone();
    assert!(instance.config.master_key && instance.config.master_key_update_done);
    let notice = snapshot
        .notices
        .iter()
        .find(|notice| notice.text.contains("now needs a key"))
        .expect("the key-on toast");
    let line = version_line(Engine::Meilisearch, &version);
    assert_eq!(
        notice.text,
        format!(
            "Meilisearch {line} now needs a key. Copy .env again for the projects that use it."
        )
    );
    assert_eq!(notice.level, NoticeLevel::Warning);
    assert_eq!(
        notice.action,
        Some(NoticeAction::CopyMeilisearchEnv(KEY_ON_INSTANCE.to_owned()))
    );
    let saved = load_instances(paths.data()).unwrap();
    assert!(saved[0].config.master_key && saved[0].config.master_key_update_done);

    // Without the key: 401. With it: the documents made before the update are there.
    let key = master_key(&instance).unwrap().expect("the key is on");
    let (status, text) = call(&instance, "GET", "/indexes", None, None);
    assert_eq!(status, 401, "{text}");
    let (status, text) = call(
        &instance,
        "GET",
        "/indexes/movies/documents/2",
        Some(&key),
        None,
    );
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("Beta"), "{text}");

    // Copy .env carries the key, as the toast's Copy .env copies it.
    let lines = meilisearch_env_lines(&instance, true);
    println!("{}", meilisearch_env_lines(&instance, false));
    assert!(
        lines.contains(&format!("MEILISEARCH_KEY={key}\n")),
        "the .env lines have no key"
    );

    // The search key: Meilisearch's default one, read with the master key.
    let search_key = read_search_key(&instance)
        .unwrap()
        .expect("Meilisearch made its default search key");
    assert_ne!(search_key, key);
    core.send(Command::ReadSearchKey(KEY_ON_INSTANCE.to_owned()));
    wait_for_snapshot(
        &core,
        "the search key check",
        Duration::from_secs(30),
        &|snapshot| {
            view(snapshot, KEY_ON_INSTANCE)
                .is_some_and(|view| view.search_key == Some(SearchKeyState::Found))
        },
    );
    let before = clipboard_id(&core);
    core.send(Command::CopyMeilisearchKey {
        instance: KEY_ON_INSTANCE.to_owned(),
        key: MeilisearchKey::Search,
    });
    assert!(
        wait_for_clipboard(&core, before) == search_key,
        "not the search key"
    );
    assert!(notice_texts(&core.snapshot()).contains(&"Search key copied.".to_owned()));
    let before = clipboard_id(&core);
    core.send(Command::CopyMeilisearchKey {
        instance: KEY_ON_INSTANCE.to_owned(),
        key: MeilisearchKey::Master,
    });
    assert!(
        wait_for_clipboard(&core, before) == key,
        "not the master key"
    );
    assert!(notice_texts(&core.snapshot()).contains(&"Master key copied.".to_owned()));

    // The search key searches but cannot write.
    let (status, text) = call(
        &instance,
        "POST",
        "/indexes/movies/search",
        Some(&search_key),
        Some(r#"{"q":"Alpha"}"#),
    );
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("Alpha"), "{text}");
    let (status, text) = call(
        &instance,
        "POST",
        "/indexes/movies/documents",
        Some(&search_key),
        Some(r#"[{"id":3,"title":"Gamma"}]"#),
    );
    assert_eq!(status, 403, "{text}");

    // The owner turns the key off again: the next start leaves it off and says nothing.
    let open = set_master_key(&core, KEY_ON_INSTANCE, false);
    assert!(!open.config.master_key);
    core.send(Command::StopInstance(KEY_ON_INSTANCE.to_owned()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(30), &|snapshot| {
        stopped(snapshot, KEY_ON_INSTANCE)
    });
    core.send(Command::StartInstance(KEY_ON_INSTANCE.to_owned()));
    let snapshot = wait_for_snapshot(&core, "the start", Duration::from_secs(60), &|snapshot| {
        runs(snapshot, KEY_ON_INSTANCE)
    });
    let instance = view(&snapshot, KEY_ON_INSTANCE).unwrap().instance.clone();
    assert!(!instance.config.master_key, "the owner's choice is kept");
    let (status, text) = call(&instance, "GET", "/indexes", None, None);
    assert_eq!(status, 200, "{text}");
    let toasts = notice_texts(&snapshot)
        .into_iter()
        .filter(|text| text.contains("now needs a key"))
        .count();
    assert_eq!(toasts, 1, "the toast came only once");
    assert!(!load_instances(paths.data()).unwrap()[0].config.master_key);

    core.send(Command::StopInstance(KEY_ON_INSTANCE.to_owned()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(30), &|snapshot| {
        stopped(snapshot, KEY_ON_INSTANCE)
    });
    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    clear_instance_folders(&paths, KEY_ON_INSTANCE);
}
