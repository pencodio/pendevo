//! The project commands over the command pipe (roadmap 22.8): `pendevo create` works out a new
//! project as New project does and creates it, `pendevo config` prints or changes a project's
//! settings as Save in the app does, and `pendevo delete` deletes one as Delete does. Each sends
//! the command the app sends and follows the snapshot until the work ends; nothing here
//! does the work itself. Downloads the user's command needs go through Install, as in New
//! project, and are reported as progress lines.
//!
//! Each choice of a create carries where it came from (`--php`, `default`, `folder`, or a
//! repo file such as `composer.json require ^8.2`). In an existing folder the choices come
//! from the repo's own files first (roadmap 22.9): builds, extensions, the package manager,
//! and the database instances, Mailpit and database `.env.example` names, with `--write-env`
//! filling `.env`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::api::{
    Command, CoreHandle, CreateProject, InstanceStatus, NoticeLevel, ProjectStatus, ProjectView,
    RuntimeRequest, Snapshot, TaskKind, TaskState,
};
use crate::catalog::{ComponentKind, Release};
use crate::command_pipe::answers::{
    describe, find_project, instance_version, project_status_word, proxy_url,
};
use crate::command_pipe::components::{
    check_sources, missing_version, php_extensions, refresh_missing,
};
use crate::command_pipe::databases::{NewDatabaseRequest, create_database};
use crate::command_pipe::protocol::{
    BuildChoices, Choice, ConfigChanges, CreateChoices, CreatePlan, CreateRequest, DatabaseTarget,
    EnvPlan, ExtensionChange, Failure, FailureKind, PlannedBuild, PlannedExtension, PlannedService,
    Progress, ProjectConfig, TemplateChoice,
};
use crate::command_pipe::server::closing_failure;
use crate::databases::connection::{Login, login_for};
use crate::databases::instance::{Engine, suggest_name};
use crate::ports::Port;
use crate::project::{
    Commands, InstallStep, JsEngine, JsRuntime, PhpRuntime, ProcessCommand, Project, ProjectId,
    Runtime, Template, WebServer,
};
use crate::settings::WebServerKind;
use crate::templates::choices::{
    FolderKind, PHP_BUILT_IN_EXTENSIONS, TEMPLATES, VersionMatch, default_pin, examine_folder,
    free_name, full_domain, match_version, name_from, nearest_versions, pick_in_range, pin_choices,
    suggested_name, suggested_start_with, template_from_word, template_word, version_matches,
};
use crate::templates::detect::PackageManager;
use crate::templates::env_file::{
    database_values, mailpit_values, meilisearch_values, redis_values, write_env,
};
use crate::templates::repo::{RepoNeeds, ServiceKind, VersionRule, read_repo};
use crate::templates::versions::{VersionRange, range_floor};
use crate::templates::{
    NodeMinimum, ViteFlavour, default_commands, needs_php, node_minimum, template_label,
};

/// How often the snapshot is checked while waiting.
const POLL: Duration = Duration::from_millis(100);

/// The shortest time between two progress lines of the same step.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);

/// How long a save waits for the app's notice.
const SAVE_WAIT: Duration = Duration::from_secs(15);

/// How long a finished install waits for its build to show in the snapshot.
const SCAN_WAIT: Duration = Duration::from_secs(30);

/// The process name a `--command` gets when the project has no app process yet.
const COMMAND_NAME: &str = "dev";

/// The warning of a start command PenDevo cannot add the port to.
const PORT_WARNING: &str = "PenDevo does not know this framework, so it cannot add the port to \
     the start command: make sure the app listens on the port in the PORT variable (PenDevo \
     sets it), or give the command with --command and {port} where the port goes.";

/// Makes a refusal: PenDevo does not do this, and the message says what to do instead.
///
/// * `message` - what is wrong and what to do.
fn refused(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Refused, message)
}

/// Makes the failure of work that ran and failed or did not end in time.
///
/// * `message` - what went wrong and what to do.
fn failed(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Failed, message)
}

/// Returns the component of a web server.
///
/// * `kind` - Apache or Nginx.
fn server_component(kind: WebServerKind) -> ComponentKind {
    match kind {
        WebServerKind::Apache => ComponentKind::Apache,
        WebServerKind::Nginx => ComponentKind::Nginx,
    }
}

/// Returns the component of a Node.js or Bun runtime.
///
/// * `engine` - Node.js or Bun.
fn engine_component(engine: JsEngine) -> ComponentKind {
    match engine {
        JsEngine::Node => ComponentKind::Node,
        JsEngine::Bun => ComponentKind::Bun,
    }
}

/// Returns the word of a web server: `apache` or `nginx`.
///
/// * `kind` - the web server.
fn server_word(kind: WebServerKind) -> &'static str {
    match kind {
        WebServerKind::Apache => "apache",
        WebServerKind::Nginx => "nginx",
    }
}

/// Reads `--web-server KIND[@VERSION]`.
///
/// * `typed` - what the user typed.
///
/// Returns the web server and the version typed, if any.
pub fn parse_web_server(typed: &str) -> Result<(WebServerKind, Option<String>), String> {
    let (kind, version) = match typed.split_once('@') {
        Some((kind, version)) => (kind, Some(version.trim().to_owned())),
        None => (typed, None),
    };
    let kind = match kind.trim().to_lowercase().as_str() {
        "apache" | "httpd" => WebServerKind::Apache,
        "nginx" => WebServerKind::Nginx,
        _ => {
            return Err(format!(
                "--web-server takes apache or nginx, optionally with a version: \
                 --web-server nginx@1.28, not \"{typed}\"."
            ));
        }
    };
    let version = version.filter(|version| !version.is_empty());
    Ok((kind, version))
}

/// A build picked for a project.
#[derive(Debug, Clone)]
struct Picked {
    /// The build id, or the version to download.
    pin: String,
    version: String,
    /// The release to download first, when it is not installed.
    download: Option<Release>,
    from: String,
}

impl Picked {
    /// Returns the build as the plan lists it.
    ///
    /// * `kind` - the component.
    fn planned(&self, kind: ComponentKind) -> PlannedBuild {
        PlannedBuild {
            component: kind.display_name().to_owned(),
            version: self.version.clone(),
            download: self.download.is_some(),
            size_bytes: self.download.as_ref().and_then(|release| release.size),
            from: self.from.clone(),
        }
    }
}

/// Picks the build a typed version names: an installed one, or a release to download.
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `typed` - what the user typed.
/// * `option` - the option it came with, such as `--php`.
///
/// Returns the build, or a not-found failure with the nearest versions and the steps to add
/// one by hand.
fn pick_typed(
    snapshot: &Snapshot,
    kind: ComponentKind,
    typed: &str,
    option: &str,
) -> Result<Picked, Failure> {
    match match_version(&snapshot.components, kind, typed) {
        VersionMatch::Installed { pin, version } => Ok(Picked {
            pin,
            version,
            download: None,
            from: option.to_owned(),
        }),
        VersionMatch::Download(release) => Ok(Picked {
            pin: release.version.clone(),
            version: release.version.clone(),
            download: Some(*release),
            from: option.to_owned(),
        }),
        VersionMatch::NotFound { nearest } => Err(missing_version(snapshot, kind, typed, &nearest)),
    }
}

/// Turns what a lookup found into a picked build.
///
/// * `found` - an installed build or a release to download.
/// * `from` - where the choice comes from.
///
/// Returns the build, or `None` for a version that was not found.
fn picked_from(found: VersionMatch, from: String) -> Option<Picked> {
    match found {
        VersionMatch::Installed { pin, version } => Some(Picked {
            pin,
            version,
            download: None,
            from,
        }),
        VersionMatch::Download(release) => Some(Picked {
            pin: release.version.clone(),
            version: release.version.clone(),
            download: Some(*release),
            from,
        }),
        VersionMatch::NotFound { .. } => None,
    }
}

/// Picks the build the repo's version ranges allow (roadmap 22.9): one that fits all of
/// them, an installed build before a download. When none fits them all, the last ranges
/// (the least binding) are left out one by one, with a warning each.
///
/// * `snapshot` - the components and settings.
/// * `kind` - the component.
/// * `rules` - the ranges, most binding first.
/// * `setting` - the default from Settings › Defaults, taken when the ranges allow it.
/// * `warnings` - gets a line for each range left out.
///
/// Returns the build, `None` when the repo names no range, or a not-found failure when not
/// even the first range fits anything PenDevo has.
fn pick_by_rules(
    snapshot: &Snapshot,
    kind: ComponentKind,
    rules: &[VersionRule],
    setting: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<Option<Picked>, Failure> {
    if rules.is_empty() {
        return Ok(None);
    }
    for count in (1..=rules.len()).rev() {
        let used = &rules[..count];
        let allows = |version: &str| used.iter().all(|rule| rule.range.allows(version));
        let Some(found) = pick_in_range(&snapshot.components, kind, &allows, setting) else {
            continue;
        };
        let from: Vec<String> = used.iter().map(VersionRule::describe).collect();
        for dropped in &rules[count..] {
            warnings.push(format!(
                "{} was left out: no {} build PenDevo has fits it together with {}.",
                dropped.describe(),
                kind.display_name(),
                from.join(", ")
            ));
        }
        return Ok(picked_from(found, from.join(", ")));
    }
    let first = &rules[0];
    let nearest = nearest_versions(&snapshot.components, kind, &range_floor(&first.text));
    Err(missing_version(
        snapshot,
        kind,
        &format!("{} ({})", first.text, first.source),
        &nearest,
    ))
}

/// Returns whether anything PenDevo has fits the first range of the repo, so a create knows
/// to check the component's source first (roadmap 22.8a).
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `rules` - the ranges, most binding first.
fn first_rule_fits(snapshot: &Snapshot, kind: ComponentKind, rules: &[VersionRule]) -> bool {
    let Some(first) = rules.first() else {
        return true;
    };
    let allows = |version: &str| first.range.allows(version);
    pick_in_range(&snapshot.components, kind, &allows, None).is_some()
}

/// Returns the versions a create names, with their component, for the check of the ones
/// PenDevo does not list yet.
///
/// * `request` - what `pendevo create` asked for.
fn create_versions(request: &CreateRequest) -> Vec<(ComponentKind, String)> {
    let mut versions = Vec::new();
    if let Some(php) = &request.php {
        versions.push((ComponentKind::Php, php.clone()));
    }
    if let Some(node) = &request.node
        && !node.eq_ignore_ascii_case("none")
    {
        versions.push((ComponentKind::Node, node.clone()));
    }
    if let Some(bun) = &request.bun {
        versions.push((ComponentKind::Bun, bun.clone()));
    }
    if let Some(js) = &request.js
        && let Some(version) = &js.version
    {
        let kind = if js.engine.eq_ignore_ascii_case("bun") {
            ComponentKind::Bun
        } else {
            ComponentKind::Node
        };
        versions.push((kind, version.clone()));
    }
    if let Some(typed) = &request.web_server
        && let Ok((kind, Some(version))) = parse_web_server(typed)
    {
        versions.push((server_component(kind), version));
    }
    versions
}

/// Returns the versions a config change names, with their component, for the check of the
/// ones PenDevo does not list yet.
///
/// * `changes` - what `pendevo config` changes.
fn config_versions(changes: &ConfigChanges) -> Vec<(ComponentKind, String)> {
    let mut versions = Vec::new();
    if let Some(php) = &changes.php {
        versions.push((ComponentKind::Php, php.clone()));
    }
    if let Some(node) = &changes.node
        && !node.eq_ignore_ascii_case("none")
    {
        versions.push((ComponentKind::Node, node.clone()));
    }
    if let Some(bun) = &changes.bun {
        versions.push((ComponentKind::Bun, bun.clone()));
    }
    if let Some(typed) = &changes.web_server
        && let Ok((kind, Some(version))) = parse_web_server(typed)
    {
        versions.push((server_component(kind), version));
    }
    versions
}

/// Picks the build a project gets when no version is typed: the one Settings › Defaults
/// names, the newest installed, or the newest in the catalog.
///
/// * `snapshot` - the components and settings.
/// * `kind` - the component.
/// * `minimum` - the oldest Node.js the template runs on.
/// * `from` - where the choice comes from, for the plan.
///
/// Returns the build, or a refusal when nothing is installed or in the catalog.
fn pick_default(
    snapshot: &Snapshot,
    kind: ComponentKind,
    minimum: Option<NodeMinimum>,
    from: &str,
) -> Result<Picked, Failure> {
    let defaults = &snapshot.settings.defaults;
    let setting = match kind {
        ComponentKind::Php => defaults.php.as_deref(),
        ComponentKind::Apache => defaults.apache.as_deref(),
        ComponentKind::Nginx => defaults.nginx.as_deref(),
        ComponentKind::Node => defaults.node.as_deref(),
        ComponentKind::Bun => defaults.bun.as_deref(),
        _ => None,
    };
    let Some(pin) = default_pin(&snapshot.components, kind, setting, minimum) else {
        return Err(refused(format!(
            "No {} build is installed or in PenDevo's catalog. Check for new versions on \
             PenDevo's Components page, then run the command again.",
            kind.display_name()
        )));
    };
    let components = &snapshot.components;
    match components.build(kind, &pin) {
        Some(build) if build.is_usable() => Ok(Picked {
            version: build.version.clone(),
            pin,
            download: None,
            from: from.to_owned(),
        }),
        _ => {
            let release = components
                .releases(kind)
                .into_iter()
                .find(|release| release.version == pin)
                .cloned();
            Ok(Picked {
                version: pin.clone(),
                pin,
                download: release,
                from: from.to_owned(),
            })
        }
    }
}

/// Checks that a Node.js build is new enough for a template.
///
/// * `picked` - the Node.js build.
/// * `template` - the template.
fn check_node_minimum(picked: &Picked, template: Template) -> Result<(), Failure> {
    if let Some(minimum) = node_minimum(template)
        && !minimum.allows(&picked.version)
    {
        return Err(refused(format!(
            "The {} template needs Node.js {}, and {} is older. Pick a newer one with --node \
             (pendevo create --list shows them).",
            template_label(template),
            minimum.text,
            picked.version
        )));
    }
    Ok(())
}

/// Returns an instance's name as PenDevo knows it, read in any case.
///
/// * `snapshot` - the instances.
/// * `names` - the names typed.
///
/// Returns the names, or a not-found failure for one no instance has.
fn known_instances(snapshot: &Snapshot, names: &[String]) -> Result<Vec<String>, Failure> {
    let mut known = Vec::new();
    for name in names {
        let Some(view) = snapshot
            .instances
            .iter()
            .find(|view| view.name().eq_ignore_ascii_case(name.trim()))
        else {
            return Err(Failure::new(
                FailureKind::NotFound,
                format!(
                    "There is no database instance named {name}. Run pendevo list to see them, \
                     or add one on PenDevo's Databases page."
                ),
            ));
        };
        if !known.iter().any(|found: &String| found == view.name()) {
            known.push(view.name().to_owned());
        }
    }
    Ok(known)
}

/// Returns whether two paths name the same folder, in any case.
///
/// * `first`, `second` - the paths.
fn same_folder(first: &Path, second: &Path) -> bool {
    let text = |path: &Path| {
        path.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    text(first) == text(second)
}

/// Returns the words of the install steps, as On start runs them. `composer install` is
/// left out for a folder without `composer.json`, where On start skips it.
///
/// * `commands` - the On start commands.
/// * `folder` - the project folder, when its files are there to look at; `None` for a
///   template that writes them.
fn install_words(commands: &Commands, folder: Option<&Path>) -> Vec<String> {
    let has_composer = folder.is_none_or(|folder| folder.join("composer.json").is_file());
    commands
        .install
        .iter()
        .filter(|step| **step != InstallStep::Composer || has_composer)
        .map(|step| {
            match step {
                InstallStep::Composer => "composer install",
                InstallStep::Node => "npm install (or pnpm, yarn by the lockfile)",
                InstallStep::Bun => "bun install",
            }
            .to_owned()
        })
        .collect()
}

/// Returns the app processes as `name: command` lines.
///
/// * `commands` - the On start commands.
fn process_lines(commands: &Commands) -> Vec<String> {
    commands
        .processes
        .iter()
        .map(|process| format!("{}: {}", process.name, process.command))
        .collect()
}

/// Returns the runtime word of a project: `php`, `node` or `bun`.
///
/// * `runtime` - the runtime.
fn runtime_word(runtime: &Runtime) -> &'static str {
    match runtime {
        Runtime::Php(_) => "php",
        Runtime::Js(js) => match js.engine {
            JsEngine::Node => "node",
            JsEngine::Bun => "bun",
        },
    }
}

/// Builds the answer of `pendevo create --list`.
///
/// * `snapshot` - the engine's latest snapshot.
pub(super) fn create_choices(snapshot: &Snapshot) -> CreateChoices {
    let templates = TEMPLATES
        .iter()
        .map(|template| TemplateChoice {
            word: template_word(*template).to_owned(),
            label: template_label(*template).to_owned(),
            runtime: match needs_php(*template) {
                Some(true) => "php",
                Some(false) => "js",
                None => "any",
            }
            .to_owned(),
        })
        .collect();
    let defaults = &snapshot.settings.defaults;
    let mut builds = Vec::new();
    for (kind, setting) in [
        (ComponentKind::Php, &defaults.php),
        (ComponentKind::Apache, &defaults.apache),
        (ComponentKind::Nginx, &defaults.nginx),
        (ComponentKind::Node, &defaults.node),
        (ComponentKind::Bun, &defaults.bun),
    ] {
        let choices = pin_choices(&snapshot.components, kind, None);
        let default =
            default_pin(&snapshot.components, kind, setting.as_deref(), None).map(|pin| {
                choices
                    .iter()
                    .find(|choice| choice.pin == pin)
                    .map(|choice| choice.version.clone())
                    .unwrap_or(pin)
            });
        builds.push(BuildChoices {
            component: kind.display_name().to_owned(),
            installed: choices
                .iter()
                .filter(|choice| choice.installed)
                .map(|choice| choice.version.clone())
                .collect(),
            downloadable: choices
                .iter()
                .filter(|choice| !choice.installed)
                .map(|choice| choice.version.clone())
                .collect(),
            default,
        });
    }
    CreateChoices {
        templates,
        projects_folder: snapshot.folders.projects.clone(),
        builds,
        instances: snapshot
            .instances
            .iter()
            .map(|view| view.name().to_owned())
            .collect(),
    }
}

/// What a create does with one database instance (roadmap 22.9).
#[derive(Debug, Clone)]
enum InstanceStep {
    /// Use an instance that fits; it is started when a database is made on it.
    Reuse { name: String },
    /// Add a new instance on a build, downloaded first when it is not installed.
    Create {
        engine: Engine,
        name: String,
        build: Box<Picked>,
    },
}

/// One database instance a create uses.
#[derive(Debug, Clone)]
struct ServiceWork {
    engine: Engine,
    step: InstanceStep,
    /// The database made on it.
    database: Option<String>,
}

impl ServiceWork {
    /// Returns the instance's name.
    fn name(&self) -> &str {
        match &self.step {
            InstanceStep::Reuse { name } | InstanceStep::Create { name, .. } => name,
        }
    }
}

/// A create worked out: the plan shown, New project's command, the builds it downloads, and
/// the work on instances, Mailpit and extensions around it (roadmap 22.9).
struct CreateWork {
    plan: CreatePlan,
    create: CreateProject,
    downloads: Vec<Release>,
    services: Vec<ServiceWork>,
    /// Mailpit is needed; the release to install first when it is not installed.
    mailpit: Option<Option<Release>>,
    /// The PHP extensions to turn on once the project exists.
    extensions: Vec<String>,
    /// The `DB_CONNECTION` of the repo, kept by `--write-env` where it can be.
    db_connection: Option<String>,
}

/// What [`plan_services`] works out.
struct ServicesPlan {
    start_with: Choice<Vec<String>>,
    planned: Vec<PlannedService>,
    work: Vec<ServiceWork>,
    mailpit: Option<Option<Release>>,
    questions: Vec<String>,
    notes: Vec<String>,
}

/// Returns the name of a repo service.
///
/// * `kind` - the service.
fn service_label(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::Instance(engine) => engine.display_name(),
        ServiceKind::Mailpit => "Mailpit",
    }
}

/// Works out the instances and Mailpit a new project gets (roadmap 22.9). With
/// `--start-with` those instances are used as they are. Otherwise each database instance
/// the repo names is an existing one of the same engine whose version fits the
/// `docker-compose.yml` image, or a new one when none fits; several that fit make a question
/// for the user. Without repo needs, the template's suggestion is kept.
///
/// * `snapshot` - the instances, components and settings.
/// * `needs` - what the repo asks for; empty for a template.
/// * `request` - what the command asked for.
/// * `template` - the template.
/// * `project` - the new project's name, for a database name the repo does not give.
///
/// Returns the plan, or a failure when a needed build is neither installed nor in the catalog.
fn plan_services(
    snapshot: &Snapshot,
    needs: &RepoNeeds,
    request: &CreateRequest,
    template: Template,
    project: &str,
) -> Result<ServicesPlan, Failure> {
    let mut result = ServicesPlan {
        start_with: Choice::new(Vec::new(), "default"),
        planned: Vec::new(),
        work: Vec::new(),
        mailpit: None,
        questions: Vec::new(),
        notes: Vec::new(),
    };
    let database = match &needs.database {
        Some((name, _)) => name.clone(),
        None => project.replace('-', "_"),
    };
    let wants_database = needs
        .services
        .iter()
        .any(|need| matches!(need.kind, ServiceKind::Instance(engine) if engine.has_databases()));
    let engine_of = |name: &str| {
        snapshot
            .instances
            .iter()
            .find(|view| view.name() == name)
            .map(|view| view.instance.engine)
    };

    if let Some(names) = &request.start_with {
        let known = known_instances(snapshot, names)?;
        let with_databases: Vec<&String> = known
            .iter()
            .filter(|name| engine_of(name).is_some_and(Engine::has_databases))
            .collect();
        let database_on =
            (wants_database && with_databases.len() == 1).then(|| with_databases[0].clone());
        if wants_database && database_on.is_none() {
            result.notes.push(format!(
                "The repo needs a database, and --start-with names {} database instances, so \
                 none was picked for it. Create it with pendevo db create {database} \
                 --instance NAME --write-env.",
                with_databases.len()
            ));
        }
        for name in &known {
            let Some(view) = snapshot.instances.iter().find(|view| view.name() == name) else {
                continue;
            };
            let engine = view.instance.engine;
            let on_it = (database_on.as_deref() == Some(name.as_str())).then(|| database.clone());
            result.planned.push(PlannedService {
                service: engine.display_name().to_owned(),
                instance: Some(name.clone()),
                action: "reuse".to_owned(),
                version: Some(instance_version(snapshot, view)),
                download: false,
                database: on_it.clone(),
                from: "--start-with".to_owned(),
            });
            result.work.push(ServiceWork {
                engine,
                step: InstanceStep::Reuse { name: name.clone() },
                database: on_it,
            });
        }
        result.start_with = Choice::new(known, "--start-with");
    } else if needs
        .services
        .iter()
        .any(|need| matches!(need.kind, ServiceKind::Instance(_)))
    {
        let mut names: Vec<String> = Vec::new();
        let mut taken: Vec<String> = snapshot
            .instances
            .iter()
            .map(|view| view.name().to_owned())
            .collect();
        for need in &needs.services {
            let ServiceKind::Instance(engine) = need.kind else {
                continue;
            };
            let from = match &need.version_source {
                Some(version_from) => format!("{}, {version_from}", need.source),
                None => need.source.clone(),
            };
            let on_it = engine.has_databases().then(|| database.clone());
            let fits: Vec<_> = snapshot
                .instances
                .iter()
                .filter(|view| view.instance.engine == engine)
                .filter(|view| {
                    need.version
                        .as_deref()
                        .is_none_or(|line| version_matches(&instance_version(snapshot, view), line))
                })
                .collect();
            match fits.as_slice() {
                [view] => {
                    let name = view.name().to_owned();
                    let exists = on_it.as_ref().is_some_and(|database| {
                        view.databases.iter().any(|known| &known.name == database)
                    });
                    if exists && let Some(database) = &on_it {
                        result.notes.push(format!(
                            "The database {database} exists already on {name}; it is used as \
                             it is."
                        ));
                    }
                    result.planned.push(PlannedService {
                        service: engine.display_name().to_owned(),
                        instance: Some(name.clone()),
                        action: "reuse".to_owned(),
                        version: Some(instance_version(snapshot, view)),
                        download: false,
                        database: on_it.clone(),
                        from,
                    });
                    result.work.push(ServiceWork {
                        engine,
                        step: InstanceStep::Reuse { name: name.clone() },
                        database: on_it,
                    });
                    names.push(name);
                }
                [] => {
                    let kind = engine.component();
                    let build = match &need.version {
                        Some(line) => {
                            let range =
                                VersionRange::line(line).unwrap_or_else(|_| VersionRange::any());
                            let allows = |version: &str| range.allows(version);
                            pick_in_range(&snapshot.components, kind, &allows, None)
                                .and_then(|found| picked_from(found, from.clone()))
                                .ok_or_else(|| {
                                    let nearest =
                                        nearest_versions(&snapshot.components, kind, line);
                                    missing_version(snapshot, kind, line, &nearest)
                                })?
                        }
                        None => pick_default(snapshot, kind, None, &from)?,
                    };
                    let name = suggest_name(engine, &build.version, &taken);
                    taken.push(name.clone());
                    result.planned.push(PlannedService {
                        service: engine.display_name().to_owned(),
                        instance: Some(name.clone()),
                        action: "create".to_owned(),
                        version: Some(build.version.clone()),
                        download: build.download.is_some(),
                        database: on_it.clone(),
                        from,
                    });
                    result.work.push(ServiceWork {
                        engine,
                        step: InstanceStep::Create {
                            engine,
                            name: name.clone(),
                            build: Box::new(build),
                        },
                        database: on_it,
                    });
                    names.push(name);
                }
                several => {
                    let choices: Vec<&str> = several.iter().map(|view| view.name()).collect();
                    let version = need
                        .version
                        .as_ref()
                        .map(|line| format!(" {line}"))
                        .unwrap_or_default();
                    result.questions.push(format!(
                        "Several {}{version} instances fit ({}): ask the user which one the \
                         project uses, then give it with --start-with NAME (with the other \
                         instances it needs).",
                        engine.display_name(),
                        choices.join(", ")
                    ));
                    result.planned.push(PlannedService {
                        service: engine.display_name().to_owned(),
                        instance: None,
                        action: "ask".to_owned(),
                        version: need.version.clone(),
                        download: false,
                        database: on_it,
                        from,
                    });
                }
            }
        }
        result.start_with = Choice::new(names, ".env.example");
    } else {
        let instances: Vec<(String, Engine)> = snapshot
            .instances
            .iter()
            .map(|view| (view.name().to_owned(), view.instance.engine))
            .collect();
        let suggested = suggested_start_with(template, &instances);
        let from = if suggested.is_empty() {
            "default"
        } else {
            "template"
        };
        result.start_with = Choice::new(suggested, from);
    }

    if let Some(need) = needs
        .services
        .iter()
        .find(|need| need.kind == ServiceKind::Mailpit)
    {
        let mailpit = &snapshot.mailpit;
        let (version, release) = match &mailpit.version {
            Some(version) => (Some(version.clone()), None),
            None => {
                let picked = pick_default(snapshot, ComponentKind::Mailpit, None, &need.source)?;
                (Some(picked.version.clone()), picked.download)
            }
        };
        let running = mailpit.pid.is_some();
        result.planned.push(PlannedService {
            service: service_label(ServiceKind::Mailpit).to_owned(),
            instance: None,
            action: if running { "reuse" } else { "start" }.to_owned(),
            version,
            download: release.is_some(),
            database: None,
            from: need.source.clone(),
        });
        result.mailpit = Some(release);
    }
    Ok(result)
}

/// Works out the PHP extensions the repo requires: built in, on already, to turn on, to
/// download as a PECL build, or missing.
///
/// * `snapshot` - the components.
/// * `php` - the PHP build the project gets, if it runs on PHP.
/// * `wanted` - each extension with where it was found.
/// * `warnings` - gets a line for each extension PenDevo cannot provide.
///
/// Returns the planned extensions and the names to turn on after the create.
fn plan_extensions(
    snapshot: &Snapshot,
    php: Option<&Picked>,
    wanted: &[(String, String)],
    warnings: &mut Vec<String>,
) -> (Vec<PlannedExtension>, Vec<String>) {
    let mut planned = Vec::new();
    let mut work = Vec::new();
    let Some(php) = php else {
        return (planned, work);
    };
    let build = if php.download.is_none() {
        snapshot
            .components
            .build(ComponentKind::Php, &php.pin)
            .filter(|build| build.is_usable())
    } else {
        None
    };
    for (name, from) in wanted {
        let action = if PHP_BUILT_IN_EXTENSIONS.contains(&name.as_str()) {
            "built in"
        } else if let Some(build) = build {
            match build
                .php_extensions
                .iter()
                .find(|extension| &extension.name == name)
            {
                Some(extension) if extension.on_by_default => "on",
                Some(_) => "turn on",
                None if build.pecl_offers.iter().any(|offer| &offer.name == name) => "download",
                None => {
                    warnings.push(format!(
                        "PHP {} has no extension {name} ({from}), and PenDevo has no PECL build \
                         of it for this PHP. The project is created without it (a warning only); \
                         tell the user, as the project may not run without it.",
                        php.version
                    ));
                    "missing"
                }
            }
        } else {
            "after download"
        };
        if matches!(action, "turn on" | "download" | "after download") {
            work.push(name.clone());
        }
        planned.push(PlannedExtension {
            name: name.clone(),
            action: action.to_owned(),
            from: from.clone(),
        });
    }
    (planned, work)
}

/// Returns the word of a package manager: `npm`, `pnpm`, `yarn` or `bun`.
///
/// * `manager` - the package manager.
fn manager_word(manager: PackageManager) -> &'static str {
    match manager {
        PackageManager::Npm => "npm",
        PackageManager::Pnpm => "pnpm",
        PackageManager::Yarn => "yarn",
        PackageManager::Bun => "bun",
    }
}

/// Returns the `.env` keys `--write-env` sets for the planned services, in order.
///
/// * `services` - the planned instances and Mailpit.
fn env_keys(services: &[PlannedService]) -> Vec<String> {
    let mut keys: Vec<&str> = Vec::new();
    for service in services {
        if service.instance.is_none() && service.service != "Mailpit" {
            continue;
        }
        let group: &[&str] = match service.service.as_str() {
            "MongoDB" if service.database.is_some() => &["DB_CONNECTION", "DB_URI", "DB_DATABASE"],
            "MySQL" | "MariaDB" | "PostgreSQL" if service.database.is_some() => &[
                "DB_CONNECTION",
                "DB_HOST",
                "DB_PORT",
                "DB_DATABASE",
                "DB_USERNAME",
                "DB_PASSWORD",
            ],
            "Redis" => &["REDIS_HOST", "REDIS_PORT", "REDIS_PASSWORD"],
            "Meilisearch" => &["MEILISEARCH_HOST", "MEILISEARCH_KEY"],
            "Mailpit" => &[
                "MAIL_MAILER",
                "MAIL_HOST",
                "MAIL_PORT",
                "MAIL_USERNAME",
                "MAIL_PASSWORD",
            ],
            _ => &[],
        };
        keys.extend(group);
    }
    keys.into_iter().map(str::to_owned).collect()
}

/// The runtime a new project gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewRuntime {
    Php,
    Js(JsEngine),
}

/// Works out a new project as New project would: the folder, name, runtime, builds,
/// domain, Start with and commands, each with where it came from. Nothing is written.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `request` - what the command asked for.
///
/// Returns the plan and the New project command, or why the project cannot be made.
fn plan_create(snapshot: &Snapshot, request: &CreateRequest) -> Result<CreateWork, Failure> {
    let template = match &request.template {
        Some(word) => template_from_word(word).ok_or_else(|| {
            let words: Vec<&str> = TEMPLATES
                .iter()
                .map(|template| template_word(*template))
                .collect();
            refused(format!(
                "There is no template \"{word}\". The templates are {}.",
                words.join(", ")
            ))
        })?,
        None => Template::Existing,
    };
    let template_from = if request.template.is_some() {
        "--template"
    } else {
        "default"
    };
    let existing = template == Template::Existing;
    let taken = |name: &str| {
        snapshot
            .projects
            .iter()
            .any(|view| view.name().eq_ignore_ascii_case(name))
    };

    // The folder and the name.
    let (folder, folder_from, name, name_from_where) = if existing {
        let (folder, folder_from) = match (&request.folder, &request.current) {
            (Some(folder), _) => (folder.clone(), "--folder"),
            (None, Some(current)) => (current.clone(), "current folder"),
            (None, None) => {
                return Err(refused(
                    "Cannot read the current folder. Give the project folder with --folder.",
                ));
            }
        };
        if !folder.is_dir() {
            return Err(Failure::new(
                FailureKind::NotFound,
                format!(
                    "{} does not exist. Give the folder that holds the project with --folder, \
                     or create a new project with --template.",
                    folder.display()
                ),
            ));
        }
        let (name, from) = match &request.name {
            Some(name) => (name.trim().to_owned(), "--name"),
            None => {
                let base = folder
                    .file_name()
                    .map(|name| name_from(&name.to_string_lossy()))
                    .unwrap_or_default();
                (base, "folder name")
            }
        };
        (folder, folder_from, name, from)
    } else {
        let (name, from) = match (&request.name, &request.folder) {
            (Some(name), _) => (name.trim().to_owned(), "--name"),
            (None, Some(folder)) => (
                folder
                    .file_name()
                    .map(|name| name_from(&name.to_string_lossy()))
                    .unwrap_or_default(),
                "folder name",
            ),
            (None, None) => (free_name(&taken, suggested_name(template)), "template"),
        };
        let (folder, folder_from) = match &request.folder {
            Some(folder) => (folder.clone(), "--folder"),
            None => (snapshot.folders.projects.join(&name), "projects folder"),
        };
        if let Ok(mut entries) = std::fs::read_dir(&folder)
            && entries.next().is_some()
        {
            return Err(refused(format!(
                "{} is not empty. To add the code in it, run pendevo create in that folder \
                 without --template (Existing folder); otherwise give an empty or new folder \
                 with --folder.",
                folder.display()
            )));
        }
        (folder, folder_from, name, from)
    };
    let id = ProjectId::new(&name).map_err(|message| {
        refused(format!(
            "\"{name}\" cannot be a project name: {message} Give one with --name."
        ))
    })?;
    if taken(id.as_str()) {
        return Err(refused(format!(
            "A project named {id} already exists. Give another name with --name, or run \
             pendevo describe {id}."
        )));
    }
    if let Some(view) = snapshot
        .projects
        .iter()
        .find(|view| same_folder(&view.project.folder, &folder))
    {
        return Err(refused(format!(
            "{} is already the project {}. Run pendevo describe {} to see it, or pendevo \
             config {} to change it.",
            folder.display(),
            view.name(),
            view.name(),
            view.name()
        )));
    }

    // What the folder holds.
    let mut warnings: Vec<String> = Vec::new();
    let mut framework: Option<String> = None;
    let (folder_kind, examined) = if existing {
        let (kind, _) = examine_folder(&folder);
        match &kind {
            FolderKind::Foreign { found } => {
                return Err(refused(format!(
                    "{} holds a project PenDevo does not run: {}. PenDevo runs PHP, Node.js and \
                     Bun projects and static HTML.",
                    folder.display(),
                    found.join(", ")
                )));
            }
            FolderKind::Nothing => {
                return Err(refused(format!(
                    "{} has nothing PenDevo can run: no composer.json, PHP files, package.json \
                     or HTML files. Add the code first, or create a new project with \
                     --template (pendevo create --list shows the templates).",
                    folder.display()
                )));
            }
            FolderKind::Js {
                suggestion: None, ..
            } if request.command.is_none() => {
                return Err(refused(format!(
                    "{} has a package.json without a dev or start script, so PenDevo does not \
                     know how to start the app. Give its start command with --command, such as \
                     --command \"node server.js\"; the app must listen on the port in the PORT \
                     variable.",
                    folder.display()
                )));
            }
            FolderKind::Js {
                framework: Some(name),
                ..
            } => framework = Some((*name).to_owned()),
            _ => {}
        }
        let word = match &kind {
            FolderKind::Php { .. } => "php",
            FolderKind::Js { bun: true, .. } => "bun",
            FolderKind::Js { .. } => "node",
            FolderKind::Static => "static",
            FolderKind::Foreign { .. } | FolderKind::Nothing => "",
        };
        (word.to_owned(), Some(kind))
    } else {
        ("new".to_owned(), None)
    };

    // What the repo's own files ask for (roadmap 22.9).
    if request.write_env && !existing {
        return Err(refused(
            "--write-env goes with an existing folder: it fills the .env from the folder's \
             .env.example. Leave it out with --template.",
        ));
    }
    let needs = if existing {
        read_repo(&folder)
    } else {
        RepoNeeds::default()
    };
    warnings.extend(needs.warnings.iter().cloned());
    // A service PenDevo does not provide is a warning only (owner, 2026-12-05): the project
    // is still created.
    for need in &needs.not_provided {
        warnings.push(format!(
            "Not provided by PenDevo: {need}. The project is created without it; tell the \
             user, who can run it outside PenDevo."
        ));
    }
    let defaults = &snapshot.settings.defaults;
    let apache_from = needs
        .apache
        .as_ref()
        .map(|file| format!("{file} rewrite rules"));

    // The runtime.
    let js_engine = match &request.js {
        Some(js) => match js.engine.to_lowercase().as_str() {
            "node" | "nodejs" | "node.js" => Some(JsEngine::Node),
            "bun" => Some(JsEngine::Bun),
            other => {
                return Err(refused(format!("--js takes node or bun, not \"{other}\".")));
            }
        },
        None => None,
    };
    let (runtime, runtime_from) = if let Some(engine) = js_engine {
        (NewRuntime::Js(engine), "--js")
    } else if request.bun.is_some() {
        (NewRuntime::Js(JsEngine::Bun), "--bun")
    } else {
        match needs_php(template) {
            Some(true) => (NewRuntime::Php, "template"),
            Some(false) => (NewRuntime::Js(JsEngine::Node), "template"),
            None if request.php.is_some() => (NewRuntime::Php, "--php"),
            None if request.web_server.is_some() => (NewRuntime::Php, "--web-server"),
            None => match &examined {
                Some(FolderKind::Js { bun: true, .. }) => (NewRuntime::Js(JsEngine::Bun), "folder"),
                Some(FolderKind::Js { .. }) => (NewRuntime::Js(JsEngine::Node), "folder"),
                Some(_) => (NewRuntime::Php, "folder"),
                None if request.node.is_some() => (NewRuntime::Js(JsEngine::Node), "--node"),
                None => (NewRuntime::Php, "default"),
            },
        }
    };
    match (needs_php(template), runtime) {
        (Some(true), NewRuntime::Js(_)) => {
            return Err(refused(format!(
                "The {} template runs on PHP; leave out --js and --bun.",
                template_label(template)
            )));
        }
        (Some(false), NewRuntime::Php) => {
            return Err(refused(format!(
                "The {} template runs on Node.js or Bun; leave out --php and --web-server.",
                template_label(template)
            )));
        }
        _ => {}
    }
    if runtime != NewRuntime::Php && (request.php.is_some() || request.web_server.is_some()) {
        return Err(refused(
            "--php and --web-server go with a PHP project, and this one runs on Node.js or Bun.",
        ));
    }
    if runtime == NewRuntime::Php && request.bun.is_some() {
        return Err(refused(
            "--bun goes with a Node.js or Bun project, not a PHP one.",
        ));
    }

    // The builds.
    let minimum = node_minimum(template);
    let mut builds: Vec<PlannedBuild> = Vec::new();
    let mut downloads: Vec<Release> = Vec::new();
    let mut php_pick: Option<Picked> = None;
    let mut add = |kind: ComponentKind, picked: &Picked| {
        builds.push(picked.planned(kind));
        if let Some(release) = &picked.download {
            downloads.push(release.clone());
        }
    };
    let (runtime_request, runtime_value) = match runtime {
        NewRuntime::Php => {
            let php = match &request.php {
                Some(typed) => pick_typed(snapshot, ComponentKind::Php, typed, "--php")?,
                None => match pick_by_rules(
                    snapshot,
                    ComponentKind::Php,
                    &needs.php,
                    defaults.php.as_deref(),
                    &mut warnings,
                )? {
                    Some(picked) => picked,
                    None => pick_default(snapshot, ComponentKind::Php, None, "default")?,
                },
            };
            let (kind, typed_version, kind_from) = match &request.web_server {
                Some(typed) => {
                    let (kind, version) = parse_web_server(typed).map_err(refused)?;
                    (kind, version, "--web-server")
                }
                None => match &apache_from {
                    Some(from) => (WebServerKind::Apache, None, from.as_str()),
                    None => (WebServerKind::Apache, None, "default"),
                },
            };
            let server = match typed_version {
                Some(version) => {
                    pick_typed(snapshot, server_component(kind), &version, "--web-server")?
                }
                None => pick_default(snapshot, server_component(kind), None, kind_from)?,
            };
            let node = match request.node.as_deref() {
                Some(typed) if typed.eq_ignore_ascii_case("none") => {
                    if template == Template::Laravel {
                        return Err(refused(
                            "Laravel needs a Node.js for Vite; leave out --node none.",
                        ));
                    }
                    None
                }
                Some(typed) => Some(pick_typed(snapshot, ComponentKind::Node, typed, "--node")?),
                None if template == Template::Laravel => Some(pick_default(
                    snapshot,
                    ComponentKind::Node,
                    minimum,
                    "template",
                )?),
                None if matches!(examined, Some(FolderKind::Php { package_json: true })) => {
                    match pick_by_rules(
                        snapshot,
                        ComponentKind::Node,
                        &needs.node,
                        defaults.node.as_deref(),
                        &mut warnings,
                    )? {
                        Some(picked) => Some(picked),
                        None => Some(pick_default(
                            snapshot,
                            ComponentKind::Node,
                            None,
                            "folder: package.json",
                        )?),
                    }
                }
                None => None,
            };
            if let Some(node) = &node {
                check_node_minimum(node, template)?;
            }
            add(ComponentKind::Php, &php);
            add(server_component(kind), &server);
            php_pick = Some(php.clone());
            if let Some(node) = &node {
                add(ComponentKind::Node, node);
            }
            let request_runtime = RuntimeRequest::Php {
                php: php.pin.clone(),
                web_server: kind,
                web_server_version: server.pin.clone(),
                node: node.as_ref().map(|node| node.pin.clone()),
            };
            let value = Runtime::Php(PhpRuntime {
                php: php.pin.clone(),
                web_server: WebServer {
                    kind,
                    version: server.pin.clone(),
                },
                backend_port: Port(0),
                fastcgi_port: Port(0),
                workers: 1,
                node: node.map(|node| node.pin),
            });
            let _ = kind_from;
            (request_runtime, value)
        }
        NewRuntime::Js(engine) => {
            let typed = match engine {
                JsEngine::Node => request
                    .js
                    .as_ref()
                    .and_then(|js| js.version.clone())
                    .map(|version| (version, "--js"))
                    .or_else(|| request.node.clone().map(|version| (version, "--node"))),
                JsEngine::Bun => request
                    .js
                    .as_ref()
                    .and_then(|js| js.version.clone())
                    .map(|version| (version, "--js"))
                    .or_else(|| request.bun.clone().map(|version| (version, "--bun"))),
            };
            let kind = engine_component(engine);
            let picked = match typed {
                Some((version, option)) => pick_typed(snapshot, kind, &version, option)?,
                None => {
                    let (rules, setting) = match engine {
                        JsEngine::Node => (&needs.node, defaults.node.as_deref()),
                        JsEngine::Bun => (&needs.bun, defaults.bun.as_deref()),
                    };
                    match pick_by_rules(snapshot, kind, rules, setting, &mut warnings)? {
                        Some(picked) => picked,
                        None => pick_default(
                            snapshot,
                            kind,
                            if engine == JsEngine::Node {
                                minimum
                            } else {
                                None
                            },
                            "default",
                        )?,
                    }
                }
            };
            if engine == JsEngine::Node {
                check_node_minimum(&picked, template)?;
            }
            add(kind, &picked);
            let request_runtime = RuntimeRequest::Js {
                engine,
                version: picked.pin.clone(),
            };
            let value = Runtime::Js(JsRuntime {
                engine,
                version: picked.pin,
                app_port: Port(0),
            });
            (request_runtime, value)
        }
    };

    // Domain, port and Start with.
    let suffix = &snapshot.settings.proxy.domain_suffix;
    let (domain_typed, domain_from) = match &request.domain {
        Some(domain) => (domain.clone(), "--domain"),
        None => (id.to_string(), "name"),
    };
    let domain = full_domain(&domain_typed, suffix).map_err(refused)?;
    if let Some(view) = snapshot
        .projects
        .iter()
        .find(|view| view.project.domain == domain || view.project.aliases.contains(&domain))
    {
        return Err(refused(format!(
            "{domain} is used by the project {}. Give another one with --domain.",
            view.name()
        )));
    }
    let services = plan_services(snapshot, &needs, request, template, id.as_str())?;
    let start_with = services.start_with.clone();
    let (extensions, extension_work) = plan_extensions(
        snapshot,
        php_pick.as_ref(),
        &needs.extensions,
        &mut warnings,
    );
    let has_package_json = matches!(
        examined,
        Some(FolderKind::Php { package_json: true } | FolderKind::Js { .. })
    );
    let package_manager = if has_package_json {
        Some(match &needs.package_manager {
            Some((manager, from)) => Choice::new(manager_word(*manager).to_owned(), from.clone()),
            None if runtime == NewRuntime::Js(JsEngine::Bun) => {
                Choice::new("bun".to_owned(), "default")
            }
            None => Choice::new("npm".to_owned(), "default"),
        })
    } else {
        None
    };
    let env = request.write_env.then(|| {
        let file = folder.join(".env");
        let exists = file.is_file();
        EnvPlan {
            file,
            from_example: !exists && folder.join(".env.example").is_file(),
            backup: exists.then(|| folder.join(".env.bak")),
            keys: env_keys(&services.planned),
            written: false,
        }
    });
    let mut notes = needs.notes.clone();
    notes.extend(services.notes.iter().cloned());

    // On start commands and the web root.
    let (mut commands, default_root) = default_commands(template, &runtime_value, &folder);
    let mut processes_from = if existing { "folder" } else { "template" }.to_owned();
    let mut sent_commands = None;
    if let Some(command) = &request.command {
        commands.processes = vec![ProcessCommand {
            name: COMMAND_NAME.to_owned(),
            command: command.clone(),
            auto_restart: false,
        }];
        processes_from = "--command".to_owned();
        sent_commands = Some(commands.clone());
        if !command.contains("{port}") && runtime != NewRuntime::Php {
            warnings.push(
                "The app must listen on the port PenDevo gives it: put {port} in the command \
                 where the port goes, or have the app read the PORT variable."
                    .to_owned(),
            );
        }
    } else if let Some(FolderKind::Js {
        suggestion: Some(suggestion),
        ..
    }) = &examined
    {
        processes_from = "folder: package.json scripts".to_owned();
        if !suggestion.known_framework {
            warnings.push(PORT_WARNING.to_owned());
        }
    }
    if matches!(examined, Some(FolderKind::Static)) {
        warnings.push(
            "Static HTML: the web server serves the files as they are (PHP is there too, if \
             PHP files are added later)."
                .to_owned(),
        );
    }
    let (web_root, web_root_from) = match &request.web_root {
        Some(root) => {
            let root = root.trim().trim_matches(['\\', '/']).replace('/', "\\");
            if Path::new(&root).is_absolute() || root.split('\\').any(|part| part == "..") {
                return Err(refused(format!(
                    "--web-root takes a folder inside the project folder, such as public, not \
                     \"{root}\"."
                )));
            }
            if existing && !root.is_empty() && !folder.join(&root).is_dir() {
                warnings.push(format!(
                    "{} does not exist yet; the web server serves it once it does.",
                    folder.join(&root).display()
                ));
            }
            (root, "--web-root")
        }
        None => {
            let from = if default_root.is_empty() {
                "default"
            } else if existing {
                "folder"
            } else {
                "template"
            };
            (default_root, from)
        }
    };
    let vite = match request.vite.as_deref().map(str::to_lowercase).as_deref() {
        None | Some("react") => ViteFlavour::React,
        Some("vue") => ViteFlavour::Vue,
        Some(other) => {
            return Err(refused(format!(
                "--vite takes react or vue, not \"{other}\"."
            )));
        }
    };
    if request.vite.is_some() && template != Template::Vite {
        return Err(refused("--vite goes with --template vite."));
    }

    let url = proxy_url(snapshot, &domain);
    let runtime_word = match runtime {
        NewRuntime::Php => "php",
        NewRuntime::Js(JsEngine::Node) => "node",
        NewRuntime::Js(JsEngine::Bun) => "bun",
    };
    let create = CreateProject {
        name: id.to_string(),
        folder: folder.clone(),
        domain: domain.clone(),
        aliases: Vec::new(),
        template,
        runtime: runtime_request,
        commands: sent_commands,
        vite,
        port: request.port.map(Port),
        open_terminal: false,
        start_with: start_with.value.clone(),
        web_root: request.web_root.as_ref().map(|_| web_root.clone()),
    };
    let questions = services.questions.clone();
    let plan_folder = folder.clone();
    let plan = CreatePlan {
        created: false,
        name: Choice::new(id.to_string(), name_from_where),
        folder: Choice::new(folder, folder_from),
        template: Choice::new(template_word(template).to_owned(), template_from),
        folder_kind,
        framework,
        runtime: Choice::new(runtime_word.to_owned(), runtime_from),
        builds,
        domain: Choice::new(domain, domain_from),
        url,
        port: Choice::new(
            request.port,
            if request.port.is_some() {
                "--port"
            } else {
                "default"
            },
        ),
        web_root: Choice::new(web_root, web_root_from),
        install: install_words(&commands, existing.then_some(plan_folder.as_path())),
        processes: Choice::new(process_lines(&commands), processes_from),
        start_with,
        package_manager,
        extensions,
        services: services.planned,
        not_provided: needs.not_provided.clone(),
        notes,
        questions,
        env,
        warnings,
        message: String::new(),
        next: Vec::new(),
    };
    Ok(CreateWork {
        plan,
        create,
        downloads,
        services: services.work,
        mailpit: services.mailpit,
        extensions: extension_work,
        db_connection: needs.db_connection.clone(),
    })
}

/// Sends progress lines for a task, at most one per [`PROGRESS_EVERY`] for the same step.
#[derive(Debug, Default)]
struct ProgressSender {
    last_step: String,
    last_sent: Option<Instant>,
}

impl ProgressSender {
    /// Sends a progress line when the step changed or enough time has passed.
    ///
    /// * `step` - what the task does now.
    /// * `done`, `total` - its bytes.
    /// * `progress` - where progress lines go.
    fn send(
        &mut self,
        step: &str,
        done: u64,
        total: Option<u64>,
        progress: &mut dyn FnMut(Progress),
    ) {
        let due = self
            .last_sent
            .is_none_or(|sent| sent.elapsed() >= PROGRESS_EVERY);
        if step == self.last_step && !due {
            return;
        }
        self.last_step = step.to_owned();
        self.last_sent = Some(Instant::now());
        progress(Progress {
            step: step.to_owned(),
            done_bytes: done,
            total_bytes: total,
            source: None,
        });
    }
}

/// Creates a project as New project does, after working it out, and waits until it is
/// created: downloads first, then the template's files, then the save.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `request` - what the command asked for.
/// * `progress` - where progress lines go.
///
/// Returns the plan, created or (for a dry run) not, or why the project was not created.
pub(super) fn create_project(
    core: &CoreHandle,
    snapshot: &Snapshot,
    request: &CreateRequest,
    progress: &mut dyn FnMut(Progress),
) -> Result<CreatePlan, Failure> {
    // A version PenDevo does not list yet: its source is checked once first (roadmap 22.8a).
    let wait = Duration::from_secs(request.timeout_secs.max(1));
    let fresh = refresh_missing(core, snapshot, &create_versions(request), wait, progress)?;
    // The same for the ranges the repo asks for (roadmap 22.9).
    let missing = repo_versions_missing(&fresh, request);
    let fresh = check_sources(core, &fresh, &missing, wait, progress)?;
    let snapshot = &fresh;
    let CreateWork {
        mut plan,
        create,
        downloads,
        services,
        mailpit,
        extensions,
        db_connection,
    } = plan_create(snapshot, request)?;
    let name = plan.name.value.clone();
    if request.dry_run {
        let mut names: Vec<String> = downloads
            .iter()
            .map(|release| format!("{} {}", release.kind.display_name(), release.version))
            .collect();
        for service in &plan.services {
            if service.download
                && let Some(version) = &service.version
            {
                names.push(format!("{} {version}", service.service));
            }
        }
        let fetch = if names.is_empty() {
            String::new()
        } else {
            format!(" It would download {} first.", names.join(", "))
        };
        let ask = if plan.questions.is_empty() {
            String::new()
        } else {
            " It is refused until the questions are answered.".to_owned()
        };
        plan.message = format!(
            "Dry run: nothing was created. pendevo create without --dry-run creates \
             {name}.{fetch}{ask}"
        );
        plan.next = vec![without_dry_run(request)];
        return Ok(plan);
    }
    if !plan.questions.is_empty() {
        return Err(refused(format!(
            "{} Nothing was created; pendevo create --dry-run shows the whole plan.",
            plan.questions.join(" ")
        )));
    }
    let timeout = Duration::from_secs(request.timeout_secs.max(1));
    let deadline = Instant::now() + timeout;
    // The instances first, so the project's Start with names instances that exist.
    for service in &services {
        prepare_instance(core, service, deadline, progress)?;
    }
    if let Some(release) = &mailpit {
        prepare_mailpit(core, release.as_ref(), deadline, progress)?;
    }
    let task_mark = core
        .snapshot()
        .tasks
        .iter()
        .map(|task| task.id)
        .max()
        .unwrap_or(0);
    core.send(Command::CreateProject(create));
    let mut sender = ProgressSender::default();
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        let is_ours = |task: &&crate::api::Task| {
            task.id > task_mark
                && matches!(&task.kind, TaskKind::CreateProject { name: task_name } if *task_name == name)
        };
        let task = snapshot
            .tasks
            .iter()
            .find(is_ours)
            .or_else(|| snapshot.ended_creates.iter().find(is_ours));
        if let Some(task) = task {
            match &task.state {
                TaskState::Running => {
                    sender.send(&task.step, task.done_bytes, task.total_bytes, progress);
                }
                TaskState::Done => break,
                TaskState::Failed { message } => {
                    return Err(failed(format!("{name} was not created: {message}")));
                }
                TaskState::Cancelled => {
                    return Err(failed(format!(
                        "The create of {name} was cancelled in PenDevo."
                    )));
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "{name} is still being created after {} s; PenDevo goes on with it. Run \
                 pendevo describe {name} in a moment, or give a longer --timeout.",
                timeout.as_secs()
            )));
        }
    }
    plan.created = true;
    let folder = plan.folder.value.clone();
    let after = AfterCreate {
        project: &name,
        folder: &folder,
        services: &services,
        mailpit: mailpit.is_some(),
        extensions: &extensions,
        db_connection: db_connection.as_deref(),
        write_env: request.write_env,
        timeout,
    };
    let (warnings, env) = finish_create(core, &after, progress)?;
    plan.warnings.extend(warnings);
    if env.is_some() {
        plan.env = env;
    }
    plan.message = format!(
        "Project {name} created. Its code folder is {}.",
        plan.folder.value.display()
    );
    plan.next = vec![
        format!("pendevo start {name}"),
        format!("pendevo describe {name}"),
    ];
    Ok(plan)
}

/// Returns the components whose repo ranges nothing PenDevo lists fits yet, with the range,
/// so their sources are checked once before the create is worked out (roadmap 22.9).
///
/// * `snapshot` - the components and instances.
/// * `request` - what the command asked for; typed versions are not the repo's.
fn repo_versions_missing(
    snapshot: &Snapshot,
    request: &CreateRequest,
) -> Vec<(ComponentKind, String)> {
    let existing = request
        .template
        .as_deref()
        .is_none_or(|word| template_from_word(word) == Some(Template::Existing));
    let folder = request.folder.clone().or_else(|| request.current.clone());
    let Some(folder) = folder.filter(|folder| existing && folder.is_dir()) else {
        return Vec::new();
    };
    let needs = read_repo(&folder);
    let mut missing = Vec::new();
    let typed_js = request.js.as_ref().is_some_and(|js| js.version.is_some());
    let checks = [
        (ComponentKind::Php, &needs.php, request.php.is_some()),
        (
            ComponentKind::Node,
            &needs.node,
            request.node.is_some() || typed_js,
        ),
        (
            ComponentKind::Bun,
            &needs.bun,
            request.bun.is_some() || typed_js,
        ),
    ];
    for (kind, rules, typed) in checks {
        if !typed && !first_rule_fits(snapshot, kind, rules) {
            missing.push((kind, rules[0].describe()));
        }
    }
    if request.start_with.is_none() {
        for need in &needs.services {
            let (ServiceKind::Instance(engine), Some(line)) = (need.kind, &need.version) else {
                continue;
            };
            let fits = snapshot.instances.iter().any(|view| {
                view.instance.engine == engine
                    && version_matches(&instance_version(snapshot, view), line)
            });
            let range = VersionRange::line(line).unwrap_or_else(|_| VersionRange::any());
            let allows = |version: &str| range.allows(version);
            let found = pick_in_range(&snapshot.components, engine.component(), &allows, None);
            if !fits && found.is_none() {
                missing.push((engine.component(), line.clone()));
            }
        }
    }
    missing
}

/// Returns the id of the newest notice, so later ones can be told apart.
///
/// * `snapshot` - the snapshot.
fn newest_notice(snapshot: &Snapshot) -> u64 {
    snapshot
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0)
}

/// Waits until an instance runs.
///
/// * `core` - the handle to the engine.
/// * `name` - the instance.
/// * `mark` - the newest notice before the command, to find an error notice about it.
/// * `deadline` - when the wait ends.
///
/// Returns once it runs, or why it does not.
fn wait_running(
    core: &CoreHandle,
    name: &str,
    mark: u64,
    deadline: Instant,
) -> Result<(), Failure> {
    let mut seen_busy = false;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        let refused_notice = snapshot.notices.iter().find(|notice| {
            notice.id > mark && notice.level == NoticeLevel::Error && notice.text.contains(name)
        });
        match snapshot.instances.iter().find(|view| view.name() == name) {
            Some(view) => match view.status {
                InstanceStatus::Running => return Ok(()),
                InstanceStatus::Crashed => {
                    return Err(failed(format!(
                        "The instance {name} crashed while starting. Run pendevo logs {name} to \
                         see why, fix the cause, then run the command again."
                    )));
                }
                InstanceStatus::Stopped if seen_busy => {
                    return Err(failed(format!(
                        "The instance {name} stopped while starting. Run pendevo logs {name} to \
                         see why, fix the cause, then run the command again."
                    )));
                }
                InstanceStatus::Stopped => {}
                _ => seen_busy = true,
            },
            None => {
                if let Some(notice) = refused_notice {
                    return Err(failed(format!(
                        "The instance {name} was not added: {}",
                        notice.text
                    )));
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "The instance {name} is still starting; PenDevo goes on with it. Run the command \
                 again in a moment with --start-with {name}, or give a longer --timeout."
            )));
        }
    }
}

/// Gets an instance of a create ready: a new one is added on its build (downloaded first
/// when needed) and started; a reused one is started when a database is made on it.
///
/// * `core` - the handle to the engine.
/// * `service` - the instance's work.
/// * `deadline` - when the wait ends.
/// * `progress` - where progress lines go.
///
/// Returns once it is ready, or why it is not.
fn prepare_instance(
    core: &CoreHandle,
    service: &ServiceWork,
    deadline: Instant,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    let mark = newest_notice(&core.snapshot());
    match &service.step {
        InstanceStep::Reuse { name } => {
            if service.database.is_none() {
                return Ok(());
            }
            let snapshot = core.snapshot();
            let running = snapshot
                .instances
                .iter()
                .any(|view| view.name() == name && view.status == InstanceStatus::Running);
            if running {
                return Ok(());
            }
            progress(Progress {
                step: format!("Starting {name}"),
                done_bytes: 0,
                total_bytes: None,
                source: None,
            });
            core.send(Command::StartInstance(name.clone()));
            wait_running(core, name, mark, deadline)
        }
        InstanceStep::Create {
            engine,
            name,
            build,
        } => {
            let pin = match &build.download {
                Some(release) => install_release(core, release, deadline, progress)?,
                None => build.pin.clone(),
            };
            progress(Progress {
                step: format!(
                    "Adding the {} {} instance {name}",
                    engine.display_name(),
                    build.version
                ),
                done_bytes: 0,
                total_bytes: None,
                source: None,
            });
            let mark = newest_notice(&core.snapshot());
            core.send(Command::AddInstance {
                engine: *engine,
                name: name.clone(),
                version: pin,
                port: None,
                start_on_open: false,
            });
            wait_running(core, name, mark, deadline)
        }
    }
}

/// Gets Mailpit ready: installed first when it is not, then started when it is not running.
///
/// * `core` - the handle to the engine.
/// * `release` - the release to install, when Mailpit is not installed.
/// * `deadline` - when the wait ends.
/// * `progress` - where progress lines go.
fn prepare_mailpit(
    core: &CoreHandle,
    release: Option<&Release>,
    deadline: Instant,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    if let Some(release) = release {
        install_release(core, release, deadline, progress)?;
    }
    let snapshot = core.snapshot();
    if snapshot.mailpit.pid.is_none() && !snapshot.mailpit.busy {
        core.send(Command::StartMailpit);
    }
    Ok(())
}

/// What happens after the project of a create is saved.
struct AfterCreate<'a> {
    project: &'a str,
    folder: &'a Path,
    services: &'a [ServiceWork],
    mailpit: bool,
    extensions: &'a [String],
    db_connection: Option<&'a str>,
    write_env: bool,
    timeout: Duration,
}

/// Finishes a create from the repo (roadmap 22.9): makes the database, turns the required
/// PHP extensions on as `pendevo ext enable` does, and with `--write-env` writes the
/// connection lines into `.env`. The project exists by then, so what fails here becomes a
/// warning with the command that does it by hand, not a failure.
///
/// * `core` - the handle to the engine.
/// * `after` - what to do.
/// * `progress` - where progress lines go.
///
/// Returns the warnings and the `.env` written, or a failure only when PenDevo closes.
fn finish_create(
    core: &CoreHandle,
    after: &AfterCreate<'_>,
    progress: &mut dyn FnMut(Progress),
) -> Result<(Vec<String>, Option<EnvPlan>), Failure> {
    let mut warnings = Vec::new();
    let mut values: Vec<(String, String)> = Vec::new();
    let project = after.project;
    for service in after.services {
        let name = service.name();
        if let Some(database) = &service.database {
            let snapshot = core.snapshot();
            let exists = snapshot
                .instances
                .iter()
                .find(|view| view.name() == name)
                .is_some_and(|view| view.databases.iter().any(|known| &known.name == database));
            if !exists {
                progress(Progress {
                    step: format!("Creating database {database} on {name}"),
                    done_bytes: 0,
                    total_bytes: None,
                    source: None,
                });
                let target = DatabaseTarget {
                    database: database.clone(),
                    instance: Some(name.to_owned()),
                    project: None,
                };
                let request = NewDatabaseRequest {
                    charset: None,
                    collation: None,
                    user: None,
                    password: None,
                };
                if let Err(failure) =
                    create_database(core, &snapshot, &target, &request, after.timeout)
                {
                    if failure.kind == FailureKind::Closing {
                        return Err(failure);
                    }
                    warnings.push(format!(
                        "The database {database} was not created: {} Run pendevo db create \
                         {database} --instance {name} --write-env in the project folder.",
                        failure.message
                    ));
                    continue;
                }
            }
        }
        let snapshot = core.snapshot();
        let Some(view) = snapshot.instances.iter().find(|view| view.name() == name) else {
            continue;
        };
        let instance = &view.instance;
        match service.engine {
            Engine::Redis => {
                let login = login_for(instance, None, true);
                values.extend(redis_values(instance.port, &login.password));
            }
            Engine::Meilisearch => {
                let key = instance
                    .default_password()
                    .and_then(|secret| secret.reveal().ok())
                    .unwrap_or_default();
                values.extend(meilisearch_values(instance.port, &key));
            }
            _ => {
                if let Some(database) = &service.database {
                    let login: Login = login_for(instance, Some(database), true);
                    values.extend(database_values(
                        instance,
                        &login,
                        database,
                        after.db_connection,
                    ));
                }
            }
        }
    }
    if after.mailpit {
        let snapshot = core.snapshot();
        let smtp = snapshot
            .mailpit
            .port
            .unwrap_or(snapshot.settings.ports.mailpit_smtp);
        values.extend(mailpit_values(smtp));
    }
    for extension in after.extensions {
        let change = ExtensionChange {
            name: extension.clone(),
            on: true,
        };
        let snapshot = core.snapshot();
        if let Err(failure) = php_extensions(
            core,
            &snapshot,
            project,
            Some(&change),
            after.timeout,
            progress,
        ) {
            if failure.kind == FailureKind::Closing {
                return Err(failure);
            }
            warnings.push(format!(
                "The PHP extension {extension} was not turned on: {} Run pendevo ext enable \
                 {extension} in the project folder.",
                failure.message
            ));
        }
    }
    if !after.write_env {
        return Ok((warnings, None));
    }
    if values.is_empty() && !after.folder.join(".env.example").is_file() {
        warnings.push(
            "--write-env had nothing to write: the folder has no .env.example and the project \
             gets no database or service."
                .to_owned(),
        );
        return Ok((warnings, None));
    }
    match write_env(after.folder, &values) {
        Ok(written) => Ok((
            warnings,
            Some(EnvPlan {
                file: written.file,
                from_example: written.from_example,
                backup: written.backup,
                keys: written.keys,
                written: true,
            }),
        )),
        Err(message) => {
            warnings.push(format!("The .env was not written: {message}"));
            Ok((warnings, None))
        }
    }
}

/// Returns the command line that creates what a dry run showed.
///
/// * `request` - the dry run's request.
fn without_dry_run(request: &CreateRequest) -> String {
    let mut words = vec!["pendevo create".to_owned()];
    let mut add = |option: &str, value: &Option<String>| {
        if let Some(value) = value {
            let quoted = if value.contains(' ') {
                format!("\"{value}\"")
            } else {
                value.clone()
            };
            words.push(format!("{option} {quoted}"));
        }
    };
    add("--template", &request.template);
    add("--name", &request.name);
    add(
        "--folder",
        &request
            .folder
            .as_ref()
            .map(|folder| folder.display().to_string()),
    );
    add("--php", &request.php);
    add("--web-server", &request.web_server);
    add("--node", &request.node);
    add(
        "--js",
        &request.js.as_ref().map(|js| match &js.version {
            Some(version) => format!("{}@{version}", js.engine),
            None => js.engine.clone(),
        }),
    );
    add("--bun", &request.bun);
    add("--domain", &request.domain);
    add("--port", &request.port.map(|port| port.to_string()));
    add(
        "--start-with",
        &request.start_with.as_ref().map(|names| {
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(",")
            }
        }),
    );
    add("--command", &request.command);
    add("--web-root", &request.web_root);
    add("--vite", &request.vite);
    if request.write_env {
        words.push("--write-env".to_owned());
    }
    words.join(" ")
}

/// Installs a release as Install on the Components page does and waits until its build can
/// be used.
///
/// * `core` - the handle to the engine.
/// * `release` - the release.
/// * `deadline` - when the wait ends.
/// * `progress` - where progress lines go.
///
/// Returns the new build's id, or why it was not installed.
pub(super) fn install_release(
    core: &CoreHandle,
    release: &Release,
    deadline: Instant,
    progress: &mut dyn FnMut(Progress),
) -> Result<String, Failure> {
    let label = format!("{} {}", release.kind.display_name(), release.version);
    let usable_id = |snapshot: &Snapshot| {
        snapshot
            .components
            .usable_builds(release.kind)
            .into_iter()
            .find(|build| build.version == release.version)
            .and_then(|build| build.id.clone())
    };
    if let Some(id) = usable_id(&core.snapshot()) {
        return Ok(id);
    }
    let task_mark = core
        .snapshot()
        .tasks
        .iter()
        .map(|task| task.id)
        .max()
        .unwrap_or(0);
    core.send(Command::Install {
        kind: release.kind,
        version: release.version.clone(),
        arch: release.arch,
    });
    let mut sender = ProgressSender::default();
    let mut seen = false;
    let mut ended_at: Option<Instant> = None;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if let Some(id) = usable_id(&snapshot) {
            return Ok(id);
        }
        let task = snapshot.tasks.iter().find(|task| {
            task.id > task_mark
                && matches!(&task.kind, TaskKind::Install { kind, version, .. }
                    if *kind == release.kind && *version == release.version)
        });
        match task.map(|task| (&task.state, task)) {
            Some((TaskState::Running, task)) => {
                seen = true;
                let step = format!("{} {label}", task.step);
                sender.send(&step, task.done_bytes, task.total_bytes, progress);
            }
            Some((TaskState::Failed { message }, _)) => {
                return Err(failed(format!("{label} could not be installed: {message}")));
            }
            Some((TaskState::Cancelled, _)) => {
                return Err(failed(format!(
                    "The download of {label} was cancelled in PenDevo."
                )));
            }
            Some((TaskState::Done, _)) => {
                seen = true;
                ended_at.get_or_insert_with(Instant::now);
            }
            None if seen => {
                ended_at.get_or_insert_with(Instant::now);
            }
            None => {}
        }
        if ended_at.is_some_and(|ended| ended.elapsed() >= SCAN_WAIT) {
            return Err(failed(format!(
                "{label} was installed, but PenDevo does not list it as usable. Check it on \
                 PenDevo's Components page, then run the command again."
            )));
        }
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "The download of {label} is still running; PenDevo goes on with it. Run the \
                 command again once it is done, or give a longer --timeout."
            )));
        }
    }
}

/// Returns a project's settings as `pendevo config` prints them.
///
/// * `snapshot` - the snapshot.
/// * `view` - the project.
/// * `changed` - what the command changed.
/// * `message` - what was done.
fn config_of(
    snapshot: &Snapshot,
    view: &ProjectView,
    changed: Vec<String>,
    message: Option<String>,
) -> ProjectConfig {
    let project = &view.project;
    let builds = describe(snapshot, view.name())
        .map(|details| details.builds)
        .unwrap_or_default();
    let (web_server, port) = match &project.runtime {
        Runtime::Php(php) => (
            Some(server_word(php.web_server.kind).to_owned()),
            php.backend_port.0,
        ),
        Runtime::Js(js) => (None, js.app_port.0),
    };
    ProjectConfig {
        name: view.name().to_owned(),
        status: project_status_word(view.status).to_owned(),
        folder: project.folder.clone(),
        web_root: project.web_root.clone(),
        runtime: runtime_word(&project.runtime).to_owned(),
        builds,
        web_server,
        domain: project.domain.clone(),
        aliases: project.aliases.clone(),
        url: proxy_url(snapshot, &project.domain),
        port,
        start_with: project.start_with.clone(),
        start_on_open: project.behaviour.start_on_open,
        install: install_words(&project.commands, Some(&project.folder)),
        processes: process_lines(&project.commands),
        changed,
        message,
    }
}

/// A build a config change asks for.
struct Wanted {
    kind: ComponentKind,
    picked: Picked,
}

/// Prints a project's settings, or changes them as Save in the app does: an installed build
/// switches at once, a build in the catalog is downloaded first, and a running project
/// restarts only what changed.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `project` - the project.
/// * `changes` - what to change; none prints the settings.
/// * `timeout` - how long downloads and the restart may take.
/// * `progress` - where progress lines go.
///
/// Returns the settings after the change, or why nothing was changed.
pub(super) fn project_config(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    changes: &ConfigChanges,
    timeout: Duration,
    progress: &mut dyn FnMut(Progress),
) -> Result<ProjectConfig, Failure> {
    let view = find_project(snapshot, project)?;
    let name = view.name().to_owned();
    if changes.is_empty() {
        return Ok(config_of(snapshot, view, Vec::new(), None));
    }
    // A version PenDevo does not list yet: its source is checked once first (roadmap 22.8a).
    let fresh = refresh_missing(core, snapshot, &config_versions(changes), timeout, progress)?;
    let snapshot = &fresh;
    let view = find_project(snapshot, project)?;
    let old = view.project.clone();
    let is_php = matches!(old.runtime, Runtime::Php(_));

    // Every build is found before anything is downloaded or saved.
    let mut wanted: Vec<Wanted> = Vec::new();
    if let Some(typed) = &changes.php {
        if !is_php {
            return Err(refused(format!(
                "{name} runs on {} and has no PHP. A PHP project for the same folder is a new \
                 project: pendevo create --folder \"{}\" --php {typed} --name {name}-php.",
                if runtime_word(&old.runtime) == "bun" {
                    "Bun"
                } else {
                    "Node.js"
                },
                old.folder.display()
            )));
        }
        wanted.push(Wanted {
            kind: ComponentKind::Php,
            picked: pick_typed(snapshot, ComponentKind::Php, typed, "--php")?,
        });
    }
    let mut node_none = false;
    if let Some(typed) = &changes.node {
        if typed.eq_ignore_ascii_case("none") {
            if !is_php {
                return Err(refused(format!(
                    "{name} runs on Node.js or Bun and needs one; --node none goes with a PHP \
                     project."
                )));
            }
            if old.template == Template::Laravel {
                return Err(refused(format!(
                    "{name} is a Laravel project and needs a Node.js for Vite."
                )));
            }
            node_none = true;
        } else {
            wanted.push(Wanted {
                kind: ComponentKind::Node,
                picked: pick_typed(snapshot, ComponentKind::Node, typed, "--node")?,
            });
        }
    }
    if let Some(typed) = &changes.bun {
        if is_php {
            return Err(refused(format!(
                "{name} is a PHP project; --bun goes with a Node.js or Bun project."
            )));
        }
        if changes.node.is_some() {
            return Err(refused("Give --node or --bun, not both."));
        }
        wanted.push(Wanted {
            kind: ComponentKind::Bun,
            picked: pick_typed(snapshot, ComponentKind::Bun, typed, "--bun")?,
        });
    }
    let mut server_kind: Option<WebServerKind> = None;
    if let Some(typed) = &changes.web_server {
        let Runtime::Php(php) = &old.runtime else {
            return Err(refused(format!(
                "{name} runs on Node.js or Bun and has no web server of its own; --web-server \
                 goes with a PHP project."
            )));
        };
        let (kind, version) = parse_web_server(typed).map_err(refused)?;
        server_kind = Some(kind);
        let picked = match version {
            Some(version) => {
                pick_typed(snapshot, server_component(kind), &version, "--web-server")?
            }
            None if kind == php.web_server.kind => Picked {
                pin: php.web_server.version.clone(),
                version: snapshot
                    .components
                    .version_of(server_component(kind), &php.web_server.version),
                download: None,
                from: "kept".to_owned(),
            },
            None => pick_default(snapshot, server_component(kind), None, "default")?,
        };
        wanted.push(Wanted {
            kind: server_component(kind),
            picked,
        });
    }
    let domain = match &changes.domain {
        Some(typed) => {
            let domain =
                full_domain(typed, &snapshot.settings.proxy.domain_suffix).map_err(refused)?;
            if let Some(other) = snapshot.projects.iter().find(|other| {
                other.name() != name
                    && (other.project.domain == domain || other.project.aliases.contains(&domain))
            }) {
                return Err(refused(format!(
                    "{domain} is used by the project {}. Pick another one.",
                    other.name()
                )));
            }
            Some(domain)
        }
        None => None,
    };
    let start_with = match &changes.start_with {
        Some(names) => Some(known_instances(snapshot, names)?),
        None => None,
    };
    if let Some(port) = changes.port {
        let current = match &old.runtime {
            Runtime::Php(php) => php.backend_port,
            Runtime::Js(js) => js.app_port,
        };
        if Port(port) != current && !crate::ports::is_free(Port(port)) {
            return Err(refused(format!(
                "Port {port} is used by another program. Pick another port."
            )));
        }
    }

    // Downloads, as Install in Components does.
    let deadline = Instant::now() + timeout;
    for entry in &mut wanted {
        if let Some(release) = entry.picked.download.take() {
            entry.picked.pin = install_release(core, &release, deadline, progress)?;
        }
    }

    // The changed project.
    let mut changed = old.clone();
    let mut list: Vec<String> = Vec::new();
    let mut describe_build = |kind: ComponentKind, picked: &Picked| {
        list.push(format!("{} {}", kind.display_name(), picked.version));
    };
    for entry in &wanted {
        let pin = entry.picked.pin.clone();
        match (&mut changed.runtime, entry.kind) {
            (Runtime::Php(php), ComponentKind::Php) => php.php = pin,
            (Runtime::Php(php), ComponentKind::Node) => php.node = Some(pin),
            (Runtime::Php(php), ComponentKind::Apache | ComponentKind::Nginx) => {
                php.web_server = WebServer {
                    kind: server_kind.unwrap_or(php.web_server.kind),
                    version: pin,
                };
            }
            (Runtime::Js(js), ComponentKind::Node) => {
                js.engine = JsEngine::Node;
                js.version = pin;
            }
            (Runtime::Js(js), ComponentKind::Bun) => {
                js.engine = JsEngine::Bun;
                js.version = pin;
            }
            _ => {}
        }
        describe_build(entry.kind, &entry.picked);
    }
    if node_none && let Runtime::Php(php) = &mut changed.runtime {
        php.node = None;
        list.push("no Node.js".to_owned());
    }
    if let Some(domain) = domain {
        list.push(format!("domain {domain}"));
        changed.domain = domain;
    }
    if let Some(port) = changes.port {
        match &mut changed.runtime {
            Runtime::Php(php) => php.backend_port = Port(port),
            Runtime::Js(js) => js.app_port = Port(port),
        }
        list.push(format!("port {port}"));
    }
    if let Some(names) = start_with {
        list.push(if names.is_empty() {
            "Start with nothing".to_owned()
        } else {
            format!("Start with {}", names.join(", "))
        });
        changed.start_with = names;
    }
    if let Some(on) = changes.start_on_open {
        changed.behaviour.start_on_open = on;
        list.push(format!(
            "start when PenDevo opens {}",
            if on { "on" } else { "off" }
        ));
    }
    if let Some(command) = &changes.command {
        let command = command.trim();
        if command.is_empty() {
            changed.commands.processes.clear();
            list.push("no app process".to_owned());
        } else {
            match changed.commands.processes.first_mut() {
                Some(first) => first.command = command.to_owned(),
                None => changed.commands.processes.push(ProcessCommand {
                    name: COMMAND_NAME.to_owned(),
                    command: command.to_owned(),
                    auto_restart: false,
                }),
            }
            list.push(format!("start command {command}"));
        }
    }
    if changed == old {
        let view = find_project(snapshot, &name)?;
        return Ok(config_of(
            snapshot,
            view,
            Vec::new(),
            Some(format!(
                "Nothing changed: {name} already has these settings."
            )),
        ));
    }

    // Save as the app does, and wait for its notice.
    let was_up = matches!(
        view.status,
        ProjectStatus::Running | ProjectStatus::Starting
    );
    let message = save_project(core, changed, was_up, deadline, timeout)?;
    let snapshot = core.snapshot();
    let view = find_project(&snapshot, &name)?;
    Ok(config_of(&snapshot, view, list, Some(message)))
}

/// Saves a changed project as Save in the app does, and waits for the app's notice and, for a
/// project that was running, until it runs again with what changed.
///
/// * `core` - the handle to the engine.
/// * `changed` - the project with its changes.
/// * `was_up` - it was running or starting before the change.
/// * `deadline` - when the wait for the restart ends.
/// * `timeout` - the time the deadline was set from, for the message.
///
/// Returns what was done, or why it was not saved.
pub(super) fn save_project(
    core: &CoreHandle,
    changed: Project,
    was_up: bool,
    deadline: Instant,
    timeout: Duration,
) -> Result<String, Failure> {
    let name = changed.name.to_string();
    let notice_mark = core
        .snapshot()
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0);
    core.send(Command::SaveProject(Box::new(changed)));
    let save_deadline = Instant::now() + SAVE_WAIT;
    let saved_text = loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        let notices: Vec<&crate::api::Notice> = snapshot
            .notices
            .iter()
            .filter(|notice| notice.id > notice_mark)
            .collect();
        if let Some(notice) = notices
            .iter()
            .find(|notice| notice.level == NoticeLevel::Success && notice.text.contains(&name))
        {
            break notice.text.clone();
        }
        if let Some(notice) = notices
            .iter()
            .find(|notice| matches!(notice.level, NoticeLevel::Error | NoticeLevel::Warning))
        {
            return Err(failed(format!("{name} was not changed: {}", notice.text)));
        }
        if Instant::now() >= save_deadline {
            return Err(failed(format!(
                "PenDevo did not confirm the save of {name} within {} s. Run pendevo config \
                 {name} to see its settings.",
                SAVE_WAIT.as_secs()
            )));
        }
    };

    // A running project restarts what changed: wait until it runs again.
    let mut message = saved_text;
    if was_up {
        loop {
            let snapshot = core.snapshot();
            let Ok(view) = find_project(&snapshot, &name) else {
                break;
            };
            let settled = !view.busy
                && matches!(
                    view.status,
                    ProjectStatus::Running | ProjectStatus::Crashed | ProjectStatus::Stopped
                );
            if settled {
                if view.status != ProjectStatus::Running {
                    let error = view.error.clone().unwrap_or_default();
                    return Err(failed(format!(
                        "{name} was saved, but it did not run again: {error} Run pendevo logs \
                         {name} to see why."
                    )));
                }
                message.push_str(" It runs again.");
                break;
            }
            if Instant::now() >= deadline {
                message.push_str(&format!(
                    " It is still restarting after {} s; run pendevo describe {name} to see \
                     where it stands.",
                    timeout.as_secs()
                ));
                break;
            }
            std::thread::sleep(POLL);
        }
    }
    Ok(message)
}

/// Deletes a project as Delete in the app does (a running one is stopped first) and waits
/// until it is gone. Its code folder and databases are kept.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `project` - the project.
/// * `timeout` - how long the stop and delete may take.
///
/// Returns the project's name and what was done, or why it was not deleted.
pub(super) fn delete_project(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    timeout: Duration,
) -> Result<(String, String), Failure> {
    let view = find_project(snapshot, project)?;
    let name = view.name().to_owned();
    let folder: PathBuf = view.project.folder.clone();
    let Ok(id) = ProjectId::new(&name) else {
        return Err(refused(format!("{name} is not a valid project name.")));
    };
    let notice_mark = core
        .snapshot()
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0);
    core.send(Command::DeleteProject(id));
    let deadline = Instant::now() + timeout;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if find_project(&snapshot, &name).is_err() {
            let warning = snapshot.notices.iter().find(|notice| {
                notice.id > notice_mark
                    && notice.level == NoticeLevel::Warning
                    && notice.text.contains(&name)
            });
            let message = match warning {
                Some(notice) => notice.text.clone(),
                None => format!(
                    "{name} deleted: its settings, generated config, logs and proxy route are \
                     gone. Its code folder {} and its databases were kept.",
                    folder.display()
                ),
            };
            return Ok((name, message));
        }
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "{name} is still being stopped and deleted after {} s; PenDevo goes on with \
                 it. Run pendevo list in a moment.",
                timeout.as_secs()
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_install_is_listed_only_with_a_composer_json() {
        let commands = Commands {
            install: vec![InstallStep::Composer, InstallStep::Node],
            ..Commands::default()
        };
        let folder = std::env::temp_dir().join(format!("pendevo-words-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let node_only = vec!["npm install (or pnpm, yarn by the lockfile)".to_owned()];
        assert_eq!(install_words(&commands, Some(&folder)), node_only);
        std::fs::write(folder.join("composer.json"), "{}").unwrap();
        assert_eq!(install_words(&commands, Some(&folder)).len(), 2);
        // A template writes composer.json itself.
        assert_eq!(install_words(&commands, None).len(), 2);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn web_servers_are_read_with_or_without_a_version() {
        assert_eq!(
            parse_web_server("nginx").unwrap(),
            (WebServerKind::Nginx, None)
        );
        assert_eq!(
            parse_web_server("Apache@2.4.65").unwrap(),
            (WebServerKind::Apache, Some("2.4.65".to_owned()))
        );
        assert!(
            parse_web_server("caddy")
                .unwrap_err()
                .contains("apache or nginx")
        );
    }

    #[test]
    fn a_dry_run_names_the_command_that_creates_it() {
        let request = CreateRequest {
            template: Some("laravel".to_owned()),
            php: Some("8.3".to_owned()),
            command: Some("php artisan serve --port {port}".to_owned()),
            start_with: Some(Vec::new()),
            dry_run: true,
            ..CreateRequest::default()
        };
        assert_eq!(
            without_dry_run(&request),
            "pendevo create --template laravel --php 8.3 --start-with none --command \"php \
             artisan serve --port {port}\""
        );
    }
}
