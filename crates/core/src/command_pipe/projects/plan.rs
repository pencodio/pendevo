//! Planning a create: the services (database instances, Mailpit, Meilisearch, Redis), the PHP
//! extensions, the `.env` keys, and the whole create plan a dry run prints.

use std::path::Path;

use super::versions::{
    Picked, check_node_minimum, pick_by_rules, pick_default, pick_typed, picked_from,
};
use super::{
    COMMAND_NAME, engine_component, install_words, manager_word, parse_web_server, process_lines,
    refused, same_folder, server_component,
};
use crate::api::{CreateProject, RuntimeRequest, Snapshot};
use crate::catalog::{ComponentKind, Release};
use crate::command_pipe::answers::{instance_version, proxy_url};
use crate::command_pipe::components::missing_version;
use crate::command_pipe::protocol::{
    Choice, CreatePlan, CreateRequest, EnvPlan, Failure, FailureKind, PlannedBuild,
    PlannedExtension, PlannedService,
};
use crate::databases::instance::{Engine, suggest_name};
use crate::ports::Port;
use crate::project::{
    JsEngine, JsRuntime, PhpRuntime, ProcessCommand, ProjectId, Runtime, Template, WebServer,
};
use crate::settings::WebServerKind;
use crate::templates::choices::{
    FolderKind, PHP_BUILT_IN_EXTENSIONS, TEMPLATES, examine_folder, free_name, full_domain,
    name_from, nearest_versions, pick_in_range, suggested_name, suggested_start_with,
    template_from_word, template_word, version_matches,
};
use crate::templates::repo::{RepoNeeds, ServiceKind, read_repo};
use crate::templates::versions::VersionRange;
use crate::templates::{ViteFlavour, default_commands, needs_php, node_minimum, template_label};

/// The warning of a start command PenDevo cannot add the port to.
const PORT_WARNING: &str = "PenDevo does not know this framework, so it cannot add the port to \
     the start command: make sure the app listens on the port in the PORT variable (PenDevo \
     sets it), or give the command with --command and {port} where the port goes.";

/// Returns an instance's name as PenDevo knows it, read in any case.
///
/// * `snapshot` - the instances.
/// * `names` - the names typed.
///
/// Returns the names, or a not-found failure for one no instance has.
pub(super) fn known_instances(
    snapshot: &Snapshot,
    names: &[String],
) -> Result<Vec<String>, Failure> {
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

/// What a create does with one database instance (roadmap 22.9).
#[derive(Debug, Clone)]
pub(super) enum InstanceStep {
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
pub(super) struct ServiceWork {
    pub(super) engine: Engine,
    pub(super) step: InstanceStep,
    /// The database made on it.
    pub(super) database: Option<String>,
}

impl ServiceWork {
    /// Returns the instance's name.
    pub(super) fn name(&self) -> &str {
        match &self.step {
            InstanceStep::Reuse { name } | InstanceStep::Create { name, .. } => name,
        }
    }
}

/// A create worked out: the plan shown, New project's command, the builds it downloads, and
/// the work on instances, Mailpit and extensions around it (roadmap 22.9).
pub(super) struct CreateWork {
    pub(super) plan: CreatePlan,
    pub(super) create: CreateProject,
    pub(super) downloads: Vec<Release>,
    pub(super) services: Vec<ServiceWork>,
    /// Mailpit is needed; the release to install first when it is not installed.
    pub(super) mailpit: Option<Option<Release>>,
    /// The PHP extensions to turn on once the project exists.
    pub(super) extensions: Vec<String>,
    /// The `DB_CONNECTION` of the repo, kept by `--write-env` where it can be.
    pub(super) db_connection: Option<String>,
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
pub(super) fn plan_create(
    snapshot: &Snapshot,
    request: &CreateRequest,
) -> Result<CreateWork, Failure> {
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
