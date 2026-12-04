// 2.4: Create user.

//! Create user (spec: 2.4): instance, name, password and the databases the user can use. On
//! MongoDB the user gets read and write on them, or on every database (design updates AI.4).

use eframe::egui::{self, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::databases::admin::{ADMIN_USER, Access, validate_password, validate_user_name};
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::{mongodb, postgres};

use crate::app::UiState;
use crate::ui::dialogs::db_form::Ticks;
use crate::ui::dialogs::{self, Part, db_form};
use crate::ui::pen::PenButton;

/// Width of the dialog.
const WIDTH: f32 = 600.0;

/// The Create user form.
#[derive(Debug, Clone)]
pub struct Form {
    pub instance: String,
    pub name: String,
    pub password: String,
    pub ticks: Ticks,
}

impl Form {
    /// Creates the form for an instance, with a fresh password.
    ///
    /// * `instance` - the instance.
    pub fn new(instance: &str) -> Form {
        Form {
            instance: instance.to_owned(),
            name: String::new(),
            password: db_form::new_password(),
            ticks: Ticks::default(),
        }
    }

    /// Returns the command, or why the user cannot be created.
    ///
    /// * `snapshot` - the instance's users.
    fn request(&self, snapshot: &Snapshot) -> Result<Command, String> {
        let Some(view) = db_form::instance(snapshot, &self.instance) else {
            return Err("Pick an instance.".to_owned());
        };
        let name = self.name.trim();
        if name.is_empty() {
            return Err(String::new());
        }
        let engine = view.instance.engine;
        let is_postgres = engine == Engine::Postgresql;
        let valid_name = match engine {
            Engine::Postgresql => postgres::validate_user_name(name),
            Engine::Mongodb => mongodb::validate_user_name(name),
            _ => validate_user_name(name),
        };
        valid_name.map_err(|error| error.0)?;
        let reserved = !is_postgres && (name == "root" || name == ADMIN_USER);
        let taken = reserved || view.instance.users.iter().any(|user| user.name == name);
        if taken {
            return Err(format!("The user {name} already exists."));
        }
        if self.password.is_empty() {
            return Err("The user needs a password. Click New to make one.".to_owned());
        }
        validate_password(&self.password).map_err(|error| error.0)?;
        Ok(Command::CreateUser {
            instance: self.instance.clone(),
            name: name.to_owned(),
            password: self.password.clone(),
            access: self.ticks.access(),
        })
    }
}

/// Draws Create user.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the instances.
/// * `core` - for sending the command.
/// * `instance` - the instance the dialog was opened from.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
) {
    let mut form = state
        .dialogs
        .create_user
        .take()
        .unwrap_or_else(|| Form::new(instance));
    let request = form.request(snapshot);
    let mut create = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "create-user",
        "Create user",
        WIDTH,
        &mut form,
        |ui, form| create_body(ui, form, snapshot),
        |ui, _| {
            if ui
                .add(PenButton::primary("Create user").enabled(request.is_ok()))
                .clicked()
            {
                create = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
            let problem = request.as_ref().err().filter(|problem| !problem.is_empty());
            db_form::problem(ui, problem.map(String::as_str));
        },
    );
    if create && let Ok(command) = request {
        core.send(command);
        dialogs::close(state);
        return;
    }
    if closed || cancel {
        dialogs::close(state);
        return;
    }
    state.dialogs.create_user = Some(form);
}

/// Draws the note of what Create user does on MongoDB: a user in `admin` with
/// `readWrite` on the ticked databases, or `readWriteAnyDatabase`.
///
/// * `ui` - the dialog body.
/// * `access` - the ticked databases.
fn mongodb_note(ui: &mut Ui, access: &Access) {
    let roles = match access {
        Access::All => "readWriteAnyDatabase".to_owned(),
        Access::Databases(names) if names.is_empty() => String::new(),
        Access::Databases(names) => names
            .iter()
            .map(|name| format!("readWrite on {name}"))
            .collect::<Vec<String>>()
            .join(", "),
    };
    let mut parts = vec![
        ("Runs ", Part::Plain),
        ("createUser", Part::Code),
        (" in ", Part::Plain),
        ("admin", Part::Code),
    ];
    if roles.is_empty() {
        parts.push((" with no databases yet", Part::Plain));
    } else {
        parts.push((" with ", Part::Plain));
        parts.push((roles.as_str(), Part::Code));
    }
    parts.push((". Projects sign in with ", Part::Plain));
    parts.push(("?authSource=admin", Part::Code));
    parts.push((", which Copy URL adds.", Part::Plain));
    db_form::note(ui, &parts);
}

/// Draws Create user's fields.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `snapshot` - the instances.
fn create_body(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let width = ui.available_width();
    dialogs::label(ui, "Instance");
    if db_form::instance_select(ui, snapshot, &mut form.instance, width) {
        form.ticks = Ticks::default();
    }
    ui.add_space(12.0);
    let user_width = ((width - 12.0) * 0.5).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.vertical(|ui| {
            ui.set_width(user_width);
            dialogs::label(ui, "User name");
            dialogs::input(ui, "User name", &mut form.name, user_width, true, "");
        });
        ui.vertical(|ui| {
            let rest = width - user_width - 12.0;
            ui.set_width(rest);
            dialogs::label(ui, "Password");
            db_form::password_field(ui, "Password", &mut form.password, rest);
        });
    });
    ui.add_space(14.0);
    dialogs::label(ui, "Databases this user can use");
    let databases = db_form::instance(snapshot, &form.instance)
        .map(|view| view.databases.clone())
        .unwrap_or_default();
    db_form::checklist(ui, &databases, &mut form.ticks, None);
    ui.add_space(14.0);
    let engine = db_form::instance(snapshot, &form.instance)
        .map(|view| view.instance.engine)
        .unwrap_or(Engine::Mysql);
    db_form::privileges(ui, engine);
    ui.add_space(14.0);
    if engine == Engine::Mongodb {
        mongodb_note(ui, &form.ticks.access());
        return;
    }

    let grant = match form.ticks.access() {
        Access::All => "GRANT ALL ON *.*".to_owned(),
        Access::Databases(names) if names.is_empty() => String::new(),
        Access::Databases(names) => names
            .iter()
            .map(|name| format!("GRANT ALL ON {name}.*"))
            .collect::<Vec<String>>()
            .join(", "),
    };
    let mut parts = vec![
        ("Runs ", Part::Plain),
        ("CREATE USER", Part::Code),
        (" for 127.0.0.1 and localhost", Part::Plain),
    ];
    if grant.is_empty() {
        parts.push((", with no databases yet", Part::Plain));
    } else {
        parts.push((", then ", Part::Plain));
        parts.push((grant.as_str(), Part::Code));
    }
    parts.push((". Unticking a database later runs ", Part::Plain));
    parts.push(("REVOKE", Part::Code));
    parts.push((".", Part::Plain));
    db_form::note(ui, &parts);
}
