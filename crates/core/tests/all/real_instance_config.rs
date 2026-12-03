//! Milestone 11 "done when", with the real servers: each MySQL, MariaDB and Redis instance runs
//! with its own config fields and override file, an override cannot move the port, data
//! folder or logs, a broken override leaves a clear error, and Redis with a password still
//! stops gracefully and keeps its data.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test all real_instance_config:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Duration;

use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::config::{InstanceConfig, Persistence};
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::databases::secret::Secret;
use pendevo_core::paths::Paths;
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::process::supervisor::Service;
use pendevo_core::runtime::mysql::{MysqlServer, error_log, run_sql};
use pendevo_core::runtime::shared::{redis_log, redis_override_path, redis_spec};
use pendevo_core::services::mysql::my_override_path;

use crate::common::{clock, release, setup};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Returns a new, never started instance whose folders are removed.
///
/// * `paths` - the app folders.
/// * `name` - the instance name.
/// * `engine` - its engine.
/// * `version` - an installed version.
/// * `port` - its port.
/// * `config` - its config.
fn fresh_instance(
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
    instance
}

/// Writes an override file, as the user would.
///
/// * `path` - the override file.
/// * `text` - its content.
fn write_override(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Reads one row of server variables from a running SQL instance.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
/// * `names` - the variable names.
///
/// Returns the values in the same order.
fn variables(paths: &Paths, instance: &Instance, names: &[&str]) -> Vec<String> {
    let columns: Vec<String> = names.iter().map(|name| format!("@@{name}")).collect();
    let output = run_sql(paths, instance, &format!("SELECT {};", columns.join(", "))).unwrap();
    let line = output.lines().last().unwrap_or_default();
    line.split('\t')
        .map(|value| value.trim().to_owned())
        .collect()
}

/// Checks one SQL engine: two instances with different fields and overrides, an override that
/// tries to move the port and data folder, and a broken override.
///
/// * `engine` - MySQL or MariaDB.
/// * `kind` - its component.
/// * `prefix` - the version to use.
/// * `first_port` - the port of the first instance; the second takes the next one.
fn sql_engine_uses_its_config(engine: Engine, kind: ComponentKind, prefix: &str, first_port: u16) {
    let setup = setup(&[(kind, prefix)]);
    let catalog = Catalog::built_in().unwrap();
    let version = release(&catalog, kind, prefix).version;
    let paths = &setup.paths;
    let label = engine.display_name();

    let first_config = InstanceConfig {
        max_connections: 300,
        innodb_buffer_pool_size: "64M".to_owned(),
        ..InstanceConfig::default()
    };
    let second_config = InstanceConfig {
        max_connections: 50,
        max_allowed_packet: "16M".to_owned(),
        sql_mode: "NO_ENGINE_SUBSTITUTION".to_owned(),
        ..InstanceConfig::default()
    };
    let prefix_name = engine.display_name().to_lowercase();
    let mut first = fresh_instance(
        paths,
        &format!("{prefix_name}-config-a"),
        engine,
        &version,
        first_port,
        first_config,
    );
    let mut second = fresh_instance(
        paths,
        &format!("{prefix_name}-config-b"),
        engine,
        &version,
        first_port + 1,
        second_config,
    );
    // The second instance's override tries to move the port and the data folder.
    write_override(
        &my_override_path(paths, &second),
        "[mysqld]\nwait_timeout=600\nport=9999\ndatadir=C:/pendevo-nowhere\n",
    );

    let mut first_server = MysqlServer::new(paths, clock());
    let mut second_server = MysqlServer::new(paths, clock());
    first_server.start(&mut first).unwrap();
    second_server.start(&mut second).unwrap();
    assert!(
        std::fs::read_to_string(my_override_path(paths, &first))
            .unwrap()
            .contains("PenDevo keeps these for itself"),
        "the first start made the override file with its header"
    );

    let names = [
        "max_connections",
        "innodb_buffer_pool_size",
        "max_allowed_packet",
        "wait_timeout",
        "port",
        "datadir",
        "sql_mode",
    ];
    let a = variables(paths, &first, &names);
    let b = variables(paths, &second, &names);
    println!("{label} a: {a:?}");
    println!("{label} b: {b:?}");
    assert_eq!(a[0], "300");
    assert_eq!(a[1], (64 * 1024 * 1024).to_string());
    assert_eq!(a[3], "28800", "the server default wait_timeout");
    assert_eq!(b[0], "50");
    assert_eq!(b[2], (16 * 1024 * 1024).to_string());
    assert_eq!(b[3], "600", "the override sets wait_timeout");
    assert_eq!(
        b[4],
        (first_port + 1).to_string(),
        "the override cannot move the port"
    );
    let data = second
        .data_folder(paths.data())
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase();
    assert!(
        b[5].replace("\\\\", "\\")
            .replace('\\', "/")
            .to_lowercase()
            .starts_with(&data),
        "the override cannot move the data folder: {}",
        b[5]
    );
    assert_eq!(b[6], "NO_ENGINE_SUBSTITUTION");
    assert!(ports::is_free(Port(9999)));

    // A broken override stops the start, and the error log says why.
    second_server.stop();
    write_override(
        &my_override_path(paths, &second),
        "[mysqld]\npendevo_not_an_option=1\n",
    );
    let error = second_server.start(&mut second).unwrap_err().to_string();
    println!("{label} with a broken override: {error}");
    let log = std::fs::read_to_string(error_log(paths, &second)).unwrap_or_default();
    assert!(
        log.contains("pendevo_not_an_option") || log.contains("pendevo-not-an-option"),
        "the error log names the bad option:\n{log}"
    );

    first_server.stop();
    second_server.stop();
    assert!(ports::is_free(Port(first_port)) && ports::is_free(Port(first_port + 1)));
}

#[test]
#[ignore = "downloads MySQL 8.4 once; run with --ignored"]
fn mysql_instances_use_their_own_config() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    sql_engine_uses_its_config(Engine::Mysql, ComponentKind::Mysql, "8.4.", 13341);
}

#[test]
#[ignore = "downloads MariaDB 12.3 once; run with --ignored"]
fn mariadb_instances_use_their_own_config() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    sql_engine_uses_its_config(Engine::Mariadb, ComponentKind::Mariadb, "12.3.", 13351);
}

/// Sends commands to Redis on one connection and returns each reply.
///
/// * `port` - the Redis port.
/// * `commands` - the commands, in order.
fn redis_session(port: Port, commands: &[&str]) -> Vec<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port.0)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut replies = Vec::new();
    for command in commands {
        stream
            .write_all(format!("{command}\r\n").as_bytes())
            .unwrap();
        let mut buffer = [0u8; 512];
        let read = stream.read(&mut buffer).unwrap();
        replies.push(String::from_utf8_lossy(&buffer[..read]).into_owned());
    }
    replies
}

#[test]
#[ignore = "downloads Redis once; run with --ignored"]
fn redis_uses_its_config_and_password() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Redis, "")]);
    let catalog = Catalog::built_in().unwrap();
    let version = release(&catalog, ComponentKind::Redis, "").version;
    let paths = &setup.paths;
    let config = InstanceConfig {
        maxmemory: "64M".to_owned(),
        maxmemory_policy: "allkeys-lru".to_owned(),
        persistence: Persistence::Rdb,
        password: Some(Secret::protect("s3cret-pass").unwrap()),
        ..InstanceConfig::default()
    };
    let port = Port(16391);
    let instance = fresh_instance(
        paths,
        "redis-config",
        Engine::Redis,
        &version,
        port.0,
        config,
    );
    // The override sets an option of its own and tries to move the port and the password.
    write_override(
        &redis_override_path(paths, &instance),
        "databases 32\nport 9999\nrequirepass other-pass\n",
    );

    let service = Service::new(redis_spec(paths, &instance).unwrap(), clock());
    assert_eq!(service.start().unwrap().state.kind(), StateKind::Running);
    assert!(
        ports::is_free(Port(9999)),
        "the override cannot move the port"
    );
    let refused = redis_session(port, &["PING"]);
    assert!(refused[0].starts_with("-NOAUTH"), "{refused:?}");
    let replies = redis_session(
        port,
        &[
            "AUTH s3cret-pass",
            "CONFIG GET maxmemory",
            "CONFIG GET maxmemory-policy",
            "CONFIG GET databases",
            "SET pendevo-config kept",
        ],
    );
    println!("Redis replies: {replies:?}");
    assert_eq!(replies[0], "+OK\r\n", "the password from the dialog wins");
    assert!(replies[1].contains("67108864"), "{}", replies[1]);
    assert!(replies[2].contains("allkeys-lru"), "{}", replies[2]);
    assert!(replies[3].contains("32"), "{}", replies[3]);
    assert_eq!(replies[4], "+OK\r\n");

    // The graceful stop authenticates through REDISCLI_AUTH, so Redis saves before it exits.
    assert_eq!(service.stop().unwrap().state.kind(), StateKind::Stopped);
    let log = std::fs::read_to_string(redis_log(paths, &instance)).unwrap();
    assert!(
        log.contains("DB saved on disk"),
        "Redis did not save on stop:\n{log}"
    );
    let service = Service::new(redis_spec(paths, &instance).unwrap(), clock());
    assert_eq!(service.start().unwrap().state.kind(), StateKind::Running);
    let replies = redis_session(port, &["AUTH s3cret-pass", "GET pendevo-config"]);
    assert_eq!(replies[1], "$4\r\nkept\r\n");
    service.stop().unwrap();

    // A broken override stops the start, and the console log says why.
    write_override(
        &redis_override_path(paths, &instance),
        "pendevo-not-an-option yes\n",
    );
    let service = Service::new(redis_spec(paths, &instance).unwrap(), clock());
    let result = service.start();
    let running = matches!(&result, Ok(status) if status.state.kind() == StateKind::Running);
    assert!(!running, "Redis started with a broken override: {result:?}");
    // Redis 8 names an option it does not know in its own log, which the app shows.
    let mut logs = std::fs::read_to_string(redis_log(paths, &instance)).unwrap_or_default();
    logs.push_str(
        &std::fs::read_to_string(
            paths
                .instance_logs("redis-config")
                .join("redis-console.log"),
        )
        .unwrap_or_default(),
    );
    assert!(
        logs.contains("pendevo-not-an-option"),
        "the log names the bad option:\n{logs}"
    );
    let _ = service.stop();
    assert!(ports::is_free(port));
}
