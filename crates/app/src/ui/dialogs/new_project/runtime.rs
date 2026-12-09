// 1.4, 1.4b, 1.4f, 1.4g: the runtime rows of New project.

//! The runtime part of New project (spec: 1.4 and 1.4b, design updates AG): the runtime, the
//! PHP, Node.js or Bun build, the web server, Vite's framework, the port and the Node.js of a
//! PHP project, and the defaults the form starts with.

use eframe::egui::{Ui, Vec2};
use pendevo_core::api::Snapshot;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::ports::{Port, allocate};
use pendevo_core::project::Template;
use pendevo_core::settings::WebServerKind;
use pendevo_core::templates::{NodeMinimum, ViteFlavour, choices, needs_php, node_minimum};

use crate::ui::dialogs::{self, FIELD_HEIGHT, Part};
use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, Segment};
use crate::ui::theme::theme;

use super::fields::{COLUMN_GAP, LABEL_WIDTH, ROW_GAP, SELECT_WIDTH, field_row};
use super::form::{Form, RuntimeKind};

/// The width of the port field.
const PORT_WIDTH: f32 = 160.0;

/// Draws the runtime and web server rows, one field per row with its label on the left and
/// the picked build's version in grey beside it (as Settings, 4.1b), so build folder names
/// show in full: Runtime (unless the template needs PHP), the PHP, Node.js or Bun build, Web
/// server and its build for PHP, Framework for Vite, and the port.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - versions and ports.
pub(super) fn runtime_rows(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, ROW_GAP);
        runtime_choice_row(ui, form);
        match form.runtime {
            RuntimeKind::Php => php_rows(ui, form, snapshot),
            RuntimeKind::Node => {
                version_row(
                    ui,
                    "Node.js version",
                    snapshot,
                    ComponentKind::Node,
                    &mut form.node,
                    node_minimum(form.template),
                );
            }
            RuntimeKind::Bun => {
                version_row(
                    ui,
                    "Bun version",
                    snapshot,
                    ComponentKind::Bun,
                    &mut form.bun,
                    None,
                );
            }
        }
        if form.runtime != RuntimeKind::Php && form.template == Template::Vite {
            framework_row(ui, form);
        }
        port_row(ui, form, snapshot);
        if form.runtime == RuntimeKind::Php {
            php_node_row(ui, form, snapshot);
        }
    });
}

/// Draws the Runtime row (PHP, Node.js or Bun), unless the template needs PHP. A template that
/// needs Node.js or Bun offers only those two.
///
/// * `ui` - the runtime rows.
/// * `form` - the form; a pick changes the runtime and drops edited commands.
fn runtime_choice_row(ui: &mut Ui, form: &mut Form) {
    let needs = needs_php(form.template);
    if needs != Some(true) {
        let mut kinds = Vec::new();
        if needs.is_none() {
            kinds.push(RuntimeKind::Php);
        }
        kinds.push(RuntimeKind::Node);
        kinds.push(RuntimeKind::Bun);
        field_row(ui, "Runtime", "", |ui| {
            let labels: Vec<Segment<'_>> = kinds
                .iter()
                .map(|kind| {
                    Segment::new(match kind {
                        RuntimeKind::Php => "PHP",
                        RuntimeKind::Node => "Node.js",
                        RuntimeKind::Bun => "Bun",
                    })
                })
                .collect();
            let mut selected = kinds
                .iter()
                .position(|kind| *kind == form.runtime)
                .unwrap_or(0);
            if pen::segmented(ui, &mut selected, &labels, FIELD_HEIGHT, 13.0) {
                form.runtime = kinds[selected];
                form.runtime_edited = true;
                form.commands = None;
            }
        });
    }
}

/// Draws the PHP version, Web server and web server version rows of a PHP project.
///
/// * `ui` - the runtime rows.
/// * `form` - the form.
/// * `snapshot` - the components and the default web server builds.
fn php_rows(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    version_row(
        ui,
        "PHP version",
        snapshot,
        ComponentKind::Php,
        &mut form.php,
        None,
    );
    field_row(ui, "Web server", "", |ui| {
        let mut selected = match form.web_server {
            WebServerKind::Apache => 0,
            WebServerKind::Nginx => 1,
        };
        let segments = [Segment::new("Apache"), Segment::new("Nginx")];
        if pen::segmented(ui, &mut selected, &segments, FIELD_HEIGHT, 13.0) {
            form.web_server = if selected == 0 {
                WebServerKind::Apache
            } else {
                WebServerKind::Nginx
            };
            form.server_version = default_server(snapshot, form.web_server);
        }
    });
    let (label, kind) = match form.web_server {
        WebServerKind::Apache => ("Apache version", ComponentKind::Apache),
        WebServerKind::Nginx => ("Nginx version", ComponentKind::Nginx),
    };
    version_row(ui, label, snapshot, kind, &mut form.server_version, None);
}

/// Draws the Framework row of Vite (React or Vue).
///
/// * `ui` - the runtime rows.
/// * `form` - the form.
fn framework_row(ui: &mut Ui, form: &mut Form) {
    field_row(ui, "Framework", "", |ui| {
        let mut selected = match form.vite {
            ViteFlavour::React => 0,
            ViteFlavour::Vue => 1,
        };
        let segments = [Segment::new("React"), Segment::new("Vue")];
        if pen::segmented(ui, &mut selected, &segments, FIELD_HEIGHT, 13.0) {
            form.vite = if selected == 0 {
                ViteFlavour::React
            } else {
                ViteFlavour::Vue
            };
        }
    });
}

/// Draws the port row: Backend port for PHP, App port for Node.js and Bun, with the port Auto
/// picks as its placeholder.
///
/// * `ui` - the runtime rows.
/// * `form` - the form.
/// * `snapshot` - the port ranges and the ports in use.
fn port_row(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let (label, port) = if form.runtime == RuntimeKind::Php {
        (
            "Backend port",
            next_port(snapshot, snapshot.settings.ports.web),
        )
    } else {
        (
            "App port",
            next_port(snapshot, snapshot.settings.ports.node),
        )
    };
    let hint = match port {
        Some(port) => format!("Auto ({port})"),
        None => "Auto".to_owned(),
    };
    field_row(ui, label, "", |ui| {
        dialogs::input(ui, label, &mut form.port, PORT_WIDTH, false, &hint);
    });
}

/// Draws the Node.js version row of a PHP project (1.4, 1.4f, 1.4g): the dropdown with the
/// picked build's version beside it and a grey line under it. Laravel needs a Node.js and
/// offers only the builds Vite runs on; the other templates offer None first.
///
/// * `ui` - the runtime rows.
/// * `form` - the form.
/// * `snapshot` - the components.
fn php_node_row(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let theme = theme();
    let label = "Node.js version";
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        if form.template == Template::Laravel {
            version_row(
                ui,
                label,
                snapshot,
                ComponentKind::Node,
                &mut form.node,
                node_minimum(form.template),
            );
        } else {
            let (mut values, builds) = version_choices(snapshot, ComponentKind::Node, None);
            let mut choices = vec![form::BuildChoice::plain("None")];
            choices.extend(builds);
            values.insert(0, String::new());
            let mut selected = if form.php_node.is_empty() {
                0
            } else {
                picked_index(snapshot, ComponentKind::Node, &form.php_node, &values[1..]) + 1
            };
            let hint = choices
                .get(selected)
                .map(|choice| choice.detail.clone())
                .unwrap_or_default();
            field_row(ui, label, &hint, |ui| {
                if form::build_select(
                    ui,
                    label,
                    &mut selected,
                    &choices,
                    SELECT_WIDTH,
                    FIELD_HEIGHT,
                ) && let Some(value) = values.get(selected)
                {
                    form.php_node = value.clone();
                    form.php_node_edited = true;
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(LABEL_WIDTH + COLUMN_GAP);
            if form.template == Template::Laravel {
                pen::wrapped(
                    ui,
                    "Required: Laravel builds its CSS and JS with Vite.",
                    theme.body(12.0),
                    theme.muted,
                );
            } else {
                dialogs::paragraph(
                    ui,
                    &[
                        ("For npm commands such as ", Part::Plain),
                        ("npm run build", Part::Code),
                        (". PenDevo runs ", Part::Plain),
                        ("npm install", Part::Code),
                        (" on start when package.json exists.", Part::Plain),
                    ],
                    12.0,
                    theme.muted,
                    theme.muted,
                );
            }
        });
    });
}

/// Draws a runtime row with a build dropdown and the picked build's version beside it.
///
/// * `ui` - the body.
/// * `label` - the row's label, also the dropdown's name for screen readers.
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `current` - the picked version, changed on a pick.
/// * `minimum` - the oldest Node.js the template runs on; older builds are left out.
fn version_row(
    ui: &mut Ui,
    label: &str,
    snapshot: &Snapshot,
    kind: ComponentKind,
    current: &mut String,
    minimum: Option<NodeMinimum>,
) {
    let (values, choices) = version_choices(snapshot, kind, minimum);
    let hint = choices
        .get(picked_index(snapshot, kind, current, &values))
        .map(|choice| choice.detail.clone())
        .unwrap_or_default();
    field_row(ui, label, &hint, |ui| {
        version_select(ui, label, snapshot, kind, current, SELECT_WIDTH, minimum);
    });
}

/// Returns the position of the picked version among a dropdown's values; 0 when it is not
/// there. A version (from Settings → Defaults) finds the build it resolves to.
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `current` - the picked version.
/// * `values` - the dropdown's values.
fn picked_index(
    snapshot: &Snapshot,
    kind: ComponentKind,
    current: &str,
    values: &[String],
) -> usize {
    let pin = snapshot
        .components
        .build(kind, current)
        .map(format::build_pin)
        .unwrap_or_else(|| current.to_owned());
    values
        .iter()
        .position(|value| value == current || *value == pin)
        .unwrap_or(0)
}

/// Draws a version dropdown: installed versions first, then downloadable ones.
///
/// * `ui` - where to draw.
/// * `name` - what it picks, unique in the dialog.
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `current` - the picked version, changed on a pick.
/// * `width` - the dropdown's width.
/// * `minimum` - the oldest Node.js the template runs on; older builds are left out.
fn version_select(
    ui: &mut Ui,
    name: &str,
    snapshot: &Snapshot,
    kind: ComponentKind,
    current: &mut String,
    width: f32,
    minimum: Option<NodeMinimum>,
) {
    let (values, labels) = version_choices(snapshot, kind, minimum);
    if values.is_empty() {
        let mut nothing = 0;
        form::build_select(
            ui,
            name,
            &mut nothing,
            &[form::BuildChoice::nothing("Nothing to install")],
            width,
            FIELD_HEIGHT,
        );
        return;
    }
    let mut selected = picked_index(snapshot, kind, current, &values);
    if form::build_select(ui, name, &mut selected, &labels, width, FIELD_HEIGHT)
        && let Some(value) = values.get(selected)
    {
        *current = value.clone();
    }
}

/// Returns what a build dropdown offers: the installed builds newest first, each shown by its
/// folder name with "8.4.16 · NTS x64" (design updates T) and saved as its id, then the
/// catalog's other releases as "8.2.29 (download)", saved as the version. Archived releases
/// (older builds and older Node.js majors) are not offered unless they are installed.
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `minimum` - the oldest Node.js the template runs on; older builds and releases are left
///   out.
///
/// Returns the values and the choices, in the same order.
fn version_choices(
    snapshot: &Snapshot,
    kind: ComponentKind,
    minimum: Option<NodeMinimum>,
) -> (Vec<String>, Vec<form::BuildChoice>) {
    let components = &snapshot.components;
    let new_enough = |version: &str| minimum.is_none_or(|minimum| minimum.allows(version));
    let builds = components.usable_builds(kind);
    let mut values = Vec::new();
    let mut labels = Vec::new();
    for build in &builds {
        if !new_enough(&build.version) {
            continue;
        }
        labels.push(form::BuildChoice::of_build(build));
        values.push(format::build_pin(build));
    }
    let today = format::today();
    for release in components.releases(kind) {
        if release.is_archived(&today)
            || builds.iter().any(|build| build.version == release.version)
            || !new_enough(&release.version)
        {
            continue;
        }
        labels.push(form::BuildChoice::plain(&format!(
            "{} (download)",
            release.version
        )));
        values.push(release.version.clone());
    }
    (values, labels)
}

/// Returns what a new project starts with: the build Settings names when it is installed,
/// else the newest installed build, else the newest release in the catalog. A version saved
/// by an older PenDevo that is no longer installed is kept when it can be downloaded.
///
/// * `snapshot` - settings and components.
/// * `kind` - the component.
/// * `setting` - the default from Settings: a build id, an old version, or `None` for
///   Newest.
/// * `minimum` - the oldest Node.js the template runs on; an older default is passed over.
///
/// Returns the pin: a build id, or a version to download.
pub(super) fn default_version(
    snapshot: &Snapshot,
    kind: ComponentKind,
    setting: &Option<String>,
    minimum: Option<NodeMinimum>,
) -> String {
    choices::default_pin(&snapshot.components, kind, setting.as_deref(), minimum)
        .unwrap_or_default()
}

/// Returns whether a picked Node.js build or version is new enough for the template.
///
/// * `snapshot` - the components.
/// * `pin` - a build id, or a version to download.
/// * `minimum` - the oldest Node.js the template runs on; `None` lets every version through.
pub(super) fn node_allowed(snapshot: &Snapshot, pin: &str, minimum: Option<NodeMinimum>) -> bool {
    let Some(minimum) = minimum else {
        return true;
    };
    minimum.allows(&snapshot.components.version_of(ComponentKind::Node, pin))
}

/// Returns whether the template leaves out Node.js builds or releases that are too old.
///
/// * `snapshot` - the components.
/// * `minimum` - the oldest Node.js the template runs on.
pub(super) fn leaves_out_old_node(snapshot: &Snapshot, minimum: NodeMinimum) -> bool {
    let components = &snapshot.components;
    let old_build = components
        .usable_builds(ComponentKind::Node)
        .iter()
        .any(|build| !minimum.allows(&build.version));
    let today = format::today();
    let old_release = components
        .releases(ComponentKind::Node)
        .iter()
        .any(|release| !release.is_archived(&today) && !minimum.allows(&release.version));
    old_build || old_release
}

/// Returns the default version of a web server.
///
/// * `snapshot` - settings and components.
/// * `kind` - Apache or Nginx.
pub(super) fn default_server(snapshot: &Snapshot, kind: WebServerKind) -> String {
    let defaults = &snapshot.settings.defaults;
    match kind {
        WebServerKind::Apache => {
            default_version(snapshot, ComponentKind::Apache, &defaults.apache, None)
        }
        WebServerKind::Nginx => {
            default_version(snapshot, ComponentKind::Nginx, &defaults.nginx, None)
        }
    }
}

/// Returns the port Auto will pick: the first one from the range start that nothing saved
/// uses. The core checks it again by binding when the project is created.
///
/// * `snapshot` - projects, instances and shared services.
/// * `start` - the first port of the range.
fn next_port(snapshot: &Snapshot, start: Port) -> Option<Port> {
    let mut reserved = Vec::new();
    for view in &snapshot.projects {
        reserved.extend(view.project.ports());
    }
    for view in &snapshot.instances {
        reserved.push(view.instance.port);
    }
    for service in [&snapshot.proxy, &snapshot.mailpit] {
        reserved.extend(service.port);
        reserved.extend(service.ui_port);
    }
    allocate(start, 1, &reserved, &|_| true).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Next.js needs Node.js 20.9: an older build is left out of the list and the picked
    /// default moves to a build it allows, and the note says why.
    #[test]
    fn templates_leave_out_node_builds_older_than_they_need() {
        use crate::dev::fixtures::installed_build;
        let mut snapshot = Snapshot::default();
        let old = installed_build(ComponentKind::Node, "18.20.8", "node-v18.20.8-win-x64", 30);
        let new = installed_build(ComponentKind::Node, "24.11.0", "node-v24.11.0-win-x64", 30);
        snapshot.components.installed = vec![old.clone(), new.clone()];
        snapshot.settings.defaults.node = old.id.clone();

        let (all, _) = version_choices(&snapshot, ComponentKind::Node, None);
        assert_eq!(all.len(), 2);
        let minimum = node_minimum(Template::NextJs);
        let (allowed, _) = version_choices(&snapshot, ComponentKind::Node, minimum);
        assert_eq!(allowed, [format::build_pin(&new)]);
        assert!(leaves_out_old_node(&snapshot, minimum.unwrap()));

        let mut blank = Form::new(Template::Blank);
        blank.runtime = RuntimeKind::Node;
        blank.fill(&snapshot);
        assert_eq!(blank.node, format::build_pin(&old));
        let mut next = Form::new(Template::NextJs);
        next.fill(&snapshot);
        assert_eq!(next.node, format::build_pin(&new));
        // Switching to Next.js after picking the old build moves to the new one.
        blank.set_template(Template::NextJs);
        blank.fill(&snapshot);
        assert_eq!(blank.node, format::build_pin(&new));
    }

    /// Archived releases (older Node.js majors) are not offered for download; an installed
    /// build of an archived major stays.
    #[test]
    fn archived_releases_are_offered_only_when_installed() {
        use crate::dev::fixtures::installed_build;
        let catalog = pendevo_core::catalog::Catalog::built_in().unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = catalog
            .releases(ComponentKind::Node)
            .into_iter()
            .cloned()
            .collect();
        let old = installed_build(ComponentKind::Node, "16.20.2", "node-v16.20.2-win-x64", 30);
        snapshot.components.installed = vec![old.clone()];

        let (values, _) = version_choices(&snapshot, ComponentKind::Node, None);
        assert_eq!(values[0], format::build_pin(&old));
        for release in &snapshot.components.catalog {
            assert_eq!(
                values.contains(&release.version),
                !release.archived && release.version != old.version,
                "Node.js {}",
                release.version
            );
        }
        // Only archived majors are older than Next.js needs: nothing offered is left out.
        let minimum = node_minimum(Template::NextJs).unwrap();
        snapshot.components.installed.clear();
        assert!(!leaves_out_old_node(&snapshot, minimum));
    }
}
