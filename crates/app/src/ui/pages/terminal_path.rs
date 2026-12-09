// 5.1, 5.1h, 5.1p, 5.1q

//! The Terminal PATH page (roadmap milestone 21): one row per group of commands, the build the
//! user's own terminals and editors get for it, and what a new terminal runs today. The first
//! row turns the `pendevo` command on or off (roadmap 22.4); while it is on, Copy AI rules below it
//! copies the text of `pendevo help ai` (roadmap 22.14). The page only reads the snapshot
//! and sends `SetPendevoCommand`, `SetPathSlot`, `PutPathFirst`, `RemoveFromSystemPath` and
//! `RetryCommandPipe` (Try again when another process holds the command's pipe, 5.1p and 5.1q).

use std::path::Path;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Pos2, Rect,
    ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CommandPipeState, CoreHandle, FoundCommand, PathSlotView, PathWinner,
    PendevoCommandView, Snapshot, TerminalPathView,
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
    retry_pipe_when_opened(ui, &view.command.pipe, core);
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
        command_row(ui, view, &view.command, core);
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
    commands_cell(ui, commands, row.slot.label(), &row.commands.join(" · "));
    build_cell(ui, build, row, core);
    let problem = runs_cell(ui, runs, row.found.as_ref(), row.chosen.is_some());
    let notes = row_notes(row, php_on_path);
    below_row(ui, view.busy, Some(row.slot), problem, notes, core);
}

/// Draws the PenDevo command row: `pendevo`, its switch, and what a new terminal runs for
/// it. Without `pendevo-cli.exe` next to `pendevo.exe` the switch cannot be turned on and the
/// row says so.
///
/// * `ui` - the card.
/// * `view` - the Terminal PATH view, for the busy flag.
/// * `command` - the row.
/// * `core` - for sending commands.
fn command_row(
    ui: &mut Ui,
    view: &TerminalPathView,
    command: &PendevoCommandView,
    core: &CoreHandle,
) {
    let theme = theme();
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::hover());
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(theme.stroke_line, theme.divider),
    );
    let [commands, switch_cell, runs] = cells(rect.shrink2(Vec2::new(
        f32::from(ROW_PADDING_X),
        f32::from(ROW_PADDING_Y),
    )));
    commands_cell(ui, commands, "PenDevo command", "pendevo");
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(switch_cell)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 10.0;
    let enabled = command.on || command.cli_found;
    if pen::switch(&mut child, command.on, enabled, "PenDevo command").clicked() {
        core.send(Command::SetPendevoCommand(!command.on));
    }
    let (word, color) = if command.on {
        ("On", theme.ink)
    } else {
        ("Off", theme.muted)
    };
    pen::text(&mut child, word, theme.body(13.0), color);
    if command.pipe.is_taken() {
        // Design updates BI.2: why the command cannot reach this PenDevo, whether the switch
        // is on or off, in place of Copy AI rules.
        pipe_runs_cell(ui, runs, &command.pipe, command.found.as_ref());
        Frame::new()
            .inner_margin(Margin {
                left: ROW_PADDING_X,
                right: ROW_PADDING_X,
                top: 0,
                bottom: ROW_PADDING_Y,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                pipe_box(ui, &command.pipe, core);
            });
        return;
    }
    let problem = runs_cell(ui, runs, command.found.as_ref(), command.on);
    let mut notes = Vec::new();
    if !command.cli_found {
        let text = if command.on {
            "pendevo-cli.exe is missing next to pendevo.exe, so the copy on PATH is not updated."
        } else {
            "pendevo-cli.exe is missing next to pendevo.exe, so the command cannot be turned on."
        };
        notes.push((text, theme.warn_text));
    }
    below_row(ui, view.busy, None, problem, notes, core);
    if command.on {
        Frame::new()
            .inner_margin(Margin {
                left: ROW_PADDING_X,
                right: ROW_PADDING_X,
                top: 0,
                bottom: ROW_PADDING_Y,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ai_rules_box(ui);
            });
    }
}

/// Draws the New terminals run cell of the PenDevo command row while another process holds
/// the command's pipe: a red "Cannot reach PenDevo" chip (5.1p) or an amber "Reaches another
/// PenDevo" chip (5.1q), above the path of what a new terminal runs.
///
/// * `ui` - the card.
/// * `cell` - the New terminals run cell.
/// * `pipe` - who holds the pipe.
/// * `found` - what a new terminal runs for `pendevo`, if anything.
fn pipe_runs_cell(ui: &mut Ui, cell: Rect, pipe: &CommandPipeState, found: Option<&FoundCommand>) {
    let theme = theme();
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(cell)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.y = 3.0;
    if matches!(pipe, CommandPipeState::OtherAccount { .. }) {
        pen::colored_chip(
            ui,
            "Cannot reach PenDevo",
            theme.error_box,
            theme.error_text,
        );
    } else {
        pen::colored_chip(
            ui,
            "Reaches another PenDevo",
            theme.warn_box,
            theme.warn_text,
        );
    }
    if let Some(found) = found {
        ui.horizontal(|ui| path_label(ui, &found.file, theme.ink2));
    }
}

/// Draws the box under the PenDevo command row while another process holds the command's
/// pipe, with Try again: red for another Windows account (5.1p), amber for another PenDevo
/// of the same user (5.1q).
///
/// * `ui` - the area below the row.
/// * `pipe` - who holds the pipe.
/// * `core` - for sending Try again.
fn pipe_box(ui: &mut Ui, pipe: &CommandPipeState, core: &CoreHandle) {
    let theme = theme();
    let other_account = matches!(pipe, CommandPipeState::OtherAccount { .. });
    let (frame, color) = if other_account {
        (pen::error_box(Margin::symmetric(10, 8)), theme.error_text)
    } else {
        (pen::warn_box(Margin::symmetric(10, 8)), theme.warn_text)
    };
    let body = theme.body(12.0);
    let mono = theme.mono(12.0);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                let button = PenButton::new("Try again").size(ButtonSize::RowSmall);
                if ui.add(button).clicked() {
                    core.send(Command::RetryCommandPipe);
                }
            },
            |ui| {
                ui.vertical(|ui| match pipe {
                    CommandPipeState::OtherAccount { account } => {
                        let (name, name_font) = match account {
                            Some(account) => (account.as_str(), mono.clone()),
                            None => ("an unknown account", body.clone()),
                        };
                        pen::spans(
                            ui,
                            &[
                                ("Another Windows account (", body.clone(), color),
                                (name, name_font, color),
                                (") opened the pipe the ", body.clone(), color),
                                ("pendevo", mono.clone(), color),
                                (
                                    " command talks to before PenDevo started. The command refuses to talk to it, so it cannot reach this PenDevo. Sign that account out or restart Windows, then click Try again.",
                                    body.clone(),
                                    color,
                                ),
                            ],
                        );
                    }
                    _ => {
                        let program = match pipe {
                            CommandPipeState::OtherPenDevo {
                                program: Some(program),
                            } => program.display().to_string(),
                            _ => "an unknown program".to_owned(),
                        };
                        pen::spans(
                            ui,
                            &[
                                ("Another PenDevo of yours answers the ", body.clone(), color),
                                ("pendevo", mono.clone(), color),
                                (" command: ", body.clone(), color),
                                (program.as_str(), mono.clone(), color),
                                (
                                    ". The command works on that one, not on this one. Close it, then click Try again.",
                                    body.clone(),
                                    color,
                                ),
                            ],
                        );
                    }
                });
            },
        );
    });
}

/// Sends Try again for the command's pipe once each time the page opens while another process
/// holds it (design updates BI.2). The page counts as opened when it was not drawn in the
/// frame before.
///
/// * `ui` - the page.
/// * `pipe` - who holds the pipe.
/// * `core` - for sending the command.
fn retry_pipe_when_opened(ui: &Ui, pipe: &CommandPipeState, core: &CoreHandle) {
    let id = egui::Id::unique("terminal-path-last-pass");
    let pass = ui.ctx().cumulative_pass_nr();
    let last: Option<u64> = ui.ctx().data(|data| data.get_temp(id));
    ui.ctx().data_mut(|data| data.insert_temp(id, pass));
    let opened = last.is_none_or(|last| pass > last + 1);
    if opened && pipe.is_taken() {
        core.send(Command::RetryCommandPipe);
    }
}

/// How long Copy AI rules reads "Copied" after a click, in seconds.
const COPIED_SECONDS: f64 = 2.0;

/// Draws the grey box under the PenDevo command row with Copy AI rules, which copies the
/// text of `pendevo help ai` for the user to paste into an AI tool's instructions (roadmap
/// 22.14). PenDevo writes the rules into no file.
///
/// * `ui` - the area below the row.
fn ai_rules_box(ui: &mut Ui) {
    let theme = theme();
    let copied_at_id = egui::Id::unique("terminal-path-ai-rules-copied");
    let now = ui.ctx().input(|input| input.time);
    let copied_at: Option<f64> = ui.ctx().data(|data| data.get_temp(copied_at_id));
    let copied = copied_at.is_some_and(|time| now - time < COPIED_SECONDS);
    if copied {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    let color = theme.ink2;
    pen::subtle_box(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                let label = if copied { "Copied" } else { "Copy AI rules" };
                let button = PenButton::new(label).size(ButtonSize::RowSmall);
                if ui.add(button).clicked() {
                    ui.ctx()
                        .copy_text(pendevo_core::pendevo_command::AI_RULES.to_owned());
                    ui.ctx().data_mut(|data| data.insert_temp(copied_at_id, now));
                }
            },
            |ui| {
                ui.vertical(|ui| {
                    pen::spans(
                        ui,
                        &[
                            (
                                "For AI coding tools: copy the rules for using ",
                                theme.body(12.0),
                                color,
                            ),
                            ("pendevo", theme.mono(12.0), color),
                            (
                                " and paste them into CLAUDE.md, AGENTS.md or the tool's own instructions.",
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

/// Draws what a row needs below it: the box when another program wins, and its notes.
///
/// * `ui` - the card.
/// * `busy` - Remove from system PATH waits for Windows.
/// * `slot` - the slot, or `None` for the PenDevo command row.
/// * `problem` - why the row's program is not what new terminals run.
/// * `notes` - small lines and their colours.
/// * `core` - for sending commands.
fn below_row(
    ui: &mut Ui,
    busy: bool,
    slot: Option<PathSlot>,
    problem: Option<Problem<'_>>,
    notes: Vec<(&'static str, Color32)>,
    core: &CoreHandle,
) {
    let theme = theme();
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
                Some(Problem::System(found)) => system_box(ui, slot, found, busy, core),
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

/// Draws a row's name in SemiBold with its commands in mono below.
///
/// * `ui` - the card.
/// * `cell` - the Commands cell.
/// * `label` - the row's name.
/// * `commands` - the commands, as typed in a terminal, joined by " · ".
fn commands_cell(ui: &mut Ui, cell: Rect, label: &str, commands: &str) {
    let theme = theme();
    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
    painter.text(
        Pos2::new(cell.left(), cell.center().y + 2.0),
        Align2::LEFT_BOTTOM,
        label,
        theme.bold(14.0),
        theme.ink,
    );
    let mut job = egui::text::LayoutJob::simple_singleline(
        commands.to_owned(),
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

/// Returns the dropdown's choices: None, then every build by its folder name with its version
/// and build (design updates T). A row with two components (MySQL or MariaDB) names the
/// component too.
///
/// * `row` - the slot.
///
/// Returns the choices.
fn build_choices(row: &PathSlotView) -> Vec<form::BuildChoice> {
    let mut choices = vec![form::BuildChoice::nothing("None")];
    let several_kinds = row.slot.kinds().len() > 1;
    for choice in &row.choices {
        let mut detail = choice.version.clone();
        if !choice.build.is_empty() {
            detail = format!("{detail} · {}", choice.build);
        }
        if several_kinds {
            detail = format!("{} {detail}", choice.kind.display_name());
        }
        choices.push(form::BuildChoice {
            title: choice.folder_name.clone(),
            detail,
            muted: false,
        });
    }
    choices
}

/// Draws the build dropdown and sends `SetPathSlot` when another build is picked.
///
/// * `ui` - the card.
/// * `cell` - the Build cell.
/// * `row` - the slot.
/// * `core` - for sending the command.
fn build_cell(ui: &mut Ui, cell: Rect, row: &PathSlotView, core: &CoreHandle) {
    let choices = build_choices(row);
    let chosen_index = row
        .chosen
        .as_ref()
        .and_then(|id| row.choices.iter().position(|choice| &choice.id == id));
    let mut selected = match chosen_index {
        Some(position) => position + 1,
        None => 0,
    };
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(cell)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let name = format!("Terminal PATH build for {}", row.slot.label());
    let changed = form::build_select(
        &mut child,
        &name,
        &mut selected,
        &choices,
        cell.width(),
        SELECT_HEIGHT,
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

/// Draws what a new terminal runs for a row: a label on the first line (PenDevo, Not from
/// PenDevo, or why the row's program loses) and the program's path below it.
///
/// * `ui` - the card.
/// * `cell` - the New terminals run cell.
/// * `found` - what a new terminal runs, if anything.
/// * `chosen` - the row is set (a build picked, or the command on).
///
/// Returns the problem to explain below the row, if the row's program does not win.
fn runs_cell<'a>(
    ui: &mut Ui,
    cell: Rect,
    found: Option<&'a FoundCommand>,
    chosen: bool,
) -> Option<Problem<'a>> {
    let theme = theme();
    let Some(found) = found else {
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
    } else if !chosen {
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
/// * `slot` - the slot, or `None` for the PenDevo command row.
/// * `found` - what new terminals run instead.
/// * `busy` - Remove from system PATH waits for Windows.
/// * `core` - for sending the command.
fn system_box(
    ui: &mut Ui,
    slot: Option<PathSlot>,
    found: &FoundCommand,
    busy: bool,
    core: &CoreHandle,
) {
    let theme = theme();
    let folder = found.folder.display().to_string();
    let file = found.file.display().to_string();
    let xampp_php = slot == Some(PathSlot::Php) && folder.to_ascii_lowercase().contains("xampp");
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
