// 2.5: Edit access.

//! Edit access (spec: 2.5): the databases a user can use, with the GRANT and REVOKE
//! statements that Save changes runs; on MongoDB the `updateUser` call that sets the user's
//! roles (design updates AI.4).

use eframe::egui::{self, Margin, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::databases::admin::change_access;
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::mongodb::change_access_script;

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::db_form::Ticks;
use crate::ui::dialogs::{self, Part, db_form};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 600.0;

/// The Edit access form.
#[derive(Debug, Clone)]
pub struct Form {
    pub instance: String,
    pub user: String,
    pub ticks: Ticks,
}

/// Draws Edit access.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the instances.
/// * `core` - for sending the command.
/// * `instance` - the instance.
/// * `user` - the user.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
    user: &str,
) {
    let found = db_form::instance(snapshot, instance).and_then(|view| {
        view.instance
            .users
            .iter()
            .find(|existing| existing.name == user)
            .map(|existing| (view, existing.access.clone()))
    });
    let Some((view, before)) = found else {
        dialogs::close(state);
        return;
    };
    let mut form = match state.dialogs.edit_access.take() {
        Some(form) if form.instance == instance && form.user == user => form,
        _ => Form {
            instance: instance.to_owned(),
            user: user.to_owned(),
            ticks: Ticks::of(&before),
        },
    };
    let after = form.ticks.access();
    let engine = view.instance.engine;
    let statements = if engine != Engine::Mongodb {
        change_access(user, &before, &after).unwrap_or_default()
    } else if after == before {
        Vec::new()
    } else {
        change_access_script(user, &after)
            .map(|script| vec![script.trim_end().to_owned()])
            .unwrap_or_default()
    };
    let hosts = if engine == Engine::Mongodb {
        "Signs in to admin · password stored encrypted"
    } else {
        "Hosts 127.0.0.1 and localhost · password stored encrypted"
    };
    let mut save = false;
    let mut cancel = false;
    let mut reset = false;
    let title = format!("Edit access · {user}");
    let closed = dialogs::frame(
        ctx,
        page,
        "edit-access",
        &title,
        WIDTH,
        &mut form,
        |ui, form| {
            let theme = theme();
            egui::Frame::new()
                .fill(theme.paper)
                .corner_radius(8)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    pen::text_and_buttons(
                        ui,
                        |ui| {
                            if ui.add(PenButton::new("Reset password")).clicked() {
                                reset = true;
                            }
                        },
                        |ui| {
                            ui.vertical(|ui| {
                                let on = format!(
                                    " on {}",
                                    db_form::instance_choice(view, &snapshot.components)
                                );
                                dialogs::paragraph(
                                    ui,
                                    &[(user, Part::Bold), (on.as_str(), Part::Plain)],
                                    13.0,
                                    theme.ink,
                                    theme.ink,
                                );
                                pen::text(ui, hosts, theme.body(12.0), theme.muted);
                            });
                        },
                    );
                });
            ui.add_space(14.0);
            dialogs::label(ui, "Databases this user can use");
            db_form::checklist(ui, &view.databases, &mut form.ticks, Some(&before));
            ui.add_space(14.0);
            db_form::privileges(ui, engine);
            ui.add_space(14.0);
            on_save(ui, &statements);
        },
        |ui, _| {
            let button = PenButton::primary("Save changes").enabled(!statements.is_empty());
            if ui.add(button).clicked() {
                save = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if save {
        core.send(Command::ChangeAccess {
            instance: instance.to_owned(),
            user: user.to_owned(),
            access: after,
        });
        dialogs::close(state);
        return;
    }
    if reset {
        dialogs::close(state);
        state.dialog = Some(Dialog::ResetPassword(instance.to_owned(), user.to_owned()));
        return;
    }
    if closed || cancel {
        dialogs::close(state);
        return;
    }
    state.dialogs.edit_access = Some(form);
}

/// Draws the "On save" box with the statements Save changes runs, and the note about open
/// connections.
///
/// * `ui` - the dialog body.
/// * `statements` - the GRANT and REVOKE statements.
fn on_save(ui: &mut Ui, statements: &[String]) {
    let theme = theme();
    pen::warn_box(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text(ui, "On save", theme.bold(12.0), theme.warn_text);
        ui.add_space(4.0);
        if statements.is_empty() {
            pen::text(
                ui,
                "Nothing changes yet.",
                theme.body(12.0),
                theme.warn_text,
            );
        }
        for statement in statements {
            pen::wrapped(ui, statement.as_str(), theme.mono(12.0), theme.warn_text);
        }
    });
    ui.add_space(8.0);
    pen::text(
        ui,
        "Connections already open keep their old rights until they reconnect.",
        theme.body(12.0),
        theme.muted,
    );
}
