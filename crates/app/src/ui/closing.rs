// No design screen: the "Stopping services" view shown while the window closes (design
// updates X).

//! The view drawn instead of every page after the user closes the window (spec: UI rules 9):
//! the core cancels the running tasks, waits for their clean-up, then stops projects, the
//! proxy, Mailpit, Redis and MySQL; the window closes when the snapshot says everything has
//! stopped. After [`LIMIT`] the view offers Close anyway.

use std::time::Duration;

use eframe::egui::{self, Align, Layout, Margin, Ui, Vec2};
use pendevo_core::api::{Closing, Snapshot, TaskKind, TaskState};

use crate::ui::format;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// How long the view waits before it offers Close anyway: room for a data folder creation on
/// a hard disk (75 s seen) followed by a clean stop of MySQL (20 s) or PostgreSQL (30 s).
pub const LIMIT: Duration = Duration::from_secs(120);

/// The text above Close anyway once [`LIMIT`] has passed.
const LIMIT_TEXT: &str = "This takes longer than 2 minutes. Close anyway ends what is left at once: a database checks its files on its next start, and a data folder that was being made is made again.";
/// The space above the limit text and above the button, and the button's height.
const LIMIT_SPACING: f32 = 12.0;
const BUTTON_HEIGHT: f32 = 28.0;

/// The card's height without the "Waiting for" list.
const CARD_HEIGHT_WITHOUT_LIST: f32 = 115.0;
/// The card's height around the list: title, text, "Waiting for" and margins.
const CARD_HEIGHT_WITH_LIST: f32 = 175.0;
/// One line of the list.
const ROW_HEIGHT: f32 = 30.0;
/// The extra space between two rows, so a row with one line keeps its usual height.
const ROW_GAP: f32 = 6.0;
/// The dot and the space before a line's text.
const TEXT_INDENT: f32 = 15.0;
/// The space kept above and below the card.
const CARD_SPACE: f32 = 24.0;
/// The list always shows at least this much, about two lines.
const LIST_MIN_HEIGHT: f32 = 60.0;

/// Returns the line of one item the closing waits for: its name (a database instance with
/// its build folder in brackets), and for an instance that still comes up, what the closing
/// waits for.
///
/// * `snapshot` - names the instances' builds.
/// * `closing` - the closing.
/// * `name` - the item.
fn item_line(snapshot: &Snapshot, closing: &Closing, name: &str) -> String {
    let label = snapshot.instance_label(name);
    let Some(item) = closing.still_starting.iter().find(|item| item.name == name) else {
        return label;
    };
    if item.initializing {
        format!(
            "{label}: creating its data folder, this can take a minute on a hard disk; it is stopped right after."
        )
    } else {
        format!("{label}: waiting for it to finish starting…")
    }
}

/// Returns the line of a task the closing cancelled and waits for:
/// "Installing MySQL 8.4.13: cancelling…".
///
/// * `kind` - the task.
fn task_line(kind: &TaskKind) -> String {
    let title = format::task_title(kind);
    match kind {
        TaskKind::CreateProject { .. } => format!("{title}: cancelling and removing its files…"),
        _ => format!("{title}: cancelling…"),
    }
}

/// Draws the "Stopping services" card in the middle of the window.
///
/// * `ui` - the whole window.
/// * `snapshot` - the core's latest snapshot.
/// * `limit_reached` - [`LIMIT`] has passed: the card offers Close anyway.
///
/// Returns whether Close anyway was clicked.
pub fn show(ui: &mut Ui, snapshot: &Snapshot, limit_reached: bool) -> bool {
    let theme = theme();
    let closing = snapshot.closing.clone().unwrap_or_default();
    let mut close_anyway = false;
    // The running tasks come first: they are cancelled before anything stops. A database
    // instance that still starts has the blue dot of a starting project; the others are
    // stopping (amber).
    let mut waiting: Vec<(String, egui::Color32)> = Vec::new();
    if !closing.done {
        for task in &snapshot.tasks {
            if task.state == TaskState::Running {
                waiting.push((task_line(&task.kind), theme.warn));
            }
        }
        if let Some(line) = crate::ui::dialogs::confirm_quit::https_line(snapshot) {
            waiting.push((line, theme.warn));
        }
        if let Some(line) = crate::ui::dialogs::confirm_quit::cloudflare_line(snapshot) {
            waiting.push((line, theme.warn));
        }
    }
    for name in &closing.waiting_for {
        let starting = closing.still_starting.iter().any(|item| &item.name == name);
        let color = if starting { theme.primary } else { theme.warn };
        waiting.push((item_line(snapshot, &closing, name), color));
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme.paper))
        .show(ui, |ui| {
            let card_width = 420.0;
            let window_height = ui.available_height();
            // A long line (an instance with its build folder and what the closing waits
            // for) wraps; its row grows by the extra lines.
            let text_width = card_width - 48.0 - TEXT_INDENT;
            let line_height = ui
                .painter()
                .layout_no_wrap("x".to_owned(), theme.body(13.0), theme.ink)
                .size()
                .y;
            let rows_height: f32 = waiting
                .iter()
                .map(|(line, _)| {
                    let wrapped = ui
                        .painter()
                        .layout(line.clone(), theme.body(13.0), theme.ink, text_width)
                        .size()
                        .y;
                    ROW_HEIGHT + (wrapped - line_height).max(0.0)
                })
                .sum();
            // Once the limit has passed, the text and Close anyway go under the list.
            let limit_height = if limit_reached {
                let text = ui
                    .painter()
                    .layout(
                        LIMIT_TEXT.to_owned(),
                        theme.body(13.0),
                        theme.ink2,
                        card_width - 48.0,
                    )
                    .size()
                    .y;
                2.0 * LIMIT_SPACING + text + BUTTON_HEIGHT
            } else {
                0.0
            };
            // The card is centred; a long list scrolls so the card stays inside the window.
            let (list_height, card_height) = if waiting.is_empty() {
                (0.0, CARD_HEIGHT_WITHOUT_LIST + limit_height)
            } else {
                let room = (window_height
                    - 2.0 * CARD_SPACE
                    - CARD_HEIGHT_WITH_LIST
                    - limit_height)
                    .max(LIST_MIN_HEIGHT);
                let list = rows_height.min(room);
                (list, CARD_HEIGHT_WITH_LIST + list + limit_height)
            };
            let top = ((window_height - card_height) / 2.0).max(CARD_SPACE);
            ui.add_space(top);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                pen::card(Margin::symmetric(24, 20)).show(ui, |ui| {
                    ui.set_width(card_width - 48.0);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            pen::spinner(ui, 16.0, theme.primary);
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
                            // The rows keep the pitch of a one-line row (ROW_HEIGHT).
                            ui.spacing_mut().item_spacing.y += ROW_GAP;
                            ui.add_space(ROW_GAP / 2.0);
                            for (name, color) in &waiting {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (dot, _) = ui.allocate_exact_size(
                                        Vec2::new(7.0, line_height),
                                        egui::Sense::hover(),
                                    );
                                    pen::paint_dot(
                                        ui.painter(),
                                        dot.center(),
                                        7.0,
                                        *color,
                                        pen::DotStyle::Filled,
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_width(text_width);
                                        pen::wrapped(
                                            ui,
                                            name.as_str(),
                                            theme.body(13.0),
                                            theme.ink,
                                        );
                                    });
                                });
                            }
                                });
                        }
                        if limit_reached {
                            ui.add_space(LIMIT_SPACING);
                            pen::wrapped(ui, LIMIT_TEXT, theme.body(13.0), theme.ink2);
                            ui.add_space(LIMIT_SPACING);
                            if ui
                                .add(PenButton::new("Close anyway").kind(ButtonKind::Danger))
                                .clicked()
                            {
                                close_anyway = true;
                            }
                        }
                    });
                });
            });
        });
    close_anyway
}
