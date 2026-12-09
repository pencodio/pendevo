//! Planning a create: the services (database instances, Mailpit, Meilisearch, Redis), the PHP
//! extensions, the `.env` keys, and the whole create plan a dry run prints.

use super::versions::{Picked, pick_default, picked_from};
use crate::api::{CreateProject, Snapshot};
use crate::catalog::{ComponentKind, Release};
use crate::command_pipe::answers::instance_version;
use crate::command_pipe::components::missing_version;
use crate::command_pipe::protocol::{
    Choice, CreatePlan, CreateRequest, Failure, FailureKind, PlannedExtension, PlannedService,
};
use crate::databases::instance::{Engine, suggest_name};
use crate::project::Template;
use crate::templates::choices::{
    PHP_BUILT_IN_EXTENSIONS, nearest_versions, pick_in_range, suggested_start_with, version_matches,
};
use crate::templates::repo::{RepoNeeds, ServiceKind, ServiceNeed};
use crate::templates::versions::VersionRange;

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
pub(super) struct ServicesPlan {
    pub(super) start_with: Choice<Vec<String>>,
    pub(super) planned: Vec<PlannedService>,
    pub(super) work: Vec<ServiceWork>,
    pub(super) mailpit: Option<Option<Release>>,
    pub(super) questions: Vec<String>,
    pub(super) notes: Vec<String>,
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
pub(super) fn plan_services(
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
    if let Some(names) = &request.start_with {
        plan_named_instances(snapshot, needs, names, &database, &mut result)?;
    } else if needs
        .services
        .iter()
        .any(|need| matches!(need.kind, ServiceKind::Instance(_)))
    {
        plan_repo_instances(snapshot, needs, &database, &mut result)?;
    } else {
        plan_template_instances(snapshot, template, &mut result);
    }
    plan_mailpit(snapshot, needs, &mut result)?;
    Ok(result)
}

/// Uses the instances `--start-with` names as they are. The repo's database goes on the one
/// instance with databases among them; with none or several, a note says how to make it.
///
/// * `snapshot` - the instances.
/// * `needs` - what the repo asks for.
/// * `names` - the names typed.
/// * `database` - the database the repo needs.
/// * `result` - the plan, added to.
///
/// Returns a not-found failure for a name no instance has.
fn plan_named_instances(
    snapshot: &Snapshot,
    needs: &RepoNeeds,
    names: &[String],
    database: &str,
    result: &mut ServicesPlan,
) -> Result<(), Failure> {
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
        let on_it = (database_on.as_deref() == Some(name.as_str())).then(|| database.to_owned());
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
    Ok(())
}

/// Plans each database instance the repo names: an existing one whose version fits, a new one
/// when none fits, or a question when several fit.
///
/// * `snapshot` - the instances and components.
/// * `needs` - what the repo asks for.
/// * `database` - the database the repo needs.
/// * `result` - the plan, added to.
///
/// Returns a failure when a needed build is neither installed nor in the catalog.
fn plan_repo_instances(
    snapshot: &Snapshot,
    needs: &RepoNeeds,
    database: &str,
    result: &mut ServicesPlan,
) -> Result<(), Failure> {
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
        let on_it = engine.has_databases().then(|| database.to_owned());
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
                let name = plan_new_instance(snapshot, need, engine, from, on_it, &taken, result)?;
                taken.push(name.clone());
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
    Ok(())
}

/// Plans a new instance for a repo service no instance fits, on a build whose version fits
/// the repo's (downloaded first when it is not installed).
///
/// * `snapshot` - the components and the catalog.
/// * `need` - the repo's service.
/// * `engine` - its engine.
/// * `from` - where the need came from.
/// * `on_it` - the database made on it, if any.
/// * `taken` - the instance names in use, so the new name is free.
/// * `result` - the plan, added to.
///
/// Returns the new instance's name, or a failure when no build fits.
fn plan_new_instance(
    snapshot: &Snapshot,
    need: &ServiceNeed,
    engine: Engine,
    from: String,
    on_it: Option<String>,
    taken: &[String],
    result: &mut ServicesPlan,
) -> Result<String, Failure> {
    let kind = engine.component();
    let build = match &need.version {
        Some(line) => {
            let range = VersionRange::line(line).unwrap_or_else(|_| VersionRange::any());
            let allows = |version: &str| range.allows(version);
            pick_in_range(&snapshot.components, kind, &allows, None)
                .and_then(|found| picked_from(found, from.clone()))
                .ok_or_else(|| {
                    let nearest = nearest_versions(&snapshot.components, kind, line);
                    missing_version(snapshot, kind, line, &nearest)
                })?
        }
        None => pick_default(snapshot, kind, None, &from)?,
    };
    let name = suggest_name(engine, &build.version, taken);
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
    Ok(name)
}

/// Keeps the template's suggested Start with when the repo names no instances.
///
/// * `snapshot` - the instances.
/// * `template` - the template.
/// * `result` - the plan, changed.
fn plan_template_instances(snapshot: &Snapshot, template: Template, result: &mut ServicesPlan) {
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

/// Plans Mailpit when the repo needs it: reused when it runs, started otherwise, and
/// downloaded first when it is not installed.
///
/// * `snapshot` - Mailpit's state and the catalog.
/// * `needs` - what the repo asks for.
/// * `result` - the plan, added to.
///
/// Returns a failure when Mailpit is neither installed nor in the catalog.
fn plan_mailpit(
    snapshot: &Snapshot,
    needs: &RepoNeeds,
    result: &mut ServicesPlan,
) -> Result<(), Failure> {
    let Some(need) = needs
        .services
        .iter()
        .find(|need| need.kind == ServiceKind::Mailpit)
    else {
        return Ok(());
    };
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
    Ok(())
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
pub(super) fn plan_extensions(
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
pub(super) fn env_keys(services: &[PlannedService]) -> Vec<String> {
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
