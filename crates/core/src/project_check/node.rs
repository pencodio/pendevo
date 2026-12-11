//! The checks of Node.js and Bun projects: `package.json`, the framework, the script of the
//! start command, the Node.js version against `engines.node` and `.nvmrc`, the lockfiles and
//! `node_modules/`.

use serde_json::Value;

use super::{CheckInputs, FolderView, Problem, ProblemCode, short_list};
use crate::project::{JsEngine, JsRuntime, Project, Template};
use crate::templates::detect::PackageManager;
use crate::templates::repo::parse_package_manager;
use crate::templates::template_label;
use crate::templates::versions::{Dialect, VersionRange};

/// The lockfiles PenDevo knows, with their package manager.
const LOCKFILES: [(&str, PackageManager); 6] = [
    ("package-lock.json", PackageManager::Npm),
    ("npm-shrinkwrap.json", PackageManager::Npm),
    ("pnpm-lock.yaml", PackageManager::Pnpm),
    ("yarn.lock", PackageManager::Yarn),
    ("bun.lock", PackageManager::Bun),
    ("bun.lockb", PackageManager::Bun),
];

/// pnpm and yarn commands that are not scripts (`pnpm install`, `yarn add`).
const BUILT_IN_COMMANDS: [&str; 40] = [
    "install",
    "i",
    "add",
    "remove",
    "rm",
    "uninstall",
    "un",
    "exec",
    "dlx",
    "create",
    "up",
    "update",
    "upgrade",
    "list",
    "ls",
    "why",
    "link",
    "unlink",
    "outdated",
    "prune",
    "rebuild",
    "store",
    "config",
    "init",
    "import",
    "audit",
    "publish",
    "pack",
    "env",
    "set",
    "info",
    "workspace",
    "workspaces",
    "global",
    "cache",
    "bin",
    "dedupe",
    "patch",
    "help",
    "version",
];

/// Runs the checks of a Node.js or Bun project.
///
/// * `project` - the project.
/// * `js` - its runtime.
/// * `view` - the folder.
/// * `inputs` - the project's Node.js version.
/// * `problems` - where problems go.
pub(super) fn check(
    project: &Project,
    js: &JsRuntime,
    view: &FolderView,
    inputs: &CheckInputs,
    problems: &mut Vec<Problem>,
) {
    let scripts_run = scripts_run(project);
    let is_template = matches!(
        project.template,
        Template::NextJs | Template::Nuxt | Template::Vite
    );
    if !view.has_package_file {
        // A Blank or Existing folder project may run `node server.js` without package.json.
        if is_template || !scripts_run.is_empty() {
            problems.push(Problem::new(
                ProblemCode::PackageJsonMissing,
                "package.json is gone",
                format!("no package.json in {}", view.folder.display()),
            ));
        }
        return;
    }
    let Some(package) = &view.package else {
        return;
    };
    check_framework(project, view, problems);
    check_scripts(package, &scripts_run, problems);
    if js.engine == JsEngine::Node
        && let Some(version) = &inputs.node_version
    {
        check_version(view, package, version, problems);
    }
    check_lockfiles(js, view, package, problems);
    if !view.dependencies().is_empty() && !view.folder.join("node_modules").is_dir() {
        problems.push(Problem::note(
            ProblemCode::NodeModulesMissing,
            "node_modules/ is missing; the packages are installed on the next start",
            "package.json, no node_modules/",
        ));
    }
}

/// Tells when a Next.js, Nuxt or Vite project's `package.json` no longer has its framework.
///
/// * `project` - the project.
/// * `view` - the folder.
/// * `problems` - where problems go.
fn check_framework(project: &Project, view: &FolderView, problems: &mut Vec<Problem>) {
    let package = match project.template {
        Template::NextJs => "next",
        Template::Nuxt => "nuxt",
        Template::Vite => "vite",
        _ => return,
    };
    if view.has_dependency(package) {
        return;
    }
    let dependencies = view.dependencies();
    let other = ["next", "nuxt", "vite"]
        .into_iter()
        .find(|name| *name != package && dependencies.iter().any(|found| found == name));
    let label = template_label(project.template);
    let text = match other {
        Some(other) => format!("Created as {label}, but package.json has {other}, not {package}"),
        None => format!("Created as {label}, but package.json has no {package}"),
    };
    let found = if dependencies.is_empty() {
        "package.json has no dependencies".to_owned()
    } else {
        format!("package.json: {}", short_list(&dependencies, 6))
    };
    problems.push(Problem::new(ProblemCode::FrameworkMismatch, text, found));
}

/// Tells when a start command runs a `package.json` script that is gone.
///
/// * `package` - `package.json`.
/// * `scripts_run` - the scripts the start commands run, with their command.
/// * `problems` - where problems go.
fn check_scripts(package: &Value, scripts_run: &[(String, String)], problems: &mut Vec<Problem>) {
    let scripts: Vec<String> = package
        .get("scripts")
        .and_then(Value::as_object)
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    for (script, command) in scripts_run {
        if scripts.iter().any(|found| found == script) {
            continue;
        }
        let have = if scripts.is_empty() {
            "package.json has no scripts".to_owned()
        } else {
            format!("scripts: {}", short_list(&scripts, 6))
        };
        problems.push(
            Problem::new(
                ProblemCode::ScriptMissing,
                format!(
                    "The start command runs the {script} script, but package.json has no \
                     {script} script"
                ),
                format!("{command}; {have}"),
            )
            .with_hint("Change the start command in Project settings"),
        );
    }
}

/// Tells when the project's Node.js does not fit `engines.node` of `package.json` or the
/// version of `.nvmrc`. `lts/*`, LTS names and other names in `.nvmrc` are skipped, and so is
/// a range PenDevo cannot read.
///
/// * `view` - the folder.
/// * `package` - `package.json`.
/// * `version` - the project's Node.js version.
/// * `problems` - where problems go.
fn check_version(view: &FolderView, package: &Value, version: &str, problems: &mut Vec<Problem>) {
    if crate::node::major_minor(version).is_none() {
        return;
    }
    let mut failed = Vec::new();
    if let Some(engines) = package.pointer("/engines/node").and_then(Value::as_str)
        && let Ok(range) = VersionRange::parse(engines, Dialect::Npm)
        && !range.allows(version)
    {
        failed.push(format!("package.json engines.node {engines}"));
    }
    if let Some(line) = first_line(&view.folder.join(".nvmrc"))
        && line
            .trim_start_matches(['v', 'V'])
            .starts_with(|character: char| character.is_ascii_digit())
        && let Ok(range) = VersionRange::parse(&line.to_lowercase(), Dialect::Npm)
        && !range.allows(version)
    {
        failed.push(format!(".nvmrc {line}"));
    }
    if failed.is_empty() {
        return;
    }
    problems.push(
        Problem::new(
            ProblemCode::NodeVersion,
            format!("Node.js {version} does not fit this folder"),
            failed.join(", "),
        )
        .with_hint("Pick a Node.js that fits in Project settings"),
    );
}

/// Tells when the folder has a lockfile of another package manager than the one the project
/// installs with: Bun for a Bun project; for a Node.js project the one `packageManager` of
/// `package.json` names, else the one PenDevo's install picks (pnpm, then yarn, then npm).
///
/// * `js` - the project's runtime.
/// * `view` - the folder.
/// * `package` - `package.json`.
/// * `problems` - where problems go.
fn check_lockfiles(
    js: &JsRuntime,
    view: &FolderView,
    package: &Value,
    problems: &mut Vec<Problem>,
) {
    let present: Vec<(&str, PackageManager)> = LOCKFILES
        .into_iter()
        .filter(|(name, _)| view.folder.join(name).is_file())
        .collect();
    if present.is_empty() {
        return;
    }
    let has = |manager: PackageManager| present.iter().any(|(_, found)| *found == manager);
    let named = package
        .get("packageManager")
        .and_then(Value::as_str)
        .and_then(parse_package_manager)
        .map(|(manager, _)| manager);
    let project_manager = if js.engine == JsEngine::Bun {
        PackageManager::Bun
    } else if let Some(manager) = named {
        manager
    } else if has(PackageManager::Pnpm) {
        PackageManager::Pnpm
    } else if has(PackageManager::Yarn) {
        PackageManager::Yarn
    } else {
        PackageManager::Npm
    };
    let others: Vec<&str> = present
        .iter()
        .filter(|(_, manager)| *manager != project_manager)
        .map(|(name, _)| *name)
        .collect();
    let Some(first) = others.first() else {
        return;
    };
    let first_manager = present
        .iter()
        .find(|(name, _)| name == first)
        .map(|(_, manager)| *manager)
        .unwrap_or(PackageManager::Npm);
    let all: Vec<&str> = present.iter().map(|(name, _)| *name).collect();
    problems.push(
        Problem::new(
            ProblemCode::OtherLockfile,
            format!(
                "{first} is {}'s lockfile, but the project installs with {}",
                manager_name(first_manager),
                manager_name(project_manager)
            ),
            all.join(", "),
        )
        .with_hint(format!(
            "Remove {} if the project no longer uses it",
            others.join(" and ")
        )),
    );
}

/// Returns a package manager's name.
///
/// * `manager` - the package manager.
fn manager_name(manager: PackageManager) -> &'static str {
    match manager {
        PackageManager::Npm => "npm",
        PackageManager::Pnpm => "pnpm",
        PackageManager::Yarn => "yarn",
        PackageManager::Bun => "Bun",
    }
}

/// Returns the `package.json` scripts the project's start commands run, each with its
/// command: `npm run dev`, `npm start`, `pnpm dev`, `yarn run dev`, `bun run dev`.
///
/// * `project` - the project.
fn scripts_run(project: &Project) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for process in &project.commands.processes {
        for script in scripts_in(&process.command) {
            if !found.iter().any(|(known, _)| *known == script) {
                found.push((script, process.command.clone()));
            }
        }
    }
    found
}

/// Returns the scripts one command line runs.
///
/// * `line` - the command line, which may chain commands with `&&`.
pub(crate) fn scripts_in(line: &str) -> Vec<String> {
    let mut scripts = Vec::new();
    for part in line.split(['&', ';', '|']) {
        let words: Vec<&str> = part.split_whitespace().collect();
        let Some(tool) = words.first() else {
            continue;
        };
        let tool = tool.to_lowercase();
        let tool = tool.trim_end_matches(".cmd");
        let script = match (tool, words.get(1).copied(), words.get(2).copied()) {
            ("npm", Some("run" | "run-script"), Some(script)) => Some(script),
            ("npm", Some("start"), _) => Some("start"),
            ("pnpm" | "yarn", Some("run"), Some(script)) => Some(script),
            ("pnpm" | "yarn", Some(script), _)
                if !script.starts_with('-') && !BUILT_IN_COMMANDS.contains(&script) =>
            {
                Some(script)
            }
            // `bun run index.ts` runs a file, not a script.
            ("bun", Some("run"), Some(script))
                if !script.contains(['.', '/', '\\']) && !script.starts_with('-') =>
            {
                Some(script)
            }
            _ => None,
        };
        if let Some(script) = script
            && !script.starts_with('-')
        {
            scripts.push(script.to_owned());
        }
    }
    scripts
}

/// Returns the first line of a small text file that is not empty or a comment.
///
/// * `path` - the file.
fn first_line(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_commands_name_their_scripts() {
        assert_eq!(scripts_in("npm run dev -- -p {port}"), vec!["dev"]);
        assert_eq!(scripts_in("npm start"), vec!["start"]);
        assert_eq!(scripts_in("pnpm dev --port {port}"), vec!["dev"]);
        assert_eq!(scripts_in("yarn run serve"), vec!["serve"]);
        assert_eq!(scripts_in("bun run dev"), vec!["dev"]);
        assert_eq!(scripts_in("cd web && npm run dev"), vec!["dev"]);
        assert!(scripts_in("bun run index.ts").is_empty());
        assert!(scripts_in("npx nuxi dev --port {port}").is_empty());
        assert!(scripts_in("pnpm install").is_empty());
        assert!(scripts_in("node server.js").is_empty());
    }
}
