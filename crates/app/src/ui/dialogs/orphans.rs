// Settings → Clean up orphans (no design screen).

//! Clean up orphans (spec: "Crash safety and orphan recovery"): lists every process running
//! from `<data>\bin` that no job owns and PenDevo does not supervise, and stops them all.

use eframe::egui::{self, Rect};
use pendevo_core::api::{Command, CoreHandle, Snapshot};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Draws the list and its buttons.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the latest snapshot with the search result.
/// * `core` - for sending Stop all.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let found = snapshot.orphans.clone().unwrap_or_default();
    let mut stop = false;
    let mut close = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "orphans",
        "Clean up orphans",
        500.0,
        &mut (),
        |ui, _| {
            let intro = if snapshot.orphans.is_none() {
                "Looking for processes…"
            } else if found.is_empty() {
                "No orphan processes: every program from PenDevo's bin folder that runs \
                 belongs to PenDevo or a terminal."
            } else {
                "These programs from PenDevo's bin folder run outside PenDevo and outside \
                 any terminal. Stop all ends them and the processes below them."
            };
            dialogs::paragraph(ui, &[(intro, Part::Plain)], 13.0, theme.ink, theme.ink);
            if !found.is_empty() {
                ui.add_space(8.0);
            }
            for orphan in &found {
                let pid = format!(" · PID {}", orphan.pid);
                let program = format!("{}", orphan.program.display());
                dialogs::paragraph(
                    ui,
                    &[
                        (orphan.label.as_str(), Part::Bold),
                        (pid.as_str(), Part::Plain),
                    ],
                    13.0,
                    theme.ink2,
                    theme.ink,
                );
                dialogs::paragraph(
                    ui,
                    &[(program.as_str(), Part::Plain)],
                    12.0,
                    theme.muted,
                    theme.muted,
                );
            }
        },
        |ui, _| {
            if !found.is_empty()
                && ui
                    .add(PenButton::new("Stop all").kind(ButtonKind::Danger))
                    .clicked()
            {
                stop = true;
            }
            if ui.add(PenButton::new("Close")).clicked() {
                close = true;
            }
        },
    );
    if stop {
        core.send(Command::StopOrphans);
    }
    if close || closed {
        dialogs::close(state);
    }
}
