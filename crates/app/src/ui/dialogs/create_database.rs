// 2.3: Create database.

//! Create database (spec: 2.3): instance, name, character set and collation, and an optional
//! user that gets all privileges on the new database.

use eframe::egui::{self, Margin, Rect, Stroke, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::databases::admin::{
    ADMIN_USER, DEFAULT_CHARSET, DEFAULT_COLLATION, validate_database_name, validate_password,
    validate_user_name,
};
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::postgres;

use crate::app::UiState;
use crate::ui::dialogs::{self, FIELD_HEIGHT, Part, db_form};
use crate::ui::pages::project::form;
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 560.0;

/// The character sets offered, each with its collations; the first is the default.
const CHARSETS: [(&str, &[&str]); 2] = [
    (
        "utf8mb4",
        &[
            "utf8mb4_unicode_ci",
            "utf8mb4_general_ci",
            "utf8mb4_0900_ai_ci",
            "utf8mb4_bin",
        ],
    ),
    (
        "latin1",
        &["latin1_swedish_ci", "latin1_general_ci", "latin1_bin"],
    ),
];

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
        let is_postgres = view.instance.engine == Engine::Postgresql;
        let valid_name = if is_postgres {
            postgres::validate_database_name(name)
        } else {
            validate_database_name(name)
        };
        valid_name.map_err(|error| error.0)?;
        if view.databases.iter().any(|database| database.name == name) {
            return Err(format!("{name} already exists on this instance."));
        }
        let user = if self.with_user {
            let user = self.user.trim();
            let valid_user = if is_postgres {
                postgres::validate_user_name(user)
            } else {
                validate_user_name(user)
            };
            valid_user.map_err(|error| error.0)?;
            let reserved = !is_postgres && (user == "root" || user == ADMIN_USER);
            let taken = reserved
                || view
                    .instance
                    .users
                    .iter()
                    .any(|existing| existing.name == user);
            if taken {
                return Err(format!("The user {user} already exists."));
            }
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
            let button = PenButton::primary("Create database").enabled(request.is_ok());
            if ui.add(button).clicked() {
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

    let is_postgres = db_form::instance(snapshot, &form.instance)
        .is_some_and(|view| view.instance.engine == Engine::Postgresql);
    if is_postgres {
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
        charset_fields(ui, form, width);
    }
    ui.add_space(16.0);
    user_box(ui, form, is_postgres);
}

/// Draws the character set and collation selects of MySQL and MariaDB.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `width` - the body width.
fn charset_fields(ui: &mut Ui, form: &mut Form, width: f32) {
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
            let collations = CHARSETS
                .iter()
                .find(|(name, _)| *name == form.charset)
                .map(|(_, collations)| *collations)
                .unwrap_or(CHARSETS[0].1);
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
/// * `is_postgres` - the instance is PostgreSQL, whose users sign in with a password from
///   127.0.0.1 only.
fn user_box(ui: &mut Ui, form: &mut Form, is_postgres: bool) {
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
            dialogs::paragraph(
                ui,
                &[
                    ("Gets all privileges on ", Part::Plain),
                    (name.as_str(), Part::Code),
                    (
                        if is_postgres {
                            " only and owns what it creates there. The password is stored encrypted for your Windows account."
                        } else {
                            " only, from 127.0.0.1 and localhost. The password is stored encrypted for your Windows account."
                        },
                        Part::Plain,
                    ),
                ],
                12.0,
                theme.muted,
                theme.ink2,
            );
        });
}
