//! MongoDB: the generated `mongod.cfg` of an instance (roadmap milestone 17).
//!
//! The server reads `<data>\etc\instances\<instance>\mongod.cfg` (YAML). PenDevo writes the
//! fields of dialog 2.8, merges the instance's `mongod.override.yaml` over them, and then puts
//! back the keys it keeps for itself: the port, the listen address, the data folder, the log
//! and the authentication switch.

use std::borrow::Cow;
use std::path::PathBuf;

use saphyr::{LoadableYamlNode, Mapping, Scalar, Yaml, YamlEmitter};

use crate::databases::instance::Instance;
use crate::paths::Paths;
use crate::services::{ConfigError, create_if_missing, slashed, write_file};

/// Name of the override file of a MongoDB instance, next to its `mongod.cfg`.
pub const MONGODB_OVERRIDE_FILE: &str = "mongod.override.yaml";

/// The keys PenDevo keeps for itself, in dotted form; the override file cannot change them.
pub const OWNED_KEYS: &[&str] = &[
    "net.port",
    "net.bindIp",
    "net.bindIpAll",
    "storage.dbPath",
    "systemLog.destination",
    "systemLog.path",
    "security.authorization",
];

/// Returns where an instance's `mongod.cfg` is written:
/// `<data>\etc\instances\<instance>\mongod.cfg`.
///
/// * `paths` - the app folders.
/// * `instance` - a MongoDB instance.
pub fn mongod_cfg_path(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_etc(&instance.name).join("mongod.cfg")
}

/// Returns the instance's override file:
/// `<data>\etc\instances\<instance>\mongod.override.yaml`.
///
/// * `paths` - the app folders.
/// * `instance` - a MongoDB instance.
pub fn mongod_override_path(paths: &Paths, instance: &Instance) -> PathBuf {
    paths
        .instance_etc(&instance.name)
        .join(MONGODB_OVERRIDE_FILE)
}

/// Returns `<data>\logs\instances\<instance>\mongod.log`, where the server writes its log.
///
/// * `paths` - the app folders.
/// * `instance` - a MongoDB instance.
pub fn mongod_log(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_logs(&instance.name).join("mongod.log")
}

/// Returns the text of a new override file: what it is for, the keys PenDevo keeps, and
/// commented examples.
///
/// * `instance` - a MongoDB instance.
pub fn mongod_override_text(instance: &Instance) -> String {
    format!(
        "# Your own options for instance {name} (MongoDB), in the YAML of mongod.cfg.\n\
         # PenDevo merges this file into mongod.cfg on every start of the instance, after the\n\
         # options set in Databases › Config, so a value here wins over those. PenDevo created\n\
         # this file once and never changes it. Restart the instance after an edit.\n\
         #\n\
         # PenDevo keeps these for itself; setting them here changes nothing:\n\
         #   net.port, net.bindIp, net.bindIpAll, storage.dbPath, systemLog.destination,\n\
         #   systemLog.path, security.authorization (the Authentication switch in Config)\n\
         # An option the server does not know stops it from starting; the reason is in\n\
         # mongod.log of this instance.\n\
         \n\
         # Examples: remove the # at the start of the lines to use them.\n\
         # storage:\n\
         #   directoryPerDB: true\n\
         # setParameter:\n\
         #   transactionLifetimeLimitSeconds: 120\n\
         # operationProfiling:\n\
         #   mode: slowOp\n",
        name = instance.name,
    )
}

/// Returns a YAML string node.
fn text(value: &str) -> Yaml<'static> {
    Yaml::Value(Scalar::String(Cow::Owned(value.to_owned())))
}

/// Returns a YAML integer node.
fn number(value: impl Into<i64>) -> Yaml<'static> {
    Yaml::Value(Scalar::Integer(value.into()))
}

/// Sets a value at a dotted path such as `net.port`, adding the sections on the way; a
/// section that holds something else than a mapping is replaced.
///
/// * `root` - the top mapping.
/// * `dotted` - the path.
/// * `value` - the value.
fn set(root: &mut Mapping<'static>, dotted: &str, value: Yaml<'static>) {
    let parts: Vec<&str> = dotted.split('.').collect();
    set_parts(root, &parts, value);
}

/// Sets a key's value; a key that is there already keeps its place in the file.
///
/// * `mapping` - the mapping.
/// * `key` - the key.
/// * `value` - the value.
fn put(mapping: &mut Mapping<'static>, key: Yaml<'static>, value: Yaml<'static>) {
    match mapping.get_mut(&key) {
        Some(slot) => *slot = value,
        None => {
            mapping.insert(key, value);
        }
    }
}

/// Returns the mapping under `key`, adding an empty one at the end when the key is missing
/// and replacing a value that is not a mapping. A key that is there keeps its place.
///
/// * `mapping` - the parent mapping.
/// * `key` - the key.
///
/// Returns the mapping; it is always there, the `Option` only spares a panic.
fn section<'a>(
    mapping: &'a mut Mapping<'static>,
    key: Yaml<'static>,
) -> Option<&'a mut Mapping<'static>> {
    let is_mapping = matches!(mapping.get(&key), Some(Yaml::Mapping(_)));
    if !is_mapping {
        put(mapping, key.clone(), Yaml::Mapping(Mapping::new()));
    }
    match mapping.get_mut(&key) {
        Some(Yaml::Mapping(inner)) => Some(inner),
        _ => None,
    }
}

/// Sets a value at a path given as its parts.
///
/// * `mapping` - the mapping the path starts in.
/// * `parts` - the keys, outermost first.
/// * `value` - the value.
fn set_parts(mapping: &mut Mapping<'static>, parts: &[&str], value: Yaml<'static>) {
    match parts {
        [] => {}
        [last] => put(mapping, text(last), value),
        [first, rest @ ..] => {
            if let Some(entry) = section(mapping, text(first)) {
                set_parts(entry, rest, value);
            }
        }
    }
}

/// Returns a key as text when it is a plain scalar (YAML may read a key such as `8` as a
/// number); `None` for a key that is a collection.
fn key_text(key: &Yaml) -> Option<String> {
    match key {
        Yaml::Value(Scalar::String(value)) => Some(value.to_string()),
        Yaml::Value(Scalar::Integer(value)) => Some(value.to_string()),
        Yaml::Value(Scalar::Boolean(value)) => Some(value.to_string()),
        Yaml::Value(Scalar::FloatingPoint(value)) => Some(value.to_string()),
        _ => None,
    }
}

/// Turns dotted keys such as `net.port: 1` into nested mappings, the way `mongod` reads
/// them, so they cannot slip past the kept keys.
///
/// * `mapping` - a mapping read from the override file.
fn expand_dotted(mapping: Mapping<'static>) -> Mapping<'static> {
    let mut expanded = Mapping::new();
    for (key, value) in mapping {
        let value = match value {
            Yaml::Mapping(inner) => Yaml::Mapping(expand_dotted(inner)),
            other => other,
        };
        match key_text(&key) {
            Some(name) if name.contains('.') => {
                let mut nested = Mapping::new();
                set(&mut nested, &name, value);
                merge_all(&mut expanded, nested);
            }
            _ => put(&mut expanded, key, value),
        }
    }
    expanded
}

/// Merges `overrides` into `base` with no key kept back: mappings merge key by key, any
/// other value replaces the one in `base`.
///
/// * `base` - the mapping to change.
/// * `overrides` - the values that win.
fn merge_all(base: &mut Mapping<'static>, overrides: Mapping<'static>) {
    for (key, value) in overrides {
        match (base.get_mut(&key), value) {
            (Some(Yaml::Mapping(target)), Yaml::Mapping(inner)) => merge_all(target, inner),
            (_, value) => put(base, key, value),
        }
    }
}

/// Returns whether a dotted path is a kept key, or a section that holds one.
///
/// * `path` - a dotted path such as `net` or `net.port`.
fn touches_owned(path: &str) -> bool {
    OWNED_KEYS
        .iter()
        .any(|owned| *owned == path || owned.starts_with(&format!("{path}.")))
}

/// Merges `overrides` into `base`: mappings merge key by key, any other value replaces the
/// one in `base`. A kept key, or a value that would replace a whole section holding one, is
/// skipped and its path added to `skipped`.
///
/// * `base` - the mapping to change.
/// * `overrides` - the values that win.
/// * `prefix` - the dotted path of `base`, empty at the top.
/// * `skipped` - collects the paths that were left out.
fn merge(
    base: &mut Mapping<'static>,
    overrides: Mapping<'static>,
    prefix: &str,
    skipped: &mut Vec<String>,
) {
    for (key, value) in overrides {
        let path = match key_text(&key) {
            Some(name) if prefix.is_empty() => name,
            Some(name) => format!("{prefix}.{name}"),
            None => {
                put(base, key, value);
                continue;
            }
        };
        if OWNED_KEYS.contains(&path.as_str()) {
            skipped.push(path);
            continue;
        }
        match value {
            Yaml::Mapping(inner) => {
                if let Some(target) = section(base, key) {
                    merge(target, inner, &path, skipped);
                }
            }
            other => {
                if touches_owned(&path) {
                    skipped.push(path);
                } else {
                    put(base, key, other);
                }
            }
        }
    }
}

/// Reads the override file's text.
///
/// * `text` - the file's content; empty or only comments means no options.
///
/// Returns its top mapping, or a message naming the file when it is not a YAML mapping.
fn parse_override(text: &str) -> Result<Mapping<'static>, ConfigError> {
    let documents = Yaml::load_from_str(text).map_err(|error| {
        ConfigError::InvalidOption(format!(
            "{MONGODB_OVERRIDE_FILE} is not valid YAML: {error}"
        ))
    })?;
    let mut mapping = Mapping::new();
    for (index, document) in documents.into_iter().enumerate() {
        if index > 0 {
            return Err(ConfigError::InvalidOption(format!(
                "{MONGODB_OVERRIDE_FILE} holds more than one YAML document; keep one."
            )));
        }
        match document {
            Yaml::Mapping(found) => mapping = to_owned_mapping(found),
            Yaml::Value(Scalar::Null) => {}
            _ => {
                return Err(ConfigError::InvalidOption(format!(
                    "{MONGODB_OVERRIDE_FILE} must hold options such as \"net:\" with keys under them."
                )));
            }
        }
    }
    Ok(expand_dotted(mapping))
}

/// Copies a parsed mapping so it no longer borrows the file's text.
fn to_owned_mapping(mapping: Mapping<'_>) -> Mapping<'static> {
    let mut owned = Mapping::new();
    for (key, value) in mapping {
        owned.insert(to_owned_node(key), to_owned_node(value));
    }
    owned
}

/// Copies a parsed node so it no longer borrows the file's text.
fn to_owned_node(node: Yaml<'_>) -> Yaml<'static> {
    match node {
        Yaml::Value(scalar) => Yaml::Value(match scalar {
            Scalar::String(value) => Scalar::String(Cow::Owned(value.into_owned())),
            Scalar::Null => Scalar::Null,
            Scalar::Boolean(value) => Scalar::Boolean(value),
            Scalar::Integer(value) => Scalar::Integer(value),
            Scalar::FloatingPoint(value) => Scalar::FloatingPoint(value),
        }),
        Yaml::Sequence(items) => Yaml::Sequence(items.into_iter().map(to_owned_node).collect()),
        Yaml::Mapping(mapping) => Yaml::Mapping(to_owned_mapping(mapping)),
        Yaml::Tagged(tag, inner) => Yaml::Tagged(
            Cow::Owned(tag.into_owned()),
            Box::new(to_owned_node(*inner)),
        ),
        // The loader resolves every scalar, so a representation is written back as text.
        Yaml::Representation(value, _, _) => text(&value),
        Yaml::Alias(index) => Yaml::Alias(index),
        Yaml::BadValue => Yaml::BadValue,
    }
}

/// Generates `mongod.cfg` for one instance.
///
/// * `paths` - the app folders.
/// * `instance` - a MongoDB instance; its config gives the options.
/// * `override_text` - the content of its `mongod.override.yaml`, empty when there is none.
///
/// Returns the file content, or a message when a field or the override file is not valid.
pub fn mongod_cfg(
    paths: &Paths,
    instance: &Instance,
    override_text: &str,
) -> Result<String, ConfigError> {
    let options = &instance.config;
    options
        .validate(instance.engine)
        .map_err(ConfigError::InvalidOption)?;
    let version =
        crate::builds::version_of_pin(&paths.bin(), instance.engine.component(), &instance.version);

    // The kept keys come first, so the file reads in the order of the MongoDB manual; the
    // merge below never changes them.
    let mut root = Mapping::new();
    set(&mut root, "net.port", number(instance.port.0));
    set(&mut root, "net.bindIp", text("127.0.0.1"));
    set(
        &mut root,
        "net.maxIncomingConnections",
        number(options.max_incoming_connections),
    );
    set(
        &mut root,
        "storage.dbPath",
        text(&slashed(&instance.data_folder(paths.data()))),
    );
    if let Some(cache) = options
        .cache_size_gb_value()
        .map_err(ConfigError::InvalidOption)?
    {
        set(
            &mut root,
            "storage.wiredTiger.engineConfig.cacheSizeGB",
            Yaml::Value(Scalar::FloatingPoint(cache.into())),
        );
    }
    set(&mut root, "systemLog.destination", text("file"));
    set(
        &mut root,
        "systemLog.path",
        text(&slashed(&mongod_log(paths, instance))),
    );
    set(
        &mut root,
        "systemLog.logAppend",
        Yaml::Value(Scalar::Boolean(true)),
    );
    let authorization = if options.auth { "enabled" } else { "disabled" };
    set(&mut root, "security.authorization", text(authorization));
    set(
        &mut root,
        "operationProfiling.slowOpThresholdMs",
        number(options.slow_op_threshold_ms),
    );

    let mut skipped = Vec::new();
    merge(&mut root, parse_override(override_text)?, "", &mut skipped);

    let mut body = String::new();
    YamlEmitter::new(&mut body)
        .dump(&Yaml::Mapping(root))
        .map_err(|error| ConfigError::InvalidOption(format!("Cannot write mongod.cfg: {error}")))?;
    let body = body.strip_prefix("---\n").unwrap_or(&body);

    let mut header = format!(
        "# Generated by PenDevo for instance {name} (MongoDB {version}). Rewritten on every start;\n\
         # put your own options in {MONGODB_OVERRIDE_FILE} next to this file.\n",
        name = instance.name,
    );
    if !skipped.is_empty() {
        header.push_str(&format!(
            "# Left out of {MONGODB_OVERRIDE_FILE} because PenDevo keeps them: {}\n",
            skipped.join(", ")
        ));
    }
    Ok(format!("{header}{body}\n"))
}

/// Writes `mongod.cfg`, creates the override file when it is missing, and creates the
/// instance's log folder.
///
/// * `paths` - the app folders.
/// * `instance` - a MongoDB instance.
///
/// Returns the path of `mongod.cfg`.
pub fn write_mongod_cfg(paths: &Paths, instance: &Instance) -> Result<PathBuf, ConfigError> {
    let logs = paths.instance_logs(&instance.name);
    if let Err(source) = std::fs::create_dir_all(&logs) {
        return Err(ConfigError::Write { path: logs, source });
    }
    let override_path = mongod_override_path(paths, instance);
    create_if_missing(&override_path, &mongod_override_text(instance))?;
    let override_text = match std::fs::read_to_string(&override_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(ConfigError::InvalidOption(format!(
                "Cannot read {}: {error}",
                override_path.display()
            )));
        }
    };
    let text = mongod_cfg(paths, instance, &override_text)?;
    let path = mongod_cfg_path(paths, instance);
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
            name: suggest_name(Engine::Mongodb, version, &[]),
            engine: Engine::Mongodb,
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

    /// An override that sets options of its own and one of the dialog's.
    const OVERRIDE: &str = "# my options\n\
        storage:\n  directoryPerDB: true\n\
        net:\n  maxIncomingConnections: 500\n\
        setParameter:\n  transactionLifetimeLimitSeconds: 120\n";

    #[test]
    fn mongod_cfg_for_every_catalog_series() {
        let paths = fixture_paths();
        let catalog = Catalog::built_in().unwrap();
        let releases = catalog.releases(ComponentKind::Mongodb);
        assert!(!releases.is_empty());
        for (index, release) in releases.into_iter().enumerate() {
            let mongo = instance(&release.version, 27018 + u16::try_from(index).unwrap());
            let plain = mongod_cfg(&paths, &mongo, &mongod_override_text(&mongo)).unwrap();
            insta::assert_snapshot!(format!("mongod_cfg_{}", release.version), plain);
            let merged = mongod_cfg(&paths, &mongo, OVERRIDE).unwrap();
            insta::assert_snapshot!(
                format!("mongod_cfg_{}_with_override", release.version),
                merged
            );
        }
    }

    #[test]
    fn the_fields_are_written_and_the_override_wins_over_them() {
        let paths = fixture_paths();
        let mut mongo = instance("8.0.38", 27018);
        mongo.config.auth = true;
        mongo.config.cache_size_gb = "0.5".to_owned();
        mongo.config.max_incoming_connections = 2000;
        mongo.config.slow_op_threshold_ms = 250;
        let text = mongod_cfg(&paths, &mongo, "").unwrap();
        for line in [
            "      cacheSizeGB: 0.5\n",
            "  maxIncomingConnections: 2000\n",
            "  slowOpThresholdMs: 250\n",
            "  authorization: enabled\n",
            "  port: 27018\n",
            "  bindIp: 127.0.0.1\n",
        ] {
            assert!(text.contains(line), "{line:?} in\n{text}");
        }
        mongo.config.cache_size_gb = String::new();
        mongo.config.auth = false;
        let text = mongod_cfg(&paths, &mongo, OVERRIDE).unwrap();
        assert!(
            !text.contains("cacheSizeGB"),
            "empty lets MongoDB pick:\n{text}"
        );
        assert!(text.contains("  authorization: disabled\n"), "{text}");
        assert!(text.contains("  maxIncomingConnections: 500\n"), "{text}");
        assert!(text.contains("  directoryPerDB: true\n"), "{text}");
        assert!(!text.contains("Left out"), "{text}");
        mongo.config.cache_size_gb = "lots".to_owned();
        let error = mongod_cfg(&paths, &mongo, "").unwrap_err().to_string();
        assert!(error.contains("cacheSizeGB"), "{error}");
    }

    #[test]
    fn the_override_cannot_change_the_kept_keys() {
        let paths = fixture_paths();
        let mongo = instance("8.0.38", 27018);
        let hostile = "net:\n  port: 27017\n  bindIpAll: true\n  compression:\n    compressors: zstd\n\
            storage:\n  dbPath: C:/elsewhere\n\
            systemLog: off\n\
            security.authorization: enabled\n\
            security.javascriptEnabled: false\n";
        let text = mongod_cfg(&paths, &mongo, hostile).unwrap();
        insta::assert_snapshot!("mongod_cfg_override_tries_the_kept_keys", text);
        assert!(text.contains("  port: 27018\n"), "{text}");
        assert!(!text.contains("27017"), "{text}");
        assert!(!text.contains("elsewhere"), "{text}");
        assert!(!text.contains("  bindIpAll:"), "{text}");
        assert!(text.contains("authorization: disabled"), "{text}");
        assert!(text.contains("javascriptEnabled: false"), "{text}");
        assert!(text.contains("compressors: zstd"), "{text}");
        assert!(
            text.contains(
                "# Left out of mongod.override.yaml because PenDevo keeps them: net.port, net.bindIpAll, storage.dbPath, systemLog, security.authorization\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_broken_override_is_named() {
        let paths = fixture_paths();
        let mongo = instance("8.0.38", 27018);
        for bad in ["net: [1,\n", "just text", "a: 1\n---\nb: 2\n"] {
            let error = mongod_cfg(&paths, &mongo, bad).unwrap_err().to_string();
            assert!(error.contains(MONGODB_OVERRIDE_FILE), "{bad:?}: {error}");
        }
        assert!(mongod_cfg(&paths, &mongo, "").is_ok());
        assert!(mongod_cfg(&paths, &mongo, "# nothing yet\n").is_ok());
    }

    #[test]
    fn the_override_file_is_created_once() {
        let root =
            std::env::temp_dir().join(format!("pendevo-mongo-override-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let mongo = instance("8.0.38", 27018);
        let written = write_mongod_cfg(&paths, &mongo).unwrap();
        assert_eq!(written, mongod_cfg_path(&paths, &mongo));
        let path = mongod_override_path(&paths, &mongo);
        let first = std::fs::read_to_string(&path).unwrap();
        insta::assert_snapshot!("mongod_override_yaml", first);
        assert!(paths.instance_logs(&mongo.name).is_dir());
        std::fs::write(&path, "net:\n  maxIncomingConnections: 42\n").unwrap();
        write_mongod_cfg(&paths, &mongo).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "net:\n  maxIncomingConnections: 42\n"
        );
        let cfg = std::fs::read_to_string(&written).unwrap();
        assert!(cfg.contains("maxIncomingConnections: 42"), "{cfg}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
