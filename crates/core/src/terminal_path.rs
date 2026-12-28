//! Terminal PATH (roadmap milestone 21): the builds the user's own terminals find outside
//! PenDevo.
//!
//! `<data>\path\` holds one folder per slot. Each one is a directory junction to the chosen
//! build (its `bin` folder for MySQL, MariaDB and PostgreSQL, `cmd` for Git), so switching a
//! version only points the junction somewhere else and the user's PATH is written once. Git
//! has a second junction, `bin`, that is not on PATH. Composer is a `composer.cmd` shim in
//! `<data>\path\shims` that runs on the PHP of the PHP slot.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::builds::manifest::read_manifest;
use crate::catalog::ComponentKind;
use crate::path_variable;
use crate::paths::Paths;
use crate::platform::windows::PathValue;
use crate::services::names_in;
use crate::services::php_cgi::{ca_lines, extension_lines};
use crate::settings::PhpSettings;

/// The first line of a `php.ini` PenDevo writes for terminals. A `php.ini` without it is the
/// user's own and is never overwritten.
pub const PHP_INI_MARK: &str = "; PenDevo: php.ini for terminals outside PenDevo (Terminal PATH).";

/// The name of the shims folder inside `<data>\path`.
const SHIMS_FOLDER: &str = "shims";

/// Claude Code looks for Git Bash at `..\bin\bash.exe` from the folder of the `git.exe` on
/// PATH, so this junction sits beside the `git` one. It stays off PATH: its `sh.exe` changes
/// how some build tools run.
const GIT_BASH_LINK: &str = "bin";

/// One row of the Terminal PATH page: a group of commands that comes from one build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathSlot {
    Php,
    Composer,
    Node,
    Bun,
    /// MySQL or MariaDB: both have `mysql`, so they share one slot.
    Mysql,
    Postgresql,
    Redis,
    Cloudflared,
    /// Git for Windows: its `cmd` folder, the one the official installer puts on PATH. It has
    /// `git`, `gitk`, `git-gui` and `scalar` without the Unix tools of `usr\bin`, which
    /// would hide Windows' own `find`, `sort` and others. Git Bash is not on PATH: Windows'
    /// own `bash.exe` (WSL) is on the system PATH, which comes first anyway.
    Git,
}

impl PathSlot {
    /// Every slot, in the order of the page.
    pub const ALL: [PathSlot; 9] = [
        PathSlot::Php,
        PathSlot::Composer,
        PathSlot::Node,
        PathSlot::Bun,
        PathSlot::Mysql,
        PathSlot::Postgresql,
        PathSlot::Redis,
        PathSlot::Cloudflared,
        PathSlot::Git,
    ];

    /// Returns the name shown on the page.
    pub fn label(self) -> &'static str {
        match self {
            PathSlot::Php => "PHP",
            PathSlot::Composer => "Composer",
            PathSlot::Node => "Node.js",
            PathSlot::Bun => "Bun",
            PathSlot::Mysql => "MySQL or MariaDB",
            PathSlot::Postgresql => "PostgreSQL",
            PathSlot::Redis => "Redis",
            PathSlot::Cloudflared => "cloudflared",
            PathSlot::Git => "Git",
        }
    }

    /// Returns the components whose builds the slot can use.
    pub fn kinds(self) -> &'static [ComponentKind] {
        match self {
            PathSlot::Php => &[ComponentKind::Php],
            PathSlot::Composer => &[ComponentKind::Composer],
            PathSlot::Node => &[ComponentKind::Node],
            PathSlot::Bun => &[ComponentKind::Bun],
            PathSlot::Mysql => &[ComponentKind::Mysql, ComponentKind::Mariadb],
            PathSlot::Postgresql => &[ComponentKind::Postgresql],
            PathSlot::Redis => &[ComponentKind::Redis],
            PathSlot::Cloudflared => &[ComponentKind::Cloudflared],
            PathSlot::Git => &[ComponentKind::Git],
        }
    }

    /// Returns the slot a component's builds go into, if any.
    ///
    /// * `kind` - the component.
    pub fn of_kind(kind: ComponentKind) -> Option<PathSlot> {
        PathSlot::ALL
            .into_iter()
            .find(|slot| slot.kinds().contains(&kind))
    }

    /// Returns the commands the slot gives, as typed in a terminal. The first one is the one
    /// PenDevo looks for on PATH to tell which folder wins.
    pub fn commands(self) -> &'static [&'static str] {
        match self {
            PathSlot::Php => &["php"],
            PathSlot::Composer => &["composer"],
            PathSlot::Node => &["node", "npm", "npx", "corepack"],
            PathSlot::Bun => &["bun", "bunx"],
            PathSlot::Mysql => &["mysql", "mysqldump", "mysqladmin"],
            PathSlot::Postgresql => &["psql", "pg_dump", "pg_restore"],
            PathSlot::Redis => &["redis-cli"],
            PathSlot::Cloudflared => &["cloudflared"],
            PathSlot::Git => &["git", "gitk", "git-gui", "scalar"],
        }
    }

    /// Returns the commands a build in the slot gives: [`commands`](Self::commands) without
    /// `corepack` for a Node.js build that does not have it (before 14.19 and 16.9, and from
    /// 25 on).
    ///
    /// * `corepack` - the build has `corepack.cmd`.
    pub fn commands_of(self, corepack: bool) -> Vec<&'static str> {
        self.commands()
            .iter()
            .copied()
            .filter(|command| corepack || *command != "corepack")
            .collect()
    }

    /// Returns the name of the slot's junction in `<data>\path`, or `None` for Composer,
    /// which is a shim.
    fn link_name(self) -> Option<&'static str> {
        match self {
            PathSlot::Php => Some("php"),
            PathSlot::Composer => None,
            PathSlot::Node => Some("node"),
            PathSlot::Bun => Some("bun"),
            PathSlot::Mysql => Some("mysql"),
            PathSlot::Postgresql => Some("postgresql"),
            PathSlot::Redis => Some("redis"),
            PathSlot::Cloudflared => Some("cloudflared"),
            PathSlot::Git => Some("git"),
        }
    }

    /// Returns the folder of a build that holds the slot's programs.
    ///
    /// * `build` - the build folder.
    pub fn programs_folder(self, build: &Path) -> PathBuf {
        match self {
            PathSlot::Mysql | PathSlot::Postgresql => build.join("bin"),
            PathSlot::Git => build.join("cmd"),
            _ => build.to_path_buf(),
        }
    }
}

/// Something in `<data>\path` could not be changed.
#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("could not {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{0} is a real folder, not a link PenDevo made; move it away and try again")]
    NotALink(PathBuf),
}

/// What happened to the `php.ini` next to the PHP slot's `php.exe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhpIni {
    /// PenDevo wrote its terminal `php.ini`.
    Written,
    /// The build has a `php.ini` PenDevo did not write; it was left alone.
    OwnFileKept,
}

/// Returns the folders PenDevo adds to the user's PATH, in order: the slot folders, then the
/// folder of the `pendevo` command (roadmap 22.4). They are the same whatever the slots point
/// at; a slot set to None leaves its folder missing, which Windows skips.
///
/// * `paths` - the app folders.
pub fn path_entries(paths: &Paths) -> Vec<PathBuf> {
    let root = paths.terminal_path();
    let mut entries = vec![root.join(SHIMS_FOLDER)];
    for slot in PathSlot::ALL {
        let Some(name) = slot.link_name() else {
            continue;
        };
        entries.push(root.join(name));
        if slot == PathSlot::Node {
            // Global npm packages of the chosen version (see `write_npmrc`).
            entries.push(root.join(name).join("global"));
        }
    }
    entries.push(crate::pendevo_command::folder(paths));
    entries
}

/// Works out the new user PATH: PenDevo's folders at its front while a slot is set, and
/// none of them when every slot is None.
///
/// * `current` - the user PATH now, if there is one.
/// * `entries` - PenDevo's folders, from [`path_entries`].
/// * `any_slot_set` - whether a slot points at a build.
///
/// Returns the value to write, or `None` when the current one is already right. An empty
/// text means the value is to be deleted.
pub fn user_path_change(
    current: Option<&PathValue>,
    entries: &[String],
    any_slot_set: bool,
) -> Option<PathValue> {
    let text = current.map(|value| value.text.as_str()).unwrap_or_default();
    let expandable = current.is_none_or(|value| value.expandable);
    let new_text = if any_slot_set {
        if path_variable::starts_with_entries(text, entries) {
            return None;
        }
        path_variable::with_entries_first(text, entries)
    } else {
        let without = path_variable::without_entries(text, entries);
        if path_variable::split(&without) == path_variable::split(text) {
            return None;
        }
        without
    };
    Some(PathValue {
        text: new_text,
        expandable,
    })
}

/// Works out the user PATH after the PenDevo folder was moved (design updates BI.4): entries
/// of PenDevo's folders at another place (`<old root>\data\path\<one of PenDevo's names>`)
/// whose `data\path` folder no longer exists are replaced by the current entries, where the
/// first of them was. Entries of a PenDevo folder that still exists (another copy) and every
/// other entry stay as they are.
///
/// * `current` - the user PATH now.
/// * `root` - the current `<data>\path`.
/// * `entries` - the current entries, from [`path_entries`]; all of them are below `root`.
/// * `exists` - tells whether a folder exists.
///
/// Returns the value to write, or `None` when no entry of a moved folder is on PATH.
pub fn moved_folder_change(
    current: &PathValue,
    root: &Path,
    entries: &[PathBuf],
    exists: impl Fn(&Path) -> bool,
) -> Option<PathValue> {
    // PenDevo's own names below `data\path`, such as `php` and `node\global`.
    let tails: Vec<String> = entries
        .iter()
        .filter_map(|entry| entry.strip_prefix(root).ok())
        .map(|tail| tail.to_string_lossy().to_ascii_lowercase())
        .collect();
    let is_moved = |entry: &str| -> bool {
        let trimmed = entry.trim_end_matches(['\\', '/']).replace('/', "\\");
        let lower = trimmed.to_ascii_lowercase();
        if entries
            .iter()
            .any(|own| path_variable::same_folder(&own.to_string_lossy(), &trimmed))
        {
            return false;
        }
        tails.iter().any(|tail| {
            let ending = format!("\\data\\path\\{tail}");
            if !lower.ends_with(&ending) {
                return false;
            }
            // `<old root>\data\path`: the entry without its own name.
            let cut = trimmed.len() - (tail.len() + 1);
            !exists(Path::new(&trimmed[..cut]))
        })
    };
    let folders = path_variable::split(&current.text);
    if !folders.iter().any(|folder| is_moved(folder)) {
        return None;
    }
    let mut result: Vec<String> = Vec::new();
    let mut placed = false;
    for folder in &folders {
        if is_moved(folder) {
            if !placed {
                for entry in entries {
                    let text = entry.display().to_string();
                    let elsewhere = folders
                        .iter()
                        .any(|other| path_variable::same_folder(other, &text));
                    if !elsewhere {
                        result.push(text);
                    }
                }
                placed = true;
            }
            continue;
        }
        result.push(folder.clone());
    }
    Some(PathValue {
        text: result.join(";"),
        expandable: current.expandable,
    })
}

/// Returns the folder where a terminal finds the slot's programs: the junction, or the shims
/// folder for Composer.
///
/// * `paths` - the app folders.
/// * `slot` - the slot.
pub fn slot_folder(paths: &Paths, slot: PathSlot) -> PathBuf {
    match slot.link_name() {
        Some(name) => paths.terminal_path().join(name),
        None => paths.terminal_path().join(SHIMS_FOLDER),
    }
}

/// Points a slot at a build, or at nothing.
///
/// * `paths` - the app folders.
/// * `slot` - the slot.
/// * `build` - the build folder, or `None` to take the slot's commands away.
/// * `php` - the PHP defaults, for the terminal `php.ini`.
///
/// Returns what happened to the `php.ini` (PHP slot with a build only), or why the folder
/// could not be changed.
pub fn point_slot(
    paths: &Paths,
    slot: PathSlot,
    build: Option<&Path>,
    php: &PhpSettings,
) -> Result<Option<PhpIni>, PathError> {
    let root = paths.terminal_path();
    create_folder(&root)?;
    let Some(name) = slot.link_name() else {
        let shim = root.join(SHIMS_FOLDER).join("composer.cmd");
        return match build {
            Some(folder) => {
                create_folder(&root.join(SHIMS_FOLDER))?;
                let text = composer_shim(&folder.join("composer.phar"));
                write_file(&shim, &text)?;
                Ok(None)
            }
            None => {
                remove_file(&shim)?;
                Ok(None)
            }
        };
    };
    let link = root.join(name);
    let bash_link = root.join(GIT_BASH_LINK);
    if slot == PathSlot::Git {
        remove_link(&bash_link)?;
    }
    remove_link(&link)?;
    let Some(folder) = build else {
        return Ok(None);
    };
    make_link(&link, &slot.programs_folder(folder))?;
    match slot {
        PathSlot::Git => {
            make_link(&bash_link, &folder.join("bin"))?;
            Ok(None)
        }
        PathSlot::Php => write_php_ini(paths, folder, php).map(Some),
        PathSlot::Node => {
            write_npmrc(folder)?;
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// Returns the folder a slot's junction points at now, or `None` when it is not set.
///
/// * `paths` - the app folders.
/// * `slot` - a slot with a junction (every slot but Composer).
pub fn link_target(paths: &Paths, slot: PathSlot) -> Option<PathBuf> {
    target_of(&paths.terminal_path().join(slot.link_name()?))
}

/// Tells whether everything [`point_slot`] makes for a slot is there and leads to the build.
///
/// * `paths` - the app folders.
/// * `slot` - the slot.
/// * `build` - the build folder the slot is set to.
pub fn is_in_step(paths: &Paths, slot: PathSlot, build: &Path) -> bool {
    let Some(name) = slot.link_name() else {
        return slot_folder(paths, slot).join("composer.cmd").is_file();
    };
    let root = paths.terminal_path();
    let bash_in_step =
        slot != PathSlot::Git || points_at(&root.join(GIT_BASH_LINK), &build.join("bin"));
    bash_in_step && points_at(&root.join(name), &slot.programs_folder(build))
}

fn points_at(link: &Path, folder: &Path) -> bool {
    target_of(link).is_some_and(|target| {
        path_variable::same_folder(&target.to_string_lossy(), &folder.to_string_lossy())
    })
}

fn target_of(link: &Path) -> Option<PathBuf> {
    let target = std::fs::read_link(link).ok()?;
    let text = target.to_string_lossy();
    match text.strip_prefix("\\\\?\\") {
        Some(plain) => Some(PathBuf::from(plain)),
        None => Some(target),
    }
}

/// Returns the text of the Composer shim.
///
/// * `composer_phar` - the chosen `composer.phar`.
pub fn composer_shim(composer_phar: &Path) -> String {
    format!(
        "@echo off\r\nrem PenDevo: Composer for terminals outside PenDevo (Terminal PATH).\r\n\"%~dp0..\\php\\php.exe\" \"{}\" %*\r\n",
        composer_phar.display()
    )
}

/// Returns the `php.ini` for terminals: the default extensions, the CA bundle, no memory
/// limit (Composer needs a lot) and the time zone of the PHP defaults.
///
/// * `php_dir` - the PHP build folder.
/// * `php_version` - its version, which decides how extension lines name a DLL.
/// * `extensions` - extension names found as `ext\php_<name>.dll`.
/// * `ca_bundle` - the CA bundle file, when installed.
/// * `php` - the PHP defaults.
pub fn cli_php_ini(
    php_dir: &Path,
    php_version: &str,
    extensions: &[String],
    ca_bundle: Option<&Path>,
    php: &PhpSettings,
) -> String {
    let lines = extension_lines(extensions, php_version, &std::collections::BTreeMap::new());
    format!(
        "{PHP_INI_MARK}\r\n\
         ; PenDevo writes it again each time this PHP is picked on the Terminal PATH page.\r\n\
         ; Projects never read it: every project has its own php.ini. To keep your own settings,\r\n\
         ; delete the first line; PenDevo then leaves the file alone.\r\n\
         \r\n\
         [PHP]\r\n\
         memory_limit = -1\r\n\
         display_errors = On\r\n\
         error_reporting = E_ALL\r\n\
         extension_dir = \"{ext}\"\r\n\
         \r\n\
         {extensions}\r\n\
         \r\n\
         [Date]\r\n\
         date.timezone = {timezone}\r\n\
         \r\n\
         {ca}\r\n",
        ext = php_dir.join("ext").display(),
        extensions = lines.replace('\n', "\r\n"),
        timezone = php.date_timezone,
        ca = ca_lines(ca_bundle).replace('\n', "\r\n"),
    )
}

/// Writes the terminal `php.ini` next to `php.exe`, unless the build has a `php.ini`
/// PenDevo did not write.
///
/// * `paths` - the app folders.
/// * `php_dir` - the PHP build folder.
/// * `php` - the PHP defaults.
fn write_php_ini(paths: &Paths, php_dir: &Path, php: &PhpSettings) -> Result<PhpIni, PathError> {
    let file = php_dir.join("php.ini");
    if let Ok(text) = std::fs::read_to_string(&file)
        && !text.starts_with(PHP_INI_MARK)
    {
        return Ok(PhpIni::OwnFileKept);
    }
    write_file(&file, &cli_php_ini_for(paths, php_dir, php))?;
    Ok(PhpIni::Written)
}

/// Returns the terminal `php.ini` of a PHP build, with its extensions and the CA bundle
/// PenDevo has; `pendevo php` outside a project uses it too (roadmap 22.8).
///
/// * `paths` - the app folders.
/// * `php_dir` - the PHP build folder.
/// * `php` - the PHP defaults.
pub fn cli_php_ini_for(paths: &Paths, php_dir: &Path, php: &PhpSettings) -> String {
    let version = read_manifest(php_dir)
        .map(|manifest| manifest.version)
        .unwrap_or_default();
    let extensions = names_in(&php_dir.join("ext"), "php_", ".dll");
    let bundle = crate::builds::resolve::newest_build(&paths.bin(), ComponentKind::CaBundle)
        .map(|build| build.folder.join("cacert.pem"));
    let ca_bundle = crate::certs::php_trust_file(paths, bundle.as_deref());
    cli_php_ini(php_dir, &version, &extensions, ca_bundle.as_deref(), php)
}

/// Sends global npm packages of a Node.js build to its own `global` folder, as in projects,
/// through npm's built-in config file. An existing file is left alone.
///
/// * `node_dir` - the Node.js build folder.
fn write_npmrc(node_dir: &Path) -> Result<(), PathError> {
    let global = node_dir.join("global");
    create_folder(&global)?;
    let npm = node_dir.join("node_modules").join("npm");
    let file = npm.join("npmrc");
    if !npm.is_dir() || file.exists() {
        return Ok(());
    }
    write_file(&file, &format!("prefix={}\n", global.display()))
}

fn make_link(link: &Path, target: &Path) -> Result<(), PathError> {
    crate::platform::windows::create_junction(link, target).map_err(|source| PathError::Io {
        action: "link",
        path: link.to_path_buf(),
        source,
    })
}

/// Removes a slot's junction. A missing one is fine; a real folder is refused, so nothing
/// the user put there is ever deleted.
///
/// * `link` - the junction.
fn remove_link(link: &Path) -> Result<(), PathError> {
    let Ok(metadata) = std::fs::symlink_metadata(link) else {
        return Ok(());
    };
    if !metadata.file_type().is_symlink() {
        return Err(PathError::NotALink(link.to_path_buf()));
    }
    std::fs::remove_dir(link).map_err(|source| PathError::Io {
        action: "remove",
        path: link.to_path_buf(),
        source,
    })
}

/// Creates a folder and its parents.
fn create_folder(folder: &Path) -> Result<(), PathError> {
    std::fs::create_dir_all(folder).map_err(|source| PathError::Io {
        action: "create",
        path: folder.to_path_buf(),
        source,
    })
}

/// Writes a whole file.
fn write_file(file: &Path, text: &str) -> Result<(), PathError> {
    std::fs::write(file, text).map_err(|source| PathError::Io {
        action: "write",
        path: file.to_path_buf(),
        source,
    })
}

/// Removes a file; a missing one is fine.
fn remove_file(file: &Path) -> Result<(), PathError> {
    match std::fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(PathError::Io {
            action: "remove",
            path: file.to_path_buf(),
            source,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corepack_is_listed_only_for_a_node_build_that_has_it() {
        assert_eq!(
            PathSlot::Node.commands_of(true),
            ["node", "npm", "npx", "corepack"]
        );
        assert_eq!(PathSlot::Node.commands_of(false), ["node", "npm", "npx"]);
        assert_eq!(PathSlot::Bun.commands_of(false), ["bun", "bunx"]);
    }

    /// The current entries of a PenDevo at `E:\New\data\path`: shims, php and node.
    fn new_entries() -> (PathBuf, Vec<PathBuf>) {
        let root = PathBuf::from(r"E:\New\data\path");
        let entries = vec![
            root.join("shims"),
            root.join("php"),
            root.join(r"node\global"),
        ];
        (root, entries)
    }

    /// Changes a user PATH as at start, with the folders in `existing` present.
    fn moved(text: &str, existing: &[&str]) -> Option<String> {
        let (root, entries) = new_entries();
        let value = PathValue {
            text: text.to_owned(),
            expandable: true,
        };
        let exists = |folder: &Path| {
            existing
                .iter()
                .any(|known| path_variable::same_folder(known, &folder.to_string_lossy()))
        };
        moved_folder_change(&value, &root, &entries, exists).map(|value| value.text)
    }

    #[test]
    fn entries_of_a_moved_folder_are_replaced_in_place() {
        let new = r"E:\New\data\path\shims;E:\New\data\path\php;E:\New\data\path\node\global";
        assert_eq!(
            moved(
                r"D:\Old\data\path\shims;D:\Old\data\path\php;C:\Tools;D:\Old\data\path\node\global;%USERPROFILE%\bin",
                &[]
            ),
            Some(format!(r"{new};C:\Tools;%USERPROFILE%\bin"))
        );
        // Further down the PATH, and with another case and a trailing backslash.
        assert_eq!(
            moved(r"C:\Tools;d:\old\DATA\path\PHP\", &[]),
            Some(format!(r"C:\Tools;{new}"))
        );
    }

    #[test]
    fn current_and_other_copies_and_foreign_entries_stay() {
        // Nothing of another place: nothing to change.
        assert_eq!(moved(r"E:\New\data\path\php;C:\Tools", &[]), None);
        // Another PenDevo copy that still exists is left alone.
        assert_eq!(
            moved(r"D:\Copy\data\path\php;C:\Tools", &[r"D:\Copy\data\path"]),
            None
        );
        // Not one of PenDevo's names, or not below `data\path`.
        assert_eq!(moved(r"D:\Old\data\path\other;D:\Old\path\php", &[]), None);
        // The current entries already on PATH are not added twice.
        assert_eq!(
            moved(r"D:\Old\data\path\php;E:\New\data\path\php;C:\Tools", &[]),
            Some(r"E:\New\data\path\shims;E:\New\data\path\node\global;E:\New\data\path\php;C:\Tools".to_owned())
        );
    }

    /// A fresh app folder in the temp folder.
    fn temp_paths(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!(
            "pendevo-terminal-path-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temp folder");
        Paths::at(&root)
    }

    /// Makes a fake build folder with one file in it.
    fn fake_build(paths: &Paths, kind: &str, name: &str, file: &str) -> PathBuf {
        let folder = paths.bin().join(kind).join(name);
        std::fs::create_dir_all(&folder).expect("build folder");
        std::fs::write(folder.join(file), "x").expect("build file");
        folder
    }

    #[test]
    fn every_component_with_commands_has_one_slot() {
        assert_eq!(
            PathSlot::of_kind(ComponentKind::Mariadb),
            Some(PathSlot::Mysql)
        );
        assert_eq!(
            PathSlot::of_kind(ComponentKind::Mysql),
            Some(PathSlot::Mysql)
        );
        assert_eq!(PathSlot::of_kind(ComponentKind::Nginx), None);
        for slot in PathSlot::ALL {
            for kind in slot.kinds() {
                assert_eq!(PathSlot::of_kind(*kind), Some(slot), "{kind:?}");
            }
        }
    }

    #[test]
    fn slots_are_saved_by_name() {
        let mut choices = std::collections::BTreeMap::new();
        choices.insert(PathSlot::Php, "php-1".to_owned());
        choices.insert(PathSlot::Mysql, "mariadb-2".to_owned());
        let text = serde_json::to_string(&choices).expect("json");
        assert_eq!(text, r#"{"php":"php-1","mysql":"mariadb-2"}"#);
    }

    #[test]
    fn path_entries_put_the_shims_first_and_node_global_after_node() {
        let paths = Paths::at(Path::new("D:\\PenDevo"));
        let entries: Vec<String> = path_entries(&paths)
            .iter()
            .map(|entry| entry.display().to_string())
            .collect();
        assert_eq!(entries[0], "D:\\PenDevo\\data\\path\\shims");
        assert_eq!(entries[1], "D:\\PenDevo\\data\\path\\php");
        let node = entries
            .iter()
            .position(|entry| entry.ends_with("\\node"))
            .expect("node");
        assert!(entries[node + 1].ends_with("\\node\\global"));
        assert_eq!(entries.len(), 11);
        assert_eq!(entries[9], "D:\\PenDevo\\data\\path\\git");
        assert_eq!(
            entries.last().map(String::as_str),
            Some("D:\\PenDevo\\data\\path\\pendevo")
        );
    }

    #[test]
    fn the_user_path_gets_pendevo_first_only_while_a_slot_is_set() {
        let entries = vec![
            "D:\\Pd\\path\\shims".to_owned(),
            "D:\\Pd\\path\\php".to_owned(),
        ];
        let current = PathValue {
            text: "%USERPROFILE%\\bin".to_owned(),
            expandable: true,
        };
        let added = user_path_change(Some(&current), &entries, true).expect("added");
        assert_eq!(
            added.text,
            "D:\\Pd\\path\\shims;D:\\Pd\\path\\php;%USERPROFILE%\\bin"
        );
        assert!(added.expandable);
        assert_eq!(user_path_change(Some(&added), &entries, true), None);
        let removed = user_path_change(Some(&added), &entries, false).expect("removed");
        assert_eq!(removed.text, "%USERPROFILE%\\bin");
        assert_eq!(user_path_change(Some(&current), &entries, false), None);
        let fresh = user_path_change(None, &entries, true).expect("new value");
        assert_eq!(fresh.text, "D:\\Pd\\path\\shims;D:\\Pd\\path\\php");
        assert_eq!(user_path_change(None, &entries, false), None);
    }

    #[test]
    fn cli_php_ini_has_the_extensions_and_the_ca_bundle() {
        let extensions = vec![
            "curl".to_owned(),
            "mbstring".to_owned(),
            "opcache".to_owned(),
            "redis".to_owned(),
        ];
        let text = cli_php_ini(
            Path::new("D:\\bin\\php\\8.4"),
            "8.4.15",
            &extensions,
            Some(Path::new("D:\\bin\\cacert\\cacert.pem")),
            &PhpSettings::default(),
        );
        assert!(text.starts_with(PHP_INI_MARK));
        assert!(text.contains("extension_dir = \"D:\\bin\\php\\8.4\\ext\""));
        assert!(text.contains("extension=curl\r\nextension=mbstring"));
        assert!(
            !text.contains("extension=redis"),
            "PECL extensions stay off"
        );
        assert!(text.contains("zend_extension=opcache"));
        assert!(text.contains("curl.cainfo = \"D:\\bin\\cacert\\cacert.pem\""));
        assert!(text.contains("date.timezone = UTC"));
        assert!(
            !text.replace("\r\n", "").contains('\n'),
            "Windows line ends only"
        );
    }

    #[test]
    fn composer_shim_runs_on_the_php_slot() {
        let text = composer_shim(Path::new("D:\\bin\\composer\\2.9\\composer.phar"));
        assert!(
            text.contains("\"%~dp0..\\php\\php.exe\" \"D:\\bin\\composer\\2.9\\composer.phar\" %*")
        );
    }

    #[test]
    fn a_slot_switches_builds_and_goes_back_to_none() {
        let paths = temp_paths("switch");
        let first = fake_build(&paths, "node", "node-v22", "node.exe");
        let second = fake_build(&paths, "node", "node-v24", "node.exe");
        let php = PhpSettings::default();
        point_slot(&paths, PathSlot::Node, Some(&first), &php).expect("first");
        assert_eq!(
            link_target(&paths, PathSlot::Node).as_deref(),
            Some(first.as_path())
        );
        assert!(
            slot_folder(&paths, PathSlot::Node)
                .join("node.exe")
                .is_file()
        );
        point_slot(&paths, PathSlot::Node, Some(&second), &php).expect("second");
        assert_eq!(
            link_target(&paths, PathSlot::Node).as_deref(),
            Some(second.as_path())
        );
        point_slot(&paths, PathSlot::Node, None, &php).expect("none");
        assert_eq!(link_target(&paths, PathSlot::Node), None);
        assert!(!slot_folder(&paths, PathSlot::Node).exists());
        assert!(second.join("node.exe").is_file(), "the build stays");
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn database_slots_point_at_the_bin_folder() {
        let paths = temp_paths("bin");
        let build = paths.bin().join("mariadb").join("mariadb-12");
        std::fs::create_dir_all(build.join("bin")).expect("bin");
        std::fs::write(build.join("bin").join("mysql.exe"), "x").expect("exe");
        point_slot(
            &paths,
            PathSlot::Mysql,
            Some(&build),
            &PhpSettings::default(),
        )
        .expect("point");
        assert!(
            slot_folder(&paths, PathSlot::Mysql)
                .join("mysql.exe")
                .is_file()
        );
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn a_real_folder_in_place_of_a_link_is_never_removed() {
        let paths = temp_paths("real");
        let build = fake_build(&paths, "redis", "redis-8", "redis-cli.exe");
        let folder = slot_folder(&paths, PathSlot::Redis);
        std::fs::create_dir_all(&folder).expect("real folder");
        std::fs::write(folder.join("mine.txt"), "keep").expect("file");
        let result = point_slot(
            &paths,
            PathSlot::Redis,
            Some(&build),
            &PhpSettings::default(),
        );
        assert!(matches!(result, Err(PathError::NotALink(_))), "{result:?}");
        assert!(folder.join("mine.txt").is_file());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn the_php_slot_writes_its_php_ini_but_keeps_the_users_own() {
        let paths = temp_paths("php");
        let ours = fake_build(&paths, "php", "php-8.4", "php.exe");
        let php = PhpSettings::default();
        let outcome = point_slot(&paths, PathSlot::Php, Some(&ours), &php).expect("point");
        assert_eq!(outcome, Some(PhpIni::Written));
        let text = std::fs::read_to_string(ours.join("php.ini")).expect("ini");
        assert!(text.starts_with(PHP_INI_MARK));

        let theirs = fake_build(&paths, "php", "php-8.3", "php.exe");
        std::fs::write(theirs.join("php.ini"), "memory_limit = 1G\n").expect("own ini");
        let outcome = point_slot(&paths, PathSlot::Php, Some(&theirs), &php).expect("point");
        assert_eq!(outcome, Some(PhpIni::OwnFileKept));
        assert_eq!(
            std::fs::read_to_string(theirs.join("php.ini")).expect("ini"),
            "memory_limit = 1G\n"
        );
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn the_composer_slot_is_a_shim() {
        let paths = temp_paths("composer");
        let build = fake_build(&paths, "composer", "composer-2.9", "composer.phar");
        let php = PhpSettings::default();
        point_slot(&paths, PathSlot::Composer, Some(&build), &php).expect("point");
        let shim = slot_folder(&paths, PathSlot::Composer).join("composer.cmd");
        assert!(
            std::fs::read_to_string(&shim)
                .expect("shim")
                .contains("composer.phar")
        );
        point_slot(&paths, PathSlot::Composer, None, &php).expect("none");
        assert!(!shim.exists());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn the_node_slot_sends_global_packages_to_the_version_folder() {
        let paths = temp_paths("npm");
        let build = fake_build(&paths, "node", "node-v24", "node.exe");
        std::fs::create_dir_all(build.join("node_modules").join("npm")).expect("npm");
        point_slot(
            &paths,
            PathSlot::Node,
            Some(&build),
            &PhpSettings::default(),
        )
        .expect("point");
        let npmrc = std::fs::read_to_string(build.join("node_modules").join("npm").join("npmrc"))
            .expect("npmrc");
        assert_eq!(
            npmrc,
            format!("prefix={}\n", build.join("global").display())
        );
        assert!(build.join("global").is_dir());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn the_git_slot_points_at_the_cmd_folder_only() {
        let paths = temp_paths("git");
        let build = paths.bin().join("git").join("Git-2.56.1.2-64-bit");
        for folder in ["cmd", "bin", "usr\\bin"] {
            std::fs::create_dir_all(build.join(folder)).expect("folder");
        }
        std::fs::write(build.join("cmd").join("git.exe"), "x").expect("git");
        std::fs::write(build.join("usr").join("bin").join("find.exe"), "x").expect("find");
        point_slot(&paths, PathSlot::Git, Some(&build), &PhpSettings::default()).expect("point");
        let folder = slot_folder(&paths, PathSlot::Git);
        assert!(folder.join("git.exe").is_file());
        assert!(
            !folder.join("find.exe").exists(),
            "the Unix tools of usr\\bin stay off PATH"
        );
        assert_eq!(
            link_target(&paths, PathSlot::Git).as_deref(),
            Some(build.join("cmd").as_path())
        );
        assert_eq!(PathSlot::of_kind(ComponentKind::Git), Some(PathSlot::Git));
        assert_eq!(PathSlot::Git.commands()[0], "git");
        let _ = std::fs::remove_dir_all(paths.root());
    }

    fn fake_git(paths: &Paths, name: &str) -> PathBuf {
        let build = paths.bin().join("git").join(name);
        for (folder, program) in [("cmd", "git.exe"), ("bin", "bash.exe")] {
            std::fs::create_dir_all(build.join(folder)).expect("folder");
            std::fs::write(build.join(folder).join(program), name).expect("program");
        }
        build
    }

    fn bash_beside_git(paths: &Paths) -> PathBuf {
        let git_folder = slot_folder(paths, PathSlot::Git);
        let parent = git_folder.parent().expect("parent");
        parent.join("bin").join("bash.exe")
    }

    #[test]
    fn git_bash_is_found_beside_git_after_every_version_switch() {
        let paths = temp_paths("git-bash");
        let php = PhpSettings::default();
        for name in ["Git-2.55.0.5-64-bit", "Git-2.56.1.2-64-bit"] {
            let build = fake_git(&paths, name);
            point_slot(&paths, PathSlot::Git, Some(&build), &php).expect("point");
            assert_eq!(
                std::fs::read_to_string(bash_beside_git(&paths)).expect("bash"),
                name
            );
            assert!(is_in_step(&paths, PathSlot::Git, &build));
        }
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn taking_git_off_the_path_removes_both_links_and_keeps_the_build() {
        let paths = temp_paths("git-none");
        let php = PhpSettings::default();
        let build = fake_git(&paths, "Git-2.56.1.2-64-bit");
        point_slot(&paths, PathSlot::Git, Some(&build), &php).expect("point");
        assert!(bash_beside_git(&paths).is_file());
        point_slot(&paths, PathSlot::Git, None, &php).expect("none");
        let left = std::fs::read_dir(paths.terminal_path())
            .expect("read")
            .count();
        assert_eq!(left, 0);
        assert!(build.join("cmd").join("git.exe").is_file());
        assert!(build.join("bin").join("bash.exe").is_file());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn a_git_slot_from_before_the_bash_link_is_out_of_step() {
        let paths = temp_paths("git-upgrade");
        let build = fake_git(&paths, "Git-2.56.1.2-64-bit");
        std::fs::create_dir_all(paths.terminal_path()).expect("root");
        crate::platform::windows::create_junction(
            &slot_folder(&paths, PathSlot::Git),
            &build.join("cmd"),
        )
        .expect("old link");
        assert!(!is_in_step(&paths, PathSlot::Git, &build));
        point_slot(&paths, PathSlot::Git, Some(&build), &PhpSettings::default()).expect("point");
        assert!(is_in_step(&paths, PathSlot::Git, &build));
        assert!(bash_beside_git(&paths).is_file());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn a_users_own_bin_folder_is_kept_and_git_stays_as_it_was() {
        let paths = temp_paths("git-own-bin");
        let php = PhpSettings::default();
        let first = fake_git(&paths, "Git-2.55.0.5-64-bit");
        let second = fake_git(&paths, "Git-2.56.1.2-64-bit");
        point_slot(&paths, PathSlot::Git, Some(&first), &php).expect("point");
        let bin = paths.terminal_path().join("bin");
        let _ = std::fs::remove_dir(&bin);
        std::fs::create_dir_all(&bin).expect("real folder");
        std::fs::write(bin.join("mine.txt"), "keep").expect("file");
        let result = point_slot(&paths, PathSlot::Git, Some(&second), &php);
        assert!(matches!(result, Err(PathError::NotALink(_))), "{result:?}");
        assert!(bin.join("mine.txt").is_file());
        assert_eq!(
            link_target(&paths, PathSlot::Git).as_deref(),
            Some(first.join("cmd").as_path())
        );
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn the_bash_link_stays_off_path_so_sh_is_not_added_to_every_terminal() {
        let paths = Paths::at(Path::new("D:\\PenDevo"));
        assert!(!path_entries(&paths).contains(&paths.terminal_path().join("bin")));
    }

    #[test]
    fn pendevos_git_comes_before_another_git_on_the_user_path() {
        let paths = Paths::at(Path::new("D:\\PenDevo"));
        let entries: Vec<String> = path_entries(&paths)
            .iter()
            .map(|entry| entry.display().to_string())
            .collect();
        let current = PathValue {
            text: "D:\\laragon\\bin\\git\\bin;D:\\laragon\\bin\\git\\cmd".to_owned(),
            expandable: false,
        };
        let changed = user_path_change(Some(&current), &entries, true).expect("changed");
        let folders = path_variable::split(&changed.text);
        let ours = folders
            .iter()
            .position(|folder| folder == "D:\\PenDevo\\data\\path\\git")
            .expect("our git");
        let laragon = folders
            .iter()
            .position(|folder| folder == "D:\\laragon\\bin\\git\\cmd")
            .expect("laragon git");
        assert!(ours < laragon);
    }
}
