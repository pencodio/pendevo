//! Roadmap step 18.2 for real: the newest Meilisearch of the built-in catalog downloads from
//! GitHub, passes its SHA-256 check, lands as one program in `bin\meilisearch\meilisearch-<version>`,
//! prints its version, and PenDevo recognises the build when it scans `bin`. Step 18.3: an
//! instance starts with the Config fields, keeps its data through a stop (also one that cuts
//! off an indexing task) and is re-attached; the master key turns on and off with the
//! dashboard working both ways; a dump is made and restored, with Back up first, on a stopped
//! instance too, and a bad dump puts the data as it was back.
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

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pendevo_core::api::BackupReason;
use pendevo_core::builds::detect::{Detector, Health, SystemDetector};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::verify::sha256_file;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::backup::{
    MEILISEARCH_BACKUP_SUFFIX, MEILISEARCH_DUMP_NAME, list_backups, new_backup_path,
};
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::databases::secret::Secret;
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{local_time_now, process_identity};
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::runtime::meilisearch::{MeilisearchServer, list_indexes, make_dump};
use pendevo_core::services::meilisearch::{
    meilisearch_config_path, meilisearch_dump_dir, meilisearch_log,
};

use crate::common::{clock, ensure_installed, release, root, run_program};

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

/// Returns a new, never started Meilisearch instance whose folders are removed.
///
/// * `paths` - the app folders.
/// * `name` - the instance name.
/// * `version` - an installed version.
/// * `port` - its port.
fn fresh_instance(paths: &Paths, name: &str, version: &str, port: u16) -> Instance {
    let instance = Instance {
        pinned_build: None,
        name: name.to_owned(),
        engine: Engine::Meilisearch,
        version: version.to_owned(),
        port: Port(port),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: InstanceConfig::default(),
    };
    let data = instance.data_folder(paths.data());
    for folder in [
        data.clone(),
        with_name_suffix(&data, ".before-restore"),
        with_name_suffix(&data, ".replaced"),
        paths.instance_logs(name),
        paths.instance_etc(name),
        paths.instance_backups(name),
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

/// Waits until a process has ended.
fn wait_for_exit(pid: u32) {
    let started = Instant::now();
    while process_identity(pid).is_ok() && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        process_identity(pid).is_err(),
        "meilisearch.exe {pid} still runs"
    );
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
    let mut instance = fresh_instance(paths, "meilisearch-real-start", &version, 7951);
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
    let mut instance = fresh_instance(paths, "meilisearch-real-key", &version, 7952);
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
    let mut instance = fresh_instance(paths, "meilisearch-real-dump", &version, 7953);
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
    let mut empty = fresh_instance(paths, "meilisearch-real-dump-new", &version, 7954);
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
