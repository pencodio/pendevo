// 2.1dd, 2.1du (preview variants): Drop database and Delete user; neither has a design screen.

//! Drop for a database (spec: "Databases list": the name typed; no backup is made first,
//! roadmap 42.6a) and Delete for a user. Both use the shared dialog frame.

use eframe::egui::{self, Rect};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::databases::instance::Engine;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Draws Drop database.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the typed name.
/// * `snapshot` - the instances, for the engine (MongoDB has collections, not tables).
/// * `core` - for sending the command.
/// * `instance` - the instance.
/// * `database` - the database.
pub fn show_drop(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
    database: &str,
) {
    let theme = theme();
    let mut typed = std::mem::take(&mut state.dialogs.delete_typed);
    let is_mongodb = snapshot
        .instances
        .iter()
        .any(|view| view.instance.name == instance && view.instance.engine == Engine::Mongodb);
    let contents = if is_mongodb {
        " and all its collections. This cannot be undone: PenDevo makes no backup first. To keep a copy, cancel and use the "
    } else {
        " and all its tables. This cannot be undone: PenDevo makes no backup first. To keep a copy, cancel and use the "
    };
    let running = running_projects_line(snapshot, instance, database);
    let mut drop = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "drop-database",
        "Drop database",
        480.0,
        &mut typed,
        |ui, typed| {
            dialogs::paragraph(
                ui,
                &[
                    ("This deletes ", Part::Plain),
                    (database, Part::Bold),
                    (contents, Part::Plain),
                    ("Back up", Part::Bold),
                    (" button on its row.", Part::Plain),
                ],
                13.0,
                theme.ink,
                theme.ink2,
            );
            if let Some(line) = &running {
                ui.add_space(12.0);
                running_projects_box(ui, line);
            }
            ui.add_space(14.0);
            dialogs::label(ui, &format!("Type {database} to confirm"));
            let width = ui.available_width();
            dialogs::input(ui, "Database name to confirm", typed, width, true, "");
        },
        |ui, typed| {
            let button = PenButton::new("Drop")
                .kind(ButtonKind::Danger)
                .enabled(typed.trim() == database);
            if ui.add(button).clicked() {
                drop = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    state.dialogs.delete_typed = typed;
    if drop {
        core.send(Command::DropDatabase {
            instance: instance.to_owned(),
            name: database.to_owned(),
        });
    }
    if drop || cancel || closed {
        dialogs::close(state);
    }
}

/// Returns the line about the running projects that start with an instance, as `pendevo db
/// drop` and `pendevo db import` warn about them (roadmap 42.7): "shop-api is running and
/// starts with mysql-8.4, so it may be using shop. Stop it first when it writes to shop."
/// `None` when no such project runs.
///
/// * `snapshot` - the projects.
/// * `instance` - the instance.
/// * `database` - the database that is dropped or replaced.
pub fn running_projects_line(
    snapshot: &Snapshot,
    instance: &str,
    database: &str,
) -> Option<String> {
    let names = snapshot.running_projects_on(instance);
    let (last, rest) = names.split_last()?;
    let text = if rest.is_empty() {
        format!(
            "{last} is running and starts with {instance}, so it may be using {database}. Stop it first when it writes to {database}."
        )
    } else {
        format!(
            "{} and {last} are running and start with {instance}, so they may be using {database}. Stop them first when they write to {database}.",
            rest.join(", ")
        )
    };
    Some(text)
}

/// Draws the yellow box with the running projects line.
///
/// * `ui` - the dialog body.
/// * `line` - the line from [`running_projects_line`].
pub fn running_projects_box(ui: &mut eframe::egui::Ui, line: &str) {
    let theme = theme();
    pen::warn_box(eframe::egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        dialogs::paragraph(
            ui,
            &[(line, Part::Plain)],
            12.0,
            theme.warn_text,
            theme.warn_text,
        );
    });
}

/// Draws Delete user.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the instances: the dialog closes when the user is gone (roadmap 42.4).
/// * `core` - for sending the command.
/// * `instance` - the instance.
/// * `user` - the user.
pub fn show_delete_user(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
    user: &str,
) {
    let gone = !snapshot.instances.iter().any(|view| {
        view.instance.name == instance && view.instance.users.iter().any(|known| known.name == user)
    });
    if gone {
        dialogs::close(state);
        return;
    }
    let theme = theme();
    let mut delete = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "delete-user",
        "Delete user",
        460.0,
        &mut (),
        |ui, _| {
            dialogs::paragraph(
                ui,
                &[
                    ("This deletes the user ", Part::Plain),
                    (user, Part::Bold),
                    (
                        " from 127.0.0.1 and localhost. Its databases are kept; projects that connect as ",
                        Part::Plain,
                    ),
                    (user, Part::Code),
                    (" stop connecting.", Part::Plain),
                ],
                13.0,
                theme.ink,
                theme.ink2,
            );
        },
        |ui, _| {
            if ui
                .add(PenButton::new("Delete user").kind(ButtonKind::Danger))
                .clicked()
            {
                delete = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if delete {
        core.send(Command::DeleteUser {
            instance: instance.to_owned(),
            user: user.to_owned(),
        });
    }
    if delete || cancel || closed {
        dialogs::close(state);
    }
}
