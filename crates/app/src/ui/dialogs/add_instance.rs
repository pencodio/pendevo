// 2.2, 2.2m, 2.2s: Add database instance.

//! Add database instance (spec: 2.2): engine, name, installed version, port and Start when
//! PenDevo opens. MariaDB (design updates J.2), PostgreSQL (design updates N) and MongoDB
//! (design updates AI.1) were added later; while MongoDB Shell is not installed, MongoDB
//! shows a blue note that it comes with the first MongoDB instance. Meilisearch (design
//! updates AO.1) marks builds of a line past its end of life and has a blue note on moving
//! to a newer line.

use eframe::egui::{self, Margin, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::instance::{
    Engine, new_instance_port, series, suggest_name, validate_instance_name,
};
use pendevo_core::ports::Port;

use crate::app::UiState;
use crate::ui::dialogs::{self, FIELD_HEIGHT, Part, db_form};
use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, PenButton, Segment};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 640.0;

/// The form.
#[derive(Debug, Clone)]
pub struct Form {
    pub engine: Engine,
    pub name: String,
    /// The user typed a name; it no longer follows the version.
    pub name_edited: bool,
    /// The picked build id (design updates T: a build is picked by its folder).
    pub version: String,
    /// The typed port; empty for Auto.
    pub port: String,
    pub start_on_open: bool,
}

impl Default for Form {
    fn default() -> Form {
        Form {
            engine: Engine::Mysql,
            name: String::new(),
            name_edited: false,
            version: String::new(),
            port: String::new(),
            start_on_open: false,
        }
    }
}

impl Form {
    /// Fills the version and name the user has not picked.
    ///
    /// * `snapshot` - installed components and instances.
    fn fill(&mut self, snapshot: &Snapshot) {
        let pins = build_pins(snapshot, self.engine);
        if !pins.contains(&self.version) {
            self.version = pins.first().cloned().unwrap_or_default();
        }
        if !self.name_edited && !self.version.is_empty() {
            self.name = suggest_name(
                self.engine,
                &picked_version(snapshot, self.engine, &self.version),
                &taken_names(snapshot),
            );
        }
    }

    /// Returns the command, or why the instance cannot be added.
    ///
    /// * `snapshot` - instances and components.
    fn request(&self, snapshot: &Snapshot) -> Result<Command, String> {
        let name = self.name.trim();
        validate_instance_name(name)?;
        if taken_names(snapshot).iter().any(|taken| taken == name) {
            return Err(format!("An instance named {name} already exists."));
        }
        if self.version.is_empty() {
            return Err(format!(
                "No {} version is installed. Install one in Components.",
                crate::ui::format::engine_name(self.engine)
            ));
        }
        let port = match self.port.trim() {
            "" => None,
            text => match text.parse::<u16>() {
                Ok(number) if number > 0 => Some(Port(number)),
                _ => return Err("The port must be a number from 1 to 65535.".to_owned()),
            },
        };
        Ok(Command::AddInstance {
            engine: self.engine,
            name: name.to_owned(),
            version: self.version.clone(),
            port,
            start_on_open: self.start_on_open,
        })
    }
}

/// Returns the ids of the usable builds of an engine, newest first.
///
/// * `snapshot` - the installed builds.
/// * `engine` - the engine.
///
/// Returns the build ids.
fn build_pins(snapshot: &Snapshot, engine: Engine) -> Vec<String> {
    snapshot
        .components
        .usable_builds(engine.component())
        .into_iter()
        .map(format::build_pin)
        .collect()
}

/// Returns the version of the picked build, for the suggested name ("mysql84").
///
/// * `snapshot` - the installed builds.
/// * `engine` - the engine.
/// * `pin` - the picked build id.
///
/// Returns the version.
fn picked_version(snapshot: &Snapshot, engine: Engine, pin: &str) -> String {
    snapshot.components.version_of(engine.component(), pin)
}

/// Returns the names of the existing instances.
///
/// * `snapshot` - the instances.
fn taken_names(snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .instances
        .iter()
        .map(|view| view.instance.name.clone())
        .collect()
}

/// Returns the port Auto will pick, from the saved ports (the core checks it again by
/// binding).
///
/// * `snapshot` - projects, instances and shared services.
/// * `engine` - the engine.
fn auto_port(snapshot: &Snapshot, engine: Engine) -> Option<Port> {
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
    new_instance_port(engine, &snapshot.settings.ports, &reserved, &|_| true).ok()
}

/// Draws Add database instance.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - components and instances.
/// * `core` - for sending the command.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let mut form = state.dialogs.add_instance.take().unwrap_or_default();
    form.fill(snapshot);
    let request = form.request(snapshot);
    let mut add = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "add-instance",
        "Add database instance",
        WIDTH,
        &mut form,
        |ui, form| body(ui, form, snapshot),
        |ui, _| {
            if ui
                .add(PenButton::primary("Add instance").enabled(request.is_ok()))
                .clicked()
            {
                add = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
            db_form::problem(ui, request.as_ref().err().map(String::as_str));
        },
    );
    if add && let Ok(command) = request {
        core.send(command);
        dialogs::close(state);
        return;
    }
    if closed || cancel {
        dialogs::close(state);
        return;
    }
    state.dialogs.add_instance = Some(form);
}

/// Draws the engine, name, version, port, the switch and the note.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `snapshot` - versions and ports.
fn body(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    dialogs::label(ui, "Engine");
    let segments = [
        Segment::new("MySQL"),
        Segment::new("MariaDB"),
        Segment::new("PostgreSQL"),
        Segment::new("MongoDB"),
        Segment::new("Redis"),
        Segment::new("Meilisearch"),
    ];
    let mut selected = match form.engine {
        Engine::Mysql => 0,
        Engine::Mariadb => 1,
        Engine::Postgresql => 2,
        Engine::Mongodb => 3,
        Engine::Redis => 4,
        Engine::Meilisearch => 5,
    };
    if pen::segmented(ui, &mut selected, &segments, FIELD_HEIGHT, 13.0) {
        form.engine = match selected {
            1 => Engine::Mariadb,
            2 => Engine::Postgresql,
            3 => Engine::Mongodb,
            4 => Engine::Redis,
            5 => Engine::Meilisearch,
            _ => Engine::Mysql,
        };
        form.version.clear();
        form.fill(snapshot);
    }
    ui.add_space(14.0);

    let gap = 12.0;
    let column = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Name");
            if dialogs::input(ui, "Name", &mut form.name, column, false, "").changed() {
                form.name_edited = true;
            }
        });
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Version");
            let builds = snapshot.components.usable_builds(form.engine.component());
            let labels: Vec<form::BuildChoice> = if builds.is_empty() {
                vec![form::BuildChoice::nothing("None installed")]
            } else {
                builds
                    .iter()
                    .map(|build| {
                        let choice = form::BuildChoice::of_build(build);
                        if is_end_of_life(snapshot, build) {
                            choice.with_note("end of life")
                        } else {
                            choice
                        }
                    })
                    .collect()
            };
            let pins = build_pins(snapshot, form.engine);
            let mut index = pins
                .iter()
                .position(|pin| pin == &form.version)
                .unwrap_or(0);
            if form::build_select(ui, "Version", &mut index, &labels, column, FIELD_HEIGHT)
                && let Some(pin) = pins.get(index)
            {
                form.version = pin.clone();
                if !form.name_edited {
                    form.name = suggest_name(
                        form.engine,
                        &picked_version(snapshot, form.engine, pin),
                        &taken_names(snapshot),
                    );
                }
            }
        });
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Port");
            let hint = match auto_port(snapshot, form.engine) {
                Some(port) => format!("Auto ({port})"),
                None => "Auto".to_owned(),
            };
            dialogs::input(ui, "Port", &mut form.port, column, false, &hint);
        });
    });
    ui.add_space(14.0);
    pen::checkbox(
        ui,
        &mut form.start_on_open,
        "Start when PenDevo opens",
        true,
    );
    ui.add_space(14.0);

    // MongoDB names the folder it really uses (design updates AI.1); the others keep the
    // shorter name of their approved screens.
    let folder = match form.engine {
        Engine::Mongodb | Engine::Meilisearch => {
            format!("data\\databases\\{}", form.name.trim())
        }
        _ => format!("data\\{}", form.name.trim()),
    };
    let parts: Vec<(&str, Part)> = match form.engine {
        Engine::Mysql | Engine::Mariadb => vec![
            (
                "The first start creates an empty data folder in ",
                Part::Plain,
            ),
            (folder.as_str(), Part::Code),
            (
                " (10 to 30 seconds), user root with no password, plus PenDevo's own ",
                Part::Plain,
            ),
            ("pendevo_admin", Part::Code),
            (
                " user. Listens on 127.0.0.1 only. Install more versions in Components.",
                Part::Plain,
            ),
        ],
        Engine::Postgresql => vec![
            (
                "The first start creates an empty data folder in ",
                Part::Plain,
            ),
            (folder.as_str(), Part::Code),
            (" (a few seconds) with the superuser ", Part::Plain),
            ("postgres", Part::Code),
            (
                ", which needs no password from this PC. Listens on 127.0.0.1 only. Install more versions in Components.",
                Part::Plain,
            ),
        ],
        Engine::Mongodb => vec![
            (
                "The first start creates an empty data folder in ",
                Part::Plain,
            ),
            (folder.as_str(), Part::Code),
            (
                " (a few seconds). Authentication is off: anyone on this computer can connect without a password; turn it on later in the instance's Config. Listens on 127.0.0.1 only. Install more versions in Components.",
                Part::Plain,
            ),
        ],
        Engine::Meilisearch => vec![
            (
                "The first start creates an empty data folder in ",
                Part::Plain,
            ),
            (folder.as_str(), Part::Code),
            (
                " (a second or two). The master key is off: anyone on this computer can use it without a key; turn it on later in the instance's Config. Listens on 127.0.0.1 only. Install more versions in Components.",
                Part::Plain,
            ),
        ],
        Engine::Redis => vec![
            ("Redis keeps its data in ", Part::Plain),
            (folder.as_str(), Part::Code),
            (
                " and has no password. Listens on 127.0.0.1 only. Install more versions in Components.",
                Part::Plain,
            ),
        ],
    };
    db_form::note(ui, &parts);
    if form.engine == Engine::Mongodb && !mongosh_installed(snapshot) {
        ui.add_space(14.0);
        mongosh_note(ui);
    }
    if form.engine == Engine::Meilisearch && !form.version.is_empty() {
        let line = series(&picked_version(snapshot, form.engine, &form.version));
        let text = format!(
            "A data folder opens only with the version line that made it ({line} here). To move to a newer line, add an instance with it, then Backup on this one and Restore from file… on the new one."
        );
        ui.add_space(14.0);
        blue_note(ui, &[(text.as_str(), Part::Plain)]);
    }
}

/// Returns whether a build's version line is past its end of life today, as the catalog says
/// (Meilisearch, design updates AO.1).
///
/// * `snapshot` - the catalog.
/// * `build` - the installed build.
fn is_end_of_life(snapshot: &Snapshot, build: &pendevo_core::api::InstalledComponent) -> bool {
    let line = series(&build.version);
    let today = crate::ui::format::today();
    snapshot
        .components
        .releases(build.kind)
        .iter()
        .any(|release| release.is_end_of_life(&today) && series(&release.version) == line)
}

/// Returns whether a usable MongoDB Shell (`mongosh`) is installed.
///
/// * `snapshot` - the installed builds.
fn mongosh_installed(snapshot: &Snapshot) -> bool {
    !snapshot
        .components
        .usable_builds(ComponentKind::Mongosh)
        .is_empty()
}

/// Draws the blue note that MongoDB Shell comes with the first MongoDB instance (2.2m).
///
/// * `ui` - the dialog body.
fn mongosh_note(ui: &mut Ui) {
    blue_note(
        ui,
        &[
            ("MongoDB Shell (", Part::Plain),
            ("mongosh", Part::Code),
            (
                ", about 63 MB) is downloaded with the first MongoDB instance; PenDevo uses it to make databases and users and to stop MongoDB safely.",
                Part::Plain,
            ),
        ],
    );
}

/// Draws a blue note under the form (2.2m, 2.2s).
///
/// * `ui` - the dialog body.
/// * `parts` - the text, with parts in mono.
fn blue_note(ui: &mut Ui, parts: &[(&str, Part)]) {
    let theme = theme();
    egui::Frame::new()
        .fill(theme.primary_tint)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            dialogs::paragraph(ui, parts, 12.0, theme.primary_dark, theme.primary_dark);
        });
}
