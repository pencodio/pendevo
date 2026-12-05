//! What a repo asks for, read from its own files (roadmap 22.9), for `pendevo create` in an
//! existing folder: the PHP version and extensions from `composer.json`, `.php-version` and
//! `composer.lock`; the Node.js version from `.nvmrc`, `.node-version` and
//! `package.json`; the package manager; Apache when `.htaccess` has rewrite rules; and the
//! databases and services the repo uses, with the versions of the `docker-compose.yml`
//! images. Every finding says where it came from.
//!
//! Redis and Mailpit count only when the repo really uses them (owner, 2026-12-05): Laravel's
//! own `.env.example` has `REDIS_HOST` and `MAIL_HOST` whether or not the app uses them.
//! Redis is needed when the cache, session, queue or broadcast driver is `redis`,
//! `composer.json` requires `predis/predis`, or `docker-compose.yml` runs a Redis image.
//! Mail goes to Mailpit only when `MAIL_MAILER` (or `MAIL_DRIVER`) is `smtp`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::databases::instance::Engine;
use crate::templates::detect::PackageManager;
use crate::templates::versions::{Dialect, VersionRange};

/// A version range read from a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRule {
    pub range: VersionRange,
    /// The range as written: `^8.2`, `lts/iron`.
    pub text: String,
    /// Where it was found: `composer.json require`.
    pub source: String,
}

impl VersionRule {
    /// Returns the rule as plans show it: `composer.json require ^8.2`.
    pub fn describe(&self) -> String {
        format!("{} {}", self.source, self.text)
    }
}

/// A service a repo needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceKind {
    /// A database instance: MySQL, MariaDB, PostgreSQL, MongoDB, Redis or Meilisearch.
    Instance(Engine),
    /// PenDevo's shared Mailpit.
    Mailpit,
}

/// One service the repo uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceNeed {
    pub kind: ServiceKind,
    /// Where it was found: `.env.example DB_CONNECTION=mysql`.
    pub source: String,
    /// The version line a `docker-compose.yml` image names ("8.0"), if any.
    pub version: Option<String>,
    /// Where the version was found: `docker-compose.yml image mysql:8.0`.
    pub version_source: Option<String>,
}

/// Everything read from a repo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoNeeds {
    /// The PHP ranges, most binding first: `config.platform.php`, `.php-version`,
    /// `require.php`, `composer.lock`.
    pub php: Vec<VersionRule>,
    /// The PHP extensions `composer.json` requires (`ext-redis` → `redis`), with where
    /// each came from.
    pub extensions: Vec<(String, String)>,
    /// The Node.js ranges: `.nvmrc`, `.node-version`, `volta.node`, `engines.node`.
    pub node: Vec<VersionRule>,
    /// The Bun range of `packageManager: bun@1.2.3`.
    pub bun: Vec<VersionRule>,
    /// The package manager and where it was found.
    pub package_manager: Option<(PackageManager, String)>,
    /// Where Apache rewrite rules were found (`public/.htaccess`).
    pub apache: Option<String>,
    pub services: Vec<ServiceNeed>,
    /// The database name of `DB_DATABASE`, and where it was found.
    pub database: Option<(String, String)>,
    /// The `DB_CONNECTION` value as written (`mysql`, `pgsql`).
    pub db_connection: Option<String>,
    /// Needs PenDevo does not provide, each with where it was found:
    /// "Elasticsearch (docker-compose.yml image elasticsearch:8.11.0)".
    pub not_provided: Vec<String>,
    /// Things to tell the user, such as SQLite needing no instance.
    pub notes: Vec<String>,
    /// Warnings about files that could not be read.
    pub warnings: Vec<String>,
}

/// The `docker-compose` files read for image versions, in the order Docker Compose prefers.
const COMPOSE_FILES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

/// The Node.js LTS code names `.nvmrc` may give (`lts/iron`), with their major version.
const LTS_NAMES: [(&str, u64); 11] = [
    ("argon", 4),
    ("boron", 6),
    ("carbon", 8),
    ("dubnium", 10),
    ("erbium", 12),
    ("fermium", 14),
    ("gallium", 16),
    ("hydrogen", 18),
    ("iron", 20),
    ("jod", 22),
    ("krypton", 24),
];

/// Images of services PenDevo does not provide, by the last part of the image name.
const UNSUPPORTED_IMAGES: [(&str, &str); 17] = [
    ("elasticsearch", "Elasticsearch"),
    ("opensearch", "OpenSearch"),
    ("rabbitmq", "RabbitMQ"),
    ("memcached", "Memcached"),
    ("minio", "MinIO"),
    ("kafka", "Kafka"),
    ("cp-kafka", "Kafka"),
    ("typesense", "Typesense"),
    ("soketi", "Soketi"),
    ("selenium", "Selenium"),
    ("standalone-chrome", "Selenium"),
    ("clickhouse-server", "ClickHouse"),
    ("keycloak", "Keycloak"),
    ("localstack", "LocalStack"),
    ("neo4j", "Neo4j"),
    ("cassandra", "Cassandra"),
    ("valkey", "Valkey"),
];

/// `.env.example` keys that name a service PenDevo does not provide.
const UNSUPPORTED_KEYS: [(&str, &str); 5] = [
    ("ELASTICSEARCH_HOST", "Elasticsearch"),
    ("ELASTICSEARCH_HOSTS", "Elasticsearch"),
    ("RABBITMQ_HOST", "RabbitMQ"),
    ("TYPESENSE_HOST", "Typesense"),
    ("MEMCACHED_PERSISTENT_ID", "Memcached"),
];

/// Reads what a repo asks for.
///
/// * `folder` - the project folder.
///
/// Returns everything found; a file that is missing adds nothing, one that cannot be read
/// adds a warning.
pub fn read_repo(folder: &Path) -> RepoNeeds {
    let mut needs = RepoNeeds::default();
    let composer = read_composer(folder, &mut needs);
    read_node(folder, &mut needs);
    needs.apache = rewrite_rules(folder);
    let images = compose_images(folder);
    read_services(folder, &images, composer.as_ref(), &mut needs);
    for image in &images {
        let unsupported = unsupported_image(&image.name)
            .or_else(|| is_sql_server(&image.path).then_some("SQL Server"));
        if let Some(name) = unsupported {
            add_not_provided(
                &mut needs,
                name,
                &format!("{} image {}", image.file, image.text),
            );
        }
    }
    needs
}

/// Adds a need PenDevo does not provide, once per service.
///
/// * `needs` - what was read so far.
/// * `name` - the service: "Elasticsearch".
/// * `source` - where it was found.
fn add_not_provided(needs: &mut RepoNeeds, name: &str, source: &str) {
    let start = format!("{name} (");
    if needs
        .not_provided
        .iter()
        .any(|known| known.starts_with(&start))
    {
        return;
    }
    needs.not_provided.push(format!("{name} ({source})"));
}

/// Reads a JSON file of the folder.
///
/// * `folder` - the folder.
/// * `name` - the file name.
/// * `needs` - gets a warning when the file is there but is not JSON.
fn read_json(folder: &Path, name: &str, needs: &mut RepoNeeds) -> Option<Value> {
    let text = std::fs::read_to_string(folder.join(name)).ok()?;
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            needs.warnings.push(format!(
                "{name} is not valid JSON ({error}), so it was not read."
            ));
            None
        }
    }
}

/// Returns the first line of a small text file that is not empty or a comment.
///
/// * `path` - the file.
fn first_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
}

/// Adds a range when it can be read, or a warning when it cannot.
///
/// * `rules` - where it goes.
/// * `warnings` - where a warning goes.
/// * `range` - the range read, or why not.
/// * `text` - the range as written.
/// * `source` - where it was found.
fn push_rule(
    rules: &mut Vec<VersionRule>,
    warnings: &mut Vec<String>,
    range: Result<VersionRange, String>,
    text: &str,
    source: &str,
) {
    match range {
        Ok(range) => rules.push(VersionRule {
            range,
            text: text.to_owned(),
            source: source.to_owned(),
        }),
        Err(error) => warnings.push(format!("{source}: {error} It was left out.")),
    }
}

/// Reads the PHP ranges and extensions of `composer.json`, `.php-version` and
/// `composer.lock`.
///
/// * `folder` - the project folder.
/// * `needs` - what was read so far.
///
/// Returns `composer.json`, when it is there and is JSON, for the services it names.
fn read_composer(folder: &Path, needs: &mut RepoNeeds) -> Option<Value> {
    let composer = read_json(folder, "composer.json", needs);
    let mut rules = Vec::new();
    let mut warnings = Vec::new();
    if let Some(platform) = composer
        .as_ref()
        .and_then(|composer| composer.pointer("/config/platform/php"))
        .and_then(Value::as_str)
    {
        // The platform version is the PHP the dependencies were picked for: its line fits.
        let line: String = platform.split('.').take(2).collect::<Vec<_>>().join(".");
        push_rule(
            &mut rules,
            &mut warnings,
            VersionRange::line(&line),
            platform,
            "composer.json config.platform.php",
        );
    }
    if let Some(version) = first_line(&folder.join(".php-version")) {
        push_rule(
            &mut rules,
            &mut warnings,
            VersionRange::line(&version),
            &version,
            ".php-version",
        );
    }
    if let Some(require) = composer
        .as_ref()
        .and_then(|composer| composer.get("require"))
        .and_then(Value::as_object)
    {
        if let Some(php) = require.get("php").and_then(Value::as_str) {
            push_rule(
                &mut rules,
                &mut warnings,
                VersionRange::parse(php, Dialect::Composer),
                php,
                "composer.json require",
            );
        }
        for name in require.keys() {
            if let Some(extension) = name.strip_prefix("ext-") {
                let extension = extension.to_lowercase().replace('-', "_");
                let extension = match extension.as_str() {
                    "zend_opcache" => "opcache".to_owned(),
                    _ => extension,
                };
                needs
                    .extensions
                    .push((extension, format!("composer.json require {name}")));
            }
        }
    }
    let lock = read_json(folder, "composer.lock", needs);
    if let Some(php) = lock
        .as_ref()
        .and_then(|lock| lock.pointer("/platform/php"))
        .and_then(Value::as_str)
    {
        push_rule(
            &mut rules,
            &mut warnings,
            VersionRange::parse(php, Dialect::Composer),
            php,
            "composer.lock platform",
        );
    }
    needs.php = rules;
    needs.warnings.extend(warnings);
    composer
}

/// Reads a Node.js version as `.nvmrc` writes it: "20", "v20.11.0", "lts/*", "lts/iron",
/// "node".
///
/// * `text` - the version.
fn nvm_range(text: &str) -> Result<VersionRange, String> {
    let lower = text.trim().to_lowercase();
    if lower == "lts/*" || lower == "lts" {
        return Ok(VersionRange::lts());
    }
    if let Some(name) = lower.strip_prefix("lts/") {
        return match LTS_NAMES.iter().find(|(known, _)| *known == name) {
            Some((_, major)) => VersionRange::line(&major.to_string()),
            None => Err(format!(
                "\"{text}\" is not a Node.js LTS name PenDevo knows."
            )),
        };
    }
    if matches!(lower.as_str(), "node" | "stable" | "latest" | "current") {
        return Ok(VersionRange::any());
    }
    VersionRange::parse(&lower, Dialect::Npm)
}

/// Reads the Node.js and Bun ranges and the package manager of `.nvmrc`, `.node-version`
/// and `package.json`.
///
/// * `folder` - the project folder.
/// * `needs` - what was read so far.
fn read_node(folder: &Path, needs: &mut RepoNeeds) {
    let mut rules = Vec::new();
    let mut warnings = Vec::new();
    for name in [".nvmrc", ".node-version"] {
        if let Some(version) = first_line(&folder.join(name)) {
            push_rule(
                &mut rules,
                &mut warnings,
                nvm_range(&version),
                &version,
                name,
            );
        }
    }
    let package = read_json(folder, "package.json", needs);
    if let Some(node) = package
        .as_ref()
        .and_then(|package| package.pointer("/volta/node"))
        .and_then(Value::as_str)
    {
        push_rule(
            &mut rules,
            &mut warnings,
            VersionRange::parse(node, Dialect::Npm),
            node,
            "package.json volta.node",
        );
    }
    if let Some(node) = package
        .as_ref()
        .and_then(|package| package.pointer("/engines/node"))
        .and_then(Value::as_str)
    {
        push_rule(
            &mut rules,
            &mut warnings,
            VersionRange::parse(node, Dialect::Npm),
            node,
            "package.json engines.node",
        );
    }
    needs.node = rules;
    if let Some(field) = package
        .as_ref()
        .and_then(|package| package.get("packageManager"))
        .and_then(Value::as_str)
        && let Some((manager, version)) = parse_package_manager(field)
    {
        needs.package_manager = Some((manager, format!("package.json packageManager {field}")));
        if manager == PackageManager::Bun
            && let Some(version) = version
        {
            let mut bun = Vec::new();
            push_rule(
                &mut bun,
                &mut warnings,
                VersionRange::line(&version),
                &version,
                "package.json packageManager",
            );
            needs.bun = bun;
        }
    }
    if needs.package_manager.is_none() {
        for (lockfile, manager) in [
            ("bun.lock", PackageManager::Bun),
            ("bun.lockb", PackageManager::Bun),
            ("pnpm-lock.yaml", PackageManager::Pnpm),
            ("yarn.lock", PackageManager::Yarn),
            ("package-lock.json", PackageManager::Npm),
        ] {
            if folder.join(lockfile).is_file() {
                needs.package_manager = Some((manager, lockfile.to_owned()));
                break;
            }
        }
    }
    needs.warnings.extend(warnings);
}

/// Reads `packageManager` of `package.json`: "pnpm@9.1.0+sha512.…".
///
/// * `field` - the value.
///
/// Returns the package manager and its version, or `None` for one PenDevo does not know.
pub fn parse_package_manager(field: &str) -> Option<(PackageManager, Option<String>)> {
    let (name, version) = match field.split_once('@') {
        Some((name, version)) => (name, Some(version)),
        None => (field, None),
    };
    let manager = match name.trim().to_lowercase().as_str() {
        "npm" => PackageManager::Npm,
        "pnpm" => PackageManager::Pnpm,
        "yarn" => PackageManager::Yarn,
        "bun" => PackageManager::Bun,
        _ => return None,
    };
    let version = version
        .map(|version| {
            version
                .split('+')
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
        .filter(|version| !version.is_empty());
    Some((manager, version))
}

/// Returns where the folder has Apache rewrite rules: `.htaccess` or `public/.htaccess`
/// with a `RewriteRule` that is not commented out.
///
/// * `folder` - the project folder.
fn rewrite_rules(folder: &Path) -> Option<String> {
    for name in [".htaccess", "public/.htaccess"] {
        let Ok(text) = std::fs::read_to_string(folder.join(name)) else {
            continue;
        };
        let rewrites = text.lines().any(|line| {
            let line = line.trim().to_lowercase();
            !line.starts_with('#') && line.starts_with("rewriterule")
        });
        if rewrites {
            return Some(name.to_owned());
        }
    }
    None
}

/// An image of a `docker-compose.yml` service.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Image {
    /// The file it is in.
    file: &'static str,
    /// The image as written, with variables replaced by their defaults.
    text: String,
    /// The last part of the name, lowercase: "mysql-server" of "mysql/mysql-server:8.0".
    name: String,
    /// The full name without the tag, lowercase.
    path: String,
    /// The tag, if any.
    tag: Option<String>,
}

/// Reads the `image:` lines of the folder's Docker Compose file.
///
/// * `folder` - the project folder.
fn compose_images(folder: &Path) -> Vec<Image> {
    for file in COMPOSE_FILES {
        let Ok(text) = std::fs::read_to_string(folder.join(file)) else {
            continue;
        };
        let mut images = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            let Some(value) = line.strip_prefix("image:") else {
                continue;
            };
            let value = value.split(" #").next().unwrap_or_default();
            let value = value.trim().trim_matches(['"', '\'']);
            let value = replace_variables(value);
            if value.is_empty() {
                continue;
            }
            let without_digest = value.split('@').next().unwrap_or_default();
            // A colon before the last slash is a registry's port, not a tag.
            let name_start = without_digest.rfind('/').map_or(0, |index| index + 1);
            let (path, tag) = match without_digest.rfind(':') {
                Some(colon) if colon > name_start => (
                    &without_digest[..colon],
                    Some(without_digest[colon + 1..].to_owned()),
                ),
                _ => (without_digest, None),
            };
            let path = path.to_lowercase();
            let name = path.rsplit('/').next().unwrap_or_default().to_owned();
            images.push(Image {
                file,
                text: value.clone(),
                name,
                path,
                tag: tag.filter(|tag| !tag.is_empty()),
            });
        }
        return images;
    }
    Vec::new()
}

/// Replaces `${NAME:-default}` and `${NAME-default}` with the default, and `${NAME}` with
/// nothing, as Docker Compose does without the variable.
///
/// * `text` - the value.
fn replace_variables(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        result.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            result.push_str(&rest[start..]);
            return result;
        };
        let inside = &after[..end];
        if let Some((_, default)) = inside.split_once(":-").or_else(|| inside.split_once('-')) {
            result.push_str(default);
        }
        rest = &after[end + 1..];
    }
    result.push_str(rest);
    result
}

/// Returns the service of an image PenDevo provides.
///
/// * `image` - the image.
fn image_service(image: &Image) -> Option<ServiceKind> {
    let kind = match image.name.as_str() {
        "mysql" | "mysql-server" => ServiceKind::Instance(Engine::Mysql),
        "mariadb" => ServiceKind::Instance(Engine::Mariadb),
        "postgres" | "postgresql" => ServiceKind::Instance(Engine::Postgresql),
        "mongo" | "mongodb" | "mongodb-community-server" => ServiceKind::Instance(Engine::Mongodb),
        "redis" => ServiceKind::Instance(Engine::Redis),
        "meilisearch" => ServiceKind::Instance(Engine::Meilisearch),
        "mailpit" | "mailhog" => ServiceKind::Mailpit,
        _ => return None,
    };
    Some(kind)
}

/// Returns the name of a service PenDevo does not provide, for an image of one.
///
/// * `name` - the last part of the image name.
fn unsupported_image(name: &str) -> Option<&'static str> {
    UNSUPPORTED_IMAGES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, label)| *label)
}

/// Returns the version line an image tag names: "8.0" of "8.0.36-debian", "16" of
/// "16-alpine" for PostgreSQL, nothing for "latest" or "alpine".
///
/// * `kind` - the service.
/// * `tag` - the tag.
fn tag_line(kind: ServiceKind, tag: &str) -> Option<String> {
    let tag = tag.trim_start_matches(['v', 'V']);
    let numbers: String = tag
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .collect();
    let parts: Vec<&str> = numbers.split('.').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    let keep = match kind {
        ServiceKind::Instance(Engine::Postgresql | Engine::Redis) => 1,
        _ => 2,
    };
    Some(
        parts
            .iter()
            .take(keep)
            .copied()
            .collect::<Vec<_>>()
            .join("."),
    )
}

/// Reads the lines of a `.env` file: `KEY=value`, without comments and quotes.
///
/// * `text` - the file's text.
///
/// Returns each key and value, in file order.
pub fn env_values(text: &str) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = if let Some(quoted) = value
            .strip_prefix('"')
            .and_then(|value| value.split_once('"'))
        {
            quoted.0.to_owned()
        } else if let Some(quoted) = value
            .strip_prefix('\'')
            .and_then(|value| value.split_once('\''))
        {
            quoted.0.to_owned()
        } else {
            value
                .split(" #")
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        values.push((key.trim().to_owned(), value));
    }
    values
}

/// Returns the `.env.example` of a folder, if it has one.
///
/// * `folder` - the project folder.
pub fn env_example(folder: &Path) -> Option<PathBuf> {
    let path = folder.join(".env.example");
    path.is_file().then_some(path)
}

/// The `.env.example` keys whose value `redis` means the app uses Redis.
const REDIS_DRIVER_KEYS: [&str; 6] = [
    "CACHE_STORE",
    "CACHE_DRIVER",
    "SESSION_DRIVER",
    "QUEUE_CONNECTION",
    "BROADCAST_CONNECTION",
    "BROADCAST_DRIVER",
];

/// Reads the databases and services the repo uses, with the image versions: databases,
/// Meilisearch and mail from `.env.example`, Redis from its drivers, `composer.json` or a
/// Docker Compose image.
///
/// * `folder` - the project folder.
/// * `images` - the Docker Compose images.
/// * `composer` - `composer.json`, if it was read.
/// * `needs` - what was read so far.
fn read_services(folder: &Path, images: &[Image], composer: Option<&Value>, needs: &mut RepoNeeds) {
    let values = match env_example(folder) {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => env_values(&text),
            Err(_) => {
                needs.warnings.push(
                    ".env.example could not be read, so its services were left out.".to_owned(),
                );
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let value = |key: &str| {
        values
            .iter()
            .find(|(found, _)| found == key)
            .map(|(_, value)| value.clone())
            .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("null"))
    };
    let image_of = |kind: ServiceKind| {
        images
            .iter()
            .find(|image| image_service(image) == Some(kind))
    };
    let add = |needs: &mut RepoNeeds, kind: ServiceKind, source: String| {
        let image = image_of(kind);
        let version = image
            .and_then(|image| image.tag.as_deref())
            .and_then(|tag| tag_line(kind, tag));
        let version_source = match (image, &version) {
            (Some(image), Some(_)) => Some(format!("{} image {}", image.file, image.text)),
            _ => None,
        };
        // Found through the image itself: the source names it already.
        let version_source = version_source.filter(|text| *text != source);
        needs.services.push(ServiceNeed {
            kind,
            source,
            version,
            version_source,
        });
    };

    if let Some(connection) = value("DB_CONNECTION") {
        let source = format!(".env.example DB_CONNECTION={connection}");
        needs.db_connection = Some(connection.clone());
        let engine = match connection.to_lowercase().as_str() {
            "mysql" => {
                // Laravel reaches MariaDB through its mysql driver: the image tells them apart.
                let mariadb = image_of(ServiceKind::Instance(Engine::Mariadb)).is_some();
                let mysql = image_of(ServiceKind::Instance(Engine::Mysql)).is_some();
                Some(if mariadb && !mysql {
                    Engine::Mariadb
                } else {
                    Engine::Mysql
                })
            }
            "mariadb" => Some(Engine::Mariadb),
            "pgsql" | "postgres" | "postgresql" => Some(Engine::Postgresql),
            "mongodb" => Some(Engine::Mongodb),
            "sqlite" => {
                needs.notes.push(format!(
                    "SQLite ({source}) needs no database instance: the database is a file in \
                     the project, which the framework creates (for Laravel: php artisan \
                     migrate)."
                ));
                None
            }
            "sqlsrv" => {
                add_not_provided(needs, "SQL Server", &source);
                None
            }
            _ => {
                add_not_provided(needs, &format!("The {connection} database"), &source);
                None
            }
        };
        if let Some(engine) = engine {
            add(needs, ServiceKind::Instance(engine), source);
            if let Some(database) = value("DB_DATABASE") {
                needs.database = Some((
                    database.clone(),
                    format!(".env.example DB_DATABASE={database}"),
                ));
            }
        }
    }
    if let Some(source) = redis_source(&values, composer, images) {
        add(needs, ServiceKind::Instance(Engine::Redis), source);
    }
    if let Some(host) = value("MEILISEARCH_HOST") {
        add(
            needs,
            ServiceKind::Instance(Engine::Meilisearch),
            format!(".env.example MEILISEARCH_HOST={host}"),
        );
    }
    for key in ["MAIL_MAILER", "MAIL_DRIVER"] {
        if let Some(mailer) = value(key) {
            // Only mail sent over SMTP can go to Mailpit; log, array and the API mailers stay.
            if mailer.eq_ignore_ascii_case("smtp") {
                add(
                    needs,
                    ServiceKind::Mailpit,
                    format!(".env.example {key}={mailer}"),
                );
            }
            break;
        }
    }
    for (key, name) in UNSUPPORTED_KEYS {
        if let Some(found) = value(key) {
            add_not_provided(needs, name, &format!(".env.example {key}={found}"));
        }
    }
    for key in [
        "CACHE_STORE",
        "CACHE_DRIVER",
        "QUEUE_CONNECTION",
        "SCOUT_DRIVER",
    ] {
        let Some(found) = value(key) else {
            continue;
        };
        let name = match found.to_lowercase().as_str() {
            "memcached" => "Memcached",
            "rabbitmq" => "RabbitMQ",
            "typesense" => "Typesense",
            "elastic" | "elasticsearch" => "Elasticsearch",
            _ => continue,
        };
        add_not_provided(needs, name, &format!(".env.example {key}={found}"));
    }
}

/// Returns where the repo shows that it uses Redis, if it does: a cache, session, queue or
/// broadcast driver of `redis` in `.env.example`, `predis/predis` in `composer.json`
/// `require`, or a Redis image in Docker Compose. `REDIS_HOST` alone does not count.
///
/// * `values` - the `.env.example` lines.
/// * `composer` - `composer.json`, if it was read.
/// * `images` - the Docker Compose images.
fn redis_source(
    values: &[(String, String)],
    composer: Option<&Value>,
    images: &[Image],
) -> Option<String> {
    for key in REDIS_DRIVER_KEYS {
        let driver = values
            .iter()
            .find(|(found, _)| found == key)
            .map(|(_, value)| value);
        if let Some(driver) = driver
            && driver.eq_ignore_ascii_case("redis")
        {
            return Some(format!(".env.example {key}={driver}"));
        }
    }
    let predis = composer
        .and_then(|composer| composer.get("require"))
        .and_then(Value::as_object)
        .is_some_and(|require| require.contains_key("predis/predis"));
    if predis {
        return Some("composer.json require predis/predis".to_owned());
    }
    images
        .iter()
        .find(|image| image_service(image) == Some(ServiceKind::Instance(Engine::Redis)))
        .map(|image| format!("{} image {}", image.file, image.text))
}

/// Returns whether an image's full name names SQL Server: "mcr.microsoft.com/mssql/server".
///
/// * `path` - the image's full name without the tag.
fn is_sql_server(path: &str) -> bool {
    path.split('/').any(|part| part == "mssql")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-repo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, content) in files {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        folder
    }

    const LARAVEL_ENV: &str = "APP_NAME=Laravel\n\
        # The database\n\
        DB_CONNECTION=mysql\n\
        DB_HOST=127.0.0.1\n\
        DB_PORT=3306\n\
        DB_DATABASE=shop_db\n\
        DB_USERNAME=root\n\
        DB_PASSWORD=\n\
        \n\
        REDIS_HOST=127.0.0.1\n\
        REDIS_PASSWORD=null\n\
        MEILISEARCH_HOST=http://127.0.0.1:7700\n\
        MAIL_MAILER=log\n\
        MAIL_HOST=\"127.0.0.1\"\n\
        ELASTICSEARCH_HOST=localhost:9200\n";

    const SAIL_COMPOSE: &str = "services:\n\
        \x20 laravel.test:\n\
        \x20   build: ./docker\n\
        \x20   image: sail-8.3/app\n\
        \x20 mariadb:\n\
        \x20   image: 'mariadb:${MARIADB_VERSION:-10.11}'\n\
        \x20 redis:\n\
        \x20   image: \"redis:7-alpine\"\n\
        \x20 meilisearch:\n\
        \x20   image: getmeili/meilisearch:v1.12.3 # search\n\
        \x20 mailpit:\n\
        \x20   image: axllent/mailpit:latest\n\
        \x20 elasticsearch:\n\
        \x20   image: docker.elastic.co/elasticsearch/elasticsearch:8.11.0\n\
        \x20 # cache:\n\
        \x20 #   image: memcached:1.6\n";

    #[test]
    fn a_laravel_repo_gives_php_extensions_services_and_versions() {
        let folder = folder_with(
            "laravel",
            &[
                (
                    "composer.json",
                    r#"{"require":{"php":"^8.2","ext-redis":"*","ext-pdo_mysql":"*","laravel/framework":"^11.0"},"config":{"platform":{"php":"8.3.0"}}}"#,
                ),
                (
                    "composer.lock",
                    r#"{"platform":{"php":"^8.2"},"packages":[]}"#,
                ),
                (".php-version", "8.3\n"),
                (
                    "package.json",
                    r#"{"private":true,"scripts":{"dev":"vite"},"devDependencies":{"vite":"^6"}}"#,
                ),
                ("package-lock.json", "{}"),
                (
                    "public/.htaccess",
                    "<IfModule mod_rewrite.c>\n    RewriteEngine On\n    # RewriteRule old\n    RewriteRule ^ index.php [L]\n</IfModule>\n",
                ),
                (".env.example", LARAVEL_ENV),
                ("docker-compose.yml", SAIL_COMPOSE),
            ],
        );
        let needs = read_repo(&folder);
        let sources: Vec<String> = needs.php.iter().map(VersionRule::describe).collect();
        assert_eq!(
            sources,
            [
                "composer.json config.platform.php 8.3.0",
                ".php-version 8.3",
                "composer.json require ^8.2",
                "composer.lock platform ^8.2"
            ]
        );
        assert!(needs.php[0].range.allows("8.3.30"));
        assert!(!needs.php[0].range.allows("8.4.1"));
        assert_eq!(
            needs.extensions,
            vec![
                (
                    "pdo_mysql".to_owned(),
                    "composer.json require ext-pdo_mysql".to_owned()
                ),
                (
                    "redis".to_owned(),
                    "composer.json require ext-redis".to_owned()
                ),
            ]
        );
        assert_eq!(needs.apache.as_deref(), Some("public/.htaccess"));
        assert_eq!(
            needs.package_manager,
            Some((PackageManager::Npm, "package-lock.json".to_owned()))
        );
        let services: Vec<(ServiceKind, Option<&str>)> = needs
            .services
            .iter()
            .map(|service| (service.kind, service.version.as_deref()))
            .collect();
        assert_eq!(
            services,
            vec![
                (ServiceKind::Instance(Engine::Mariadb), Some("10.11")),
                (ServiceKind::Instance(Engine::Redis), Some("7")),
                (ServiceKind::Instance(Engine::Meilisearch), Some("1.12")),
            ]
        );
        assert_eq!(needs.services[0].source, ".env.example DB_CONNECTION=mysql");
        // REDIS_HOST alone does not count; the Redis image does, and names the version.
        assert_eq!(
            needs.services[1].source,
            "docker-compose.yml image redis:7-alpine"
        );
        assert_eq!(needs.services[1].version_source, None);
        assert_eq!(
            needs.services[0].version_source.as_deref(),
            Some("docker-compose.yml image mariadb:10.11")
        );
        assert_eq!(
            needs.database,
            Some((
                "shop_db".to_owned(),
                ".env.example DB_DATABASE=shop_db".to_owned()
            ))
        );
        assert_eq!(
            needs.not_provided,
            vec!["Elasticsearch (.env.example ELASTICSEARCH_HOST=localhost:9200)".to_owned()]
        );
        assert!(needs.warnings.is_empty(), "{:?}", needs.warnings);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Laravel's own `.env.example`: Redis and mail lines that the app does not use.
    const LARAVEL_DEFAULT_ENV: &str = "DB_CONNECTION=sqlite\n\
        SESSION_DRIVER=database\n\
        BROADCAST_CONNECTION=log\n\
        QUEUE_CONNECTION=database\n\
        CACHE_STORE=database\n\
        REDIS_CLIENT=phpredis\n\
        REDIS_HOST=127.0.0.1\n\
        REDIS_PASSWORD=null\n\
        REDIS_PORT=6379\n\
        MAIL_MAILER=log\n\
        MAIL_HOST=127.0.0.1\n\
        MAIL_PORT=2525\n";

    /// Returns the Redis and Mailpit needs of a repo, each with where it was found.
    ///
    /// * `name` - a name for the folder.
    /// * `files` - the repo's files.
    fn redis_and_mail(name: &str, files: &[(&str, &str)]) -> Vec<(ServiceKind, String)> {
        let folder = folder_with(name, files);
        let needs = read_repo(&folder);
        let _ = std::fs::remove_dir_all(folder);
        needs
            .services
            .into_iter()
            .filter(|need| {
                matches!(
                    need.kind,
                    ServiceKind::Instance(Engine::Redis) | ServiceKind::Mailpit
                )
            })
            .map(|need| (need.kind, need.source))
            .collect()
    }

    #[test]
    fn redis_and_mailpit_count_only_when_the_repo_uses_them() {
        let redis = ServiceKind::Instance(Engine::Redis);
        assert_eq!(
            redis_and_mail("default", &[(".env.example", LARAVEL_DEFAULT_ENV)]),
            Vec::new()
        );
        let cache = LARAVEL_DEFAULT_ENV.replace("CACHE_STORE=database", "CACHE_STORE=redis");
        assert_eq!(
            redis_and_mail("cache", &[(".env.example", cache.as_str())]),
            vec![(redis, ".env.example CACHE_STORE=redis".to_owned())]
        );
        let queue =
            LARAVEL_DEFAULT_ENV.replace("QUEUE_CONNECTION=database", "QUEUE_CONNECTION=Redis");
        assert_eq!(
            redis_and_mail("queue", &[(".env.example", queue.as_str())]),
            vec![(redis, ".env.example QUEUE_CONNECTION=Redis".to_owned())]
        );
        assert_eq!(
            redis_and_mail(
                "session",
                &[
                    (".env", "x"),
                    (
                        ".env.example",
                        "SESSION_DRIVER=redis\nBROADCAST_DRIVER=redis\n"
                    )
                ]
            ),
            vec![(redis, ".env.example SESSION_DRIVER=redis".to_owned())]
        );
        assert_eq!(
            redis_and_mail(
                "predis",
                &[
                    (".env.example", LARAVEL_DEFAULT_ENV),
                    (
                        "composer.json",
                        r#"{"require":{"php":"^8.2","predis/predis":"^2.0"}}"#
                    ),
                ]
            ),
            vec![(redis, "composer.json require predis/predis".to_owned())]
        );
        // No .env.example at all: the Compose image still counts.
        assert_eq!(
            redis_and_mail(
                "compose",
                &[(
                    "compose.yaml",
                    "services:\n  cache:\n    image: redis:alpine\n"
                )]
            ),
            vec![(redis, "compose.yaml image redis:alpine".to_owned())]
        );

        let smtp = LARAVEL_DEFAULT_ENV.replace("MAIL_MAILER=log", "MAIL_MAILER=smtp");
        assert_eq!(
            redis_and_mail("smtp", &[(".env.example", smtp.as_str())]),
            vec![(
                ServiceKind::Mailpit,
                ".env.example MAIL_MAILER=smtp".to_owned()
            )]
        );
        assert_eq!(
            redis_and_mail(
                "driver",
                &[(
                    ".env.example",
                    "MAIL_DRIVER=smtp\nMAIL_HOST=smtp.mailtrap.io\n"
                )]
            ),
            vec![(
                ServiceKind::Mailpit,
                ".env.example MAIL_DRIVER=smtp".to_owned()
            )]
        );
        // A Mailpit image without an SMTP mailer leaves mail alone.
        assert_eq!(
            redis_and_mail(
                "mailpit-image",
                &[
                    (".env.example", "MAIL_MAILER=resend\nMAIL_HOST=127.0.0.1\n"),
                    (
                        "docker-compose.yml",
                        "services:\n  mail:\n    image: axllent/mailpit\n"
                    ),
                ]
            ),
            Vec::new()
        );
    }

    #[test]
    fn a_next_repo_gives_node_and_the_package_manager() {
        let folder = folder_with(
            "next",
            &[
                (".nvmrc", "lts/iron\n"),
                (
                    "package.json",
                    r#"{"scripts":{"dev":"next dev"},"dependencies":{"next":"15"},"engines":{"node":">=18.18.0"},"packageManager":"pnpm@9.15.0+sha512.abc"}"#,
                ),
                ("yarn.lock", ""),
            ],
        );
        let needs = read_repo(&folder);
        let sources: Vec<String> = needs.node.iter().map(VersionRule::describe).collect();
        assert_eq!(
            sources,
            [".nvmrc lts/iron", "package.json engines.node >=18.18.0"]
        );
        assert!(needs.node[0].range.allows("20.19.5"));
        assert!(!needs.node[0].range.allows("22.1.0"));
        assert_eq!(
            needs.package_manager,
            Some((
                PackageManager::Pnpm,
                "package.json packageManager pnpm@9.15.0+sha512.abc".to_owned()
            ))
        );
        assert!(needs.php.is_empty());
        assert!(needs.services.is_empty());
        assert!(needs.apache.is_none());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn sqlite_unknown_databases_and_bun_are_told_apart() {
        let folder = folder_with(
            "sqlite",
            &[
                (
                    ".env.example",
                    "DB_CONNECTION=sqlite\nCACHE_STORE=memcached\n",
                ),
                ("package.json", r#"{"packageManager":"bun@1.2.4"}"#),
                (
                    "compose.yaml",
                    "services:\n  mq:\n    image: rabbitmq:3-management\n",
                ),
                (".nvmrc", "lts/unknown\n"),
            ],
        );
        let needs = read_repo(&folder);
        assert!(needs.services.is_empty());
        assert!(needs.notes[0].starts_with("SQLite"), "{:?}", needs.notes);
        assert_eq!(
            needs.not_provided,
            vec![
                "Memcached (.env.example CACHE_STORE=memcached)".to_owned(),
                "RabbitMQ (compose.yaml image rabbitmq:3-management)".to_owned(),
            ]
        );
        assert_eq!(needs.bun[0].describe(), "package.json packageManager 1.2.4");
        assert_eq!(
            needs.package_manager.as_ref().unwrap().0,
            PackageManager::Bun
        );
        assert!(needs.node.is_empty());
        assert!(
            needs.warnings[0].contains("lts/unknown"),
            "{:?}",
            needs.warnings
        );
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn env_values_and_image_tags_are_read_plainly() {
        let values = env_values(
            "# c\nA=1\nexport B=\"two words\" # note\nC='x' \nD=plain # note\nbad line\n",
        );
        assert_eq!(
            values,
            vec![
                ("A".to_owned(), "1".to_owned()),
                ("B".to_owned(), "two words".to_owned()),
                ("C".to_owned(), "x".to_owned()),
                ("D".to_owned(), "plain".to_owned()),
            ]
        );
        let postgres = ServiceKind::Instance(Engine::Postgresql);
        assert_eq!(tag_line(postgres, "16.2-alpine").as_deref(), Some("16"));
        assert_eq!(
            tag_line(ServiceKind::Instance(Engine::Mysql), "8.0.36-debian").as_deref(),
            Some("8.0")
        );
        assert_eq!(
            tag_line(ServiceKind::Instance(Engine::Redis), "alpine"),
            None
        );
        assert_eq!(replace_variables("mysql:${V:-8.4}"), "mysql:8.4");
        assert_eq!(replace_variables("mysql:${V}"), "mysql:");
        assert!(is_sql_server("mcr.microsoft.com/mssql/server"));
        assert_eq!(
            parse_package_manager("yarn@4.1.0"),
            Some((PackageManager::Yarn, Some("4.1.0".to_owned())))
        );
        assert_eq!(parse_package_manager("deno@2"), None);
    }
}
