//! Milestone 13 with the real PostgreSQL builds from EDB: every series installs without
//! pgAdmin, starts, keeps its data across a graceful stop, takes its config fields and override
//! (which cannot move the port or data folder), creates databases and users that sign in with
//! their password, backs up and imports; the engine drives the same steps; Adminer signs in
//! through `pgsql`; a PostgreSQL left by an earlier session is re-attached and stopped.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test all real_postgres:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pendevo_core::api::{Command, CoreHandle, ImportSource, ProcessState, Snapshot, TaskState};
use pendevo_core::builds::list_builds;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::databases::postgres;
use pendevo_core::databases::tools::{adminer_has_postgresql, adminer_query};
use pendevo_core::paths::Paths;
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::process::supervisor::Service;
use pendevo_core::runtime::database_helpers::parse_database_sizes;
use pendevo_core::runtime::postgres::{
    ImportInput, LIST_DATABASES_SQL, PostgresServer, dump_database, import_sql, list_databases,
    run_sql,
};
use pendevo_core::runtime::shared::adminer_spec;
use pendevo_core::services::postgres::{postgres_log, postgres_override_path};

use crate::common::{clock, ensure_installed, release, root, setup};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "downloads every PostgreSQL series (about 1.9 GB) unless they are cached"]
fn every_series_installs_without_pgadmin() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let releases = catalog.releases(ComponentKind::Postgresql);
    assert_eq!(releases.len(), 6);
    for release in &releases {
        ensure_installed(&paths, release);
    }
    let builds = list_builds(&paths.bin(), ComponentKind::Postgresql);
    for release in &releases {
        let build = builds
            .iter()
            .find(|build| build.manifest.version == release.version)
            .unwrap_or_else(|| panic!("PostgreSQL {} is not listed", release.version));
        assert!(build.folder.join("bin").join("postgres.exe").is_file());
        assert!(build.folder.join("share").is_dir());
        for skipped in ["pgAdmin 4", "StackBuilder", "doc"] {
            assert!(
                !build.folder.join(skipped).exists(),
                "{skipped} was unpacked for {}",
                release.version
            );
        }
    }
}

/// Returns a new, never started PostgreSQL instance whose folders are removed.
///
/// * `paths` - the app folders.
/// * `name` - the instance name.
/// * `version` - an installed version.
/// * `port` - its port.
/// * `config` - its config.
fn fresh_instance(
    paths: &Paths,
    name: &str,
    version: &str,
    port: u16,
    config: InstanceConfig,
) -> Instance {
    let instance = Instance {
        pinned_build: None,
        name: name.to_owned(),
        engine: Engine::Postgresql,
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
    instance
}

/// Returns the one value a query prints, trimmed.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
/// * `sql` - the query.
fn value(paths: &Paths, instance: &Instance, sql: &str) -> String {
    run_sql(paths, instance, sql).unwrap().trim().to_owned()
}

/// Checks one series end to end: initdb, config fields and override, a database and a user,
/// a graceful stop that keeps the data, a backup and its import into a new database.
///
/// * `prefix` - the series.
/// * `port` - the instance port.
fn series_runs(prefix: &str, port: u16) {
    let setup = setup(&[(ComponentKind::Postgresql, prefix)]);
    let catalog = Catalog::built_in().unwrap();
    let version = release(&catalog, ComponentKind::Postgresql, prefix).version;
    let paths = &setup.paths;
    let config = InstanceConfig {
        shared_buffers: "64MB".to_owned(),
        work_mem: "8MB".to_owned(),
        pg_max_connections: 50,
        log_min_duration_statement: 500,
        ..InstanceConfig::default()
    };
    let mut instance = fresh_instance(
        paths,
        &format!("postgresql-real-{prefix}"),
        &version,
        port,
        config,
    );
    let mut server = PostgresServer::new(paths, clock());
    server.start(&mut instance).unwrap();
    assert!(instance.initialized);
    let server_version = value(paths, &instance, "SELECT version();");
    assert!(
        server_version.starts_with(&format!("PostgreSQL {version} ")),
        "{server_version}"
    );
    assert_eq!(value(paths, &instance, "SHOW shared_buffers;"), "64MB");
    assert_eq!(value(paths, &instance, "SHOW work_mem;"), "8MB");
    assert_eq!(value(paths, &instance, "SHOW max_connections;"), "50");
    assert_eq!(
        value(paths, &instance, "SHOW log_min_duration_statement;"),
        "500ms"
    );
    assert_eq!(value(paths, &instance, "SHOW server_encoding;"), "UTF8");

    // A database, a user with access to it, and a table the user owns.
    let user = "shop_user";
    let mut statements = vec![postgres::create_database("shop").unwrap()];
    statements.extend(
        postgres::create_user(
            user,
            "s3cret-pass",
            &Access::Databases(vec!["shop".to_owned()]),
        )
        .unwrap(),
    );
    run_sql(paths, &instance, &statements.join("\n")).unwrap();
    run_sql(
        paths,
        &instance,
        &format!(
            "\\connect \"shop\"\nSET ROLE \"{user}\";\nCREATE TABLE items (id serial PRIMARY KEY, name text);\nINSERT INTO items (name) VALUES ('café'), ('tea');\n"
        ),
    )
    .unwrap();
    let names: Vec<String> = list_databases(paths, &instance)
        .unwrap()
        .into_iter()
        .map(|database| database.name)
        .collect();
    assert_eq!(names, ["shop"]);

    // The override wins over the fields; a port in it does not move the server.
    std::fs::write(
        postgres_override_path(paths, &instance),
        "work_mem = 16MB\nport = 9999\ndata_directory = 'C:/pendevo-nowhere'\n",
    )
    .unwrap();
    let pid = server.status().unwrap().pid.unwrap();
    server.stop().unwrap();
    let log = std::fs::read_to_string(postgres_log(paths, &instance)).unwrap();
    assert!(
        log.contains("database system is shut down"),
        "the stop was graceful (pid {pid})"
    );
    server.start(&mut instance).unwrap();
    assert_eq!(value(paths, &instance, "SHOW work_mem;"), "16MB");
    assert_eq!(value(paths, &instance, "SHOW port;"), port.to_string());
    let data_directory = value(paths, &instance, "SHOW data_directory;");
    assert!(
        data_directory.ends_with(&format!("databases/{}", instance.name)),
        "the override cannot move the data folder: {data_directory}"
    );

    // The user signs in with its password over TCP; a wrong one is refused.
    assert_eq!(
        sign_in(paths, &instance, user, "s3cret-pass", "shop"),
        Ok("café,tea".to_owned())
    );
    assert!(sign_in(paths, &instance, user, "wrong-pass", "shop").is_err());
    assert_eq!(
        value(
            paths,
            &instance,
            "\\connect \"shop\"\nSELECT string_agg(name, ',' ORDER BY id) FROM items;"
        ),
        "café,tea"
    );

    // A backup imported into a new database, owned by the user.
    let dump = paths.run().join(format!("{}-shop.sql", instance.name));
    dump_database(paths, &instance, "shop", &dump, &AtomicBool::new(false)).unwrap();
    let mut statements = vec![postgres::create_database("shop_copy").unwrap()];
    statements.extend(
        postgres::change_access(
            user,
            &Access::Databases(vec!["shop".to_owned()]),
            &Access::Databases(vec!["shop".to_owned(), "shop_copy".to_owned()]),
        )
        .unwrap(),
    );
    run_sql(paths, &instance, &statements.join("\n")).unwrap();
    let skipped = import_sql(
        paths,
        &instance,
        "shop_copy",
        ImportInput {
            file: dump.clone(),
            gzip: false,
            owner: Some(user.to_owned()),
            read_bytes: Arc::new(AtomicU64::new(0)),
            on_progress: Box::new(|_| {}),
        },
        &Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    let _ = std::fs::remove_file(&dump);
    println!("PostgreSQL {version}: {skipped} lines skipped in the import");
    assert_eq!(
        value(
            paths,
            &instance,
            "\\connect \"shop_copy\"\nSELECT string_agg(name, ',' ORDER BY id) || ':' || pg_get_userbyid(c.relowner) FROM items, pg_class c WHERE c.relname = 'items' GROUP BY c.relowner;"
        ),
        format!("café,tea:{user}")
    );

    // A user's removal takes what it owns with it, one step after the other.
    for step in postgres::delete_user(user, &["shop".to_owned(), "shop_copy".to_owned()]).unwrap() {
        run_sql(paths, &instance, &step.join("\n")).unwrap();
    }
    assert_eq!(
        value(
            paths,
            &instance,
            &format!("SELECT count(*) FROM pg_roles WHERE rolname = '{user}';")
        ),
        "0"
    );
    server.stop().unwrap();
}

#[test]
#[ignore = "downloads every PostgreSQL series unless they are cached"]
fn every_series_runs() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for (series, port) in [
        ("19", 15441),
        ("18", 15433),
        ("17", 15434),
        ("16", 15435),
        ("15", 15438),
        ("14", 15439),
    ] {
        series_runs(series, port);
        println!("PostgreSQL {series} passed");
    }
}

/// PostgreSQL 19 (roadmap 28.5): initdb, start, `SELECT version()`, a database and a user,
/// a graceful stop, a backup and its import.
#[test]
#[ignore = "downloads PostgreSQL 19 unless it is cached"]
fn postgresql_19_runs() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    series_runs("19", 15441);
}

/// Times each `psql` call of Create database with a user and prints them: a bare `SELECT 1`
/// (the cost of one `psql` run); the way before design updates AL, the create script with
/// `\timing` on and then the list in a second run; and the way now, the script and the list
/// in one run.
#[test]
#[ignore = "downloads PostgreSQL 17 and 18 unless they are cached"]
fn create_database_timings() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for (series, port) in [("17", 15442), ("18", 15443)] {
        let setup = setup(&[(ComponentKind::Postgresql, series)]);
        let catalog = Catalog::built_in().unwrap();
        let version = release(&catalog, ComponentKind::Postgresql, series).version;
        let paths = &setup.paths;
        let mut instance = fresh_instance(
            paths,
            &format!("postgresql-timings-{series}"),
            &version,
            port,
            InstanceConfig::default(),
        );
        let mut server = PostgresServer::new(paths, clock());
        server.start(&mut instance).unwrap();
        for round in 0..3 {
            let started = Instant::now();
            run_sql(paths, &instance, "SELECT 1;").unwrap();
            let bare = started.elapsed();
            let database = format!("shop{round}");
            let user = format!("shop{round}_user");
            let mut statements = vec![postgres::create_database(&database).unwrap()];
            statements.extend(
                postgres::create_user(&user, "s3cret-pass", &Access::Databases(vec![database]))
                    .unwrap(),
            );
            let started = Instant::now();
            let output = run_sql(
                paths,
                &instance,
                &format!("\\timing on\n{}", statements.join("\n")),
            )
            .unwrap();
            let create = started.elapsed();
            let started = Instant::now();
            list_databases(paths, &instance).unwrap();
            let list = started.elapsed();
            println!(
                "PostgreSQL {version} round {round}: SELECT 1 {} ms; before: create script {} ms + list {} ms = {} ms",
                bare.as_millis(),
                create.as_millis(),
                list.as_millis(),
                (create + list).as_millis()
            );
            for line in output.lines().filter(|line| line.starts_with("Time:")) {
                println!("    {line}");
            }
            let database = format!("blog{round}");
            let user = format!("blog{round}_user");
            let mut statements = vec![postgres::create_database(&database).unwrap()];
            statements.extend(
                postgres::create_user(
                    &user,
                    "s3cret-pass",
                    &Access::Databases(vec![database.clone()]),
                )
                .unwrap(),
            );
            statements.push(LIST_DATABASES_SQL.to_owned());
            let started = Instant::now();
            let output = run_sql(paths, &instance, &statements.join("\n")).unwrap();
            let one_run = started.elapsed();
            let listed = parse_database_sizes(&output);
            assert!(
                listed.iter().any(|known| known.name == database),
                "{output}"
            );
            println!(
                "PostgreSQL {version} round {round}: now: create script and list in one run {} ms",
                one_run.as_millis()
            );
        }
        server.stop().unwrap();
    }
}

/// Runs one query as a user with a password, the way a project connects: `psql` over TCP
/// with `PGPASSWORD`.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
/// * `user` - the user.
/// * `password` - its password.
/// * `database` - the database.
///
/// Returns the query's output, or what `psql` printed when it failed.
fn sign_in(
    paths: &Paths,
    instance: &Instance,
    user: &str,
    password: &str,
    database: &str,
) -> Result<String, String> {
    let psql = component_dir(&paths.bin(), ComponentKind::Postgresql, &instance.version)
        .join("bin")
        .join("psql.exe");
    let output = std::process::Command::new(psql)
        .args([
            "--host=127.0.0.1",
            &format!("--port={}", instance.port),
            &format!("--username={user}"),
            &format!("--dbname={database}"),
            "--no-password",
            "--no-psqlrc",
            "--tuples-only",
            "--no-align",
            "--command=SELECT string_agg(name, ',' ORDER BY id) FROM items;",
        ])
        .env("PGPASSWORD", password)
        .env("PGCLIENTENCODING", "UTF8")
        .output()
        .unwrap();
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// Waits until the engine publishes a snapshot that passes a check.
///
/// * `core` - the engine.
/// * `what` - what is awaited, for the panic message.
/// * `timeout` - how long to wait.
/// * `check` - what the snapshot must show.
///
/// Returns the first snapshot that passes.
fn wait_for_snapshot(
    core: &CoreHandle,
    what: &str,
    timeout: Duration,
    check: &dyn Fn(&Snapshot) -> bool,
) -> Arc<Snapshot> {
    let started = Instant::now();
    loop {
        let snapshot = core.snapshot();
        if check(&snapshot) {
            return snapshot;
        }
        if started.elapsed() > timeout {
            let notices: Vec<String> = snapshot
                .notices
                .iter()
                .map(|notice| notice.text.clone())
                .collect();
            panic!("timed out waiting for {what}; notices: {notices:?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Returns the instance's view from a snapshot.
///
/// * `snapshot` - the snapshot.
/// * `name` - the instance.
fn view<'a>(snapshot: &'a Snapshot, name: &str) -> Option<&'a pendevo_core::api::InstanceView> {
    snapshot
        .instances
        .iter()
        .find(|view| view.instance.name == name)
}

/// The whole path through the engine, as the Databases screen drives it: add and start an
/// instance, create a database with its user, back it up, import the backup with Drop all
/// tables, delete the user and stop the instance gracefully.
#[test]
#[ignore = "downloads PostgreSQL 17 unless it is cached"]
fn the_engine_runs_every_database_step_on_postgresql() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Postgresql, "17")]);
    let catalog = Catalog::built_in().unwrap();
    let version = release(&catalog, ComponentKind::Postgresql, "17").version;
    let paths = &setup.paths;
    let name = "postgresql-engine";
    let _ = std::fs::remove_dir_all(paths.data().join("databases").join(name));
    let _ = std::fs::remove_dir_all(paths.instance_logs(name));
    let _ = std::fs::remove_dir_all(paths.instance_etc(name));
    let _ = std::fs::remove_dir_all(paths.instance_backups(name));
    pendevo_core::databases::instance::save_instances(paths.data(), &[]).unwrap();
    let mut settings = pendevo_core::settings::Settings::load(paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();

    let core = pendevo_core::engine::start(paths.clone(), Arc::new(|| {})).unwrap();
    core.send(Command::AddInstance {
        engine: Engine::Postgresql,
        name: name.to_owned(),
        version,
        port: Some(Port(15436)),
        start_on_open: false,
    });
    let running = &|snapshot: &Snapshot| {
        view(snapshot, name)
            .is_some_and(|view| view.state == ProcessState::Running && view.busy.is_none())
    };
    wait_for_snapshot(&core, "the first start", Duration::from_secs(120), running);

    core.send(Command::CreateDatabase {
        instance: name.to_owned(),
        name: "shop".to_owned(),
        charset: String::new(),
        collation: String::new(),
        user: Some(("shop_user".to_owned(), "Pass-123".to_owned())),
    });
    let snapshot = wait_for_snapshot(
        &core,
        "the database and its user",
        Duration::from_secs(30),
        &|snapshot: &Snapshot| {
            view(snapshot, name).is_some_and(|view| {
                view.databases
                    .iter()
                    .any(|database| database.name == "shop")
                    && view
                        .instance
                        .users
                        .iter()
                        .any(|user| user.name == "shop_user")
            })
        },
    );
    let instance = view(&snapshot, name).unwrap().instance.clone();
    run_sql(
        paths,
        &instance,
        "\\connect \"shop\"\nSET ROLE \"shop_user\";\nCREATE TABLE items (id serial PRIMARY KEY, name text);\nINSERT INTO items (name) VALUES ('one'), ('two');\n",
    )
    .unwrap();

    core.send(Command::BackupDatabase {
        instance: name.to_owned(),
        name: "shop".to_owned(),
    });
    let snapshot = wait_for_snapshot(&core, "the backup", Duration::from_secs(60), &|snapshot| {
        view(snapshot, name).is_some_and(|view| !view.backups.is_empty())
    });
    let backup = view(&snapshot, name).unwrap().backups[0].path.clone();
    println!("backup: {}", backup.display());
    run_sql(
        paths,
        &instance,
        "\\connect \"shop\"\nINSERT INTO items (name) VALUES ('after the backup');\n",
    )
    .unwrap();

    core.send(Command::ImportDatabase {
        instance: name.to_owned(),
        database: "shop".to_owned(),
        source: ImportSource::Backup(backup),
        backup_first: false,
        drop_tables: true,
        trial_load: true,
    });
    let snapshot = wait_for_snapshot(&core, "the import", Duration::from_secs(60), &|snapshot| {
        snapshot.tasks.iter().any(|task| {
            matches!(task.kind, pendevo_core::api::TaskKind::Import { .. })
                && task.state != TaskState::Running
        })
    });
    for task in &snapshot.tasks {
        if matches!(task.kind, pendevo_core::api::TaskKind::Import { .. }) {
            assert_eq!(task.state, TaskState::Done, "{task:?}");
        }
    }
    assert_eq!(
        value(
            paths,
            &instance,
            "\\connect \"shop\"\nSELECT string_agg(name, ',' ORDER BY id) || ':' || pg_get_userbyid(c.relowner) FROM items, pg_class c WHERE c.relname = 'items' GROUP BY c.relowner;"
        ),
        "one,two:shop_user",
        "the import replaced the rows and shop_user owns the table"
    );

    core.send(Command::DeleteUser {
        instance: name.to_owned(),
        user: "shop_user".to_owned(),
    });
    wait_for_snapshot(
        &core,
        "the user's removal",
        Duration::from_secs(30),
        &|snapshot| view(snapshot, name).is_some_and(|view| view.instance.users.is_empty()),
    );
    assert_eq!(
        value(
            paths,
            &instance,
            "SELECT count(*) FROM pg_roles WHERE rolname = 'shop_user';"
        ),
        "0"
    );

    core.send(Command::StopInstance(name.to_owned()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(40), &|snapshot| {
        view(snapshot, name)
            .is_some_and(|view| view.state == ProcessState::Stopped && view.busy.is_none())
    });
    let log = std::fs::read_to_string(postgres_log(paths, &instance)).unwrap();
    assert!(log.contains("database system is shut down"), "{log}");
    assert!(ports::is_free(Port(15436)));
    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    pendevo_core::databases::instance::save_instances(paths.data(), &[]).unwrap();
}

/// Sends a raw HTTP request to 127.0.0.1 and returns the whole answer.
///
/// * `port` - the port.
/// * `request` - the request, headers and body.
fn http_raw(port: Port, request: &str) -> String {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port.0)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Returns the cookies a response sets, as one Cookie header value.
///
/// * `response` - the whole response.
fn cookies_of(response: &str) -> String {
    let mut cookies = Vec::new();
    for line in response.lines() {
        if let Some(value) = line.strip_prefix("Set-Cookie: ") {
            cookies.push(value.split(';').next().unwrap_or("").to_owned());
        }
    }
    cookies.join("; ")
}

/// Adminer's full build signs in to PostgreSQL as `postgres` without a password, through PHP's
/// `pgsql` extension.
#[test]
#[ignore = "downloads PostgreSQL 18 and Adminer unless they are cached"]
fn adminer_signs_in_to_postgresql() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Postgresql, "18")]);
    let catalog = Catalog::built_in().unwrap();
    let adminer = release(&catalog, ComponentKind::Adminer, "");
    let adminer_file = component_dir(&setup.paths.bin(), ComponentKind::Adminer, &adminer.version)
        .join("adminer.php");
    if adminer_file.is_file() && !adminer_has_postgresql(&adminer_file) {
        // The MySQL-only build from before milestone 13.
        std::fs::remove_dir_all(adminer_file.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(
            root()
                .join("downloads-cache")
                .join(format!("adminer-{}.zip", adminer.version)),
        );
    }
    ensure_installed(&setup.paths, &adminer);
    let adminer_file = component_dir(&setup.paths.bin(), ComponentKind::Adminer, &adminer.version)
        .join("adminer.php");
    assert!(adminer_has_postgresql(&adminer_file));

    let version = release(&catalog, ComponentKind::Postgresql, "18").version;
    let paths = &setup.paths;
    let mut instance = fresh_instance(
        paths,
        "postgresql-adminer",
        &version,
        15437,
        InstanceConfig::default(),
    );
    let mut server = PostgresServer::new(paths, clock());
    server.start(&mut instance).unwrap();

    let port = Port(18091);
    let spec = adminer_spec(paths, &setup.php.version, &adminer.version, port).unwrap();
    let service = Service::new(spec, clock());
    assert_eq!(service.start().unwrap().state.kind(), StateKind::Running);

    let query = adminer_query(Engine::Postgresql, instance.port, "postgres", None);
    let first = http_raw(
        port,
        &format!("GET /{query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"),
    );
    assert!(
        !first.contains("None of the supported PHP extensions"),
        "pgsql is not loaded:\n{first}"
    );
    let cookies = cookies_of(&first);
    let token_start = first.find("name='token' value='").unwrap() + "name='token' value='".len();
    let token_length = first[token_start..].find('\'').unwrap();
    let token = first[token_start..token_start + token_length].replace(':', "%3A");
    let form = format!(
        "token={token}&auth%5Bdriver%5D=pgsql&auth%5Bserver%5D=127.0.0.1%3A{}\
         &auth%5Busername%5D=postgres&auth%5Bpassword%5D=&auth%5Bdb%5D=",
        instance.port
    );
    let answer = http_raw(
        port,
        &format!(
            "POST /{query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nCookie: {cookies}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        ),
    );
    assert!(answer.starts_with("HTTP/1.1 303"), "{answer}");
    let location = answer
        .lines()
        .find_map(|line| line.strip_prefix("Location: "))
        .unwrap_or("")
        .replace("&amp;", "&");
    let cookies = format!("{}; {cookies}", cookies_of(&answer));
    let page = http_raw(
        port,
        &format!(
            "GET /{location} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nCookie: {cookies}\r\n\r\n"
        ),
    );
    let error = page
        .lines()
        .find(|line| line.contains("class='error'"))
        .unwrap_or("")
        .to_owned();
    assert!(error.is_empty(), "Adminer could not sign in: {error}");
    assert!(page.contains("PostgreSQL"), "{page}");

    service.stop().unwrap();
    server.stop().unwrap();
    assert!(ports::is_free(port) && ports::is_free(instance.port));
}

/// A PostgreSQL that a previous session left running is offered at launch, re-attached with
/// the same PID, and stopped gracefully by the new session.
#[test]
#[ignore = "downloads PostgreSQL 16 unless it is cached"]
fn a_left_over_postgresql_is_re_attached_and_stopped_gracefully() {
    use pendevo_core::leftovers::{self, Owner, Record};
    use pendevo_core::platform::windows::process_identity;

    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Postgresql, "16")]);
    let catalog = Catalog::built_in().unwrap();
    let version = release(&catalog, ComponentKind::Postgresql, "16").version;
    let paths = &setup.paths;
    let mut instance = fresh_instance(
        paths,
        "postgresql-reattach",
        &version,
        15440,
        InstanceConfig::default(),
    );

    // The previous session, started outside any engine.
    let mut old = PostgresServer::new(paths, clock());
    old.start(&mut instance).unwrap();
    pendevo_core::databases::instance::save_instances(paths.data(), &[instance.clone()]).unwrap();
    let pid = old.status().unwrap().pid.unwrap();
    let identity = process_identity(pid).unwrap();
    leftovers::save(
        &paths.run(),
        &[Record {
            owner: Owner::Instance {
                name: instance.name.clone(),
            },
            pid,
            created: identity.created,
            program: identity.program,
        }],
    )
    .unwrap();
    // Its job stays open until the test ends, as if PenDevo had been killed.
    std::mem::forget(old);

    let mut settings = pendevo_core::settings::Settings::load(paths.data()).unwrap();
    settings.proxy.start_on_open = false;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();
    let core = pendevo_core::engine::start(paths.clone(), Arc::new(|| {})).unwrap();
    wait_for_snapshot(
        &core,
        "the leftover",
        Duration::from_secs(10),
        &|snapshot| snapshot.leftovers.len() == 1,
    );
    core.send(Command::ReattachLeftovers);
    let name = instance.name.clone();
    wait_for_snapshot(
        &core,
        "the re-attach",
        Duration::from_secs(20),
        &|snapshot| {
            view(snapshot, &name)
                .is_some_and(|view| view.state == ProcessState::Running && view.pid == Some(pid))
        },
    );
    // The databases are read again after the re-attach.
    assert_eq!(value(paths, &instance, "SELECT 1;"), "1");

    core.send(Command::StopInstance(name.clone()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(40), &|snapshot| {
        view(snapshot, &name)
            .is_some_and(|view| view.state == ProcessState::Stopped && view.busy.is_none())
    });
    let started = Instant::now();
    while process_identity(pid).is_ok() && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(process_identity(pid).is_err(), "postgres.exe still runs");
    let log = std::fs::read_to_string(postgres_log(paths, &instance)).unwrap();
    assert!(
        log.contains("database system is shut down"),
        "not stopped gracefully:\n{log}"
    );
    assert!(ports::is_free(instance.port));
    drop(core);
    std::thread::sleep(Duration::from_secs(1));
    pendevo_core::databases::instance::save_instances(paths.data(), &[]).unwrap();
}
