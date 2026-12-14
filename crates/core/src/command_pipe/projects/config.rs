//! `pendevo config`: prints a project's settings, or changes them as Save in the app does.

use std::time::Duration;

use super::create::install_release;
use super::plan::known_instances;
use super::versions::{Picked, config_versions, pick_typed};
use super::{
    COMMAND_NAME, install_words, parse_web_server, process_lines, save_project, server_word,
};
use crate::api::{Command, CoreHandle, ProjectStatus, ProjectView, Snapshot};
use crate::catalog::ComponentKind;
use crate::command_pipe::answers::{describe, find_project, project_status_word, proxy_url};
use crate::command_pipe::answers::{live_reload_use, live_skip_paths_use, runtime_word};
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
        live_reload: live_reload_use(view),
        live_skip_paths: live_skip_paths_use(view),
        install: install_words(&project.commands, Some(&project.folder)),
        processes: process_lines(&project.commands),
        changed,
        message,
    }
}

/// Checks that `--url-rewriting` fits the project: it goes with a PHP project on Nginx, the
/// only place the project page offers it; Apache reads `.htaccess` (roadmap 42.10).
///
/// * `name` - the project's name, for the message.
/// * `runtime` - the project's runtime before the change.
/// * `server_kind` - the web server `--web-server` switches to, if any.
///
/// Returns nothing when it fits, or the refusal.
fn check_url_rewriting(
    name: &str,
    runtime: &Runtime,
    server_kind: Option<WebServerKind>,
) -> Result<(), Failure> {
    let Runtime::Php(php) = runtime else {
        return Err(refused(format!(
            "{name} runs on Node.js or Bun, whose dev server answers every URL itself; \
             --url-rewriting goes with a PHP project."
        )));
    };
    if server_kind.unwrap_or(php.web_server.kind) == WebServerKind::Apache {
        return Err(refused(format!(
            "{name} runs on Apache, which reads the folder's .htaccess, so --url-rewriting \
             does nothing there; it is for Nginx. Add --web-server nginx to switch."
        )));
    }
    Ok(())
}

/// Picks the build a project gets when `--web-server` switches the type without a version: the
/// same one the project page picks (roadmap 42.8), the installed build Settings › New projects
/// names, else the newest installed one. Nothing is downloaded unless a version is named.
///
/// * `snapshot` - the installed builds and the Settings defaults.
/// * `kind` - the web server switched to.
///
/// Returns the build, or a refusal when none is installed.
fn switched_server(snapshot: &Snapshot, kind: WebServerKind) -> Result<Picked, Failure> {
    let defaults = &snapshot.settings.defaults;
    let setting = match kind {
        WebServerKind::Apache => defaults.apache.as_deref(),
        WebServerKind::Nginx => defaults.nginx.as_deref(),
    };
    let component = kind.component();
    if let Some(build) = snapshot.components.default_build(component, setting) {
        return Ok(Picked {
            pin: build.id.clone().unwrap_or_else(|| build.version.clone()),
            version: build.version.clone(),
            download: None,
            from: "installed".to_owned(),
        });
    }
    let word = server_word(kind);
    let example = snapshot
        .components
        .releases(component)
        .first()
        .map(|release| release.version.clone())
        .unwrap_or_else(|| "1.28".to_owned());
    Err(refused(format!(
        "No {} build is installed, and switching does not download one. Name the version to \
         download, such as --web-server {word}@{example}, or install one first: pendevo \
         components install {word}.",
        component.display_name()
    )))
}

/// Adds the site address settings to a WordPress project's `wp-config.php` after a new
/// domain, as the project page does, and waits for the engine's notice about it.
///
/// * `core` - the handle to the engine.
/// * `name` - the project.
///
/// Returns what happened, for the command's message.
fn add_site_address(core: &CoreHandle, name: &str) -> String {
    let mark = core
        .snapshot()
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0);
    let Ok(id) = crate::project::ProjectId::new(name) else {
        return String::new();
    };
    core.send(Command::AddWordPressSiteAddress(vec![id]));
    let deadline = crate::command_pipe::deadline_after(SITE_ADDRESS_WAIT);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let snapshot = core.snapshot();
        let notice = snapshot
            .notices
            .iter()
            .find(|notice| notice.id > mark && notice.text.starts_with(&format!("{name}: ")));
        if let Some(notice) = notice {
            return notice.text[name.len() + 2..].to_owned();
        }
        if crate::command_pipe::time_is_up(deadline) {
            return "PenDevo did not say whether it added WP_HOME and WP_SITEURL to \
                    wp-config.php; look at the file."
                .to_owned();
        }
    }
}

/// How long the command waits for the site address settings of a WordPress project.
const SITE_ADDRESS_WAIT: Duration = Duration::from_secs(10);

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
            None => switched_server(snapshot, kind)?,
        };
        wanted.push(Wanted {
            kind: kind.component(),
            picked,
        });
    }
    if changes.url_rewriting.is_some() {
        check_url_rewriting(&name, &old.runtime, server_kind)?;
    }
    let domain = match &changes.domain {
        Some(typed) => {
            let domain =
                full_domain(typed, &snapshot.settings.proxy.domain_suffix).map_err(refused)?;
            // The project's own domain may keep a clash saved before twins were compared.
            if domain != old.domain
                && let Some(taken) =
                    super::domain_taken(&snapshot.projects, &domain, Some(name.as_str()))
            {
                return Err(refused(format!("{taken} Pick another one.")));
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
    let deadline = crate::command_pipe::deadline_after(timeout);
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
    // A new domain of a WordPress site that keeps its address in the database: the site
    // address settings go into wp-config.php, as the ticked box on the project page does
    // (roadmap 42.8).
    let fix_wordpress = changed.domain != old.domain
        && !changes.keep_site_address
        && matches!(
            view.folder_info.wordpress,
            Some(crate::wordpress::SiteAddress::Fixed { .. })
        );
    let mut message = save_project(core, changed, &old, was_up, deadline, timeout)?;
    if fix_wordpress {
        message.push(' ');
        message.push_str(&add_site_address(core, &name));
    }
    let snapshot = core.snapshot();
    let view = find_project(&snapshot, &name)?;
    Ok(config_of(&snapshot, view, list, Some(message)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::php_project;

    /// `--url-rewriting` goes with a PHP project on Nginx, as the project page offers it;
    /// on Apache it is refused, unless `--web-server nginx` switches it too (roadmap 42.10).
    #[test]
    fn url_rewriting_is_refused_on_apache_and_on_node() {
        let mut project = php_project("shop", 8081, 9001);
        assert!(check_url_rewriting("shop", &project.runtime, None).is_ok());
        if let Runtime::Php(php) = &mut project.runtime {
            php.web_server.kind = WebServerKind::Apache;
        }
        let refusal = check_url_rewriting("shop", &project.runtime, None).unwrap_err();
        assert!(
            refusal.message.contains("runs on Apache"),
            "{}",
            refusal.message
        );
        assert!(
            refusal.message.contains("--web-server nginx"),
            "{}",
            refusal.message
        );
        assert!(check_url_rewriting("shop", &project.runtime, Some(WebServerKind::Nginx)).is_ok());
        let php = php_project("blog", 8082, 9002);
        assert!(check_url_rewriting("blog", &php.runtime, Some(WebServerKind::Apache)).is_err());
        let mut node = php_project("app", 3000, 9003);
        node.runtime = Runtime::Js(crate::project::JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        let refusal = check_url_rewriting("app", &node.runtime, None).unwrap_err();
        assert!(
            refusal.message.contains("Node.js or Bun"),
            "{}",
            refusal.message
        );
    }
}
