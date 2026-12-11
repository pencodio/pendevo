//! The project check (roadmap milestone 37): reads a project's folder and tells what needs a
//! look and where, such as a folder that is gone, a folder that now holds another kind of
//! project, a PHP or Node.js version the folder does not fit, or a config file that points at
//! a database PenDevo does not have.
//!
//! PenDevo only reports these; it never changes the folder or the project, and a problem never
//! blocks Start, Stop or any other action. The check is a pure function over the folder and
//! what the caller passes in: no network, no process, no Windows API.

mod config;
pub(crate) mod node;
mod php;
pub mod start_port;
pub mod url_rewriting;

#[cfg(test)]
mod tests;

use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::databases::instance::Engine;
use crate::ports::Port;
use crate::project::{Project, Runtime, Template};
use crate::templates::template_label;

/// How much a problem matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Something is wrong and the project may not work.
    Problem,
    /// Worth knowing, but PenDevo or the project deals with it (`node_modules/` missing).
    Note,
}

/// The stable code of a problem, for the CLI and the AI rules. The codes never change once
/// released; new ones may be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemCode {
    /// The project folder is gone.
    FolderMissing,
    /// The project folder is empty.
    FolderEmpty,
    /// The folder now looks like another kind of project than the one it was created as.
    LooksLikeOther,
    /// The web root folder is gone.
    WebRootMissing,
    /// The web root has no index file.
    IndexMissing,
    /// The project's PHP does not fit `composer.json`.
    PhpVersion,
    /// `.env`, `wp-config.php` or `configuration.php` is missing.
    ConfigMissing,
    /// The config file points at a port where PenDevo has no instance of that engine.
    ConfigPort,
    /// The config file names a database the instance does not have.
    ConfigDatabase,
    /// The config file names a user the instance does not have.
    ConfigUser,
    /// `vendor/` is missing while `composer.json` asks for packages.
    VendorMissing,
    /// `package.json` is gone.
    PackageJsonMissing,
    /// `package.json` no longer has the framework the project was created with.
    FrameworkMismatch,
    /// The start command runs a `package.json` script that is gone.
    ScriptMissing,
    /// The project's Node.js does not fit `engines.node` or `.nvmrc`.
    NodeVersion,
    /// The folder has a lockfile of another package manager than the project's.
    OtherLockfile,
    /// `node_modules/` is missing (a note: packages are installed on start).
    NodeModulesMissing,
    /// A start timed out and the app's log shows it listening on another port than the one
    /// PenDevo gave it through `PORT`. Found by the engine after the start, not by
    /// [`check_project`].
    StartPort,
}

impl Severity {
    /// Returns the severity as written in JSON: `problem` or `note`.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Problem => "problem",
            Severity::Note => "note",
        }
    }
}

impl ProblemCode {
    /// Returns the code as written in JSON: `folder_missing`.
    pub fn as_str(self) -> &'static str {
        match self {
            ProblemCode::FolderMissing => "folder_missing",
            ProblemCode::FolderEmpty => "folder_empty",
            ProblemCode::LooksLikeOther => "looks_like_other",
            ProblemCode::WebRootMissing => "web_root_missing",
            ProblemCode::IndexMissing => "index_missing",
            ProblemCode::PhpVersion => "php_version",
            ProblemCode::ConfigMissing => "config_missing",
            ProblemCode::ConfigPort => "config_port",
            ProblemCode::ConfigDatabase => "config_database",
            ProblemCode::ConfigUser => "config_user",
            ProblemCode::VendorMissing => "vendor_missing",
            ProblemCode::PackageJsonMissing => "package_json_missing",
            ProblemCode::FrameworkMismatch => "framework_mismatch",
            ProblemCode::ScriptMissing => "script_missing",
            ProblemCode::NodeVersion => "node_version",
            ProblemCode::OtherLockfile => "other_lockfile",
            ProblemCode::NodeModulesMissing => "node_modules_missing",
            ProblemCode::StartPort => "start_port",
        }
    }
}

/// One thing in a project that needs a look. The same value feeds the project page, the
/// warning mark on the row, `pendevo describe` and `pendevo start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub code: ProblemCode,
    pub severity: Severity,
    /// One line saying what is wrong: "Created as Laravel, but the folder now looks like
    /// WordPress".
    pub text: String,
    /// One line of what was found, file names and versions: "wp-includes/, wp-config.php".
    pub found: String,
    /// What the user can do, sometimes naming a command: "Run pendevo composer install".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Problem {
    /// Makes a problem of severity [`Severity::Problem`].
    ///
    /// * `code` - the code.
    /// * `text` - what is wrong.
    /// * `found` - what was found.
    fn new(code: ProblemCode, text: impl Into<String>, found: impl Into<String>) -> Problem {
        Problem {
            code,
            severity: Severity::Problem,
            text: text.into(),
            found: found.into(),
            hint: None,
        }
    }

    /// Makes a problem of severity [`Severity::Note`].
    ///
    /// * `code` - the code.
    /// * `text` - what is wrong.
    /// * `found` - what was found.
    fn note(code: ProblemCode, text: impl Into<String>, found: impl Into<String>) -> Problem {
        Problem {
            severity: Severity::Note,
            ..Problem::new(code, text, found)
        }
    }

    /// Returns the problem with a hint.
    ///
    /// * `hint` - what the user can do.
    fn with_hint(mut self, hint: impl Into<String>) -> Problem {
        self.hint = Some(hint.into());
        self
    }
}

/// A database instance as the check sees it. The engine builds these from the Snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceFacts {
    /// The instance name, such as `mysql-8.4`.
    pub name: String,
    pub engine: Engine,
    pub port: Port,
    /// The databases and users of the instance, only while it runs and PenDevo has read them;
    /// `None` otherwise, and then only the port is compared.
    pub lists: Option<InstanceLists>,
}

/// What a running instance holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstanceLists {
    /// The database names, as read from the running server.
    pub databases: Vec<String>,
    /// The user names, as read from the running server; `None` when PenDevo has not read
    /// them, and then the user is not compared. A list guessed from what PenDevo created
    /// would report users made outside PenDevo as missing.
    pub users: Option<Vec<String>>,
}

/// What the check needs besides the project and its folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckInputs {
    /// The version of the project's PHP build ("8.4.15"), resolved from its pin; `None` skips
    /// the PHP version check.
    pub php_version: Option<String>,
    /// The version of the project's Node.js build ("22.12.0"), resolved from its pin; `None`
    /// skips the Node.js version check. Bun projects pass `None`.
    pub node_version: Option<String>,
    /// PenDevo's database instances.
    pub instances: Vec<InstanceFacts>,
}

/// Checks a project's folder and returns what needs a look, problems before notes.
///
/// * `project` - the project.
/// * `inputs` - the project's resolved versions and PenDevo's database instances.
///
/// Returns the problems; an empty list when the project looks fine.
pub fn check_project(project: &Project, inputs: &CheckInputs) -> Vec<Problem> {
    let mut problems = Vec::new();
    let folder = project.folder.as_path();
    if !folder.is_dir() {
        problems.push(Problem::new(
            ProblemCode::FolderMissing,
            "The project folder is gone",
            folder.display().to_string(),
        ));
        return problems;
    }
    let is_js = matches!(project.runtime, Runtime::Js(_));
    if is_empty_folder(folder) {
        // A Blank Node.js or Bun project starts as an empty folder.
        if !(is_js && project.template == Template::Blank) {
            problems.push(Problem::new(
                ProblemCode::FolderEmpty,
                "The project folder is empty",
                folder.display().to_string(),
            ));
        }
        return problems;
    }
    let folder_view = FolderView::read(folder, &project.web_root);
    let looks_like = looks_like(&folder_view);
    if let Some(problem) = other_kind(project, &folder_view, looks_like.as_ref()) {
        let other_runtime = problem.1;
        problems.push(problem.0);
        if other_runtime {
            return problems;
        }
    }
    match &project.runtime {
        Runtime::Php(_) => {
            let kind = match &looks_like {
                Some(look) if is_php_kind(look.kind) => Some(look.kind),
                _ if is_php_kind(project.template) => Some(project.template),
                _ => None,
            };
            php::check(&folder_view, inputs, &mut problems);
            if let Some(kind) = kind {
                config::check(project, kind, &inputs.instances, &mut problems);
            }
            php::check_vendor(&folder_view, &mut problems);
        }
        Runtime::Js(js) => node::check(project, js, &folder_view, inputs, &mut problems),
    }
    problems.sort_by_key(|problem| problem.severity);
    problems
}

/// What the check reads of a folder once.
struct FolderView<'a> {
    folder: &'a Path,
    /// The served folder: the folder itself, or `<folder>\<web_root>`.
    web_root: std::path::PathBuf,
    /// The web root as the user reads it: `public/`, or empty for the folder itself.
    web_root_label: String,
    /// `package.json`, when it is there and is JSON.
    package: Option<Value>,
    /// `package.json` is there, even when it is not JSON.
    has_package_file: bool,
    has_composer: bool,
}

impl<'a> FolderView<'a> {
    /// Reads a folder.
    ///
    /// * `folder` - the project folder.
    /// * `web_root` - the project's web root, relative to the folder.
    fn read(folder: &'a Path, web_root: &str) -> FolderView<'a> {
        let package_path = folder.join("package.json");
        let package = std::fs::read_to_string(&package_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        let trimmed = web_root.trim_matches(['/', '\\']);
        FolderView {
            folder,
            web_root: if trimmed.is_empty() {
                folder.to_path_buf()
            } else {
                folder.join(trimmed)
            },
            web_root_label: if trimmed.is_empty() {
                String::new()
            } else {
                format!("{}/", trimmed.replace('\\', "/"))
            },
            package,
            has_package_file: package_path.is_file(),
            has_composer: folder.join("composer.json").is_file(),
        }
    }

    /// Returns the names of `dependencies` and `devDependencies` of `package.json`.
    fn dependencies(&self) -> Vec<String> {
        let mut names = Vec::new();
        for key in ["dependencies", "devDependencies"] {
            if let Some(Value::Object(map)) =
                self.package.as_ref().and_then(|package| package.get(key))
            {
                for name in map.keys() {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                }
            }
        }
        names
    }

    /// Returns whether `package.json` lists a package in `dependencies` or `devDependencies`.
    ///
    /// * `name` - the package.
    fn has_dependency(&self, name: &str) -> bool {
        self.dependencies().iter().any(|found| found == name)
    }
}

/// What a folder looks like, and the files that tell.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LooksLike {
    /// Laravel, WordPress, Joomla, Next.js, Nuxt or Vite.
    kind: Template,
    /// The files or packages that tell, as the user reads them: "wp-includes/, wp-config.php".
    found: String,
}

/// Returns whether a template is a PHP kind PenDevo reads config files of.
///
/// * `template` - the template.
fn is_php_kind(template: Template) -> bool {
    matches!(
        template,
        Template::Laravel | Template::WordPress | Template::Joomla
    )
}

/// Reads what kind of project a folder looks like: Laravel (`artisan`, `public/index.php`),
/// WordPress (`wp-includes/` with `wp-config.php` or `wp-load.php`), Joomla (`administrator/`
/// with `configuration.php` or `libraries/src/`), and for a folder without PHP, Next.js, Nuxt
/// or Vite from its `package.json`.
///
/// * `view` - the folder.
///
/// Returns `None` when it looks like none of them.
fn looks_like(view: &FolderView) -> Option<LooksLike> {
    let folder = view.folder;
    let present = |names: &[&str]| -> Vec<String> {
        names
            .iter()
            .filter(|name| {
                let path = folder.join(name.trim_end_matches('/'));
                if name.ends_with('/') {
                    path.is_dir()
                } else {
                    path.is_file()
                }
            })
            .map(|name| (*name).to_owned())
            .collect()
    };
    if folder.join("wp-includes").is_dir() {
        let files = present(&["wp-config.php", "wp-load.php"]);
        if !files.is_empty() {
            return Some(LooksLike {
                kind: Template::WordPress,
                found: format!("wp-includes/, {}", files.join(", ")),
            });
        }
    }
    if folder.join("administrator").is_dir() {
        let files = present(&["configuration.php", "libraries/src/"]);
        if !files.is_empty() {
            return Some(LooksLike {
                kind: Template::Joomla,
                found: format!("administrator/, {}", files.join(", ")),
            });
        }
    }
    if folder.join("artisan").is_file() && folder.join("public").join("index.php").is_file() {
        return Some(LooksLike {
            kind: Template::Laravel,
            found: "artisan, public/index.php".to_owned(),
        });
    }
    if view.has_composer || has_php_file(folder) {
        return None;
    }
    for (package, kind) in [
        ("next", Template::NextJs),
        ("nuxt", Template::Nuxt),
        ("vite", Template::Vite),
    ] {
        if view.has_dependency(package) {
            return Some(LooksLike {
                kind,
                found: format!("package.json has {package}"),
            });
        }
    }
    None
}

/// Tells when the folder now holds another kind of project than the one it was created as.
/// A template project is compared with what the folder looks like; a Blank or Existing
/// folder project only with its runtime (a PHP folder that turned into a Node.js one, or the
/// other way round). The framework of a Node.js template is checked by the Node.js checks.
///
/// * `project` - the project.
/// * `view` - the folder.
/// * `looks_like` - what the folder looks like.
///
/// Returns the problem and whether the folder now runs on the other runtime (then the
/// checks of the project's own runtime are skipped).
fn other_kind(
    project: &Project,
    view: &FolderView,
    looks_like: Option<&LooksLike>,
) -> Option<(Problem, bool)> {
    let is_php = matches!(project.runtime, Runtime::Php(_));
    match project.template {
        Template::Laravel
        | Template::WordPress
        | Template::Joomla
        | Template::NextJs
        | Template::Nuxt
        | Template::Vite => {
            let look = looks_like?;
            let template_is_php = is_php_kind(project.template);
            let look_is_php = is_php_kind(look.kind);
            // Next.js that turned into Nuxt is a framework mismatch, told by the Node checks.
            if look.kind == project.template || (!template_is_php && !look_is_php) {
                return None;
            }
            let problem = Problem::new(
                ProblemCode::LooksLikeOther,
                format!(
                    "Created as {}, but the folder now looks like {}",
                    template_label(project.template),
                    template_label(look.kind)
                ),
                look.found.clone(),
            );
            Some((problem, template_is_php != look_is_php))
        }
        Template::Blank | Template::Existing => {
            if is_php {
                let turned_node = view.has_package_file
                    && !view.has_composer
                    && !has_php_file(view.folder)
                    && !has_php_file(&view.web_root)
                    && !view.web_root.join("index.html").is_file();
                turned_node.then(|| {
                    let problem = Problem::new(
                        ProblemCode::LooksLikeOther,
                        "Created as a PHP project, but the folder now looks like a Node.js \
                         project",
                        "package.json; no composer.json, .php files or index.html",
                    );
                    (problem, true)
                })
            } else {
                let php_files = php_file_names(view.folder);
                let turned_php =
                    !view.has_package_file && (view.has_composer || !php_files.is_empty());
                turned_php.then(|| {
                    let mut found = Vec::new();
                    if view.has_composer {
                        found.push("composer.json".to_owned());
                    }
                    found.extend(php_files.into_iter().take(3));
                    let problem = Problem::new(
                        ProblemCode::LooksLikeOther,
                        "Created as a Node.js project, but the folder now looks like a PHP \
                         project",
                        format!("{}; no package.json", found.join(", ")),
                    );
                    (problem, true)
                })
            }
        }
    }
}

/// Returns whether a folder has nothing in it. A folder that cannot be read counts as not
/// empty.
///
/// * `folder` - the folder.
fn is_empty_folder(folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => false,
    }
}

/// Returns whether a folder has a `.php` file at its top level.
///
/// * `folder` - the folder.
fn has_php_file(folder: &Path) -> bool {
    !php_file_names(folder).is_empty()
}

/// Returns the names of the `.php` files at the top level of a folder, sorted.
///
/// * `folder` - the folder.
fn php_file_names(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("php"))
        })
        .filter_map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    names
}

/// Returns a list for a "found" line, at most `limit` items and "…" after them.
///
/// * `items` - the items.
/// * `limit` - how many to show.
fn short_list(items: &[String], limit: usize) -> String {
    let mut text = items
        .iter()
        .take(limit)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if items.len() > limit {
        text.push_str(", …");
    }
    text
}
