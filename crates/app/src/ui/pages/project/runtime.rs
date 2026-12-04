// 1.3b, 1.3c, 1.3j: the Runtime tab of the project page.

//! The Runtime tab (spec: Runtime versions and switching): PHP version, Apache or Nginx and its
//! version, Node.js, ports and workers for PHP projects; Node.js or Bun, the package manager,
//! the dev command and the port for Node and Bun projects. Both end with the database
//! instances the project starts with, and a Connection details block for each of them
//! (design updates AE).

use eframe::egui::{self, Align, Align2, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};
use pendevo_core::api::{Components, InstanceView, ProjectView, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::instance::Engine;
use pendevo_core::ports::Port;
use pendevo_core::project::{JsEngine, Project, Runtime, Template};
use pendevo_core::settings::WebServerKind;
use pendevo_core::templates::detect::PackageManager;

use crate::app::{Page, UiState};
use crate::ui::format;
use crate::ui::pages::databases::connection;
use crate::ui::pages::project::form::{self, RUNTIME_ROW, RowStatus};
use crate::ui::pages::project::{Change, changes, is_changed};
use crate::ui::pen::{self, ButtonSize, PenButton, Segment};
use crate::ui::theme::theme;
use crate::ui::widgets::multi_select;

/// Returns whether saving the draft makes the next start reinstall `node_modules`: the
/// engine or the major Node.js version changed.
///
/// * `saved` - the saved project.
/// * `draft` - the edited copy.
/// * `components` - the installed builds, to read the version a build id stands for.
pub fn needs_reinstall(saved: &Project, draft: &Project, components: &Components) -> bool {
    let node_major = |pin: &str| major(&components.version_of(ComponentKind::Node, pin));
    match (&saved.runtime, &draft.runtime) {
        (Runtime::Js(old), Runtime::Js(new)) => {
            let old_kind = engine_kind(old.engine);
            let new_kind = engine_kind(new.engine);
            old.engine != new.engine
                || major(&components.version_of(old_kind, &old.version))
                    != major(&components.version_of(new_kind, &new.version))
        }
        (Runtime::Php(old), Runtime::Php(new)) => match (&old.node, &new.node) {
            (Some(old), Some(new)) => node_major(old) != node_major(new),
            _ => false,
        },
        _ => true,
    }
}

/// Returns the component of a JavaScript engine.
///
/// * `engine` - Node.js or Bun.
fn engine_kind(engine: JsEngine) -> ComponentKind {
    match engine {
        JsEngine::Node => ComponentKind::Node,
        JsEngine::Bun => ComponentKind::Bun,
    }
}

/// Returns the major part of a version ("24.11.0" → 24).
///
/// * `version` - the version.
fn major(version: &str) -> u64 {
    version
        .split('.')
        .next()
        .and_then(|part| part.parse().ok())
        .unwrap_or(0)
}

/// The builds a dropdown offers: the pin each saves and how each is shown.
struct Versions {
    values: Vec<String>,
    labels: Vec<form::BuildChoice>,
}

/// Returns the installed builds of a component, newest first, with the current pin added
/// when its build is missing. Each value is a build id; a build that an older project pins by
/// version keeps that pin, so opening the page changes nothing.
///
/// * `snapshot` - the snapshot with the installed components and the catalog.
/// * `kind` - the component.
/// * `current` - the pin the project uses: a build id or a version.
fn versions(snapshot: &Snapshot, kind: ComponentKind, current: &str) -> Versions {
    let components = &snapshot.components;
    let current_build = if current.is_empty() {
        None
    } else {
        components.build(kind, current)
    };
    let mut values = Vec::new();
    let mut labels = Vec::new();
    for build in components.usable_builds(kind) {
        let is_current = current_build.is_some_and(|found| std::ptr::eq(found, build));
        let value = if is_current {
            current.to_owned()
        } else {
            format::build_pin(build)
        };
        let lts = components
            .catalog
            .iter()
            .any(|release| release.kind == kind && release.version == build.version && release.lts);
        let mut label = form::BuildChoice::of_build(build);
        if kind == ComponentKind::Node && lts {
            label = label.with_note("LTS");
        }
        values.push(value);
        labels.push(label);
    }
    if !current.is_empty() && !values.iter().any(|value| value == current) {
        // A missing build shows its folder name with "8.4.15 · missing" (1.3i).
        let version = components.version_of(kind, current);
        let title = match components.pinned_build(kind, current) {
            Some(pinned) if !pinned.folder.is_empty() => pinned.folder.clone(),
            _ => version.clone(),
        };
        values.push(current.to_owned());
        labels.push(form::BuildChoice::plain(&title).with_note(&format!("{version} · missing")));
    }
    Versions { values, labels }
}

/// Draws a red note under a build dropdown whose build is missing (1.3i).
///
/// * `ui` - where to draw.
/// * `snapshot` - the installed builds.
/// * `kind` - the component.
/// * `pin` - the pin picked in the draft.
///
/// Returns whether the build is missing and the note was drawn.
fn missing_note(ui: &mut Ui, snapshot: &Snapshot, kind: ComponentKind, pin: &str) -> bool {
    if pin.is_empty() || snapshot.components.build(kind, pin).is_some() {
        return false;
    }
    let theme = crate::ui::theme::theme();
    let version = snapshot.components.version_of(kind, pin);
    let name = if pendevo_core::builds::resolve::is_build_id(kind, &version) {
        format!("This {} build", kind.display_name())
    } else {
        format!("{} {version}", kind.display_name())
    };
    pen::wrapped(
        ui,
        format!("{name} is not in the bin folder. Install puts it back, or choose another build."),
        theme.body(12.0),
        theme.error_text,
    );
    true
}

/// Draws a build dropdown and writes the picked pin back.
///
/// * `ui` - where to draw.
/// * `name` - what the dropdown picks, unique on the page.
/// * `versions` - the choices.
/// * `current` - the pin, changed on a pick.
/// * `width` - the dropdown's width.
fn version_select(ui: &mut Ui, name: &str, versions: &Versions, current: &mut String, width: f32) {
    let mut selected = versions
        .values
        .iter()
        .position(|value| value == current)
        .unwrap_or(0);
    if form::build_select(ui, name, &mut selected, &versions.labels, width, 30.0)
        && let Some(value) = versions.values.get(selected)
    {
        *current = value.clone();
    }
}

/// Returns the row status for a field: "changed · Undo" when it has an unsaved change.
///
/// * `changes` - the unsaved changes.
/// * `field` - the field.
fn status(changes: &[Change], field: &str) -> RowStatus {
    if is_changed(changes, field) {
        RowStatus::Changed("Undo")
    } else {
        RowStatus::None
    }
}

/// Draws a port or count field that writes a number back when it parses.
///
/// * `ui` - where to draw.
/// * `name` - what the field holds, for screen readers.
/// * `text` - the field's text.
/// * `value` - the number, changed when the text parses.
fn number_field(ui: &mut Ui, name: &str, text: &mut String, value: &mut u16) {
    let response = form::text_field(ui, name, text, 110.0, true, false);
    if response.changed()
        && let Ok(number) = text.trim().parse()
    {
        *value = number;
    }
}

/// Draws the Runtime tab.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `snapshot` - for the installed versions.
pub fn show(ui: &mut Ui, state: &mut UiState, view: &ProjectView, snapshot: &Snapshot) {
    match &view.project.runtime {
        Runtime::Php(_) => php_runtime(ui, state, view, snapshot),
        Runtime::Js(_) => js_runtime(ui, state, view, snapshot),
    }
}

/// The Runtime tab of a PHP project (1.3b).
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `snapshot` - for the installed versions.
fn php_runtime(ui: &mut Ui, state: &mut UiState, view: &ProjectView, snapshot: &Snapshot) {
    form::title(
        ui,
        "Runtime",
        "Versions this project runs with. Only the parts you change restart.",
    );
    let page = &mut state.project;
    let (Some(saved), Some(draft)) = (page.saved.clone(), page.draft.as_mut()) else {
        return;
    };
    let fields = &mut page.fields;
    let start_with_open = &mut page.start_with_open;
    let mut link: Option<DatabasesLink> = None;
    let Runtime::Php(old) = &saved.runtime else {
        return;
    };
    let process_commands: Vec<String> = draft
        .commands
        .processes
        .iter()
        .map(|process| process.command.clone())
        .collect();
    let template = draft.template;
    let current = changes(&saved, draft);
    let Runtime::Php(runtime) = &mut draft.runtime else {
        return;
    };
    let mut undo: Option<&'static str> = None;
    form::card(ui, |ui| {
        let php_versions = versions(snapshot, ComponentKind::Php, &runtime.php);
        if form::row(
            ui,
            RUNTIME_ROW,
            true,
            "PHP",
            status(&current, "php"),
            |ui| {
                version_select(ui, "PHP version", &php_versions, &mut runtime.php, 240.0);
                if !missing_note(ui, snapshot, ComponentKind::Php, &runtime.php) {
                    form::note(ui, "Restarts php-cgi only.");
                }
            },
        ) {
            undo = Some("php");
        }
        if form::row(
            ui,
            RUNTIME_ROW,
            false,
            "Web server",
            status(&current, "web_server"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mut index = match runtime.web_server.kind {
                        WebServerKind::Apache => 0,
                        WebServerKind::Nginx => 1,
                    };
                    let segments = [Segment::new("Apache"), Segment::new("Nginx")];
                    if pen::segmented(ui, &mut index, &segments, 30.0, 13.0) {
                        let kind = if index == 0 {
                            WebServerKind::Apache
                        } else {
                            WebServerKind::Nginx
                        };
                        runtime.web_server.kind = kind;
                        runtime.web_server.version = if kind == old.web_server.kind {
                            old.web_server.version.clone()
                        } else {
                            default_server_version(snapshot, kind)
                        };
                    }
                    let component = match runtime.web_server.kind {
                        WebServerKind::Apache => ComponentKind::Apache,
                        WebServerKind::Nginx => ComponentKind::Nginx,
                    };
                    let server_versions =
                        versions(snapshot, component, &runtime.web_server.version);
                    version_select(
                        ui,
                        "Web server version",
                        &server_versions,
                        &mut runtime.web_server.version,
                        210.0,
                    );
                });
                let server_component = format::server_component(runtime.web_server.kind);
                if missing_note(ui, snapshot, server_component, &runtime.web_server.version) {
                } else if runtime.web_server != old.web_server {
                    form::note(
                        ui,
                        &format!(
                            "Was {} {}. Same backend port; the proxy route does not change.",
                            format::web_server_name(old.web_server.kind),
                            snapshot.components.version_of(
                                format::server_component(old.web_server.kind),
                                &old.web_server.version
                            )
                        ),
                    );
                } else {
                    form::note(
                        ui,
                        "Same backend port either way; the proxy route does not change.",
                    );
                }
            },
        ) {
            undo = Some("web_server");
        }
        if form::row(
            ui,
            RUNTIME_ROW,
            false,
            "Node.js",
            status(&current, "node"),
            |ui| {
                let node = runtime.node.clone().unwrap_or_default();
                let mut node_versions = versions(snapshot, ComponentKind::Node, &node);
                node_versions.values.insert(0, String::new());
                node_versions
                    .labels
                    .insert(0, form::BuildChoice::nothing("None"));
                let mut picked = node.clone();
                version_select(ui, "Node.js version", &node_versions, &mut picked, 240.0);
                if picked != node {
                    runtime.node = (!picked.is_empty()).then_some(picked);
                }
                let runs = if process_commands.is_empty() {
                    "No Node commands yet.".to_owned()
                } else {
                    format!("Runs {}.", process_commands.join(", "))
                };
                form::note(
                    ui,
                    &format!(
                        "{runs} A new major version reinstalls node_modules before the next start."
                    ),
                );
            },
        ) {
            undo = Some("node");
        }
        let ports_status =
            if is_changed(&current, "backend_port") || is_changed(&current, "fastcgi_port") {
                RowStatus::Changed("Undo")
            } else {
                RowStatus::None
            };
        if form::row(ui, RUNTIME_ROW, false, "Ports", ports_status, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let theme = crate::ui::theme::theme();
                pen::text(ui, "Backend", theme.body(12.0), theme.muted);
                let backend = fields
                    .entry("backend_port")
                    .or_insert_with(|| runtime.backend_port.to_string());
                let mut port = runtime.backend_port.0;
                number_field(ui, "Backend port", backend, &mut port);
                runtime.backend_port = Port(port);
                pen::text(ui, "php-cgi", theme.body(12.0), theme.muted);
                let fastcgi = fields
                    .entry("fastcgi_port")
                    .or_insert_with(|| runtime.fastcgi_port.to_string());
                let mut port = runtime.fastcgi_port.0;
                number_field(ui, "php-cgi port", fastcgi, &mut port);
                runtime.fastcgi_port = Port(port);
            });
            form::note(ui, "Reassign ports in the ··· menu picks free ones.");
        }) {
            undo = Some("ports");
        }
        if form::row(
            ui,
            RUNTIME_ROW,
            false,
            "PHP workers",
            status(&current, "workers"),
            |ui| {
                let workers = fields
                    .entry("workers")
                    .or_insert_with(|| runtime.workers.to_string());
                let mut count = runtime.workers;
                number_field(ui, "PHP workers", workers, &mut count);
                runtime.workers = count.max(1);
                form::note(ui, "php-cgi processes serving requests at the same time.");
            },
        ) {
            undo = Some("workers");
        }
        if start_with_row(
            ui,
            snapshot,
            &mut draft.start_with,
            &saved.start_with,
            start_with_open,
            &mut link,
        ) {
            undo = Some("start_with");
        }
    });
    connection_details(ui, snapshot, &draft.start_with, &mut link);
    match undo {
        Some("php") => runtime.php = old.php.clone(),
        Some("web_server") => runtime.web_server = old.web_server.clone(),
        Some("node") => runtime.node = old.node.clone(),
        Some("ports") => {
            runtime.backend_port = old.backend_port;
            runtime.fastcgi_port = old.fastcgi_port;
            fields.remove("backend_port");
            fields.remove("fastcgi_port");
        }
        Some("workers") => {
            runtime.workers = old.workers;
            fields.remove("workers");
        }
        Some("start_with") => draft.start_with = saved.start_with.clone(),
        _ => {}
    }
    let switching_to_nginx = runtime.web_server.kind == WebServerKind::Nginx
        && old.web_server.kind == WebServerKind::Apache;
    if switching_to_nginx && view.has_htaccess {
        let rules = format!(
            "PenDevo writes the standard {} rules for Nginx (",
            format::template_name(template)
        );
        let parts: Vec<(&str, bool)> = if matches!(
            template,
            Template::Joomla | Template::WordPress | Template::Laravel
        ) {
            vec![
                (rules.as_str(), false),
                ("try_files $uri $uri/ /index.php?$args", true),
                ("). This project's ", false),
                (".htaccess", true),
                (" rules will no longer apply; move them to ", false),
                ("nginx.override.conf", true),
                (" if you need them.", false),
            ]
        } else {
            vec![
                ("This project's ", false),
                (".htaccess", true),
                (" rules will no longer apply; move them to ", false),
                ("nginx.override.conf", true),
                (" if you need them.", false),
            ]
        };
        form::warning(ui, "Nginx does not read .htaccess.", &parts);
    }
    follow(state, link);
}

/// Returns the build a project gets when it switches to a web server: the default from
/// Settings when it is installed, else the newest one.
///
/// * `snapshot` - the settings and installed components.
/// * `kind` - the web server.
///
/// Returns the build's pin, or an empty text when none is installed.
fn default_server_version(snapshot: &Snapshot, kind: WebServerKind) -> String {
    let defaults = &snapshot.settings.defaults;
    let (setting, component) = match kind {
        WebServerKind::Apache => (&defaults.apache, ComponentKind::Apache),
        WebServerKind::Nginx => (&defaults.nginx, ComponentKind::Nginx),
    };
    default_pin(snapshot, component, setting)
}

/// Returns the component of a JavaScript engine.
///
/// * `engine` - Node.js or Bun.
///
/// Returns the component.
fn engine_component(engine: JsEngine) -> ComponentKind {
    match engine {
        JsEngine::Node => ComponentKind::Node,
        JsEngine::Bun => ComponentKind::Bun,
    }
}

/// Returns the pin of the build a project gets when it switches to a component: the one
/// Settings names when it is installed, else the newest one.
///
/// * `snapshot` - the installed components.
/// * `kind` - the component.
/// * `setting` - the default from Settings; `None` for Newest.
///
/// Returns the build's pin, or an empty text when none is installed.
fn default_pin(snapshot: &Snapshot, kind: ComponentKind, setting: &Option<String>) -> String {
    snapshot
        .components
        .default_build(kind, setting.as_deref())
        .map(format::build_pin)
        .unwrap_or_default()
}

/// The Runtime tab of a Node.js or Bun project (1.3c).
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `snapshot` - for the installed versions.
fn js_runtime(ui: &mut Ui, state: &mut UiState, view: &ProjectView, snapshot: &Snapshot) {
    form::title(
        ui,
        "Runtime",
        "Node.js or Bun version and how the dev server starts.",
    );
    let page = &mut state.project;
    let (Some(saved), Some(draft)) = (page.saved.clone(), page.draft.as_mut()) else {
        return;
    };
    let fields = &mut page.fields;
    let start_with_open = &mut page.start_with_open;
    let mut link: Option<DatabasesLink> = None;
    let Runtime::Js(old) = &saved.runtime else {
        return;
    };
    let mut undo: Option<&'static str> = None;
    let current = changes(&saved, draft);
    let folder = &view.folder_info;
    let domain = draft.domain.clone();
    let Project {
        runtime,
        commands,
        start_with,
        ..
    } = draft;
    let Runtime::Js(runtime) = runtime else {
        return;
    };
    form::card(ui, |ui| {
        if form::row(
            ui,
            RUNTIME_ROW,
            true,
            "Runtime",
            status(&current, "js"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mut index = match runtime.engine {
                        JsEngine::Node => 0,
                        JsEngine::Bun => 1,
                    };
                    let segments = [Segment::new("Node.js"), Segment::new("Bun")];
                    if pen::segmented(ui, &mut index, &segments, 30.0, 13.0) {
                        let engine = if index == 0 {
                            JsEngine::Node
                        } else {
                            JsEngine::Bun
                        };
                        runtime.engine = engine;
                        runtime.version = if engine == old.engine {
                            old.version.clone()
                        } else {
                            let (setting, component) = match engine {
                                JsEngine::Node => {
                                    (&snapshot.settings.defaults.node, ComponentKind::Node)
                                }
                                JsEngine::Bun => {
                                    (&snapshot.settings.defaults.bun, ComponentKind::Bun)
                                }
                            };
                            default_pin(snapshot, component, setting)
                        };
                    }
                    let component = match runtime.engine {
                        JsEngine::Node => ComponentKind::Node,
                        JsEngine::Bun => ComponentKind::Bun,
                    };
                    let engine_versions = versions(snapshot, component, &runtime.version);
                    version_select(
                        ui,
                        "Runtime version",
                        &engine_versions,
                        &mut runtime.version,
                        210.0,
                    );
                });
                missing_note(
                    ui,
                    snapshot,
                    engine_component(runtime.engine),
                    &runtime.version,
                );
                let mut parts: Vec<(String, bool)> = Vec::new();
                if runtime.engine != old.engine || runtime.version != old.version {
                    parts.push((
                        format!(
                            "Was {} {}. ",
                            format::engine_full_name(old.engine),
                            snapshot
                                .components
                                .version_of(engine_component(old.engine), &old.version)
                        ),
                        false,
                    ));
                }
                if let Some(engines) = &folder.engines_node
                    && runtime.engine == JsEngine::Node
                {
                    parts.push(("engines.node".to_owned(), true));
                    let verdict = match engines_minimum(engines) {
                        Some(minimum)
                            if major(
                                &snapshot
                                    .components
                                    .version_of(ComponentKind::Node, &runtime.version),
                            ) >= minimum =>
                        {
                            ": OK."
                        }
                        Some(_) => ": not met.",
                        None => ".",
                    };
                    parts.push((
                        format!(" in package.json asks for {engines}{verdict}"),
                        false,
                    ));
                }
                if !parts.is_empty() {
                    let borrowed: Vec<(&str, bool)> = parts
                        .iter()
                        .map(|(text, mono)| (text.as_str(), *mono))
                        .collect();
                    form::note_with_code(ui, &borrowed);
                }
            },
        ) {
            undo = Some("js");
        }
        form::row(
            ui,
            RUNTIME_ROW,
            false,
            "Package manager",
            RowStatus::None,
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let manager = folder.package_manager.unwrap_or(match runtime.engine {
                        JsEngine::Node => PackageManager::Npm,
                        JsEngine::Bun => PackageManager::Bun,
                    });
                    form::code_chip(ui, package_manager_name(manager));
                    if let Some(lockfile) = &folder.lockfile {
                        form::note_with_code(ui, &[("from ", false), (lockfile.as_str(), true)]);
                    }
                });
                // Corepack ships only with Node.js 14.19+ and 16.9+, and not from 25 on.
                let without_corepack = runtime.engine == JsEngine::Node
                    && snapshot
                        .components
                        .build(ComponentKind::Node, &runtime.version)
                        .is_some_and(|build| !build.corepack);
                let note = if without_corepack {
                    "Detected from the lockfile. This Node.js build has no corepack: install pnpm or yarn with npm install -g."
                } else {
                    "Detected from the lockfile; pnpm and yarn run through corepack."
                };
                form::note(ui, note);
            },
        );
        if let Some(process) = commands.processes.first_mut()
            && form::row(
                ui,
                RUNTIME_ROW,
                false,
                "Dev command",
                status(&current, "commands"),
                |ui| {
                    let text = fields
                        .entry("dev_command")
                        .or_insert_with(|| process.command.clone());
                    if form::text_field(ui, "Dev command", text, 348.0, true, false).changed() {
                        process.command = text.clone();
                    }
                    form::note_with_code(
                        ui,
                        &[
                            ("Edit all commands in On start commands. ", false),
                            ("{port}", true),
                            (" becomes the backend port.", false),
                        ],
                    );
                },
            )
        {
            undo = Some("commands");
        }
        if form::row(
            ui,
            RUNTIME_ROW,
            false,
            "Backend port",
            status(&current, "app_port"),
            |ui| {
                let text = fields
                    .entry("app_port")
                    .or_insert_with(|| runtime.app_port.to_string());
                let mut port = runtime.app_port.0;
                number_field(ui, "Backend port", text, &mut port);
                runtime.app_port = Port(port);
                form::note(ui, &format!("The proxy sends {domain} here."));
            },
        ) {
            undo = Some("app_port");
        }
        if start_with_row(
            ui,
            snapshot,
            start_with,
            &saved.start_with,
            start_with_open,
            &mut link,
        ) {
            undo = Some("start_with");
        }
    });
    connection_details(ui, snapshot, start_with, &mut link);
    match undo {
        Some("js") => {
            runtime.engine = old.engine;
            runtime.version = old.version.clone();
        }
        Some("commands") => {
            *commands = saved.commands.clone();
            fields.remove("dev_command");
        }
        Some("app_port") => {
            runtime.app_port = old.app_port;
            fields.remove("app_port");
        }
        Some("start_with") => *start_with = saved.start_with.clone(),
        _ => {}
    }
    let engine_changed = runtime.engine != old.engine;
    let components = &snapshot.components;
    let old_major = major(&components.version_of(engine_component(old.engine), &old.version));
    let new_major =
        major(&components.version_of(engine_component(runtime.engine), &runtime.version));
    if engine_changed || old_major != new_major {
        let title = if engine_changed {
            format!(
                "Runtime change ({} → {}).",
                format::engine_full_name(old.engine),
                format::engine_full_name(runtime.engine)
            )
        } else {
            format!("Major version change ({old_major} → {new_major}).")
        };
        let terminals = format!(
            " (usually 1–2 minutes). Terminals that are already open keep {} {old_major}; open a new one from the ··· menu.",
            format::engine_label(old.engine)
        );
        form::warning(
            ui,
            &title,
            &[
                (
                    "Native modules are built for one runtime version, so the next Start removes ",
                    false,
                ),
                ("node_modules", true),
                (" and runs ", false),
                ("npm ci", true),
                (" before the dev server", false),
                (terminals.as_str(), false),
            ],
        );
    }
    follow(state, link);
}

/// The layout of the Start with row: its label at the top, beside the first line of chips.
const START_WITH_ROW: form::RowLayout = form::RowLayout {
    label_on_top: true,
    ..RUNTIME_ROW
};

/// The width of the Start with field on the Runtime tab.
const START_WITH_WIDTH: f32 = 420.0;

/// What a password looks like until it is copied.
const MASK: &str = "••••••";

/// Where a link of the Runtime tab leads in Databases.
enum DatabasesLink {
    /// The Databases page as it was.
    Page,
    /// The Databases page with an instance picked.
    Instance(String),
}

/// Opens the Databases page a link of the tab asked for.
///
/// * `state` - the UI state.
/// * `link` - the link clicked, if any.
fn follow(state: &mut UiState, link: Option<DatabasesLink>) {
    match link {
        None => {}
        Some(DatabasesLink::Page) => state.navigate(Page::Databases),
        Some(DatabasesLink::Instance(name)) => {
            state.navigate(Page::Databases);
            state.databases.selected = Some(name);
        }
    }
}

/// Draws the Start with row, last in the Runtime card (1.3j). The pick is saved with the
/// page's Save.
///
/// * `ui` - the card.
/// * `snapshot` - the instances.
/// * `start_with` - the draft's instances, changed by the dropdown.
/// * `saved` - the saved instances, for the changed chip.
/// * `open` - whether the list is open.
/// * `link` - set when the Databases link is clicked.
///
/// Returns whether Undo was clicked.
fn start_with_row(
    ui: &mut Ui,
    snapshot: &Snapshot,
    start_with: &mut Vec<String>,
    saved: &[String],
    open: &mut bool,
    link: &mut Option<DatabasesLink>,
) -> bool {
    let choices = multi_select::Choice::all(snapshot);
    let status = if start_with.as_slice() == saved {
        RowStatus::None
    } else {
        RowStatus::Changed("Undo")
    };
    form::row(ui, START_WITH_ROW, false, "Start with", status, |ui| {
        let width = START_WITH_WIDTH.min(ui.available_width());
        let outcome = multi_select::show(ui, "Start with", &choices, start_with, open, width, 32.0);
        if outcome.open_databases {
            *link = Some(DatabasesLink::Page);
        }
        form::note(ui, "Started before the project; never stopped with it.");
    })
}

/// Draws a Connection details block under the Runtime card for each linked instance (1.3j):
/// host, port, user, password and databases to copy. Nothing is written into the project.
///
/// * `ui` - the tab.
/// * `snapshot` - the instances.
/// * `names` - the linked instances, in the project's order.
/// * `link` - set when a Databases link is clicked.
fn connection_details(
    ui: &mut Ui,
    snapshot: &Snapshot,
    names: &[String],
    link: &mut Option<DatabasesLink>,
) {
    for name in names {
        let Some(view) = snapshot
            .instances
            .iter()
            .find(|view| view.instance.name == *name)
        else {
            continue;
        };
        connection_block(ui, view, link);
    }
}

/// Draws the Connection details block of one instance.
///
/// * `ui` - the tab.
/// * `view` - the instance.
/// * `link` - set when a Databases link is clicked.
fn connection_block(ui: &mut Ui, view: &InstanceView, link: &mut Option<DatabasesLink>) {
    let theme = theme();
    let details = &view.connection;
    let name = view.instance.name.clone();
    form::card(ui, |ui| {
        egui::Frame::new()
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut copy_url = false;
                let mut copy_env = false;
                let mut open = false;
                let is_search = details.engine == Engine::Meilisearch;
                pen::text_and_buttons(
                    ui,
                    |ui| {
                        open = ui
                            .add(PenButton::new("Open in Databases").size(ButtonSize::RowSmall))
                            .clicked();
                        if is_search {
                            copy_env = ui
                                .add(PenButton::new("Copy .env").size(ButtonSize::RowSmall))
                                .on_hover_text("Copies the lines for Laravel Scout")
                                .clicked();
                        }
                        copy_url = ui
                            .add(PenButton::new("Copy URL").size(ButtonSize::RowSmall))
                            .clicked();
                    },
                    |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            pen::text(
                                ui,
                                format!("Connection details · {name}"),
                                theme.bold(13.0),
                                theme.ink,
                            );
                            pen::wrapped(
                                ui,
                                "For the project's own config. PenDevo does not write them into project files.",
                                theme.body(12.0),
                                theme.muted,
                            );
                        });
                    },
                );
                if copy_url {
                    ui.ctx().copy_text(connection_url(view));
                }
                if copy_env {
                    ui.ctx()
                        .copy_text(connection::meilisearch_env_lines(&view.instance, true));
                }
                if open {
                    *link = Some(DatabasesLink::Instance(name.clone()));
                }
            });
        if details.engine == Engine::Meilisearch {
            search_rows(ui, view);
            return;
        }
        let host = details.host.clone();
        detail_row(
            ui,
            "Host",
            |ui| value(ui, &host, true),
            Some(&|| host.clone()),
        );
        let port = details.port.to_string();
        detail_row(
            ui,
            "Port",
            |ui| value(ui, &port, true),
            Some(&|| port.clone()),
        );
        if let Some(user) = &details.user {
            detail_row(
                ui,
                "User",
                |ui| {
                    value(ui, user, true);
                    pen::text(
                        ui,
                        "or a user made in Databases",
                        theme.body(12.0),
                        theme.muted,
                    );
                },
                Some(&|| user.clone()),
            );
        }
        match &details.password {
            Some(secret) => {
                let hint = match details.engine {
                    Engine::Mongodb => "made by PenDevo",
                    engine if engine.is_sql() => "set in Databases",
                    _ => "set in the instance Config",
                };
                detail_row(
                    ui,
                    "Password",
                    |ui| {
                        value(ui, MASK, true);
                        pen::text(ui, hint, theme.body(12.0), theme.muted);
                    },
                    Some(&|| secret.reveal().unwrap_or_default()),
                );
            }
            // Redis without a password shows no Password line.
            None if details.user.is_some() => {
                let user = details.user.clone().unwrap_or_default();
                detail_row(
                    ui,
                    "Password",
                    |ui| {
                        value(ui, "none", false);
                        pen::text(
                            ui,
                            format!("{user} has no password"),
                            theme.body(12.0),
                            theme.muted,
                        );
                    },
                    None,
                );
            }
            None => {}
        }
        if details.engine.has_databases() {
            detail_row(
                ui,
                "Database",
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let small = theme.body(13.0);
                    if details.databases.is_empty() {
                        pen::text(ui, "Create one in ", small.clone(), theme.ink2);
                    } else {
                        pen::text(ui, "Use one of ", small.clone(), theme.ink2);
                        for (index, database) in details.databases.iter().enumerate() {
                            if index > 0 {
                                pen::text(ui, ", ", small.clone(), theme.ink2);
                            }
                            pen::text(ui, database, theme.mono(13.0), theme.ink2);
                        }
                        pen::text(ui, ", or create one in ", small.clone(), theme.ink2);
                    }
                    if pen::link(ui, "Databases", 13.0).clicked() {
                        *link = Some(DatabasesLink::Instance(name.clone()));
                    }
                    pen::text(ui, ".", small, theme.ink2);
                },
                None,
            );
        }
    });
}

/// Draws the lines of a Meilisearch instance (design updates AO.10): its URL, and the masked
/// master key while it is on.
///
/// * `ui` - the block.
/// * `view` - the Meilisearch instance.
fn search_rows(ui: &mut Ui, view: &InstanceView) {
    let theme = theme();
    let address = connection_url(view);
    detail_row(
        ui,
        "URL",
        |ui| value(ui, &address, true),
        Some(&|| address.clone()),
    );
    if let Some(secret) = &view.connection.password {
        detail_row(
            ui,
            "Master key",
            |ui| {
                value(ui, MASK, true);
                pen::text(ui, "made by PenDevo", theme.body(12.0), theme.muted);
            },
            Some(&|| secret.reveal().unwrap_or_default()),
        );
    }
}

/// Returns the URL Copy URL puts on the clipboard, with the password in clear.
///
/// * `view` - the instance.
fn connection_url(view: &InstanceView) -> String {
    let details = &view.connection;
    let login = connection::Login {
        user: details.user.clone().unwrap_or_default(),
        password: details
            .password
            .as_ref()
            .map(|secret| secret.reveal().unwrap_or_default())
            .unwrap_or_default(),
    };
    connection::url(&view.instance, &login, None)
}

/// Draws the value of a detail line.
///
/// * `ui` - the line.
/// * `text` - the value.
/// * `mono` - in the mono font.
fn value(ui: &mut Ui, text: &str, mono: bool) {
    let theme = theme();
    let font = if mono {
        theme.mono(13.0)
    } else {
        theme.body(13.0)
    };
    pen::text(ui, text, font, theme.ink);
}

/// Draws one line of a Connection details block: the label, the value and a Copy button.
///
/// * `ui` - the block.
/// * `label` - the label.
/// * `content` - draws the value, left to right.
/// * `copy` - returns the text Copy puts on the clipboard; `None` for no Copy button.
fn detail_row(
    ui: &mut Ui,
    label: &str,
    content: impl FnOnce(&mut Ui),
    copy: Option<&dyn Fn() -> String>,
) {
    let theme = theme();
    let full = ui.available_rect_before_wrap();
    let copy_width = 70.0;
    let content_rect = Rect::from_min_max(
        Pos2::new(full.left() + 14.0 + 90.0 + 10.0, full.top() + 7.0),
        Pos2::new(full.right() - 14.0 - copy_width - 10.0, full.top() + 27.0),
    );
    let mut middle = ui.new_child(
        UiBuilder::new()
            .max_rect(content_rect)
            .layout(Layout::left_to_right(Align::Center).with_main_wrap(true)),
    );
    middle.spacing_mut().item_spacing = Vec2::new(8.0, 2.0);
    content(&mut middle);
    let height = (middle.min_rect().height() + 14.0).max(34.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full.width(), height), Sense::hover());
    let painter = ui.painter();
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.top() + 0.5),
            Pos2::new(rect.right(), rect.top() + 0.5),
        ],
        theme.line_stroke_of(theme.divider),
    );
    painter.text(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme.body(12.0),
        theme.muted,
    );
    if let Some(copy) = copy {
        let button_rect = Rect::from_min_max(
            Pos2::new(rect.right() - 14.0 - copy_width, rect.center().y - 13.0),
            Pos2::new(rect.right() - 14.0, rect.center().y + 13.0),
        );
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(button_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        if right
            .add(PenButton::new("Copy").size(ButtonSize::Small))
            .accessible_name(format!("Copy {label}"))
            .clicked()
        {
            ui.ctx().copy_text(copy());
        }
    }
}

/// Returns the lowest major version an `engines.node` range such as ">=20" or "^20.9" asks
/// for, when it is that simple.
///
/// * `range` - the range from package.json.
fn engines_minimum(range: &str) -> Option<u64> {
    let range = range.trim();
    let rest = range
        .strip_prefix(">=")
        .or_else(|| range.strip_prefix('^'))
        .or_else(|| range.strip_prefix('~'))?;
    rest.trim()
        .split(|character: char| !character.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// Returns the command name of a package manager.
///
/// * `manager` - the package manager.
fn package_manager_name(manager: PackageManager) -> &'static str {
    match manager {
        PackageManager::Npm => "npm",
        PackageManager::Pnpm => "pnpm",
        PackageManager::Yarn => "yarn",
        PackageManager::Bun => "bun",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_engine_ranges_give_a_minimum() {
        assert_eq!(engines_minimum(">=20"), Some(20));
        assert_eq!(engines_minimum("^18.17.0"), Some(18));
        assert_eq!(engines_minimum("20.x || 22.x"), None);
    }
}
