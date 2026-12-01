// 1.7: Duplicate with another version.

//! Duplicate with another version (design updates A): a copy of a project on the same code
//! folder that runs on another PHP, Node.js or Bun build, to compare versions side by side.
//! The copy gets its own name, domain and ports; its On start commands start unticked
//! because both projects would run them on the same folder.

use eframe::egui::{
    self, Align2, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use pendevo_core::api::{Command, CoreHandle, ProjectView, Snapshot};
use pendevo_core::builds::series;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::ports::{Port, allocate};
use pendevo_core::project::{
    DuplicateChanges, InstallStep, JsEngine, ProjectId, Runtime, WebServer,
};
use pendevo_core::settings::WebServerKind;

use crate::app::UiState;
use crate::ui::dialogs::{self, FIELD_HEIGHT, new_project};
use crate::ui::pages::project::form;
use crate::ui::pages::projects::row;
use crate::ui::pen;
use crate::ui::pen::PenButton;
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 640.0;

/// Space between the two columns of fields.
const COLUMN_GAP: f32 = 14.0;

/// One choice of a dropdown: the value saved and the label shown.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice<T> {
    value: T,
    label: String,
}

/// One On start command of the source, with whether the copy keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    /// A dependency install, or `None` for a process.
    install: Option<InstallStep>,
    /// The process name, for a process.
    process: String,
    /// The command as shown.
    command: String,
    /// Why it is off for the copy.
    reason: String,
    /// The user ticked it: the copy runs it too.
    keep: bool,
}

/// The form.
#[derive(Debug, Clone)]
pub struct Form {
    pub name: String,
    /// The user typed a name; it no longer follows the version.
    pub name_edited: bool,
    /// The domain without its suffix.
    pub domain: String,
    /// The user typed a domain; it no longer follows the name.
    pub domain_edited: bool,
    /// The picked build id (PHP) or version (Node.js, Bun).
    pub version: String,
    /// The picked web server of a PHP project.
    pub web_server: Option<WebServer>,
    pub commands: Vec<CommandLine>,
}

impl Form {
    /// Creates the form for a project: the first other build of its series, a name and
    /// domain made from it, and every On start command off.
    ///
    /// * `view` - the source project.
    /// * `snapshot` - the installed builds.
    pub fn new(view: &ProjectView, snapshot: &Snapshot) -> Form {
        let choices = version_choices(view, snapshot);
        let current = current_build(view, snapshot);
        let version = choices
            .iter()
            .find(|choice| Some(&choice.value) != current.as_ref())
            .or_else(|| choices.first())
            .map(|choice| choice.value.clone())
            .unwrap_or_default();
        let web_server = match &view.project.runtime {
            Runtime::Php(php) => Some(php.web_server.clone()),
            Runtime::Js(_) => None,
        };
        let mut form = Form {
            name: String::new(),
            name_edited: false,
            domain: String::new(),
            domain_edited: false,
            version,
            web_server,
            commands: command_lines(view),
        };
        form.follow_version(view, snapshot);
        form
    }

    /// Makes the name and domain follow the picked version, unless the user typed them:
    /// "shop-api-8416" for PHP 8.4.16.
    ///
    /// * `view` - the source project.
    /// * `snapshot` - to find the version of a build id.
    fn follow_version(&mut self, view: &ProjectView, snapshot: &Snapshot) {
        if !self.name_edited {
            let version = snapshot
                .components
                .version_of(runtime_kind(view), &self.version);
            let digits: String = version.chars().filter(|c| c.is_ascii_digit()).collect();
            self.name = format!("{}-{digits}", view.name());
        }
        if !self.domain_edited {
            self.domain = self.name.clone();
        }
    }
}

/// Returns the component a project's version dropdown picks from.
///
/// * `view` - the project.
fn runtime_kind(view: &ProjectView) -> ComponentKind {
    match &view.project.runtime {
        Runtime::Php(_) => ComponentKind::Php,
        Runtime::Js(js) => match js.engine {
            JsEngine::Node => ComponentKind::Node,
            JsEngine::Bun => ComponentKind::Bun,
        },
    }
}

/// Returns the pin of the project's runtime: a build id, or a version.
///
/// * `view` - the project.
fn runtime_pin(view: &ProjectView) -> &str {
    match &view.project.runtime {
        Runtime::Php(php) => &php.php,
        Runtime::Js(js) => &js.version,
    }
}

/// Returns the value the version dropdown uses for the project's own build.
///
/// * `view` - the project.
/// * `snapshot` - the installed builds.
fn current_build(view: &ProjectView, snapshot: &Snapshot) -> Option<String> {
    let build = snapshot
        .components
        .build(runtime_kind(view), runtime_pin(view))?;
    Some(build.id.clone().unwrap_or_else(|| build.version.clone()))
}

/// Returns the installed builds the copy can run on: the source's series first, newest
/// first. Two builds of one version also show their folder name.
///
/// * `view` - the source project.
/// * `snapshot` - the installed builds.
fn version_choices(view: &ProjectView, snapshot: &Snapshot) -> Vec<Choice<String>> {
    let kind = runtime_kind(view);
    let builds = snapshot.components.usable_builds(kind);
    let current = current_build(view, snapshot);
    let current_series = series(&snapshot.components.version_of(kind, runtime_pin(view)));
    let mut same_series = Vec::new();
    let mut others = Vec::new();
    for build in &builds {
        let value = build.id.clone().unwrap_or_else(|| build.version.clone());
        let twins = builds
            .iter()
            .filter(|other| other.version == build.version)
            .count();
        let mut label = if twins > 1 {
            format!("{} · {}", build.version, build.folder_name)
        } else {
            build.version.clone()
        };
        if Some(&value) == current.as_ref() {
            label.push_str(&format!(" (installed, same as {})", view.name()));
        } else {
            label.push_str(" (installed)");
        }
        let choice = Choice { value, label };
        if series(&build.version) == current_series {
            same_series.push(choice);
        } else {
            others.push(choice);
        }
    }
    same_series.extend(others);
    same_series
}

/// Returns the web servers a PHP copy can use: the source's first, then the other
/// installed Nginx and Apache builds.
///
/// * `view` - the source project.
/// * `snapshot` - the installed builds.
fn server_choices(view: &ProjectView, snapshot: &Snapshot) -> Vec<Choice<WebServer>> {
    let Runtime::Php(php) = &view.project.runtime else {
        return Vec::new();
    };
    let components = &snapshot.components;
    let own_kind = server_component(php.web_server.kind);
    let own_build = components
        .build(own_kind, &php.web_server.version)
        .and_then(|build| build.id.clone());
    let mut choices = vec![Choice {
        value: php.web_server.clone(),
        label: format!(
            "{} {} (same as {})",
            own_kind.display_name(),
            components.version_of(own_kind, &php.web_server.version),
            view.name()
        ),
    }];
    for kind in [WebServerKind::Nginx, WebServerKind::Apache] {
        let component = server_component(kind);
        for build in components.usable_builds(component) {
            let Some(id) = &build.id else {
                continue;
            };
            if Some(id) == own_build.as_ref() {
                continue;
            }
            choices.push(Choice {
                value: WebServer {
                    kind,
                    version: id.clone(),
                },
                label: format!("{} {}", component.display_name(), build.version),
            });
        }
    }
    choices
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

/// Returns the On start commands of the source, all off, each with why running it twice on
/// one folder is a problem.
///
/// * `view` - the source project.
fn command_lines(view: &ProjectView) -> Vec<CommandLine> {
    let source = view.name();
    let mut lines = Vec::new();
    for step in &view.project.commands.install {
        let (command, folder) = match step {
            InstallStep::Composer => ("composer install", "vendor"),
            InstallStep::Node => ("npm install", "node_modules"),
            InstallStep::Bun => ("bun install", "node_modules"),
        };
        lines.push(CommandLine {
            install: Some(*step),
            process: String::new(),
            command: command.to_owned(),
            reason: format!("would rewrite the shared {folder}"),
            keep: false,
        });
    }
    for process in &view.project.commands.processes {
        lines.push(CommandLine {
            install: None,
            process: process.name.clone(),
            command: process.command.clone(),
            reason: process_reason(&process.command, source),
            keep: false,
        });
    }
    lines
}

/// Returns why a process should not run twice on one folder.
///
/// * `command` - the command.
/// * `source` - the source project's name.
fn process_reason(command: &str, source: &str) -> String {
    let command = command.to_lowercase();
    if command.contains("queue:") || command.contains("horizon") {
        "both would take jobs from the same queue".to_owned()
    } else if command.contains("schedule:") {
        "scheduled tasks would run twice".to_owned()
    } else if command.contains("reverb:") || command.contains("websockets") {
        format!("port is taken by {source}")
    } else if command.contains("dev")
        || command.contains("watch")
        || command.contains("vite")
        || command.contains("build")
    {
        "both would rebuild the same assets".to_owned()
    } else {
        format!("runs in the same folder as {source}")
    }
}

/// Returns the ports Auto gives the copy: the backend port and the first php-cgi port, or
/// the app port and `None`. The core checks them again when it creates the copy.
///
/// * `view` - the source project.
/// * `snapshot` - every saved port.
fn new_ports(view: &ProjectView, snapshot: &Snapshot) -> (Option<Port>, Option<Port>) {
    let mut reserved = Vec::new();
    for other in &snapshot.projects {
        reserved.extend(other.project.ports());
    }
    for instance in &snapshot.instances {
        reserved.push(instance.instance.port);
    }
    for service in [&snapshot.proxy, &snapshot.mailpit] {
        reserved.extend(service.port);
        reserved.extend(service.ui_port);
    }
    let ranges = &snapshot.settings.ports;
    match &view.project.runtime {
        Runtime::Php(php) => {
            let backend = allocate(ranges.web, 1, &reserved, &|_| true).ok();
            reserved.extend(backend);
            let fastcgi = allocate(ranges.fastcgi, php.workers.max(1), &reserved, &|_| true).ok();
            (backend, fastcgi)
        }
        Runtime::Js(_) => (allocate(ranges.node, 1, &reserved, &|_| true).ok(), None),
    }
}

/// Draws Duplicate with another version.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - projects, builds and ports.
/// * `core` - for sending the command.
/// * `id` - the source project.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    id: &ProjectId,
) {
    let Some(view) = snapshot
        .projects
        .iter()
        .find(|view| &view.project.name == id)
    else {
        dialogs::close(state);
        return;
    };
    let mut form = state
        .dialogs
        .duplicate_project
        .take()
        .unwrap_or_else(|| Form::new(view, snapshot));
    let versions = version_choices(view, snapshot);
    let servers = server_choices(view, snapshot);
    let ready = !form.name.trim().is_empty()
        && !form.domain.trim().is_empty()
        && !form.version.is_empty()
        && form.name.trim() != view.name();
    let mut create = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "duplicate-project",
        "Duplicate with another version",
        WIDTH,
        &mut form,
        |ui, form| body(ui, view, snapshot, form, &versions, &servers),
        |ui, _| {
            if ui
                .add(PenButton::primary("Create duplicate").enabled(ready))
                .clicked()
            {
                create = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if create {
        let suffix = &snapshot.settings.proxy.domain_suffix;
        let mut keep_install = Vec::new();
        let mut keep_processes = Vec::new();
        for line in &form.commands {
            if !line.keep {
                continue;
            }
            match line.install {
                Some(step) => keep_install.push(step),
                None => keep_processes.push(line.process.clone()),
            }
        }
        core.send(Command::DuplicateProject {
            source: id.clone(),
            changes: DuplicateChanges {
                name: form.name.trim().to_owned(),
                domain: format!("{}.{suffix}", form.domain.trim()),
                version: form.version.clone(),
                web_server: form.web_server.clone(),
                keep_install,
                keep_processes,
            },
        });
    }
    if create || cancel || closed {
        dialogs::close(state);
        return;
    }
    state.dialogs.duplicate_project = Some(form);
}

/// Draws the source, the fields, the On start commands and the note about ports.
///
/// * `ui` - the dialog body.
/// * `view` - the source project.
/// * `snapshot` - builds, ports and the domain suffix.
/// * `form` - the form.
/// * `versions` - the version choices.
/// * `servers` - the web server choices (PHP only).
fn body(
    ui: &mut Ui,
    view: &ProjectView,
    snapshot: &Snapshot,
    form: &mut Form,
    versions: &[Choice<String>],
    servers: &[Choice<WebServer>],
) {
    let theme = theme();
    ui.spacing_mut().item_spacing.y = 0.0;
    source_box(ui, view, snapshot);
    ui.add_space(12.0);
    let width = ui.available_width();
    let column = ((width - COLUMN_GAP) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = COLUMN_GAP;
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Name");
            if dialogs::input(ui, "Name", &mut form.name, column, false, "").changed() {
                form.name_edited = true;
                form.name = form.name.to_lowercase();
                if !form.domain_edited {
                    form.domain = form.name.clone();
                }
            }
        });
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Domain");
            let suffix = &snapshot.settings.proxy.domain_suffix;
            if new_project::domain_field(ui, &mut form.domain, suffix, column).changed() {
                form.domain_edited = true;
            }
        });
    });
    ui.add_space(12.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = COLUMN_GAP;
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(
                ui,
                &format!("{} version", runtime_kind(view).display_name()),
            );
            let labels: Vec<String> = versions.iter().map(|choice| choice.label.clone()).collect();
            let mut selected = versions
                .iter()
                .position(|choice| choice.value == form.version)
                .unwrap_or(0);
            if form::select_sized(
                ui,
                "Version of the duplicate",
                &mut selected,
                &labels,
                column,
                FIELD_HEIGHT,
            ) && let Some(choice) = versions.get(selected)
            {
                form.version = choice.value.clone();
                form.follow_version(view, snapshot);
            }
        });
        if !servers.is_empty() {
            ui.vertical(|ui| {
                ui.set_width(column);
                dialogs::label(ui, "Web server");
                let labels: Vec<String> =
                    servers.iter().map(|choice| choice.label.clone()).collect();
                let mut selected = servers
                    .iter()
                    .position(|choice| Some(&choice.value) == form.web_server.as_ref())
                    .unwrap_or(0);
                if form::select_sized(
                    ui,
                    "Web server of the duplicate",
                    &mut selected,
                    &labels,
                    column,
                    FIELD_HEIGHT,
                ) && let Some(choice) = servers.get(selected)
                {
                    form.web_server = Some(choice.value.clone());
                }
            });
        }
    });
    ui.add_space(12.0);
    dialogs::label(ui, "Folder");
    folder_line(ui, view, width);
    if !form.commands.is_empty() {
        ui.add_space(12.0);
        commands_box(ui, view, form, width);
    }
    ui.add_space(12.0);
    let note = ports_note(view, snapshot);
    pen::wrapped(ui, note, theme.body(12.0), theme.muted);
}

/// Draws the grey box naming the source: status dot, name, versions and folder.
///
/// * `ui` - the dialog body.
/// * `view` - the source project.
/// * `snapshot` - for the versions of the pins.
fn source_box(ui: &mut Ui, view: &ProjectView, snapshot: &Snapshot) {
    let theme = theme();
    let components = &snapshot.components;
    let versions = match &view.project.runtime {
        Runtime::Php(php) => {
            let server = server_component(php.web_server.kind);
            format!(
                "PHP {} · {} {}",
                components.version_of(ComponentKind::Php, &php.php),
                server.display_name(),
                components.version_of(server, &php.web_server.version)
            )
        }
        Runtime::Js(js) => {
            let kind = runtime_kind(view);
            format!(
                "{} {}",
                kind.display_name(),
                components.version_of(kind, &js.version)
            )
        }
    };
    let folder = view.project.folder.display().to_string();
    pen::subtle_box(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (color, style) = row::status_dot(view.status);
            pen::status_dot(ui, 8.0, color, style);
            pen::text(ui, view.name(), theme.bold(12.0), theme.ink);
            pen::spans(
                ui,
                &[
                    (&format!("{versions} · "), theme.body(12.0), theme.muted),
                    (&folder, theme.mono(12.0), theme.muted),
                ],
            );
        });
    });
}

/// Draws the read-only folder and the "same folder" chip.
///
/// * `ui` - the dialog body.
/// * `view` - the source project.
/// * `width` - the body's width.
fn folder_line(ui: &mut Ui, view: &ProjectView, width: f32) {
    let theme = theme();
    let chip = "same folder";
    let chip_width = ui
        .painter()
        .layout_no_wrap(chip.to_owned(), theme.body(12.0), theme.ink2)
        .size()
        .x
        + 16.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(width - chip_width - 8.0, FIELD_HEIGHT),
            Sense::hover(),
        );
        ui.painter().rect(
            rect,
            CornerRadius::same(6),
            theme.paper,
            Stroke::new(theme.stroke_line, theme.control),
            StrokeKind::Inside,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            view.project.folder.display().to_string(),
            theme.mono(12.0),
            theme.muted,
        );
        pen::chip(ui, chip);
    });
}

/// Draws the On start commands of the source, each with a tick box and the reason it is
/// off for the copy.
///
/// * `ui` - the dialog body.
/// * `view` - the source project.
/// * `form` - the form with the commands.
/// * `width` - the body's width.
fn commands_box(ui: &mut Ui, view: &ProjectView, form: &mut Form, width: f32) {
    let theme = theme();
    egui::Frame::new()
        .stroke(theme.line_stroke())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(width - 2.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let (head, _) = ui.allocate_exact_size(Vec2::new(width - 2.0, 28.0), Sense::hover());
            ui.painter().rect_filled(
                head,
                CornerRadius {
                    nw: 7,
                    ne: 7,
                    sw: 0,
                    se: 0,
                },
                theme.subtle,
            );
            ui.painter().text(
                Pos2::new(head.left() + 12.0, head.center().y),
                Align2::LEFT_CENTER,
                format!(
                    "On start commands of {}, off for the duplicate",
                    view.name()
                ),
                theme.body(12.0),
                theme.muted,
            );
            for line in &mut form.commands {
                command_row(ui, line, width - 2.0);
            }
        });
}

/// Draws one command: tick box, the command in mono and the reason in grey.
///
/// * `ui` - the commands box.
/// * `line` - the command; a click toggles it.
/// * `width` - the row's width.
fn command_row(ui: &mut Ui, line: &mut CommandLine, width: f32) {
    let theme = theme();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let response = response
        .accessible_name(line.command.as_str())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        line.keep = !line.keep;
    }
    let painter = ui.painter();
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(theme.stroke_line, theme.divider),
    );
    let box_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 19.0, rect.center().y),
        Vec2::splat(14.0),
    );
    pen::paint_checkbox(painter, box_rect, line.keep, true);
    let command = painter.text(
        Pos2::new(box_rect.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        &line.command,
        theme.mono(12.0),
        theme.ink,
    );
    painter.text(
        Pos2::new(command.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        &line.reason,
        theme.body(12.0),
        theme.muted,
    );
}

/// Returns the note under the form: the copy's new ports and what it shares.
///
/// * `view` - the source project.
/// * `snapshot` - every saved port.
fn ports_note(view: &ProjectView, snapshot: &Snapshot) -> String {
    let source = view.name();
    let (first, second) = new_ports(view, snapshot);
    let shown = |port: Option<Port>| match port {
        Some(port) => format!(":{port}"),
        None => "auto".to_owned(),
    };
    match &view.project.runtime {
        Runtime::Php(_) => format!(
            "The duplicate gets its own ports (backend {}, php-cgi {}), php.ini settings copied \
             from {source}, and the same database settings in .env. Deleting it never touches \
             the folder.",
            shown(first),
            shown(second)
        ),
        Runtime::Js(_) => format!(
            "The duplicate gets its own port (app {}), the environment of {source}, and the \
             same database settings in .env. Deleting it never touches the folder.",
            shown(first)
        ),
    }
}
