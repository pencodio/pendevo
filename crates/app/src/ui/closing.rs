// No design screen: the "Stopping services" view shown while the window closes.

//! The view drawn instead of every page after the user closes the window (spec: UI rules 9):
//! the core stops projects, the proxy, Mailpit, Redis and MySQL; the window closes when the
//! snapshot says everything has stopped.

use eframe::egui::{self, Align, Layout, Margin, Ui, Vec2};
use pendevo_core::api::Snapshot;

use crate::ui::pen;
use crate::ui::theme::theme;

/// Draws the "Stopping services" card in the middle of the window.
///
/// * `ui` - the whole window.
/// * `snapshot` - the core's latest snapshot.
pub fn show(ui: &mut Ui, snapshot: &Snapshot) {
    let theme = theme();
    let waiting: Vec<String> = match &snapshot.closing {
        Some(closing) => closing.waiting_for.clone(),
        None => Vec::new(),
    };
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme.paper))
        .show(ui, |ui| {
            let card_width = 420.0;
            let top = (ui.available_height() / 2.0 - 90.0).max(0.0);
            ui.add_space(top);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                pen::card(Margin::symmetric(24, 20)).show(ui, |ui| {
                    ui.set_width(card_width - 48.0);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.add(
                                egui::Spinner::new()
                                    .size(16.0)
                                    .color(theme.primary),
                            );
                            pen::text(ui, "Stopping services", theme.bold(16.0), theme.ink);
                        });
                        ui.add_space(8.0);
                        pen::wrapped(
                            ui,
                            "PenDevo stops every project and service before it closes, so MySQL shuts down cleanly.",
                            theme.body(13.0),
                            theme.ink2,
                        );
                        if !waiting.is_empty() {
                            ui.add_space(12.0);
                            pen::text(ui, "Waiting for", theme.bold(12.0), theme.muted);
                            ui.add_space(4.0);
                            for name in &waiting {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (dot, _) = ui.allocate_exact_size(
                                        Vec2::new(7.0, 16.0),
                                        egui::Sense::hover(),
                                    );
                                    pen::paint_dot(
                                        ui.painter(),
                                        dot.center(),
                                        7.0,
                                        theme.warn,
                                        pen::DotStyle::Filled,
                                    );
                                    pen::text(ui, name.as_str(), theme.body(13.0), theme.ink);
                                });
                            }
                        }
                    });
                });
            });
        });
}
