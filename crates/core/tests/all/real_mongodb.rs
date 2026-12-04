//! Milestone 17 with the real downloads. Step 17.2: a MongoDB series, MongoDB Shell and
//! MongoDB Database Tools install from the built-in catalog, without the debug symbols and the
//! other files PenDevo leaves out of the server zip, and each program reports its version.
//! Step 17.4: an instance starts, keeps its data across a graceful stop and is re-attached;
//! authentication turns on and off with `pendevo_admin`; databases and users; a backup and
//! its import from `.archive.gz`, `.archive` and a zipped `mongodump` folder, with the
//! Database Tools fetched on first use.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test all real_mongodb:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pendevo_core::builds::list_builds;
use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::{Step, component_dir};
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::backup::{MONGODB_BACKUP_SUFFIX, new_backup_path_with};
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{LocalTime, process_identity};
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::runtime::mongodb::{
    DumpKind, ImportInput, MongodbServer, change_access, create_database, create_user, delete_user,
    drop_database, dump_database, import_dump, install_newest, installed_client, list_databases,
    reset_password, run_script,
};
use pendevo_core::services::mongodb::mongod_log;

use crate::common::{clock, ensure_installed, release, root, run_program};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Returns the bytes of every file under a folder.
fn folder_size(folder: &Path) -> u64 {
    let mut total = 0;
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            total += folder_size(&entry.path());
        } else {
            total += entry.metadata().unwrap().len();
        }
    }
    total
}

/// Returns the names of every file under a folder, relative to it, with `/`.
fn file_names(folder: &Path, prefix: &str) -> Vec<String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type().unwrap().is_dir() {
            names.extend(file_names(&entry.path(), &format!("{name}/")));
        } else {
            names.push(name);
        }
    }
    names
}

/// Installs a release and runs one of its programs with `--version`.
///
/// * `paths` - the data folder.
/// * `release` - the release.
/// * `program` - the program inside the build.
///
/// Returns the build folder and what the program printed.
fn install_and_run(
    paths: &Paths,
    release: &Release,
    program: &str,
) -> (std::path::PathBuf, String) {
    ensure_installed(paths, release);
    let bin = paths.bin();
    let listed = list_builds(&bin, release.kind)
        .into_iter()
        .any(|build| build.manifest.version == release.version);
    assert!(listed, "{} {} is not listed", release.kind, release.version);
    let folder = component_dir(&bin, release.kind, &release.version);
    let (code, output) = run_program(
        &folder.join(program),
        &["--version"],
        &root().join("mongodb-version-check"),
        &[],
        Duration::from_secs(60),
    );
    assert_eq!(code, 0, "{program} --version: {output}");
    (folder, output)
}

#[test]
#[ignore = "downloads MongoDB 8.0 (about 810 MB), MongoDB Shell (63 MB) and Database Tools (46 MB) unless installed"]
fn mongodb_mongosh_and_database_tools_install_and_run() {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();

    let server = release(&catalog, ComponentKind::Mongodb, "8.0.");
    assert!(server.version.starts_with("8.0."));
    assert!(!server.end_of_life);
    let (folder, output) = install_and_run(&paths, &server, "bin\\mongod.exe");
    assert!(
        output.contains(&format!("db version v{}", server.version)),
        "mongod --version printed: {output}"
    );
    let files = file_names(&folder, "");
    for left_out in [
        "bin/mongod.pdb",
        "bin/mongos.exe",
        "bin/mongos.pdb",
        "bin/Install-Compass.ps1",
        "bin/vc_redist.x64.exe",
    ] {
        assert!(
            !files.iter().any(|name| name == left_out),
            "{left_out} was installed"
        );
    }
    assert!(
        !files.iter().any(|name| name.ends_with(".pdb")),
        "{files:?}"
    );
    println!(
        "MongoDB {} installed: {} bytes in {} files: {files:?}",
        server.version,
        folder_size(&folder),
        files.len()
    );

    let shells = catalog.releases(ComponentKind::Mongosh);
    assert_eq!(shells.len(), 1, "only the newest MongoDB Shell is offered");
    let shell = shells[0].clone();
    let (folder, output) = install_and_run(&paths, &shell, "bin\\mongosh.exe");
    assert_eq!(output.trim(), shell.version);
    println!(
        "MongoDB Shell {} installed: {} bytes",
        shell.version,
        folder_size(&folder)
    );

    let tool_releases = catalog.releases(ComponentKind::MongodbTools);
    assert_eq!(
        tool_releases.len(),
        1,
        "only the newest Database Tools are offered"
    );
    let tools = tool_releases[0].clone();
    let (folder, output) = install_and_run(&paths, &tools, "bin\\mongodump.exe");
    assert!(
        output.contains(&format!("mongodump version: {}", tools.version)),
        "mongodump --version printed: {output}"
    );
    let (code, output) = run_program(
        &folder.join("bin").join("mongorestore.exe"),
        &["--version"],
        &root().join("mongodb-version-check"),
        &[],
        Duration::from_secs(60),
    );
    assert_eq!(code, 0, "{output}");
    assert!(output.contains(&tools.version), "{output}");
    println!(
        "MongoDB Database Tools {} installed: {} bytes",
        tools.version,
        folder_size(&folder)
    );
}

/// Installs MongoDB 8.0 and MongoDB Shell (the newest, as the first MongoDB instance does).
///
/// Returns the app folders and the installed MongoDB version.
fn mongodb_setup() -> (Paths, String) {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let server = release(&catalog, ComponentKind::Mongodb, "8.0.");
    ensure_installed(&paths, &server);
    install_newest(
        &paths,
        &catalog,
        ComponentKind::Mongosh,
        &Downloader::new(),
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    (paths, server.version)
}

/// Returns a new, never started MongoDB instance whose folders are removed.
///
/// * `paths` - the app folders.
/// * `name` - the instance name.
/// * `version` - an installed version.
/// * `port` - its port.
/// * `auth` - whether authentication is on.
fn fresh_instance(paths: &Paths, name: &str, version: &str, port: u16, auth: bool) -> Instance {
    let instance = Instance {
        pinned_build: None,
        name: name.to_owned(),
        engine: Engine::Mongodb,
        version: version.to_owned(),
        port: Port(port),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: InstanceConfig {
            auth,
            ..InstanceConfig::default()
        },
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(paths.data()));
    let _ = std::fs::remove_dir_all(paths.instance_logs(name));
    let _ = std::fs::remove_dir_all(paths.instance_etc(name));
    let _ = std::fs::remove_dir_all(paths.instance_backups(name));
    instance
}

/// Runs a script as PenDevo does and returns what it printed, trimmed.
fn shell(paths: &Paths, instance: &Instance, script: &str) -> String {
    run_script(paths, instance, script, &[])
        .unwrap()
        .trim()
        .to_owned()
}

/// Returns the names of the instance's databases.
fn database_names(paths: &Paths, instance: &Instance) -> Vec<String> {
    list_databases(paths, instance)
        .unwrap()
        .into_iter()
        .map(|database| database.name)
        .collect()
}

/// Runs a script through mongosh the way a project connects: with a user and password in the
/// URL, or with none.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
/// * `credentials` - the user and password, or `None`.
/// * `database` - the database to connect to.
/// * `script` - what to run.
///
/// Returns what it printed, or the output when it failed.
fn connect(
    paths: &Paths,
    instance: &Instance,
    credentials: Option<(&str, &str)>,
    database: &str,
    script: &str,
) -> Result<String, String> {
    let shell = installed_client(paths, ComponentKind::Mongosh)
        .unwrap()
        .join("bin")
        .join("mongosh.exe");
    let url = match credentials {
        Some((user, password)) => format!(
            "mongodb://{user}:{password}@127.0.0.1:{}/{database}?authSource=admin",
            instance.port.0
        ),
        None => format!("mongodb://127.0.0.1:{}/{database}", instance.port.0),
    };
    let home = paths.run().join("mongosh");
    let output = std::process::Command::new(shell)
        .args([url.as_str(), "--quiet", "--norc", "--eval", script])
        .env("APPDATA", home.join("Roaming"))
        .env("LOCALAPPDATA", home.join("Local"))
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() {
        Ok(text.trim().to_owned())
    } else {
        Err(text)
    }
}

/// Returns whether the server's log says it shut down on request, not killed.
fn shut_down_cleanly(paths: &Paths, instance: &Instance) -> bool {
    shut_down_cleanly_since(paths, instance, 0)
}

/// Returns whether the lines the server's log got after `start` say it shut down on
/// request, not killed.
fn shut_down_cleanly_since(paths: &Paths, instance: &Instance, start: usize) -> bool {
    let log = std::fs::read(mongod_log(paths, instance)).unwrap_or_default();
    let added = String::from_utf8_lossy(&log[start.min(log.len())..]).into_owned();
    added.contains("mongod shutdown complete") && added.contains("\"exitCode\":0")
}

/// Waits until a process has ended.
fn wait_for_exit(pid: u32) {
    let started = Instant::now();
    while process_identity(pid).is_ok() && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        process_identity(pid).is_err(),
        "mongod.exe {pid} still runs"
    );
}

#[test]
#[ignore = "downloads MongoDB 8.0 and MongoDB Shell unless installed"]
fn an_instance_starts_keeps_its_data_and_is_re_attached() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = mongodb_setup();
    let paths = &paths;
    let mut instance = fresh_instance(paths, "mongodb-real-start", &version, 27951, false);
    let mut server = MongodbServer::new(paths, clock());
    let made = Arc::new(AtomicBool::new(false));
    let made_flag = Arc::clone(&made);
    server
        .start_reporting(&mut instance, &move || {
            made_flag.store(true, Ordering::SeqCst);
        })
        .unwrap();
    assert!(instance.initialized);
    assert!(made.load(Ordering::SeqCst), "the data folder was made");
    assert!(
        instance
            .data_folder(paths.data())
            .join("storage.bson")
            .is_file()
    );
    assert_eq!(
        shell(paths, &instance, "print(db.version());"),
        version,
        "the server runs the instance's build"
    );

    create_database(paths, &instance, "shop").unwrap();
    let again = create_database(paths, &instance, "shop")
        .unwrap_err()
        .to_string();
    assert!(
        again.contains("already has a database named shop"),
        "{again}"
    );
    shell(
        paths,
        &instance,
        "db.getSiblingDB('shop').items.insertMany([{ name: 'café' }, { name: 'tea' }]);",
    );
    let databases = list_databases(paths, &instance).unwrap();
    assert_eq!(databases.len(), 1, "{databases:?}");
    assert_eq!(databases[0].name, "shop");
    assert!(databases[0].size_bytes > 0, "{databases:?}");

    // A graceful stop keeps the data.
    let pid = server.status().unwrap().pid.unwrap();
    server.stop().unwrap();
    wait_for_exit(pid);
    assert!(
        shut_down_cleanly(paths, &instance),
        "the stop was not graceful"
    );
    assert!(ports::is_free(instance.port));
    server.start(&mut instance).unwrap();
    assert_eq!(
        shell(
            paths,
            &instance,
            "print(db.getSiblingDB('shop').items.find().sort({ _id: 1 }).toArray().map(function (item) { return item.name; }).join(','));"
        ),
        "café,tea"
    );

    // A MongoDB left by an earlier PenDevo session is taken over and stopped gracefully.
    let pid = server.status().unwrap().pid.unwrap();
    std::mem::forget(server);
    let log_start = std::fs::read(mongod_log(paths, &instance)).unwrap().len();
    let mut adopted = MongodbServer::new(paths, clock());
    let status = adopted.adopt(&instance, pid).unwrap();
    assert_eq!(status.state.kind(), StateKind::Running);
    assert_eq!(status.pid, Some(pid));
    assert_eq!(database_names(paths, &instance), ["shop"]);
    drop_database(paths, &instance, "shop").unwrap();
    assert!(database_names(paths, &instance).is_empty());
    adopted.stop().unwrap();
    wait_for_exit(pid);
    assert!(
        shut_down_cleanly_since(paths, &instance, log_start),
        "the re-attached server was not stopped gracefully"
    );
    assert!(ports::is_free(instance.port));
}

#[test]
#[ignore = "downloads MongoDB 8.0 and MongoDB Shell unless installed"]
fn authentication_turns_on_and_off_with_pendevo_admin() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = mongodb_setup();
    let paths = &paths;
    let mut instance = fresh_instance(paths, "mongodb-real-auth", &version, 27952, false);
    let mut server = MongodbServer::new(paths, clock());
    server.start(&mut instance).unwrap();
    assert!(instance.admin_password.is_none());

    // With authentication off anyone on the computer connects, and users can still be made.
    create_database(paths, &instance, "shop").unwrap();
    create_database(paths, &instance, "blog").unwrap();
    shell(
        paths,
        &instance,
        "db.getSiblingDB('shop').items.insertMany([{ n: 1 }, { n: 2 }]); db.getSiblingDB('blog').posts.insertOne({ n: 1 });",
    );
    create_user(
        paths,
        &instance,
        "shop_user",
        "s3cret-pass",
        &Access::Databases(vec!["shop".to_owned()]),
    )
    .unwrap();
    assert_eq!(
        connect(paths, &instance, None, "shop", "db.items.countDocuments()"),
        Ok("2".to_owned())
    );

    // On: pendevo_admin is made before the restart with authorization enabled.
    let status = server.set_authentication(&mut instance, true).unwrap();
    assert_eq!(status.unwrap().state.kind(), StateKind::Running);
    assert!(instance.config.auth);
    assert!(instance.admin_password.is_some());
    let cfg = std::fs::read_to_string(pendevo_core::services::mongodb::mongod_cfg_path(
        paths, &instance,
    ))
    .unwrap();
    assert!(cfg.contains("authorization: enabled"), "{cfg}");
    let anonymous = connect(paths, &instance, None, "shop", "db.items.countDocuments()");
    assert!(
        anonymous
            .as_ref()
            .is_err_and(|output| output.contains("requires authentication")),
        "{anonymous:?}"
    );
    let mut names = database_names(paths, &instance);
    names.sort();
    assert_eq!(names, ["blog", "shop"], "PenDevo works as pendevo_admin");
    let user = Some(("shop_user", "s3cret-pass"));
    assert_eq!(
        connect(paths, &instance, user, "shop", "db.items.countDocuments()"),
        Ok("2".to_owned())
    );
    let blog = connect(paths, &instance, user, "blog", "db.posts.countDocuments()");
    assert!(
        blog.as_ref()
            .is_err_and(|output| output.contains("not authorized")),
        "{blog:?}"
    );

    // Edit access, Reset password.
    change_access(paths, &instance, "shop_user", &Access::All).unwrap();
    assert_eq!(
        connect(paths, &instance, user, "blog", "db.posts.countDocuments()"),
        Ok("1".to_owned())
    );
    reset_password(paths, &instance, "shop_user", "new-pass-2").unwrap();
    let old = connect(paths, &instance, user, "shop", "db.items.countDocuments()");
    assert!(
        old.as_ref()
            .is_err_and(|output| output.contains("Authentication failed")),
        "{old:?}"
    );
    let user = Some(("shop_user", "new-pass-2"));
    assert_eq!(
        connect(paths, &instance, user, "shop", "db.items.countDocuments()"),
        Ok("2".to_owned())
    );

    // A stop with authentication on is still graceful (it signs in), and a start signs in.
    let pid = server.status().unwrap().pid.unwrap();
    server.stop().unwrap();
    wait_for_exit(pid);
    assert!(shut_down_cleanly(paths, &instance));
    server.start(&mut instance).unwrap();

    // Off: only a restart; every user stays.
    server.set_authentication(&mut instance, false).unwrap();
    assert!(!instance.config.auth);
    assert_eq!(
        connect(paths, &instance, None, "shop", "db.items.countDocuments()"),
        Ok("2".to_owned())
    );
    let users = shell(
        paths,
        &instance,
        "print(db.getSiblingDB('admin').getUsers().users.map(function (entry) { return entry.user; }).sort().join(','));",
    );
    assert_eq!(users, "pendevo_admin,shop_user");

    // Turned on while stopped, with pendevo_admin gone: the next start makes it again.
    shell(
        paths,
        &instance,
        "db.getSiblingDB('admin').dropUser('pendevo_admin');",
    );
    server.stop().unwrap();
    assert_eq!(
        server.set_authentication(&mut instance, true).unwrap(),
        None
    );
    server.start(&mut instance).unwrap();
    let anonymous = connect(paths, &instance, None, "shop", "db.items.countDocuments()");
    assert!(anonymous.is_err(), "{anonymous:?}");
    assert_eq!(
        shell(
            paths,
            &instance,
            "print(db.getSiblingDB('shop').items.countDocuments());"
        ),
        "2"
    );

    delete_user(paths, &instance, "shop_user").unwrap();
    let gone = connect(paths, &instance, user, "shop", "db.items.countDocuments()");
    assert!(gone.is_err(), "{gone:?}");
    let pid = server.status().unwrap().pid.unwrap();
    server.stop().unwrap();
    wait_for_exit(pid);
    assert!(shut_down_cleanly(paths, &instance));
}

/// Returns the number of documents in each collection of a database, as "items:2,a.b:1".
fn counts(paths: &Paths, instance: &Instance, database: &str) -> String {
    shell(
        paths,
        instance,
        &format!(
            "const target = db.getSiblingDB('{database}'); print(target.getCollectionNames().filter(function (name) {{ return name !== '_pendevo'; }}).sort().map(function (name) {{ return name + ':' + target.getCollection(name).countDocuments(); }}).join(','));"
        ),
    )
}

/// Imports a dump and returns the result.
fn import(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    file: &Path,
    drop_first: bool,
) -> Result<u64, String> {
    let read_bytes = Arc::new(AtomicU64::new(0));
    let result = import_dump(
        paths,
        instance,
        database,
        ImportInput {
            file: file.to_path_buf(),
            kind: DumpKind::of(file).unwrap(),
            drop_first,
            read_bytes: Arc::clone(&read_bytes),
            on_progress: Box::new(|_| {}),
        },
        &Arc::new(AtomicBool::new(false)),
    );
    result
        .map(|()| read_bytes.load(Ordering::Relaxed))
        .map_err(|error| error.to_string())
}

/// Zips a folder's files under a name inside the zip.
fn zip_folder(folder: &Path, inside: &str, target: &Path) {
    let mut writer = zip::ZipWriter::new(std::fs::File::create(target).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{inside}/{}", entry.file_name().to_string_lossy());
        writer.start_file(name, options).unwrap();
        writer
            .write_all(&std::fs::read(entry.path()).unwrap())
            .unwrap();
    }
    writer.finish().unwrap();
}

#[test]
#[ignore = "downloads MongoDB 8.0, MongoDB Shell unless installed, and MongoDB Database Tools every run"]
fn backup_and_import_round_trip_with_database_tools_fetched_on_first_use() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (paths, version) = mongodb_setup();
    let paths = &paths;
    // Authentication on from the first start: pendevo_admin is made before it is needed.
    let mut instance = fresh_instance(paths, "mongodb-real-backup", &version, 27953, true);
    let mut server = MongodbServer::new(paths, clock());
    server.start(&mut instance).unwrap();
    assert!(instance.admin_password.is_some());
    assert!(connect(paths, &instance, None, "admin", "db.getUsers()").is_err());
    create_database(paths, &instance, "shop").unwrap();
    shell(
        paths,
        &instance,
        "db.getSiblingDB('shop').items.insertMany([{ name: 'café' }, { name: 'tea' }]); db.getSiblingDB('shop').getCollection('a.b').insertOne({ x: 1 });",
    );
    assert_eq!(counts(paths, &instance, "shop"), "a.b:1,items:2");

    // No Database Tools yet: Back up needs them, and the first one fetches the newest.
    for build in list_builds(&paths.bin(), ComponentKind::MongodbTools) {
        std::fs::remove_dir_all(&build.folder).unwrap();
    }
    assert!(installed_client(paths, ComponentKind::MongodbTools).is_none());
    let folder = paths.instance_backups(&instance.name);
    let time = LocalTime {
        year: 2026,
        month: 12,
        day: 4,
        hour: 9,
        minute: 30,
    };
    let target = new_backup_path_with(&folder, "shop", &time, MONGODB_BACKUP_SUFFIX);
    let missing = dump_database(paths, &instance, "shop", &target, &AtomicBool::new(false))
        .unwrap_err()
        .to_string();
    assert!(
        missing.contains("Database Tools are not installed"),
        "{missing}"
    );
    let catalog = Catalog::built_in().unwrap();
    let mut downloaded = (0, None);
    install_newest(
        paths,
        &catalog,
        ComponentKind::MongodbTools,
        &Downloader::new(),
        &mut |step| {
            if let Step::Downloading { done, total } = step {
                downloaded = (done, total);
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    println!(
        "Database Tools: {} of {:?} bytes downloaded",
        downloaded.0, downloaded.1
    );
    assert!(downloaded.0 > 10_000_000, "{downloaded:?}");
    assert!(installed_client(paths, ComponentKind::MongodbTools).is_some());

    dump_database(paths, &instance, "shop", &target, &AtomicBool::new(false)).unwrap();
    assert!(target.is_file());
    assert!(
        target
            .to_string_lossy()
            .ends_with("shop-2026-12-04-0930.archive.gz")
    );
    assert!(!PathBuf::from(format!("{}.part", target.display())).exists());
    let size = std::fs::metadata(&target).unwrap().len();

    // .archive.gz into another database, its whole file read.
    create_database(paths, &instance, "shop_copy").unwrap();
    assert_eq!(
        import(paths, &instance, "shop_copy", &target, true),
        Ok(size)
    );
    assert_eq!(counts(paths, &instance, "shop_copy"), "a.b:1,items:2");
    // Without Drop all collections first, the same documents stop the import.
    let twice = import(paths, &instance, "shop_copy", &target, false).unwrap_err();
    assert!(twice.contains("mongorestore stopped the import"), "{twice}");
    assert!(twice.contains("duplicate key"), "{twice}");
    assert_eq!(
        import(paths, &instance, "shop_copy", &target, true),
        Ok(size)
    );
    assert_eq!(counts(paths, &instance, "shop_copy"), "a.b:1,items:2");

    // A plain .archive.
    let plain = paths.run().join("mongodb-real-shop.archive");
    let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&target).unwrap());
    let mut output = std::fs::File::create(&plain).unwrap();
    std::io::copy(&mut decoder, &mut output).unwrap();
    drop(output);
    assert!(import(paths, &instance, "shop_plain", &plain, false).is_ok());
    assert_eq!(counts(paths, &instance, "shop_plain"), "a.b:1,items:2");
    let _ = std::fs::remove_file(&plain);

    // A zipped mongodump folder (gzipped files, as mongodump --gzip --out makes them).
    let out = paths.run().join("mongodb-real-dump");
    let _ = std::fs::remove_dir_all(&out);
    let tools = installed_client(paths, ComponentKind::MongodbTools).unwrap();
    let password = instance.admin_password.as_ref().unwrap().reveal().unwrap();
    let (code, output) = run_program(
        &tools.join("bin").join("mongodump.exe"),
        &[
            "--host=127.0.0.1",
            &format!("--port={}", instance.port.0),
            "--username=pendevo_admin",
            &format!("--password={password}"),
            "--authenticationDatabase=admin",
            "--db=shop",
            "--gzip",
            &format!("--out={}", out.display()),
        ],
        &root().join("mongodb-version-check"),
        &[],
        Duration::from_secs(120),
    );
    assert_eq!(code, 0, "{output}");
    let zipped = paths.run().join("mongodb-real-dump.zip");
    zip_folder(&out.join("shop"), "dump/shop", &zipped);
    let _ = std::fs::remove_dir_all(&out);
    assert!(import(paths, &instance, "shop_zip", &zipped, true).is_ok());
    assert_eq!(counts(paths, &instance, "shop_zip"), "a.b:1,items:2");
    let _ = std::fs::remove_file(&zipped);
    let leftovers: Vec<String> = std::fs::read_dir(paths.run())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("mongodb-real-backup-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temporary files were left: {leftovers:?}"
    );

    let pid = server.status().unwrap().pid.unwrap();
    server.stop().unwrap();
    wait_for_exit(pid);
    assert!(shut_down_cleanly(paths, &instance));
}
