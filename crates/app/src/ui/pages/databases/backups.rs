// 2.1bk, 2.1bkf, 2.1sb: the Backups card of an instance, and the parts the Meilisearch Backups
// card shares.

//! The Backups card (design updates AJ): every PenDevo backup of an instance, newest first,
//! also those of databases that were dropped, with Restore, Show in folder and Delete. The
//! Meilisearch Backups card (`search.rs`) lists dumps instead, with the same title bar, Show
//! all row and Delete and Show in folder buttons.

use eframe::egui::{self, Align, Align2, Layout, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    BackupInfo, Command, CoreHandle, InstanceView, OpenTarget, ProcessState, Snapshot, Task,
    TaskKind, TaskState,
};

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::import_database;
use crate::ui::format;
use crate::ui::pages::databases::BackupsCardState;
use crate::ui::pages::databases::tables::{
    ICON_BUTTON_WIDTH, TITLE_HEIGHT, card, column_header, note_row, row, row_buttons,
};
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// For how many frames at most a click on a date scrolls the page to the Backups card: a page
/// drawn for the first time only knows its height after a frame, and the scroll area takes a
/// few frames to get there.
pub(super) const SCROLL_FRAMES: u8 = 30;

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
    let count = (view.backups_read && !shown.is_empty())
        .then(|| count_text(shown.len(), "backup", shown.iter().copied()));
    let rect = card(ui, |ui| {
        // Title, count and filter chip on the left; Open folder on the right.
        title_bar(
            ui,
            count,
            |left| {
                if let Some(database) = &filter {
                    filter_chip(left, &mut state.databases.backups, database);
                }
            },
            |right| open_folder_button(right, core, view),
        );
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
        for backup in shown
            .iter()
            .take(shown_count(&state.databases.backups, shown.len()))
        {
            backup_row(ui, state, snapshot, core, view, running, backup);
        }
        show_all_row(ui, &mut state.databases.backups.show_all, shown.len());
    });
    scroll_to_card(ui, &mut state.databases.backups, rect);
}

/// Returns the count line of a Backups card's title: how many and their size together.
///
/// * `count` - how many backups are shown.
/// * `noun` - "backup" or "dump".
/// * `backups` - the backups shown.
///
/// Returns the line, such as "12 backups · 640 MB".
pub(super) fn count_text<'a>(
    count: usize,
    noun: &str,
    backups: impl Iterator<Item = &'a BackupInfo>,
) -> String {
    let total_bytes: u64 = backups.map(|backup| backup.size_bytes).sum();
    format!(
        "{} · {}",
        format::plural(count as u64, noun),
        format::megabytes(total_bytes)
    )
}

/// Draws a Backups card's title bar: "Backups", its count line and more on the left, and
/// buttons on the right.
///
/// * `ui` - the card.
/// * `count` - the count line, if the card shows one.
/// * `more` - draws what follows the count on the left, left to right.
/// * `buttons` - draws the buttons, right to left.
pub(super) fn title_bar(
    ui: &mut Ui,
    count: Option<String>,
    more: impl FnOnce(&mut Ui),
    buttons: impl FnOnce(&mut Ui),
) {
    let theme = theme();
    let width = ui.available_width();
    let (bar, _) = ui.allocate_exact_size(Vec2::new(width, TITLE_HEIGHT), Sense::hover());
    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(bar.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    left.spacing_mut().item_spacing.x = 8.0;
    pen::text(&mut left, "Backups", theme.bold(13.0), theme.ink);
    if let Some(count) = count {
        pen::text(&mut left, count, theme.body(12.0), theme.muted);
    }
    more(&mut left);
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(bar.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 8.0;
    buttons(&mut right);
}

/// Draws the chip of the database the Backups card is filtered to; a click shows every
/// database again.
///
/// * `ui` - the title bar, left to right.
/// * `card_state` - the card's state; the click clears its filter.
/// * `database` - the database it is filtered to.
fn filter_chip(ui: &mut Ui, card_state: &mut BackupsCardState, database: &str) {
    let chip_text = format!("{database} ×");
    let chip = pen::chip(ui, &chip_text)
        .accessible_name(&chip_text)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Show the backups of every database");
    if chip.clicked() {
        card_state.filter = None;
    }
}

/// Draws Open folder, which opens the instance's backups folder.
///
/// * `ui` - the title bar, right to left.
/// * `core` - for the open.
/// * `view` - the instance.
pub(super) fn open_folder_button(ui: &mut Ui, core: &CoreHandle, view: &InstanceView) {
    if ui.add(PenButton::new("Open folder")).clicked() {
        core.send(Command::Open(OpenTarget::Folder(
            view.backups_folder.clone(),
        )));
    }
}

/// Returns how many backups a Backups card lists: all after Show all, otherwise the newest
/// [`BACKUPS_SHOWN`].
///
/// * `card_state` - the card's state.
/// * `total` - how many backups there are.
///
/// Returns the number of rows.
pub(super) fn shown_count(card_state: &BackupsCardState, total: usize) -> usize {
    if card_state.show_all {
        total
    } else {
        BACKUPS_SHOWN
    }
}

/// Draws the Show all (or Show the newest) row under a long list of backups; nothing when
/// the list is short.
///
/// * `ui` - the card.
/// * `show_all` - whether every backup is shown; the link switches it.
/// * `total` - how many backups there are.
pub(super) fn show_all_row(ui: &mut Ui, show_all: &mut bool, total: usize) {
    if total <= BACKUPS_SHOWN {
        return;
    }
    let rect = row(ui);
    let mut cell = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let text = if *show_all {
        format!("Show the newest {BACKUPS_SHOWN}")
    } else {
        format!("Show all ({total})")
    };
    if pen::link(&mut cell, &text, 12.0).clicked() {
        *show_all = !*show_all;
    }
}

/// Scrolls the page to the Backups card after a click on a date, for a few frames until the
/// card is at the top or the page cannot scroll further.
///
/// * `ui` - the detail area.
/// * `card_state` - the card's state: the frames left and where the card was last.
/// * `rect` - the card.
fn scroll_to_card(ui: &mut Ui, card_state: &mut BackupsCardState, rect: Rect) {
    if card_state.scroll_frames == 0 {
        return;
    }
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

/// Returns the Backups card's column titles and left edges.
///
/// Returns each column's title and left edge.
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
    let name = &view.instance.name;
    let rect = row(ui);
    // A running instance lists its databases, so a backup of one that is gone says so.
    let exists = view
        .databases
        .iter()
        .any(|database| database.name == backup.database);
    let confirming = state.databases.backups.confirm_delete.as_ref() == Some(&backup.path);
    backup_cells(ui, rect, backup, running && !exists, confirming);
    let busy_task = busy_task(snapshot, name, &backup.database);
    let file = file_name(backup);
    row_buttons(ui, rect, |ui| {
        if confirming {
            delete_question(ui, state, core, name, backup, busy_task.is_none());
            return;
        }
        let delete = delete_icon(ui, &file, busy_task.is_none());
        let delete = if let Some(task) = &busy_task {
            delete.on_disabled_hover_text(format!("Wait for {task} to end"))
        } else {
            delete.on_hover_text("Delete this backup")
        };
        if delete.clicked() {
            state.databases.backups.confirm_delete = Some(backup.path.clone());
        }
        show_in_folder_icon(ui, core, backup, &file);
        restore_button(
            ui,
            state,
            name,
            backup,
            running,
            exists,
            busy_task.as_deref(),
        );
    });
}

/// Draws the cells of a Backups card row: the database (with "dropped" after it when it is
/// gone), the date and time, and the reason and size unless Delete waits for its
/// confirmation.
///
/// * `ui` - the card.
/// * `rect` - the row.
/// * `backup` - the backup.
/// * `dropped` - whether its database no longer exists.
/// * `confirming` - whether its Delete waits for its confirmation.
fn backup_cells(ui: &mut Ui, rect: Rect, backup: &BackupInfo, dropped: bool, confirming: bool) {
    let theme = theme();
    let middle = rect.center().y;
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
    painter.text(
        Pos2::new(rect.left() + MADE_COLUMN, middle),
        Align2::LEFT_CENTER,
        made_text(backup),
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
}

/// Returns what writes into the backups folder for a database meanwhile: its backup or an
/// import into it.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
/// * `database` - the database.
///
/// Returns the task in words ("the backup of shop"), or `None` when nothing runs.
fn busy_task(snapshot: &Snapshot, instance: &str, database: &str) -> Option<String> {
    if running_backup(snapshot, instance, database).is_some() {
        Some(format!("the backup of {database}"))
    } else if running_import(snapshot, instance, database).is_some() {
        Some(format!("the import into {database}"))
    } else {
        None
    }
}

/// Draws Restore of a Backups card row, which opens Import with the backup as its source.
///
/// * `ui` - the row's buttons, right to left.
/// * `state` - the UI state; Restore opens Import.
/// * `instance` - the instance.
/// * `backup` - the backup.
/// * `running` - whether the instance runs and is not busy.
/// * `exists` - whether the backup's database still exists.
/// * `busy_task` - what writes into the backups folder for the database meanwhile.
fn restore_button(
    ui: &mut Ui,
    state: &mut UiState,
    instance: &str,
    backup: &BackupInfo,
    running: bool,
    exists: bool,
    busy_task: Option<&str>,
) {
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
    } else if let Some(task) = busy_task {
        restore.on_disabled_hover_text(format!("Wait for {task} to end"))
    } else {
        restore.on_hover_text("Import this backup into its database")
    };
    if restore.clicked() {
        state.dialogs.import_database = Some(import_database::Form::restore(
            instance,
            &backup.database,
            &backup.path,
        ));
        state.dialog = Some(Dialog::ImportDatabase(
            instance.to_owned(),
            Some(backup.database.clone()),
        ));
    }
}

/// Returns the file name of a backup.
///
/// * `backup` - the backup.
///
/// Returns its file name, or an empty text when its path has none.
pub(super) fn file_name(backup: &BackupInfo) -> String {
    backup
        .path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Returns when a backup was made, as its row shows it.
///
/// * `backup` - the backup.
///
/// Returns the date and time, such as "Nov 29, 10:12".
pub(super) fn made_text(backup: &BackupInfo) -> String {
    format!(
        "{}, {}",
        format::month_day(backup.made_ms),
        format::clock(backup.made_ms)
    )
}

/// Draws the question of a Delete waiting for its confirmation: Cancel, Delete and "Delete
/// this backup file?".
///
/// * `ui` - the row's buttons, right to left.
/// * `state` - the UI state; both buttons end the question.
/// * `core` - for the delete.
/// * `instance` - the instance.
/// * `backup` - the backup.
/// * `enabled` - whether Delete can run now.
pub(super) fn delete_question(
    ui: &mut Ui,
    state: &mut UiState,
    core: &CoreHandle,
    instance: &str,
    backup: &BackupInfo,
    enabled: bool,
) {
    let theme = theme();
    if ui
        .add(PenButton::new("Cancel").size(ButtonSize::Row))
        .clicked()
    {
        state.databases.backups.confirm_delete = None;
    }
    let delete = PenButton::new("Delete")
        .kind(ButtonKind::Danger)
        .size(ButtonSize::Row)
        .enabled(enabled);
    let delete = ui
        .add(delete)
        .accessible_name(format!("Delete {}", file_name(backup)));
    if delete.clicked() {
        core.send(Command::DeleteBackup {
            instance: instance.to_owned(),
            path: backup.path.clone(),
        });
        state.databases.backups.confirm_delete = None;
    }
    pen::text(ui, "Delete this backup file?", theme.body(12.0), theme.ink);
}

/// Draws the trash button of a backup row, like the Components rows' folder button. The
/// caller adds its tooltip.
///
/// * `ui` - the row's buttons, right to left.
/// * `file` - the backup's file name, for the accessible name.
/// * `enabled` - whether a delete can start now.
///
/// Returns the button's response.
pub(super) fn delete_icon(ui: &mut Ui, file: &str, enabled: bool) -> egui::Response {
    ui.add(
        PenButton::new("")
            .icon(icon::TRASH)
            .kind(ButtonKind::DangerOutline)
            .size(ButtonSize::RowSmall)
            .min_width(ICON_BUTTON_WIDTH)
            .enabled(enabled),
    )
    .accessible_name(format!("Delete {file}"))
}

/// Draws the folder button of a backup row, which shows the file in Explorer.
///
/// * `ui` - the row's buttons, right to left.
/// * `core` - for the open.
/// * `backup` - the backup.
/// * `file` - its file name, for the accessible name.
pub(super) fn show_in_folder_icon(ui: &mut Ui, core: &CoreHandle, backup: &BackupInfo, file: &str) {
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
}

/// Returns the running backup of a database, if any.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
/// * `database` - the database.
///
/// Returns the backup's task.
pub fn running_backup<'a>(
    snapshot: &'a Snapshot,
    instance: &str,
    database: &str,
) -> Option<&'a Task> {
    snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Backup { instance: task_instance, database: task_database }
                if task_instance == instance && task_database == database)
    })
}

/// Returns the newest running import into a database, if any.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
/// * `database` - the database.
///
/// Returns the import's task.
pub fn running_import<'a>(
    snapshot: &'a Snapshot,
    instance: &str,
    database: &str,
) -> Option<&'a Task> {
    snapshot.tasks.iter().rev().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Import { instance: task_instance, database: task_database, .. }
                if task_instance == instance && task_database == database)
    })
}
