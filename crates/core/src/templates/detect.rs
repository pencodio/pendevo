//! Reading a project folder: which runtime it needs, its package manager, its `package.json`
//! scripts, and the start command to suggest (spec: "Existing folder", "Suggested start
//! command").

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

/// What a folder runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderRuntime {
    Php,
    Node,
    Bun,
}

/// The package manager a folder uses, picked from its lockfile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

/// What [`detect`] found in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    pub runtime: FolderRuntime,
    pub package_manager: PackageManager,
    /// `scripts` of `package.json` as (name, command), sorted by name.
    pub scripts: Vec<(String, String)>,
    /// `dependencies` and `devDependencies` of `package.json`.
    pub dependencies: BTreeSet<String>,
    pub has_composer: bool,
    pub has_package_json: bool,
    /// The served folder: `public` for a Laravel-like folder (`artisan` and
    /// `public/index.php`), otherwise the folder itself.
    pub web_root: String,
}

/// A start command for a Node or Bun folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The command, with `{port}` kept literally.
    pub command: String,
    /// `false` when the framework is unknown and the app must read `PORT` itself; the UI
    /// then adds "Make sure the app listens on the PORT variable".
    pub known_framework: bool,
}

/// Reads a folder.
///
/// * `folder` - the project folder.
///
/// Returns what it needs. A folder with `composer.json` or PHP files at the top runs on PHP
/// even when it also has `package.json` (Laravel); one with only `package.json` runs on
/// Node, or Bun when it has a Bun lockfile.
pub fn detect(folder: &Path) -> Detected {
    let has_composer = folder.join("composer.json").is_file();
    let package = read_package_json(folder);
    let has_package_json = package.is_some();
    let package_manager = package_manager(folder);
    let mut scripts = Vec::new();
    let mut dependencies = BTreeSet::new();
    if let Some(package) = &package {
        if let Some(Value::Object(map)) = package.get("scripts") {
            for (name, command) in map {
                // A script that is not a string cannot run; it is left out.
                if let Some(command) = command.as_str() {
                    scripts.push((name.clone(), command.to_owned()));
                }
            }
        }
        for key in ["dependencies", "devDependencies"] {
            if let Some(Value::Object(map)) = package.get(key) {
                for name in map.keys() {
                    dependencies.insert(name.clone());
                }
            }
        }
    }
    let runtime = if has_composer || has_php_files(folder) || !has_package_json {
        FolderRuntime::Php
    } else if package_manager == PackageManager::Bun {
        FolderRuntime::Bun
    } else {
        FolderRuntime::Node
    };
    let is_laravel_like =
        folder.join("artisan").is_file() && folder.join("public").join("index.php").is_file();
    Detected {
        runtime,
        package_manager,
        scripts,
        dependencies,
        has_composer,
        has_package_json,
        web_root: if is_laravel_like {
            "public".to_owned()
        } else {
            String::new()
        },
    }
}

/// Picks the package manager: the one `packageManager` of `package.json` names (roadmap
/// 22.9), else the one of the lockfile; npm when there is neither.
///
/// * `folder` - the project folder.
pub fn package_manager(folder: &Path) -> PackageManager {
    let named = read_package_json(folder)
        .and_then(|package| {
            package
                .get("packageManager")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .and_then(|field| crate::templates::repo::parse_package_manager(&field));
    if let Some((manager, _)) = named {
        return manager;
    }
    if folder.join("bun.lock").is_file() || folder.join("bun.lockb").is_file() {
        PackageManager::Bun
    } else if folder.join("pnpm-lock.yaml").is_file() {
        PackageManager::Pnpm
    } else if folder.join("yarn.lock").is_file() {
        PackageManager::Yarn
    } else {
        PackageManager::Npm
    }
}

/// Suggests the start command for a Node or Bun folder (spec: "Suggested start command"): the
/// `dev` script (else `start`) with the port flag its framework needs.
///
/// * `detected` - from [`detect`].
/// * `bun` - the project runs on Bun, so commands use `bun run`.
///
/// Returns `None` when `package.json` has neither a `dev` nor a `start` script.
pub fn suggest_command(detected: &Detected, bun: bool) -> Option<Suggestion> {
    let has = |name: &str| detected.dependencies.contains(name);
    let has_script = |name: &str| detected.scripts.iter().any(|(script, _)| script == name);
    let (script, flags, known) = if has("astro") {
        ("dev", "--port {port} --host 127.0.0.1", true)
    } else if has("vite") || has("@sveltejs/kit") || has("@remix-run/dev") {
        ("dev", "--port {port} --strictPort --host 127.0.0.1", true)
    } else if has("next") {
        ("dev", "-p {port} -H 127.0.0.1", true)
    } else if has("nuxt") {
        ("dev", "--port {port} --host 127.0.0.1", true)
    } else if has("@angular/cli") {
        ("start", "--port {port} --host 127.0.0.1", true)
    } else {
        ("dev", "", false)
    };
    let script = if has_script(script) {
        script
    } else if has_script("start") {
        "start"
    } else {
        return None;
    };
    let manager = if bun {
        PackageManager::Bun
    } else {
        detected.package_manager
    };
    let mut command = match manager {
        PackageManager::Npm => format!("npm run {script}"),
        PackageManager::Pnpm => format!("pnpm {script}"),
        PackageManager::Yarn => format!("yarn {script}"),
        PackageManager::Bun => format!("bun run {script}"),
    };
    if !flags.is_empty() {
        if manager == PackageManager::Npm {
            command.push_str(" --");
        }
        command.push(' ');
        command.push_str(flags);
    }
    Some(Suggestion {
        command,
        known_framework: known,
    })
}

/// The script of a PHP project's `package.json` that builds its CSS while the project runs
/// (design updates BX 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchScript {
    /// The script's name in `package.json`: `watch`, `dev` or `start`.
    pub script: String,
    /// The command that runs it with the folder's package manager: `npm run watch`.
    pub command: String,
}

/// Picks the script that builds a PHP project's CSS while it runs (design updates BX 5): a
/// `watch` script, else a `dev` script whose command does not run `vite` (a Vite dev server
/// is not a file builder), else a `start` script that runs `wp-scripts start`.
///
/// * `detected` - from [`detect`].
///
/// Returns the script and its command, or `None` when `package.json` has no such script.
pub fn watch_script(detected: &Detected) -> Option<WatchScript> {
    let command_of = |name: &str| -> Option<&str> {
        detected
            .scripts
            .iter()
            .find(|(script, _)| script == name)
            .map(|(_, command)| command.as_str())
    };
    let script = if command_of("watch").is_some() {
        "watch"
    } else if command_of("dev").is_some_and(|command| !runs_program(command, "vite")) {
        "dev"
    } else if command_of("start").is_some_and(runs_wp_scripts_start) {
        "start"
    } else {
        return None;
    };
    // A PHP project has Node.js only, so a Bun lockfile still runs through npm.
    let manager = match detected.package_manager {
        PackageManager::Bun => PackageManager::Npm,
        other => other,
    };
    Some(WatchScript {
        script: script.to_owned(),
        command: script_command(manager, script),
    })
}

/// Returns the command that runs a `package.json` script with a package manager.
///
/// * `manager` - the package manager.
/// * `script` - the script's name.
pub fn script_command(manager: PackageManager, script: &str) -> String {
    match manager {
        PackageManager::Npm => format!("npm run {script}"),
        PackageManager::Pnpm => format!("pnpm {script}"),
        PackageManager::Yarn => format!("yarn {script}"),
        PackageManager::Bun => format!("bun run {script}"),
    }
}

/// Returns whether a process command of On start already runs a `package.json` script, as
/// `npm run watch`, `npm run-script watch`, `npm.cmd run watch`, `pnpm watch`, `yarn watch` or
/// `bun run watch` do (it reads commands as the project check does).
/// `npm start` runs the script `start`.
///
/// * `command` - the process command.
/// * `script` - the script's name.
pub fn runs_script(command: &str, script: &str) -> bool {
    crate::project_check::node::scripts_in(command)
        .iter()
        .any(|name| name == script)
}

/// Splits a script command into its words, at spaces and at `&`, `|` and `;`.
///
/// * `command` - the command from `package.json`.
fn command_words(command: &str) -> Vec<&str> {
    command
        .split(|letter: char| letter.is_whitespace() || matches!(letter, '&' | '|' | ';'))
        .filter(|word| !word.is_empty())
        .collect()
}

/// Returns whether a script command runs a program, by the file name of one of its words
/// (`vite`, `node_modules/.bin/vite`).
///
/// * `command` - the command from `package.json`.
/// * `program` - the program's name.
fn runs_program(command: &str, program: &str) -> bool {
    command_words(command).iter().any(|word| {
        let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
        name == program
    })
}

/// Returns whether a script command runs `wp-scripts start`.
///
/// * `command` - the command from `package.json`.
fn runs_wp_scripts_start(command: &str) -> bool {
    command_words(command)
        .windows(2)
        .any(|pair| pair[0].ends_with("wp-scripts") && pair[1] == "start")
}

/// Returns the framework a Node or Bun folder uses, for the Server column ("Next.js",
/// "Hono"), from its dependencies. Meta-frameworks come before the tools they build on.
///
/// * `dependencies` - `dependencies` and `devDependencies` of `package.json`.
///
/// Returns `None` when none is known.
pub fn framework_name(dependencies: &BTreeSet<String>) -> Option<&'static str> {
    const KNOWN: [(&str, &str); 13] = [
        ("next", "Next.js"),
        ("nuxt", "Nuxt"),
        ("astro", "Astro"),
        ("@sveltejs/kit", "SvelteKit"),
        ("@remix-run/dev", "Remix"),
        ("@angular/cli", "Angular"),
        ("@nestjs/core", "NestJS"),
        ("vite", "Vite"),
        ("hono", "Hono"),
        ("elysia", "Elysia"),
        ("fastify", "Fastify"),
        ("koa", "Koa"),
        ("express", "Express"),
    ];
    for (package, name) in KNOWN {
        if dependencies.contains(package) {
            return Some(name);
        }
    }
    None
}

/// Reads `package.json`, or `None` when it is missing or not valid JSON.
fn read_package_json(folder: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(folder.join("package.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Returns whether the folder has a `.php` file at its top level.
fn has_php_files(folder: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("php"))
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-detect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, content) in files {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        folder
    }

    /// Detects a folder whose `package.json` holds these scripts and lockfile.
    fn detect_scripts(name: &str, scripts: &str, lockfile: Option<&str>) -> Detected {
        let package = format!(r#"{{"scripts":{scripts}}}"#);
        let mut files = vec![("composer.json", "{}"), ("package.json", package.as_str())];
        if let Some(lockfile) = lockfile {
            files.push((lockfile, ""));
        }
        let folder = folder_with(name, &files);
        let detected = detect(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        detected
    }

    #[test]
    fn the_watch_script_is_watch_then_a_dev_that_is_not_vite_then_wp_scripts_start() {
        let pick = |scripts: &str| {
            watch_script(&detect_scripts("watch-pick", scripts, None))
                .map(|found| (found.script, found.command))
        };
        let found = |script: &str, command: &str| Some((script.to_owned(), command.to_owned()));
        assert_eq!(
            pick(r#"{"dev":"webpack","watch":"sass --watch a:b"}"#),
            found("watch", "npm run watch")
        );
        assert_eq!(
            pick(r#"{"dev":"webpack --watch"}"#),
            found("dev", "npm run dev")
        );
        assert_eq!(pick(r#"{"dev":"vite"}"#), None);
        assert_eq!(pick(r#"{"dev":"vite build --watch"}"#), None);
        assert_eq!(pick(r#"{"dev":"node_modules/.bin/vite --host"}"#), None);
        assert_eq!(pick(r#"{"dev":"vitest"}"#), found("dev", "npm run dev"));
        assert_eq!(
            pick(r#"{"dev":"vite","start":"wp-scripts start"}"#),
            found("start", "npm run start")
        );
        assert_eq!(pick(r#"{"start":"node server.js"}"#), None);
        assert_eq!(pick(r#"{"build":"tsc"}"#), None);
    }

    #[test]
    fn the_watch_command_follows_the_package_manager() {
        let scripts = r#"{"watch":"gulp"}"#;
        let command = |lockfile: &str| {
            watch_script(&detect_scripts("watch-manager", scripts, Some(lockfile)))
                .map(|found| found.command)
        };
        assert_eq!(command("pnpm-lock.yaml"), Some("pnpm watch".to_owned()));
        assert_eq!(command("yarn.lock"), Some("yarn watch".to_owned()));
        assert_eq!(
            command("package-lock.json"),
            Some("npm run watch".to_owned())
        );
        // A PHP project has no Bun, so it runs through npm.
        assert_eq!(command("bun.lock"), Some("npm run watch".to_owned()));
    }

    #[test]
    fn a_process_that_runs_the_script_is_found() {
        assert!(
            runs_script("npm start", "start"),
            "npm start runs the start script"
        );
        assert!(!runs_script("npm start", "watch"));
        for command in [
            "npm run watch",
            "pnpm watch",
            "pnpm run watch",
            "yarn watch",
            "bun run watch",
            "npm run watch -- --poll",
            "cd theme && npm run watch",
            "npm run-script watch",
            "npm.cmd run watch",
            "NPM run watch",
        ] {
            assert!(runs_script(command, "watch"), "{command}");
        }
        for command in [
            "npm run watch-all",
            "npm run build",
            "php artisan serve",
            "yarn dev",
        ] {
            assert!(!runs_script(command, "watch"), "{command}");
        }
    }

    #[test]
    fn a_laravel_folder_is_php_with_a_public_web_root() {
        let folder = folder_with(
            "laravel",
            &[
                ("composer.json", "{}"),
                ("artisan", ""),
                ("public/index.php", "<?php"),
                (
                    "package.json",
                    r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"7"}}"#,
                ),
            ],
        );
        let detected = detect(&folder);
        assert_eq!(detected.runtime, FolderRuntime::Php);
        assert_eq!(detected.web_root, "public");
        assert!(detected.has_package_json);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_framework_name_prefers_the_meta_framework() {
        let names = |list: &[&str]| -> BTreeSet<String> {
            list.iter().map(|name| (*name).to_owned()).collect()
        };
        assert_eq!(framework_name(&names(&["vite", "nuxt"])), Some("Nuxt"));
        assert_eq!(framework_name(&names(&["vite", "vue"])), Some("Vite"));
        assert_eq!(framework_name(&names(&["hono"])), Some("Hono"));
        assert_eq!(framework_name(&names(&["lodash"])), None);
    }

    #[test]
    fn suggestions_follow_the_framework_and_package_manager() {
        let folder = folder_with(
            "next",
            &[(
                "package.json",
                r#"{"scripts":{"dev":"next dev","build":"next build"},"dependencies":{"next":"16","react":"19"}}"#,
            )],
        );
        let detected = detect(&folder);
        assert_eq!(detected.runtime, FolderRuntime::Node);
        assert_eq!(
            detected.scripts,
            vec![
                ("build".to_owned(), "next build".to_owned()),
                ("dev".to_owned(), "next dev".to_owned())
            ]
        );
        let suggestion = suggest_command(&detected, false).unwrap();
        assert_eq!(suggestion.command, "npm run dev -- -p {port} -H 127.0.0.1");
        assert!(suggestion.known_framework);
        assert_eq!(
            suggest_command(&detected, true).unwrap().command,
            "bun run dev -p {port} -H 127.0.0.1"
        );
        std::fs::write(folder.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(
            suggest_command(&detect(&folder), false).unwrap().command,
            "pnpm dev -p {port} -H 127.0.0.1"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_unknown_app_relies_on_port_and_no_script_means_no_suggestion() {
        let folder = folder_with(
            "express",
            &[
                (
                    "package.json",
                    r#"{"scripts":{"start":"node server.js"},"dependencies":{"express":"5"}}"#,
                ),
                ("bun.lock", ""),
            ],
        );
        let detected = detect(&folder);
        assert_eq!(detected.runtime, FolderRuntime::Bun);
        let suggestion = suggest_command(&detected, true).unwrap();
        assert_eq!(suggestion.command, "bun run start");
        assert!(!suggestion.known_framework);
        std::fs::write(
            folder.join("package.json"),
            r#"{"scripts":{"build":"tsc"}}"#,
        )
        .unwrap();
        assert_eq!(suggest_command(&detect(&folder), true), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
