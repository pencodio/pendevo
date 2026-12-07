//! `pendevo config`: prints a project's settings, or changes them as Save in the app does.

use std::time::{Duration, Instant};

use super::create::install_release;
use super::plan::known_instances;
use super::versions::{Picked, config_versions, pick_default, pick_typed};
use super::{
    COMMAND_NAME, install_words, parse_web_server, process_lines, save_project, server_word,
};
use crate::api::{CoreHandle, ProjectStatus, ProjectView, Snapshot};
use crate::catalog::ComponentKind;
use crate::command_pipe::answers::runtime_word;
use crate::command_pipe::answers::{describe, find_project, project_status_word, proxy_url};
use crate::command_pipe::components::refresh_missing;
use crate::command_pipe::protocol::{ConfigChanges, Failure, Progress, ProjectConfig};
use crate::command_pipe::refused;
use crate::ports::Port;
use crate::project::{JsEngine, ProcessCommand, Runtime, Template, WebServer};
use crate::settings::WebServerKind;
use crate::templates::choices::full_domain;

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
        url_rewriting: match &project.runtime {
            Runtime::Php(_) => Some(project.url_rewriting.word().to_owned()),
            Runtime::Js(_) => None,
        },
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
pub(in crate::command_pipe) fn project_config(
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
    if changes.url_rewriting.is_some() && !is_php {
        return Err(refused(format!(
            "{name} runs on Node.js or Bun, whose dev server answers every URL itself; \
             --url-rewriting goes with a PHP project."
        )));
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
            Some(version) => pick_typed(snapshot, kind.component(), &version, "--web-server")?,
            None if kind == php.web_server.kind => Picked {
                pin: php.web_server.version.clone(),
                version: snapshot
                    .components
                    .version_of(kind.component(), &php.web_server.version),
                download: None,
                from: "kept".to_owned(),
            },
            None => pick_default(snapshot, kind.component(), None, "default")?,
        };
        wanted.push(Wanted {
            kind: kind.component(),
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
    }
    if node_none && let Runtime::Php(php) = &mut changed.runtime {
        php.node = None;
    }
    if let Some(domain) = domain {
        changed.domain = domain;
    }
    if let Some(port) = changes.port {
        match &mut changed.runtime {
            Runtime::Php(php) => php.backend_port = Port(port),
            Runtime::Js(js) => js.app_port = Port(port),
        }
    }
    if let Some(names) = start_with {
        changed.start_with = names;
    }
    if let Some(on) = changes.start_on_open {
        changed.behaviour.start_on_open = on;
    }
    if let Some(setting) = changes.url_rewriting {
        changed.url_rewriting = setting;
    }
    if let Some(command) = &changes.command {
        let command = command.trim();
        if command.is_empty() {
            changed.commands.processes.clear();
        } else {
            match changed.commands.processes.first_mut() {
                Some(first) => first.command = command.to_owned(),
                None => changed.commands.processes.push(ProcessCommand {
                    name: COMMAND_NAME.to_owned(),
                    command: command.to_owned(),
                    auto_restart: false,
                }),
            }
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
    // What changed, named as the project page names it (roadmap 22.12).
    let list: Vec<String> =
        crate::setting_changes::project_changes(&old, &changed, &core.snapshot().components)
            .iter()
            .map(ToString::to_string)
            .collect();
    let message = save_project(core, changed, was_up, deadline, timeout)?;
    let snapshot = core.snapshot();
    let view = find_project(&snapshot, &name)?;
    Ok(config_of(&snapshot, view, list, Some(message)))
}
