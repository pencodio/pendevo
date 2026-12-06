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
    Command, CoreHandle, DROPPING_STEP, DatabaseInfo, GETTING_DATABASE_TOOLS_STEP, InstanceView,
    ProcessState, Snapshot, Task,
};
use pendevo_core::databases::admin::{ADMIN_USER, Access};
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::postgres::SUPERUSER;

use crate::app::{Dialog, UiState};
use crate::ui::format;
use crate::ui::pages::databases::backups::{self, running_backup, running_import};
use crate::ui::pages::databases::connection;
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// What the tooltip of a MongoDB database's Copy .env says first: the three lines are for
/// Laravel with mongodb/laravel-mongodb (design updates AI.2).
const MONGODB_ENV_INTRO: &str = "Copies the lines for Laravel with mongodb/laravel-mongodb:";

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
    let importing = running_import(snapshot, name, database.name).is_some();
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
                card.scroll_frames = backups::SCROLL_FRAMES;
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
            copy_env.show_tooltip_ui(|ui| connection::env_tip(ui, MONGODB_ENV_INTRO, &lines));
        }
        copy_env = copy_env.on_hover_ui(|ui| connection::env_tip(ui, MONGODB_ENV_INTRO, &lines));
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

/// Returns whether a backup or import task is getting MongoDB Database Tools before its own
/// work.
///
/// * `task` - the task.
fn is_getting_tools(task: &Task) -> bool {
    task.step == GETTING_DATABASE_TOOLS_STEP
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
