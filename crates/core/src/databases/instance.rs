//! Database instances (spec: "Instances", screens 2.1 and 2.2), stored in
//! `<data>\instances.json`.
//!
//! An instance has a name, an engine, an exact version, its own port and data folder. Its
//! MySQL and MongoDB data folder belongs to one release series (8.4, 8.0): a patch upgrade
//! keeps the data, a series change needs a new instance.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::ComponentKind;
use crate::databases::admin::Access;
use crate::databases::config::InstanceConfig;
use crate::databases::secret::Secret;
use crate::ports::{NoFreePort, Port, allocate};
use crate::project::Reservation;
use crate::settings::{PortRanges, SettingsError, read_json, write_json};

/// Name of the instance list in `<data>`.
pub const INSTANCES_FILE: &str = "instances.json";

/// A database engine. There are four families: the SQL servers (MySQL, MariaDB,
/// PostgreSQL), the document database MongoDB, the cache Redis and the search engine
/// Meilisearch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Mysql,
    Mariadb,
    Redis,
    Postgresql,
    Mongodb,
    Meilisearch,
}

impl Engine {
    /// Every engine, in the order lists group instances by engine (Start with, 1.4d). A new
    /// engine is added here and in the matches below; nothing else needs to know it.
    pub const ALL: [Engine; 6] = [
        Engine::Mysql,
        Engine::Mariadb,
        Engine::Postgresql,
        Engine::Mongodb,
        Engine::Redis,
        Engine::Meilisearch,
    ];

    /// Returns the user a project connects as when it has none of its own: `root` on MySQL
    /// and MariaDB, `postgres` on PostgreSQL, `None` for an engine without users (Redis,
    /// Meilisearch) and for MongoDB, whose user depends on the instance's authentication switch (see
    /// [`Instance::default_user`]).
    pub fn default_user(self) -> Option<&'static str> {
        match self {
            Engine::Mysql | Engine::Mariadb => Some("root"),
            Engine::Postgresql => Some("postgres"),
            Engine::Redis | Engine::Mongodb | Engine::Meilisearch => None,
        }
    }

    /// Returns the component that provides this engine.
    pub fn component(self) -> ComponentKind {
        match self {
            Engine::Mysql => ComponentKind::Mysql,
            Engine::Mariadb => ComponentKind::Mariadb,
            Engine::Redis => ComponentKind::Redis,
            Engine::Postgresql => ComponentKind::Postgresql,
            Engine::Mongodb => ComponentKind::Mongodb,
            Engine::Meilisearch => ComponentKind::Meilisearch,
        }
    }

    /// Returns whether the engine is a SQL server with databases, users, backups and
    /// import in PenDevo: MySQL, MariaDB and PostgreSQL.
    pub fn is_sql(self) -> bool {
        match self {
            Engine::Mysql | Engine::Mariadb | Engine::Postgresql => true,
            Engine::Redis | Engine::Mongodb | Engine::Meilisearch => false,
        }
    }

    /// Returns whether PenDevo shows databases, users, backups and import for the engine:
    /// the SQL servers and MongoDB, not Redis or Meilisearch (whose backups are dumps of the
    /// whole instance). MongoDB does them with its own tools
    /// (`mongosh`, `mongodump`), so code that runs SQL checks [`Engine::is_sql`] instead.
    pub fn has_databases(self) -> bool {
        match self {
            Engine::Mysql | Engine::Mariadb | Engine::Postgresql | Engine::Mongodb => true,
            Engine::Redis | Engine::Meilisearch => false,
        }
    }

    /// Returns whether the engine is MySQL or MariaDB, managed through `pendevo_admin` with
    /// the `mysql` client.
    pub fn is_mysql_family(self) -> bool {
        match self {
            Engine::Mysql | Engine::Mariadb => true,
            Engine::Redis | Engine::Postgresql | Engine::Mongodb | Engine::Meilisearch => false,
        }
    }

    /// Returns whether the engine is light to start: Redis and Meilisearch, which start
    /// before the SQL servers and MongoDB when PenDevo opens (roadmap 40.2).
    pub fn starts_light(self) -> bool {
        match self {
            Engine::Redis | Engine::Meilisearch => true,
            Engine::Mysql | Engine::Mariadb | Engine::Postgresql | Engine::Mongodb => false,
        }
    }

    /// Returns the name shown to the user.
    pub fn display_name(self) -> &'static str {
        match self {
            Engine::Mysql => "MySQL",
            Engine::Mariadb => "MariaDB",
            Engine::Redis => "Redis",
            Engine::Postgresql => "PostgreSQL",
            Engine::Mongodb => "MongoDB",
            Engine::Meilisearch => "Meilisearch",
        }
    }
}

/// A user PenDevo created on a MySQL instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbUser {
    pub name: String,
    pub password: Secret,
    pub access: Access,
}

/// One database instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    /// Also the folder name under `data`, `logs` and `backups`.
    pub name: String,
    pub engine: Engine,
    /// The build id the instance runs (an older file, or an instance added while its build
    /// was still downloading, holds a version instead).
    pub version: String,
    /// The version and folder name of that build, so a build whose folder is gone can still
    /// be named. Filled at each scan of `bin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_build: Option<crate::builds::PinnedBuild>,
    pub port: Port,
    #[serde(default)]
    pub start_on_open: bool,
    /// Set after the first start created the data folder and `pendevo_admin`.
    #[serde(default)]
    pub initialized: bool,
    /// The password of `pendevo_admin` (MySQL and MariaDB; MongoDB once authentication was
    /// turned on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin_password: Option<Secret>,
    /// Root's password when the user set one in PenDevo; `None` means empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_password: Option<Secret>,
    #[serde(default)]
    pub users: Vec<DbUser>,
    /// The options set in the Instance config dialog (milestone 11).
    #[serde(default)]
    pub config: InstanceConfig,
}

impl Instance {
    /// Returns the user a project connects as when it has none of its own: the engine's
    /// (see [`Engine::default_user`]), and on MongoDB with authentication on PenDevo's own
    /// admin user, the only one every MongoDB instance has.
    pub fn default_user(&self) -> Option<&'static str> {
        match self.engine {
            Engine::Mongodb if self.config.auth => Some(crate::databases::admin::ADMIN_USER),
            _ => self.engine.default_user(),
        }
    }

    /// Returns the password a project connects with when it has no user of its own: root's
    /// on MySQL and MariaDB, the server password on Redis, `pendevo_admin`'s on MongoDB with
    /// authentication on, the master key on Meilisearch with the key on; `None` when there is
    /// none.
    pub fn default_password(&self) -> Option<&Secret> {
        match self.engine {
            Engine::Mysql | Engine::Mariadb => self.root_password.as_ref(),
            Engine::Redis => self.config.password.as_ref(),
            Engine::Postgresql => None,
            Engine::Mongodb if self.config.auth => self.admin_password.as_ref(),
            Engine::Mongodb => None,
            Engine::Meilisearch if self.config.master_key => self.config.master_key_secret.as_ref(),
            Engine::Meilisearch => None,
        }
    }

    /// Returns `<data>\databases\<instance>`.
    ///
    /// * `data_dir` - `<data>`.
    pub fn data_folder(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("databases").join(&self.name)
    }

    /// Returns what this instance reserves, for conflict checks with projects.
    pub fn reservation(&self) -> Reservation {
        Reservation {
            owner: format!("instance {}", self.name),
            name: Some(self.name.clone()),
            domains: Vec::new(),
            ports: vec![self.port],
        }
    }

    /// Checks whether the instance may switch to another version of its engine. MySQL,
    /// MariaDB, MongoDB and Meilisearch keep their data only within one release series,
    /// PostgreSQL only within one major version.
    ///
    /// * `new_version` - the version to switch to.
    ///
    /// Returns a message for the user when the switch is not allowed.
    pub fn can_switch_to(&self, new_version: &str) -> Result<(), String> {
        match self.engine {
            Engine::Mysql | Engine::Mariadb | Engine::Mongodb | Engine::Meilisearch => {
                if self.initialized && series(&self.version) != series(new_version) {
                    return Err(format!(
                        "{} holds {} {} data. A different series ({}) cannot open it; add a new instance instead.",
                        self.name,
                        self.engine.display_name(),
                        series(&self.version),
                        series(new_version)
                    ));
                }
                Ok(())
            }
            Engine::Postgresql => {
                if self.initialized && major(&self.version) != major(new_version) {
                    return Err(format!(
                        "{} holds PostgreSQL {} data. PostgreSQL {} cannot open it; add a new instance instead.",
                        self.name,
                        major(&self.version),
                        major(new_version)
                    ));
                }
                Ok(())
            }
            Engine::Redis => Ok(()),
        }
    }
}

/// Returns the version line an instance's data belongs to; an instance may only change to
/// another build of the same line: "8.4" for MySQL, MariaDB and MongoDB and "1.59" for
/// Meilisearch (one release series), "18" for PostgreSQL and "7" for Redis (one major version).
///
/// * `engine` - the engine.
/// * `version` - an exact version.
pub fn version_line(engine: Engine, version: &str) -> String {
    match engine {
        Engine::Mysql | Engine::Mariadb | Engine::Mongodb | Engine::Meilisearch => series(version),
        Engine::Postgresql | Engine::Redis => major(version).to_owned(),
    }
}

/// Returns the major version: "18.7" gives "18".
///
/// * `version` - an exact version.
pub fn major(version: &str) -> &str {
    version.split('.').next().unwrap_or(version)
}

/// Returns the release series of a version: "8.4.13" gives "8.4".
///
/// * `version` - an exact version.
pub fn series(version: &str) -> String {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[0], parts[1])
    } else {
        version.to_owned()
    }
}

/// Suggests a name for a new instance: "mysql-8.4", then "mysql-8.4-2" and so on; MongoDB
/// and Meilisearch instances are named by series too ("mongodb-8.0", "meilisearch-1.59").
///
/// * `engine` - the engine.
/// * `version` - the exact version.
/// * `taken` - names already used by instances and projects.
pub fn suggest_name(engine: Engine, version: &str, taken: &[String]) -> String {
    let base = match engine {
        Engine::Mysql => format!("mysql-{}", series(version)),
        Engine::Mariadb => format!("mariadb-{}", series(version)),
        Engine::Redis => format!("redis-{}", major(version)),
        Engine::Postgresql => format!("postgresql-{}", major(version)),
        Engine::Mongodb => format!("mongodb-{}", series(version)),
        Engine::Meilisearch => format!("meilisearch-{}", series(version)),
    };
    if !taken.contains(&base) {
        return base;
    }
    let mut number = 2;
    loop {
        let candidate = format!("{base}-{number}");
        if !taken.contains(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

/// Checks an instance name. Like a project name, but dots are allowed ("mysql-8.4").
///
/// * `name` - the name to check.
pub fn validate_instance_name(name: &str) -> Result<(), String> {
    let without_dots = name.replace('.', "-");
    crate::project::validate_name(&without_dots)?;
    if name.contains("..") || name.starts_with('.') || name.ends_with('.') {
        return Err("Dots must sit between other characters.".to_owned());
    }
    Ok(())
}

/// Picks the port of a new instance.
///
/// * `engine` - MySQL starts at Settings' MySQL port, Redis at the Redis port, PostgreSQL
///   at the PostgreSQL port, MongoDB at the MongoDB port, Meilisearch at the Meilisearch port.
/// * `ranges` - the port ranges.
/// * `reserved` - every port saved anywhere.
/// * `is_free` - the bind check.
pub fn new_instance_port(
    engine: Engine,
    ranges: &PortRanges,
    reserved: &[Port],
    is_free: &dyn Fn(Port) -> bool,
) -> Result<Port, NoFreePort> {
    let start = match engine {
        Engine::Mysql | Engine::Mariadb => ranges.mysql,
        Engine::Redis => ranges.redis,
        Engine::Postgresql => ranges.postgresql,
        Engine::Mongodb => ranges.mongodb,
        Engine::Meilisearch => ranges.meilisearch,
    };
    allocate(start, 1, reserved, is_free)
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct InstancesFile {
    #[serde(default)]
    schema: u32,
    #[serde(default)]
    instances: Vec<Instance>,
}

/// Loads `<data>\instances.json`; no file means no instances.
///
/// * `data_dir` - `<data>`.
pub fn load_instances(data_dir: &Path) -> Result<Vec<Instance>, SettingsError> {
    match read_json::<InstancesFile>(&data_dir.join(INSTANCES_FILE))? {
        Some(file) => Ok(file.instances),
        None => Ok(Vec::new()),
    }
}

/// Saves the instance list.
///
/// * `data_dir` - `<data>`.
/// * `instances` - every instance.
pub fn save_instances(data_dir: &Path, instances: &[Instance]) -> Result<(), SettingsError> {
    let file = InstancesFile {
        schema: 1,
        instances: instances.to_vec(),
    };
    write_json(&data_dir.join(INSTANCES_FILE), &file)
}

/// Returns the instances that run a component version, for blocking Remove in Components.
///
/// * `instances` - every instance.
/// * `kind` - the component.
/// * `version` - the version about to be removed.
pub fn instances_using(instances: &[Instance], kind: ComponentKind, version: &str) -> Vec<String> {
    let mut names = Vec::new();
    for instance in instances {
        if instance.engine.component() == kind && instance.version == version {
            names.push(instance.name.clone());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mysql(name: &str, version: &str, port: u16) -> Instance {
        Instance {
            pinned_build: None,
            name: name.to_owned(),
            engine: Engine::Mysql,
            version: version.to_owned(),
            port: Port(port),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        }
    }

    #[test]
    fn series_and_names() {
        assert_eq!(series("8.4.13"), "8.4");
        assert_eq!(suggest_name(Engine::Mysql, "8.4.13", &[]), "mysql-8.4");
        let taken = vec!["mysql-8.4".to_owned(), "mysql-8.4-2".to_owned()];
        assert_eq!(suggest_name(Engine::Mysql, "8.4.13", &taken), "mysql-8.4-3");
        assert_eq!(suggest_name(Engine::Redis, "8.12.0", &[]), "redis-8");
        assert_eq!(
            suggest_name(Engine::Postgresql, "18.7", &[]),
            "postgresql-18"
        );
        assert!(validate_instance_name("mysql-8.4").is_ok());
        for bad in ["mysql..8", ".mysql", "MySQL", "proxy", "a/b"] {
            assert!(validate_instance_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_mysql_instance_keeps_its_series() {
        let instance = mysql("mysql-8.4", "8.4.13", 3307);
        assert!(instance.can_switch_to("8.4.14").is_ok());
        let error = instance.can_switch_to("8.0.46").unwrap_err();
        assert!(error.contains("new instance"), "{error}");
        let mut fresh = instance;
        fresh.initialized = false;
        assert!(
            fresh.can_switch_to("8.0.46").is_ok(),
            "no data yet, so any version is fine"
        );
    }

    #[test]
    fn a_postgresql_instance_keeps_its_major_version() {
        let mut instance = mysql("postgresql-17", "17.12", 5433);
        instance.engine = Engine::Postgresql;
        assert!(instance.can_switch_to("17.13").is_ok());
        let error = instance.can_switch_to("18.7").unwrap_err();
        assert!(error.contains("PostgreSQL 17 data"), "{error}");
        assert_eq!(Engine::Postgresql.component(), ComponentKind::Postgresql);
        assert!(Engine::Postgresql.is_sql());
        assert!(!Engine::Postgresql.is_mysql_family());
    }

    #[test]
    fn a_mongodb_instance_keeps_its_series() {
        let mut instance = mysql("mongodb-8.0", "8.0.38", 27018);
        instance.engine = Engine::Mongodb;
        assert!(instance.can_switch_to("8.0.40").is_ok());
        let error = instance.can_switch_to("7.0.25").unwrap_err();
        assert!(error.contains("MongoDB 8.0 data"), "{error}");
        assert_eq!(version_line(Engine::Mongodb, "8.0.38"), "8.0");
        assert_eq!(suggest_name(Engine::Mongodb, "8.0.38", &[]), "mongodb-8.0");
        assert_eq!(Engine::Mongodb.component(), ComponentKind::Mongodb);
        assert_eq!(Engine::Mongodb.display_name(), "MongoDB");
        assert!(!Engine::Mongodb.is_sql());
        assert!(!Engine::Mongodb.is_mysql_family());
        assert!(Engine::Mongodb.has_databases());
        assert!(!Engine::Redis.has_databases());
        assert!(Engine::Postgresql.has_databases());
        assert_eq!(
            instance.data_folder(Path::new("D:/data")),
            Path::new("D:/data").join("databases").join("mongodb-8.0")
        );
    }

    #[test]
    fn a_mongodb_project_connects_as_pendevo_admin_only_with_authentication() {
        let mut instance = mysql("mongodb-8.0", "8.0.38", 27018);
        instance.engine = Engine::Mongodb;
        instance.admin_password = Some(serde_json::from_str("\"00ff\"").unwrap());
        assert_eq!(Engine::Mongodb.default_user(), None);
        assert_eq!(instance.default_user(), None);
        assert_eq!(instance.default_password(), None);
        instance.config.auth = true;
        assert_eq!(instance.default_user(), Some("pendevo_admin"));
        assert!(instance.default_password().is_some());
    }

    #[test]
    fn an_old_instances_file_still_loads_and_mongodb_round_trips() {
        let old = r#"{"schema":1,"instances":[{"name":"redis-8","engine":"redis","version":"8.2.1","port":6380}]}"#;
        let file: InstancesFile = serde_json::from_str(old).unwrap();
        assert_eq!(file.instances[0].engine, Engine::Redis);
        let mongo = r#"{"name":"mongodb-8.0","engine":"mongodb","version":"8.0.38","port":27018}"#;
        let instance: Instance = serde_json::from_str(mongo).unwrap();
        assert_eq!(instance.engine, Engine::Mongodb);
        assert!(!instance.config.auth);
        let saved = serde_json::to_string(&instance).unwrap();
        assert!(saved.contains("\"engine\":\"mongodb\""), "{saved}");
    }

    #[test]
    fn engines_are_listed_in_the_order_of_the_design() {
        assert_eq!(
            Engine::ALL,
            [
                Engine::Mysql,
                Engine::Mariadb,
                Engine::Postgresql,
                Engine::Mongodb,
                Engine::Redis,
                Engine::Meilisearch
            ]
        );
    }

    /// A Meilisearch instance is named and kept by its release series like MongoDB, starts
    /// at the Meilisearch port, and gives projects its master key only while the key is on.
    #[test]
    fn a_meilisearch_instance_keeps_its_series_and_shares_its_key_only_when_on() {
        let mut instance = mysql("meilisearch-1.59", "1.59.0", 7701);
        instance.engine = Engine::Meilisearch;
        assert_eq!(
            suggest_name(Engine::Meilisearch, "1.59.0", &[]),
            "meilisearch-1.59"
        );
        assert_eq!(version_line(Engine::Meilisearch, "1.59.2"), "1.59");
        assert!(instance.can_switch_to("1.59.3").is_ok());
        let error = instance.can_switch_to("1.60.0").unwrap_err();
        assert!(error.contains("Meilisearch 1.59 data"), "{error}");
        assert_eq!(Engine::Meilisearch.component(), ComponentKind::Meilisearch);
        assert_eq!(Engine::Meilisearch.display_name(), "Meilisearch");
        assert!(!Engine::Meilisearch.is_sql());
        assert!(!Engine::Meilisearch.has_databases());
        assert!(!Engine::Meilisearch.is_mysql_family());
        assert_eq!(Engine::Meilisearch.default_user(), None);
        assert_eq!(
            new_instance_port(
                Engine::Meilisearch,
                &PortRanges::default(),
                &[Port(7701)],
                &|_| true
            )
            .unwrap(),
            Port(7702)
        );

        instance.config.master_key = false;
        instance.config.master_key_secret = Some(serde_json::from_str("\"00ff\"").unwrap());
        assert_eq!(instance.default_user(), None);
        assert_eq!(instance.default_password(), None, "the key is off");
        instance.config.master_key = true;
        assert!(instance.default_password().is_some());

        let saved =
            r#"{"name":"meilisearch-1.59","engine":"meilisearch","version":"1.59.0","port":7701}"#;
        let loaded: Instance = serde_json::from_str(saved).unwrap();
        assert_eq!(loaded.engine, Engine::Meilisearch);
        assert!(loaded.config.master_key, "the master key is on by default");
    }

    #[test]
    fn instance_ports_skip_reserved_ones() {
        let ranges = PortRanges::default();
        let port = new_instance_port(Engine::Mysql, &ranges, &[Port(3307)], &|_| true).unwrap();
        assert_eq!(port, Port(3308));
        assert_eq!(
            new_instance_port(Engine::Redis, &ranges, &[], &|_| true).unwrap(),
            Port(6380)
        );
        assert_eq!(
            new_instance_port(Engine::Postgresql, &ranges, &[], &|_| true).unwrap(),
            Port(5433)
        );
        assert_eq!(
            new_instance_port(Engine::Mongodb, &ranges, &[Port(27018)], &|_| true).unwrap(),
            Port(27019)
        );
    }

    #[test]
    fn instances_round_trip_and_block_removal() {
        let data = std::env::temp_dir().join(format!("pendevo-instances-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(load_instances(&data).unwrap().is_empty());
        let mut instance = mysql("mysql-8.4", "8.4.13", 3307);
        instance.users.push(DbUser {
            name: "shop".to_owned(),
            password: serde_json::from_str("\"00ff\"").unwrap(),
            access: Access::Databases(vec!["shop".to_owned()]),
        });
        let instances = vec![instance, mysql("mysql-8.0", "8.0.46", 3308)];
        save_instances(&data, &instances).unwrap();
        assert_eq!(load_instances(&data).unwrap(), instances);
        assert_eq!(
            instances_using(&instances, ComponentKind::Mysql, "8.0.46"),
            vec!["mysql-8.0"]
        );
        assert_eq!(
            instances[0].data_folder(&data),
            data.join("databases").join("mysql-8.4")
        );
        std::fs::remove_dir_all(&data).unwrap();
    }
}
