// The Quit PenDevo question when projects or services still run (no design screen).

//! Asked when the window is closed while projects or services other than the Web proxy run.
//! Stop all and quit stops them (MySQL gracefully) and then closes PenDevo; Cancel keeps
//! everything running and the window open. With nothing running PenDevo closes at once.

use eframe::egui::{self, Rect};
use pendevo_core::api::{ProjectStatus, Snapshot};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pen::{ButtonKind, PenButton};
use crate::ui::theme::theme;

/// The height the dialog needs around the list: title, text, buttons and margins.
const LIST_ROOM: f32 = 260.0;
/// The list always shows at least this much, about four lines.
const LIST_MIN_HEIGHT: f32 = 80.0;
/// A taller list scrolls.
const LIST_MAX_HEIGHT: f32 = 240.0;

/// What the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Stop everything and close PenDevo.
    Quit,
    /// Keep PenDevo open.
    Stay,
}

/// Returns what closing PenDevo would stop: running projects first, then database
/// instances and Mailpit. The Web proxy is left out: it stops with PenDevo without asking.
///
/// * `snapshot` - the latest snapshot.
///
/// Returns one line per project or service, for example "shop-api" or "MySQL 8.4 · :3307".
pub fn running_items(snapshot: &Snapshot) -> Vec<String> {
    let mut items = Vec::new();
    for view in &snapshot.projects {
        let runs = matches!(
            view.status,
            ProjectStatus::Starting | ProjectStatus::Running | ProjectStatus::Stopping
        );
        if runs {
            items.push(view.project.name.to_string());
        }
    }
    for view in &snapshot.instances {
        if view.state.is_up() {
            items.push(format!(
                "{} · :{}",
                format::instance_label(&view.instance, &snapshot.components),
                view.instance.port.0
            ));
        }
    }
    if snapshot.mailpit.state.is_up() {
        items.push("Mailpit".to_owned());
    }
    items
}

/// Draws the question.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the latest snapshot with what still runs.
///
/// Returns the answer once the user gave one; closing the dialog counts as Stay.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
) -> Option<Answer> {
    let theme = theme();
    let items = running_items(snapshot);
    if items.is_empty() {
        // Everything stopped while the question was open: nothing is left to ask about.
        dialogs::close(state);
        return Some(Answer::Quit);
    }
    let mut answer = None;
    let closed = dialogs::frame(
        ctx,
        page,
        "confirm-quit",
        "Quit PenDevo?",
        500.0,
        &mut (),
        |ui, _| {
            dialogs::paragraph(
                ui,
                &[(
                    "These are still running. Quitting stops them first; MySQL may take a few \
                     seconds to shut down.",
                    Part::Plain,
                )],
                13.0,
                theme.ink,
                theme.ink,
            );
            ui.add_space(8.0);
            // A long list scrolls, so the dialog and its buttons stay inside the window.
            let list_height = (page.height() - LIST_ROOM).clamp(LIST_MIN_HEIGHT, LIST_MAX_HEIGHT);
            egui::ScrollArea::vertical()
                .id_salt("confirm-quit-list")
                .max_height(list_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for item in &items {
                        dialogs::paragraph(
                            ui,
                            &[(item.as_str(), Part::Bold)],
                            13.0,
                            theme.ink2,
                            theme.ink,
                        );
                    }
                });
        },
        |ui, _| {
            if ui
                .add(PenButton::new("Stop all and quit").kind(ButtonKind::Danger))
                .clicked()
            {
                answer = Some(Answer::Quit);
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                answer = Some(Answer::Stay);
            }
        },
    );
    if closed && answer.is_none() {
        answer = Some(Answer::Stay);
    }
    if answer.is_some() {
        dialogs::close(state);
    }
    answer
}
