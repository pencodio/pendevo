//! The choices of New project shared by the app's dialog and the `pendevo create` and
//! `pendevo config` commands (roadmap 22.8): project names from folder names, domains, the
//! builds offered and picked by default, a typed version such as "8.3" read as the newest
//! 8.3.x, and what an Existing folder holds.

use std::path::Path;

use crate::api::Components;
use crate::builds::resolve::is_build_id;
use crate::catalog::{ComponentKind, Release, compare_versions};
use crate::databases::instance::Engine;
use crate::project::Template;
use crate::templates::NodeMinimum;
use crate::templates::detect::{Detected, FolderRuntime, Suggestion, detect, suggest_command};

/// Every template, in the order New project shows them.
pub const TEMPLATES: [Template; 8] = [
    Template::Blank,
    Template::Joomla,
    Template::WordPress,
    Template::Laravel,
    Template::NextJs,
    Template::Nuxt,
    Template::Vite,
    Template::Existing,
];

/// Returns the word `pendevo create --template` takes for a template.
///
/// * `template` - the template.
pub fn template_word(template: Template) -> &'static str {
    match template {
        Template::Blank => "blank",
        Template::Joomla => "joomla",
        Template::WordPress => "wordpress",
        Template::Laravel => "laravel",
        Template::NextJs => "nextjs",
        Template::Nuxt => "nuxt",
        Template::Vite => "vite",
        Template::Existing => "existing",
    }
}

/// Finds the template a word names: its word, or a common spelling of it ("next",
/// "next.js").
///
/// * `word` - the word, in any case.
///
/// Returns the template, or `None` when no template has that name.
pub fn template_from_word(word: &str) -> Option<Template> {
    let word = word.trim().to_lowercase();
    let template = match word.as_str() {
        "next" | "next.js" | "next-js" => Template::NextJs,
        "existing-folder" | "existing_folder" => Template::Existing,
        _ => *TEMPLATES
            .iter()
            .find(|template| template_word(**template) == word)?,
    };
    Some(template)
}

/// Turns a folder name into a project name: lowercase, with other characters as "-".
///
/// * `text` - the folder name.
pub fn name_from(text: &str) -> String {
    let mut name = String::new();
    for character in text.to_lowercase().chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            name.push(character);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    name.trim_matches('-').to_owned()
}

/// Returns the name a template suggests for a new project.
///
/// * `template` - the template.
pub fn suggested_name(template: Template) -> &'static str {
    match template {
        Template::Blank => "site",
        Template::Joomla => "joomla",
        Template::WordPress => "wordpress",
        Template::Laravel => "laravel",
        Template::NextJs => "next-app",
        Template::Nuxt => "nuxt-app",
        Template::Vite => "vite-app",
        Template::Existing => "project",
    }
}

/// Returns `base`, or `base-2`, `base-3`… when a project already has that name.
///
/// * `taken` - whether a project has a name.
/// * `base` - the name to start from.
pub fn free_name(taken: &dyn Fn(&str) -> bool, base: &str) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    let mut number = 2;
    loop {
        let name = format!("{base}-{number}");
        if !taken(&name) {
            return name;
        }
        number += 1;
    }
}

/// Returns the full domain, or why the typed one is not allowed.
///
/// * `typed` - the domain without its suffix. A typed `.<suffix>` ending is accepted too, and
///   a name typed with `.localhost` keeps it (the proxy answers both).
/// * `suffix` - the suffix set in Settings, without its dot.
pub fn full_domain(typed: &str, suffix: &str) -> Result<String, String> {
    let full = crate::domains::with_suffix(typed, suffix);
    let own_ending = format!(".{suffix}");
    let (name, ending) = if let Some(name) = full.strip_suffix(&own_ending) {
        (name, suffix)
    } else if let Some(name) = full.strip_suffix(".localhost") {
        (name, "localhost")
    } else {
        (full.as_str(), suffix)
    };
    let allowed = !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.chars().all(|character| {
                    character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
                })
        });
    if !allowed {
        return Err("The domain may use a-z, 0-9 and -.".to_owned());
    }
    Ok(format!("{name}.{ending}"))
}

/// Reads aliases: separated by commas or spaces, each ending in the suffix (added when
/// missing).
///
/// * `typed` - the text.
/// * `suffix` - the suffix set in Settings, without its dot.
pub fn parse_aliases(typed: &str, suffix: &str) -> Result<Vec<String>, String> {
    let mut aliases = Vec::new();
    for alias in typed.split([',', ' ']) {
        if alias.trim().is_empty() {
            continue;
        }
        let alias = full_domain(alias, suffix)
            .map_err(|_| format!("The alias {} is not a valid name.", alias.trim()))?;
        aliases.push(alias);
    }
    Ok(aliases)
}

/// Returns the database instances a new project starts with until the user picks: Joomla,
/// WordPress and Laravel get the first MySQL instance, else the first MariaDB one.
///
/// * `template` - the template.
/// * `instances` - each instance's name and engine, in the order PenDevo lists them.
pub fn suggested_start_with(template: Template, instances: &[(String, Engine)]) -> Vec<String> {
    if !matches!(
        template,
        Template::Joomla | Template::WordPress | Template::Laravel
    ) {
        return Vec::new();
    }
    for engine in [Engine::Mysql, Engine::Mariadb] {
        if let Some((name, _)) = instances.iter().find(|(_, found)| *found == engine) {
            return vec![name.clone()];
        }
    }
    Vec::new()
}

/// Returns whether a new project starts with live reload on (design updates BX 2): on for
/// WordPress, Joomla, and Blank or Existing folder on PHP; off for Laravel (Vite reloads its
/// pages) and for every Node.js or Bun project (their dev servers have their own hot
/// reload). New project and `pendevo create` both get it through
/// [`build_project`](crate::templates::build_project).
///
/// * `template` - the template.
/// * `is_php` - the project runs on PHP.
///
/// Returns `true` when the switch starts on.
pub fn default_live_reload(template: Template, is_php: bool) -> bool {
    if !is_php {
        return false;
    }
    match template {
        Template::WordPress | Template::Joomla | Template::Blank | Template::Existing => true,
        Template::Laravel | Template::NextJs | Template::Nuxt | Template::Vite => false,
    }
}

/// Returns the URL path prefixes whose pages get no live reload in a new project, and in a
/// project file saved without the list (design updates BX 12): WordPress `/wp-admin` and
/// `/wp-login.php`, Joomla `/administrator`, none for the other templates. New project and
/// `pendevo create` both get it through [`build_project`](crate::templates::build_project).
///
/// * `template` - the template.
///
/// Returns the prefixes, each starting with `/`.
pub fn default_live_skip_paths(template: Template) -> Vec<String> {
    let paths: &[&str] = match template {
        Template::WordPress => &["/wp-admin", "/wp-login.php"],
        Template::Joomla => &["/administrator"],
        Template::Blank
        | Template::Existing
        | Template::Laravel
        | Template::NextJs
        | Template::Nuxt
        | Template::Vite => &[],
    };
    paths.iter().map(|path| (*path).to_owned()).collect()
}

/// One build a new project can get: an installed build, or a release to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinChoice {
    /// The build id of an installed build, or the version of a release to download.
    pub pin: String,
    pub version: String,
    /// It is installed; otherwise it is downloaded when the project is created.
    pub installed: bool,
}

/// Returns the builds New project offers for a component: the usable installed builds,
/// newest first, then the releases of the catalog that are not installed and not from the
/// source's archive.
///
/// * `components` - the installed builds and the catalog.
/// * `kind` - the component.
/// * `minimum` - the oldest Node.js the template runs on; older ones are left out.
pub fn pin_choices(
    components: &Components,
    kind: ComponentKind,
    minimum: Option<NodeMinimum>,
) -> Vec<PinChoice> {
    let new_enough = |version: &str| minimum.is_none_or(|minimum| minimum.allows(version));
    let builds = components.usable_builds(kind);
    let mut choices = Vec::new();
    for build in &builds {
        if !new_enough(&build.version) {
            continue;
        }
        choices.push(PinChoice {
            pin: build.id.clone().unwrap_or_else(|| build.version.clone()),
            version: build.version.clone(),
            installed: true,
        });
    }
    let today = crate::catalog::lifecycle::today();
    for release in components.releases(kind) {
        if release.is_archived(&today)
            || builds.iter().any(|build| build.version == release.version)
            || !new_enough(&release.version)
            || choices.iter().any(|choice| choice.pin == release.version)
        {
            continue;
        }
        choices.push(PinChoice {
            pin: release.version.clone(),
            version: release.version.clone(),
            installed: false,
        });
    }
    choices
}

/// Returns what a new project starts with: the build Settings › Defaults names when it is
/// installed, else the newest installed build, else the newest release in the catalog. A
/// version saved by an older PenDevo that is no longer installed is kept when it can be
/// downloaded.
///
/// * `components` - the installed builds and the catalog.
/// * `kind` - the component.
/// * `setting` - the default from Settings: a build id, an old version, or `None` for
///   Newest.
/// * `minimum` - the oldest Node.js the template runs on; an older default is passed over.
///
/// Returns the pin, or `None` when nothing is installed or in the catalog.
pub fn default_pin(
    components: &Components,
    kind: ComponentKind,
    setting: Option<&str>,
    minimum: Option<NodeMinimum>,
) -> Option<String> {
    let choices = pin_choices(components, kind, minimum);
    if let Some(saved) = setting {
        if let Some(build) = components.build(kind, saved)
            && build.is_usable()
            && let Some(id) = &build.id
            && choices.iter().any(|choice| &choice.pin == id)
        {
            return Some(id.clone());
        }
        if !is_build_id(kind, saved) && choices.iter().any(|choice| choice.pin == saved) {
            return Some(saved.to_owned());
        }
    }
    choices.into_iter().next().map(|choice| choice.pin)
}

/// The PHP extensions compiled into the official Windows builds: always on, never a DLL to
/// turn on (roadmap 22.9, for the `ext-*` a repo requires).
pub const PHP_BUILT_IN_EXTENSIONS: [&str; 27] = [
    "bcmath",
    "calendar",
    "core",
    "ctype",
    "date",
    "dom",
    "filter",
    "hash",
    "iconv",
    "json",
    "libxml",
    "mysqlnd",
    "pcre",
    "pdo",
    "phar",
    "random",
    "readline",
    "reflection",
    "session",
    "simplexml",
    "spl",
    "standard",
    "tokenizer",
    "xml",
    "xmlreader",
    "xmlwriter",
    "zlib",
];

/// What a typed version names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionMatch {
    /// An installed build: switch to it at once.
    Installed { pin: String, version: String },
    /// A release of the catalog: download it first.
    Download(Box<Release>),
    /// Neither: the nearest versions PenDevo has, installed or in the catalog.
    NotFound { nearest: Vec<String> },
}

/// Returns whether a version is the typed one or one of its line: "8.3" matches "8.3.30",
/// "8" matches "8.4.1", "8.3.30" matches only itself.
///
/// * `version` - a full version.
/// * `typed` - what the user typed.
pub fn version_matches(version: &str, typed: &str) -> bool {
    version == typed || version.starts_with(&format!("{typed}."))
}

/// Reads a typed version the way `pendevo create` and `pendevo config` take it: a build id, an
/// exact version, or a version line ("8.3" is the newest 8.3.x). An installed build wins
/// over a download; a release from the source's archive is taken only when no other
/// release of the line is in the catalog.
///
/// * `components` - the installed builds and the catalog.
/// * `kind` - the component.
/// * `typed` - what the user typed.
pub fn match_version(components: &Components, kind: ComponentKind, typed: &str) -> VersionMatch {
    let typed = typed.trim().trim_start_matches(['v', 'V']);
    if let Some(build) = components.build(kind, typed)
        && build.is_usable()
        && let Some(id) = &build.id
    {
        return VersionMatch::Installed {
            pin: id.clone(),
            version: build.version.clone(),
        };
    }
    // usable_builds is newest first.
    if let Some(build) = components
        .usable_builds(kind)
        .into_iter()
        .find(|build| version_matches(&build.version, typed))
        && let Some(id) = &build.id
    {
        return VersionMatch::Installed {
            pin: id.clone(),
            version: build.version.clone(),
        };
    }
    let releases: Vec<&Release> = components
        .releases(kind)
        .into_iter()
        .filter(|release| version_matches(&release.version, typed))
        .collect();
    let today = crate::catalog::lifecycle::today();
    let current = releases.iter().find(|release| !release.is_archived(&today));
    if let Some(release) = current.or(releases.first()) {
        // A version with both builds downloads the x64 one, as Install component picks it
        // first (roadmap 42.9).
        let x64 = releases.iter().find(|other| {
            other.version == release.version
                && other.arch == crate::builds::Arch::X64
                && other.is_archived(&today) == release.is_archived(&today)
        });
        return VersionMatch::Download(Box::new((*x64.unwrap_or(release)).clone()));
    }
    VersionMatch::NotFound {
        nearest: nearest_versions(components, kind, typed),
    }
}

/// Picks the build a version range from the repo allows (roadmap 22.9): the build Settings ›
/// Defaults names when the range allows it, else the newest installed build it allows, else
/// the newest release of the catalog it allows (one from the source's archive only when no
/// other fits). An installed build always comes before a download.
///
/// * `components` - the installed builds and the catalog.
/// * `kind` - the component.
/// * `allows` - whether the range allows a version.
/// * `setting` - the default from Settings, if any.
///
/// Returns the build, or `None` when nothing PenDevo has fits.
pub fn pick_in_range(
    components: &Components,
    kind: ComponentKind,
    allows: &dyn Fn(&str) -> bool,
    setting: Option<&str>,
) -> Option<VersionMatch> {
    let installed = |pin: &String, version: &String| VersionMatch::Installed {
        pin: pin.clone(),
        version: version.clone(),
    };
    if let Some(saved) = setting
        && let Some(build) = components.build(kind, saved)
        && build.is_usable()
        && let Some(id) = &build.id
        && allows(&build.version)
    {
        return Some(installed(id, &build.version));
    }
    // usable_builds is newest first.
    for build in components.usable_builds(kind) {
        if let Some(id) = &build.id
            && allows(&build.version)
        {
            return Some(installed(id, &build.version));
        }
    }
    let releases: Vec<&Release> = components
        .releases(kind)
        .into_iter()
        .filter(|release| allows(&release.version))
        .collect();
    let today = crate::catalog::lifecycle::today();
    let current = releases.iter().find(|release| !release.is_archived(&today));
    current
        .or(releases.first())
        .map(|release| VersionMatch::Download(Box::new((*release).clone())))
}

/// How many versions [`nearest_versions`] gives.
const NEAREST: usize = 5;

/// Returns the versions PenDevo has nearest to a typed one: installed or in the catalog,
/// those sharing the longest start with it first, newest first within that.
///
/// * `components` - the installed builds and the catalog.
/// * `kind` - the component.
/// * `typed` - what the user typed.
pub fn nearest_versions(components: &Components, kind: ComponentKind, typed: &str) -> Vec<String> {
    let mut versions: Vec<String> = components.installed_versions(kind);
    for release in components.releases(kind) {
        if !versions.contains(&release.version) {
            versions.push(release.version.clone());
        }
    }
    let typed_parts: Vec<&str> = typed.split('.').collect();
    let shared = |version: &str| {
        version
            .split('.')
            .zip(typed_parts.iter())
            .take_while(|(part, typed_part)| part == *typed_part)
            .count()
    };
    versions.sort_by(|first, second| {
        shared(second)
            .cmp(&shared(first))
            .then_with(|| compare_versions(second, first))
    });
    versions.truncate(NEAREST);
    versions
}

/// What an Existing folder holds, for `pendevo create` (owner, 2026-12-05).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderKind {
    /// `composer.json` or PHP files: a PHP project. `package_json` asks for a Node.js too.
    Php { package_json: bool },
    /// A `package.json` without PHP: a Node.js or Bun app, with the start command its
    /// scripts suggest (`None` without a dev or start script).
    Js {
        bun: bool,
        suggestion: Option<Suggestion>,
        /// The framework, such as "Astro", when it is known.
        framework: Option<&'static str>,
    },
    /// HTML files and nothing PenDevo runs: served as static files.
    Static,
    /// A project of a language PenDevo does not run; each entry names it and the file found,
    /// such as "Python (requirements.txt)".
    Foreign { found: Vec<String> },
    /// Nothing PenDevo can serve.
    Nothing,
}

/// The files that mark a project of another language, and the language.
const FOREIGN_MARKERS: [(&str, &str); 14] = [
    ("requirements.txt", "Python"),
    ("pyproject.toml", "Python"),
    ("setup.py", "Python"),
    ("Pipfile", "Python"),
    ("manage.py", "Python"),
    ("go.mod", "Go"),
    ("Gemfile", "Ruby"),
    ("Cargo.toml", "Rust"),
    ("pom.xml", "Java"),
    ("build.gradle", "Java"),
    ("build.gradle.kts", "Kotlin"),
    ("mix.exs", "Elixir"),
    ("pubspec.yaml", "Dart"),
    ("deno.json", "Deno"),
];

/// The extensions that mark a .NET project.
const DOTNET_EXTENSIONS: [&str; 3] = ["csproj", "fsproj", "sln"];

/// Reads what an Existing folder holds.
///
/// * `folder` - the folder.
///
/// Returns what it is, with what [`detect`] found.
pub fn examine_folder(folder: &Path) -> (FolderKind, Detected) {
    let detected = detect(folder);
    let names = top_level_names(folder);
    let has = |name: &str| names.iter().any(|found| found.eq_ignore_ascii_case(name));
    let php = detected.has_composer
        || names
            .iter()
            .any(|name| name.to_lowercase().ends_with(".php"))
        || folder.join("public").join("index.php").is_file();
    if php {
        let kind = FolderKind::Php {
            package_json: detected.has_package_json,
        };
        return (kind, detected);
    }
    let mut found: Vec<String> = Vec::new();
    for (file, language) in FOREIGN_MARKERS {
        if has(file) {
            found.push(format!("{language} ({file})"));
        }
    }
    for name in &names {
        let lower = name.to_lowercase();
        if DOTNET_EXTENSIONS
            .iter()
            .any(|extension| lower.ends_with(&format!(".{extension}")))
        {
            found.push(format!(".NET ({name})"));
        }
    }
    if !found.is_empty() {
        return (FolderKind::Foreign { found }, detected);
    }
    if detected.has_package_json {
        let bun = detected.runtime == FolderRuntime::Bun;
        let kind = FolderKind::Js {
            bun,
            suggestion: suggest_command(&detected, bun),
            framework: crate::templates::detect::framework_name(&detected.dependencies),
        };
        return (kind, detected);
    }
    let html = names.iter().any(|name| {
        let lower = name.to_lowercase();
        lower.ends_with(".html") || lower.ends_with(".htm")
    });
    if html {
        return (FolderKind::Static, detected);
    }
    (FolderKind::Nothing, detected)
}

/// Returns the names of the files at the top of a folder.
///
/// * `folder` - the folder.
fn top_level_names(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        if entry.path().is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::InstalledComponent;
    use crate::builds::detect::Health;

    fn folder_with(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-choices-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, content) in files {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        folder
    }

    fn build(kind: ComponentKind, id: &str, version: &str) -> InstalledComponent {
        InstalledComponent {
            kind,
            id: Some(id.to_owned()),
            folder_name: format!("{id}-folder"),
            folder: std::path::PathBuf::from(id),
            version: version.to_owned(),
            build: String::new(),
            added_by_hand: false,
            health: Health::Ready,
            folder_name_says: None,
            xdebug: None,
            php_extensions: Vec::new(),
            pecl_offers: Vec::new(),
            corepack: false,
            size_bytes: 0,
            used_by_projects: Vec::new(),
            used_by_instances: Vec::new(),
            used_by_proxy: false,
            used_by_adminer: false,
            on_terminal_path: false,
        }
    }

    fn release(kind: ComponentKind, version: &str, archived: bool) -> Release {
        serde_json::from_value(serde_json::json!({
            "kind": kind,
            "version": version,
            "urls": [format!("https://example.com/{version}.zip")],
            "sha256": "0".repeat(64),
            "archived": archived,
        }))
        .unwrap()
    }

    fn components() -> Components {
        Components {
            installed: vec![
                build(ComponentKind::Php, "php-aaaa", "8.3.20"),
                build(ComponentKind::Php, "php-bbbb", "8.4.15"),
            ],
            catalog: vec![
                release(ComponentKind::Php, "8.3.30", false),
                release(ComponentKind::Php, "8.4.15", false),
                release(ComponentKind::Php, "8.5.2", false),
                release(ComponentKind::Php, "7.4.33", true),
            ],
            ..Components::default()
        }
    }

    #[test]
    fn a_version_line_takes_an_installed_build_before_a_download() {
        let components = components();
        assert_eq!(
            match_version(&components, ComponentKind::Php, "8.3"),
            VersionMatch::Installed {
                pin: "php-aaaa".to_owned(),
                version: "8.3.20".to_owned()
            }
        );
        assert_eq!(
            match_version(&components, ComponentKind::Php, "php-bbbb"),
            VersionMatch::Installed {
                pin: "php-bbbb".to_owned(),
                version: "8.4.15".to_owned()
            }
        );
        let VersionMatch::Download(release) =
            match_version(&components, ComponentKind::Php, "8.3.30")
        else {
            panic!("8.3.30 is in the catalog");
        };
        assert_eq!(release.version, "8.3.30");
        let VersionMatch::Download(release) = match_version(&components, ComponentKind::Php, "8.5")
        else {
            panic!("8.5 is in the catalog");
        };
        assert_eq!(release.version, "8.5.2");
        // A version with an x86 and an x64 build downloads the x64 one (roadmap 42.9).
        let mut both = components.clone();
        let mut x86 = super::tests::release(ComponentKind::Php, "8.5.2", false);
        x86.arch = crate::builds::Arch::X86;
        both.catalog.insert(0, x86);
        let VersionMatch::Download(picked) = match_version(&both, ComponentKind::Php, "8.5") else {
            panic!("8.5 is in the catalog");
        };
        assert_eq!(picked.arch, crate::builds::Arch::X64);
        // An archived release is taken when asked for.
        assert!(matches!(
            match_version(&components, ComponentKind::Php, "7.4"),
            VersionMatch::Download(_)
        ));
        let VersionMatch::NotFound { nearest } =
            match_version(&components, ComponentKind::Php, "8.2")
        else {
            panic!("8.2 is nowhere");
        };
        assert_eq!(nearest[0], "8.5.2", "{nearest:?}");
        assert!(nearest.contains(&"8.3.20".to_owned()), "{nearest:?}");
        // "8" is not "8.1" of an "81" version.
        assert!(!version_matches("81.0.1", "8"));
        assert!(version_matches("8.0.1", "8"));
    }

    #[test]
    fn a_range_takes_an_installed_build_before_a_newer_download() {
        let components = components();
        let caret = crate::templates::versions::VersionRange::parse(
            "^8.3",
            crate::templates::versions::Dialect::Composer,
        )
        .unwrap();
        let allows = |version: &str| caret.allows(version);
        // 8.5.2 is newer, but 8.4.15 is installed.
        assert_eq!(
            pick_in_range(&components, ComponentKind::Php, &allows, None),
            Some(VersionMatch::Installed {
                pin: "php-bbbb".to_owned(),
                version: "8.4.15".to_owned()
            })
        );
        // The Settings default wins when the range allows it.
        assert_eq!(
            pick_in_range(&components, ComponentKind::Php, &allows, Some("php-aaaa")),
            Some(VersionMatch::Installed {
                pin: "php-aaaa".to_owned(),
                version: "8.3.20".to_owned()
            })
        );
        let line = crate::templates::versions::VersionRange::line("8.5").unwrap();
        let Some(VersionMatch::Download(release)) = pick_in_range(
            &components,
            ComponentKind::Php,
            &|version: &str| line.allows(version),
            None,
        ) else {
            panic!("8.5 is in the catalog");
        };
        assert_eq!(release.version, "8.5.2");
        let old = crate::templates::versions::VersionRange::line("7.4").unwrap();
        assert!(matches!(
            pick_in_range(
                &components,
                ComponentKind::Php,
                &|version: &str| old.allows(version),
                None
            ),
            Some(VersionMatch::Download(_))
        ));
        let none = crate::templates::versions::VersionRange::line("5.6").unwrap();
        assert_eq!(
            pick_in_range(
                &components,
                ComponentKind::Php,
                &|version: &str| none.allows(version),
                None
            ),
            None
        );
    }

    #[test]
    fn defaults_follow_settings_then_the_newest_build_then_the_catalog() {
        let components = components();
        assert_eq!(
            default_pin(&components, ComponentKind::Php, None, None).as_deref(),
            Some("php-bbbb")
        );
        assert_eq!(
            default_pin(&components, ComponentKind::Php, Some("php-aaaa"), None).as_deref(),
            Some("php-aaaa")
        );
        // A removed build named in Settings falls back to the newest one.
        assert_eq!(
            default_pin(&components, ComponentKind::Php, Some("php-gone1"), None).as_deref(),
            Some("php-bbbb")
        );
        let choices = pin_choices(&components, ComponentKind::Php, None);
        let pins: Vec<&str> = choices.iter().map(|choice| choice.pin.as_str()).collect();
        assert_eq!(pins, ["php-bbbb", "php-aaaa", "8.5.2", "8.3.30"]);
        assert_eq!(
            default_pin(&Components::default(), ComponentKind::Php, None, None),
            None
        );
    }

    #[test]
    fn names_domains_and_templates_are_read_as_new_project_does() {
        assert_eq!(name_from("My Shop_2"), "my-shop-2");
        assert_eq!(name_from("--Blog--"), "blog");
        let taken = |name: &str| name == "site" || name == "site-2";
        assert_eq!(free_name(&taken, "site"), "site-3");
        assert_eq!(full_domain("Shop", "test").unwrap(), "shop.test");
        assert_eq!(
            full_domain("shop.localhost", "test").unwrap(),
            "shop.localhost"
        );
        assert!(full_domain("sh op", "test").is_err());
        assert_eq!(
            parse_aliases("a, b.test", "test").unwrap(),
            vec!["a.test".to_owned(), "b.test".to_owned()]
        );
        assert_eq!(template_from_word("Next.js"), Some(Template::NextJs));
        assert_eq!(template_from_word("wordpress"), Some(Template::WordPress));
        assert_eq!(template_from_word("rails"), None);
        for template in TEMPLATES {
            assert_eq!(template_from_word(template_word(template)), Some(template));
        }
        let instances = vec![
            ("redis-8".to_owned(), Engine::Redis),
            ("mariadb-11".to_owned(), Engine::Mariadb),
        ];
        assert_eq!(
            suggested_start_with(Template::Laravel, &instances),
            vec!["mariadb-11".to_owned()]
        );
        assert!(suggested_start_with(Template::NextJs, &instances).is_empty());
    }

    #[test]
    fn folders_are_php_node_static_foreign_or_nothing() {
        let php = folder_with("php", &[("index.php", "<?php"), ("package.json", "{}")]);
        assert_eq!(
            examine_folder(&php).0,
            FolderKind::Php { package_json: true }
        );
        let python = folder_with(
            "python",
            &[("requirements.txt", "flask"), ("package.json", "{}")],
        );
        assert_eq!(
            examine_folder(&python).0,
            FolderKind::Foreign {
                found: vec!["Python (requirements.txt)".to_owned()]
            }
        );
        let go = folder_with("go", &[("go.mod", "module x"), ("App.csproj", "")]);
        let FolderKind::Foreign { found } = examine_folder(&go).0 else {
            panic!("go is foreign");
        };
        assert!(found.contains(&"Go (go.mod)".to_owned()), "{found:?}");
        assert!(found.contains(&".NET (App.csproj)".to_owned()), "{found:?}");
        let html = folder_with("html", &[("index.html", "<h1>hi</h1>")]);
        assert_eq!(examine_folder(&html).0, FolderKind::Static);
        let astro = folder_with(
            "astro",
            &[(
                "package.json",
                r#"{"scripts":{"dev":"astro dev"},"dependencies":{"astro":"5"}}"#,
            )],
        );
        let FolderKind::Js {
            bun,
            suggestion,
            framework,
        } = examine_folder(&astro).0
        else {
            panic!("astro is a Node app");
        };
        assert!(!bun);
        assert_eq!(framework, Some("Astro"));
        assert!(suggestion.unwrap().known_framework);
        let scriptless = folder_with("scriptless", &[("package.json", r#"{"scripts":{}}"#)]);
        assert!(matches!(
            examine_folder(&scriptless).0,
            FolderKind::Js {
                suggestion: None,
                ..
            }
        ));
        let empty = folder_with("empty", &[]);
        assert_eq!(examine_folder(&empty).0, FolderKind::Nothing);
        for folder in [php, python, go, html, astro, scriptless, empty] {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}
