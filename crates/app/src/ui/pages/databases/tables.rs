// 2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1bk, 2.1bkf: the Databases, Users and Backups cards and the
// connection box.

//! The cards under an instance's header (spec: 2.1): its databases with Copy URL, Copy .env,
//! Backup and Drop; its users with their access; its backups with Restore, Show in folder and
//! Delete (design updates AJ); and the connection string with Copy,
//! Adminer and HeidiSQL, or on MongoDB Open in Compass (design updates AI). MongoDB with
//! authentication off has one line instead of the users table.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    BackupInfo, Command, CoreHandle, DROPPING_STEP, DatabaseInfo, GETTING_DATABASE_TOOLS_STEP,
    InstanceView, OpenTarget, ProcessState, Snapshot, Task, TaskKind, TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::admin::{ADMIN_USER, Access};
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::instance::major;
use pendevo_core::databases::postgres::SUPERUSER;
use pendevo_core::databases::tools::{COMPASS_DOWNLOAD, HEIDISQL_DOWNLOAD};

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::import_database;
use crate::ui::format;
use crate::ui::pages::databases::connection;
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// Height of a table row.
const ROW_HEIGHT: f32 = 45.0;

/// Height of a card's title bar.
pub(super) const TITLE_HEIGHT: f32 = 52.0;

/// Height of a table's column header.
const HEADER_HEIGHT: f32 = 30.0;

/// Left edge of the second column, from the card's left edge.
const SECOND_COLUMN: f32 = 144.0;

/// Left edge of the third column (Backup), from the card's left edge. The Size column leaves
/// room for a spinner with "Dropping…" (design updates AL).
const THIRD_COLUMN: f32 = 232.0;

/// The oldest MongoDB major version MongoDB Compass connects to.
const COMPASS_OLDEST_MAJOR: u32 = 7;

/// Draws the Databases card: a row per database, and a greyed row for each database being
/// created or dropped (design updates AL).
///
/// * `ui` - the detail area.
/// * `state` - the UI state; buttons open dialogs, and a backup's Cancel asks in its row.
/// * `snapshot` - running backups and imports.
/// * `core` - for Backup and its cancel.
/// * `view` - the instance.
pub fn databases_card(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
) {
    let name = view.instance.name.clone();
    let running = view.state == ProcessState::Running && view.busy.is_none();
    forget_cancel_question(state, snapshot, &name);
    card(ui, |ui| {
        title_bar(ui, "Databases", |ui| {
            let create = PenButton::primary("+ Create database").enabled(running);
            if ui.add(create).clicked() {
                state.dialog = Some(Dialog::CreateDatabase(name.clone()));
            }
            let import = PenButton::new("Import…").enabled(running && !view.databases.is_empty());
            if ui.add(import).clicked() {
                state.dialog = Some(Dialog::ImportDatabase(name.clone(), None));
            }
        });
        column_header(
            ui,
            &[
                ("Name", 16.0),
                ("Size", SECOND_COLUMN),
                ("Backup", THIRD_COLUMN),
            ],
        );
        if !running {
            note_row(ui, "Start the instance to see its databases.");
            return;
        }
        let rows = database_rows(view);
        if rows.is_empty() {
            note_row(ui, "No databases yet. + Create database makes one.");
            return;
        }
        for row in &rows {
            database_row(ui, state, snapshot, core, view, row);
        }
    });
}

/// What a row of the Databases table shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowState {
    /// A database with its buttons.
    Ready,
    /// Create database was sent and has not ended: greyed, "Creating…", no buttons.
    Creating,
    /// Drop runs (its backup, then the drop): greyed, "Dropping…", only the Backup button.
    Dropping,
}

/// One row of the Databases table.
struct DatabaseRow<'a> {
    name: &'a str,
    /// `None` for a database still being created.
    info: Option<&'a DatabaseInfo>,
    state: RowState,
}

/// Returns the rows of the Databases table: the databases as the server lists them, and those
/// being created at their place by name.
///
/// * `view` - the instance.
fn database_rows(view: &InstanceView) -> Vec<DatabaseRow<'_>> {
    let mut rows: Vec<DatabaseRow<'_>> = view
        .databases
        .iter()
        .map(|info| DatabaseRow {
            name: &info.name,
            info: Some(info),
            state: if view.dropping.contains(&info.name) {
                RowState::Dropping
            } else {
                RowState::Ready
            },
        })
        .collect();
    for creating in &view.creating {
        if rows.iter().any(|row| row.name == creating) {
            continue;
        }
        // The server lists by name, so a new database goes where the next read puts it.
        let at = rows
            .iter()
            .position(|row| row.name > creating.as_str())
            .unwrap_or(rows.len());
        rows.insert(
            at,
            DatabaseRow {
                name: creating,
                info: None,
                state: RowState::Creating,
            },
        );
    }
    rows
}

/// Closes the "Cancel this backup?" question of a row once its backup has ended or can no
/// longer be cancelled.
///
/// * `state` - the UI state with the question.
/// * `snapshot` - the tasks.
/// * `instance` - the instance on the page.
fn forget_cancel_question(state: &mut UiState, snapshot: &Snapshot, instance: &str) {
    let Some((question_instance, database)) = &state.databases.cancel_backup else {
        return;
    };
    let still_asks = question_instance == instance
        && running_backup(snapshot, instance, database)
            .is_some_and(|task| task.can_cancel() && !state.cancelling.is_asked(task.id));
    if !still_asks {
        state.databases.cancel_backup = None;
    }
}

/// Draws one row of the Databases table.
///
/// * `ui` - the card.
/// * `state` - the UI state.
/// * `snapshot` - running backups and imports.
/// * `core` - for Backup and its cancel.
/// * `view` - the instance.
/// * `database` - the row.
fn database_row(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
    database: &DatabaseRow<'_>,
) {
    let theme = theme();
    let name = &view.instance.name;
    let rect = row(ui);
    let middle = rect.center().y;
    let pending = database.state != RowState::Ready;
    let name_color = if pending { theme.muted } else { theme.ink };
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, middle),
        Align2::LEFT_CENTER,
        database.name,
        theme.mono(13.0),
        name_color,
    );
    // Size: the size, or a spinner with what is happening.
    let doing = match database.state {
        RowState::Ready => None,
        RowState::Creating => Some("Creating…"),
        RowState::Dropping => Some("Dropping…"),
    };
    if let Some(doing) = doing {
        let spinner_rect = Rect::from_center_size(
            Pos2::new(rect.left() + SECOND_COLUMN + 6.0, middle),
            Vec2::splat(12.0),
        );
        let mut cell = ui.new_child(
            UiBuilder::new()
                .max_rect(spinner_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        pen::spinner(&mut cell, 12.0, theme.primary);
        ui.painter().text(
            Pos2::new(rect.left() + SECOND_COLUMN + 17.0, middle),
            Align2::LEFT_CENTER,
            doing,
            theme.body(12.0),
            theme.muted,
        );
    } else if let Some(info) = database.info {
        ui.painter().text(
            Pos2::new(rect.left() + SECOND_COLUMN, middle),
            Align2::LEFT_CENTER,
            format::megabytes(info.size_bytes),
            theme.body(12.0),
            theme.ink2,
        );
    }
    if database.state == RowState::Creating {
        return;
    }
    let backup_task = running_backup(snapshot, name, database.name);
    let asking = backup_task.is_some()
        && state.databases.cancel_backup.as_ref()
            == Some(&(name.clone(), database.name.to_owned()));
    if asking && let Some(task) = backup_task {
        let buttons_left = row_buttons(ui, rect, |ui| {
            if ui
                .add(PenButton::new("Keep going").size(ButtonSize::Row))
                .clicked()
            {
                state.databases.cancel_backup = None;
            }
            let cancel = PenButton::new("Cancel backup")
                .kind(ButtonKind::Danger)
                .size(ButtonSize::Row);
            if ui.add(cancel).clicked() {
                state.cancelling.ask(core, task.id);
                state.databases.cancel_backup = None;
            }
        });
        backup_cell(
            ui,
            state,
            rect,
            buttons_left,
            view,
            database,
            backup_task,
            true,
        );
        return;
    }
    // A backup waits for an import into the same database to end.
    let importing = running_import(snapshot, name, database.name);
    let buttons_left = row_buttons(ui, rect, |ui| {
        if database.state == RowState::Dropping {
            // Drop's place stays empty, so the Backup button keeps its place.
            ui.add_space(ICON_BUTTON_WIDTH);
        } else {
            let drop = ui
                .add(
                    PenButton::new("")
                        .icon(icon::TRASH)
                        .kind(ButtonKind::DangerOutline)
                        .size(ButtonSize::RowSmall)
                        .min_width(ICON_BUTTON_WIDTH),
                )
                .accessible_name(format!("Drop {}", database.name))
                .on_hover_text("Drop database");
            if drop.clicked() {
                state.dialog = Some(Dialog::DropDatabase(name.clone(), database.name.to_owned()));
            }
        }
        match backup_task {
            Some(task) => {
                let asked = state.cancelling.is_asked(task.id);
                let cancellable = task.can_cancel() && !asked;
                let hint = if asked {
                    "Cancelling…"
                } else {
                    "Finishing…"
                };
                if backing_up_button(ui, cancellable, hint, database.name).clicked() && cancellable
                {
                    state.databases.cancel_backup = Some((name.clone(), database.name.to_owned()));
                }
            }
            None => {
                let backup = ui
                    .add(
                        PenButton::new("")
                            .icon(icon::ARCHIVE)
                            .size(ButtonSize::RowSmall)
                            .min_width(ICON_BUTTON_WIDTH)
                            .enabled(!importing),
                    )
                    .accessible_name(format!("Back up {}", database.name));
                let backup = if importing {
                    backup.on_disabled_hover_text(format!(
                        "Wait for the import into {} to end",
                        database.name
                    ))
                } else {
                    backup.on_hover_text("Back up this database")
                };
                if backup.clicked() {
                    core.send(Command::BackupDatabase {
                        instance: name.clone(),
                        name: database.name.to_owned(),
                    });
                }
            }
        }
        if database.state == RowState::Dropping {
            return;
        }
        copy_buttons(ui, state, view, database.name);
    });
    backup_cell(
        ui,
        state,
        rect,
        buttons_left,
        view,
        database,
        backup_task,
        false,
    );
}

/// Draws the Backup column of a row: "Cancel this backup?" while its question is open, the
/// progress of a running backup in grey, or the date of the newest backup as a link that
/// filters the Backups card ("never" when there is none).
///
/// * `ui` - the card.
/// * `state` - the UI state: a date click filters the Backups card.
/// * `rect` - the row.
/// * `buttons_left` - the left edge of the row's buttons; a long progress text wraps before
///   it.
/// * `view` - the instance.
/// * `database` - the row.
/// * `task` - the running backup of the database, if any.
/// * `asking` - whether the row asks to cancel the backup.
#[expect(
    clippy::too_many_arguments,
    reason = "the cell needs the row, its place and its state"
)]
fn backup_cell(
    ui: &mut Ui,
    state: &mut UiState,
    rect: Rect,
    buttons_left: f32,
    view: &InstanceView,
    database: &DatabaseRow<'_>,
    task: Option<&Task>,
    asking: bool,
) {
    let theme = theme();
    let middle = rect.center().y;
    let at = Pos2::new(rect.left() + THIRD_COLUMN, middle);
    if asking {
        ui.painter().text(
            at,
            Align2::LEFT_CENTER,
            "Cancel this backup?",
            theme.body(12.0),
            theme.ink,
        );
        return;
    }
    if let Some(task) = task.filter(|task| task.step != DROPPING_STEP) {
        // "Getting Database Tools… 12 of 46 MB" takes two lines on a narrow window.
        let width = (buttons_left - 8.0 - at.x).max(40.0);
        let mut job = egui::text::LayoutJob::simple(
            backup_progress(task),
            theme.body(12.0),
            theme.muted,
            width,
        );
        job.wrap.max_rows = 2;
        job.wrap.overflow_character = Some('…');
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        ui.painter().galley(
            Pos2::new(at.x, middle - galley.size().y / 2.0),
            galley,
            theme.muted,
        );
        return;
    }
    let last_backup = database.info.and_then(|info| info.last_backup_ms);
    match last_backup {
        Some(at_ms) if database.state == RowState::Ready => {
            // The date opens the Backups card filtered to this database.
            let top_left = Pos2::new(rect.left() + THIRD_COLUMN, middle - 9.0);
            let mut cell = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(
                        top_left,
                        Vec2::new(SECOND_COLUMN, 18.0),
                    ))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let date = pen::link(&mut cell, &format::month_day(at_ms), 12.0)
                .on_hover_text("Show the backups of this database");
            if date.clicked() {
                let card = &mut state.databases.backups;
                card.filter = Some(database.name.to_owned());
                card.show_all = false;
                card.confirm_delete = None;
                card.scroll_frames = SCROLL_FRAMES;
            }
        }
        Some(at_ms) => {
            ui.painter().text(
                at,
                Align2::LEFT_CENTER,
                format::month_day(at_ms),
                theme.body(12.0),
                theme.muted,
            );
        }
        None => {
            let text = if view.backups_read { "never" } else { "…" };
            let color = if database.state == RowState::Ready {
                theme.ink2
            } else {
                theme.muted
            };
            ui.painter()
                .text(at, Align2::LEFT_CENTER, text, theme.body(12.0), color);
        }
    }
}

/// Returns what the Backup column says while a backup runs: "Backing up…", or on a first
/// MongoDB backup "Getting Database Tools… 12 of 46 MB".
///
/// * `task` - the backup task.
fn backup_progress(task: &Task) -> String {
    if !is_getting_tools(task) {
        return "Backing up…".to_owned();
    }
    let done = task.done_bytes / 1_000_000;
    match task.total_bytes {
        Some(total) => format!(
            "Getting Database Tools… {done} of {}",
            format::megabytes(total)
        ),
        None => format!(
            "Getting Database Tools… {}",
            format::megabytes(task.done_bytes)
        ),
    }
}

/// Draws Copy .env and Copy URL of a database row, right to left.
///
/// * `ui` - the row's buttons, right to left.
/// * `state` - the UI state: a pinned tooltip of the design preview.
/// * `view` - the instance.
/// * `database` - the database.
fn copy_buttons(ui: &mut Ui, state: &UiState, view: &InstanceView, database: &str) {
    let mut copy_env = ui.add(PenButton::new("Copy .env").size(ButtonSize::Row));
    if view.instance.engine == Engine::Mongodb {
        let shown = connection::login_for(&view.instance, Some(database), false);
        let lines = connection::env_lines(&view.instance, &shown, database);
        let pinned = state.databases.preview_env_tip.as_deref() == Some(database);
        if pinned {
            copy_env.show_tooltip_ui(|ui| env_tip(ui, &lines));
        }
        copy_env = copy_env.on_hover_ui(|ui| env_tip(ui, &lines));
    }
    if copy_env.clicked() {
        let login = connection::login_for(&view.instance, Some(database), true);
        let lines = connection::env_lines(&view.instance, &login, database);
        ui.ctx().copy_text(lines);
    }
    if ui
        .add(PenButton::new("Copy URL").size(ButtonSize::Row))
        .clicked()
    {
        let login = connection::login_for(&view.instance, Some(database), true);
        let url = connection::url(&view.instance, &login, Some(database));
        ui.ctx().copy_text(url);
    }
}

/// Width of a row's icon buttons (Drop, Backup, and the Backups card's folder and trash).
pub(super) const ICON_BUTTON_WIDTH: f32 = 32.0;

/// Draws the Backup button of a database whose backup runs (design updates AL): a blue ring
/// turning around the button's centre, with an × in it while the backup can be cancelled.
/// Hovered, a cancellable one turns red with a light red border, like Drop. It keeps the size
/// of the Backup button.
///
/// * `ui` - the row's buttons, right to left.
/// * `cancellable` - whether a click asks to cancel; `false` at the drop after a backup,
///   the point of no return, or once Cancel was asked.
/// * `hint` - the tooltip when it cannot be cancelled ("Finishing…" or "Cancelling…").
/// * `database` - the database, for the accessible name.
///
/// Returns the button's response; a click only counts when it is cancellable.
fn backing_up_button(ui: &mut Ui, cancellable: bool, hint: &str, database: &str) -> egui::Response {
    let theme = theme();
    let sense = if cancellable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ICON_BUTTON_WIDTH, 28.0), sense);
    let label = if cancellable {
        format!("Cancel the backup of {database}")
    } else {
        format!("Backing up {database}")
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, cancellable, &label));
    let hovered = cancellable && response.hovered();
    if ui.is_rect_visible(rect) {
        ui.ctx().request_repaint();
        let (fill, border, mark) = if hovered {
            (theme.error_box, theme.error_border, theme.error_text)
        } else {
            (theme.surface, theme.control, theme.primary)
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(theme.radius_control),
            fill,
            egui::Stroke::new(theme.stroke_control, border),
            egui::StrokeKind::Inside,
        );
        let center = rect.center();
        let radius = 8.0;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the part of a turn is between 0 and 1"
        )]
        let turn = ui.input(|input| input.time).fract() as f32;
        let start = turn * std::f32::consts::TAU;
        let sweep = 270_f32.to_radians();
        let point_count = 24;
        let points: Vec<Pos2> = (0..=point_count)
            .map(|index| {
                let angle = start + sweep * index as f32 / point_count as f32;
                center + radius * Vec2::new(angle.cos(), angle.sin())
            })
            .collect();
        painter.add(egui::Shape::line(points, egui::Stroke::new(1.5, mark)));
        if cancellable {
            let arm = 3.0;
            let stroke = egui::Stroke::new(1.5, mark);
            painter.line_segment(
                [center + Vec2::new(-arm, -arm), center + Vec2::new(arm, arm)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(-arm, arm), center + Vec2::new(arm, -arm)],
                stroke,
            );
        }
    }
    if cancellable {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Cancel backup")
    } else {
        response.on_hover_text(hint)
    }
}

/// For how many frames at most a click on a date scrolls the page to the Backups card: a page
/// drawn for the first time only knows its height after a frame, and the scroll area takes a
/// few frames to get there.
const SCROLL_FRAMES: u8 = 30;

/// How many backups the Backups card shows before Show all.
pub(super) const BACKUPS_SHOWN: usize = 10;

/// Left edge of the Backups card's Made column, from the card's left edge.
const MADE_COLUMN: f32 = 150.0;

/// Left edge of the Backups card's Reason column, from the card's left edge.
const REASON_COLUMN: f32 = 240.0;

/// Left edge of the Backups card's Size column, from the card's left edge. A size such as
/// "496 MB" still ends well before Restore on the narrowest card (a 1100 pt window).
const SIZE_COLUMN: f32 = 334.0;

/// Draws the Backups card (design updates AJ): every PenDevo backup of the instance, newest
/// first, also those of databases that were dropped, with Restore, Show in folder and Delete.
/// A date in the Databases table filters it to one database, shown as a chip in its title.
///
/// * `ui` - the detail area.
/// * `state` - the UI state: the card's filter, Show all and the Delete waiting for its
///   confirmation; Restore opens Import.
/// * `snapshot` - running backups and imports.
/// * `core` - for Show in folder, Open folder and Delete.
/// * `view` - the instance.
pub fn backups_card(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
) {
    let theme = theme();
    let running = view.state == ProcessState::Running && view.busy.is_none();
    let filter = state.databases.backups.filter.clone();
    let shown: Vec<&BackupInfo> = view
        .backups
        .iter()
        .filter(|backup| {
            filter
                .as_ref()
                .is_none_or(|database| &backup.database == database)
        })
        .collect();
    let total_bytes: u64 = shown.iter().map(|backup| backup.size_bytes).sum();
    let rect = card(ui, |ui| {
        // Title, count and filter chip on the left; Open folder on the right.
        let width = ui.available_width();
        let (bar, _) = ui.allocate_exact_size(Vec2::new(width, TITLE_HEIGHT), Sense::hover());
        let mut left = ui.new_child(
            UiBuilder::new()
                .max_rect(bar.shrink2(Vec2::new(16.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        left.spacing_mut().item_spacing.x = 8.0;
        pen::text(&mut left, "Backups", theme.bold(13.0), theme.ink);
        if view.backups_read && !shown.is_empty() {
            let count = format!(
                "{} · {}",
                format::plural(shown.len() as u64, "backup"),
                format::megabytes(total_bytes)
            );
            pen::text(&mut left, count, theme.body(12.0), theme.muted);
        }
        if let Some(database) = &filter {
            let chip_text = format!("{database} ×");
            let chip = pen::chip(&mut left, &chip_text)
                .accessible_name(&chip_text)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Show the backups of every database");
            if chip.clicked() {
                state.databases.backups.filter = None;
            }
        }
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(bar.shrink2(Vec2::new(16.0, 0.0)))
                .layout(Layout::right_to_left(Align::Center)),
        );
        if right.add(PenButton::new("Open folder")).clicked() {
            core.send(Command::Open(OpenTarget::Folder(
                view.backups_folder.clone(),
            )));
        }
        if !view.backups_read {
            column_header(ui, &backup_columns());
            note_row(ui, "Reading the backups folder…");
            return;
        }
        if shown.is_empty() {
            note_row(ui, "No backups yet. Backup on a database row makes one.");
            return;
        }
        column_header(ui, &backup_columns());
        let limit = if state.databases.backups.show_all {
            shown.len()
        } else {
            BACKUPS_SHOWN
        };
        for backup in shown.iter().take(limit) {
            backup_row(ui, state, snapshot, core, view, running, backup);
        }
        if shown.len() > BACKUPS_SHOWN {
            let rect = row(ui);
            let mut cell = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let text = if state.databases.backups.show_all {
                format!("Show the newest {BACKUPS_SHOWN}")
            } else {
                format!("Show all ({})", shown.len())
            };
            if pen::link(&mut cell, &text, 12.0).clicked() {
                state.databases.backups.show_all = !state.databases.backups.show_all;
            }
        }
    });
    let card_state = &mut state.databases.backups;
    if card_state.scroll_frames > 0 {
        // Stops once the card is at the top (below the frame's padding), or where the page
        // cannot scroll further.
        let target = rect.with_min_y(rect.top() - f32::from(super::FRAME_PADDING));
        let arrived = (target.top() - ui.clip_rect().top()).abs() < 1.0;
        let stuck = card_state.scroll_last_top == Some(rect.top());
        card_state.scroll_last_top = Some(rect.top());
        if arrived || stuck {
            card_state.scroll_frames = 0;
            card_state.scroll_last_top = None;
            return;
        }
        card_state.scroll_frames -= 1;
        ui.ctx().request_repaint();
        // A jump, not an animation: the page moves at once to the card the click asked for.
        ui.scroll_to_rect_animation(
            target,
            Some(Align::TOP),
            egui::style::ScrollAnimation::none(),
        );
    }
}

/// Returns the Backups card's column titles and left edges.
fn backup_columns() -> [(&'static str, f32); 4] {
    [
        ("Database", 16.0),
        ("Made", MADE_COLUMN),
        ("Reason", REASON_COLUMN),
        ("Size", SIZE_COLUMN),
    ]
}

/// Draws one row of the Backups card: database, date and time, reason and size, and Restore,
/// Show in folder and Delete; while its Delete waits for a confirmation, the question with
/// Delete and Cancel instead.
///
/// * `ui` - the card.
/// * `state` - the UI state: the Delete waiting for its confirmation; Restore opens Import.
/// * `snapshot` - running backups and imports.
/// * `core` - for Show in folder and Delete.
/// * `view` - the instance.
/// * `running` - whether the instance runs and is not busy.
/// * `backup` - the backup.
fn backup_row(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
    running: bool,
    backup: &BackupInfo,
) {
    let theme = theme();
    let name = &view.instance.name;
    let rect = row(ui);
    let middle = rect.center().y;
    // A running instance lists its databases, so a backup of one that is gone says so.
    let exists = view
        .databases
        .iter()
        .any(|database| database.name == backup.database);
    let dropped = running && !exists;
    let painter = ui.painter();
    let dropped_galley =
        painter.layout_no_wrap("dropped".to_owned(), theme.body(11.0), theme.muted);
    let dropped_width = if dropped {
        dropped_galley.size().x + 6.0
    } else {
        0.0
    };
    // A long name ends in … before the Made column.
    let name_width = MADE_COLUMN - 16.0 - 8.0 - dropped_width;
    let mut job = egui::text::LayoutJob::simple(
        backup.database.clone(),
        theme.mono(13.0),
        theme.ink,
        name_width,
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let database_galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let database_width = database_galley.size().x;
    let painter = ui.painter();
    painter.galley(
        Pos2::new(rect.left() + 16.0, middle - database_galley.size().y / 2.0),
        database_galley,
        theme.ink,
    );
    if dropped {
        painter.galley(
            Pos2::new(
                rect.left() + 16.0 + database_width + 6.0,
                middle - dropped_galley.size().y / 2.0,
            ),
            dropped_galley,
            theme.muted,
        );
    }
    let confirming = state.databases.backups.confirm_delete.as_ref() == Some(&backup.path);
    painter.text(
        Pos2::new(rect.left() + MADE_COLUMN, middle),
        Align2::LEFT_CENTER,
        format!(
            "{}, {}",
            format::month_day(backup.made_ms),
            format::clock(backup.made_ms)
        ),
        theme.body(12.0),
        theme.ink2,
    );
    // While Delete waits for its confirmation, the question takes the place of the reason
    // and size.
    if let Some(reason) = backup.reason.filter(|_| !confirming) {
        painter.text(
            Pos2::new(rect.left() + REASON_COLUMN, middle),
            Align2::LEFT_CENTER,
            reason.label(),
            theme.body(12.0),
            theme.ink2,
        );
    }
    if !confirming {
        painter.text(
            Pos2::new(rect.left() + SIZE_COLUMN, middle),
            Align2::LEFT_CENTER,
            format::megabytes(backup.size_bytes),
            theme.body(12.0),
            theme.ink2,
        );
    }
    // A backup or import of the database writes into the backups folder meanwhile.
    let busy_task = if running_backup(snapshot, name, &backup.database).is_some() {
        Some(format!("the backup of {}", backup.database))
    } else if running_import(snapshot, name, &backup.database) {
        Some(format!("the import into {}", backup.database))
    } else {
        None
    };
    let file = backup
        .path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    row_buttons(ui, rect, |ui| {
        if confirming {
            if ui
                .add(PenButton::new("Cancel").size(ButtonSize::Row))
                .clicked()
            {
                state.databases.backups.confirm_delete = None;
            }
            let delete = PenButton::new("Delete")
                .kind(ButtonKind::Danger)
                .size(ButtonSize::Row)
                .enabled(busy_task.is_none());
            let delete = ui.add(delete).accessible_name(format!("Delete {file}"));
            if delete.clicked() {
                core.send(Command::DeleteBackup {
                    instance: name.clone(),
                    path: backup.path.clone(),
                });
                state.databases.backups.confirm_delete = None;
            }
            pen::text(ui, "Delete this backup file?", theme.body(12.0), theme.ink);
            return;
        }
        // Show in folder and Delete are icon buttons like the Components rows' folder button.
        let mut delete = ui
            .add(
                PenButton::new("")
                    .icon(icon::TRASH)
                    .kind(ButtonKind::DangerOutline)
                    .size(ButtonSize::RowSmall)
                    .min_width(ICON_BUTTON_WIDTH)
                    .enabled(busy_task.is_none()),
            )
            .accessible_name(format!("Delete {file}"));
        delete = if let Some(task) = &busy_task {
            delete.on_disabled_hover_text(format!("Wait for {task} to end"))
        } else {
            delete.on_hover_text("Delete this backup")
        };
        if delete.clicked() {
            state.databases.backups.confirm_delete = Some(backup.path.clone());
        }
        let show = ui
            .add(
                PenButton::new("")
                    .icon(icon::FOLDER)
                    .size(ButtonSize::RowSmall)
                    .min_width(ICON_BUTTON_WIDTH),
            )
            .accessible_name(format!("Show {file} in folder"))
            .on_hover_text("Show in folder");
        if show.clicked() {
            core.send(Command::Open(OpenTarget::ShowInFolder(backup.path.clone())));
        }
        let can_restore = running && exists && busy_task.is_none();
        let mut restore = ui.add(
            PenButton::new("Restore")
                .size(ButtonSize::Row)
                .enabled(can_restore),
        );
        restore = if !running {
            restore.on_disabled_hover_text("Start the instance first")
        } else if !exists {
            restore.on_disabled_hover_text(format!(
                "{} no longer exists. Create it with + Create database, then Restore.",
                backup.database
            ))
        } else if let Some(task) = &busy_task {
            restore.on_disabled_hover_text(format!("Wait for {task} to end"))
        } else {
            restore.on_hover_text("Import this backup into its database")
        };
        if restore.clicked() {
            state.dialogs.import_database = Some(import_database::Form::restore(
                name,
                &backup.database,
                &backup.path,
            ));
            state.dialog = Some(Dialog::ImportDatabase(
                name.clone(),
                Some(backup.database.clone()),
            ));
        }
    });
}

/// Draws the tooltip of a MongoDB database's Copy .env: what it copies, then the three lines
/// for Laravel with mongodb/laravel-mongodb (design updates AI.2).
///
/// * `ui` - the tooltip.
/// * `lines` - the lines, with the password masked.
fn env_tip(ui: &mut Ui, lines: &str) {
    let theme = theme();
    ui.spacing_mut().item_spacing.y = 2.0;
    pen::text(
        ui,
        "Copies the lines for Laravel with mongodb/laravel-mongodb:",
        theme.body(12.0),
        theme.ink2,
    );
    for line in lines.lines() {
        pen::text(ui, line, theme.mono(12.0), theme.ink);
    }
}

/// Returns whether a backup or import task is getting MongoDB Database Tools before its own
/// work.
///
/// * `task` - the task.
fn is_getting_tools(task: &Task) -> bool {
    task.step == GETTING_DATABASE_TOOLS_STEP
}

/// Returns the running backup of a database, if any.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
/// * `database` - the database.
fn running_backup<'a>(snapshot: &'a Snapshot, instance: &str, database: &str) -> Option<&'a Task> {
    snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Backup { instance: task_instance, database: task_database }
                if task_instance == instance && task_database == database)
    })
}

/// Returns whether an import into a database runs.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
/// * `database` - the database.
fn running_import(snapshot: &Snapshot, instance: &str, database: &str) -> bool {
    snapshot.tasks.iter().any(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Import { instance: task_instance, database: task_database, .. }
                if task_instance == instance && task_database == database)
    })
}

/// Draws the Users card: root, the users PenDevo made, and `pendevo_admin`; on PostgreSQL
/// `postgres` and the users PenDevo made; on MongoDB with authentication on the users
/// PenDevo made and `pendevo_admin`.
///
/// * `ui` - the detail area.
/// * `state` - the UI state; buttons open dialogs.
/// * `view` - the instance.
pub fn users_card(ui: &mut Ui, state: &mut UiState, view: &InstanceView) {
    let name = view.instance.name.clone();
    let running = view.state == ProcessState::Running && view.busy.is_none();
    card(ui, |ui| {
        title_bar(ui, "Users", |ui| {
            let create = PenButton::new("+ Create user").enabled(running);
            if ui.add(create).clicked() {
                state.dialog = Some(Dialog::CreateUser(name.clone()));
            }
        });
        column_header(ui, &[("User", 16.0), ("Access", SECOND_COLUMN)]);

        let is_postgres = view.instance.engine == Engine::Postgresql;
        if is_postgres {
            let rect = user_row(ui, SUPERUSER, "superuser · no password from this PC");
            fixed_note(ui, rect, "Used by PenDevo too");
        } else if view.instance.engine.is_mysql_family() {
            let root_access = if view.instance.root_password.is_some() {
                "all databases · password set"
            } else {
                "all databases · no password"
            };
            let rect = user_row(ui, "root", root_access);
            row_buttons(ui, rect, |ui| {
                let set = PenButton::new("Set password")
                    .size(ButtonSize::Row)
                    .enabled(running);
                if ui.add(set).clicked() {
                    state.dialog = Some(Dialog::RootPassword(name.clone()));
                }
            });
        }

        for user in &view.instance.users {
            let rect = user_row(ui, &user.name, &access_text(&user.access));
            row_buttons(ui, rect, |ui| {
                let delete = PenButton::new("")
                    .icon(icon::TRASH)
                    .kind(ButtonKind::DangerOutline)
                    .size(ButtonSize::RowSmall)
                    .min_width(ICON_BUTTON_WIDTH)
                    .enabled(running);
                let delete = ui
                    .add(delete)
                    .accessible_name(format!("Delete {}", user.name));
                let delete = if running {
                    delete.on_hover_text("Delete user")
                } else {
                    delete.on_disabled_hover_text("Start the instance first")
                };
                if delete.clicked() {
                    state.dialog = Some(Dialog::DeleteUser(name.clone(), user.name.clone()));
                }
                let reset = PenButton::new("Reset password")
                    .size(ButtonSize::Row)
                    .enabled(running);
                if ui.add(reset).clicked() {
                    state.dialog = Some(Dialog::ResetPassword(name.clone(), user.name.clone()));
                }
                let edit = PenButton::new("Edit access")
                    .size(ButtonSize::Row)
                    .enabled(running);
                if ui.add(edit).clicked() {
                    state.dialog = Some(Dialog::EditAccess(name.clone(), user.name.clone()));
                }
            });
        }

        if view.instance.engine.is_mysql_family() || view.instance.engine == Engine::Mongodb {
            let rect = user_row(ui, ADMIN_USER, "all · used by PenDevo itself");
            fixed_note(ui, rect, "Can't be changed");
        }
    });
}

/// Draws the Users card of a MongoDB instance with authentication off: its title says so,
/// and one line says who can connect, with Config as a link (design updates AI.3). There is
/// no + Create user.
///
/// * `ui` - the detail area.
/// * `state` - the UI state; Config opens the instance's config.
/// * `view` - the instance.
pub fn users_off_card(ui: &mut Ui, state: &mut UiState, view: &InstanceView) {
    let theme = theme();
    card(ui, |ui| {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TITLE_HEIGHT), Sense::hover());
        let painter = ui.painter();
        let title = painter.layout_no_wrap("Users".to_owned(), theme.bold(13.0), theme.ink);
        let title_width = title.size().x;
        painter.galley(
            Pos2::new(rect.left() + 16.0, rect.center().y - title.size().y / 2.0),
            title,
            theme.ink,
        );
        painter.text(
            Pos2::new(rect.left() + 16.0 + title_width + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            "· authentication off",
            theme.body(12.0),
            theme.muted,
        );
        painter.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            egui::Stroke::new(theme.stroke_line, theme.divider),
        );
        let mut clicked = false;
        egui::Frame::new()
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let words = "Anyone on this computer can connect without a user or password; nothing else can (it listens on 127.0.0.1 only). To give projects their own users and passwords, turn on Authentication in ";
                    for word in words.split_inclusive(' ') {
                        pen::text(ui, word, theme.body(13.0), theme.ink2);
                    }
                    if pen::link(ui, "Config", 13.0).clicked() {
                        clicked = true;
                    }
                    pen::text(ui, ".", theme.body(13.0), theme.ink2);
                });
            });
        if clicked {
            state.dialog = Some(Dialog::InstanceConfig(view.instance.name.clone()));
        }
    });
}

/// Draws a muted note at the right end of a user row that has no buttons.
///
/// * `ui` - the card.
/// * `rect` - the row.
/// * `text` - the note.
fn fixed_note(ui: &mut Ui, rect: Rect, text: &str) {
    let theme = theme();
    ui.painter().text(
        Pos2::new(rect.right() - 16.0, rect.center().y),
        Align2::RIGHT_CENTER,
        text,
        theme.body(11.0),
        theme.muted,
    );
}

/// Returns a user's access as the Users table shows it: "shop only", "shop, crm" or
/// "all databases".
///
/// * `access` - the access.
pub fn access_text(access: &Access) -> String {
    match access {
        Access::All => "all databases".to_owned(),
        Access::Databases(names) if names.is_empty() => "no databases".to_owned(),
        Access::Databases(names) if names.len() == 1 => format!("{} only", names[0]),
        Access::Databases(names) => names.join(", "),
    }
}

/// Draws a user row's name and access, and returns the row.
///
/// * `ui` - the card.
/// * `user` - the user name.
/// * `access` - the access text.
fn user_row(ui: &mut Ui, user: &str, access: &str) -> Rect {
    let theme = theme();
    let rect = row(ui);
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        user,
        theme.mono(13.0),
        theme.ink,
    );
    painter.text(
        Pos2::new(rect.left() + SECOND_COLUMN, rect.center().y),
        Align2::LEFT_CENTER,
        access,
        theme.body(12.0),
        theme.ink2,
    );
    rect
}

/// Draws the card of a Redis instance, which has no databases or users to manage, with its
/// password row when it has one.
///
/// * `ui` - the detail area.
/// * `view` - the instance.
pub fn redis_card(ui: &mut Ui, view: &InstanceView) {
    let theme = theme();
    let password = view.instance.config.password.as_ref();
    let text = if password.is_some() {
        "Redis keeps keys, not databases and users. Projects connect with the address below and this password."
    } else {
        "Redis keeps keys, not databases and users. Projects connect with the address below; there is no password. Set one in Config."
    };
    pen::card(Margin::symmetric(16, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text(ui, "Keys", theme.bold(13.0), theme.ink);
        ui.add_space(4.0);
        pen::wrapped(ui, text, theme.body(12.0), theme.ink2);
        if let Some(secret) = password {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                pen::text(ui, "Password", theme.bold(12.0), theme.ink);
                pen::text(ui, "••••••", theme.mono(12.0), theme.ink2);
                if ui
                    .add(PenButton::new("Copy").size(ButtonSize::Row))
                    .clicked()
                {
                    ui.ctx().copy_text(secret.reveal().unwrap_or_default());
                }
            });
        }
    });
}

/// Draws the line under the connection row while Adminer downloads: a spinner, "Downloading
/// Adminer · 60%" and Cancel (Cancelling… once clicked), at the right under the Adminer button.
///
/// * `ui` - the connection box.
/// * `core` - for the cancel.
/// * `task` - the Adminer download.
/// * `cancelling` - the tasks already asked to cancel.
fn adminer_progress(ui: &mut Ui, core: &CoreHandle, task: &Task, cancelling: &mut Cancelling) {
    let theme = theme();
    let label = match task.fraction() {
        Some(part) => format!(
            "Downloading Adminer · {}%",
            crate::ui::format::percent(part)
        ),
        None => "Downloading Adminer…".to_owned(),
    };
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, 20.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            cancel::link(ui, cancelling, core, task.id, 12.0);
            pen::text(ui, &label, theme.body(12.0), theme.muted);
            pen::spinner(ui, 14.0, theme.primary);
        },
    );
}

/// Returns whether a usable Adminer build is installed.
///
/// * `snapshot` - the installed builds.
pub fn adminer_installed(snapshot: &Snapshot) -> bool {
    snapshot
        .components
        .installed
        .iter()
        .any(|build| build.kind == ComponentKind::Adminer && build.is_usable())
}

/// Returns the running Adminer download, if any. Adminer has no Components tab, so the
/// Adminer button is the only place that shows it.
///
/// * `snapshot` - the tasks.
pub fn adminer_download(snapshot: &Snapshot) -> Option<&Task> {
    snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(
                &task.kind,
                TaskKind::Install {
                    kind: ComponentKind::Adminer,
                    ..
                }
            )
    })
}

/// Draws the connection box: who connects, the masked connection string, Copy, and for
/// the SQL engines the Adminer and HeidiSQL buttons (Install HeidiSQL when it is missing);
/// for MongoDB Open in Compass, or the Get Compass line when Compass is not installed
/// (design updates AI.6); then the 127.0.0.1 hint.
///
/// * `ui` - the detail area.
/// * `core` - for Adminer, HeidiSQL and Compass.
/// * `view` - the instance.
/// * `snapshot` - where HeidiSQL and Compass are, the Adminer build and its download.
/// * `cancelling` - the tasks already asked to cancel.
pub fn connection_box(
    ui: &mut Ui,
    core: &CoreHandle,
    view: &InstanceView,
    snapshot: &Snapshot,
    cancelling: &mut Cancelling,
) {
    let theme = theme();
    let instance = &view.instance;
    let is_sql = instance.engine.is_sql();
    let is_mongodb = instance.engine == Engine::Mongodb;
    let heidisql_installed = snapshot.heidisql.is_some();
    let adminer_ready = adminer_installed(snapshot);
    let adminer_task = adminer_download(snapshot);
    let mut database = instance.users.first().and_then(|user| match &user.access {
        Access::Databases(names) => names.first().cloned(),
        Access::All => None,
    });
    if is_mongodb && database.is_none() {
        // Without a user of its own, MongoDB's box shows its first database.
        database = view.databases.first().map(|info| info.name.clone());
    }
    let shown = connection::login_for(instance, database.as_deref(), false);
    let shown_url = connection::url(instance, &shown, database.as_deref());
    let label = if is_mongodb && shown.user.is_empty() {
        database.clone().unwrap_or_default()
    } else {
        shown.user
    };
    let running = view.state == ProcessState::Running;
    let compass = if is_mongodb {
        Some(compass_state(snapshot, view))
    } else {
        None
    };
    pen::card(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
        let width = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(width, 32.0), Layout::right_to_left(Align::Center), |ui| {
            if compass == Some(Compass::Installed) {
                let mut open = ui.add(PenButton::new("Open in Compass").enabled(running));
                if running {
                    open = open.on_hover_text("Opens MongoDB Compass with this connection");
                } else {
                    open = open.on_disabled_hover_text("Start the instance first");
                }
                if open.clicked() {
                    core.send(Command::OpenCompass {
                        instance: instance.name.clone(),
                        database: database.clone(),
                    });
                }
            }
            if is_sql {
                if heidisql_installed {
                    let heidi = PenButton::new("HeidiSQL").enabled(running);
                    if ui.add(heidi).clicked() {
                        core.send(Command::OpenHeidiSql(instance.name.clone()));
                    }
                } else if ui.add(PenButton::new("Install HeidiSQL")).clicked() {
                    core.send(Command::Open(OpenTarget::Url(HEIDISQL_DOWNLOAD.to_owned())));
                }
                if adminer_task.is_some() {
                    // The progress shows on its own line below, so the address keeps its room.
                    ui.add(PenButton::new("Adminer ↓").enabled(false))
                        .on_disabled_hover_text("Adminer is downloading; it opens when the download ends.");
                } else {
                    let label = if adminer_ready { "Adminer" } else { "Adminer ↓" };
                    let mut adminer = ui.add(PenButton::new(label).enabled(running));
                    if !running {
                        adminer = adminer.on_disabled_hover_text("Start the instance first");
                    } else if !adminer_ready {
                        adminer = adminer.on_hover_text(
                            "Downloads Adminer first (about 0.5 MB), then opens it. Manage it in Components.",
                        );
                    }
                    if adminer.clicked() {
                        core.send(Command::OpenAdminer(instance.name.clone()));
                    }
                }
            }
            if ui.add(PenButton::new("Copy")).clicked() {
                let login = connection::login_for(instance, database.as_deref(), true);
                ui.ctx()
                    .copy_text(connection::url(instance, &login, database.as_deref()));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if (is_sql || is_mongodb) && !label.is_empty() {
                    pen::text(ui, &label, theme.bold(12.0), theme.ink);
                }
                let room = ui.available_width() - 8.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(room, 30.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(6), theme.subtle);
                let mut job = egui::text::LayoutJob::simple(
                    shown_url.clone(),
                    theme.mono(12.0),
                    theme.ink2,
                    rect.width() - 20.0,
                );
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                ui.painter().galley(
                    Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
                    galley,
                    theme.ink2,
                );
            });
        });
        if is_sql && let Some(task) = adminer_task {
            ui.add_space(8.0);
            adminer_progress(ui, core, task, cancelling);
        }
        match compass {
            Some(Compass::Missing) => {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    pen::text(
                        ui,
                        "Browse your data with MongoDB Compass, MongoDB's free app.",
                        theme.body(12.0),
                        theme.muted,
                    );
                    if external_link(ui, "Get Compass").clicked() {
                        core.send(Command::Open(OpenTarget::Url(COMPASS_DOWNLOAD.to_owned())));
                    }
                });
            }
            Some(Compass::TooOld) => {
                ui.add_space(8.0);
                pen::text(
                    ui,
                    "Compass needs MongoDB 7.0 or newer.",
                    theme.body(12.0),
                    theme.muted,
                );
            }
            Some(Compass::Installed) | None => {}
        }
        ui.add_space(8.0);
        pen::wrapped(
            ui,
            "Connect to 127.0.0.1, not localhost: on Windows localhost can try IPv6 first, where the server does not listen.",
            theme.body(12.0),
            theme.muted,
        );
    });
}

/// Draws a 12-point link followed by a painted ↗ (the fonts have no such arrow), with the
/// download page as its tooltip.
///
/// * `ui` - a horizontal layout.
/// * `text` - the link text.
///
/// Returns the response of the link and its arrow together.
fn external_link(ui: &mut Ui, text: &str) -> egui::Response {
    let theme = theme();
    ui.spacing_mut().item_spacing.x = 3.0;
    let link = pen::link(ui, text, 12.0);
    let (rect, arrow) = ui.allocate_exact_size(Vec2::new(9.0, 12.0), Sense::click());
    let color = if link.hovered() || arrow.hovered() {
        theme.primary_dark
    } else {
        theme.primary
    };
    let stroke = egui::Stroke::new(1.2, color);
    let bottom_left = Pos2::new(rect.left() + 1.0, rect.center().y + 3.5);
    let top_right = Pos2::new(rect.right() - 1.0, rect.center().y - 3.5);
    let painter = ui.painter();
    painter.line_segment([bottom_left, top_right], stroke);
    painter.line_segment(
        [top_right, Pos2::new(top_right.x - 4.5, top_right.y)],
        stroke,
    );
    painter.line_segment(
        [top_right, Pos2::new(top_right.x, top_right.y + 4.5)],
        stroke,
    );
    let arrow = arrow.on_hover_cursor(egui::CursorIcon::PointingHand);
    link.union(arrow).on_hover_text(COMPASS_DOWNLOAD)
}

/// What the connection box of a MongoDB instance offers for MongoDB Compass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compass {
    /// Compass is installed: Open in Compass.
    Installed,
    /// Compass is not installed: the Get Compass line.
    Missing,
    /// The instance runs a MongoDB older than 7.0, which Compass does not connect to.
    TooOld,
}

/// Returns what the connection box offers for MongoDB Compass.
///
/// * `snapshot` - where Compass is, and the installed builds for the instance's version.
/// * `view` - the MongoDB instance.
fn compass_state(snapshot: &Snapshot, view: &InstanceView) -> Compass {
    let version = snapshot
        .components
        .version_of(view.instance.engine.component(), &view.instance.version);
    let too_old = major(&version)
        .parse::<u32>()
        .is_ok_and(|number| number < COMPASS_OLDEST_MAJOR);
    if too_old {
        Compass::TooOld
    } else if snapshot.compass.is_some() {
        Compass::Installed
    } else {
        Compass::Missing
    }
}

/// Draws a white card with no padding; rows reach its edges.
///
/// * `ui` - the detail area.
/// * `content` - draws the title bar and the rows.
///
/// Returns the card's rectangle.
pub(super) fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) -> Rect {
    pen::card(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            content(ui);
        })
        .response
        .rect
}

/// Draws a card's title bar: the bold title and buttons on the right.
///
/// * `ui` - the card.
/// * `title` - the title.
/// * `buttons` - draws the buttons, right to left.
fn title_bar(ui: &mut Ui, title: &str, buttons: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TITLE_HEIGHT), Sense::hover());
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        theme.bold(13.0),
        theme.ink,
    );
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 8.0;
    buttons(&mut right);
}

/// Draws a table's grey column header.
///
/// * `ui` - the card.
/// * `columns` - each column's title and left edge.
pub(super) fn column_header(ui: &mut Ui, columns: &[(&str, f32)]) {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, HEADER_HEIGHT), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, theme.subtle);
    painter.line_segment([rect.left_top(), rect.right_top()], theme.line_stroke());
    for (title, left) in columns {
        painter.text(
            Pos2::new(rect.left() + left, rect.center().y),
            Align2::LEFT_CENTER,
            *title,
            theme.body(12.0),
            theme.muted,
        );
    }
}

/// Allocates a table row with a line above it and returns its rectangle.
///
/// * `ui` - the card.
pub(super) fn row(ui: &mut Ui) -> Rect {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(theme.stroke_line, theme.divider),
    );
    rect
}

/// Draws a row with only a grey note.
///
/// * `ui` - the card.
/// * `text` - the note.
pub(super) fn note_row(ui: &mut Ui, text: &str) {
    let theme = theme();
    let rect = row(ui);
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme.body(12.0),
        theme.muted,
    );
}

/// Lays out a row's buttons from the right.
///
/// * `ui` - the card.
/// * `rect` - the row.
/// * `buttons` - draws the buttons, right to left.
///
/// Returns the left edge of the buttons.
pub(super) fn row_buttons(ui: &mut Ui, rect: Rect, buttons: impl FnOnce(&mut Ui)) -> f32 {
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 6.0;
    buttons(&mut right);
    right.min_rect().left()
}
