// 4.1: Settings, the confirmation of a new domain suffix (milestone 10, no design screen).

//! Change the domain suffix: lists the project domains and aliases that move to the new
//! suffix before Settings are saved (spec: "Custom domain suffix").

use eframe::egui::{self, Margin, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::domains::{DEFAULT_SUFFIX, project_with_suffix};
use pendevo_core::settings::Settings;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 520.0;

/// Draws the confirmation.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state; the Settings draft is dropped after the save.
/// * `snapshot` - the projects and the saved suffix.
/// * `core` - for sending the save.
/// * `settings` - the settings to save, with the new suffix.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    settings: &Settings,
) {
    let old = snapshot.settings.proxy.domain_suffix.clone();
    let new = settings.proxy.domain_suffix.clone();
    let moves = renames(snapshot, &old, &new);
    let mut confirm = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "change-suffix",
        "Change the domain suffix",
        WIDTH,
        &mut (),
        |ui, _| body(ui, &old, &new, &moves),
        |ui, _| {
            let button = PenButton::new("Change suffix").kind(ButtonKind::Primary);
            if ui.add(button).clicked() {
                confirm = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if confirm {
        core.send(Command::SaveSettings(Box::new(settings.clone())));
        state.settings.form = None;
    }
    if confirm || cancel || closed {
        dialogs::close(state);
    }
}

/// Returns each name that changes, as "old → new" pairs.
///
/// * `snapshot` - the projects.
/// * `old` - the saved suffix.
/// * `new` - the new suffix.
pub fn renames(snapshot: &Snapshot, old: &str, new: &str) -> Vec<(String, String)> {
    let mut list = Vec::new();
    for view in &snapshot.projects {
        let Some(moved) = project_with_suffix(&view.project, old, new) else {
            continue;
        };
        if moved.domain != view.project.domain {
            list.push((view.project.domain.clone(), moved.domain.clone()));
        }
        for (before, after) in view.project.aliases.iter().zip(moved.aliases.iter()) {
            if before != after {
                list.push((before.clone(), after.clone()));
            }
        }
    }
    list
}

/// Draws the explanation and the list of renamed names.
///
/// * `ui` - the dialog body.
/// * `old` - the saved suffix.
/// * `new` - the new suffix.
/// * `moves` - the renamed names.
fn body(ui: &mut Ui, old: &str, new: &str, moves: &[(String, String)]) {
    let theme = theme();
    let old_ending = format!(".{old}");
    let new_ending = format!(".{new}");
    dialogs::paragraph(
        ui,
        &[
            ("Project domains move from ", Part::Plain),
            (old_ending.as_str(), Part::Code),
            (" to ", Part::Plain),
            (new_ending.as_str(), Part::Code),
            (
                ". Running projects keep running; the proxy reloads its routes, and the .localhost names keep working.",
                Part::Plain,
            ),
        ],
        13.0,
        theme.ink,
        theme.ink,
    );
    ui.add_space(12.0);
    let lines: Vec<String> = if moves.is_empty() {
        vec![format!("No project uses {old_ending} names.")]
    } else {
        moves
            .iter()
            .map(|(before, after)| format!("{before}  →  {after}"))
            .collect()
    };
    egui::Frame::new()
        .fill(theme.paper)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for line in &lines {
                    dialogs::paragraph(
                        ui,
                        &[(line.as_str(), Part::Code)],
                        12.0,
                        theme.ink,
                        theme.ink,
                    );
                }
            });
        });
    if new != DEFAULT_SUFFIX {
        ui.add_space(12.0);
        dialogs::paragraph(
            ui,
            &[
                ("Browsers find ", Part::Plain),
                (new_ending.as_str(), Part::Code),
                (
                    " names once Windows' DNS rule is set up: Settings › Web proxy › Set up (one Windows prompt).",
                    Part::Plain,
                ),
            ],
            12.0,
            theme.ink2,
            theme.ink2,
        );
    }
}
