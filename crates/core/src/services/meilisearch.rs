//! Meilisearch: the generated `config.toml` of an instance (roadmap milestone 18).
//!
//! The server reads `<data>\etc\instances\<instance>\config.toml`. PenDevo writes the keys it
//! keeps for itself (the address, the data and dump folders, the environment), the fields of
//! dialog 2.8, then merges the instance's `meilisearch.override.toml` over the fields. The
//! master key never goes into a file: it reaches the server in `MEILI_MASTER_KEY` (see
//! `runtime::meilisearch`).

use std::path::PathBuf;

use crate::databases::instance::Instance;
use crate::paths::Paths;
use crate::services::{ConfigError, create_if_missing, slashed, write_file};

/// Name of the override file of a Meilisearch instance, next to its `config.toml`.
pub const MEILISEARCH_OVERRIDE_FILE: &str = "meilisearch.override.toml";

/// The keys PenDevo keeps for itself; the override file cannot set them. Only the first four
/// are written; the others keep Meilisearch's defaults: the master key comes from the
/// environment, a dump is imported only by Restore, a snapshot never, and the log stays
/// readable text on the console PenDevo writes to `meilisearch.log`.
pub const OWNED_KEYS: &[&str] = &[
    "db_path",
    "http_addr",
    "env",
    "dump_dir",
    "master_key",
    "config_file_path",
    "import_dump",
    "ignore_missing_dump",
    "ignore_dump_if_db_exists",
    "import_snapshot",
    "ignore_missing_snapshot",
    "ignore_snapshot_if_db_exists",
    "upgrade_db",
    "log_level",
    "experimental_logs_mode",
    "ssl_cert_path",
    "ssl_key_path",
    "ssl_auth_path",
    "ssl_ocsp_path",
    "ssl_require_auth",
    "ssl_resumption",
    "ssl_tickets",
];

/// Returns where an instance's `config.toml` is written:
/// `<data>\etc\instances\<instance>\config.toml`.
///
/// * `paths` - the app folders.
/// * `instance` - a Meilisearch instance.
pub fn meilisearch_config_path(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_etc(&instance.name).join("config.toml")
}

/// Returns the instance's override file:
/// `<data>\etc\instances\<instance>\meilisearch.override.toml`.
///
/// * `paths` - the app folders.
/// * `instance` - a Meilisearch instance.
pub fn meilisearch_override_path(paths: &Paths, instance: &Instance) -> PathBuf {
    paths
        .instance_etc(&instance.name)
        .join(MEILISEARCH_OVERRIDE_FILE)
}

/// Returns `<data>\logs\instances\<instance>\meilisearch.log`, where the server's console
/// output goes.
///
/// * `paths` - the app folders.
/// * `instance` - a Meilisearch instance.
pub fn meilisearch_log(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_logs(&instance.name).join("meilisearch.log")
}

/// Returns the folder Meilisearch writes its dumps to before PenDevo moves each one into the
/// instance's backup folder: `<data>\run\meilisearch-dumps\<instance>`.
///
/// * `paths` - the app folders.
/// * `instance` - a Meilisearch instance.
pub fn meilisearch_dump_dir(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.run().join("meilisearch-dumps").join(&instance.name)
}

/// Returns the text of a new override file: what it is for, the keys PenDevo keeps, and
/// commented examples.
///
/// * `instance` - a Meilisearch instance.
pub fn meilisearch_override_text(instance: &Instance) -> String {
    format!(
        "# Your own options for instance {name} (Meilisearch), in the TOML of config.toml.\n\
         # PenDevo merges this file into config.toml on every start of the instance, after the\n\
         # options set in Databases › Config, so a value here wins over those. PenDevo created\n\
         # this file once and never changes it. Restart the instance after an edit.\n\
         #\n\
         # PenDevo keeps these for itself; setting them here changes nothing:\n\
         #   db_path, http_addr, env, dump_dir, master_key (the Master key switch in Config),\n\
         #   config_file_path, import_dump and import_snapshot with their ignore_* options,\n\
         #   upgrade_db, log_level, experimental_logs_mode and the ssl_* options.\n\
         # An option Meilisearch does not know stops it from starting; the reason is in\n\
         # meilisearch.log of this instance.\n\
         \n\
         # Examples: remove the # at the start of a line to use it.\n\
         # http_payload_size_limit = \"200 MB\"\n\
         # experimental_search_queue_size = 2000\n\
         # no_analytics = false\n",
        name = instance.name,
    )
}

/// Reads the override file's text.
///
/// * `text` - the file's content; empty or only comments means no options.
///
/// Returns its keys, or a message naming the file when it is not valid TOML.
fn parse_override(text: &str) -> Result<toml::Table, ConfigError> {
    text.parse::<toml::Table>().map_err(|error| {
        ConfigError::InvalidOption(format!(
            "{MEILISEARCH_OVERRIDE_FILE} is not valid TOML: {}",
            error.to_string().trim_end()
        ))
    })
}

/// Generates `config.toml` for one instance.
///
/// * `paths` - the app folders.
/// * `instance` - a Meilisearch instance; its config gives the options.
/// * `override_text` - the content of its `meilisearch.override.toml`, empty when there is
///   none.
///
/// Returns the file content, or a message when a field or the override file is not valid.
pub fn meilisearch_config(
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

    let mut table = toml::Table::new();
    table.insert(
        "db_path".to_owned(),
        toml::Value::String(slashed(&instance.data_folder(paths.data()))),
    );
    table.insert(
        "http_addr".to_owned(),
        toml::Value::String(format!("127.0.0.1:{}", instance.port.0)),
    );
    // The development environment keeps the dashboard, also with the master key on (design
    // updates AO.5); the production one turns it off.
    table.insert(
        "env".to_owned(),
        toml::Value::String("development".to_owned()),
    );
    table.insert(
        "dump_dir".to_owned(),
        toml::Value::String(slashed(&meilisearch_dump_dir(paths, instance))),
    );
    table.insert("no_analytics".to_owned(), toml::Value::Boolean(true));
    if let Some(bytes) = options
        .max_indexing_memory_bytes()
        .map_err(ConfigError::InvalidOption)?
    {
        // Plain bytes, which every Meilisearch reads the same way.
        table.insert(
            "max_indexing_memory".to_owned(),
            toml::Value::String(bytes.to_string()),
        );
    }
    if let Some(threads) = options
        .max_indexing_threads_value()
        .map_err(ConfigError::InvalidOption)?
    {
        table.insert(
            "max_indexing_threads".to_owned(),
            toml::Value::Integer(i64::from(threads)),
        );
    }

    let mut skipped = Vec::new();
    for (key, value) in parse_override(override_text)? {
        if OWNED_KEYS.contains(&key.as_str()) {
            skipped.push(key);
            continue;
        }
        table.insert(key, value);
    }

    let body = toml::to_string(&table).map_err(|error| {
        ConfigError::InvalidOption(format!("Cannot write config.toml: {error}"))
    })?;
    let mut header = format!(
        "# Generated by PenDevo for instance {name} (Meilisearch {version}). Rewritten on every\n\
         # start; put your own options in {MEILISEARCH_OVERRIDE_FILE} next to this file. The master\n\
         # key is not kept here: it reaches Meilisearch in MEILI_MASTER_KEY.\n",
        name = instance.name,
    );
    if !skipped.is_empty() {
        header.push_str(&format!(
            "# Left out of {MEILISEARCH_OVERRIDE_FILE} because PenDevo keeps them: {}\n",
            skipped.join(", ")
        ));
    }
    Ok(format!("{header}{body}"))
}

/// Writes `config.toml`, creates the override file when it is missing, and creates the
/// instance's log and dump folders.
///
/// * `paths` - the app folders.
/// * `instance` - a Meilisearch instance.
///
/// Returns the path of `config.toml`.
pub fn write_meilisearch_config(
    paths: &Paths,
    instance: &Instance,
) -> Result<PathBuf, ConfigError> {
    let override_path = meilisearch_override_path(paths, instance);
    create_if_missing(&override_path, &meilisearch_override_text(instance))?;
    let override_text =
        std::fs::read_to_string(&override_path).map_err(|source| ConfigError::Write {
            path: override_path.clone(),
            source,
        })?;
    let text = meilisearch_config(paths, instance, &override_text)?;
    for folder in [
        paths.instance_logs(&instance.name),
        meilisearch_dump_dir(paths, instance),
    ] {
        std::fs::create_dir_all(&folder).map_err(|source| ConfigError::Write {
            path: folder.clone(),
            source,
        })?;
    }
    let path = meilisearch_config_path(paths, instance);
    write_file(&path, &text)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::databases::instance::{Engine, suggest_name};
    use crate::ports::Port;
    use crate::services::tests_support::fixture_paths;

    fn instance() -> Instance {
        Instance {
            pinned_build: None,
            name: suggest_name(Engine::Meilisearch, "1.59.0", &[]),
            engine: Engine::Meilisearch,
            version: "1.59.0".to_owned(),
            port: Port(7701),
            start_on_open: false,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        }
    }

    #[test]
    fn config_toml_with_the_defaults() {
        let paths = fixture_paths();
        let search = instance();
        let text =
            meilisearch_config(&paths, &search, &meilisearch_override_text(&search)).unwrap();
        insta::assert_snapshot!("meilisearch_config_toml", text);
        assert!(
            !text.contains("max_indexing"),
            "empty lets Meilisearch pick"
        );
        assert!(!text.contains("master_key"), "{text}");
    }

    #[test]
    fn the_fields_are_written_and_the_override_wins_over_them() {
        let paths = fixture_paths();
        let mut search = instance();
        search.config.max_indexing_memory = "2 GiB".to_owned();
        search.config.max_indexing_threads = "4".to_owned();
        search.config.master_key = true;
        let text = meilisearch_config(&paths, &search, "").unwrap();
        for line in [
            "max_indexing_memory = \"2147483648\"\n",
            "max_indexing_threads = 4\n",
            "http_addr = \"127.0.0.1:7701\"\n",
            "env = \"development\"\n",
            "no_analytics = true\n",
        ] {
            assert!(text.contains(line), "{line:?} in\n{text}");
        }
        assert!(
            !text.contains("master_key ="),
            "the key stays out of files:\n{text}"
        );
        let text = meilisearch_config(
            &paths,
            &search,
            "max_indexing_threads = 2\nhttp_payload_size_limit = \"200 MB\"\n",
        )
        .unwrap();
        assert!(text.contains("max_indexing_threads = 2\n"), "{text}");
        assert!(!text.contains("max_indexing_threads = 4"), "{text}");
        assert!(
            text.contains("http_payload_size_limit = \"200 MB\"\n"),
            "{text}"
        );
        assert!(!text.contains("Left out"), "{text}");
        search.config.max_indexing_threads = "lots".to_owned();
        let error = meilisearch_config(&paths, &search, "")
            .unwrap_err()
            .to_string();
        assert!(error.contains("max_indexing_threads"), "{error}");
    }

    #[test]
    fn the_override_cannot_change_the_kept_keys() {
        let paths = fixture_paths();
        let search = instance();
        let hostile = "http_addr = \"0.0.0.0:7700\"\nenv = \"production\"\n\
            db_path = \"C:/elsewhere\"\nmaster_key = \"0123456789abcdef\"\n\
            import_dump = \"C:/x.dump\"\nexperimental_search_queue_size = 2000\n";
        let text = meilisearch_config(&paths, &search, hostile).unwrap();
        insta::assert_snapshot!("meilisearch_config_override_tries_the_kept_keys", text);
        assert!(text.contains("http_addr = \"127.0.0.1:7701\""), "{text}");
        assert!(!text.contains("0.0.0.0"), "{text}");
        assert!(!text.contains("elsewhere"), "{text}");
        assert!(!text.contains("production"), "{text}");
        assert!(!text.contains("0123456789abcdef"), "{text}");
        assert!(!text.contains("x.dump"), "{text}");
        assert!(
            text.contains("experimental_search_queue_size = 2000"),
            "{text}"
        );
        assert!(
            text.contains(
                "# Left out of meilisearch.override.toml because PenDevo keeps them: http_addr, env, db_path, master_key, import_dump\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_broken_override_is_named() {
        let paths = fixture_paths();
        let search = instance();
        for bad in ["max_indexing_threads = ", "just text", "a = 1\na = 2\n"] {
            let error = meilisearch_config(&paths, &search, bad)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(MEILISEARCH_OVERRIDE_FILE),
                "{bad:?}: {error}"
            );
        }
        assert!(meilisearch_config(&paths, &search, "").is_ok());
        assert!(meilisearch_config(&paths, &search, "# nothing yet\n").is_ok());
    }

    #[test]
    fn the_override_file_is_created_once() {
        let root = std::env::temp_dir().join(format!(
            "pendevo-meilisearch-override-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let search = instance();
        let written = write_meilisearch_config(&paths, &search).unwrap();
        assert_eq!(written, meilisearch_config_path(&paths, &search));
        let path = meilisearch_override_path(&paths, &search);
        let first = std::fs::read_to_string(&path).unwrap();
        insta::assert_snapshot!("meilisearch_override_toml", first);
        assert!(paths.instance_logs(&search.name).is_dir());
        assert!(meilisearch_dump_dir(&paths, &search).is_dir());
        std::fs::write(&path, "experimental_search_queue_size = 42\n").unwrap();
        write_meilisearch_config(&paths, &search).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "experimental_search_queue_size = 42\n"
        );
        let config = std::fs::read_to_string(&written).unwrap();
        assert!(
            config.contains("experimental_search_queue_size = 42"),
            "{config}"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
