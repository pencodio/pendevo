// 1.3p, 1.3pb: the "<project> needs a look" dialog.

//! The dialog of the project check (design updates BA.4 to BA.6): every problem the last
//! check found, with what was found and the hint, then the notes in grey under a thin line.
//! A project with only notes gets the title "<project> · Good to know".
//! The list scrolls past 260 points while the title bar and the footer stay. There are no fix
//! buttons; the dialog follows the checks and closes by itself when nothing is left.

use eframe::egui::{self, Align, Layout, Pos2, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::Snapshot;
use pendevo_core::project::ProjectId;
use pendevo_core::project_check::Problem;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::needs_a_look;

/// The dialog's width.
const WIDTH: f32 = 520.0;

/// The body's largest height, its padding included; a longer list scrolls.
const BODY_LIMIT: f32 = 260.0;

/// The space between two problems, and around the line above the notes.
const GAP: f32 = 12.0;

/// Draws the dialog.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the latest snapshot, with the project's problems.
/// * `id` - the project.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    id: &ProjectId,
) {
    let theme = theme();
    let Some(view) = snapshot
        .projects
        .iter()
        .find(|view| &view.project.name == id)
    else {
        dialogs::close(state);
        return;
    };
    if view.problems.is_empty() {
        // Everything was fixed while the dialog was open.
        dialogs::close(state);
        return;
    }
    let problems = needs_a_look::problems(view);
    let notes = needs_a_look::notes(view);
    let title = if problems.is_empty() {
        format!("{} · Good to know", view.name())
    } else {
        format!("{} needs a look", view.name())
    };
    let mut close_clicked = false;
    let closed = dialogs::limited_frame(
        ctx,
        page,
        "needs-a-look",
        &title,
        WIDTH,
        BODY_LIMIT,
        &mut (),
        |ui, _| {
            for (index, problem) in problems.iter().enumerate() {
                if index > 0 {
                    ui.add_space(GAP);
                }
                item(ui, problem, false);
            }
            if !problems.is_empty() && !notes.is_empty() {
                ui.add_space(GAP);
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::ZERO, theme.divider);
                ui.add_space(GAP);
            }
            for (index, note) in notes.iter().enumerate() {
                if index > 0 {
                    ui.add_space(GAP);
                }
                item(ui, note, true);
            }
        },
        |ui, _| {
            if ui.add(PenButton::new("Close")).clicked() {
                close_clicked = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                pen::text(
                    ui,
                    "PenDevo checks again when these files change.",
                    theme.body(12.0),
                    theme.muted,
                );
            });
        },
    );
    if closed || close_clicked {
        dialogs::close(state);
    }
}

/// Draws one problem or note: its icon, its line, what was found and the hint.
///
/// * `ui` - the dialog's body.
/// * `problem` - the problem or note.
/// * `note` - draw it as a note: grey, smaller line, info icon.
fn item(ui: &mut Ui, problem: &Problem, note: bool) {
    let theme = theme();
    let (line_font, line_color, detail_color) = if note {
        (theme.body(12.0), theme.muted, theme.muted)
    } else {
        (theme.body(13.0), theme.ink, theme.ink2)
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 18.0), Sense::hover());
        let center = Pos2::new(icon_rect.center().x, icon_rect.top() + 9.0);
        if note {
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                icon::INFO,
                theme.body(14.0),
                theme.muted,
            );
        } else {
            needs_a_look::paint_warn_triangle(ui.painter(), center, 14.0, theme.warn);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(ui.available_width());
            pen::wrapped(ui, problem.text.as_str(), line_font, line_color);
            if !problem.found.is_empty() {
                pen::wrapped(ui, problem.found.as_str(), theme.mono(12.0), detail_color);
            }
            if let Some(hint) = &problem.hint {
                match hint.strip_prefix("Run ") {
                    Some(command) => dialogs::paragraph(
                        ui,
                        &[("→ Run ", Part::Plain), (command, Part::Code)],
                        12.0,
                        detail_color,
                        detail_color,
                    ),
                    None => dialogs::paragraph(
                        ui,
                        &[(format!("→ {hint}").as_str(), Part::Plain)],
                        12.0,
                        detail_color,
                        detail_color,
                    ),
                };
            }
        });
    });
}
