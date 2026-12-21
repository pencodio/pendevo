//! MySQL: the generated `my.ini` of an instance (spec: "Service-specific rules" for MySQL).

use std::collections::BTreeMap;

use crate::databases::instance::{Engine, Instance};
use crate::paths::Paths;
use crate::services::{ConfigError, create_if_missing, render, slashed, write_file};

const TEMPLATE: &str = include_str!("../../../../assets/templates/my.ini");

/// Returns where an instance's `my.ini` is written: `<data>\etc\instances\<instance>\my.ini`.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
pub fn my_ini_path(paths: &Paths, instance: &Instance) -> std::path::PathBuf {
    paths.instance_etc(&instance.name).join("my.ini")
}

/// Returns the only folder where the server reads and writes files for SQL
/// (`secure_file_priv`): `<data>\run\mysql-files\<instance>`.
///
/// * `paths` - the app folders.
/// * `instance` - a MySQL or MariaDB instance.
pub fn mysql_files_folder(paths: &Paths, instance: &Instance) -> std::path::PathBuf {
    paths.run().join("mysql-files").join(&instance.name)
}

/// Name of the override file of a MySQL or MariaDB instance, next to its `my.ini`.
pub const MY_OVERRIDE_FILE: &str = "my.override.ini";

/// Returns the instance's override file: `<data>\etc\instances\<instance>\my.override.ini`.
///
/// * `paths` - the app folders.
/// * `instance` - a MySQL or MariaDB instance.
pub fn my_override_path(paths: &Paths, instance: &Instance) -> std::path::PathBuf {
    paths.instance_etc(&instance.name).join(MY_OVERRIDE_FILE)
}

/// Returns the text of a new override file: what it is for, the options PenDevo keeps, and
/// commented examples.
///
/// * `paths` - the app folders; they give the instance's exact version.
/// * `instance` - a MySQL or MariaDB instance.
pub fn my_override_text(paths: &Paths, instance: &Instance) -> String {
    let version =
        crate::builds::version_of_pin(&paths.bin(), instance.engine.component(), &instance.version);
    let kept = if has_x_plugin(instance.engine, &version) {
        "basedir, datadir, port, bind-address, mysqlx-bind-address, log-error, pid-file"
    } else {
        "basedir, datadir, port, bind-address, log-error, pid-file"
    };
    format!(
        "# Your own options for instance {name} ({engine}).\n\
         # PenDevo reads this file on every start of the instance, after the options set in\n\
         # Databases › Config, so a value here wins over those. PenDevo created this file once\n\
         # and never changes it. Restart the instance after an edit.\n\
         #\n\
         # PenDevo keeps these for itself; setting them here changes nothing:\n\
         #   {kept}\n\
         # An option the server does not know stops it from starting; the reason is in\n\
         # mysql-error.log of this instance.\n\
         \n\
         [mysqld]\n\
         # Examples: remove the # at the start of a line to use it.\n\
         # wait_timeout=600\n\
         # innodb_log_buffer_size=64M\n\
         # slow_query_log=ON\n\
         # long_query_time=2\n\
         # general_log=ON\n",
        name = instance.name,
        engine = instance.engine.display_name(),
    )
}

/// Generates `my.ini` for one MySQL instance.
///
/// * `paths` - the app folders.
/// * `instance` - the instance; its config gives the options.
///
/// Returns the file content.
pub fn my_ini(paths: &Paths, instance: &Instance) -> Result<String, ConfigError> {
    let options = &instance.config;
    options
        .validate(instance.engine)
        .map_err(ConfigError::InvalidOption)?;
    let bin = paths.bin();
    let basedir = crate::catalog::install::component_dir(
        &bin,
        instance.engine.component(),
        &instance.version,
    );
    let logs = paths.instance_logs(&instance.name);
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    let version =
        crate::builds::version_of_pin(&bin, instance.engine.component(), &instance.version);
    values.insert("instance", instance.name.clone());
    values.insert("engine", instance.engine.display_name().to_owned());
    values.insert("mysqlx", mysqlx_line(instance.engine, &version));
    values.insert(
        "mysqlx_bind_address",
        mysqlx_bind_address_line(instance.engine, &version),
    );
    values.insert("mysql_version", version);
    values.insert("basedir", slashed(&basedir));
    values.insert("datadir", slashed(&instance.data_folder(paths.data())));
    values.insert("port", instance.port.to_string());
    values.insert(
        "buffer_pool_size",
        options.innodb_buffer_pool_size.trim().to_owned(),
    );
    values.insert(
        "max_allowed_packet",
        options.max_allowed_packet.trim().to_owned(),
    );
    values.insert("max_connections", options.max_connections.to_string());
    values.insert("override_name", MY_OVERRIDE_FILE.to_owned());
    values.insert("override", slashed(&my_override_path(paths, instance)));
    values.insert("sql_mode", sql_mode_line(&options.sql_mode));
    values.insert("error_log", slashed(&logs.join("mysql-error.log")));
    values.insert(
        "secure_file_priv",
        slashed(&mysql_files_folder(paths, instance)),
    );
    values.insert(
        "pid_file",
        slashed(&paths.run().join(format!("{}.pid", instance.name))),
    );
    render("my.ini", TEMPLATE, &values)
}

/// Writes `etc\instances\<instance>\my.ini`, creates the override file when it is missing,
/// and creates the instance's log folder and `run`.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
///
/// Returns the path of `my.ini`.
pub fn write_my_ini(paths: &Paths, instance: &Instance) -> Result<std::path::PathBuf, ConfigError> {
    let text = my_ini(paths, instance)?;
    for folder in [
        paths.instance_logs(&instance.name),
        paths.run(),
        mysql_files_folder(paths, instance),
    ] {
        if let Err(source) = std::fs::create_dir_all(&folder) {
            return Err(ConfigError::Write {
                path: folder,
                source,
            });
        }
    }
    create_if_missing(
        &my_override_path(paths, instance),
        &my_override_text(paths, instance),
    )?;
    let path = my_ini_path(paths, instance);
    write_file(&path, &text)?;
    Ok(path)
}

/// Tells whether a server has the X Plugin: MySQL 8.0 and later do, MySQL 5.7 and MariaDB
/// do not.
///
/// * `engine` - MySQL or MariaDB.
/// * `version` - the exact version.
///
/// Returns true for MySQL 8.0 and later.
fn has_x_plugin(engine: Engine, version: &str) -> bool {
    engine == Engine::Mysql
        && crate::catalog::compare_versions(version, "8.0") != std::cmp::Ordering::Less
}

/// Turns the X Plugin off on MySQL 8. MySQL 5.7 and MariaDB have no X Plugin and stop at an
/// unknown `mysqlx` option, so their line is only a comment.
///
/// * `engine` - MySQL or MariaDB.
/// * `version` - the exact version.
///
/// Returns the line for `my.ini`.
fn mysqlx_line(engine: Engine, version: &str) -> String {
    if has_x_plugin(engine, version) {
        "mysqlx=OFF".to_owned()
    } else if engine == Engine::Mariadb {
        "# mysqlx: MariaDB has no X Plugin to turn off".to_owned()
    } else {
        "# mysqlx: MySQL 5.7 has no X Plugin to turn off".to_owned()
    }
}

/// Keeps the X Protocol port on 127.0.0.1 on MySQL 8. That port listens on every address by
/// default, so `mysqlx=ON` in the override file would open it to the network. `loose-` makes
/// a server that does not know the option only warn. The text goes right after the
/// `bind-address` line of the kept options; MySQL 5.7 and MariaDB get nothing, so their
/// `my.ini` stays the same.
///
/// * `engine` - MySQL or MariaDB.
/// * `version` - the exact version.
///
/// Returns the text to add after `bind-address=127.0.0.1` (starting with a line break), or "".
fn mysqlx_bind_address_line(engine: Engine, version: &str) -> String {
    if has_x_plugin(engine, version) {
        "\nloose-mysqlx-bind-address=127.0.0.1".to_owned()
    } else {
        String::new()
    }
}

/// An empty value or "default" keeps the server's own `sql_mode`.
fn sql_mode_line(sql_mode: &str) -> String {
    let trimmed = sql_mode.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
        "# sql_mode: the server default".to_owned()
    } else {
        // The value goes inside quotes; quotes and line breaks in it are dropped.
        let cleaned: String = trimmed
            .chars()
            .filter(|character| *character != '"' && !character.is_control())
            .collect();
        format!("sql_mode=\"{cleaned}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, ComponentKind};
    use crate::databases::instance::suggest_name;
    use crate::ports::Port;
    use crate::services::tests_support::fixture_paths;

    fn instance(version: &str, port: u16) -> Instance {
        engine_instance(Engine::Mysql, version, port)
    }

    fn engine_instance(engine: Engine, version: &str, port: u16) -> Instance {
        Instance {
            pinned_build: None,
            name: suggest_name(engine, version, &[]),
            engine,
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
    fn my_ini_for_every_catalog_version() {
        let paths = fixture_paths();
        let catalog = Catalog::built_in().unwrap();
        let mut releases = catalog.releases(ComponentKind::Mysql);
        releases.extend(catalog.releases(ComponentKind::Mariadb));
        for (index, release) in releases.into_iter().enumerate() {
            let engine = if release.kind == ComponentKind::Mariadb {
                Engine::Mariadb
            } else {
                Engine::Mysql
            };
            let port = 3307 + u16::try_from(index).unwrap();
            let text = my_ini(&paths, &engine_instance(engine, &release.version, port)).unwrap();
            let name = format!("my_ini_{}_{}", release.kind.folder_name(), release.version);
            insta::assert_snapshot!(name, text);
        }
    }

    #[test]
    fn only_mysql_8_turns_the_x_plugin_off() {
        let paths = fixture_paths();
        let mysql_8 = my_ini(&paths, &instance("8.0.46", 3307)).unwrap();
        assert!(mysql_8.contains("\nmysqlx=OFF\n"));
        let mysql_5 = my_ini(&paths, &instance("5.7.44", 3307)).unwrap();
        assert!(!mysql_5.contains("\nmysqlx="));
        assert!(!mysql_5.contains("mysqlx-bind-address"));
        let mariadb = my_ini(&paths, &engine_instance(Engine::Mariadb, "11.4.14", 3307)).unwrap();
        assert!(!mariadb.contains("\nmysqlx="));
        assert!(!mariadb.contains("mysqlx-bind-address"));
        assert!(mariadb.contains("on MariaDB 11.4.14."));
        assert!(mariadb.contains("basedir=\"D:/PenDevoFixture/data/bin/mariadb/11.4.14\""));
    }

    #[test]
    fn sql_mode_and_pool_size() {
        let paths = fixture_paths();
        let mut mysql = instance("8.4.13", 3307);
        mysql.config.sql_mode = "NO_ENGINE_SUBSTITUTION\"\n".to_owned();
        let text = my_ini(&paths, &mysql).unwrap();
        assert!(text.contains("sql_mode=\"NO_ENGINE_SUBSTITUTION\"\n"));
        assert!(text.contains("datadir=\"D:/PenDevoFixture/data/databases/mysql-8.4\""));
        assert!(
            text.contains(
                "\nsecure_file_priv=\"D:/PenDevoFixture/data/run/mysql-files/mysql-8.4\"\n"
            )
        );
        mysql.config.innodb_buffer_pool_size = "lots".to_owned();
        assert!(my_ini(&paths, &mysql).is_err());
    }

    #[test]
    fn the_fields_come_before_the_override_and_kept_options_after_it() {
        let paths = fixture_paths();
        let mut mysql = instance("8.4.13", 3307);
        mysql.config.innodb_buffer_pool_size = "1G".to_owned();
        mysql.config.max_allowed_packet = "256M".to_owned();
        mysql.config.max_connections = 500;
        let text = my_ini(&paths, &mysql).unwrap();
        let include = text
            .find("\n!include D:/PenDevoFixture/data/etc/instances/mysql-8.4/my.override.ini\n")
            .unwrap();
        for field in [
            "\ninnodb_buffer_pool_size=1G\n",
            "\nmax_allowed_packet=256M\n",
            "\nmax_connections=500\n",
        ] {
            assert!(text.find(field).unwrap() < include, "{field}");
        }
        for kept in [
            "\nbasedir=",
            "\ndatadir=",
            "\nport=3307\n",
            "\nbind-address=",
            "\nloose-mysqlx-bind-address=127.0.0.1\n",
            "\nlog-error=",
            "\npid-file=",
        ] {
            assert!(text.find(kept).unwrap() > include, "{kept}");
        }
        mysql.config.max_connections = 0;
        let error = my_ini(&paths, &mysql).unwrap_err().to_string();
        assert!(error.contains("max_connections"), "{error}");
    }

    #[test]
    fn the_override_file_lists_mysqlx_bind_address_only_on_mysql_8() {
        let paths = fixture_paths();
        let kept_line = |instance: &Instance| -> String {
            my_override_text(&paths, instance)
                .lines()
                .find(|line| line.starts_with("#   basedir"))
                .unwrap()
                .to_owned()
        };
        for version in ["8.0.46", "8.4.13"] {
            assert!(
                kept_line(&instance(version, 3307)).contains(", mysqlx-bind-address,"),
                "{version}"
            );
        }
        assert!(!kept_line(&instance("5.7.44", 3307)).contains("mysqlx"));
        let mariadb = engine_instance(Engine::Mariadb, "11.4.14", 3307);
        assert!(!kept_line(&mariadb).contains("mysqlx"));
    }

    #[test]
    fn the_override_file_is_created_once() {
        let root = std::env::temp_dir().join(format!("pendevo-my-override-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let mysql = instance("8.4.13", 3307);
        write_my_ini(&paths, &mysql).unwrap();
        let path = my_override_path(&paths, &mysql);
        let first = std::fs::read_to_string(&path).unwrap();
        insta::assert_snapshot!("my_override_ini", first);
        std::fs::write(&path, "[mysqld]\nwait_timeout=60\n").unwrap();
        write_my_ini(&paths, &mysql).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[mysqld]\nwait_timeout=60\n"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
