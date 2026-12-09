//! The config of one database instance (milestone 11): the few options set in the Instance
//! config dialog (screen 2.8), stored with the instance in `instances.json`. Everything else
//! goes in the instance's override file (`my.override.ini`, `redis.override.conf`,
//! `postgresql.override.conf`, `mongod.override.yaml` or `meilisearch.override.toml`).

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
/// The range of `log_min_duration_statement` in milliseconds; -1 turns it off.
pub const LOG_MIN_DURATION_RANGE: std::ops::RangeInclusive<i32> = -1..=i32::MAX;
/// The range of PostgreSQL's `shared_buffers`: 128 kB to 1 TB.
const MIN_SHARED_BUFFERS: u64 = 128 * 1024;
const MAX_SHARED_BUFFERS: u64 = 1024 * 1024 * 1024 * 1024;
/// The range of PostgreSQL's `work_mem`: 64 kB to 2 GB (the limit on Windows).
const MIN_WORK_MEM: u64 = 64 * 1024;
const MAX_WORK_MEM: u64 = 2_097_151 * 1024;
/// The range of MongoDB's `net.maxIncomingConnections` the dialog accepts.
pub const MAX_INCOMING_CONNECTIONS_RANGE: std::ops::RangeInclusive<u32> = 1..=1_000_000;
/// The range of MongoDB's `storage.wiredTiger.engineConfig.cacheSizeGB`: 0.25 to 10000 GB.
const MIN_CACHE_SIZE_GB: f64 = 0.25;
const MAX_CACHE_SIZE_GB: f64 = 10_000.0;
/// The smallest `max_indexing_memory` the dialog accepts: 1 MiB.
const MIN_INDEXING_MEMORY: u64 = 1024 * 1024;
/// The range of Meilisearch's `max_indexing_threads` the dialog accepts.
pub const MAX_INDEXING_THREADS_RANGE: std::ops::RangeInclusive<u32> = 1..=1024;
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

/// The options of one instance. MySQL and MariaDB use the first four, Redis the next four,
/// PostgreSQL the four after them, MongoDB the next four and Meilisearch the last four; a
/// field of another engine keeps its default. Every field has a default, so an
/// `instances.json` from before milestone 11 (or from before MongoDB or Meilisearch) still
/// loads.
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
    /// PostgreSQL sizes, typed like 128M or 128MB.
    pub shared_buffers: String,
    pub work_mem: String,
    /// PostgreSQL's `max_connections`; its default differs from MySQL's.
    pub pg_max_connections: u32,
    /// Statements slower than this many milliseconds are logged; -1 logs none.
    pub log_min_duration_statement: i32,
    /// MongoDB's authentication switch (`security.authorization`); off by default, so any
    /// program on this computer connects without a user.
    pub auth: bool,
    /// MongoDB's WiredTiger cache in GB, typed like 1 or 0.5; empty lets MongoDB pick (about
    /// half the RAM).
    pub cache_size_gb: String,
    /// MongoDB's `net.maxIncomingConnections`.
    pub max_incoming_connections: u32,
    /// MongoDB's `operationProfiling.slowOpThresholdMs`: operations slower than this many
    /// milliseconds are logged.
    pub slow_op_threshold_ms: u32,
    /// Meilisearch's master key switch; on by default (security review M4, design updates
    /// BG.1), so every request needs the key. The owner may turn it off in Config.
    pub master_key: bool,
    /// The one-time switch-on of the master key (design updates BG.2) has been done. An
    /// instance saved before it has no such field and reads `false`, so its key turns on at
    /// its next start; afterwards a key the owner turns off stays off. New instances start
    /// with `true`.
    #[serde(default)]
    pub master_key_update_done: bool,
    /// The Meilisearch master key, made the first time the switch is turned on and kept while
    /// it is off, so turning it on again brings the same key back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master_key_secret: Option<Secret>,
    /// Meilisearch's `max_indexing_memory`, typed like 2 GiB or 512 MiB; empty lets
    /// Meilisearch pick (about two thirds of the RAM).
    pub max_indexing_memory: String,
    /// Meilisearch's `max_indexing_threads`; empty lets Meilisearch pick (half the cores).
    pub max_indexing_threads: String,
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
            shared_buffers: "128MB".to_owned(),
            work_mem: "4MB".to_owned(),
            pg_max_connections: 100,
            log_min_duration_statement: -1,
            auth: false,
            cache_size_gb: "1".to_owned(),
            max_incoming_connections: 65536,
            slow_op_threshold_ms: 100,
            master_key: true,
            master_key_update_done: true,
            master_key_secret: None,
            max_indexing_memory: String::new(),
            max_indexing_threads: String::new(),
        }
    }
}

impl InstanceConfig {
    /// Turns the Meilisearch master key on once for an instance saved before the key was on
    /// by default (design updates BG.2). Later calls change nothing, so a key the owner turns
    /// off again stays off.
    ///
    /// Returns `true` when this call turned the key on; the caller shows the one-time notice.
    pub fn turn_master_key_on_once(&mut self) -> bool {
        if self.master_key_update_done {
            return false;
        }
        self.master_key_update_done = true;
        if self.master_key {
            return false;
        }
        self.master_key = true;
        true
    }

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
            Engine::Postgresql => {
                check_postgres_size(
                    "shared_buffers",
                    &self.shared_buffers,
                    MIN_SHARED_BUFFERS,
                    MAX_SHARED_BUFFERS,
                )?;
                check_postgres_size("work_mem", &self.work_mem, MIN_WORK_MEM, MAX_WORK_MEM)?;
                if !MAX_CONNECTIONS_RANGE.contains(&self.pg_max_connections) {
                    return Err(format!(
                        "max_connections must be between {} and {}.",
                        MAX_CONNECTIONS_RANGE.start(),
                        MAX_CONNECTIONS_RANGE.end()
                    ));
                }
                if !LOG_MIN_DURATION_RANGE.contains(&self.log_min_duration_statement) {
                    return Err(
                        "log_min_duration_statement must be -1 (off) or a number of milliseconds."
                            .to_owned(),
                    );
                }
                Ok(())
            }
            Engine::Mongodb => {
                self.cache_size_gb_value()?;
                if !MAX_INCOMING_CONNECTIONS_RANGE.contains(&self.max_incoming_connections) {
                    return Err(format!(
                        "maxIncomingConnections must be between {} and {}.",
                        MAX_INCOMING_CONNECTIONS_RANGE.start(),
                        MAX_INCOMING_CONNECTIONS_RANGE.end()
                    ));
                }
                if i32::try_from(self.slow_op_threshold_ms).is_err() {
                    return Err(format!(
                        "slowOpThresholdMs must be at most {} milliseconds.",
                        i32::MAX
                    ));
                }
                Ok(())
            }
            Engine::Meilisearch => {
                self.max_indexing_memory_bytes()?;
                self.max_indexing_threads_value()?;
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

    /// Reads MongoDB's `cacheSizeGB` field: a number such as 1 or 0.5, from 0.25 to 10000.
    ///
    /// Returns `None` when the field is empty (MongoDB picks the size), or a message for the
    /// user when it is not a valid size.
    pub fn cache_size_gb_value(&self) -> Result<Option<f64>, String> {
        let text = self.cache_size_gb.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let mut dots = 0;
        for character in text.chars() {
            if character == '.' {
                dots += 1;
            } else if !character.is_ascii_digit() {
                dots = 2;
                break;
            }
        }
        let parsed = if dots <= 1 && text != "." {
            text.parse::<f64>().ok()
        } else {
            None
        };
        let Some(value) = parsed else {
            return Err(format!(
                "cacheSizeGB = {text:?} is not a number of GB. Use a number such as 1 or 0.5, or leave it empty."
            ));
        };
        if !(MIN_CACHE_SIZE_GB..=MAX_CACHE_SIZE_GB).contains(&value) {
            return Err(format!(
                "cacheSizeGB must be between {MIN_CACHE_SIZE_GB} and {MAX_CACHE_SIZE_GB} GB."
            ));
        }
        Ok(Some(value))
    }

    /// Reads Meilisearch's `max_indexing_memory` field: a size such as 2 GiB, 512 MiB or
    /// 2000 MB (see [`parse_meilisearch_size`]).
    ///
    /// Returns the size in bytes, `None` when the field is empty (Meilisearch picks), or a
    /// message for the user when it is not a size.
    pub fn max_indexing_memory_bytes(&self) -> Result<Option<u64>, String> {
        let text = self.max_indexing_memory.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let Some(bytes) = parse_meilisearch_size(text) else {
            return Err(format!(
                "max_indexing_memory = {text:?} is not a size. Use a number with a unit, such as 2 GiB or 512 MiB, or leave it empty."
            ));
        };
        if bytes < MIN_INDEXING_MEMORY {
            return Err("max_indexing_memory must be at least 1 MiB.".to_owned());
        }
        Ok(Some(bytes))
    }

    /// Reads Meilisearch's `max_indexing_threads` field.
    ///
    /// Returns the number of threads, `None` when the field is empty (Meilisearch picks), or
    /// a message for the user when it is not a number in range.
    pub fn max_indexing_threads_value(&self) -> Result<Option<u32>, String> {
        let text = self.max_indexing_threads.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let parsed = if text.chars().all(|character| character.is_ascii_digit()) {
            text.parse::<u32>().ok()
        } else {
            None
        };
        match parsed {
            Some(threads) if MAX_INDEXING_THREADS_RANGE.contains(&threads) => Ok(Some(threads)),
            _ => Err(format!(
                "max_indexing_threads must be a number from {} to {}, or empty.",
                MAX_INDEXING_THREADS_RANGE.start(),
                MAX_INDEXING_THREADS_RANGE.end()
            )),
        }
    }

    /// Returns the Redis memory limit in bytes, 0 for no limit.
    pub fn maxmemory_bytes(&self) -> u64 {
        parse_size(&self.maxmemory).unwrap_or(0)
    }
}

/// Reads a Meilisearch size the way the `max_indexing_memory` field takes it: a number
/// (with a fraction if wanted), an optional space and a unit, in any case. KiB, MiB, GiB and
/// TiB count in 1024s, KB, MB, GB and TB in 1000s (as Meilisearch reads them); K, M, G and T
/// alone count in 1024s like PenDevo's other size fields; B or no unit is bytes.
///
/// * `text` - what the user typed.
///
/// Returns the size in bytes, or `None` when the text is not a size.
pub fn parse_meilisearch_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let number_end = text
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(number_end);
    if number.is_empty() || number.starts_with('.') || number.matches('.').count() > 1 {
        return None;
    }
    let value: f64 = number.parse().ok()?;
    let multiplier: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        "k" | "kib" => 1024.0,
        "m" | "mib" => 1024.0 * 1024.0,
        "g" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let bytes = (value * multiplier).round();
    // u64::MAX as f64 rounds up to 2^64, so the check is on that bound.
    if !bytes.is_finite() || bytes >= 18_446_744_073_709_551_616.0 {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is a whole number from 0 up to below 2^64"
    )]
    Some(bytes as u64)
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

/// Reads a PostgreSQL size the way the dialog takes it: a number with an optional unit
/// kB, MB, GB or TB, written in any case, with or without the B ("128M", "128MB",
/// "4096kb"). A number alone is kilobytes, which PostgreSQL itself would read as pages for
/// `shared_buffers`, so the dialog asks for a unit.
///
/// * `text` - what the user typed.
///
/// Returns the size in bytes, or `None` when the text is not a size with a unit.
pub fn parse_postgres_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let digits_end = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(digits_end);
    let value: u64 = number.parse().ok()?;
    let multiplier: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "k" | "kb" => 1024,
        "m" | "mb" => 1024 * 1024,
        "g" | "gb" => 1024 * 1024 * 1024,
        "t" | "tb" => 1024 * 1024 * 1024 * 1024,
        _ => return None,
    };
    value.checked_mul(multiplier)
}

/// Writes a size in bytes the way `postgresql.conf` takes it: 128MB, 1GB or 4096kB.
///
/// * `bytes` - the size, a whole number of kilobytes.
pub fn postgres_size_text(bytes: u64) -> String {
    const KILO: u64 = 1024;
    const MEGA: u64 = 1024 * 1024;
    const GIGA: u64 = 1024 * 1024 * 1024;
    const TERA: u64 = 1024 * 1024 * 1024 * 1024;
    if bytes >= TERA && bytes.is_multiple_of(TERA) {
        format!("{}TB", bytes / TERA)
    } else if bytes >= GIGA && bytes.is_multiple_of(GIGA) {
        format!("{}GB", bytes / GIGA)
    } else if bytes >= MEGA && bytes.is_multiple_of(MEGA) {
        format!("{}MB", bytes / MEGA)
    } else {
        format!("{}kB", bytes / KILO)
    }
}

/// Checks a PostgreSQL size field such as 128MB.
///
/// * `setting` - the option name, shown in the message.
/// * `value` - what the user typed.
/// * `min` - the smallest size in bytes.
/// * `max` - the largest size in bytes.
fn check_postgres_size(setting: &str, value: &str, min: u64, max: u64) -> Result<(), String> {
    let Some(bytes) = parse_postgres_size(value) else {
        return Err(format!(
            "{setting} = {value:?} is not a valid size. Use a number with kB, MB or GB, such as 128MB."
        ));
    };
    if bytes < min {
        return Err(format!(
            "{setting} must be at least {}.",
            postgres_size_text(min)
        ));
    }
    if bytes > max {
        return Err(format!(
            "{setting} must be at most {}.",
            postgres_size_text(max)
        ));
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
        if !instance.engine.is_mysql_family() {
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
            pinned_build: None,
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
        for engine in Engine::ALL {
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
    fn postgresql_fields_are_checked() {
        let mut config = InstanceConfig::default();
        assert!(config.validate(Engine::Postgresql).is_ok());
        config.shared_buffers = "256m".to_owned();
        config.work_mem = "16 MB".to_owned();
        assert!(config.validate(Engine::Postgresql).is_ok());
        config.shared_buffers = "256".to_owned();
        let error = config.validate(Engine::Postgresql).unwrap_err();
        assert!(error.contains("shared_buffers"), "{error}");
        config.shared_buffers = "64kB".to_owned();
        assert!(config.validate(Engine::Postgresql).is_err());
        config.shared_buffers = "128MB".to_owned();
        config.work_mem = "3GB".to_owned();
        let error = config.validate(Engine::Postgresql).unwrap_err();
        assert!(error.contains("work_mem must be at most"), "{error}");
        config.work_mem = "4MB".to_owned();
        config.log_min_duration_statement = -2;
        assert!(config.validate(Engine::Postgresql).is_err());
        config.log_min_duration_statement = 250;
        config.pg_max_connections = 0;
        assert!(config.validate(Engine::Postgresql).is_err());
    }

    #[test]
    fn mongodb_fields_are_checked() {
        let mut config = InstanceConfig::default();
        assert!(!config.auth, "authentication is off by default");
        assert_eq!(config.cache_size_gb_value(), Ok(Some(1.0)));
        assert!(config.validate(Engine::Mongodb).is_ok());
        for good in ["0.5", " 2 ", "0.25", "10000", ""] {
            config.cache_size_gb = good.to_owned();
            assert!(config.validate(Engine::Mongodb).is_ok(), "{good:?}");
        }
        config.cache_size_gb = String::new();
        assert_eq!(config.cache_size_gb_value(), Ok(None));
        for bad in [
            "0.1", "lots", "1e3", "1.2.3", ".", "-1", "inf", "20000", "1G",
        ] {
            config.cache_size_gb = bad.to_owned();
            let error = config.validate(Engine::Mongodb).unwrap_err();
            assert!(error.contains("cacheSizeGB"), "{bad:?}: {error}");
        }
        config.cache_size_gb = "1".to_owned();
        config.max_incoming_connections = 0;
        let error = config.validate(Engine::Mongodb).unwrap_err();
        assert!(error.contains("maxIncomingConnections"), "{error}");
        config.max_incoming_connections = 200;
        config.slow_op_threshold_ms = u32::MAX;
        let error = config.validate(Engine::Mongodb).unwrap_err();
        assert!(error.contains("slowOpThresholdMs"), "{error}");
        config.slow_op_threshold_ms = 0;
        assert!(config.validate(Engine::Mongodb).is_ok());
        let old = r#"{"name":"m","engine":"mongodb","version":"8.0.38","port":27018,
            "config":{"auth":true}}"#;
        let loaded: Instance = serde_json::from_str(old).unwrap();
        assert!(loaded.config.auth);
        assert_eq!(loaded.config.max_incoming_connections, 65536);
        assert_eq!(loaded.config.slow_op_threshold_ms, 100);
    }

    #[test]
    fn meilisearch_fields_are_checked() {
        let mut config = InstanceConfig::default();
        assert!(config.master_key, "the master key is on by default");
        assert!(
            config.master_key_update_done,
            "a new instance needs no one-time switch-on"
        );
        assert!(config.validate(Engine::Meilisearch).is_ok());
        assert_eq!(config.max_indexing_memory_bytes(), Ok(None));
        assert_eq!(config.max_indexing_threads_value(), Ok(None));
        config.max_indexing_memory = "2 GiB".to_owned();
        assert_eq!(config.max_indexing_memory_bytes(), Ok(Some(2 << 30)));
        config.max_indexing_threads = " 4 ".to_owned();
        assert_eq!(config.max_indexing_threads_value(), Ok(Some(4)));
        assert!(config.validate(Engine::Meilisearch).is_ok());
        for bad in ["lots", "2 GB of RAM", "1.2.3 GB", ".5G", "-1G", "512"] {
            config.max_indexing_memory = bad.to_owned();
            let error = config.validate(Engine::Meilisearch).unwrap_err();
            assert!(error.contains("max_indexing_memory"), "{bad:?}: {error}");
        }
        config.max_indexing_memory = String::new();
        for bad in ["0", "two", "1.5", "-2", "5000"] {
            config.max_indexing_threads = bad.to_owned();
            let error = config.validate(Engine::Meilisearch).unwrap_err();
            assert!(error.contains("max_indexing_threads"), "{bad:?}: {error}");
        }
        let old = r#"{"name":"s","engine":"meilisearch","version":"1.59.0","port":7701,
            "config":{"master_key":true}}"#;
        let loaded: Instance = serde_json::from_str(old).unwrap();
        assert!(loaded.config.master_key);
        assert!(loaded.config.master_key_secret.is_none());
        assert_eq!(loaded.config.max_indexing_threads, "");
    }

    #[test]
    fn a_key_saved_off_before_the_update_turns_on_once() {
        let old = r#"{"name":"s","engine":"meilisearch","version":"1.59.0","port":7701,
            "config":{"master_key":false}}"#;
        let mut loaded: Instance = serde_json::from_str(old).unwrap();
        assert!(!loaded.config.master_key_update_done, "not done yet");
        assert!(loaded.config.turn_master_key_on_once(), "turned on");
        assert!(loaded.config.master_key);
        assert!(loaded.config.master_key_update_done);

        // The flag is saved, so the owner's later choice of off is kept.
        let saved = serde_json::to_string(&loaded).unwrap();
        let mut again: Instance = serde_json::from_str(&saved).unwrap();
        assert!(again.config.master_key_update_done);
        again.config.master_key = false;
        assert!(!again.config.turn_master_key_on_once(), "only once");
        assert!(!again.config.master_key, "left off");

        // A key that was already on gets no notice.
        let on = r#"{"name":"s","engine":"meilisearch","version":"1.59.0","port":7701,
            "config":{"master_key":true}}"#;
        let mut loaded: Instance = serde_json::from_str(on).unwrap();
        assert!(!loaded.config.turn_master_key_on_once());
        assert!(loaded.config.master_key && loaded.config.master_key_update_done);

        // A new instance is already done: turning its key off keeps it off.
        let mut new = InstanceConfig {
            master_key: false,
            ..InstanceConfig::default()
        };
        assert!(!new.turn_master_key_on_once());
        assert!(!new.master_key);
    }

    #[test]
    fn meilisearch_sizes_read_both_kinds_of_unit() {
        assert_eq!(parse_meilisearch_size("512 MiB"), Some(512 * 1024 * 1024));
        assert_eq!(parse_meilisearch_size("512mib"), Some(512 * 1024 * 1024));
        assert_eq!(parse_meilisearch_size("2G"), Some(2 * 1024 * 1024 * 1024));
        assert_eq!(parse_meilisearch_size("2 GB"), Some(2_000_000_000));
        assert_eq!(parse_meilisearch_size("1.5 GiB"), Some(1536 * 1024 * 1024));
        assert_eq!(parse_meilisearch_size("1048576"), Some(1_048_576));
        assert_eq!(parse_meilisearch_size("100 B"), Some(100));
        assert_eq!(parse_meilisearch_size("GiB"), None);
        assert_eq!(parse_meilisearch_size("2 PiB"), None);
        assert_eq!(parse_meilisearch_size("99999999999 TiB"), None);
    }

    #[test]
    fn postgresql_sizes_are_written_with_their_unit() {
        assert_eq!(parse_postgres_size("128M"), Some(128 * 1024 * 1024));
        assert_eq!(parse_postgres_size("4096kb"), Some(4096 * 1024));
        assert_eq!(parse_postgres_size("1 GB"), Some(1024 * 1024 * 1024));
        assert_eq!(parse_postgres_size("12"), None);
        assert_eq!(parse_postgres_size("MB"), None);
        assert_eq!(postgres_size_text(128 * 1024 * 1024), "128MB");
        assert_eq!(postgres_size_text(2 * 1024 * 1024 * 1024), "2GB");
        assert_eq!(postgres_size_text(1536 * 1024), "1536kB");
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
