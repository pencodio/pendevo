// 4.3: Renew the PenDevo CA, the confirmation from Settings › Web and domains › Local HTTPS.

//! Renew the PenDevo CA (design updates AX): says that Windows asks twice and that running
//! projects calling other projects over HTTPS need a restart, then sends
//! [`Command::RenewHttps`]. The renewal runs like Set up HTTPS and ends with a toast.

use eframe::egui::{self, Rect};
use pendevo_core::api::{Command, CoreHandle, Snapshot};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 480.0;

/// Draws the confirmation.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the HTTPS state.
/// * `core` - for sending Renew.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let can_renew = snapshot.https.is_on() && !snapshot.https.busy;
    let mut renew = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "renew-https",
        "Renew the PenDevo CA",
        WIDTH,
        &mut (),
        |ui, _| {
            dialogs::paragraph(
                ui,
                &[(
                    "Windows will ask twice: to add the new certificate and to remove the old one. Running projects that call other projects over HTTPS need a restart.",
                    Part::Plain,
                )],
                13.0,
                theme.ink,
                theme.ink,
            );
            ui.add_space(12.0);
            pen::wrapped(
                ui,
                "Project certificates are made again with the new CA. If you answer No, the old CA keeps working.",
                theme.body(12.0),
                theme.muted,
            );
        },
        |ui, _| {
            let button = PenButton::new("Renew")
                .kind(ButtonKind::Primary)
                .enabled(can_renew);
            if ui.add(button).clicked() {
                renew = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if renew {
        core.send(Command::RenewHttps);
    }
    if renew || cancel || closed {
        dialogs::close(state);
    }
}
