//! PostgreSQL: the generated `postgresql.conf` and `pg_hba.conf` of an instance (milestone 13).
//!
//! The server reads `<data>\etc\instances\<instance>\postgresql.conf`, which includes the
//! defaults initdb wrote into the data folder, then the fields of dialog 2.8, then the
//! instance's override file, then the options PenDevo keeps.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::databases::config::{parse_postgres_size, postgres_size_text};
use crate::databases::instance::Instance;
use crate::databases::postgres::SUPERUSER;
use crate::paths::Paths;
use crate::services::{ConfigError, create_if_missing, render, slashed, write_file};

const TEMPLATE: &str = include_str!("../../../../assets/templates/postgresql.conf");

/// Name of the override file of a PostgreSQL instance, next to its `postgresql.conf`.
pub const POSTGRES_OVERRIDE_FILE: &str = "postgresql.override.conf";

/// Returns where an instance's `postgresql.conf` is written:
/// `<data>\etc\instances\<instance>\postgresql.conf`.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
pub fn postgres_conf_path(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_etc(&instance.name).join("postgresql.conf")
}

/// Returns where an instance's `pg_hba.conf` is written, next to its `postgresql.conf`.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
pub fn postgres_hba_path(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_etc(&instance.name).join("pg_hba.conf")
}

/// Returns the instance's override file:
/// `<data>\etc\instances\<instance>\postgresql.override.conf`.
///
/// * `paths` - the app folders.
/// * `instance` - a PostgreSQL instance.
pub fn postgres_override_path(paths: &Paths, instance: &Instance) -> PathBuf {
    paths
        .instance_etc(&instance.name)
        .join(POSTGRES_OVERRIDE_FILE)
}

/// Returns `<data>\logs\instances\<instance>\postgresql.log`, where the server writes its log.
///
/// * `paths` - the app folders.
/// * `instance` - a PostgreSQL instance.
pub fn postgres_log(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_logs(&instance.name).join("postgresql.log")
}

/// Returns the text of a new override file: what it is for, the options PenDevo keeps, and
/// commented examples.
///
/// * `instance` - a PostgreSQL instance.
pub fn postgres_override_text(instance: &Instance) -> String {
    format!(
        "# Your own options for instance {name} (PostgreSQL).\n\
         # PenDevo reads this file on every start of the instance, after the options set in\n\
         # Databases › Config, so a value here wins over those. PenDevo created this file once\n\
         # and never changes it. Restart the instance after an edit.\n\
         #\n\
         # PenDevo keeps these for itself; setting them here changes nothing:\n\
         #   data_directory, hba_file, ident_file, hosts_file (PostgreSQL 19 and later),\n\
         #   port, listen_addresses, unix_socket_directories, logging_collector,\n\
         #   log_destination\n\
         # An option the server does not know stops it from starting; the reason is in\n\
         # postgresql.log of this instance.\n\
         \n\
         # Examples: remove the # at the start of a line to use it.\n\
         # effective_cache_size = 1GB\n\
         # maintenance_work_mem = 256MB\n\
         # random_page_cost = 1.1\n\
         # log_statement = 'ddl'\n\
         # timezone = 'UTC'\n",
        name = instance.name,
    )
}

/// Writes a path for a quoted `postgresql.conf` value: forward slashes, quotes doubled.
fn quoted_path(path: &Path) -> String {
    slashed(path).replace('\'', "''")
}

/// Turns a size field into the form `postgresql.conf` takes ("128M" becomes "128MB").
fn size_value(setting: &str, value: &str) -> Result<String, ConfigError> {
    match parse_postgres_size(value) {
        Some(bytes) => Ok(postgres_size_text(bytes)),
        None => Err(ConfigError::InvalidOption(format!(
            "{setting} = {value:?} is not a valid size."
        ))),
    }
}

/// Generates `postgresql.conf` for one instance.
///
/// * `paths` - the app folders.
/// * `instance` - the instance; its config gives the options.
///
/// Returns the file content.
pub fn postgres_conf(paths: &Paths, instance: &Instance) -> Result<String, ConfigError> {
    let options = &instance.config;
    options
        .validate(instance.engine)
        .map_err(ConfigError::InvalidOption)?;
    let version =
        crate::builds::version_of_pin(&paths.bin(), instance.engine.component(), &instance.version);
    let data_directory = instance.data_folder(paths.data());
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("instance", instance.name.clone());
    values.insert("version", version.clone());
    values.insert("override_name", POSTGRES_OVERRIDE_FILE.to_owned());
    values.insert(
        "initdb_conf",
        quoted_path(&data_directory.join("postgresql.conf")),
    );
    values.insert(
        "shared_buffers",
        size_value("shared_buffers", &options.shared_buffers)?,
    );
    values.insert("work_mem", size_value("work_mem", &options.work_mem)?);
    values.insert("max_connections", options.pg_max_connections.to_string());
    values.insert(
        "log_min_duration_statement",
        options.log_min_duration_statement.to_string(),
    );
    values.insert(
        "override",
        quoted_path(&postgres_override_path(paths, instance)),
    );
    values.insert("data_directory", quoted_path(&data_directory));
    values.insert("hba_file", quoted_path(&postgres_hba_path(paths, instance)));
    values.insert(
        "ident_file",
        quoted_path(&data_directory.join("pg_ident.conf")),
    );
    values.insert(
        "hosts_file",
        hosts_file_line(&version, &data_directory.join("pg_hosts.conf")),
    );
    values.insert("port", instance.port.to_string());
    render("postgresql.conf", TEMPLATE, &values)
}

/// Names the SNI hosts file that initdb writes from PostgreSQL 19 on. The server looks for it
/// next to `postgresql.conf` unless it is named, and stops when it is missing; PostgreSQL 18
/// and older stop at the unknown option, so their line is only a comment.
///
/// * `version` - the exact version.
/// * `hosts_file` - `pg_hosts.conf` in the data folder.
///
/// Returns the line for `postgresql.conf`.
fn hosts_file_line(version: &str, hosts_file: &Path) -> String {
    let is_19_or_later =
        crate::catalog::compare_versions(version, "19") != std::cmp::Ordering::Less;
    if is_19_or_later {
        format!("hosts_file = '{}'", quoted_path(hosts_file))
    } else {
        format!(
            "# hosts_file: PostgreSQL {} has no SNI hosts file",
            crate::databases::instance::major(version)
        )
    }
}

/// Generates `pg_hba.conf`: `postgres` signs in without a password from this machine, every
/// other user with its `scram-sha-256` password. Nothing is accepted from other machines.
pub fn postgres_hba() -> String {
    format!(
        "# Generated by PenDevo. Rewritten on every start.\n\
         # TYPE  DATABASE  USER      ADDRESS        METHOD\n\
         host    all       {SUPERUSER}  127.0.0.1/32   trust\n\
         host    all       {SUPERUSER}  ::1/128        trust\n\
         host    all       all       127.0.0.1/32   scram-sha-256\n\
         host    all       all       ::1/128        scram-sha-256\n"
    )
}

/// Writes `postgresql.conf` and `pg_hba.conf`, creates the override file when it is missing,
/// and creates the instance's log folder.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
///
/// Returns the path of `postgresql.conf`.
pub fn write_postgres_conf(paths: &Paths, instance: &Instance) -> Result<PathBuf, ConfigError> {
    let text = postgres_conf(paths, instance)?;
    let logs = paths.instance_logs(&instance.name);
    if let Err(source) = std::fs::create_dir_all(&logs) {
        return Err(ConfigError::Write { path: logs, source });
    }
    create_if_missing(
        &postgres_override_path(paths, instance),
        &postgres_override_text(instance),
    )?;
    write_file(&postgres_hba_path(paths, instance), &postgres_hba())?;
    let path = postgres_conf_path(paths, instance);
    write_file(&path, &text)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, ComponentKind};
    use crate::databases::instance::{Engine, suggest_name};
    use crate::ports::Port;
    use crate::services::tests_support::fixture_paths;

    fn instance(version: &str, port: u16) -> Instance {
        Instance {
            pinned_build: None,
            name: suggest_name(Engine::Postgresql, version, &[]),
            engine: Engine::Postgresql,
            version: version.to_owned(),
            port: Port(port),
            start_on_open: false,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        }
    }

    #[test]
    fn postgresql_conf_for_every_catalog_series() {
        let paths = fixture_paths();
        let catalog = Catalog::built_in().unwrap();
        for (index, release) in catalog
            .releases(ComponentKind::Postgresql)
            .into_iter()
            .enumerate()
        {
            let text = postgres_conf(
                &paths,
                &instance(&release.version, 5433 + u16::try_from(index).unwrap()),
            )
            .unwrap();
            insta::assert_snapshot!(format!("postgresql_conf_{}", release.version), text);
        }
    }

    #[test]
    fn the_fields_come_before_the_override_and_kept_options_after_it() {
        let paths = fixture_paths();
        let mut postgres = instance("18.7", 5433);
        postgres.config.shared_buffers = "1g".to_owned();
        postgres.config.work_mem = "16M".to_owned();
        postgres.config.pg_max_connections = 250;
        postgres.config.log_min_duration_statement = 500;
        let text = postgres_conf(&paths, &postgres).unwrap();
        let include = text
            .find("\ninclude_if_exists 'D:/PenDevoFixture/data/etc/instances/postgresql-18/postgresql.override.conf'\n")
            .unwrap();
        for field in [
            "\nshared_buffers = 1GB\n",
            "\nwork_mem = 16MB\n",
            "\nmax_connections = 250\n",
            "\nlog_min_duration_statement = 500\n",
            "\ninclude_if_exists 'D:/PenDevoFixture/data/databases/postgresql-18/postgresql.conf'\n",
        ] {
            assert!(text.find(field).unwrap() < include, "{field}");
        }
        for kept in [
            "\ndata_directory = 'D:/PenDevoFixture/data/databases/postgresql-18'\n",
            "\nhba_file = 'D:/PenDevoFixture/data/etc/instances/postgresql-18/pg_hba.conf'\n",
            "\nport = 5433\n",
            "\nlisten_addresses = '127.0.0.1'\n",
            "\nlogging_collector = off\n",
            "\n# hosts_file: PostgreSQL 18 has no SNI hosts file\n",
        ] {
            assert!(text.find(kept).unwrap() > include, "{kept}");
        }
        let newer = postgres_conf(&paths, &instance("19.0", 5434)).unwrap();
        let hosts = newer
            .find("\nhosts_file = 'D:/PenDevoFixture/data/databases/postgresql-19/pg_hosts.conf'\n")
            .unwrap();
        assert!(
            hosts
                > newer
                    .find("\ninclude_if_exists 'D:/PenDevoFixture/data/etc")
                    .unwrap()
        );
        postgres.config.work_mem = "lots".to_owned();
        let error = postgres_conf(&paths, &postgres).unwrap_err().to_string();
        assert!(error.contains("work_mem"), "{error}");
    }

    #[test]
    fn only_postgres_signs_in_without_a_password() {
        let hba = postgres_hba();
        assert!(hba.contains("host    all       postgres  127.0.0.1/32   trust\n"));
        assert!(hba.contains("host    all       all       127.0.0.1/32   scram-sha-256\n"));
        assert_eq!(hba.matches("trust").count(), 2);
    }

    #[test]
    fn the_override_file_is_created_once() {
        let root = std::env::temp_dir().join(format!("pendevo-pg-override-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let postgres = instance("17.12", 5433);
        write_postgres_conf(&paths, &postgres).unwrap();
        let path = postgres_override_path(&paths, &postgres);
        let first = std::fs::read_to_string(&path).unwrap();
        insta::assert_snapshot!("postgresql_override_conf", first);
        assert!(postgres_hba_path(&paths, &postgres).is_file());
        std::fs::write(&path, "work_mem = 8MB\n").unwrap();
        write_postgres_conf(&paths, &postgres).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "work_mem = 8MB\n");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
