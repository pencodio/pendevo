//! Planning a create: works out a new project as New project would, one named step at a time
//! (template, folder and name, what the folder holds, the repo's needs, runtime, builds,
//! domain, services, On start commands and the web root). Nothing is written.

use std::path::{Path, PathBuf};

use super::plan::{CreateWork, ServicesPlan, env_keys, plan_extensions, plan_services};
use super::versions::{Picked, check_node_minimum, pick_by_rules, pick_default, pick_typed};
use super::{
    COMMAND_NAME, install_words, manager_word, parse_web_server, process_lines, same_folder,
};
use crate::api::{CreateProject, RuntimeRequest, Snapshot};
use crate::catalog::{ComponentKind, Release};
use crate::command_pipe::answers::proxy_url;
use crate::command_pipe::protocol::{
    Choice, CreatePlan, CreateRequest, EnvPlan, Failure, FailureKind, PlannedBuild,
};
use crate::command_pipe::refused;
use crate::ports::Port;
use crate::project::{
    Commands, JsEngine, JsRuntime, PhpRuntime, ProcessCommand, ProjectId, Runtime, Template,
    WebServer,
};
use crate::settings::WebServerKind;
use crate::templates::choices::{
    FolderKind, TEMPLATES, examine_folder, free_name, full_domain, name_from, suggested_name,
    template_from_word, template_word,
};
use crate::templates::repo::{RepoNeeds, read_repo};
use crate::templates::{ViteFlavour, default_commands, needs_php, node_minimum, template_label};

/// The warning of a start command PenDevo cannot add the port to.
const PORT_WARNING: &str = "PenDevo does not know this framework, so it cannot add the port to \
     the start command: make sure the app listens on the port in the PORT variable (PenDevo \
     sets it), or give the command with --command and {port} where the port goes.";

/// The runtime a new project gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewRuntime {
    Php,
    Js(JsEngine),
}

/// Where a new project goes and what it is called, with where each came from.
struct PlannedPlace {
    folder: PathBuf,
    folder_from: &'static str,
    id: ProjectId,
    name_from: &'static str,
}

/// What the project folder holds, as the plan shows it.
struct FolderContents {
    /// "php", "node", "bun" or "static" for an existing folder, "new" for a template.
    word: String,
    /// What examining an existing folder found; `None` for a template.
    examined: Option<FolderKind>,
    /// The JavaScript framework the folder uses, when one is known.
    framework: Option<String>,
}

/// The builds a create lists, and the ones it downloads first.
#[derive(Default)]
struct BuildList {
    builds: Vec<PlannedBuild>,
    downloads: Vec<Release>,
}

impl BuildList {
    /// Adds a picked build, and its download when it is not installed.
    ///
    /// * `kind` - the component.
    /// * `picked` - the build.
    fn add(&mut self, kind: ComponentKind, picked: &Picked) {
        self.builds.push(picked.planned(kind));
        if let Some(release) = &picked.download {
            self.downloads.push(release.clone());
        }
    }
}

/// The builds of a new project and the runtime they make.
struct PlannedRuntime {
    list: BuildList,
    /// The PHP build of a PHP project, which the extensions are planned for.
    php: Option<Picked>,
    /// The runtime as the New project command carries it.
    request: RuntimeRequest,
    /// The runtime as the project saves it, for the default On start commands.
    value: Runtime,
}

/// The On start commands of a new project.
struct PlannedCommands {
    commands: Commands,
    processes_from: String,
    /// The commands the New project command carries; `None` keeps the template's.
    sent: Option<Commands>,
    /// The web root the template or the folder suggests.
    default_root: String,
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
    plan_create_for(snapshot, request, false)
}

/// Works out a new project as [`plan_create`] does.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `request` - what the command asked for.
/// * `not_set_up_ok` - a `package.json` without a dev or start script is planned with no
///   start command (Not set up, as Existing folder in the app makes it) instead of refused.
///
/// Returns the plan and the New project command, or why the project cannot be made.
fn plan_create_for(
    snapshot: &Snapshot,
    request: &CreateRequest,
    not_set_up_ok: bool,
) -> Result<CreateWork, Failure> {
    let (template, template_from) = read_template(request)?;
    let existing = template == Template::Existing;
    let place = plan_place(snapshot, request, template)?;
    let mut warnings: Vec<String> = Vec::new();
    let contents = examine_contents(&place.folder, request, existing, not_set_up_ok)?;
    let needs = read_needs(&place.folder, request, existing, &mut warnings)?;
    let (runtime, runtime_from) = pick_runtime(request, template, contents.examined.as_ref())?;
    let planned = match runtime {
        NewRuntime::Php => plan_php_builds(
            snapshot,
            request,
            template,
            &needs,
            &contents,
            &mut warnings,
        )?,
        NewRuntime::Js(engine) => {
            plan_js_builds(snapshot, request, template, engine, &needs, &mut warnings)?
        }
    };
    let (domain, domain_from) = plan_domain(snapshot, request, &place.id)?;
    let services = plan_services(snapshot, &needs, request, template, place.id.as_str())?;
    let start_with = services.start_with.clone();
    let (extensions, extension_work) = plan_extensions(
        snapshot,
        planned.php.as_ref(),
        &needs.extensions,
        &mut warnings,
    );
    let package_manager = plan_package_manager(&needs, contents.examined.as_ref(), runtime);
    let env = plan_env(request, &place.folder, &services);
    let mut notes = needs.notes.clone();
    notes.extend(services.notes.iter().cloned());
    let PlannedCommands {
        commands,
        processes_from,
        sent: sent_commands,
        default_root,
    } = plan_commands(
        request,
        template,
        runtime,
        &planned.value,
        &place.folder,
        contents.examined.as_ref(),
        &mut warnings,
    );
    if matches!(contents.examined, Some(FolderKind::Static)) {
        warnings.push(
            "Static HTML: the web server serves the files as they are (PHP is there too, if \
             PHP files are added later)."
                .to_owned(),
        );
    }
    let (web_root, web_root_from) = plan_web_root(
        request,
        &place.folder,
        existing,
        default_root,
        &mut warnings,
    )?;
    let vite = read_vite(request, template)?;

    let url = proxy_url(snapshot, &domain);
    let runtime_word = match runtime {
        NewRuntime::Php => "php",
        NewRuntime::Js(JsEngine::Node) => "node",
        NewRuntime::Js(JsEngine::Bun) => "bun",
    };
    let create = CreateProject {
        name: place.id.to_string(),
        folder: place.folder.clone(),
        domain: domain.clone(),
        aliases: Vec::new(),
        template,
        runtime: planned.request,
        commands: sent_commands,
        vite,
        port: request.port.map(Port),
        open_terminal: false,
        start_with: start_with.value.clone(),
        web_root: request.web_root.as_ref().map(|_| web_root.clone()),
    };
    let questions = services.questions.clone();
    let plan_folder = place.folder.clone();
    let plan = CreatePlan {
        created: false,
        name: Choice::new(place.id.to_string(), place.name_from),
        folder: Choice::new(place.folder, place.folder_from),
        template: Choice::new(template_word(template).to_owned(), template_from),
        folder_kind: contents.word,
        framework: contents.framework,
        runtime: Choice::new(runtime_word.to_owned(), runtime_from),
        builds: planned.list.builds,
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
        downloads: planned.list.downloads,
        services: services.work,
        mailpit: services.mailpit,
        extensions: extension_work,
        db_connection: needs.db_connection.clone(),
    })
}

/// Works out a project for a folder found in a parked folder (roadmap 39) as `pendevo create`
/// in that folder would: the same defaults, folder reading and repo needs. Two differences
/// (roadmap 39.2): a `package.json` without a dev or start script gives a Not set up project
/// (as Existing folder in the app does) instead of a refusal, and a folder of static files
/// only is a Blank PHP project. Only the New project command is kept: the caller registers
/// the project without downloads, databases, PHP extension changes or a start.
///
/// * `snapshot` - the engine's state as a snapshot.
/// * `folder` - the subfolder of the parked folder.
/// * `name` - the project name, already made safe from the folder's name.
///
/// Returns the New project command, or why `pendevo create` would refuse the folder.
pub(crate) fn plan_parked(
    snapshot: &Snapshot,
    folder: &Path,
    name: &str,
) -> Result<CreateProject, String> {
    let request = CreateRequest {
        folder: Some(folder.to_path_buf()),
        name: Some(name.to_owned()),
        ..CreateRequest::default()
    };
    match plan_create_for(snapshot, &request, true) {
        Ok(work) => {
            let mut create = work.create;
            if work.plan.folder_kind == "static" {
                create.template = Template::Blank;
            }
            Ok(create)
        }
        Err(failure) => Err(failure.message),
    }
}

/// Reads `--template`; without it the project is an existing folder.
///
/// * `request` - what the command asked for.
///
/// Returns the template and where it came from, or a refusal for an unknown template.
fn read_template(request: &CreateRequest) -> Result<(Template, &'static str), Failure> {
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
    Ok((template, template_from))
}

/// Returns whether a project already has the name, read in any case.
///
/// * `snapshot` - the projects.
/// * `name` - the name.
fn name_taken(snapshot: &Snapshot, name: &str) -> bool {
    snapshot
        .projects
        .iter()
        .any(|view| view.name().eq_ignore_ascii_case(name))
}

/// Works out the folder and the name of the new project, and checks that neither is taken.
///
/// * `snapshot` - the projects and the projects folder.
/// * `request` - what the command asked for.
/// * `template` - the template; `Existing` adds a folder that holds code.
///
/// Returns the folder and the name, or why they cannot be used.
fn plan_place(
    snapshot: &Snapshot,
    request: &CreateRequest,
    template: Template,
) -> Result<PlannedPlace, Failure> {
    let (folder, folder_from, name, name_from) = if template == Template::Existing {
        existing_folder_and_name(request)?
    } else {
        new_folder_and_name(snapshot, request, template)?
    };
    let id = ProjectId::new(&name).map_err(|message| {
        refused(format!(
            "\"{name}\" cannot be a project name: {message} Give one with --name."
        ))
    })?;
    if name_taken(snapshot, id.as_str()) {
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
    Ok(PlannedPlace {
        folder,
        folder_from,
        id,
        name_from,
    })
}

/// Works out the folder and name of a project made from an existing folder: `--folder` or
/// the current folder, named by `--name` or the folder's name.
///
/// * `request` - what the command asked for.
///
/// Returns the folder, where it came from, the name and where it came from, or a failure when
/// there is no folder.
fn existing_folder_and_name(
    request: &CreateRequest,
) -> Result<(PathBuf, &'static str, String, &'static str), Failure> {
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
    Ok((folder, folder_from, name, from))
}

/// Works out the folder and name of a project made from a template: the name from `--name`,
/// the folder's name or the template, and the folder from `--folder` or the projects folder.
/// The folder must be empty or new.
///
/// * `snapshot` - the projects and the projects folder.
/// * `request` - what the command asked for.
/// * `template` - the template.
///
/// Returns the folder, where it came from, the name and where it came from, or a refusal for a
/// folder that is not empty.
fn new_folder_and_name(
    snapshot: &Snapshot,
    request: &CreateRequest,
    template: Template,
) -> Result<(PathBuf, &'static str, String, &'static str), Failure> {
    let taken = |name: &str| name_taken(snapshot, name);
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
    Ok((folder, folder_from, name, from))
}

/// Examines what an existing folder holds; a template's folder is "new".
///
/// * `folder` - the project folder.
/// * `request` - what the command asked for (`--command` lets a package.json without a
///   dev or start script through).
/// * `existing` - whether the project is made from an existing folder.
/// * `not_set_up_ok` - let a package.json without a dev or start script through, too.
///
/// Returns what the folder holds, or a refusal for a folder PenDevo cannot run.
fn examine_contents(
    folder: &Path,
    request: &CreateRequest,
    existing: bool,
    not_set_up_ok: bool,
) -> Result<FolderContents, Failure> {
    if !existing {
        return Ok(FolderContents {
            word: "new".to_owned(),
            examined: None,
            framework: None,
        });
    }
    let mut framework: Option<String> = None;
    let (kind, _) = examine_folder(folder);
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
        } if request.command.is_none() && !not_set_up_ok => {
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
    Ok(FolderContents {
        word: word.to_owned(),
        examined: Some(kind),
        framework,
    })
}

/// Reads what the repo's own files ask for (roadmap 22.9), and adds their warnings.
///
/// * `folder` - the project folder.
/// * `request` - what the command asked for.
/// * `existing` - whether the project is made from an existing folder; a template has no
///   repo files yet.
/// * `warnings` - the plan's warnings, added to.
///
/// Returns the needs, or a refusal for `--write-env` with a template.
fn read_needs(
    folder: &Path,
    request: &CreateRequest,
    existing: bool,
    warnings: &mut Vec<String>,
) -> Result<RepoNeeds, Failure> {
    if request.write_env && !existing {
        return Err(refused(
            "--write-env goes with an existing folder: it fills the .env from the folder's \
             .env.example. Leave it out with --template.",
        ));
    }
    let needs = if existing {
        read_repo(folder)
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
    Ok(needs)
}

/// Picks the runtime: PHP, Node.js or Bun, from the options, the template or the folder.
///
/// * `request` - what the command asked for.
/// * `template` - the template.
/// * `examined` - what an existing folder holds.
///
/// Returns the runtime and where it came from, or a refusal for options that do not fit it.
fn pick_runtime(
    request: &CreateRequest,
    template: Template,
    examined: Option<&FolderKind>,
) -> Result<(NewRuntime, &'static str), Failure> {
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
            None => match examined {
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
    Ok((runtime, runtime_from))
}

/// Picks the builds of a PHP project: PHP, the web server, and Node.js when the project needs
/// it (Laravel, or a package.json in the folder).
///
/// * `snapshot` - the installed builds, the catalog and the default builds.
/// * `request` - what the command asked for.
/// * `template` - the template.
/// * `needs` - what the repo's files ask for.
/// * `contents` - what the folder holds.
/// * `warnings` - the plan's warnings, added to.
///
/// Returns the builds and the runtime, or why a build cannot be used.
fn plan_php_builds(
    snapshot: &Snapshot,
    request: &CreateRequest,
    template: Template,
    needs: &RepoNeeds,
    contents: &FolderContents,
    warnings: &mut Vec<String>,
) -> Result<PlannedRuntime, Failure> {
    let defaults = &snapshot.settings.defaults;
    let apache_from = needs
        .apache
        .as_ref()
        .map(|file| format!("{file} rewrite rules"));
    let php = match &request.php {
        Some(typed) => pick_typed(snapshot, ComponentKind::Php, typed, "--php")?,
        None => match pick_by_rules(
            snapshot,
            ComponentKind::Php,
            &needs.php,
            defaults.php.as_deref(),
            warnings,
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
            None => (defaults.web_server, None, "default"),
        },
    };
    let server = match typed_version {
        Some(version) => pick_typed(snapshot, kind.component(), &version, "--web-server")?,
        None => pick_default(snapshot, kind.component(), None, kind_from)?,
    };
    let node = pick_php_node(snapshot, request, template, needs, contents, warnings)?;
    if let Some(node) = &node {
        check_node_minimum(node, template)?;
    }
    let mut list = BuildList::default();
    list.add(ComponentKind::Php, &php);
    list.add(kind.component(), &server);
    if let Some(node) = &node {
        list.add(ComponentKind::Node, node);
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
    Ok(PlannedRuntime {
        list,
        php: Some(php),
        request: request_runtime,
        value,
    })
}

/// Picks the Node.js of a PHP project: `--node` (or none), Laravel's for Vite, or the one
/// the repo asks for when the folder has a package.json.
///
/// * `snapshot` - the installed builds, the catalog and the default builds.
/// * `request` - what the command asked for.
/// * `template` - the template.
/// * `needs` - what the repo's files ask for.
/// * `contents` - what the folder holds.
/// * `warnings` - the plan's warnings, added to.
///
/// Returns the Node.js build, `None` when the project has none, or why it cannot be used.
fn pick_php_node(
    snapshot: &Snapshot,
    request: &CreateRequest,
    template: Template,
    needs: &RepoNeeds,
    contents: &FolderContents,
    warnings: &mut Vec<String>,
) -> Result<Option<Picked>, Failure> {
    let minimum = node_minimum(template);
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
        None if matches!(
            contents.examined,
            Some(FolderKind::Php { package_json: true })
        ) =>
        {
            match pick_by_rules(
                snapshot,
                ComponentKind::Node,
                &needs.node,
                snapshot.settings.defaults.node.as_deref(),
                warnings,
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
    Ok(node)
}

/// Picks the build of a Node.js or Bun project.
///
/// * `snapshot` - the installed builds, the catalog and the default builds.
/// * `request` - what the command asked for.
/// * `template` - the template.
/// * `engine` - Node.js or Bun.
/// * `needs` - what the repo's files ask for.
/// * `warnings` - the plan's warnings, added to.
///
/// Returns the build and the runtime, or why the build cannot be used.
fn plan_js_builds(
    snapshot: &Snapshot,
    request: &CreateRequest,
    template: Template,
    engine: JsEngine,
    needs: &RepoNeeds,
    warnings: &mut Vec<String>,
) -> Result<PlannedRuntime, Failure> {
    let defaults = &snapshot.settings.defaults;
    let minimum = node_minimum(template);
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
    let kind = engine.component();
    let picked = match typed {
        Some((version, option)) => pick_typed(snapshot, kind, &version, option)?,
        None => {
            let (rules, setting) = match engine {
                JsEngine::Node => (&needs.node, defaults.node.as_deref()),
                JsEngine::Bun => (&needs.bun, defaults.bun.as_deref()),
            };
            match pick_by_rules(snapshot, kind, rules, setting, warnings)? {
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
    let mut list = BuildList::default();
    list.add(kind, &picked);
    let request_runtime = RuntimeRequest::Js {
        engine,
        version: picked.pin.clone(),
    };
    let value = Runtime::Js(JsRuntime {
        engine,
        version: picked.pin,
        app_port: Port(0),
    });
    Ok(PlannedRuntime {
        list,
        php: None,
        request: request_runtime,
        value,
    })
}

/// Works out the domain: `--domain` or the name, with the domain suffix; no other project may
/// use it.
///
/// * `snapshot` - the projects and the domain suffix.
/// * `request` - what the command asked for.
/// * `id` - the project's name.
///
/// Returns the domain and where it came from, or a refusal for a domain in use.
fn plan_domain(
    snapshot: &Snapshot,
    request: &CreateRequest,
    id: &ProjectId,
) -> Result<(String, &'static str), Failure> {
    let suffix = &snapshot.settings.proxy.domain_suffix;
    let (domain_typed, domain_from) = match &request.domain {
        Some(domain) => (domain.clone(), "--domain"),
        None => (id.to_string(), "name"),
    };
    let domain = full_domain(&domain_typed, suffix).map_err(refused)?;
    if let Some(taken) = super::domain_taken(&snapshot.projects, &domain, None) {
        return Err(refused(format!("{taken} Give another one with --domain.")));
    }
    Ok((domain, domain_from))
}

/// Picks the package manager of a project with a package.json: the repo's, or the runtime's
/// default.
///
/// * `needs` - what the repo's files ask for.
/// * `examined` - what an existing folder holds.
/// * `runtime` - the runtime.
///
/// Returns the package manager, or `None` for a project without a package.json.
fn plan_package_manager(
    needs: &RepoNeeds,
    examined: Option<&FolderKind>,
    runtime: NewRuntime,
) -> Option<Choice<String>> {
    let has_package_json = matches!(
        examined,
        Some(FolderKind::Php { package_json: true } | FolderKind::Js { .. })
    );
    if !has_package_json {
        return None;
    }
    Some(match &needs.package_manager {
        Some((manager, from)) => Choice::new(manager_word(*manager).to_owned(), from.clone()),
        None if runtime == NewRuntime::Js(JsEngine::Bun) => {
            Choice::new("bun".to_owned(), "default")
        }
        None => Choice::new("npm".to_owned(), "default"),
    })
}

/// Plans the `.env` that `--write-env` fills.
///
/// * `request` - what the command asked for.
/// * `folder` - the project folder.
/// * `services` - the planned services, whose keys go in the file.
///
/// Returns the plan, or `None` without `--write-env`.
fn plan_env(request: &CreateRequest, folder: &Path, services: &ServicesPlan) -> Option<EnvPlan> {
    request.write_env.then(|| {
        let file = folder.join(".env");
        let exists = file.is_file();
        EnvPlan {
            file,
            from_example: !exists && folder.join(".env.example").is_file(),
            backup: exists.then(|| folder.join(".env.bak")),
            keys: env_keys(&services.planned),
            written: false,
        }
    })
}

/// Works out the On start commands: the template's or the folder's, or `--command`.
///
/// * `request` - what the command asked for.
/// * `template` - the template.
/// * `runtime` - the runtime.
/// * `runtime_value` - the runtime as the project saves it.
/// * `folder` - the project folder.
/// * `examined` - what an existing folder holds.
/// * `warnings` - the plan's warnings, added to.
///
/// Returns the commands and the web root the template or the folder suggests.
fn plan_commands(
    request: &CreateRequest,
    template: Template,
    runtime: NewRuntime,
    runtime_value: &Runtime,
    folder: &Path,
    examined: Option<&FolderKind>,
    warnings: &mut Vec<String>,
) -> PlannedCommands {
    let existing = template == Template::Existing;
    let (mut commands, default_root) = default_commands(template, runtime_value, folder);
    let mut processes_from = if existing { "folder" } else { "template" }.to_owned();
    let mut sent = None;
    if let Some(command) = &request.command {
        commands.processes = vec![ProcessCommand {
            name: COMMAND_NAME.to_owned(),
            command: command.clone(),
            auto_restart: false,
        }];
        processes_from = "--command".to_owned();
        sent = Some(commands.clone());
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
    }) = examined
    {
        processes_from = "folder: package.json scripts".to_owned();
        if !suggestion.known_framework {
            warnings.push(PORT_WARNING.to_owned());
        }
    }
    PlannedCommands {
        commands,
        processes_from,
        sent,
        default_root,
    }
}

/// Works out the web root: `--web-root`, or the one the template or the folder suggests.
///
/// * `request` - what the command asked for.
/// * `folder` - the project folder.
/// * `existing` - whether the project is made from an existing folder.
/// * `default_root` - the web root the template or the folder suggests.
/// * `warnings` - the plan's warnings, added to.
///
/// Returns the web root and where it came from, or a refusal for a folder outside the project.
fn plan_web_root(
    request: &CreateRequest,
    folder: &Path,
    existing: bool,
    default_root: String,
    warnings: &mut Vec<String>,
) -> Result<(String, &'static str), Failure> {
    match &request.web_root {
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
            Ok((root, "--web-root"))
        }
        None => {
            let from = if default_root.is_empty() {
                "default"
            } else if existing {
                "folder"
            } else {
                "template"
            };
            Ok((default_root, from))
        }
    }
}

/// Reads `--vite`, which goes with the Vite template only.
///
/// * `request` - what the command asked for.
/// * `template` - the template.
///
/// Returns the Vite flavour (React by default), or a refusal for an unknown one.
fn read_vite(request: &CreateRequest, template: Template) -> Result<ViteFlavour, Failure> {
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
    Ok(vite)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without --web-server, a new PHP project gets the web server Settings › New projects
    /// names, as New project in the app does (roadmap 41.2).
    #[test]
    fn the_web_server_follows_the_new_project_default() {
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = crate::catalog::Catalog::built_in().unwrap().all().to_vec();
        let contents = FolderContents {
            word: "new".to_owned(),
            examined: None,
            framework: None,
        };
        for kind in [WebServerKind::Nginx, WebServerKind::Apache] {
            snapshot.settings.defaults.web_server = kind;
            let planned = plan_php_builds(
                &snapshot,
                &CreateRequest::default(),
                Template::Blank,
                &RepoNeeds::default(),
                &contents,
                &mut Vec::new(),
            )
            .unwrap();
            let Runtime::Php(php) = planned.value else {
                panic!("a PHP runtime expected");
            };
            assert_eq!(php.web_server.kind, kind);
        }
    }
}
