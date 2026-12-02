// 5.1

//! The Terminal PATH page (roadmap milestone 21): one row per group of commands, the build the
//! user's own terminals and editors get for it, and what a new terminal runs today. The page
//! only reads the snapshot and sends `SetPathSlot`, `PutPathFirst` and `RemoveFromSystemPath`.

use std::path::Path;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Pos2, Rect,
    ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, FoundCommand, PathChoice, PathSlotView, PathWinner, Snapshot,
    TerminalPathView,
};
use pendevo_core::terminal_path::PathSlot;

use crate::ui::pages::project::form;
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Width of the Commands and Build columns, and the gap between columns.
const COMMANDS_WIDTH: f32 = 200.0;
const BUILD_WIDTH: f32 = 190.0;
const COLUMN_GAP: f32 = 16.0;

/// Padding inside the table's rows.
const ROW_PADDING_X: i8 = 14;
const ROW_PADDING_Y: i8 = 7;

/// Height of the header row and of a slot row (without its box below).
const HEADER_HEIGHT: f32 = 30.0;
const ROW_HEIGHT: f32 = 56.0;

/// Height of the build dropdown.
const SELECT_HEIGHT: f32 = 30.0;

/// Why a chosen build is not what new terminals run.
enum Problem<'a> {
    /// A folder on the system PATH answers first.
    System(&'a FoundCommand),
    /// Another folder on the user's own PATH answers first.
    User(&'a FoundCommand),
}

/// Draws the Terminal PATH page.
///
/// * `ui` - the central panel.
/// * `snapshot` - the Terminal PATH view and the data folder.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let view = &snapshot.terminal_path;
    let full = ui.max_rect();
    let rect = Rect::from_min_max(
        Pos2::new(full.left() + 32.0, full.top() + 24.0),
        Pos2::new(full.right() - 32.0, full.bottom()),
    );
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut page;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    pen::text(ui, "Terminal PATH", theme.bold(24.0), theme.ink);
    ui.add_space(2.0);
    let folder = shown_folder(view, snapshot);
    pen::spans(
        ui,
        &[
            (
                "The builds your own terminals and editors find, outside PenDevo. PenDevo puts ",
                theme.body(13.0),
                theme.muted,
            ),
            (folder.as_str(), theme.mono(13.0), theme.muted),
            (
                " on your PATH once; switching a version never edits PATH again.",
                theme.body(13.0),
                theme.muted,
            ),
        ],
    );
    ui.add_space(12.0);
    reopen_note(ui);
    ui.add_space(10.0);
    ScrollArea::vertical()
        .id_salt("terminal-path")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(rect.width());
            slot_table(ui, view, core);
            ui.add_space(16.0);
        });
}

/// Returns the folder PenDevo adds to PATH, with the data folder written as `<data>`.
///
/// * `view` - the Terminal PATH view.
/// * `snapshot` - for the data folder.
fn shown_folder(view: &TerminalPathView, snapshot: &Snapshot) -> String {
    if view.folder.as_os_str().is_empty() {
        return "<data>\\path".to_owned();
    }
    match view.folder.strip_prefix(&snapshot.folders.data) {
        Ok(rest) => format!("<data>\\{}", rest.display()),
        Err(_) => view.folder.display().to_string(),
    }
}

/// Draws the grey line that says open terminals keep the old PATH.
///
/// * `ui` - the page.
fn reopen_note(ui: &mut Ui) {
    let theme = theme();
    Frame::new()
        .fill(theme.subtle)
        .corner_radius(CornerRadius::same(theme.radius_control))
        .inner_margin(Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // One 16-point line, as in the design, instead of egui's 24-point minimum.
            ui.spacing_mut().interact_size.y = 16.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                pen::text(ui, icon::INFO, theme.body(14.0), theme.muted);
                pen::wrapped(
                    ui,
                    "Terminals and editors that are already open keep the old PATH. Reopen them after a change.",
                    theme.body(12.0),
                    theme.ink2,
                );
            });
        });
}

/// Returns the Commands, Build and New terminals run cells of a row.
///
/// * `inner` - the row without its padding.
fn cells(inner: Rect) -> [Rect; 3] {
    let commands = Rect::from_min_max(
        inner.min,
        Pos2::new(inner.left() + COMMANDS_WIDTH, inner.bottom()),
    );
    let build_left = commands.right() + COLUMN_GAP;
    let build = Rect::from_min_max(
        Pos2::new(build_left, inner.top()),
        Pos2::new(build_left + BUILD_WIDTH, inner.bottom()),
    );
    let runs = Rect::from_min_max(
        Pos2::new(build.right() + COLUMN_GAP, inner.top()),
        Pos2::new(
            inner.right().max(build.right() + COLUMN_GAP),
            inner.bottom(),
        ),
    );
    [commands, build, runs]
}

/// Draws the table of slots: a card with the header row and one row per slot.
///
/// * `ui` - the scroll area.
/// * `view` - the Terminal PATH view.
/// * `core` - for sending commands.
fn slot_table(ui: &mut Ui, view: &TerminalPathView, core: &CoreHandle) {
    let php_on_path = view
        .slots
        .iter()
        .any(|row| row.slot == PathSlot::Php && row.chosen.is_some());
    pen::card(Margin::ZERO).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        header_row(ui);
        for row in &view.slots {
            slot_row(ui, view, row, php_on_path, core);
        }
    });
}

/// Draws the header row: COMMANDS, BUILD and NEW TERMINALS RUN.
///
/// * `ui` - the card.
fn header_row(ui: &mut Ui) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEADER_HEIGHT),
        Sense::hover(),
    );
    let painter = ui.painter();
    // The paper fill stays inside the card's border and follows its top corners.
    let inner_corner = theme.radius_card.saturating_sub(1);
    painter.rect_filled(
        Rect::from_min_max(
            rect.min + Vec2::splat(1.0),
            Pos2::new(rect.right() - 1.0, rect.bottom()),
        ),
        CornerRadius {
            nw: inner_corner,
            ne: inner_corner,
            sw: 0,
            se: 0,
        },
        theme.paper,
    );
    let columns = cells(rect.shrink2(Vec2::new(f32::from(ROW_PADDING_X), 0.0)));
    let titles = ["COMMANDS", "BUILD", "NEW TERMINALS RUN"];
    for (title, cell) in titles.into_iter().zip(columns) {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            title,
            0.0,
            egui::TextFormat {
                font_id: theme.bold(11.0),
                color: theme.muted,
                extra_letter_spacing: 0.44,
                ..Default::default()
            },
        );
        let galley = painter.layout_job(job);
        let top = rect.center().y - galley.size().y / 2.0;
        painter.galley(Pos2::new(cell.left(), top), galley, theme.muted);
    }
}

/// Draws one slot row: its name and commands, the build dropdown, what new terminals run,
/// and below it the box or notes the row needs.
///
/// * `ui` - the card.
/// * `view` - the Terminal PATH view, for the busy flag.
/// * `row` - the slot.
/// * `php_on_path` - the PHP slot points at a build.
/// * `core` - for sending commands.
fn slot_row(
    ui: &mut Ui,
    view: &TerminalPathView,
    row: &PathSlotView,
    php_on_path: bool,
    core: &CoreHandle,
) {
    let theme = theme();
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::hover());
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(theme.stroke_line, theme.divider),
    );
    let [commands, build, runs] = cells(rect.shrink2(Vec2::new(
        f32::from(ROW_PADDING_X),
        f32::from(ROW_PADDING_Y),
    )));
    commands_cell(ui, commands, row.slot);
    build_cell(ui, build, row, core);
    let problem = runs_cell(ui, runs, row);
    let notes = row_notes(row, php_on_path);
    if problem.is_none() && notes.is_empty() {
        return;
    }
    Frame::new()
        .inner_margin(Margin {
            left: ROW_PADDING_X,
            right: ROW_PADDING_X,
            top: 0,
            bottom: ROW_PADDING_Y,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            match problem {
                Some(Problem::System(found)) => system_box(ui, row.slot, found, view.busy, core),
                Some(Problem::User(found)) => user_box(ui, found, core),
                None => {}
            }
            for (index, (text, color)) in notes.into_iter().enumerate() {
                if index > 0 || problem.is_some() {
                    ui.add_space(4.0);
                }
                pen::wrapped(ui, text, theme.body(12.0), color);
            }
        });
}

/// Draws the slot's name in SemiBold with its commands in mono below.
///
/// * `ui` - the card.
/// * `cell` - the Commands cell.
/// * `slot` - the slot.
fn commands_cell(ui: &mut Ui, cell: Rect, slot: PathSlot) {
    let theme = theme();
    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
    painter.text(
        Pos2::new(cell.left(), cell.center().y + 2.0),
        Align2::LEFT_BOTTOM,
        slot.label(),
        theme.bold(14.0),
        theme.ink,
    );
    let mut job = egui::text::LayoutJob::simple_singleline(
        slot.commands().join(" · "),
        theme.mono(11.0),
        theme.muted,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(cell.width());
    let galley = painter.layout_job(job);
    painter.galley(
        Pos2::new(cell.left(), cell.center().y + 2.0),
        galley,
        theme.muted,
    );
}

/// Returns the name of a build in the dropdown, such as "PHP 8.4.15".
///
/// * `choice` - the build.
fn choice_label(choice: &PathChoice) -> String {
    format!("{} {}", choice.kind.display_name(), choice.version)
}

/// Returns the dropdown's labels: None, then every build. Two builds with the same name get
/// their folder name too, so they can be told apart.
///
/// * `row` - the slot.
fn choice_labels(row: &PathSlotView) -> Vec<String> {
    let mut labels = vec!["None".to_owned()];
    for choice in &row.choices {
        let label = choice_label(choice);
        let same_name = row
            .choices
            .iter()
            .filter(|other| choice_label(other) == label)
            .count();
        if same_name > 1 {
            labels.push(format!("{label} ({})", choice.folder_name));
        } else {
            labels.push(label);
        }
    }
    labels
}

/// Draws the build dropdown and sends `SetPathSlot` when another build is picked.
///
/// * `ui` - the card.
/// * `cell` - the Build cell.
/// * `row` - the slot.
/// * `core` - for sending the command.
fn build_cell(ui: &mut Ui, cell: Rect, row: &PathSlotView, core: &CoreHandle) {
    let theme = theme();
    let labels = choice_labels(row);
    let chosen_index = row
        .chosen
        .as_ref()
        .and_then(|id| row.choices.iter().position(|choice| &choice.id == id));
    let mut selected = match chosen_index {
        Some(position) => position + 1,
        None => 0,
    };
    let text_color = if selected == 0 {
        theme.muted
    } else {
        theme.ink
    };
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(cell)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let name = format!("Terminal PATH build for {}", row.slot.label());
    let changed = form::select_colored(
        &mut child,
        &name,
        &mut selected,
        &labels,
        cell.width(),
        SELECT_HEIGHT,
        text_color,
    );
    if changed {
        let build = if selected == 0 {
            None
        } else {
            row.choices
                .get(selected - 1)
                .map(|choice| choice.id.clone())
        };
        core.send(Command::SetPathSlot {
            slot: row.slot,
            build,
        });
    }
}

/// Draws what a new terminal runs for the slot: a label on the first line (PenDevo, Not from
/// PenDevo, or why the chosen build loses) and the program's path below it.
///
/// * `ui` - the card.
/// * `cell` - the New terminals run cell.
/// * `row` - the slot.
///
/// Returns the problem to explain below the row, if the chosen build does not win.
fn runs_cell<'a>(ui: &mut Ui, cell: Rect, row: &'a PathSlotView) -> Option<Problem<'a>> {
    let theme = theme();
    let Some(found) = &row.found else {
        let mut line = ui.new_child(
            UiBuilder::new()
                .max_rect(cell)
                .layout(Layout::left_to_right(Align::Center)),
        );
        pen::text(
            &mut line,
            "Not found in new terminals",
            theme.body(12.0),
            theme.disabled,
        );
        return None;
    };
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(cell)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.y = 3.0;
    let (problem, path_color) = if found.winner == PathWinner::PenDevo {
        pen::colored_chip(ui, "PenDevo", theme.ok_tint, theme.ok);
        (None, theme.ink2)
    } else if row.chosen.is_none() {
        pen::text(ui, "Not from PenDevo", theme.body(12.0), theme.muted);
        (None, theme.muted)
    } else if found.winner == PathWinner::System {
        pen::colored_chip(ui, "System PATH wins", theme.error_box, theme.error_text);
        (Some(Problem::System(found)), theme.error_text)
    } else {
        pen::colored_chip(ui, "Another folder wins", theme.warn_box, theme.warn_text);
        (Some(Problem::User(found)), theme.warn_text)
    };
    ui.horizontal(|ui| path_label(ui, &found.file, path_color));
    problem
}

/// Draws a path in mono 12 on one line. A path too long for the space left is shortened from
/// the left with "…", so the program's name stays visible; the full path shows on hover.
///
/// * `ui` - where to draw.
/// * `path` - the path.
/// * `color` - the text colour.
fn path_label(ui: &mut Ui, path: &Path, color: Color32) {
    let theme = theme();
    let font = theme.mono(12.0);
    let full = path.display().to_string();
    let (shown, cut) = shorten_from_left(ui, &full, &font, ui.available_width());
    let galley = ui.painter().layout_no_wrap(shown, font, color);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    if cut {
        response.on_hover_text(full);
    }
}

/// Shortens a path from the left with "…" until it fits a width, cutting at a folder
/// separator when it can.
///
/// * `ui` - for measuring text.
/// * `text` - the path.
/// * `font` - its font.
/// * `max_width` - the width it must fit.
///
/// Returns the text to show and whether it was shortened.
fn shorten_from_left(ui: &Ui, text: &str, font: &FontId, max_width: f32) -> (String, bool) {
    let width = |candidate: &str| {
        ui.painter()
            .layout_no_wrap(candidate.to_owned(), font.clone(), Color32::PLACEHOLDER)
            .size()
            .x
    };
    if width(text) <= max_width {
        return (text.to_owned(), false);
    }
    let starts: Vec<usize> = text.char_indices().map(|(index, _)| index).collect();
    let separators: Vec<usize> = starts
        .iter()
        .copied()
        .filter(|index| text[*index..].starts_with('\\'))
        .collect();
    for start in separators.iter().chain(starts.iter()) {
        let candidate = format!("…{}", &text[*start..]);
        if width(&candidate) <= max_width {
            return (candidate, true);
        }
    }
    ("…".to_owned(), true)
}

/// Returns the small notes shown below a row: the build's own php.ini, and Composer without
/// PHP on the Terminal PATH.
///
/// * `row` - the slot.
/// * `php_on_path` - the PHP slot points at a build.
fn row_notes(row: &PathSlotView, php_on_path: bool) -> Vec<(&'static str, Color32)> {
    let theme = theme();
    let mut notes = Vec::new();
    if row.slot == PathSlot::Php && row.own_php_ini {
        notes.push((
            "This build has a php.ini of its own; PenDevo left it alone and terminals use it.",
            theme.muted,
        ));
    }
    if row.slot == PathSlot::Composer && row.chosen.is_some() && !php_on_path {
        notes.push((
            "Composer needs PHP on the Terminal PATH too.",
            theme.warn_text,
        ));
    }
    notes
}

/// Draws the red box under a row whose chosen build loses to a folder on the system PATH,
/// with Remove from system PATH.
///
/// * `ui` - the area below the row.
/// * `slot` - the slot.
/// * `found` - what new terminals run instead.
/// * `busy` - Remove from system PATH waits for Windows.
/// * `core` - for sending the command.
fn system_box(ui: &mut Ui, slot: PathSlot, found: &FoundCommand, busy: bool, core: &CoreHandle) {
    let theme = theme();
    let folder = found.folder.display().to_string();
    let file = found.file.display().to_string();
    let xampp_php = slot == PathSlot::Php && folder.to_ascii_lowercase().contains("xampp");
    let (who, who_font) = if xampp_php {
        ("XAMPP's PHP".to_owned(), theme.body(12.0))
    } else {
        (file, theme.mono(12.0))
    };
    let color = theme.error_text;
    pen::error_box(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                let label = if busy {
                    "Waiting for Windows…"
                } else {
                    "Remove from system PATH…"
                };
                let button = PenButton::new(label)
                    .size(ButtonSize::RowSmall)
                    .enabled(!busy);
                if ui.add(button).clicked() {
                    core.send(Command::RemoveFromSystemPath(found.folder.clone()));
                }
            },
            |ui| {
                ui.vertical(|ui| {
                    pen::spans(
                        ui,
                        &[
                            ("New terminals run ", theme.body(12.0), color),
                            (who.as_str(), who_font.clone(), color),
                            (
                                ": the system PATH comes before yours. Remove ",
                                theme.body(12.0),
                                color,
                            ),
                            (folder.as_str(), theme.mono(12.0), color),
                            (
                                " from it, or do it by hand in Windows › Edit the system environment variables.",
                                theme.body(12.0),
                                color,
                            ),
                        ],
                    );
                });
            },
        );
    });
}

/// Draws the amber box under a row whose chosen build loses to another folder on the user's
/// own PATH, with Put PenDevo first.
///
/// * `ui` - the area below the row.
/// * `found` - what new terminals run instead.
/// * `core` - for sending the command.
fn user_box(ui: &mut Ui, found: &FoundCommand, core: &CoreHandle) {
    let theme = theme();
    let folder = found.folder.display().to_string();
    let color = theme.warn_text;
    pen::warn_box(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                let button = PenButton::new("Put PenDevo first").size(ButtonSize::RowSmall);
                if ui.add(button).clicked() {
                    core.send(Command::PutPathFirst);
                }
            },
            |ui| {
                ui.vertical(|ui| {
                    pen::spans(
                        ui,
                        &[
                            ("New terminals run the one in ", theme.body(12.0), color),
                            (folder.as_str(), theme.mono(12.0), color),
                            (
                                ": it comes before PenDevo's folders in your PATH.",
                                theme.body(12.0),
                                color,
                            ),
                        ],
                    );
                });
            },
        );
    });
}
