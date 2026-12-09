// 2.3: Create database.

//! Create database (spec: 2.3): instance, name, character set and collation, and an optional
//! user that gets all privileges on the new database. PostgreSQL has no character set fields;
//! MongoDB has none either, and offers the user only while its authentication is on (design
//! updates AI).

use eframe::egui::{self, Margin, Rect, Stroke, Ui};
use pendevo_core::api::{Command, CoreHandle, InstanceView, Snapshot};
use pendevo_core::databases::admin::{DEFAULT_CHARSET, DEFAULT_COLLATION, validate_password};
use pendevo_core::databases::create::{CHARSETS, check_new_database, collations};
use pendevo_core::databases::instance::Engine;

use crate::app::UiState;
use crate::ui::dialogs::{self, FIELD_HEIGHT, Part, db_form};
use crate::ui::pages::project::form;
use crate::ui::pen::{self};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 560.0;

/// The form.
#[derive(Debug, Clone)]
pub struct Form {
    pub instance: String,
    pub name: String,
    pub charset: String,
    pub collation: String,
    /// "Create a user for this database".
    pub with_user: bool,
    pub user: String,
    /// The user typed a user name; it no longer follows the database name.
    pub user_edited: bool,
    pub password: String,
}

impl Form {
    /// Creates the form for an instance, with a fresh password.
    ///
    /// * `instance` - the instance.
    pub fn new(instance: &str) -> Form {
        Form {
            instance: instance.to_owned(),
            name: String::new(),
            charset: DEFAULT_CHARSET.to_owned(),
            collation: DEFAULT_COLLATION.to_owned(),
            with_user: true,
            user: String::new(),
            user_edited: false,
            password: db_form::new_password(),
        }
    }

    /// Returns the command, or why the database cannot be created.
    ///
    /// * `snapshot` - the instance's databases and users.
    fn request(&self, snapshot: &Snapshot) -> Result<Command, String> {
        let Some(view) = db_form::instance(snapshot, &self.instance) else {
            return Err("Pick an instance.".to_owned());
        };
        let name = self.name.trim();
        if name.is_empty() {
            return Err(String::new());
        }
        let with_user = self.with_user && offers_user(view);
        let user = self.user.trim();
        check_new_database(view, name, with_user.then_some(user))?;
        let user = if with_user {
            if self.password.is_empty() {
                return Err("The user needs a password. Click New to make one.".to_owned());
            }
            validate_password(&self.password).map_err(|error| error.0)?;
            Some((user.to_owned(), self.password.clone()))
        } else {
            None
        };
        Ok(Command::CreateDatabase {
            instance: self.instance.clone(),
            name: name.to_owned(),
            charset: self.charset.clone(),
            collation: self.collation.clone(),
            user,
        })
    }
}

/// Returns whether the dialog offers a user for the new database: not on MongoDB while its
/// authentication is off, where nobody signs in (design updates AI.3).
///
/// * `view` - the instance.
fn offers_user(view: &InstanceView) -> bool {
    pendevo_core::databases::create::offers_user(&view.instance)
}

/// Draws Create database.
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
        .create_database
        .take()
        .unwrap_or_else(|| Form::new(instance));
    let request = form.request(snapshot);
    let mut create = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "create-database",
        "Create database",
        WIDTH,
        &mut form,
        |ui, form| body(ui, form, snapshot),
        |ui, _| {
            let clicks = db_form::create_buttons(ui, "Create database", &request);
            create = clicks.create;
            cancel = clicks.cancel;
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
    state.dialogs.create_database = Some(form);
}

/// Draws the fields.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `snapshot` - the instances.
fn body(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let theme = theme();
    let width = ui.available_width();
    dialogs::label(ui, "Instance");
    db_form::instance_select(ui, snapshot, &mut form.instance, width);
    ui.add_space(12.0);

    dialogs::label(ui, "Database name");
    if dialogs::input(ui, "Database name", &mut form.name, width, true, "").changed() {
        form.name = form.name.to_lowercase();
        if !form.user_edited {
            form.user = form.name.clone();
        }
    }
    ui.add_space(6.0);
    pen::text(
        ui,
        "Lowercase letters, digits and underscores",
        theme.body(12.0),
        theme.muted,
    );
    ui.add_space(12.0);

    let view = db_form::instance(snapshot, &form.instance);
    let engine = view.map(|view| view.instance.engine);
    if engine == Some(Engine::Mongodb) {
        // MongoDB makes collections as a project writes them; there is nothing to pick.
        dialogs::paragraph(
            ui,
            &[
                ("PenDevo adds an empty ", Part::Plain),
                ("_pendevo", Part::Code),
                (
                    " collection so MongoDB keeps the database; collections come as your project writes them.",
                    Part::Plain,
                ),
            ],
            12.0,
            theme.muted,
            theme.ink2,
        );
    } else if engine == Some(Engine::Postgresql) {
        // PostgreSQL databases take the instance's UTF8 encoding and C locale.
        dialogs::paragraph(
            ui,
            &[
                ("Encoding ", Part::Plain),
                ("UTF8", Part::Code),
                (", locale ", Part::Plain),
                ("C", Part::Code),
                (", like every database on this instance.", Part::Plain),
            ],
            12.0,
            theme.muted,
            theme.ink2,
        );
    } else {
        let engine = engine.unwrap_or(Engine::Mysql);
        let version = view.map_or_else(String::new, |view| {
            snapshot
                .components
                .version_of(engine.component(), &view.instance.version)
        });
        charset_fields(ui, form, width, engine, &version);
    }
    if view.is_some_and(offers_user) {
        ui.add_space(16.0);
        user_box(ui, form, engine.unwrap_or(Engine::Mysql));
    }
}

/// Draws the character set and collation selects of MySQL and MariaDB. Only the collations
/// the instance knows are listed (roadmap 41.8).
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `width` - the body width.
/// * `engine` - the instance's engine.
/// * `version` - the version the instance runs.
fn charset_fields(ui: &mut Ui, form: &mut Form, width: f32, engine: Engine, version: &str) {
    let column = ((width - 12.0) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Character set");
            let labels: Vec<String> = CHARSETS
                .iter()
                .map(|(name, _)| (*name).to_owned())
                .collect();
            let mut index = CHARSETS
                .iter()
                .position(|(name, _)| *name == form.charset)
                .unwrap_or(0);
            if form::select_sized(
                ui,
                "Character set",
                &mut index,
                &labels,
                column,
                FIELD_HEIGHT,
            ) {
                form.charset = CHARSETS[index].0.to_owned();
                form.collation = CHARSETS[index].1[0].to_owned();
            }
        });
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Collation");
            let collations = collations(engine, version, &form.charset);
            // A collation the instance does not know (MySQL 8's after a switch to MariaDB)
            // goes back to the default.
            if !collations.iter().any(|name| *name == form.collation)
                && let Some(first) = collations.first()
            {
                form.collation = (*first).to_owned();
            }
            let labels: Vec<String> = collations.iter().map(|name| (*name).to_owned()).collect();
            let mut index = collations
                .iter()
                .position(|name| *name == form.collation)
                .unwrap_or(0);
            if form::select_sized(ui, "Collation", &mut index, &labels, column, FIELD_HEIGHT) {
                form.collation = collations[index].to_owned();
            }
        });
    });
}

/// Draws the "Create a user for this database" box.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `engine` - the instance's engine: PostgreSQL users sign in with a password from
///   127.0.0.1 only, and MongoDB users get read and write.
fn user_box(ui: &mut Ui, form: &mut Form, engine: Engine) {
    let theme = theme();
    let (fill, stroke) = if form.with_user {
        (
            theme.primary_tint,
            Stroke::new(theme.stroke_line, theme.primary),
        )
    } else {
        (theme.paper, Stroke::new(theme.stroke_line, theme.line))
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            pen::checkbox(
                ui,
                &mut form.with_user,
                egui::RichText::new("Create a user for this database").font(theme.bold(13.0)),
                true,
            );
            if !form.with_user {
                return;
            }
            ui.add_space(10.0);
            let inner = ui.available_width();
            let user_width = (inner * 0.4).floor();
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.vertical(|ui| {
                    ui.set_width(user_width);
                    dialogs::label(ui, "User");
                    if dialogs::input(ui, "User", &mut form.user, user_width, true, "").changed() {
                        form.user_edited = true;
                    }
                });
                ui.vertical(|ui| {
                    let rest = inner - user_width - 10.0;
                    ui.set_width(rest);
                    dialogs::label(ui, "Password");
                    db_form::password_field(ui, "Password", &mut form.password, rest);
                });
            });
            ui.add_space(8.0);
            let name = if form.name.trim().is_empty() {
                "the new database".to_owned()
            } else {
                form.name.trim().to_owned()
            };
            let (lead, rest) = match engine {
                Engine::Postgresql => (
                    "Gets all privileges on ",
                    " only and owns what it creates there. The password is stored encrypted for your Windows account.",
                ),
                Engine::Mongodb => (
                    "Gets read and write on ",
                    " only. The password is stored encrypted for your Windows account.",
                ),
                _ => (
                    "Gets all privileges on ",
                    " only, from 127.0.0.1 and localhost. The password is stored encrypted for your Windows account.",
                ),
            };
            dialogs::paragraph(
                ui,
                &[
                    (lead, Part::Plain),
                    (name.as_str(), Part::Code),
                    (rest, Part::Plain),
                ],
                12.0,
                theme.muted,
                theme.ink2,
            );
        });
}
