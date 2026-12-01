//! MySQL: the generated `my.ini` of an instance (spec: "Service-specific rules" for MySQL).

use std::collections::BTreeMap;

use crate::databases::instance::Instance;
use crate::paths::Paths;
use crate::services::{ConfigError, parse_size, render, slashed, write_file};
use crate::settings::DatabaseSettings;

const TEMPLATE: &str = include_str!("../../../../assets/templates/my.ini");

/// Returns where an instance's `my.ini` is written: `<data>\etc\instances\<instance>\my.ini`.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
pub fn my_ini_path(paths: &Paths, instance: &Instance) -> std::path::PathBuf {
    paths.instance_etc(&instance.name).join("my.ini")
}

/// Generates `my.ini` for one MySQL instance.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
/// * `options` - Settings → Database instances.
///
/// Returns the file content.
pub fn my_ini(
    paths: &Paths,
    instance: &Instance,
    options: &DatabaseSettings,
) -> Result<String, ConfigError> {
    if parse_size(&options.innodb_buffer_pool_size).is_none() {
        return Err(ConfigError::InvalidSize {
            setting: "innodb_buffer_pool_size",
            value: options.innodb_buffer_pool_size.clone(),
        });
    }
    let bin = paths.bin();
    let basedir = crate::catalog::install::component_dir(
        &bin,
        crate::catalog::ComponentKind::Mysql,
        &instance.version,
    );
    let logs = paths.instance_logs(&instance.name);
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    let version = crate::builds::version_of_pin(
        &bin,
        crate::catalog::ComponentKind::Mysql,
        &instance.version,
    );
    values.insert("instance", instance.name.clone());
    values.insert("mysqlx", mysqlx_line(&version));
    values.insert("mysql_version", version);
    values.insert("basedir", slashed(&basedir));
    values.insert("datadir", slashed(&instance.data_folder(paths.data())));
    values.insert("port", instance.port.to_string());
    values.insert("buffer_pool_size", options.innodb_buffer_pool_size.clone());
    values.insert("sql_mode", sql_mode_line(&options.sql_mode));
    values.insert("error_log", slashed(&logs.join("mysql-error.log")));
    values.insert(
        "pid_file",
        slashed(&paths.run().join(format!("{}.pid", instance.name))),
    );
    render("my.ini", TEMPLATE, &values)
}

/// Writes `etc\instances\<instance>\my.ini` and creates the instance's log folder and `run`.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
/// * `options` - Settings → Database instances.
///
/// Returns the path of `my.ini`.
pub fn write_my_ini(
    paths: &Paths,
    instance: &Instance,
    options: &DatabaseSettings,
) -> Result<std::path::PathBuf, ConfigError> {
    let text = my_ini(paths, instance, options)?;
    for folder in [paths.instance_logs(&instance.name), paths.run()] {
        if let Err(source) = std::fs::create_dir_all(&folder) {
            return Err(ConfigError::Write {
                path: folder,
                source,
            });
        }
    }
    let path = my_ini_path(paths, instance);
    write_file(&path, &text)?;
    Ok(path)
}

/// Turns the X Plugin off on MySQL 8. MySQL 5.7 has no X Plugin loaded and stops at an
/// unknown `mysqlx` option, so its line is only a comment.
///
/// * `version` - the exact MySQL version.
///
/// Returns the line for `my.ini`.
fn mysqlx_line(version: &str) -> String {
    let is_mysql_8_or_later =
        crate::catalog::compare_versions(version, "8.0") != std::cmp::Ordering::Less;
    if is_mysql_8_or_later {
        "mysqlx=OFF".to_owned()
    } else {
        "# mysqlx: MySQL 5.7 has no X Plugin to turn off".to_owned()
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
    use crate::databases::instance::{Engine, series};
    use crate::ports::Port;
    use crate::services::tests_support::fixture_paths;

    fn instance(version: &str, port: u16) -> Instance {
        Instance {
            name: format!("mysql-{}", series(version)),
            engine: Engine::Mysql,
            version: version.to_owned(),
            port: Port(port),
            start_on_open: false,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
        }
    }

    #[test]
    fn my_ini_for_every_catalog_version() {
        let paths = fixture_paths();
        for (index, release) in Catalog::built_in()
            .unwrap()
            .releases(ComponentKind::Mysql)
            .into_iter()
            .enumerate()
        {
            let port = 3307 + index as u16;
            let text = my_ini(
                &paths,
                &instance(&release.version, port),
                &DatabaseSettings::default(),
            )
            .unwrap();
            insta::assert_snapshot!(format!("my_ini_{}", release.version), text);
        }
    }

    #[test]
    fn only_mysql_8_turns_the_x_plugin_off() {
        let paths = fixture_paths();
        let options = DatabaseSettings::default();
        let mysql_8 = my_ini(&paths, &instance("8.0.46", 3307), &options).unwrap();
        assert!(mysql_8.contains("\nmysqlx=OFF\n"));
        let mysql_5 = my_ini(&paths, &instance("5.7.44", 3307), &options).unwrap();
        assert!(!mysql_5.contains("\nmysqlx="));
    }

    #[test]
    fn sql_mode_and_pool_size() {
        let paths = fixture_paths();
        let mut options = DatabaseSettings {
            sql_mode: "NO_ENGINE_SUBSTITUTION\"\n".to_owned(),
            ..DatabaseSettings::default()
        };
        let text = my_ini(&paths, &instance("8.4.13", 3307), &options).unwrap();
        assert!(text.contains("sql_mode=\"NO_ENGINE_SUBSTITUTION\"\n"));
        assert!(text.contains("datadir=\"D:/PenDevo/data/databases/mysql-8.4\""));
        options.innodb_buffer_pool_size = "lots".to_owned();
        assert!(my_ini(&paths, &instance("8.4.13", 3307), &options).is_err());
    }
}
