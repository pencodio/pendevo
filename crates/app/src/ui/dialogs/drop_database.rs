// Drop database and Delete user: confirmations with no design screen.

//! Drop for a database (spec: "Databases list": the name typed, a backup made first) and
//! Delete for a user. Both use the shared dialog frame.

use eframe::egui::{self, Rect};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::databases::instance::Engine;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Draws Drop database.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the typed name.
/// * `snapshot` - the instances, for the engine (MongoDB backs up to `.archive.gz`).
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
    let (extension, contents) = if is_mongodb {
        (
            "archive.gz",
            " and all its collections. PenDevo makes a backup first: ",
        )
    } else {
        (
            "sql.gz",
            " and all its tables. PenDevo makes a backup first: ",
        )
    };
    let backup = format!("backups\\{instance}\\{database}-….{extension}");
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
                    (backup.as_str(), Part::Code),
                    (".", Part::Plain),
                ],
                13.0,
                theme.ink,
                theme.ink2,
            );
            ui.add_space(14.0);
            dialogs::label(ui, &format!("Type {database} to confirm"));
            let width = ui.available_width();
            dialogs::input(ui, "Database name to confirm", typed, width, true, "");
        },
        |ui, typed| {
            let button = PenButton::new("Back up and drop")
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

/// Draws Delete user.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `core` - for sending the command.
/// * `instance` - the instance.
/// * `user` - the user.
pub fn show_delete_user(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    core: &CoreHandle,
    instance: &str,
    user: &str,
) {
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
