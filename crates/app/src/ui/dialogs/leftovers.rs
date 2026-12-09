// The Re-attach or Stop question for services left from the last session (no design screen).

//! Services left running by the last session (spec: "Crash safety and orphan recovery"):
//! shown at launch, before anything starts with PenDevo. Re-attach supervises them again,
//! Stop ends them (MySQL gracefully). The dialog stays until the user chose.

use eframe::egui::{self, Rect};
use pendevo_core::api::{Command, CoreHandle, Snapshot};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Draws the question.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the latest snapshot with the services left running.
/// * `core` - for sending the choice.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    if snapshot.leftovers.is_empty() {
        dialogs::close(state);
        return;
    }
    let mut choice = None;
    let closed = dialogs::frame(
        ctx,
        page,
        "leftovers",
        "Services still running",
        500.0,
        &mut (),
        |ui, _| {
            dialogs::paragraph(
                ui,
                &[(
                    "These services were left running by the previous PenDevo session. \
                     Re-attach keeps them running under PenDevo; Stop ends them.",
                    Part::Plain,
                )],
                13.0,
                theme.ink,
                theme.ink,
            );
            ui.add_space(8.0);
            for leftover in &snapshot.leftovers {
                let pid = format!(" · PID {}", leftover.pid);
                dialogs::paragraph(
                    ui,
                    &[
                        (leftover.label.as_str(), Part::Bold),
                        (pid.as_str(), Part::Plain),
                    ],
                    13.0,
                    theme.ink2,
                    theme.ink,
                );
            }
        },
        |ui, _| {
            if ui
                .add(PenButton::new("Re-attach").kind(ButtonKind::Primary))
                .clicked()
            {
                choice = Some(Command::ReattachLeftovers);
            }
            if ui
                .add(PenButton::new("Stop").kind(ButtonKind::DangerOutline))
                .clicked()
            {
                choice = Some(Command::StopLeftovers);
            }
        },
    );
    // Closing keeps the services running, so it counts as Re-attach: what starts with
    // PenDevo waits for a choice.
    if closed && choice.is_none() {
        choice = Some(Command::ReattachLeftovers);
    }
    if let Some(command) = choice {
        core.send(command);
        state.leftovers_answered = true;
        dialogs::close(state);
    }
}
