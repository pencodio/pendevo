// 1.6: Delete project.

//! Delete project (spec: 1.6): what is deleted, what is kept, and the name typed to confirm.

use eframe::egui::{self, Margin, Rect, Ui, Vec2};
use pendevo_core::api::{
    CodeRemoval, Command, CoreHandle, ProjectStatus, ProjectView, Snapshot,
    delete_removes_code_folder,
};
use pendevo_core::project::ProjectId;

use crate::app::{Page, UiState};
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 520.0;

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
        // The project is gone (deleted elsewhere): nothing to ask.
        dialogs::close(state);
        return;
    };
    let name = view.name().to_owned();
    let running = is_running(view);
    let code = code_folder(view, snapshot);
    let mut typed = std::mem::take(&mut state.dialogs.delete_typed);
    let mut delete = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "delete-project",
        "Delete project",
        WIDTH,
        &mut typed,
        |ui, typed| body(ui, view, snapshot, running, code, typed),
        |ui, typed| {
            let label = if running {
                "Stop and delete"
            } else {
                "Delete project"
            };
            let confirmed = typed.trim() == name;
            let button = PenButton::new(label)
                .kind(ButtonKind::Danger)
                .enabled(confirmed && !view.busy);
            if ui.add(button).clicked() {
                delete = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    state.dialogs.delete_typed = typed;
    if delete {
        core.send(Command::DeleteProject {
            name: id.clone(),
            permanent: code == Code::Permanent,
            done: None,
        });
        if matches!(&state.page, Page::Project(open, _) if open == id) {
            state.navigate(Page::Projects);
        }
    }
    if delete || cancel || closed {
        dialogs::close(state);
    }
}

/// What Delete does with the code folder (roadmap 39.6). The dialog that shows it as designed
/// comes in 39.4; until then the boxes only say where the folder goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    /// Kept: the project is not in a parked folder.
    Kept,
    /// Moved to the Recycle Bin: the project is in a parked folder.
    RecycleBin,
    /// Deleted for good: the Recycle Bin refused it at the last Delete.
    Permanent,
}

/// Returns what Delete does with a project's code folder.
///
/// * `view` - the project.
/// * `snapshot` - for the parked folders and the other projects.
fn code_folder(view: &ProjectView, snapshot: &Snapshot) -> Code {
    let others = snapshot
        .projects
        .iter()
        .filter(|other| other.project.name != view.project.name)
        .map(|other| other.project.folder.as_path());
    if !delete_removes_code_folder(&snapshot.parked, &view.project.folder, others) {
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

/// Draws the text, the Deleted and Kept boxes and the confirmation field.
///
/// * `ui` - the dialog body.
/// * `view` - the project.
/// * `snapshot` - for the folders.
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
    let mut intro = vec![
        ("This removes ", Part::Plain),
        (name, Part::Bold),
        (" from PenDevo.", Part::Plain),
    ];
    if running {
        intro.push((" It is running, so it is stopped first.", Part::Plain));
    }
    dialogs::paragraph(ui, &intro, 13.0, theme.ink, theme.ink);
    ui.add_space(14.0);

    let column = (ui.available_width() - 12.0) / 2.0;
    let etc = format!("Generated config in etc\\{name}");
    let logs = format!("Logs in logs\\{name}");
    let folder = shown_folder(view, snapshot);
    let code_line = vec![("Code folder ", Part::Plain), (folder.as_str(), Part::Code)];
    let mut deleted_lines = vec![
        vec![("Project settings and on start commands", Part::Plain)],
        vec![
            ("Proxy route ", Part::Plain),
            (view.project.domain.as_str(), Part::Code),
        ],
        vec![(etc.as_str(), Part::Plain)],
        vec![(logs.as_str(), Part::Plain)],
    ];
    let mut kept_lines = Vec::new();
    match code {
        Code::Kept => kept_lines.push(code_line),
        Code::RecycleBin => {
            let mut line = code_line;
            line.push((" (to the Recycle Bin)", Part::Plain));
            deleted_lines.push(line);
        }
        Code::Permanent => {
            let mut line = code_line;
            line.push((" for good (the Recycle Bin cannot take it)", Part::Plain));
            deleted_lines.push(line);
        }
    }
    kept_lines.push(vec![(
        "All databases (manage them in Databases)",
        Part::Plain,
    )]);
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
    ui.add_space(14.0);
    dialogs::label(ui, &format!("Type {name} to confirm"));
    let width = ui.available_width();
    dialogs::input(ui, "Project name to confirm", typed, width, true, "");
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
