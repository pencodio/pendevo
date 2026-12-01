// No design screen: the "Stopping services" view shown while the window closes.

//! The view drawn instead of every page after the user closes the window (spec: UI rules 9):
//! the core stops projects, the proxy, Mailpit, Redis and MySQL; the window closes when the
//! snapshot says everything has stopped.

use eframe::egui::{self, Align, Layout, Margin, Ui, Vec2};
use pendevo_core::api::Snapshot;

use crate::ui::pen;
use crate::ui::theme::theme;

/// The card's height without the "Waiting for" list.
const CARD_HEIGHT_WITHOUT_LIST: f32 = 115.0;
/// The card's height around the list: title, text, "Waiting for" and margins.
const CARD_HEIGHT_WITH_LIST: f32 = 175.0;
/// One line of the list.
const ROW_HEIGHT: f32 = 30.0;
/// The space kept above and below the card.
const CARD_SPACE: f32 = 24.0;
/// The list always shows at least this much, about two lines.
const LIST_MIN_HEIGHT: f32 = 60.0;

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
            let window_height = ui.available_height();
            // The card is centred; a long list scrolls so the card stays inside the window.
            let (list_height, card_height) = if waiting.is_empty() {
                (0.0, CARD_HEIGHT_WITHOUT_LIST)
            } else {
                let room = (window_height - 2.0 * CARD_SPACE - CARD_HEIGHT_WITH_LIST)
                    .max(LIST_MIN_HEIGHT);
                let list = (waiting.len() as f32 * ROW_HEIGHT).min(room);
                (list, CARD_HEIGHT_WITH_LIST + list)
            };
            let top = ((window_height - card_height) / 2.0).max(CARD_SPACE);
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
                            // A long list scrolls, so the card stays inside the window.
                            egui::ScrollArea::vertical()
                                .id_salt("closing-list")
                                .max_height(list_height)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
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
                                });
                        }
                    });
                });
            });
        });
}
