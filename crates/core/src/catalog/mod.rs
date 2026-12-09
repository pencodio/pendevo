//! The component catalog: which versions of PHP, Apache, Nginx, MySQL, MariaDB, PostgreSQL,
//! MongoDB, Redis, Mailpit, Node.js, Bun, Composer, Git, Meilisearch, the CA bundle and the helpers PenDevo
//! installs itself (Adminer, cloudflared, MongoDB Shell, MongoDB Database Tools) can be
//! installed, where they come from and their SHA-256 (spec: "Components screen", "Downloads
//! look like what they are").
//!
//! The list is built from three layers, later ones replacing entries of earlier ones with the
//! same component and version:
//! 1. `assets/catalog.json`, compiled into the exe;
//! 2. `<data>\catalog.cache.json`, what the last refresh found in the official sources
//!    (only components a refresh reads, see [`refresh::REFRESHED_KINDS`]);
//! 3. `<data>\catalog.extra.json`, written by the user to add versions.

pub mod download;
#[cfg(windows)]
pub mod install;
pub mod lifecycle;
pub mod pecl;
pub mod refresh;
pub mod verify;
pub mod xdebug;

use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The built-in catalog, compiled into the exe.
const BUILT_IN: &str = include_str!("../../../../assets/catalog.json");

/// Name of the refreshed list in `<data>`.
pub const CACHE_FILE: &str = "catalog.cache.json";

/// Name of the user's own additions in `<data>`.
pub const EXTRA_FILE: &str = "catalog.extra.json";

/// A kind of component. Each is installed under `<data>\bin\<folder>\<version>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Php,
    Apache,
    Nginx,
    Mysql,
    Mariadb,
    Redis,
    Postgresql,
    Mongodb,
    Mailpit,
    Node,
    Bun,
    Composer,
    CaBundle,
    Adminer,
    Cloudflared,
    /// Git for Windows (roadmap milestone 31): the full build, with Git Bash, for terminals.
    Git,
    /// Meilisearch (roadmap milestone 18): one program, `meilisearch.exe`, for search instances.
    Meilisearch,
    /// MongoDB Shell (`mongosh`): PenDevo installs the newest one with the first MongoDB
    /// instance and uses it for databases, users and the graceful stop.
    Mongosh,
    /// MongoDB Database Tools (`mongodump`, `mongorestore`): PenDevo installs the newest
    /// ones on the first MongoDB backup or import.
    MongodbTools,
}

impl ComponentKind {
    /// Every kind, in the order the Components screen lists them.
    pub const ALL: [ComponentKind; 19] = [
        ComponentKind::Php,
        ComponentKind::Apache,
        ComponentKind::Nginx,
        ComponentKind::Mysql,
        ComponentKind::Mariadb,
        ComponentKind::Redis,
        ComponentKind::Postgresql,
        ComponentKind::Mongodb,
        ComponentKind::Mailpit,
        ComponentKind::Node,
        ComponentKind::Bun,
        ComponentKind::Composer,
        ComponentKind::CaBundle,
        ComponentKind::Adminer,
        ComponentKind::Cloudflared,
        ComponentKind::Git,
        ComponentKind::Meilisearch,
        ComponentKind::Mongosh,
        ComponentKind::MongodbTools,
    ];

    /// Returns the folder name under `<data>\bin`.
    pub fn folder_name(self) -> &'static str {
        match self {
            ComponentKind::Php => "php",
            ComponentKind::Apache => "apache",
            ComponentKind::Nginx => "nginx",
            ComponentKind::Mysql => "mysql",
            ComponentKind::Mariadb => "mariadb",
            ComponentKind::Redis => "redis",
            ComponentKind::Postgresql => "postgresql",
            ComponentKind::Mongodb => "mongodb",
            ComponentKind::Mailpit => "mailpit",
            ComponentKind::Node => "node",
            ComponentKind::Bun => "bun",
            ComponentKind::Composer => "composer",
            ComponentKind::CaBundle => "cacert",
            ComponentKind::Adminer => "adminer",
            ComponentKind::Cloudflared => "cloudflared",
            ComponentKind::Git => "git",
            ComponentKind::Meilisearch => "meilisearch",
            ComponentKind::Mongosh => "mongosh",
            ComponentKind::MongodbTools => "mongodb-tools",
        }
    }

    /// Returns the name shown to the user.
    pub fn display_name(self) -> &'static str {
        match self {
            ComponentKind::Php => "PHP",
            ComponentKind::Apache => "Apache",
            ComponentKind::Nginx => "Nginx",
            ComponentKind::Mysql => "MySQL",
            ComponentKind::Mariadb => "MariaDB",
            ComponentKind::Redis => "Redis",
            ComponentKind::Postgresql => "PostgreSQL",
            ComponentKind::Mongodb => "MongoDB",
            ComponentKind::Mailpit => "Mailpit",
            ComponentKind::Node => "Node.js",
            ComponentKind::Bun => "Bun",
            ComponentKind::Composer => "Composer",
            ComponentKind::CaBundle => "CA bundle",
            ComponentKind::Adminer => "Adminer",
            ComponentKind::Cloudflared => "cloudflared",
            ComponentKind::Git => "Git",
            ComponentKind::Meilisearch => "Meilisearch",
            ComponentKind::Mongosh => "MongoDB Shell",
            ComponentKind::MongodbTools => "MongoDB Database Tools",
        }
    }
}

impl ComponentKind {
    /// Reads a component as a command line names it: its folder name (`node`,
    /// `mongodb-tools`), its name in any case (`Node.js`, `nodejs`) or its JSON word
    /// (`mongodb_tools`).
    ///
    /// * `word` - what was typed.
    ///
    /// Returns the component, or `None` for a word that names none.
    pub fn from_word(word: &str) -> Option<ComponentKind> {
        let typed = word.trim().to_lowercase();
        let squeezed: String = typed
            .chars()
            .filter(|character| character.is_ascii_alphanumeric())
            .collect();
        ComponentKind::ALL.into_iter().find(|kind| {
            let name: String = kind
                .display_name()
                .to_lowercase()
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .collect();
            let folder: String = kind
                .folder_name()
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .collect();
            typed == kind.folder_name() || squeezed == name || squeezed == folder
        })
    }
}

impl fmt::Display for ComponentKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.display_name())
    }
}

/// How a download is unpacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveKind {
    /// A zip file, unpacked into the version folder.
    Zip,
    /// A single file (`composer.phar`, `cacert.pem`, `adminer.php`, `meilisearch.exe`), copied
    /// into the version folder under [`Release::file_name`].
    File,
    /// A tar archive compressed with bzip2 (Git for Windows), unpacked into the version folder.
    /// Hard links in it become hard links, symbolic links are left out, and a single top-level
    /// folder is not unwrapped (use `root` for that).
    TarBz2,
}

/// Returns the archive kind of a catalog entry that does not name one: zip.
fn default_archive() -> ArchiveKind {
    ArchiveKind::Zip
}

/// One installable version of a component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub kind: ComponentKind,
    pub version: String,
    /// The build, shown next to the version ("NTS x64 VS17", "stable").
    #[serde(default)]
    pub build: String,
    /// Download addresses, tried in order (a release moves to an archive folder when a newer
    /// one comes out). All must be HTTPS.
    pub urls: Vec<String>,
    /// SHA-256 of the download in lowercase hex. Missing only when the source publishes none
    /// and the entry comes from `catalog.extra.json`.
    #[serde(default)]
    pub sha256: Option<String>,
    /// "pendevo" when the source publishes no SHA-256 and PenDevo computed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256_source: Option<String>,
    /// SHA-1 of the download in lowercase hex, for old releases whose source publishes only
    /// that (PHP 5.x and 7.x archives). Used when there is no SHA-256.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    /// The processor the build is for; x64 unless the release says otherwise.
    #[serde(default)]
    pub arch: crate::builds::Arch,
    /// Download size in bytes, when known (approximate for PHP).
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default = "default_archive")]
    pub archive: ArchiveKind,
    /// The folder inside the zip to install (`Apache24`). Without it, a single top-level
    /// folder of a zip is unpacked in place of the zip root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// What is left out when the archive is unpacked, as paths inside the installed root with
    /// `/` between folders: a folder ("pgAdmin 4" in the PostgreSQL zip), a file
    /// ("bin/mongos.exe"), or the files of a folder whose names match a pattern with one `*`
    /// ("bin/*.pdb", "libexec/rustc_driver-*.dll").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<String>,
    /// The file name for a single-file download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default)]
    pub lts: bool,
    /// Known to be end of life without a known last day (a MariaDB series its API no longer
    /// lists, Composer's `eol` flag, the older Git and Meilisearch lines). A version never
    /// comes back into support, so this mark cannot go stale. Use [`Release::is_end_of_life`].
    #[serde(default, rename = "end_of_life", skip_serializing_if = "is_false")]
    pub end_of_life_mark: bool,
    /// The last day of support of the release's series, "YYYY-MM-DD", when the source gives
    /// one (MariaDB, Composer) or the built-in tables know it (PHP, Node.js, MongoDB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_until: Option<String>,
    /// A short note such as the Node.js LTS code name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Comes from the source's archive of older builds. Install component lists it with the
    /// others; New project offers it only when it is installed.
    #[serde(default)]
    pub archived: bool,
}

impl Release {
    /// Returns the last day of support: the release's own date, or else the built-in tables'
    /// date for its series (PHP, Node.js, MongoDB), so entries saved by an older PenDevo get
    /// one too.
    ///
    /// Returns "YYYY-MM-DD", or `None` when no date is known.
    pub fn last_day_of_support(&self) -> Option<&str> {
        match &self.support_until {
            Some(day) => Some(day.as_str()),
            None => lifecycle::last_day(self.kind, &self.version),
        }
    }

    /// Returns whether the release is end of life on a given day: marked so, or past its last
    /// day of support. Worked out each time it is shown, so the mark never goes stale.
    ///
    /// * `today` - the day to check, "YYYY-MM-DD" (see [`lifecycle::today`]).
    pub fn is_end_of_life(&self, today: &str) -> bool {
        if self.end_of_life_mark {
            return true;
        }
        match self.last_day_of_support() {
            Some(last_day) => lifecycle::is_past(today, last_day),
            None => false,
        }
    }

    /// Returns whether the release is listed with the older builds on a given day: it comes
    /// from the source's archive, or it is a MongoDB or MariaDB series past its end of life.
    ///
    /// * `today` - the day to check, "YYYY-MM-DD".
    pub fn is_archived(&self, today: &str) -> bool {
        if self.archived {
            return true;
        }
        matches!(self.kind, ComponentKind::Mongodb | ComponentKind::Mariadb)
            && self.is_end_of_life(today)
    }
}

/// Returns whether a flag is off, so it is left out of the saved files.
fn is_false(value: &bool) -> bool {
    !*value
}

/// A catalog file on disk or compiled in.
#[derive(Debug, Serialize, Deserialize)]
struct CatalogFile {
    schema: u32,
    /// When the list was checked against the official sources (cache only), Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checked_at: Option<u64>,
    #[serde(default)]
    releases: Vec<Release>,
}

/// A catalog that could not be read.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("{source_name} is not valid JSON: {message}. Fix the file or delete it.")]
    Parse {
        source_name: String,
        message: String,
    },
    #[error("{source_name}: {kind} {version}: {message}. Fix this entry or remove it.")]
    Invalid {
        source_name: String,
        kind: ComponentKind,
        version: String,
        message: String,
    },
    #[error("Cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("Cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// The merged list of installable versions.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    releases: Vec<Release>,
    checked_at: Option<u64>,
}

impl Catalog {
    /// Returns the catalog compiled into the exe.
    pub fn built_in() -> Result<Catalog, CatalogError> {
        let file = parse_file(BUILT_IN, "assets/catalog.json")?;
        Ok(Catalog {
            releases: file.releases,
            checked_at: None,
        })
    }

    /// Loads the built-in catalog plus the cache and the user's extra file from `<data>`.
    /// Missing files are fine; a broken extra file is an error that names it. A broken cache
    /// is ignored, because the next refresh rewrites it.
    ///
    /// * `data_dir` - `<data>`.
    ///
    /// Returns the merged catalog.
    pub fn load(data_dir: &Path) -> Result<Catalog, CatalogError> {
        let mut catalog = Catalog::built_in()?;
        let cache_path = data_dir.join(CACHE_FILE);
        if let Some(text) = read_optional(&cache_path)?
            && let Ok(file) = parse_file(&text, CACHE_FILE)
        {
            // An older PenDevo saved the whole merged list; entries of components no refresh
            // reads would hide corrections to the built-in catalog.
            let mut refreshed = Vec::new();
            for release in file.releases {
                if refresh::REFRESHED_KINDS.contains(&release.kind) {
                    refreshed.push(release);
                }
            }
            catalog.merge(refreshed);
            catalog.checked_at = file.checked_at;
        }
        let extra_path = data_dir.join(EXTRA_FILE);
        if let Some(text) = read_optional(&extra_path)? {
            let file = parse_file(&text, EXTRA_FILE)?;
            catalog.merge(file.releases);
        }
        Ok(catalog)
    }

    /// Adds releases, replacing any with the same component, version and processor.
    ///
    /// * `releases` - the releases to add.
    pub fn merge(&mut self, releases: Vec<Release>) {
        for release in releases {
            let mut replaced = false;
            for existing in self.releases.iter_mut() {
                if existing.kind == release.kind
                    && existing.version == release.version
                    && existing.arch == release.arch
                {
                    *existing = release.clone();
                    replaced = true;
                    break;
                }
            }
            if !replaced {
                self.releases.push(release);
            }
        }
    }

    /// Returns every release of one component, newest version first.
    ///
    /// * `kind` - the component.
    pub fn releases(&self, kind: ComponentKind) -> Vec<&Release> {
        let mut list: Vec<&Release> = Vec::new();
        for release in &self.releases {
            if release.kind == kind {
                list.push(release);
            }
        }
        list.sort_by(|first, second| compare_versions(&second.version, &first.version));
        list
    }

    /// Finds one release.
    ///
    /// * `kind` - the component.
    /// * `version` - the exact version.
    pub fn find(&self, kind: ComponentKind, version: &str) -> Option<&Release> {
        self.releases
            .iter()
            .find(|release| release.kind == kind && release.version == version)
    }

    /// Finds one release for a processor, or any release of the version when none is for it.
    ///
    /// * `kind` - the component.
    /// * `version` - the exact version.
    /// * `arch` - the processor the user picked.
    pub fn find_build(
        &self,
        kind: ComponentKind,
        version: &str,
        arch: crate::builds::Arch,
    ) -> Option<&Release> {
        self.releases
            .iter()
            .find(|release| {
                release.kind == kind && release.version == version && release.arch == arch
            })
            .or_else(|| self.find(kind, version))
    }

    /// Returns every release in the catalog.
    pub fn all(&self) -> &[Release] {
        &self.releases
    }

    /// Returns when the version lists were last refreshed (Unix seconds), if ever.
    pub fn checked_at(&self) -> Option<u64> {
        self.checked_at
    }
}

/// Returns the releases saved in `<data>\catalog.cache.json`; none when the file is missing
/// or broken.
///
/// * `data_dir` - `<data>`.
pub fn read_cache(data_dir: &Path) -> Vec<Release> {
    let Ok(Some(text)) = read_optional(&data_dir.join(CACHE_FILE)) else {
        return Vec::new();
    };
    match parse_file(&text, CACHE_FILE) {
        Ok(file) => file.releases,
        Err(_) => Vec::new(),
    }
}

/// Returns what a refresh saves in the cache: the releases it found in the official sources,
/// plus the cached releases of the components whose source was not read this time (it failed,
/// or the refresh read only some components).
///
/// * `found` - the releases the refresh found.
/// * `read` - the components whose source was read.
/// * `cached` - the releases in the cache before the refresh.
pub fn cache_after_refresh(
    found: Vec<Release>,
    read: &[ComponentKind],
    cached: Vec<Release>,
) -> Vec<Release> {
    let mut releases = found;
    for release in cached {
        if !read.contains(&release.kind) && refresh::REFRESHED_KINDS.contains(&release.kind) {
            releases.push(release);
        }
    }
    releases
}

/// Writes refreshed releases to `<data>\catalog.cache.json`.
///
/// * `data_dir` - `<data>`.
/// * `releases` - the releases found by the refresh.
/// * `checked_at` - when every source was last checked, Unix seconds, if ever.
///
/// Returns an error naming the file when it could not be written.
pub fn save_cache(
    data_dir: &Path,
    releases: &[Release],
    checked_at: Option<u64>,
) -> Result<(), CatalogError> {
    let file = CatalogFile {
        schema: 1,
        checked_at,
        releases: releases.to_vec(),
    };
    let path = data_dir.join(CACHE_FILE);
    let text = match serde_json::to_string_pretty(&file) {
        Ok(text) => text,
        Err(error) => {
            return Err(CatalogError::Write {
                path,
                source: std::io::Error::other(error),
            });
        }
    };
    // Written through a temporary file, so a crash never leaves half a cache behind.
    let temporary = path.with_extension("json.tmp");
    if let Err(source) = std::fs::write(&temporary, text) {
        return Err(CatalogError::Write {
            path: temporary,
            source,
        });
    }
    if let Err(source) = std::fs::rename(&temporary, &path) {
        return Err(CatalogError::Write { path, source });
    }
    Ok(())
}

/// Reads a file that may not exist.
fn read_optional(path: &Path) -> Result<Option<String>, CatalogError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(CatalogError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Parses and validates a catalog file.
fn parse_file(text: &str, source_name: &str) -> Result<CatalogFile, CatalogError> {
    let file: CatalogFile = match serde_json::from_str(text) {
        Ok(file) => file,
        Err(error) => {
            return Err(CatalogError::Parse {
                source_name: source_name.to_owned(),
                message: error.to_string(),
            });
        }
    };
    for release in &file.releases {
        if let Err(message) = validate(release) {
            return Err(CatalogError::Invalid {
                source_name: source_name.to_owned(),
                kind: release.kind,
                version: release.version.clone(),
                message,
            });
        }
    }
    Ok(file)
}

/// Returns the year a PHP series stopped getting security fixes, for "end of life since 2018",
/// from the built-in tables.
///
/// * `series` - such as "5.6" or "7.4".
/// * `today` - today's date, "YYYY-MM-DD".
///
/// Returns the year, or `None` for a series that is still supported or unknown.
pub fn php_end_of_life_year(series: &str, today: &str) -> Option<u32> {
    let last_day = lifecycle::last_day(ComponentKind::Php, series)?;
    if !lifecycle::is_past(today, last_day) {
        return None;
    }
    last_day.get(..4)?.parse().ok()
}

/// Checks the rules every release must follow before anything is downloaded.
///
/// * `release` - the release to check.
///
/// Returns a message describing the first problem found.
pub fn validate(release: &Release) -> Result<(), String> {
    // The version becomes a folder name, so it must not be able to leave `bin\<kind>`.
    if !is_safe_name(&release.version) {
        return Err("the version may only contain letters, digits, '.', '-' and '_'".to_owned());
    }
    if release.urls.is_empty() {
        return Err("no download address".to_owned());
    }
    for url in &release.urls {
        if !url.starts_with("https://") {
            return Err(format!("{url} is not an HTTPS address"));
        }
    }
    if let Some(sha256) = &release.sha256 {
        let is_hex = sha256.len() == 64
            && sha256
                .chars()
                .all(|character| character.is_ascii_hexdigit());
        if !is_hex || sha256.to_ascii_lowercase() != *sha256 {
            return Err("sha256 must be 64 lowercase hex characters".to_owned());
        }
    }
    if let Some(sha1) = &release.sha1 {
        let is_hex =
            sha1.len() == 40 && sha1.chars().all(|character| character.is_ascii_hexdigit());
        if !is_hex || sha1.to_ascii_lowercase() != *sha1 {
            return Err("sha1 must be 40 lowercase hex characters".to_owned());
        }
    }
    if let Some(root) = &release.root
        && !is_safe_name(root)
    {
        return Err(format!("root {root:?} must be one plain folder name"));
    }
    for path in &release.skip {
        if !is_skip_path(path) {
            return Err(format!(
                "skip {path:?} must be a path inside the build, such as \"doc\" or \"bin/*.pdb\""
            ));
        }
    }
    match release.archive {
        ArchiveKind::Zip | ArchiveKind::TarBz2 => {}
        ArchiveKind::File => match &release.file_name {
            Some(name) if is_safe_name(name) => {}
            Some(name) => return Err(format!("file_name {name:?} must be one plain file name")),
            None => return Err("a single-file download needs file_name".to_owned()),
        },
    }
    Ok(())
}

/// Returns `true` for a non-empty name made only of letters, digits, '.', '-' and '_' that
/// is not "." or "..".
pub(crate) fn is_safe_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    name.chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_'))
}

/// Returns `true` for a non-empty folder name that is not "." or ".." and holds no path
/// separator, drive colon or wildcard. Spaces are allowed ("pgAdmin 4").
fn is_plain_folder_name(name: &str) -> bool {
    if name.trim().is_empty() || name == "." || name == ".." {
        return false;
    }
    !name.contains(['/', '\\', ':', '*'])
}

/// Returns `true` for a path that can only point inside a build: plain names joined by `/`,
/// where the last name may hold one `*` that stands for any text ("bin/*.pdb",
/// "libexec/rustc_driver-*.dll").
///
/// * `path` - an entry of [`Release::skip`].
fn is_skip_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let last = parts.len() - 1;
    for (index, part) in parts.iter().enumerate() {
        if index == last && part.matches('*').count() == 1 {
            let without_star = part.replace('*', "");
            if without_star.is_empty() || without_star == "." {
                return false;
            }
            if !is_plain_folder_name(&without_star) {
                return false;
            }
            continue;
        }
        if !is_plain_folder_name(part) {
            return false;
        }
    }
    true
}

/// Compares two version strings part by part ("8.4.10" is newer than "8.4.9"). Parts are
/// split on '.' and '-'; numeric parts compare as numbers, others as text.
///
/// * `first` - a version.
/// * `second` - another version.
///
/// Returns how `first` compares to `second`.
pub fn compare_versions(first: &str, second: &str) -> Ordering {
    let first_parts: Vec<&str> = first.split(['.', '-']).collect();
    let second_parts: Vec<&str> = second.split(['.', '-']).collect();
    let count = first_parts.len().max(second_parts.len());
    for index in 0..count {
        let left = first_parts.get(index).copied().unwrap_or("0");
        let right = second_parts.get(index).copied().unwrap_or("0");
        let order = match (left.parse::<u64>(), right.parse::<u64>()) {
            (Ok(left_number), Ok(right_number)) => left_number.cmp(&right_number),
            _ => left.cmp(right),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_is_found_by_its_folder_or_its_name() {
        assert_eq!(ComponentKind::from_word("php"), Some(ComponentKind::Php));
        assert_eq!(
            ComponentKind::from_word("Node.js"),
            Some(ComponentKind::Node)
        );
        assert_eq!(ComponentKind::from_word("NODE"), Some(ComponentKind::Node));
        assert_eq!(
            ComponentKind::from_word("mariadb"),
            Some(ComponentKind::Mariadb)
        );
        assert_eq!(
            ComponentKind::from_word("PostgreSQL"),
            Some(ComponentKind::Postgresql)
        );
        for kind in ComponentKind::ALL {
            assert_eq!(ComponentKind::from_word(kind.folder_name()), Some(kind));
            assert_eq!(ComponentKind::from_word(kind.display_name()), Some(kind));
        }
        assert_eq!(ComponentKind::from_word("caddy"), None);
    }

    fn release(kind: ComponentKind, version: &str) -> Release {
        Release {
            kind,
            version: version.to_owned(),
            build: String::new(),
            urls: vec![format!("https://example.org/{version}.zip")],
            sha256: Some("a".repeat(64)),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Default::default(),
            size: None,
            archive: ArchiveKind::Zip,
            root: None,
            skip: Vec::new(),
            file_name: None,
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        }
    }

    #[test]
    fn the_built_in_catalog_is_valid_and_has_every_component() {
        let catalog = Catalog::built_in().unwrap();
        for kind in ComponentKind::ALL {
            assert!(
                !catalog.releases(kind).is_empty(),
                "no {kind} in the catalog"
            );
        }
        for release in catalog.all() {
            assert!(
                release.sha256.is_some(),
                "{} {} has no SHA-256",
                release.kind,
                release.version
            );
        }
    }

    #[test]
    fn the_built_in_catalog_has_every_node_major_from_10() {
        let catalog = Catalog::built_in().unwrap();
        let node = catalog.releases(ComponentKind::Node);
        for major in 10..=26 {
            let prefix = format!("{major}.");
            let found: Vec<&&Release> = node
                .iter()
                .filter(|release| release.version.starts_with(&prefix))
                .collect();
            assert_eq!(found.len(), 1, "Node.js {major}");
        }
        for release in &node {
            let major: u32 = release.version.split('.').next().unwrap().parse().unwrap();
            let listed = matches!(major, 22 | 24 | 26);
            assert_eq!(release.archived, !listed, "Node.js {}", release.version);
            assert_eq!(
                release.is_end_of_life("2026-12-04"),
                !listed,
                "Node.js {}",
                release.version
            );
        }
    }

    /// Bun from 1.1, only the newest Composer 2.x, the maintained MariaDB series and the
    /// end-of-life LTS series from 10.6: one release per line, the older lines archived
    /// (design updates AD).
    #[test]
    fn the_built_in_catalog_has_the_older_lines_of_bun_composer_and_mariadb() {
        let catalog = Catalog::built_in().unwrap();
        let lines = |kind: ComponentKind| -> Vec<String> {
            let mut found: Vec<String> = Vec::new();
            for release in catalog.releases(kind) {
                if !release.archived {
                    continue;
                }
                let line = crate::builds::series(&release.version);
                assert!(!found.contains(&line), "{kind} {line} twice");
                found.push(line);
            }
            found
        };
        assert_eq!(lines(ComponentKind::Bun), vec!["1.3", "1.2", "1.1"]);
        assert!(lines(ComponentKind::Composer).is_empty());
        let composer = catalog.releases(ComponentKind::Composer);
        assert_eq!(composer.len(), 1);
        assert!(composer[0].version.starts_with("2."));
        assert_eq!(lines(ComponentKind::Mariadb), vec!["10.6"]);
        for release in catalog.releases(ComponentKind::Mariadb) {
            assert_eq!(
                release.archived, release.end_of_life_mark,
                "MariaDB {}",
                release.version
            );
            assert!(
                !release.is_end_of_life("2026-12-04") || release.lts,
                "MariaDB {}: only LTS series stay after their end of life",
                release.version
            );
        }
        let listed_bun = catalog
            .releases(ComponentKind::Bun)
            .iter()
            .filter(|release| !release.archived)
            .count();
        assert_eq!(listed_bun, 3);
    }

    /// Every MongoDB series of current.json once, the end-of-life ones archived, each leaving
    /// out what PenDevo does not run; one MongoDB Shell and one Database Tools release, the
    /// newest, which PenDevo installs itself (milestone 17).
    #[test]
    fn the_built_in_catalog_has_every_mongodb_series_and_the_newest_helpers() {
        let catalog = Catalog::built_in().unwrap();
        let mut series: Vec<String> = Vec::new();
        for release in catalog.releases(ComponentKind::Mongodb) {
            let line = crate::builds::series(&release.version);
            assert!(!series.contains(&line), "MongoDB {line} twice");
            series.push(line);
            assert_eq!(
                release.is_archived("2026-12-04"),
                release.is_end_of_life("2026-12-04"),
                "{}",
                release.version
            );
            assert!(
                release.last_day_of_support().is_some(),
                "MongoDB {} has a last day of support",
                release.version
            );
            assert_eq!(release.skip, refresh::mongodb_skip(), "{}", release.version);
            assert!(release.urls[0].starts_with("https://fastdl.mongodb.org/windows/"));
        }
        assert_eq!(
            series,
            vec!["9.0", "8.3", "8.2", "8.0", "7.0", "6.0", "5.0", "4.4"]
        );
        assert_eq!(catalog.releases(ComponentKind::Mongosh).len(), 1);
        assert_eq!(catalog.releases(ComponentKind::MongodbTools).len(), 1);
    }

    #[test]
    fn the_built_in_catalog_has_only_the_newest_git() {
        let catalog = Catalog::built_in().unwrap();
        let git = catalog.releases(ComponentKind::Git);
        assert_eq!(git.len(), 1);
        let newest = git[0];
        assert_eq!(newest.archive, ArchiveKind::TarBz2);
        assert_eq!(newest.skip, refresh::git_skip());
        assert!(!newest.end_of_life_mark && !newest.archived);
        assert!(newest.urls[0].ends_with(&format!("/Git-{}-64-bit.tar.bz2", newest.version)));
    }

    #[test]
    fn the_built_in_catalog_has_only_the_newest_meilisearch() {
        let catalog = Catalog::built_in().unwrap();
        let meilisearch = catalog.releases(ComponentKind::Meilisearch);
        assert_eq!(meilisearch.len(), 1);
        let newest = meilisearch[0];
        assert_eq!(newest.archive, ArchiveKind::File);
        assert_eq!(newest.file_name.as_deref(), Some("meilisearch.exe"));
        assert!(newest.sha256.is_some());
        assert!(!newest.end_of_life_mark && !newest.archived);
        assert!(newest.urls[0].ends_with(&format!(
            "/v{}/meilisearch-windows-amd64.exe",
            newest.version
        )));
        assert_eq!(validate(newest), Ok(()));
    }

    #[test]
    fn the_milestone_components_are_in_the_built_in_catalog() {
        let catalog = Catalog::built_in().unwrap();
        assert!(catalog.releases(ComponentKind::Php).len() >= 6);
        assert!(
            catalog
                .releases(ComponentKind::Mysql)
                .iter()
                .any(|release| release.version.starts_with("8.4."))
        );
        assert!(
            catalog
                .releases(ComponentKind::Mysql)
                .iter()
                .any(|release| release.version.starts_with("8.0."))
        );
        assert_eq!(
            catalog.releases(ComponentKind::Apache)[0].root.as_deref(),
            Some("Apache24")
        );
    }

    #[test]
    fn the_x86_and_x64_builds_of_one_version_are_both_kept() {
        let mut catalog = Catalog::default();
        let mut x86 = release(ComponentKind::Php, "5.6.40");
        x86.arch = crate::builds::Arch::X86;
        let x64 = release(ComponentKind::Php, "5.6.40");
        catalog.merge(vec![x86, x64]);
        assert_eq!(catalog.releases(ComponentKind::Php).len(), 2);
        let found = catalog
            .find_build(ComponentKind::Php, "5.6.40", crate::builds::Arch::X86)
            .unwrap();
        assert_eq!(found.arch, crate::builds::Arch::X86);
        assert!(
            catalog
                .find_build(ComponentKind::Node, "5.6.40", crate::builds::Arch::X86)
                .is_none()
        );
        assert_eq!(php_end_of_life_year("5.6", "2026-12-04"), Some(2018));
        assert_eq!(php_end_of_life_year("8.4", "2026-12-04"), None);
        assert_eq!(php_end_of_life_year("8.2", "2026-12-31"), None);
        assert_eq!(php_end_of_life_year("8.2", "2027-01-01"), Some(2026));
    }

    #[test]
    fn skipped_paths_stay_inside_the_build() {
        let mut entry = release(ComponentKind::Postgresql, "18.7");
        entry.skip = vec![
            "pgAdmin 4".to_owned(),
            "doc".to_owned(),
            "bin/mongos.exe".to_owned(),
            "bin/*.pdb".to_owned(),
            "ucrt64/libexec/git-core/rustc_driver-*.dll".to_owned(),
        ];
        assert_eq!(validate(&entry), Ok(()));
        for bad in [
            "..",
            "",
            "bin/../..",
            "C:\\Windows",
            "a\\b",
            "/bin",
            "bin/",
            "bin/*",
            "*/mongod.pdb",
            "bin/*.p*b",
            "bin/*.",
        ] {
            entry.skip = vec![bad.to_owned()];
            assert!(validate(&entry).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(compare_versions("8.4.10", "8.4.9"), Ordering::Greater);
        assert_eq!(compare_versions("8.4", "8.4.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.30.8", "1.31.10"), Ordering::Less);
        assert_eq!(
            compare_versions("2026-11-05", "2026-10-20"),
            Ordering::Greater
        );
    }

    #[test]
    fn releases_are_listed_newest_first() {
        let mut catalog = Catalog::default();
        catalog.merge(vec![
            release(ComponentKind::Php, "8.3.9"),
            release(ComponentKind::Php, "8.3.10"),
            release(ComponentKind::Nginx, "1.30.8"),
        ]);
        let versions: Vec<&str> = catalog
            .releases(ComponentKind::Php)
            .iter()
            .map(|release| release.version.as_str())
            .collect();
        assert_eq!(versions, vec!["8.3.10", "8.3.9"]);
    }

    #[test]
    fn a_later_layer_replaces_the_same_version() {
        let mut catalog = Catalog::default();
        catalog.merge(vec![release(ComponentKind::Php, "8.3.10")]);
        let mut changed = release(ComponentKind::Php, "8.3.10");
        changed.build = "from extra".to_owned();
        catalog.merge(vec![changed]);
        assert_eq!(catalog.releases(ComponentKind::Php).len(), 1);
        assert_eq!(
            catalog.find(ComponentKind::Php, "8.3.10").unwrap().build,
            "from extra"
        );
    }

    #[test]
    fn unsafe_entries_are_rejected() {
        let mut plain_http = release(ComponentKind::Php, "8.3.10");
        plain_http.urls = vec!["http://example.org/php.zip".to_owned()];
        assert!(validate(&plain_http).unwrap_err().contains("HTTPS"));

        let escaping = release(ComponentKind::Php, "..");
        assert!(validate(&escaping).is_err());
        let with_slash = release(ComponentKind::Php, "8.3/../../x");
        assert!(validate(&with_slash).is_err());

        let mut bad_hash = release(ComponentKind::Php, "8.3.10");
        bad_hash.sha256 = Some("ABC".to_owned());
        assert!(validate(&bad_hash).is_err());

        let mut single_file = release(ComponentKind::Composer, "2.11.3");
        single_file.archive = ArchiveKind::File;
        assert!(validate(&single_file).is_err(), "file_name is required");
        single_file.file_name = Some("..\\evil.exe".to_owned());
        assert!(validate(&single_file).is_err());
    }

    #[test]
    fn the_extra_file_adds_versions_and_a_broken_one_is_named() {
        let folder = std::env::temp_dir().join(format!("pendevo-catalog-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let extra = r#"{"schema": 1, "releases": [{"kind": "nginx", "version": "1.99.1",
            "urls": ["https://nginx.org/download/nginx-1.99.1.zip"]}]}"#;
        std::fs::write(folder.join(EXTRA_FILE), extra).unwrap();
        let catalog = Catalog::load(&folder).unwrap();
        assert!(catalog.find(ComponentKind::Nginx, "1.99.1").is_some());

        std::fs::write(folder.join(EXTRA_FILE), "{ not json").unwrap();
        let error = Catalog::load(&folder).unwrap_err().to_string();
        assert!(error.contains(EXTRA_FILE), "{error}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A cache saved before the last days of support were kept still loads: its fixed marks
    /// stay, and PHP, Node.js and MongoDB releases get their date from the built-in tables, so
    /// PHP 8.2, saved as supported, is end of life once the clock passes 2026-12-31.
    #[test]
    fn an_old_cache_loads_and_its_marks_follow_the_clock() {
        let folder = std::env::temp_dir().join(format!("pendevo-cache-old-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let old = r#"{"schema": 1, "checked_at": 1796083200, "releases": [
            {"kind": "php", "version": "8.2.36", "build": "NTS x64 VS16",
             "urls": ["https://windows.php.net/downloads/releases/php-8.2.36-nts-Win32-vs16-x64.zip"],
             "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
             "archive": "zip", "lts": false, "end_of_life": false},
            {"kind": "mongodb", "version": "6.0.30", "build": "windows x86_64",
             "urls": ["https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-6.0.30.zip"],
             "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
             "archive": "zip", "lts": false, "end_of_life": true, "archived": true}
        ]}"#;
        std::fs::write(folder.join(CACHE_FILE), old).unwrap();
        let catalog = Catalog::load(&folder).unwrap();
        let php = catalog.find(ComponentKind::Php, "8.2.36").unwrap();
        assert_eq!(php.support_until, None);
        assert_eq!(php.last_day_of_support(), Some("2026-12-31"));
        assert!(!php.is_end_of_life("2026-12-31"));
        assert!(php.is_end_of_life("2027-01-01"));
        let mongodb = catalog.find(ComponentKind::Mongodb, "6.0.30").unwrap();
        assert!(mongodb.end_of_life_mark);
        assert!(mongodb.is_end_of_life("2025-01-01"), "a fixed mark stays");
        assert!(mongodb.is_archived("2025-01-01"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_cache_round_trips() {
        let folder = std::env::temp_dir().join(format!("pendevo-cache-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        save_cache(
            &folder,
            &[release(ComponentKind::Bun, "9.9.9")],
            Some(1_800_000_000),
        )
        .unwrap();
        let catalog = Catalog::load(&folder).unwrap();
        assert!(catalog.find(ComponentKind::Bun, "9.9.9").is_some());
        assert_eq!(catalog.checked_at(), Some(1_800_000_000));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn cached_entries_of_components_no_refresh_reads_are_ignored() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-cache-stale-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let built_in = Catalog::built_in().unwrap();
        let nginx = built_in.releases(ComponentKind::Nginx)[0].clone();
        let mut stale = nginx.clone();
        stale.build = "stale copy".to_owned();
        save_cache(
            &folder,
            &[stale, release(ComponentKind::Mysql, "9.9.1")],
            Some(1),
        )
        .unwrap();
        let catalog = Catalog::load(&folder).unwrap();
        assert_eq!(
            catalog
                .find(ComponentKind::Nginx, &nginx.version)
                .unwrap()
                .build,
            nginx.build,
            "the built-in entry wins over a stale cached one"
        );
        assert!(catalog.find(ComponentKind::Mysql, "9.9.1").is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_cache_keeps_what_the_refresh_found_and_the_sources_it_did_not_read() {
        let found = vec![release(ComponentKind::Php, "8.5.2")];
        let cached = vec![
            release(ComponentKind::Php, "8.5.1"),
            release(ComponentKind::Bun, "1.3.1"),
            release(ComponentKind::Nginx, "1.30.8"),
        ];
        // PHP was read; Bun failed; Nginx is never refreshed.
        let saved = cache_after_refresh(found, &[ComponentKind::Php], cached);
        let names: Vec<(ComponentKind, &str)> = saved
            .iter()
            .map(|release| (release.kind, release.version.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![(ComponentKind::Php, "8.5.2"), (ComponentKind::Bun, "1.3.1")]
        );
    }
}
