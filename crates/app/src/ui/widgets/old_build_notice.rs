// 1.1q: the line at the top of Projects when PenDevo is over six months old.

//! The old build notice (roadmap 36.4, design updates AY): one line asking to check for
//! updates once the running PenDevo is more than six months past its release day, while no
//! newer release is known and no check found it to be the newest in the last 30 days. Nothing is
//! downloaded by itself; Check for updates runs the usual check and opens Settings › General
//! at its Updates group.

use eframe::egui::{self, Margin, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::update::age::{self, BuildAge};

use crate::app::{Page, UiState};
use crate::ui::format;
use crate::ui::pages::settings::SettingsTab;
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Returns whether the notice shows now: the build is old, there may be something to update
/// to, it was not hidden until the next start, and Hide for 30 days is not in force.
///
/// * `state` - the UI state, with the hide until the next start.
/// * `snapshot` - the release day, what the update check found and the hide for 30 days.
pub fn visible(state: &UiState, snapshot: &Snapshot) -> bool {
    let update = &snapshot.update;
    !state.old_notice_hidden
        && age::notice_shown(
            update.release_date.as_deref(),
            update.old_notice_hidden_until_ms,
            age::CheckKnowledge {
                newer_known: update.available.is_some(),
                up_to_date_checked_ms: update.up_to_date_checked_ms,
            },
            format::now_ms(),
        )
}

/// Draws the notice when [`visible`] says so, with the space under it.
///
/// * `ui` - the Projects page, full width.
/// * `state` - the UI state; the buttons change it.
/// * `snapshot` - the release day.
/// * `core` - for Check for updates and Hide for 30 days.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    if !visible(state, snapshot) {
        return;
    }
    let Some(build) = BuildAge::at(snapshot.update.release_date.as_deref(), format::now_ms())
    else {
        return;
    };
    let theme = theme();
    pen::warn_box(Margin {
        left: 14,
        right: 8,
        top: 6,
        bottom: 6,
    })
    .show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                let close = ui.add(
                    egui::Button::new(
                        egui::RichText::new(icon::X)
                            .font(theme.body(13.0))
                            .color(theme.warn_text),
                    )
                    .frame(false)
                    .min_size(Vec2::new(22.0, 22.0)),
                );
                let close = close.accessible_name("Hide until PenDevo starts again");
                if close
                    .on_hover_text("Hide until PenDevo starts again")
                    .clicked()
                {
                    state.old_notice_hidden = true;
                }
                ui.add_space(2.0);
                if pen::link(ui, "Hide for 30 days", 12.0).clicked() {
                    core.send(Command::HideOldBuildNotice);
                }
                ui.add_space(4.0);
                let check = PenButton::new("Check for updates").size(ButtonSize::Small);
                if ui.add(check).clicked() {
                    core.send(Command::CheckForUpdates);
                    state.navigate(Page::Settings);
                    state.settings.tab = SettingsTab::General;
                    state.settings.reveal_updates = true;
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                pen::text(ui, icon::CLOCK_COUNTDOWN, theme.body(15.0), theme.warn_text);
                pen::wrapped(ui, build.notice(), theme.body(12.0), theme.warn_text);
            },
        );
    });
    ui.add_space(10.0);
}
