//! Roadmap 36.12, with the real servers: MySQL 8 with `mysqlx=ON` in the override file keeps the
//! X Protocol port on 127.0.0.1, MariaDB's `extra_port` follows the kept `bind-address`, and
//! MySQL 5.7, 8.0, 8.4 and MariaDB still start with no override.
//!
//! These tests download nothing: a version that is not installed in `target\tmp\real-config`
//! (the data folder the real tests share) is skipped with a message. Run with
//! `cargo test -p pendevo-core --test all real_mysql_listeners:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::sync::Mutex;
use std::time::Duration;

use pendevo_core::catalog::install::is_installed;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{ListenAddress, addressed_tcp_listeners};
use pendevo_core::ports::{self, Port};
use pendevo_core::runtime::mysql::{MysqlServer, run_sql};
use pendevo_core::services::mysql::my_override_path;

use crate::common::{clock, fresh_instance, release, root};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Returns the shared test folders, or None when the release is not installed there.
///
/// * `kind` - MySQL or MariaDB.
/// * `prefix` - the start of the version, such as "8.4.".
///
/// Returns the folders and the exact version.
fn installed(kind: ComponentKind, prefix: &str) -> Option<(Paths, String)> {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let version = release(&catalog, kind, prefix).version;
    if !version.starts_with(prefix) || !is_installed(&paths.bin(), kind, &version) {
        println!("{kind} {prefix}x is not installed in the test data folder; skipped");
        return None;
    }
    Some((paths, version))
}

/// Returns this computer's address on the network, or None when it has none. Connecting a UDP
/// socket only picks the route; it sends nothing.
fn network_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    if address.is_loopback() || address.is_unspecified() {
        None
    } else {
        Some(address)
    }
}

/// Checks that something listens on a port, on this computer only: no IPv6 listener other
/// than [::1], connecting to 127.0.0.1 works and connecting to the network address fails.
///
/// * `port` - the port.
/// * `what` - what listens there, for the messages.
fn assert_listens_locally_only(port: u16, what: &str) {
    let listeners: Vec<_> = addressed_tcp_listeners()
        .unwrap()
        .into_iter()
        .filter(|found| found.listener.port == port)
        .collect();
    assert!(
        !listeners.is_empty(),
        "nothing listens on {what} port {port}"
    );
    assert!(
        listeners
            .iter()
            .all(|found| found.address != ListenAddress::Ipv6Other),
        "{what} port {port} listens on an IPv6 address other than [::1]: {listeners:?}"
    );
    let local = SocketAddr::from(([127, 0, 0, 1], port));
    assert!(
        TcpStream::connect_timeout(&local, Duration::from_secs(5)).is_ok(),
        "{what} port {port} does not answer on 127.0.0.1"
    );
    match network_address() {
        Some(address) => {
            let outside = SocketAddr::new(address, port);
            assert!(
                TcpStream::connect_timeout(&outside, Duration::from_secs(5)).is_err(),
                "{what} port {port} answers on the network address {address}"
            );
            println!("{what} port {port}: 127.0.0.1 only (refused on {address})");
        }
        None => println!("{what} port {port}: no network address to try from"),
    }
}

/// Reads one server variable.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
/// * `name` - the variable.
///
/// Returns its value.
fn variable(paths: &Paths, instance: &Instance, name: &str) -> String {
    let output = run_sql(paths, instance, &format!("SELECT @@{name};")).unwrap();
    output.lines().last().unwrap_or_default().trim().to_owned()
}

/// Starts a fresh instance with an override file, checks it, and stops it.
///
/// * `engine` - MySQL or MariaDB.
/// * `kind` - its component.
/// * `prefix` - the start of the version.
/// * `port` - the instance's port.
/// * `override_text` - the override file, or None to keep the one PenDevo writes.
/// * `check` - checks the running instance.
fn with_running_instance(
    engine: Engine,
    kind: ComponentKind,
    prefix: &str,
    port: u16,
    override_text: Option<&str>,
    check: &dyn Fn(&Paths, &Instance),
) {
    let Some((paths, version)) = installed(kind, prefix) else {
        return;
    };
    let name = format!(
        "listen-{}-{}",
        kind.folder_name(),
        prefix.trim_end_matches('.')
    );
    let mut instance = fresh_instance(
        &paths,
        &name,
        engine,
        &version,
        port,
        InstanceConfig::default(),
    );
    if let Some(text) = override_text {
        let path = my_override_path(&paths, &instance);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut server = MysqlServer::new(&paths, clock());
    server
        .start(&mut instance)
        .unwrap_or_else(|error| panic!("{kind} {version}: {error}"));
    println!("{kind} {version} started on port {port}");
    check(&paths, &instance);
    server.stop();
    assert!(ports::is_free(Port(port)), "{kind} {version} still listens");
}

#[test]
#[ignore = "needs MySQL 8.4 in the test data folder; run with --ignored"]
fn mysql_8_4_with_mysqlx_on_listens_on_127_0_0_1_only() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let x_port = 13471;
    with_running_instance(
        Engine::Mysql,
        ComponentKind::Mysql,
        "8.4.",
        13470,
        Some(&format!(
            "[mysqld]\nmysqlx=ON\nmysqlx_port={x_port}\nmysqlx-bind-address=0.0.0.0\n"
        )),
        &|paths, instance| {
            assert_eq!(
                variable(paths, instance, "mysqlx_bind_address"),
                "127.0.0.1"
            );
            assert_eq!(variable(paths, instance, "mysqlx_port"), x_port.to_string());
            assert_listens_locally_only(instance.port.0, "MySQL");
            assert_listens_locally_only(x_port, "X Protocol");
        },
    );
}

#[test]
#[ignore = "needs MariaDB 12.3 or 10.6 in the test data folder; run with --ignored"]
fn mariadb_extra_port_follows_the_kept_bind_address() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for (prefix, port) in [("12.3.", 13480), ("10.6.", 13482)] {
        let extra_port = port + 1;
        with_running_instance(
            Engine::Mariadb,
            ComponentKind::Mariadb,
            prefix,
            port,
            Some(&format!("[mysqld]\nextra_port={extra_port}\n")),
            &|paths, instance| {
                assert_eq!(
                    variable(paths, instance, "extra_port"),
                    extra_port.to_string()
                );
                assert_listens_locally_only(instance.port.0, "MariaDB");
                assert_listens_locally_only(extra_port, "MariaDB extra");
            },
        );
    }
}

#[test]
#[ignore = "needs MySQL 5.7, 8.0, 8.4 and MariaDB in the test data folder; run with --ignored"]
fn every_version_starts_with_no_override() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let versions = [
        (Engine::Mysql, ComponentKind::Mysql, "5.7.", 13490),
        (Engine::Mysql, ComponentKind::Mysql, "8.0.", 13491),
        (Engine::Mysql, ComponentKind::Mysql, "8.4.", 13492),
        (Engine::Mariadb, ComponentKind::Mariadb, "12.3.", 13493),
        (Engine::Mariadb, ComponentKind::Mariadb, "10.6.", 13494),
    ];
    for (engine, kind, prefix, port) in versions {
        with_running_instance(engine, kind, prefix, port, None, &|paths, instance| {
            assert_eq!(
                variable(paths, instance, "port"),
                instance.port.0.to_string()
            );
            assert_listens_locally_only(instance.port.0, "SQL");
        });
    }
}
