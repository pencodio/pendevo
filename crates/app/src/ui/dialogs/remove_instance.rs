// 2.9: Remove instance.

//! Remove instance (design updates AE): what is removed with a database instance, the projects
//! that start with it, and the backups that are kept. Removing always deletes the data folder
//! (owner, 2026-12-04). It sends one [`Command::RemoveInstance`]; the core stops a running
//! instance first, and its toasts say how the removal went.

use eframe::egui::{self, Margin, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, InstanceView, Snapshot};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part, db_form};
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 540.0;

/// Draws Remove instance.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the instances and folders.
/// * `core` - for sending the removal.
/// * `instance` - the instance.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
) {
    let Some(view) = db_form::instance(snapshot, instance) else {
        // The instance is gone: nothing to ask, and its Config has nothing to show either.
        state.dialog_below = None;
        dialogs::close(state);
        return;
    };
    let running =
        view.status.is_busy() || view.status == pendevo_core::api::InstanceStatus::Running;
    let busy = view.busy.clone();
    let mut typed = std::mem::take(&mut state.dialogs.delete_typed);
    let mut remove = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "remove-instance",
        "Remove instance",
        WIDTH,
        &mut typed,
        |ui, typed| {
            body(ui, view, snapshot, running);
            // The name typed, as Drop database asks (roadmap 42.6).
            ui.add_space(14.0);
            dialogs::label(ui, &format!("Type {instance} to confirm"));
            let width = ui.available_width();
            dialogs::input(ui, "Instance name to confirm", typed, width, true, "");
        },
        |ui, typed| {
            let label = if running { "Stop and delete" } else { "Delete" };
            let button = PenButton::new(label)
                .kind(ButtonKind::Danger)
                .enabled(busy.is_none() && typed.trim() == instance);
            if ui.add(button).clicked() {
                remove = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
            if let Some(doing) = &busy {
                let note = format!(
                    "{instance} is {}. Remove it once that has ended.",
                    doing.to_lowercase()
                );
                db_form::problem(ui, Some(&note));
            }
        },
    );
    // Kept only while the dialog stays open: the Config below keeps its form when it closes.
    if !(remove || closed || cancel) {
        state.dialogs.delete_typed = typed;
    }
    if remove {
        core.send(Command::RemoveInstance {
            instance: instance.to_owned(),
        });
        // The Config it was opened from would show an instance that is going away.
        state.dialog_below = None;
        dialogs::close(state);
        return;
    }
    if closed || cancel {
        dialogs::close(state);
    }
}

/// Returns a folder as the dialog shows it: relative to the data folder when it is inside it.
///
/// * `folder` - the folder.
/// * `snapshot` - for the data folder.
fn shown(folder: &std::path::Path, snapshot: &Snapshot) -> String {
    match folder.strip_prefix(&snapshot.folders.data) {
        Ok(relative) => relative.display().to_string(),
        Err(_) => folder.display().to_string(),
    }
}

/// Draws the text, the linked projects, the Removed box and the backups line.
///
/// * `ui` - the dialog body.
/// * `view` - the instance.
/// * `snapshot` - the folders and components.
/// * `running` - the instance is stopped first.
fn body(ui: &mut Ui, view: &InstanceView, snapshot: &Snapshot, running: bool) {
    let theme = theme();
    let instance = &view.instance;
    let name = instance.name.as_str();
    let label = crate::ui::format::instance_label(instance, &snapshot.components);
    let address = format!("127.0.0.1:{}", instance.port);
    let opening = format!(" ({label} on ");
    let mut intro = vec![
        ("This removes ", Part::Plain),
        (name, Part::Bold),
        (opening.as_str(), Part::Plain),
        (address.as_str(), Part::Code),
        (") from PenDevo and deletes its data.", Part::Plain),
    ];
    if running {
        intro.push((" It is running, so it is stopped first.", Part::Plain));
    }
    dialogs::paragraph(ui, &intro, 13.0, theme.ink, theme.ink);
    ui.add_space(14.0);

    let linked: Vec<&str> = view.linked_by.iter().map(|id| id.as_str()).collect();
    let linked_text = linked.join(", ");
    if !linked.is_empty() {
        let rest = format!(
            " start with {name}. Removing it unlinks it from them; they keep their own settings and start without it."
        );
        pen::warn_box(Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                pen::text(
                    ui,
                    egui_phosphor::regular::FOLDER,
                    theme.body(16.0),
                    theme.warn_text,
                );
                dialogs::paragraph(
                    ui,
                    &[
                        (linked_text.as_str(), Part::Bold),
                        (rest.as_str(), Part::Plain),
                    ],
                    12.0,
                    theme.warn_text,
                    theme.warn_text,
                );
            });
        });
        ui.add_space(14.0);
    }

    let paths = snapshot.folders.paths();
    let logs = shown(&paths.instance_logs(name), snapshot);
    let data = shown(&instance.data_folder(&snapshot.folders.data), snapshot);
    let databases = databases_text(view);
    let link_line = format!("Its link in {}", and_list(&linked));
    egui::Frame::new()
        .fill(theme.error_box)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            let color = theme.error_text;
            dialogs::paragraph(ui, &[("Removed", Part::Bold)], 12.0, color, color);
            dialogs::paragraph(
                ui,
                &[("The instance and its config", Part::Plain)],
                12.0,
                color,
                color,
            );
            dialogs::paragraph(
                ui,
                &[("Logs in ", Part::Plain), (logs.as_str(), Part::Code)],
                12.0,
                color,
                color,
            );
            dialogs::paragraph(
                ui,
                &[
                    ("Data folder ", Part::Plain),
                    (data.as_str(), Part::Code),
                    (databases.as_str(), Part::Plain),
                ],
                12.0,
                color,
                color,
            );
            if !linked.is_empty() {
                dialogs::paragraph(ui, &[(link_line.as_str(), Part::Plain)], 12.0, color, color);
            }
        });
    ui.add_space(14.0);
    let backups = shown(&paths.backups().join(name), snapshot);
    dialogs::paragraph(
        ui,
        &[
            ("Backups in ", Part::Plain),
            (backups.as_str(), Part::Code),
            (" are kept.", Part::Plain),
        ],
        12.0,
        theme.muted,
        theme.muted,
    );
}

/// Returns what follows the data folder in the Removed box: " with 3 databases: shop, blog,
/// old_test", or nothing when the databases are not known (the instance is stopped) or it has
/// none (Redis).
///
/// * `view` - the instance.
fn databases_text(view: &InstanceView) -> String {
    let names: Vec<&str> = view
        .databases
        .iter()
        .map(|database| database.name.as_str())
        .collect();
    match names.len() {
        0 => String::new(),
        1 => format!(" with 1 database: {}", names[0]),
        count => format!(" with {count} databases: {}", names.join(", ")),
    }
}

/// Joins names as "a", "a and b" or "a, b and c".
///
/// * `names` - the names.
fn and_list(names: &[&str]) -> String {
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_joined_with_and() {
        assert_eq!(and_list(&[]), "");
        assert_eq!(and_list(&["shop"]), "shop");
        assert_eq!(and_list(&["shop-api", "blog-wp"]), "shop-api and blog-wp");
        assert_eq!(and_list(&["a", "b", "c"]), "a, b and c");
    }
}
