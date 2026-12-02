//! The config of one database instance (milestone 11): the few options set in the Instance
//! config dialog (screen 2.8), stored with the instance in `instances.json`. Everything else
//! goes in the instance's override file (`my.override.ini` or `redis.override.conf`).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::databases::instance::{Engine, Instance};
use crate::databases::secret::Secret;
use crate::services::parse_size;
use crate::settings::{SETTINGS_FILE, SettingsError};

/// The smallest `innodb_buffer_pool_size` MySQL and MariaDB accept: 5 MB.
const MIN_BUFFER_POOL: u64 = 5 * 1024 * 1024;
/// The range of `max_allowed_packet`: 1 KB to 1 GB.
const MIN_PACKET: u64 = 1024;
const MAX_PACKET: u64 = 1024 * 1024 * 1024;
/// The range of `max_connections` the dialog accepts.
pub const MAX_CONNECTIONS_RANGE: std::ops::RangeInclusive<u32> = 1..=100_000;
/// The longest Redis password the dialog accepts.
const MAX_PASSWORD_LENGTH: usize = 128;

/// The eviction policies Redis knows, for the `maxmemory-policy` field.
pub const MAXMEMORY_POLICIES: &[&str] = &[
    "noeviction",
    "allkeys-lru",
    "allkeys-lfu",
    "allkeys-random",
    "volatile-lru",
    "volatile-lfu",
    "volatile-random",
    "volatile-ttl",
];

/// How a Redis instance keeps its data on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Persistence {
    /// Snapshots to `dump.rdb` now and then, and on a graceful stop.
    #[default]
    Rdb,
    /// Every write goes to the append-only file.
    Aof,
    /// Nothing is saved; the data is gone after a stop.
    Off,
}

impl Persistence {
    /// Returns the name shown in the dialog.
    pub fn label(self) -> &'static str {
        match self {
            Persistence::Rdb => "RDB snapshots",
            Persistence::Aof => "Append-only file (AOF)",
            Persistence::Off => "Off",
        }
    }
}

/// The options of one instance. MySQL and MariaDB use the first four, Redis the rest; a
/// field of the other engine keeps its default. Every field has a default, so an
/// `instances.json` from before milestone 11 still loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstanceConfig {
    pub innodb_buffer_pool_size: String,
    /// Empty keeps the server's own `sql_mode`.
    pub sql_mode: String,
    pub max_allowed_packet: String,
    pub max_connections: u32,
    /// Redis memory limit, as a size such as 256M; "0" means no limit.
    pub maxmemory: String,
    pub maxmemory_policy: String,
    pub persistence: Persistence,
    /// The Redis password (`requirepass`); `None` means no password.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<Secret>,
}

impl Default for InstanceConfig {
    fn default() -> InstanceConfig {
        InstanceConfig {
            innodb_buffer_pool_size: "128M".to_owned(),
            sql_mode: String::new(),
            max_allowed_packet: "64M".to_owned(),
            max_connections: 151,
            maxmemory: "0".to_owned(),
            maxmemory_policy: "noeviction".to_owned(),
            persistence: Persistence::Rdb,
            password: None,
        }
    }
}

impl InstanceConfig {
    /// Checks the fields an engine uses.
    ///
    /// * `engine` - the instance's engine.
    ///
    /// Returns a message for the user naming the first bad field.
    pub fn validate(&self, engine: Engine) -> Result<(), String> {
        match engine {
            Engine::Mysql | Engine::Mariadb => {
                check_size(
                    "innodb_buffer_pool_size",
                    &self.innodb_buffer_pool_size,
                    MIN_BUFFER_POOL,
                    u64::MAX,
                )?;
                check_size(
                    "max_allowed_packet",
                    &self.max_allowed_packet,
                    MIN_PACKET,
                    MAX_PACKET,
                )?;
                if !MAX_CONNECTIONS_RANGE.contains(&self.max_connections) {
                    return Err(format!(
                        "max_connections must be between {} and {}.",
                        MAX_CONNECTIONS_RANGE.start(),
                        MAX_CONNECTIONS_RANGE.end()
                    ));
                }
                Ok(())
            }
            Engine::Redis => {
                check_size("maxmemory", &self.maxmemory, 0, u64::MAX)?;
                if !MAXMEMORY_POLICIES.contains(&self.maxmemory_policy.as_str()) {
                    return Err(format!(
                        "maxmemory-policy {:?} is not a Redis policy. Use one of: {}.",
                        self.maxmemory_policy,
                        MAXMEMORY_POLICIES.join(", ")
                    ));
                }
                Ok(())
            }
        }
    }

    /// Returns the Redis memory limit in bytes, 0 for no limit.
    pub fn maxmemory_bytes(&self) -> u64 {
        parse_size(&self.maxmemory).unwrap_or(0)
    }
}

/// Checks a size field such as 128M.
///
/// * `setting` - the option name, shown in the message.
/// * `value` - what the user typed.
/// * `min` - the smallest size in bytes.
/// * `max` - the largest size in bytes.
fn check_size(setting: &str, value: &str, min: u64, max: u64) -> Result<(), String> {
    let Some(bytes) = parse_size(value) else {
        return Err(format!(
            "{setting} = {value:?} is not a valid size. Use a number with K, M or G, such as 128M."
        ));
    };
    if bytes < min {
        return Err(format!("{setting} must be at least {}.", size_text(min)));
    }
    if bytes > max {
        return Err(format!("{setting} must be at most {}.", size_text(max)));
    }
    Ok(())
}

/// Writes a size in bytes the way the fields take it: 5M, 1G, or plain bytes.
///
/// * `bytes` - the size.
fn size_text(bytes: u64) -> String {
    const GIGA: u64 = 1024 * 1024 * 1024;
    const MEGA: u64 = 1024 * 1024;
    if bytes >= GIGA && bytes.is_multiple_of(GIGA) {
        format!("{}G", bytes / GIGA)
    } else if bytes >= MEGA && bytes.is_multiple_of(MEGA) {
        format!("{}M", bytes / MEGA)
    } else if bytes >= 1024 && bytes.is_multiple_of(1024) {
        format!("{}K", bytes / 1024)
    } else {
        bytes.to_string()
    }
}

/// Checks a Redis password typed in the dialog. Empty means no password.
///
/// * `password` - the plain password.
///
/// Returns a message for the user when it cannot be used.
pub fn validate_redis_password(password: &str) -> Result<(), String> {
    if password
        .chars()
        .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err("The password cannot contain spaces or line breaks.".to_owned());
    }
    if password.chars().count() > MAX_PASSWORD_LENGTH {
        return Err(format!(
            "The password can have at most {MAX_PASSWORD_LENGTH} characters."
        ));
    }
    Ok(())
}

/// The database options that Settings › Database instances held before milestone 11.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LegacyDatabaseOptions {
    pub innodb_buffer_pool_size: Option<String>,
    pub sql_mode: Option<String>,
}

/// Reads the old `databases` block of `settings.json`, if the file still has one.
///
/// * `data_dir` - `<data>`.
///
/// Returns `None` when the file or the block is missing.
pub fn read_legacy_options(
    data_dir: &Path,
) -> Result<Option<LegacyDatabaseOptions>, SettingsError> {
    let path = data_dir.join(SETTINGS_FILE);
    let Some(value) = crate::settings::read_json::<serde_json::Value>(&path)? else {
        return Ok(None);
    };
    let Some(block) = value.get("databases") else {
        return Ok(None);
    };
    let text_of = |key: &str| -> Option<String> {
        block
            .get(key)
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    };
    Ok(Some(LegacyDatabaseOptions {
        innodb_buffer_pool_size: text_of("innodb_buffer_pool_size"),
        sql_mode: text_of("sql_mode"),
    }))
}

/// Copies the old Settings values into every MySQL and MariaDB instance, when they differ
/// from the defaults. A value that is not valid is skipped.
///
/// * `instances` - every instance.
/// * `legacy` - the old values.
///
/// Returns whether an instance changed.
pub fn apply_legacy_options(instances: &mut [Instance], legacy: &LegacyDatabaseOptions) -> bool {
    let defaults = InstanceConfig::default();
    let mut pool = None;
    if let Some(value) = &legacy.innodb_buffer_pool_size {
        let value = value.trim();
        let valid = check_size("innodb_buffer_pool_size", value, MIN_BUFFER_POOL, u64::MAX).is_ok();
        if valid && value != defaults.innodb_buffer_pool_size {
            pool = Some(value.to_owned());
        }
    }
    let mut mode = None;
    if let Some(value) = &legacy.sql_mode {
        let value = value.trim();
        if !value.is_empty() && !value.eq_ignore_ascii_case("default") {
            mode = Some(value.to_owned());
        }
    }
    let mut changed = false;
    for instance in instances.iter_mut() {
        if !instance.engine.is_sql() {
            continue;
        }
        if let Some(value) = &pool
            && instance.config.innodb_buffer_pool_size != *value
        {
            instance.config.innodb_buffer_pool_size = value.clone();
            changed = true;
        }
        if let Some(value) = &mode
            && instance.config.sql_mode != *value
        {
            instance.config.sql_mode = value.clone();
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::Port;

    fn instance(name: &str, engine: Engine) -> Instance {
        Instance {
            name: name.to_owned(),
            engine,
            version: "8.4.13".to_owned(),
            port: Port(3307),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: InstanceConfig::default(),
        }
    }

    #[test]
    fn an_old_instance_loads_with_the_defaults() {
        let text = r#"{"name":"mysql-8.4","engine":"mysql","version":"8.4.13","port":3307}"#;
        let loaded: Instance = serde_json::from_str(text).unwrap();
        assert_eq!(loaded.config, InstanceConfig::default());
        let partial = r#"{"name":"r","engine":"redis","version":"8.2.1","port":6380,
            "config":{"maxmemory":"256M","persistence":"aof"}}"#;
        let loaded: Instance = serde_json::from_str(partial).unwrap();
        assert_eq!(loaded.config.maxmemory, "256M");
        assert_eq!(loaded.config.persistence, Persistence::Aof);
        assert_eq!(loaded.config.maxmemory_policy, "noeviction");
        let saved = serde_json::to_string(&loaded).unwrap();
        assert!(!saved.contains("password"), "{saved}");
    }

    #[test]
    fn the_defaults_are_valid_for_every_engine() {
        let config = InstanceConfig::default();
        for engine in [Engine::Mysql, Engine::Mariadb, Engine::Redis] {
            assert!(config.validate(engine).is_ok(), "{engine:?}");
        }
        assert_eq!(config.maxmemory_bytes(), 0);
    }

    #[test]
    fn bad_fields_are_named() {
        let mut config = InstanceConfig {
            innodb_buffer_pool_size: "lots".to_owned(),
            ..InstanceConfig::default()
        };
        let error = config.validate(Engine::Mysql).unwrap_err();
        assert!(error.contains("innodb_buffer_pool_size"), "{error}");
        assert!(
            config.validate(Engine::Redis).is_ok(),
            "Redis ignores SQL fields"
        );

        config.innodb_buffer_pool_size = "1M".to_owned();
        assert!(
            config
                .validate(Engine::Mysql)
                .unwrap_err()
                .contains("at least")
        );
        config.innodb_buffer_pool_size = "1G".to_owned();
        config.max_allowed_packet = "2G".to_owned();
        assert!(
            config
                .validate(Engine::Mariadb)
                .unwrap_err()
                .contains("at most")
        );
        config.max_allowed_packet = "16M".to_owned();
        config.max_connections = 0;
        assert!(
            config
                .validate(Engine::Mysql)
                .unwrap_err()
                .contains("max_connections")
        );
        config.max_connections = 500;
        assert!(config.validate(Engine::Mysql).is_ok());

        config.maxmemory = "256M".to_owned();
        config.maxmemory_policy = "allkeys-lru".to_owned();
        assert!(config.validate(Engine::Redis).is_ok());
        assert_eq!(config.maxmemory_bytes(), 256 * 1024 * 1024);
        config.maxmemory_policy = "lru".to_owned();
        assert!(
            config
                .validate(Engine::Redis)
                .unwrap_err()
                .contains("maxmemory-policy")
        );
        config.maxmemory_policy = "noeviction".to_owned();
        config.maxmemory = "-1".to_owned();
        assert!(
            config
                .validate(Engine::Redis)
                .unwrap_err()
                .contains("maxmemory")
        );
    }

    #[test]
    fn redis_passwords_have_no_spaces_or_line_breaks() {
        assert!(validate_redis_password("").is_ok());
        assert!(validate_redis_password("s3cr\"et!#").is_ok());
        assert!(validate_redis_password("two words").is_err());
        assert!(validate_redis_password("line\nbreak").is_err());
        assert!(validate_redis_password(&"a".repeat(129)).is_err());
    }

    #[test]
    fn old_settings_values_move_into_sql_instances() {
        let mut instances = vec![
            instance("mysql-8.4", Engine::Mysql),
            instance("mariadb-11.4", Engine::Mariadb),
            instance("redis-8", Engine::Redis),
        ];
        let unchanged = LegacyDatabaseOptions {
            innodb_buffer_pool_size: Some("128M".to_owned()),
            sql_mode: Some("default".to_owned()),
        };
        assert!(!apply_legacy_options(&mut instances, &unchanged));

        let legacy = LegacyDatabaseOptions {
            innodb_buffer_pool_size: Some("512M".to_owned()),
            sql_mode: Some("NO_ENGINE_SUBSTITUTION".to_owned()),
        };
        assert!(apply_legacy_options(&mut instances, &legacy));
        for sql in &instances[..2] {
            assert_eq!(sql.config.innodb_buffer_pool_size, "512M");
            assert_eq!(sql.config.sql_mode, "NO_ENGINE_SUBSTITUTION");
        }
        assert_eq!(instances[2].config, InstanceConfig::default());
        assert!(
            !apply_legacy_options(&mut instances, &legacy),
            "already moved"
        );

        let broken = LegacyDatabaseOptions {
            innodb_buffer_pool_size: Some("lots".to_owned()),
            sql_mode: None,
        };
        let mut fresh = vec![instance("mysql-8.4", Engine::Mysql)];
        assert!(!apply_legacy_options(&mut fresh, &broken));
    }

    #[test]
    fn the_old_block_is_read_from_settings_json() {
        let data = std::env::temp_dir().join(format!("pendevo-legacy-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(read_legacy_options(&data).unwrap(), None);
        std::fs::write(data.join(SETTINGS_FILE), r#"{"ports":{}}"#).unwrap();
        assert_eq!(read_legacy_options(&data).unwrap(), None);
        std::fs::write(
            data.join(SETTINGS_FILE),
            r#"{"databases":{"innodb_buffer_pool_size":"256M","sql_mode":"","start_on_open":true}}"#,
        )
        .unwrap();
        assert_eq!(
            read_legacy_options(&data).unwrap(),
            Some(LegacyDatabaseOptions {
                innodb_buffer_pool_size: Some("256M".to_owned()),
                sql_mode: Some(String::new()),
            })
        );
        std::fs::remove_dir_all(&data).unwrap();
    }
}
