// 2.1s, 2.1sb: a Meilisearch instance's Indexes card, connection box and Backups card.

//! The cards of a Meilisearch instance (design updates AO.3 to AO.7): its indexes, read only;
//! the connection box with the URL, Copy .env for Laravel Scout, Open dashboard and the master
//! key; and the Backups card, whose dumps hold the whole instance, with Restore asking in a
//! red box before it replaces all data.

use std::path::PathBuf;

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Sense, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    BackupInfo, Command, CoreHandle, InstanceStatus, InstanceView, OpenTarget, ProcessState,
    Snapshot, TaskKind, TaskState,
};
use pendevo_core::databases::backup::MEILISEARCH_DUMP_SUBJECT;
use pendevo_core::runtime::meilisearch::is_meilisearch_dump;

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pages::databases::connection;
use crate::ui::pages::databases::tables;
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Left edge of the Indexes card's Documents column, from the card's left edge.
const DOCUMENTS_COLUMN: f32 = 224.0;

/// Left edge of the Backups card's Reason column, from the card's left edge.
const REASON_COLUMN: f32 = 174.0;

/// Left edge of the Backups card's Size column, from the card's left edge.
const SIZE_COLUMN: f32 = 312.0;

/// Width of the labels of the connection box (URL, Master key).
const LABEL_WIDTH: f32 = 78.0;

/// What the master key looks like on screen until it is copied.
const KEY_MASK: &str = "••••••••••••••••••••••••";

/// A Restore waiting for its confirmation in the red box (design updates AO.7). Only one
/// asks at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreAsk {
    pub instance: String,
    /// The `.dump` file to import.
    pub dump: PathBuf,
    /// The dump as the box names it: "the dump of Nov 29, 10:12" or "the dump shop.dump".
    pub what: String,
    /// The dump is a file picked with Restore from file…, not a row of the card: the box
    /// shows at the top of the list.
    pub from_file: bool,
    /// Make a dump of the data as it is now first; ticked when the box opens.
    pub backup_first: bool,
}

/// Returns "1 index" or "3 indexes".
///
/// * `count` - the number of indexes.
pub fn index_count(count: usize) -> String {
    if count == 1 {
        "1 index".to_owned()
    } else {
        format!("{count} indexes")
    }
}

/// Draws the Indexes card (design updates AO.4): one row per index with its document count,
/// read only, or a line saying why there is none.
///
/// * `ui` - the detail area.
/// * `view` - the Meilisearch instance.
pub fn indexes_card(ui: &mut Ui, view: &InstanceView) {
    let theme = theme();
    let running = view.state == ProcessState::Running && view.busy.is_none();
    tables::card(ui, |ui| {
        let width = ui.available_width();
        let (bar, _) =
            ui.allocate_exact_size(Vec2::new(width, tables::TITLE_HEIGHT), Sense::hover());
        let mut left = ui.new_child(
            UiBuilder::new()
                .max_rect(bar.shrink2(Vec2::new(16.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        left.spacing_mut().item_spacing.x = 8.0;
        pen::text(&mut left, "Indexes", theme.bold(13.0), theme.ink);
        if running && !view.indexes.is_empty() {
            let documents: u64 = view.indexes.iter().map(|index| index.documents).sum();
            let count = format!(
                "{} · {}",
                index_count(view.indexes.len()),
                document_count(documents)
            );
            pen::text(&mut left, count, theme.body(12.0), theme.muted);
        }
        if view.status == InstanceStatus::Restoring {
            tables::note_row(ui, "Importing the dump…");
            return;
        }
        if !running {
            tables::note_row(ui, "Start the instance to see its indexes.");
            return;
        }
        if view.indexes.is_empty() {
            tables::note_row(
                ui,
                "No indexes yet. Laravel Scout makes them when you import or save a searchable model.",
            );
            return;
        }
        tables::column_header(ui, &[("Name", 16.0), ("Documents", DOCUMENTS_COLUMN)]);
        for index in &view.indexes {
            let rect = tables::row(ui);
            let middle = rect.center().y;
            let mut job = egui::text::LayoutJob::simple(
                index.name.clone(),
                theme.mono(13.0),
                theme.ink,
                DOCUMENTS_COLUMN - 16.0 - 8.0,
            );
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            job.wrap.overflow_character = Some('…');
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            let painter = ui.painter();
            painter.galley(
                Pos2::new(rect.left() + 16.0, middle - galley.size().y / 2.0),
                galley,
                theme.ink,
            );
            painter.text(
                Pos2::new(rect.left() + DOCUMENTS_COLUMN, middle),
                Align2::LEFT_CENTER,
                thousands(index.documents),
                theme.body(13.0),
                theme.ink2,
            );
        }
        let top = ui.cursor().top();
        ui.painter().line_segment(
            [Pos2::new(bar.left(), top), Pos2::new(bar.right(), top)],
            egui::Stroke::new(theme.stroke_line, theme.divider),
        );
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                dialogs::paragraph(
                    ui,
                    &[
                        (
                            "Read only. Laravel Scout makes and fills the indexes (",
                            Part::Plain,
                        ),
                        ("php artisan scout:import", Part::Code),
                        ("); browse and search them in the dashboard.", Part::Plain),
                    ],
                    12.0,
                    theme.muted,
                    theme.ink2,
                );
            });
    });
}

/// Returns "1 document" or "12,480 documents".
///
/// * `count` - the number of documents.
fn document_count(count: u64) -> String {
    if count == 1 {
        "1 document".to_owned()
    } else {
        format!("{} documents", thousands(count))
    }
}

/// Returns a number with commas between thousands: 12480 gives "12,480".
///
/// * `number` - the number.
pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Draws the connection box of a Meilisearch instance (design updates AO.5): the URL with
/// Copy, Copy .env and Open dashboard, the masked master key with Copy while it is on, the
/// line about the key, and the 127.0.0.1 hint.
///
/// * `ui` - the detail area.
/// * `state` - the UI state: the Config link opens Instance config; the design preview pins
///   the Copy .env tooltip.
/// * `core` - for Open dashboard.
/// * `view` - the Meilisearch instance.
pub fn connection_box(ui: &mut Ui, state: &mut UiState, core: &CoreHandle, view: &InstanceView) {
    let theme = theme();
    let instance = &view.instance;
    let running = view.state == ProcessState::Running && view.busy.is_none();
    let address = connection::url(
        instance,
        &connection::login_for(instance, None, false),
        None,
    );
    let key = instance.default_password().cloned();
    let pinned_tip = state.databases.preview_env_tip.as_deref() == Some(instance.name.as_str());
    let mut open_config = false;
    pen::card(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(width, 32.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                let mut dashboard = ui.add(
                    PenButton::new("Open dashboard")
                        .trailing_icon(icon::ARROW_UP_RIGHT)
                        .enabled(running),
                );
                dashboard = if running {
                    dashboard.on_hover_text(format!("Opens {address} in the browser"))
                } else {
                    dashboard.on_disabled_hover_text("Start the instance first")
                };
                if dashboard.clicked() {
                    core.send(Command::Open(OpenTarget::Url(address.clone())));
                }
                let shown = connection::meilisearch_env_lines(instance, false);
                let mut copy_env = ui.add(PenButton::new("Copy .env"));
                if pinned_tip {
                    copy_env.show_tooltip_ui(|ui| env_tip(ui, &shown));
                }
                copy_env = copy_env.on_hover_ui(|ui| env_tip(ui, &shown));
                if copy_env.clicked() {
                    ui.ctx()
                        .copy_text(connection::meilisearch_env_lines(instance, true));
                }
                let copy = ui.add(PenButton::new("Copy")).accessible_name("Copy URL");
                if copy.clicked() {
                    ui.ctx().copy_text(address.clone());
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    row_label(ui, "URL");
                    code_box(ui, &address);
                });
            },
        );
        if let Some(secret) = &key {
            ui.add_space(8.0);
            ui.allocate_ui_with_layout(
                Vec2::new(width, 32.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    let copy = ui
                        .add(PenButton::new("Copy"))
                        .accessible_name("Copy the master key");
                    if copy.clicked() {
                        ui.ctx().copy_text(secret.reveal().unwrap_or_default());
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        row_label(ui, "Master key");
                        code_box(ui, KEY_MASK);
                    });
                },
            );
        }
        ui.add_space(8.0);
        if key.is_some() {
            dialogs::paragraph(
                ui,
                &[
                    ("Projects send this key (", Part::Plain),
                    ("MEILISEARCH_KEY", Part::Code),
                    (" in Copy .env); the dashboard asks for it once.", Part::Plain),
                ],
                12.0,
                theme.muted,
                theme.ink2,
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                pen::wrapped(
                    ui,
                    "Master key off: anyone on this computer can read and change every index without a key; nothing else can (it listens on 127.0.0.1 only). Turn it on in ",
                    theme.body(12.0),
                    theme.muted,
                );
                if pen::link(ui, "Config", 12.0).clicked() {
                    open_config = true;
                }
                pen::text(ui, ".", theme.body(12.0), theme.muted);
            });
        }
        ui.add_space(8.0);
        pen::wrapped(
            ui,
            "Connect to 127.0.0.1, not localhost: on Windows localhost can try IPv6 first, where the server does not listen.",
            theme.body(12.0),
            theme.muted,
        );
    });
    if open_config {
        state.dialog = Some(Dialog::InstanceConfig(instance.name.clone()));
    }
}

/// Draws the bold label at the left of a connection box row.
///
/// * `ui` - the row, left to right.
/// * `text` - the label.
fn row_label(ui: &mut Ui, text: &str) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_WIDTH, 30.0), Sense::hover());
    ui.painter().text(
        Pos2::new(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme.bold(13.0),
        theme.ink,
    );
}

/// Draws a grey box with a value in the mono font, filling the room left in the row.
///
/// * `ui` - the row, left to right.
/// * `text` - the value.
fn code_box(ui: &mut Ui, text: &str) {
    let theme = theme();
    let room = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(room.max(40.0), 30.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), theme.subtle);
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        theme.mono(12.0),
        theme.ink2,
        rect.width() - 16.0,
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(
        Pos2::new(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        theme.ink2,
    );
}

/// Draws the tooltip of Copy .env: what it copies, then the Laravel Scout lines.
///
/// * `ui` - the tooltip.
/// * `lines` - the lines, with the key masked.
fn env_tip(ui: &mut Ui, lines: &str) {
    let theme = theme();
    ui.spacing_mut().item_spacing.y = 2.0;
    pen::text(
        ui,
        "Copies the lines for Laravel Scout with meilisearch/meilisearch-php:",
        theme.body(12.0),
        theme.ink2,
    );
    for line in lines.lines() {
        pen::text(ui, line, theme.mono(12.0), theme.ink);
    }
}

/// Returns whether a Backup (a dump) of the instance runs.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
fn dump_runs(snapshot: &Snapshot, instance: &str) -> bool {
    snapshot.tasks.iter().any(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Backup { instance: task_instance, database }
                if task_instance == instance && database == MEILISEARCH_DUMP_SUBJECT)
    })
}

/// Draws the Backups card of a Meilisearch instance (design updates AO.6): its dumps, newest
/// first, with Restore, Show in folder and Delete; Open folder, Restore from file… and Backup
/// in the title bar; a greyed "Backing up…" row while a dump is made; and the red box of a
/// Restore waiting for its confirmation (AO.7).
///
/// * `ui` - the detail area.
/// * `state` - the UI state: Show all, the Delete and the Restore waiting for their
///   confirmation.
/// * `snapshot` - the running Backup.
/// * `core` - for Backup, Restore, Show in folder, Open folder and Delete.
/// * `view` - the Meilisearch instance.
pub fn backups_card(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
) {
    let theme = theme();
    let name = view.instance.name.clone();
    let backing_up = dump_runs(snapshot, &name);
    let restoring = view.status == InstanceStatus::Restoring;
    // Restore works on a stopped instance too; nothing runs while the instance is busy.
    let idle = view.busy.is_none() && !backing_up;
    let can_backup = idle && view.state == ProcessState::Running;
    let total_bytes: u64 = view.backups.iter().map(|backup| backup.size_bytes).sum();
    let mut ask = state
        .databases
        .restore
        .take()
        .filter(|ask| ask.instance == name);
    tables::card(ui, |ui| {
        let width = ui.available_width();
        let (bar, _) =
            ui.allocate_exact_size(Vec2::new(width, tables::TITLE_HEIGHT), Sense::hover());
        let mut left = ui.new_child(
            UiBuilder::new()
                .max_rect(bar.shrink2(Vec2::new(16.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        left.spacing_mut().item_spacing.x = 8.0;
        pen::text(&mut left, "Backups", theme.bold(13.0), theme.ink);
        if view.backups_read && !view.backups.is_empty() {
            let count = format!(
                "{} · {}",
                format::plural(view.backups.len() as u64, "dump"),
                format::megabytes(total_bytes)
            );
            pen::text(&mut left, count, theme.body(12.0), theme.muted);
        }
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(bar.shrink2(Vec2::new(16.0, 0.0)))
                .layout(Layout::right_to_left(Align::Center)),
        );
        right.spacing_mut().item_spacing.x = 8.0;
        let mut backup = right.add(PenButton::new("Backup").enabled(can_backup));
        backup = if can_backup {
            backup.on_hover_text("Makes a dump of every index")
        } else if backing_up {
            backup.on_disabled_hover_text("A dump is being made; it cannot be cancelled")
        } else if restoring {
            backup.on_disabled_hover_text("Wait for the restore to end")
        } else {
            backup.on_disabled_hover_text("Start the instance first")
        };
        if backup.clicked() {
            core.send(Command::BackupInstance(name.clone()));
        }
        let from_file = right.add(PenButton::new("Restore from file…").enabled(idle));
        if from_file.clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Meilisearch dumps", &["dump"])
                .pick_file()
        {
            let file = path
                .file_name()
                .map(|file| file.to_string_lossy().into_owned())
                .unwrap_or_default();
            // Another file is refused before the red box (design updates AP.7).
            if is_meilisearch_dump(&path) {
                ask = Some(RestoreAsk {
                    instance: name.clone(),
                    dump: path,
                    what: format!("the dump {file}"),
                    from_file: true,
                    backup_first: true,
                });
            } else {
                core.send(Command::RefuseDump(path));
            }
        }
        if right.add(PenButton::new("Open folder")).clicked() {
            core.send(Command::Open(OpenTarget::Folder(
                view.backups_folder.clone(),
            )));
        }
        let columns = [
            ("Made", 16.0),
            ("Reason", REASON_COLUMN),
            ("Size", SIZE_COLUMN),
        ];
        if !view.backups_read {
            tables::column_header(ui, &columns);
            tables::note_row(ui, "Reading the backups folder…");
            return;
        }
        let asks_from_file = ask.as_ref().is_some_and(|ask| ask.from_file);
        if view.backups.is_empty() && !backing_up && !asks_from_file {
            tables::note_row(ui, "No backups yet. Backup makes a dump of every index.");
            return;
        }
        tables::column_header(ui, &columns);
        if backing_up {
            let rect = tables::row(ui);
            let mut cell = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            cell.spacing_mut().item_spacing.x = 8.0;
            pen::spinner(&mut cell, 14.0, theme.primary);
            pen::text(&mut cell, "Backing up…", theme.body(12.0), theme.muted);
        }
        if asks_from_file {
            restore_box(ui, core, &mut ask);
        }
        let limit = if state.databases.backups.show_all {
            view.backups.len()
        } else {
            tables::BACKUPS_SHOWN
        };
        for backup in view.backups.iter().take(limit) {
            dump_row(ui, state, core, view, idle, backup, &mut ask);
            let asks_here = ask
                .as_ref()
                .is_some_and(|ask| !ask.from_file && ask.dump == backup.path);
            if asks_here {
                restore_box(ui, core, &mut ask);
            }
        }
        if view.backups.len() > tables::BACKUPS_SHOWN {
            let rect = tables::row(ui);
            let mut cell = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let text = if state.databases.backups.show_all {
                format!("Show the newest {}", tables::BACKUPS_SHOWN)
            } else {
                format!("Show all ({})", view.backups.len())
            };
            if pen::link(&mut cell, &text, 12.0).clicked() {
                state.databases.backups.show_all = !state.databases.backups.show_all;
            }
        }
    });
    if ask.is_some() {
        state.databases.restore = ask;
    }
}

/// Draws one dump of the Backups card: when it was made, why and its size, and Restore, Show
/// in folder and Delete; while its Delete waits for a confirmation, the question with Delete
/// and Cancel instead.
///
/// * `ui` - the card.
/// * `state` - the UI state: the Delete waiting for its confirmation.
/// * `core` - for Show in folder and Delete.
/// * `view` - the instance.
/// * `idle` - no restore or backup runs, so Restore and Delete can start.
/// * `backup` - the dump.
/// * `ask` - the Restore waiting for its confirmation; Restore sets it.
fn dump_row(
    ui: &mut Ui,
    state: &mut UiState,
    core: &CoreHandle,
    view: &InstanceView,
    idle: bool,
    backup: &BackupInfo,
    ask: &mut Option<RestoreAsk>,
) {
    let theme = theme();
    let name = &view.instance.name;
    let rect = tables::row(ui);
    let middle = rect.center().y;
    let made = format!(
        "{}, {}",
        format::month_day(backup.made_ms),
        format::clock(backup.made_ms)
    );
    let confirming = state.databases.backups.confirm_delete.as_ref() == Some(&backup.path);
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left() + 16.0, middle),
        Align2::LEFT_CENTER,
        &made,
        theme.body(13.0),
        theme.ink,
    );
    if !confirming {
        if let Some(reason) = backup.reason {
            painter.text(
                Pos2::new(rect.left() + REASON_COLUMN, middle),
                Align2::LEFT_CENTER,
                reason.label(),
                theme.body(13.0),
                theme.ink2,
            );
        }
        painter.text(
            Pos2::new(rect.left() + SIZE_COLUMN, middle),
            Align2::LEFT_CENTER,
            dump_size(backup.size_bytes),
            theme.body(13.0),
            theme.ink2,
        );
    }
    let file = backup
        .path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    let asking = ask
        .as_ref()
        .is_some_and(|ask| !ask.from_file && ask.dump == backup.path);
    tables::row_buttons(ui, rect, |ui| {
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
                .enabled(idle);
            if ui
                .add(delete)
                .accessible_name(format!("Delete {file}"))
                .clicked()
            {
                core.send(Command::DeleteBackup {
                    instance: name.clone(),
                    path: backup.path.clone(),
                });
                state.databases.backups.confirm_delete = None;
            }
            pen::text(ui, "Delete this backup file?", theme.body(12.0), theme.ink);
            return;
        }
        let mut delete = ui
            .add(
                PenButton::new("")
                    .icon(icon::TRASH)
                    .kind(ButtonKind::DangerOutline)
                    .size(ButtonSize::RowSmall)
                    .min_width(tables::ICON_BUTTON_WIDTH)
                    .enabled(idle),
            )
            .accessible_name(format!("Delete {file}"));
        delete = if idle {
            delete.on_hover_text("Delete this backup")
        } else {
            delete.on_disabled_hover_text("Wait for the backup or restore to end")
        };
        if delete.clicked() {
            state.databases.backups.confirm_delete = Some(backup.path.clone());
        }
        let show = ui
            .add(
                PenButton::new("")
                    .icon(icon::FOLDER)
                    .size(ButtonSize::RowSmall)
                    .min_width(tables::ICON_BUTTON_WIDTH),
            )
            .accessible_name(format!("Show {file} in folder"))
            .on_hover_text("Show in folder");
        if show.clicked() {
            core.send(Command::Open(OpenTarget::ShowInFolder(backup.path.clone())));
        }
        let mut restore = ui
            .add(
                PenButton::new("Restore")
                    .size(ButtonSize::Row)
                    .selected(asking)
                    .enabled(idle),
            )
            .accessible_name(format!("Restore {file}"));
        restore = if idle {
            restore.on_hover_text("Replace all data of this instance with this dump")
        } else {
            restore.on_disabled_hover_text("Wait for the backup or restore to end")
        };
        if restore.clicked() {
            if is_meilisearch_dump(&backup.path) {
                *ask = Some(RestoreAsk {
                    instance: name.clone(),
                    dump: backup.path.clone(),
                    what: format!("the dump of {made}"),
                    from_file: false,
                    backup_first: true,
                });
            } else {
                core.send(Command::RefuseDump(backup.path.clone()));
            }
        }
    });
}

/// Returns a dump's size in megabytes, with one decimal under 10 MB: "6.1 MB", "42 MB".
///
/// * `bytes` - the size.
fn dump_size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_000_000.0;
    if megabytes < 10.0 {
        format!("{megabytes:.1} MB")
    } else {
        format::megabytes(bytes)
    }
}

/// Draws the red box of a Restore waiting for its confirmation (design updates AO.7): what
/// is lost, Back up first, Cancel and Replace all data.
///
/// * `ui` - the card.
/// * `core` - for the Restore.
/// * `ask` - the Restore; Cancel and Replace all data clear it.
fn restore_box(ui: &mut Ui, core: &CoreHandle, ask: &mut Option<RestoreAsk>) {
    let theme = theme();
    let Some(asked) = ask.as_mut() else {
        return;
    };
    let mut cancel = false;
    let mut replace = false;
    egui::Frame::NONE
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 0,
            bottom: 12,
        })
        .show(ui, |ui| {
            pen::error_box(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                pen::text(
                    ui,
                    "All data in this instance will be replaced.",
                    theme.bold(13.0),
                    theme.error_text,
                );
                pen::wrapped(
                    ui,
                    format!(
                        "Meilisearch restarts and imports {}; indexes and documents added since then are lost.",
                        asked.what
                    ),
                    theme.body(12.0),
                    theme.error_text,
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    pen::checkbox(ui, &mut asked.backup_first, "Back up first", true);
                    pen::text(
                        ui,
                        "(a dump of the data as it is now, so you can go back)",
                        theme.body(12.0),
                        theme.muted,
                    );
                });
                let width = ui.available_width();
                ui.allocate_ui_with_layout(
                    Vec2::new(width, 32.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        if ui
                            .add(PenButton::new("Replace all data").kind(ButtonKind::Danger))
                            .clicked()
                        {
                            replace = true;
                        }
                        if ui.add(PenButton::new("Cancel")).clicked() {
                            cancel = true;
                        }
                    },
                );
            });
        });
    if replace {
        core.send(Command::RestoreInstance {
            instance: asked.instance.clone(),
            dump: asked.dump.clone(),
            backup_first: asked.backup_first,
        });
    }
    if replace || cancel {
        *ask = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_written_out() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(126), "126");
        assert_eq!(thousands(2_140), "2,140");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(index_count(1), "1 index");
        assert_eq!(index_count(3), "3 indexes");
        assert_eq!(document_count(1), "1 document");
        assert_eq!(document_count(12_480), "12,480 documents");
        assert_eq!(dump_size(6_100_000), "6.1 MB");
        assert_eq!(dump_size(42_000_000), "42 MB");
    }
}
