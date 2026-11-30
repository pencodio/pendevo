// The Stop… question for a process started from a terminal (no design screen).

//! Stop… for a project served by a process started from a terminal (spec: "Stop… for a
//! terminal process"): asks first, then stops that process and its children, never the
//! shell above it.

use eframe::egui::{self, Rect};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::project::ProjectId;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Draws the question.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the latest snapshot.
/// * `core` - for sending the stop.
/// * `id` - the project.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    id: &ProjectId,
) {
    let theme = theme();
    let process = snapshot
        .projects
        .iter()
        .find(|view| &view.project.name == id)
        .and_then(|view| view.terminal_process.clone());
    let Some(process) = process else {
        // The process ended on its own.
        dialogs::close(state);
        return;
    };
    let mut stop = false;
    let mut cancel = false;
    let question = format!("Stop {} (PID {})?", process.image, process.pid);
    let closed = dialogs::frame(
        ctx,
        page,
        "stop-external",
        "Stop process",
        460.0,
        &mut (),
        |ui, _| {
            dialogs::paragraph(
                ui,
                &[
                    (question.as_str(), Part::Bold),
                    (
                        " It was started from a terminal. The terminal stays open.",
                        Part::Plain,
                    ),
                ],
                13.0,
                theme.ink,
                theme.ink,
            );
        },
        |ui, _| {
            if ui
                .add(PenButton::new("Stop").kind(ButtonKind::Danger))
                .clicked()
            {
                stop = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if stop {
        core.send(Command::StopTerminalProcess {
            project: id.clone(),
            pid: process.pid,
        });
    }
    if stop || cancel || closed {
        dialogs::close(state);
    }
}
