// 2.6: Reset password; also Set password for root (2.6r, a preview variant).

//! Reset password (spec: 2.6) for a user PenDevo made, and Set password for root (spec:
//! "Root password"), which uses the same layout. Both can recover a forgotten root password.

use eframe::egui::{self, Margin, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::databases::admin::validate_password;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part, db_form};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 580.0;

/// The form.
#[derive(Debug, Clone)]
pub struct Form {
    pub instance: String,
    /// The user, or `None` for root.
    pub user: Option<String>,
    /// Starts as a generated password; New makes another, and the user can type over it.
    pub password: String,
}

impl Form {
    /// Creates the form with a fresh generated password.
    ///
    /// * `instance` - the instance.
    /// * `user` - the user, or `None` for root.
    pub fn new(instance: &str, user: Option<&str>) -> Form {
        Form {
            instance: instance.to_owned(),
            user: user.map(str::to_owned),
            password: db_form::new_password(),
        }
    }

    /// Returns the command, or why the password cannot be saved.
    fn request(&self) -> Result<Command, String> {
        validate_password(&self.password).map_err(|error| error.0)?;
        match &self.user {
            Some(user) => {
                if self.password.is_empty() {
                    return Err("Type a password or click New.".to_owned());
                }
                Ok(Command::ResetPassword {
                    instance: self.instance.clone(),
                    user: user.clone(),
                    password: self.password.clone(),
                })
            }
            // An empty root password is allowed: root then has no password.
            None => Ok(Command::SetRootPassword {
                instance: self.instance.clone(),
                password: self.password.clone(),
            }),
        }
    }
}

/// Draws Reset password, or Set password for root when `user` is `None`.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the instances.
/// * `core` - for sending the command.
/// * `instance` - the instance.
/// * `user` - the user, or `None` for root.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
    user: Option<&str>,
) {
    let Some(view) = db_form::instance(snapshot, instance) else {
        dialogs::close(state);
        return;
    };
    let mut form = match state.dialogs.reset_password.take() {
        Some(form) if form.instance == instance && form.user.as_deref() == user => form,
        _ => Form::new(instance, user),
    };
    let request = form.request();
    let mut save = false;
    let mut cancel = false;
    let mut recover = false;
    let instance_label = crate::ui::format::instance_label(&view.instance, &snapshot.components);
    let (title, button) = match user {
        Some(_) => ("Reset password", "Reset password"),
        None => ("Root password", "Set password"),
    };
    let closed = dialogs::frame(
        ctx,
        page,
        "reset-password",
        title,
        WIDTH,
        &mut form,
        |ui, form| {
            if body(ui, form, &instance_label) {
                recover = true;
            }
        },
        |ui, _| {
            if ui
                .add(PenButton::primary(button).enabled(request.is_ok()))
                .clicked()
            {
                save = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
            db_form::problem(ui, request.as_ref().err().map(String::as_str));
        },
    );
    if save && let Ok(command) = request {
        core.send(command);
        dialogs::close(state);
        return;
    }
    if recover {
        core.send(Command::RecoverRoot(instance.to_owned()));
        dialogs::close(state);
        return;
    }
    if closed || cancel {
        dialogs::close(state);
        return;
    }
    state.dialogs.reset_password = Some(form);
}

/// Draws the user line, the password, the warning and, for root, the Recover root box.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `instance_label` - the instance, "MySQL 8.4".
///
/// Returns whether Recover root was clicked.
fn body(ui: &mut Ui, form: &mut Form, instance_label: &str) -> bool {
    let theme = theme();
    let user = form.user.clone().unwrap_or_else(|| "root".to_owned());
    let on = format!(" on {instance_label}");
    dialogs::paragraph(
        ui,
        &[
            ("User ", Part::Plain),
            (user.as_str(), Part::Bold),
            (on.as_str(), Part::Plain),
        ],
        13.0,
        theme.ink,
        theme.ink,
    );
    ui.add_space(12.0);
    dialogs::label(ui, "New password");
    let width = ui.available_width();
    db_form::password_field(ui, "New password", &mut form.password, width);
    ui.add_space(6.0);
    let hint = if form.user.is_some() {
        "PenDevo made a strong one and stores it encrypted. Type over it to use your own."
    } else {
        "PenDevo made a strong one and stores it encrypted. Type over it to use your own, or leave it empty for no password."
    };
    dialogs::paragraph(ui, &[(hint, Part::Plain)], 12.0, theme.muted, theme.muted);
    ui.add_space(14.0);
    pen::warn_box(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        dialogs::paragraph(
            ui,
            &[
                ("Projects that connect as ", Part::Plain),
                (user.as_str(), Part::Code),
                (
                    " stop connecting until you put the new password in their config (.env, wp-config.php, configuration.php).",
                    Part::Plain,
                ),
            ],
            12.0,
            theme.warn_text,
            theme.warn_text,
        );
    });
    if form.user.is_some() {
        return false;
    }
    ui.add_space(12.0);
    db_form::recover_root_box(ui)
}
