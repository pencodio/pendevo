// 1.6b, 1.6c, 1.6d: Delete project.

//! Delete project (design updates BC). A project in a parked folder is its folder, so Delete
//! moves the code folder to the Recycle Bin (1.6b) with no typed name; when the Recycle Bin
//! refuses, the dialog turns in place into the permanent delete with the typed name (1.6c).
//! A project outside parked folders is only removed from PenDevo, its code kept (1.6d).

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Margin, Rect, Stroke, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    CodeRemoval, Command, CoreHandle, DeleteOutcome, DeleteResult, ProjectStatus, ProjectView,
    Snapshot, delete_removes_code_folder,
};
use pendevo_core::project::ProjectId;

use crate::app::{Page, UiState};
use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 520.0;

/// A placeholder glyph before the button's label while the folder moves; the spinner is
/// painted over it.
const SPINNER_ROOM: &str = "\u{2003}";

/// The outcome of a Delete the dialog waits for, while the code folder moves.
#[derive(Clone)]
pub struct DeleteWait(Arc<Mutex<Receiver<DeleteOutcome>>>);

impl std::fmt::Debug for DeleteWait {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DeleteWait")
    }
}

impl DeleteWait {
    /// Returns the outcome once the core sent it, `Ok(None)` while it has not, and `Err` when
    /// the core will never send it.
    fn outcome(&self) -> Result<Option<DeleteOutcome>, ()> {
        let Ok(receiver) = self.0.lock() else {
            return Err(());
        };
        match receiver.try_recv() {
            Ok(outcome) => Ok(Some(outcome)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }
}

/// Draws Delete project.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the typed name.
/// * `snapshot` - the latest snapshot.
/// * `core` - for sending the delete.
/// * `id` - the project.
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
        // The project is gone (deleted, or deleted elsewhere): nothing to ask.
        leave_project_page(state, id);
        dialogs::close(state);
        return;
    };
    if let Some(wait) = state.dialogs.delete_waiting.clone() {
        match wait.outcome() {
            Ok(None) => {}
            Ok(Some(outcome)) => {
                state.dialogs.delete_waiting = None;
                match outcome.result {
                    // The dialog turns into the permanent delete (1.6c).
                    DeleteResult::RecycleBinRefused(_) => state.dialogs.delete_typed.clear(),
                    DeleteResult::Deleted(_) => {
                        leave_project_page(state, id);
                        dialogs::close(state);
                        return;
                    }
                    // The core shows the error as a toast.
                    DeleteResult::Failed(_) => {
                        dialogs::close(state);
                        return;
                    }
                }
            }
            Err(()) => {
                dialogs::close(state);
                return;
            }
        }
    }
    let waiting = state.dialogs.delete_waiting.is_some();
    let name = view.name().to_owned();
    let running = is_running(view);
    let code = code_folder(view, snapshot);
    let title = match code {
        Code::Kept => format!("Remove {name} from PenDevo?"),
        _ => format!("Delete {name}?"),
    };
    let mut typed = std::mem::take(&mut state.dialogs.delete_typed);
    let mut delete = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "delete-project",
        &title,
        WIDTH,
        &mut typed,
        |ui, typed| body(ui, view, snapshot, running, code, typed),
        |ui, typed| {
            let label = match code {
                Code::Kept => "Remove from PenDevo",
                Code::Shared => "Delete",
                Code::RecycleBin => "Move to Recycle Bin",
                Code::Permanent => "Delete permanently",
            };
            let confirmed = code != Code::Permanent || typed.trim() == name;
            if waiting {
                let button = PenButton::new(label)
                    .kind(ButtonKind::Danger)
                    .icon(SPINNER_ROOM)
                    .inert(true);
                let rect = ui.add(button).rect;
                let center = egui::pos2(rect.left() + 13.0 + 6.5, rect.center().y);
                pen::paint_spinner_ring(ui, center, 6.0, Stroke::new(2.0, theme().on_primary));
                ui.ctx().request_repaint();
                ui.add(PenButton::new("Cancel").enabled(false));
            } else {
                let button = PenButton::new(label)
                    .kind(ButtonKind::Danger)
                    .enabled(confirmed && !view.busy);
                if ui.add(button).clicked() {
                    delete = true;
                }
                if ui.add(PenButton::new("Cancel")).clicked() {
                    cancel = true;
                }
            }
        },
    );
    state.dialogs.delete_typed = typed;
    if delete {
        let removes_code = matches!(code, Code::RecycleBin | Code::Permanent);
        let (sender, receiver) = std::sync::mpsc::channel();
        core.send(Command::DeleteProject {
            name: id.clone(),
            permanent: code == Code::Permanent,
            done: removes_code.then_some(sender),
        });
        if removes_code {
            // The dialog stays open while the code folder moves.
            state.dialogs.delete_waiting = Some(DeleteWait(Arc::new(Mutex::new(receiver))));
            return;
        }
        leave_project_page(state, id);
    }
    if !waiting && (delete || cancel || closed) {
        dialogs::close(state);
    }
}

/// Goes back to Projects when the deleted project's page is open.
///
/// * `state` - the UI state.
/// * `id` - the project.
fn leave_project_page(state: &mut UiState, id: &ProjectId) {
    if matches!(&state.page, Page::Project(open, _) if open == id) {
        state.navigate(Page::Projects);
    }
}

/// What Delete does with the code folder (roadmap 39.6, design updates BC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    /// Kept: the project is not in a parked folder (1.6d).
    Kept,
    /// Kept: the project is in a parked folder, but another project uses the folder too.
    Shared,
    /// Moved to the Recycle Bin: the project is in a parked folder (1.6b).
    RecycleBin,
    /// Deleted for good: the Recycle Bin refused it at the last Delete (1.6c).
    Permanent,
}

/// Returns whether Delete moves a project's code folder to the Recycle Bin (or deletes it):
/// the folder is in a parked folder and no other project uses it.
///
/// * `view` - the project.
/// * `snapshot` - for the parked folders and the other projects.
pub fn removes_code_folder(view: &ProjectView, snapshot: &Snapshot) -> bool {
    let others = snapshot
        .projects
        .iter()
        .filter(|other| other.project.name != view.project.name)
        .map(|other| other.project.folder.as_path());
    delete_removes_code_folder(&snapshot.parked, &view.project.folder, others)
}

/// Returns what Delete does with a project's code folder.
///
/// * `view` - the project.
/// * `snapshot` - for the parked folders and the other projects.
fn code_folder(view: &ProjectView, snapshot: &Snapshot) -> Code {
    if !removes_code_folder(view, snapshot) {
        if snapshot.parked.holder_of(&view.project.folder).is_some() {
            return Code::Shared;
        }
        return Code::Kept;
    }
    match view.code_removal {
        Some(CodeRemoval::Refused(_)) => Code::Permanent,
        _ => Code::RecycleBin,
    }
}

/// Returns whether deleting has to stop the project first.
///
/// * `view` - the project.
fn is_running(view: &ProjectView) -> bool {
    matches!(
        view.status,
        ProjectStatus::Running | ProjectStatus::Starting | ProjectStatus::Stopping
    )
}

/// Draws the text, the Deleted and Kept boxes and, for a permanent delete, the confirmation
/// field.
///
/// * `ui` - the dialog body.
/// * `view` - the project.
/// * `snapshot` - for the folders and the linked instances.
/// * `running` - whether the project is stopped first.
/// * `code` - what happens to the code folder.
/// * `typed` - the confirmation field's text.
fn body(
    ui: &mut Ui,
    view: &ProjectView,
    snapshot: &Snapshot,
    running: bool,
    code: Code,
    typed: &mut String,
) {
    let theme = theme();
    let name = view.name();
    let full_path = view.project.folder.display().to_string();
    let parked = snapshot
        .parked
        .holder_of(&view.project.folder)
        .map(|folder| folder.display().to_string())
        .unwrap_or_default();
    if code == Code::Permanent {
        refused_box(ui, view);
        ui.add_space(14.0);
    }
    let mut intro: Vec<(&str, Part)> = match code {
        Code::Kept => vec![
            ("This removes ", Part::Plain),
            (name, Part::Bold),
            (" from PenDevo. Its code folder ", Part::Plain),
            (full_path.as_str(), Part::Code),
            (
                " is not in a parked folder, so it stays where it is.",
                Part::Plain,
            ),
        ],
        Code::Shared => vec![
            ("This removes ", Part::Plain),
            (name, Part::Bold),
            (" from PenDevo. Its code folder ", Part::Plain),
            (full_path.as_str(), Part::Code),
            (
                " is used by another project too, so it stays where it is.",
                Part::Plain,
            ),
        ],
        Code::RecycleBin => vec![
            ("The project ", Part::Plain),
            (name, Part::Bold),
            (" is its folder in the parked folder ", Part::Plain),
            (parked.as_str(), Part::Code),
            (
                ", so deleting it moves the code folder to the Recycle Bin. Restore the folder \
                 from there and PenDevo picks it up again as a project.",
                Part::Plain,
            ),
        ],
        Code::Permanent => vec![
            ("Delete permanently removes the code folder ", Part::Plain),
            (full_path.as_str(), Part::Code),
            (" for good. It cannot be restored.", Part::Plain),
        ],
    };
    if running {
        intro.push((" It is running, so it is stopped first.", Part::Plain));
    }
    dialogs::paragraph(ui, &intro, 13.0, theme.ink, theme.ink);
    ui.add_space(14.0);

    let column = (ui.available_width() - 12.0) / 2.0;
    let etc = format!("Generated config in etc\\{name}");
    let logs = format!("Logs in logs\\{name}");
    let folder = shown_folder(view, snapshot);
    let mut deleted_lines = Vec::new();
    match code {
        Code::RecycleBin => deleted_lines.push(vec![
            ("Code folder ", Part::Plain),
            (folder.as_str(), Part::Code),
            (", to the Recycle Bin", Part::Plain),
        ]),
        Code::Permanent => deleted_lines.push(vec![
            ("Code folder ", Part::Plain),
            (folder.as_str(), Part::Code),
            (", for good", Part::Plain),
        ]),
        Code::Kept | Code::Shared => {}
    }
    deleted_lines.push(vec![(
        "Project settings and on start commands",
        Part::Plain,
    )]);
    deleted_lines.push(vec![
        ("Proxy route ", Part::Plain),
        (view.project.domain.as_str(), Part::Code),
    ]);
    deleted_lines.push(vec![(etc.as_str(), Part::Plain)]);
    deleted_lines.push(vec![(logs.as_str(), Part::Plain)]);

    let linked = linked_labels(view, snapshot);
    let linked_text = linked.join(", ");
    let mut kept_lines = Vec::new();
    match code {
        Code::Kept | Code::Shared => {
            kept_lines.push(vec![
                ("Code folder ", Part::Plain),
                (folder.as_str(), Part::Code),
            ]);
            kept_lines.push(vec![(
                "All databases (manage them in Databases)",
                Part::Plain,
            )]);
        }
        Code::RecycleBin | Code::Permanent => {
            if linked.is_empty() {
                kept_lines.push(vec![(
                    "All databases (manage them in Databases)",
                    Part::Plain,
                )]);
            } else {
                kept_lines.push(vec![
                    ("All databases, also the linked ", Part::Plain),
                    (linked_text.as_str(), Part::Bold),
                    (" (manage them in Databases)", Part::Plain),
                ]);
            }
        }
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(12.0, 0.0);
        let boxes_top = ui.cursor().top();
        let deleted = list_box(
            ui,
            column,
            "Deleted",
            theme.error_box,
            theme.error_text,
            &deleted_lines,
            None,
        );
        let height = deleted - boxes_top;
        list_box(
            ui,
            column,
            "Kept",
            theme.ok_tint,
            theme.ok,
            &kept_lines,
            Some(height),
        );
    });
    if code == Code::Permanent {
        ui.add_space(14.0);
        dialogs::label(ui, &format!("Type {name} to confirm"));
        let width = ui.available_width();
        dialogs::input(ui, "Project name to confirm", typed, width, true, "");
    }
}

/// Draws the amber box of 1.6c: the Recycle Bin refused the code folder, why, and that
/// nothing was deleted.
///
/// * `ui` - the dialog body.
/// * `view` - the project, with the core's reason.
fn refused_box(ui: &mut Ui, view: &ProjectView) {
    let theme = theme();
    let reason = match &view.code_removal {
        Some(CodeRemoval::Refused(reason)) => sentence(reason),
        _ => String::new(),
    };
    let rest = format!(" {reason} Nothing was deleted.");
    pen::warn_box(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            pen::text(ui, icon::WARNING, theme.body(14.0), theme.warn_text);
            dialogs::paragraph(
                ui,
                &[
                    ("The Recycle Bin refused the code folder.", Part::Bold),
                    (rest.as_str(), Part::Plain),
                ],
                12.0,
                theme.warn_text,
                theme.warn_text,
            );
        });
    });
}

/// Returns the core's reason as a sentence: the first letter in capitals and a full stop.
///
/// * `reason` - the reason, such as "the Recycle Bin cannot take it (…)".
fn sentence(reason: &str) -> String {
    let reason = reason.trim();
    let mut characters = reason.chars();
    let mut text = match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    };
    if !text.is_empty() && !text.ends_with('.') {
        text.push('.');
    }
    text
}

/// Returns the instances the project starts with as the Databases list names them, such as
/// "MySQL 8.4".
///
/// * `view` - the project.
/// * `snapshot` - the instances and installed builds.
fn linked_labels(view: &ProjectView, snapshot: &Snapshot) -> Vec<String> {
    view.project
        .start_with
        .iter()
        .map(|name| {
            snapshot
                .instances
                .iter()
                .find(|instance| instance.instance.name == *name)
                .map_or_else(
                    || name.clone(),
                    |instance| format::instance_label(&instance.instance, &snapshot.components),
                )
        })
        .collect()
}

/// Draws a tinted box with a bold title and one line per item.
///
/// * `ui` - the row of boxes.
/// * `width` - the box's width.
/// * `title` - the bold first line.
/// * `fill` - the tint.
/// * `color` - the text colour.
/// * `lines` - the items, each made of parts.
/// * `min_height` - the height of the box beside it, so both are as tall.
///
/// Returns the bottom of the box.
fn list_box(
    ui: &mut Ui,
    width: f32,
    title: &str,
    fill: egui::Color32,
    color: egui::Color32,
    lines: &[Vec<(&str, Part)>],
    min_height: Option<f32>,
) -> f32 {
    let response = egui::Frame::new()
        .fill(fill)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            if let Some(height) = min_height {
                ui.set_min_height(height - 20.0);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                dialogs::paragraph(ui, &[(title, Part::Bold)], 12.0, color, color);
                for line in lines {
                    dialogs::paragraph(ui, line, 12.0, color, color);
                }
            });
        });
    response.response.rect.bottom()
}

/// Returns the code folder as the dialog shows it: relative to the PenDevo folder when it is
/// inside it (`www\\joomla-demo`), otherwise the full path.
///
/// * `view` - the project.
/// * `snapshot` - for the PenDevo folder.
fn shown_folder(view: &ProjectView, snapshot: &Snapshot) -> String {
    let folder = &view.project.folder;
    match folder.strip_prefix(&snapshot.folders.root) {
        Ok(relative) if !relative.as_os_str().is_empty() => relative.display().to_string(),
        _ => folder.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_reads_as_a_sentence() {
        assert_eq!(
            sentence("D:\\ is on a network drive, which has no Recycle Bin"),
            "D:\\ is on a network drive, which has no Recycle Bin."
        );
        assert_eq!(
            sentence("the Recycle Bin cannot take it (too large)."),
            "The Recycle Bin cannot take it (too large)."
        );
        assert_eq!(sentence(""), "");
    }
}
