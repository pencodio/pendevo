// 1.3d: the amber Hint box above a log.

//! The Hint box: a known problem PenDevo found in a log and what to do about it, with an
//! optional Copy button (spec: Logs tab; UI rule on hints).

use eframe::egui::{Margin, Ui};
use pendevo_core::api::Hint;

use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Draws the Hint box with its Copy button, if the hint has one.
///
/// * `ui` - where to draw.
/// * `hint` - the hint.
pub fn show(ui: &mut Ui, hint: &Hint) {
    let theme = theme();
    pen::warn_box(Margin::symmetric(12, 9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                if let Some((text, label)) = &hint.copy
                    && ui
                        .add(PenButton::new(label.as_str()).size(ButtonSize::Small))
                        .clicked()
                {
                    ui.ctx().copy_text(text.clone());
                }
            },
            |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    pen::text(ui, "Hint", theme.bold(12.0), theme.warn_text);
                    pen::wrapped(ui, hint.text.as_str(), theme.body(12.0), theme.warn_text);
                });
            },
        );
    });
}
