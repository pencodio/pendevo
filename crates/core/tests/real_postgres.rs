//! Milestone 13 with the real PostgreSQL builds from EDB.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test real_postgres -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};

use pendevo_core::builds::list_builds;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::databases::postgres;
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::runtime::postgres::{
    ImportInput, PostgresServer, dump_database, import_sql, list_databases, run_sql,
};
use pendevo_core::services::postgres::{postgres_log, postgres_override_path};

mod common;

use common::{clock, ensure_installed, release, root, setup};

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
    assert_eq!(releases.len(), 5);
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
        "work_mem = 16MB\nport = 9999\n",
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

    // A user's removal takes what it owns with it.
    run_sql(
        paths,
        &instance,
        &postgres::delete_user(user, &["shop".to_owned(), "shop_copy".to_owned()])
            .unwrap()
            .join("\n"),
    )
    .unwrap();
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
#[ignore = "downloads PostgreSQL 18 unless it is cached"]
fn postgresql_18_runs() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    series_runs("18", 15433);
}

#[test]
#[ignore = "downloads PostgreSQL 14 unless it is cached"]
fn postgresql_14_runs() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    series_runs("14", 15434);
}
