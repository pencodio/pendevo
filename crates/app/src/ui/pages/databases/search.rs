// 2.1s, 2.1sb, 2.1cs, 2.1ct, 2.1cu: a Meilisearch instance's connection strip, Indexes card
// and Backups card.

//! The parts of a Meilisearch instance's page (design updates AO.3 to AO.7, BD, BG): the
//! connection strip with Copy URL, Copy .env for Laravel Scout, the Copy key menu, Open
//! dashboard and the Master key off chip; its indexes, read only; and the Backups card, whose
//! dumps hold the whole instance, with Restore asking in a red box before it replaces all
//! data.

use std::path::PathBuf;

use eframe::egui::{self, Align, Align2, Layout, Margin, Pos2, Sense, Ui, UiBuilder, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    BackupInfo, Command, CoreHandle, InstanceStatus, InstanceView, MeilisearchKey, OpenTarget,
    ProcessState, SearchKeyState, Snapshot, TaskKind, TaskState,
};
use pendevo_core::databases::backup::MEILISEARCH_DUMP_SUBJECT;
use pendevo_core::runtime::meilisearch::{NO_SEARCH_KEY, is_meilisearch_dump};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pages::databases::backups;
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

/// Width of the Copy key menu's items, as the design's CSS sets it (design updates BG.3).
pub(super) const KEY_MENU_WIDTH: f32 = 330.0;

/// How far the Copy key menu's right edge is right of the button's (design 2.1cu).
const KEY_MENU_PAST_BUTTON: f32 = 120.0;

/// Space around the text of a Copy key menu item.
pub(super) const KEY_ITEM_PADDING: Vec2 = Vec2::new(10.0, 7.0);

/// The grey line of Copy key › Master key.
const MASTER_KEY_LINE: &str = "For server code and the dashboard (MEILISEARCH_KEY in Copy .env). Keep it out of front-end code.";

/// The grey line of Copy key › Search key.
const SEARCH_KEY_LINE: &str =
    "Can only search. For front-end code (InstantSearch, meilisearch-js); it may be public.";

/// What the tooltip of Copy .env says first: the lines are for Laravel Scout.
const SCOUT_ENV_INTRO: &str =
    "Copies the lines for Laravel Scout with meilisearch/meilisearch-php:";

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

/// Draws the connection strip of a Meilisearch instance (design updates BD): the address
/// with the info mark, the Master key off chip while the key is off, Copy URL, Copy .env for
/// Laravel Scout, the Copy key menu while the key is on (design updates BG), and Open
/// dashboard.
///
/// * `ui` - the detail area, under the header.
/// * `state` - the UI state: the design preview pins the Copy .env tooltip or another one.
/// * `core` - for Open dashboard and the Copy key menu.
/// * `view` - the Meilisearch instance.
pub fn strip(ui: &mut Ui, state: &mut UiState, core: &CoreHandle, view: &InstanceView) {
    let theme = theme();
    let instance = &view.instance;
    let running = view.state == ProcessState::Running && view.busy.is_none();
    let address = connection::url(
        instance,
        &connection::login_for(instance, None, false),
        None,
    );
    let key = instance.default_password().cloned();
    let pinned_env = state.databases.preview_env_tip.as_deref() == Some(instance.name.as_str());
    let pinned = state.databases.preview_strip_tip;
    connection::strip_frame(ui, |ui| {
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(width, 28.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut dashboard = ui.add(
                    PenButton::new("Open dashboard")
                        .size(ButtonSize::Row)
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
                if key.is_some() {
                    let highlight = pinned == Some(connection::StripTip::KeyMenu);
                    key_menu(ui, state, core, view, highlight);
                }
                let shown = connection::meilisearch_env_lines(instance, false);
                let mut copy_env = ui.add(PenButton::new("Copy .env").size(ButtonSize::Row));
                if pinned_env {
                    copy_env.show_tooltip_ui(|ui| connection::env_tip(ui, SCOUT_ENV_INTRO, &shown));
                }
                copy_env =
                    copy_env.on_hover_ui(|ui| connection::env_tip(ui, SCOUT_ENV_INTRO, &shown));
                if copy_env.clicked() {
                    ui.ctx()
                        .copy_text(connection::meilisearch_env_lines(instance, true));
                }
                if ui
                    .add(PenButton::new("Copy URL").size(ButtonSize::Row))
                    .clicked()
                {
                    ui.ctx().copy_text(address.clone());
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    connection::address(ui, instance.port.0, &address);
                    if key.is_none() {
                        ui.add_space(2.0);
                        let chip =
                            connection::chip(ui, "Master key off", theme.warn_box, theme.warn_text);
                        if pinned == Some(connection::StripTip::KeyOff) {
                            chip.show_tooltip_ui(key_off_tip);
                        }
                        chip.on_hover_ui(key_off_tip);
                    }
                });
            },
        );
    });
}

/// Draws Copy key ▾ and, while it is open, its menu under it (design updates BG.3, 2.1cu):
/// Master key and Search key, each a bold name over a grey line. Opening the menu asks the
/// engine whether the instance has its default search key; choosing an item asks the engine
/// to copy that key, which shows the copied toast.
///
/// * `ui` - the strip's line, right to left.
/// * `state` - the UI state: which instance's menu is open.
/// * `core` - for reading and copying the keys.
/// * `view` - the Meilisearch instance, with its master key on.
/// * `highlight_first` - draw the Master key item as hovered (design preview only).
fn key_menu(
    ui: &mut Ui,
    state: &mut UiState,
    core: &CoreHandle,
    view: &InstanceView,
    highlight_first: bool,
) {
    let name = view.instance.name.as_str();
    let was_open = state.databases.key_menu.as_deref() == Some(name);
    let button = ui.add(
        PenButton::new("Copy key")
            .size(ButtonSize::Row)
            .trailing_icon(icon::CARET_DOWN)
            .selected(was_open),
    );
    if button.clicked() {
        if was_open {
            state.databases.key_menu = None;
        } else {
            state.databases.key_menu = Some(name.to_owned());
            core.send(Command::ReadSearchKey(name.to_owned()));
        }
    }
    let mut open = state.databases.key_menu.as_deref() == Some(name);
    if !open {
        return;
    }
    // The menu's right edge is 120 points right of the button's (design 2.1cu).
    let anchor = egui::Rect::from_min_max(
        button.rect.min,
        Pos2::new(
            button.rect.right() + KEY_MENU_PAST_BUTTON,
            button.rect.bottom(),
        ),
    );
    let (search_line, search_enabled) = search_key_line(view);
    let mut picked = None;
    egui::Popup::from_response(&button)
        .id(egui::Id::unique(("copy-key-menu", name)))
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .anchor(anchor)
        .align(egui::RectAlign::BOTTOM_END)
        .gap(6.0)
        // The items, the 4-point padding and the border, as the design's CSS box.
        .width(KEY_MENU_WIDTH + 10.0)
        .frame(pen::popup_frame(Margin::same(4)))
        .show(|ui| {
            ui.set_width(KEY_MENU_WIDTH);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if key_item(
                ui,
                "Master key",
                MASTER_KEY_LINE,
                true,
                false,
                highlight_first,
            ) {
                picked = Some(MeilisearchKey::Master);
            }
            if key_item(ui, "Search key", search_line, search_enabled, false, false) {
                picked = Some(MeilisearchKey::Search);
            }
        });
    if let Some(key) = picked {
        core.send(Command::CopyMeilisearchKey {
            instance: name.to_owned(),
            key,
        });
        open = false;
    }
    if !open {
        state.databases.key_menu = None;
    }
}

/// Returns the grey line of the Search key item and whether the item can be chosen: greyed
/// while the instance is stopped or has no default search key it can read (design updates
/// BG.4).
///
/// * `view` - the Meilisearch instance.
fn search_key_line(view: &InstanceView) -> (&str, bool) {
    if view.state != ProcessState::Running {
        return ("Start the instance first", false);
    }
    match &view.search_key {
        Some(SearchKeyState::NotRunning) => ("Start the instance first", false),
        Some(SearchKeyState::Missing) => (NO_SEARCH_KEY, false),
        Some(SearchKeyState::Failed(message)) => (message.as_str(), false),
        Some(SearchKeyState::Reading | SearchKeyState::Found) | None => (SEARCH_KEY_LINE, true),
    }
}

/// Draws one item of the Copy key menu or of a database row's Copy menu: a bold 13-point name
/// over a grey 12-point line, with the hover fill; greyed when it cannot be chosen.
///
/// * `ui` - the menu.
/// * `title` - the item's name.
/// * `line` - the line under it.
/// * `enabled` - whether it can be chosen.
/// * `one_line` - cut the grey line with "…" instead of wrapping it.
/// * `highlight` - draw it as hovered without a pointer (design preview only).
///
/// Returns whether it was chosen.
pub(super) fn key_item(
    ui: &mut Ui,
    title: &str,
    line: &str,
    enabled: bool,
    one_line: bool,
    highlight: bool,
) -> bool {
    let theme = theme();
    let width = ui.available_width();
    let (title_color, line_color) = if enabled {
        (theme.ink, theme.muted)
    } else {
        (theme.disabled, theme.disabled)
    };
    let painter = ui.painter();
    let title_galley = painter.layout_no_wrap(title.to_owned(), theme.bold(13.0), title_color);
    let mut job = egui::text::LayoutJob::simple(
        line.to_owned(),
        theme.body(12.0),
        line_color,
        width - 2.0 * KEY_ITEM_PADDING.x,
    );
    if one_line {
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
    }
    let line_galley = painter.layout_job(job);
    let height = KEY_ITEM_PADDING.y * 2.0 + title_galley.size().y + 2.0 + line_galley.size().y;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    let response = response.accessible_name(title);
    let painter = ui.painter();
    if enabled && (response.hovered() || highlight) {
        painter.rect_filled(rect, egui::CornerRadius::same(6), theme.chip);
    }
    let title_top = rect.top() + KEY_ITEM_PADDING.y;
    let line_top = title_top + title_galley.size().y + 2.0;
    painter.galley(
        Pos2::new(rect.left() + KEY_ITEM_PADDING.x, title_top),
        title_galley,
        title_color,
    );
    painter.galley(
        Pos2::new(rect.left() + KEY_ITEM_PADDING.x, line_top),
        line_galley,
        line_color,
    );
    if !enabled {
        return false;
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Draws the tooltip of the Master key off chip: who can reach the instance, and where the
/// key is turned on.
///
/// * `ui` - the tooltip.
fn key_off_tip(ui: &mut Ui) {
    let theme = theme();
    ui.set_width(320.0);
    pen::wrapped(
        ui,
        "Master key off: anyone on this computer can read and change every index without a key; nothing else can (it listens on 127.0.0.1 only). Turn it on in Config.",
        theme.body(12.0),
        theme.ink2,
    );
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
    let name = view.instance.name.clone();
    let backing_up = dump_runs(snapshot, &name);
    let restoring = view.status == InstanceStatus::Restoring;
    // Restore works on a stopped instance too; nothing runs while the instance is busy.
    let idle = view.busy.is_none() && !backing_up;
    let can_backup = idle && view.state == ProcessState::Running;
    let mut ask = state
        .databases
        .restore
        .take()
        .filter(|ask| ask.instance == name);
    let count = (view.backups_read && !view.backups.is_empty())
        .then(|| backups::count_text(view.backups.len(), "dump", view.backups.iter()));
    tables::card(ui, |ui| {
        backups::title_bar(
            ui,
            count,
            |_| {},
            |right| {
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
                if from_file.clicked() {
                    restore_from_file(core, &name, &mut ask);
                }
                backups::open_folder_button(right, core, view);
            },
        );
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
            backing_up_row(ui);
        }
        if asks_from_file {
            restore_box(ui, core, &mut ask);
        }
        let limit = backups::shown_count(&state.databases.backups, view.backups.len());
        for backup in view.backups.iter().take(limit) {
            dump_row(ui, state, core, view, idle, backup, &mut ask);
            let asks_here = ask
                .as_ref()
                .is_some_and(|ask| !ask.from_file && ask.dump == backup.path);
            if asks_here {
                restore_box(ui, core, &mut ask);
            }
        }
        backups::show_all_row(
            ui,
            &mut state.databases.backups.show_all,
            view.backups.len(),
        );
    });
    if ask.is_some() {
        state.databases.restore = ask;
    }
}

/// Asks for a dump file to restore; a Meilisearch dump opens the red box, another file is
/// refused (design updates AP.7).
///
/// * `core` - for the refusal.
/// * `instance` - the Meilisearch instance.
/// * `ask` - the Restore waiting for its confirmation; a dump sets it.
fn restore_from_file(core: &CoreHandle, instance: &str, ask: &mut Option<RestoreAsk>) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Meilisearch dumps", &["dump"])
        .pick_file()
    else {
        return;
    };
    let file = path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Another file is refused before the red box (design updates AP.7).
    if is_meilisearch_dump(&path) {
        *ask = Some(RestoreAsk {
            instance: instance.to_owned(),
            dump: path,
            what: format!("the dump {file}"),
            from_file: true,
            backup_first: true,
        });
    } else {
        core.send(Command::RefuseDump(path));
    }
}

/// Draws the greyed "Backing up…" row with a spinner while a dump is made.
///
/// * `ui` - the card.
fn backing_up_row(ui: &mut Ui) {
    let theme = theme();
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
    let made = backups::made_text(backup);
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
    let file = backups::file_name(backup);
    let asking = ask
        .as_ref()
        .is_some_and(|ask| !ask.from_file && ask.dump == backup.path);
    tables::row_buttons(ui, rect, |ui| {
        if confirming {
            backups::delete_question(ui, state, core, name, backup, idle);
            return;
        }
        let delete = backups::delete_icon(ui, &file, idle);
        let delete = if idle {
            delete.on_hover_text("Delete this backup")
        } else {
            delete.on_disabled_hover_text("Wait for the backup or restore to end")
        };
        if delete.clicked() {
            state.databases.backups.confirm_delete = Some(backup.path.clone());
        }
        backups::show_in_folder_icon(ui, core, backup, &file);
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
