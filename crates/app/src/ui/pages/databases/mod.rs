// 2.1, 2.1p, 2.1m, 2.1mb, 2.1bk, 2.1bkf, 2.1s, 2.1sb: Databases.

//! The Databases page (spec: 2.1): the instances grouped by engine on the left, and the
//! selected instance on the right with its databases, users, backups (design updates AJ) and
//! connection details; a Meilisearch instance shows its indexes, connection box and dumps
//! instead (design updates AO).

pub mod connection;
pub mod search;
mod tables;

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, ScrollArea, Sense, StrokeKind,
    Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{
    Command, Components, CoreHandle, InstanceStatus, InstanceView, ProcessState, Snapshot,
};
use pendevo_core::databases::instance::Engine;

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::format;
use crate::ui::pen::{self, ButtonKind, DotStyle, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::services_strip::state_color;

/// Width of the instance list.
const LIST_WIDTH: f32 = 210.0;

/// Corner radius of the frame around the cards of an instance (the Components table's).
const FRAME_RADIUS: u8 = 8;

/// Space between the frame around the cards and the bottom of the page (as on Components).
const FRAME_BOTTOM_MARGIN: f32 = 16.0;

/// Space between the frame around the cards and the cards inside it.
pub(super) const FRAME_PADDING: i8 = 12;

/// What the Databases page remembers.
#[derive(Debug, Clone, Default)]
pub struct DatabasesState {
    /// The selected instance; the first one when none is.
    pub selected: Option<String>,
    /// The database whose Copy .env shows its tooltip without a pointer (design preview only).
    pub preview_env_tip: Option<String>,
    /// The Backups card of the selected instance.
    pub backups: BackupsCardState,
    /// The instance and database whose running backup asks "Cancel this backup?" in its row
    /// (design updates AL).
    pub cancel_backup: Option<(String, String)>,
    /// Instances whose backup folder was asked for and has not reached the snapshot yet, so
    /// the page asks only once.
    pub backups_asked: Vec<String>,
    /// A Meilisearch Restore waiting for its confirmation in the red box (design updates
    /// AO.7).
    pub restore: Option<search::RestoreAsk>,
    /// The Meilisearch instance whose indexes were last asked for, so selecting it asks once.
    pub indexes_asked: Option<String>,
}

/// What the Backups card remembers (design updates AJ). It belongs to one instance and starts
/// over when another one is selected.
#[derive(Debug, Clone, Default)]
pub struct BackupsCardState {
    /// The instance this state belongs to.
    pub instance: Option<String>,
    /// Only the backups of this database (the chip in the card's title bar).
    pub filter: Option<String>,
    /// Show all backups instead of the newest ten.
    pub show_all: bool,
    /// The backup whose Delete waits for its confirmation.
    pub confirm_delete: Option<std::path::PathBuf>,
    /// Frames left to scroll the page to the card (a date in the Databases table was
    /// clicked).
    pub scroll_frames: u8,
    /// Where the card's top was on the last frame of that scroll.
    pub scroll_last_top: Option<f32>,
}

/// Draws the Databases page.
///
/// * `ui` - the central panel.
/// * `state` - the UI state.
/// * `snapshot` - the instances.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let full = ui.max_rect();
    let list_rect =
        Rect::from_min_max(full.min, Pos2::new(full.left() + LIST_WIDTH, full.bottom()));
    let detail_rect = Rect::from_min_max(Pos2::new(list_rect.right(), full.top()), full.max);
    ui.painter()
        .rect_filled(list_rect, CornerRadius::ZERO, theme.sidebar);
    ui.painter().line_segment(
        [
            Pos2::new(list_rect.right() - 0.5, list_rect.top()),
            Pos2::new(list_rect.right() - 0.5, list_rect.bottom()),
        ],
        theme.line_stroke(),
    );

    let selected = selected_instance(state, snapshot);
    let mut list = ui.new_child(
        UiBuilder::new()
            .max_rect(list_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    instance_list(&mut list, state, snapshot, selected.as_deref());

    let mut detail = ui.new_child(
        UiBuilder::new()
            .max_rect(detail_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let view = selected.as_deref().and_then(|name| {
        snapshot
            .instances
            .iter()
            .find(|view| view.instance.name == name)
    });
    match view {
        Some(view) => instance_detail(&mut detail, state, snapshot, core, view),
        None => no_instances(&mut detail, state),
    }
}

/// Returns the selected instance's name, falling back to the first instance when the saved
/// one is gone.
///
/// * `state` - the UI state.
/// * `snapshot` - the instances.
fn selected_instance(state: &mut UiState, snapshot: &Snapshot) -> Option<String> {
    let exists = |name: &String| {
        snapshot
            .instances
            .iter()
            .any(|view| &view.instance.name == name)
    };
    if !state.databases.selected.as_ref().is_some_and(exists) {
        state.databases.selected = snapshot
            .instances
            .iter()
            .find(|view| view.instance.engine.is_sql())
            .or(snapshot.instances.first())
            .map(|view| view.instance.name.clone());
    }
    state.databases.selected.clone()
}

/// Draws the title, the instances grouped by engine and + Add instance.
///
/// * `ui` - the list column.
/// * `state` - the UI state; a click selects an instance.
/// * `snapshot` - the instances.
/// * `selected` - the selected instance.
fn instance_list(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, selected: Option<&str>) {
    let theme = theme();
    let rect = ui.max_rect();
    let inner = rect.shrink2(Vec2::new(12.0, 0.0));
    ui.painter().text(
        Pos2::new(rect.left() + 20.0, rect.top() + 38.0),
        Align2::LEFT_CENTER,
        "Databases",
        theme.bold(24.0),
        theme.ink,
    );
    let button_top = rect.bottom() - 20.0 - 32.0;
    let list_rect = Rect::from_min_max(
        Pos2::new(inner.left(), rect.top() + 72.0),
        Pos2::new(inner.right(), button_top - 8.0),
    );
    let mut list = ui.new_child(
        UiBuilder::new()
            .max_rect(list_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    ScrollArea::vertical()
        .id_salt("instance-list")
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (group, engine) in [
                ("MYSQL", Engine::Mysql),
                ("MARIADB", Engine::Mariadb),
                ("POSTGRESQL", Engine::Postgresql),
                ("MONGODB", Engine::Mongodb),
                ("CACHE", Engine::Redis),
                ("SEARCH", Engine::Meilisearch),
            ] {
                let views: Vec<&InstanceView> = snapshot
                    .instances
                    .iter()
                    .filter(|view| view.instance.engine == engine)
                    .collect();
                if views.is_empty() {
                    continue;
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    pen::text(ui, group, theme.bold(11.0), theme.muted);
                });
                ui.add_space(8.0);
                for view in views {
                    let is_selected = selected == Some(view.instance.name.as_str());
                    if instance_item(ui, view, is_selected, &snapshot.components).clicked() {
                        state.databases.selected = Some(view.instance.name.clone());
                    }
                    ui.add_space(4.0);
                }
                ui.add_space(12.0);
            }
        });
    let button_rect = Rect::from_min_size(
        Pos2::new(inner.left(), button_top),
        Vec2::new(inner.width(), 32.0),
    );
    let mut button_ui = ui.new_child(UiBuilder::new().max_rect(button_rect));
    let button = PenButton::new("+ Add instance").min_width(inner.width());
    if button_ui.add(button).clicked() {
        state.dialog = Some(Dialog::AddInstance);
    }
}

/// Draws one instance in the list: state dot, name, address and state.
///
/// * `ui` - the list.
/// * `view` - the instance.
/// * `selected` - whether it is the selected one.
///
/// Returns the item's response.
fn instance_item(
    ui: &mut Ui,
    view: &InstanceView,
    selected: bool,
    components: &Components,
) -> egui::Response {
    let theme = theme();
    let width = ui.available_width();
    let name = format::instance_label(&view.instance, components);
    let detail = format!("127.0.0.1:{} · {}", view.instance.port.0, state_line(view));
    let text_width = width - 28.0 - 12.0;
    let galley = ui
        .painter()
        .layout(detail, theme.body(12.0), theme.muted, text_width);
    let height = 12.0 + 18.0 + galley.size().y + 12.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = response.accessible_name(&name);
    let fill = if selected {
        Some(theme.chip)
    } else if response.hovered() {
        Some(theme.subtle)
    } else {
        None
    };
    let painter = ui.painter();
    if let Some(fill) = fill {
        painter.rect_filled(rect, CornerRadius::same(8), fill);
    }
    let name_center = rect.top() + 12.0 + 9.0;
    pen::paint_dot(
        painter,
        Pos2::new(rect.left() + 15.0, name_center + 12.0),
        7.0,
        state_color(&view.state),
        DotStyle::Filled,
    );
    painter.text(
        Pos2::new(rect.left() + 28.0, name_center),
        Align2::LEFT_CENTER,
        name,
        theme.bold(13.0),
        theme.ink,
    );
    painter.galley(
        Pos2::new(rect.left() + 28.0, rect.top() + 12.0 + 18.0),
        galley,
        theme.muted,
    );
    response
}

/// Returns the second line of an instance in the list: "3 databases" while it runs,
/// otherwise its state.
///
/// * `view` - the instance.
fn state_line(view: &InstanceView) -> String {
    if view.status == InstanceStatus::Running && view.instance.engine.has_databases() {
        return format::plural(view.databases.len() as u64, "database");
    }
    if view.status == InstanceStatus::Running && view.instance.engine == Engine::Meilisearch {
        return search::index_count(view.indexes.len());
    }
    view.status.word().to_lowercase()
}

/// Draws the right side when there is no instance yet.
///
/// * `ui` - the detail area.
/// * `state` - the UI state; the button opens Add database instance.
fn no_instances(ui: &mut Ui, state: &mut UiState) {
    let theme = theme();
    let rect = ui.max_rect();
    pen::hatch(ui.painter(), rect);
    let box_rect = Rect::from_center_size(rect.center(), Vec2::new(360.0, 150.0));
    let mut inner = ui.new_child(UiBuilder::new().max_rect(box_rect));
    pen::card(Margin::same(20)).show(&mut inner, |ui| {
        ui.set_width(320.0);
        pen::text(ui, "No database instances yet", theme.bold(16.0), theme.ink);
        ui.add_space(6.0);
        pen::wrapped(
            ui,
            "Add a MySQL or Redis instance. Each one has its own port and data folder.",
            theme.body(13.0),
            theme.ink2,
        );
        ui.add_space(12.0);
        if ui.add(PenButton::primary("+ Add instance")).clicked() {
            state.dialog = Some(Dialog::AddInstance);
        }
    });
}

/// Draws the selected instance: header, buttons, Start when PenDevo opens, then the cards.
///
/// * `ui` - the detail area.
/// * `state` - the UI state.
/// * `snapshot` - folders and tasks.
/// * `core` - for sending commands.
/// * `view` - the instance.
fn instance_detail(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
) {
    let theme = theme();
    let rect = ui.max_rect().shrink2(Vec2::new(28.0, 0.0));
    let rect = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 22.0), rect.max);
    let mut content = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut content;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let name = view.instance.name.clone();
    let has_databases = view.instance.engine.has_databases();
    let is_search = view.instance.engine == Engine::Meilisearch;
    // The backup folder is read when the page first shows the instance, not at start.
    if view.backups_read {
        state.databases.backups_asked.retain(|asked| asked != &name);
    } else if (has_databases || is_search) && !state.databases.backups_asked.contains(&name) {
        state.databases.backups_asked.push(name.clone());
        core.send(Command::ReadBackups(name.clone()));
    }
    // Selecting a running Meilisearch instance reads its indexes again (Laravel Scout may have
    // changed them).
    let running_search = is_search && view.status == InstanceStatus::Running;
    if running_search && state.databases.indexes_asked.as_deref() != Some(name.as_str()) {
        core.send(Command::ReadIndexes(name.clone()));
    }
    if running_search || state.databases.indexes_asked.as_deref() != Some(name.as_str()) {
        state.databases.indexes_asked = running_search.then(|| name.clone());
    }
    if state.databases.backups.instance.as_deref() != Some(name.as_str()) {
        state.databases.backups = BackupsCardState {
            instance: Some(name.clone()),
            ..BackupsCardState::default()
        };
    }
    let auth_off = view.instance.engine == Engine::Mongodb && !view.instance.config.auth;
    let busy = view.busy.is_some();
    let running = view.state == ProcessState::Running;

    // Title, state tag and the buttons on the right.
    ui.allocate_ui_with_layout(
        Vec2::new(rect.width(), 34.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let stopped = matches!(
                view.state,
                ProcessState::Stopped | ProcessState::Crashed { .. } | ProcessState::Failed { .. }
            );
            if stopped {
                let start = PenButton::new("Start")
                    .kind(ButtonKind::PrimaryOutline)
                    .enabled(!busy);
                if ui.add(start).clicked() {
                    core.send(Command::StartInstance(name.clone()));
                }
            } else {
                if ui
                    .add(
                        PenButton::new("Stop")
                            .kind(ButtonKind::DangerOutline)
                            .enabled(running && !busy),
                    )
                    .clicked()
                {
                    core.send(Command::StopInstance(name.clone()));
                }
                if ui
                    .add(PenButton::new("Restart").enabled(running && !busy))
                    .clicked()
                {
                    core.send(Command::RestartInstance(name.clone()));
                }
            }
            if ui.add(PenButton::new("Log")).clicked() {
                state.dialog = Some(Dialog::ServiceLog(ServiceLog::Instance(name.clone())));
            }
            if ui.add(PenButton::new("Config").enabled(!busy)).clicked() {
                state.dialog = Some(Dialog::InstanceConfig(name.clone()));
            }
            if view.instance.engine.is_mysql_family() {
                let root = PenButton::new("Root password").enabled(running && !busy);
                if ui.add(root).clicked() {
                    state.dialog = Some(Dialog::RootPassword(name.clone()));
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                pen::text(
                    ui,
                    format::instance_label(&view.instance, &snapshot.components),
                    theme.bold(20.0),
                    theme.ink,
                );
                let (word, fill, color) = state_tag(view);
                pen::tag(ui, &word, fill, color);
                if view.status == InstanceStatus::Restoring {
                    pen::spinner(ui, 14.0, theme.warn_text);
                }
            });
        },
    );
    ui.add_space(4.0);

    // Server version, address, disk size and data folder.
    let data_folder = view.instance.data_folder(&snapshot.folders.data);
    let shown_folder = data_folder
        .strip_prefix(&snapshot.folders.root)
        .map(|relative| relative.to_path_buf())
        .unwrap_or(data_folder.clone());
    let shown_folder = shown_folder
        .strip_prefix("data")
        .map(|relative| std::path::Path::new("data").join(relative))
        .unwrap_or(shown_folder.clone());
    let mut line = format!(
        "Server {} · 127.0.0.1:{}",
        snapshot
            .components
            .version_of(view.instance.engine.component(), &view.instance.version),
        view.instance.port.0
    );
    if let Some(bytes) = view.disk_bytes {
        line.push_str(&format!(" · {}", format::megabytes(bytes)));
    }
    line.push_str(" · ");
    let folder_text = shown_folder.display().to_string();
    let info_width = (rect.width() - 360.0).max(240.0);
    ui.allocate_ui_with_layout(
        Vec2::new(info_width, 0.0),
        Layout::top_down(Align::Min),
        |ui| {
            crate::ui::dialogs::paragraph(
                ui,
                &[
                    (line.as_str(), crate::ui::dialogs::Part::Plain),
                    (folder_text.as_str(), crate::ui::dialogs::Part::Code),
                ],
                12.0,
                theme.muted,
                theme.ink2,
            );
        },
    );
    ui.add_space(8.0);
    let mut start_on_open = view.instance.start_on_open;
    if pen::checkbox(ui, &mut start_on_open, "Start when PenDevo opens", true).changed() {
        core.send(Command::SetInstanceStartOnOpen {
            instance: name.clone(),
            on: start_on_open,
        });
    }
    ui.add_space(14.0);

    // The cards scroll inside a framed box like the Components table (design updates AK).
    let frame_rect = Rect::from_min_max(
        Pos2::new(rect.left(), ui.cursor().min.y),
        Pos2::new(rect.right(), rect.bottom() - FRAME_BOTTOM_MARGIN),
    );
    let radius = CornerRadius::same(FRAME_RADIUS);
    // The page colour, so the white cards stand out inside the frame.
    ui.painter().rect_filled(frame_rect, radius, theme.paper);
    let inside = frame_rect.shrink(1.0);
    let mut scroller = ui.new_child(
        UiBuilder::new()
            .max_rect(inside)
            .layout(Layout::top_down(Align::Min)),
    );
    scroller.set_clip_rect(inside.intersect(ui.clip_rect()));
    ScrollArea::vertical()
        .id_salt(("instance-detail", name.as_str()))
        .auto_shrink([false, false])
        .show(&mut scroller, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin::same(FRAME_PADDING))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if is_search {
                        search::indexes_card(ui, view);
                        ui.add_space(12.0);
                        search::connection_box(ui, state, core, view);
                        ui.add_space(12.0);
                        search::backups_card(ui, state, snapshot, core, view);
                        return;
                    }
                    if has_databases {
                        tables::databases_card(ui, state, snapshot, core, view);
                        ui.add_space(12.0);
                        if auth_off {
                            tables::users_off_card(ui, state, view);
                        } else {
                            tables::users_card(ui, state, view);
                        }
                        ui.add_space(12.0);
                        tables::backups_card(ui, state, snapshot, core, view);
                        ui.add_space(12.0);
                    } else {
                        tables::redis_card(ui, view);
                        ui.add_space(12.0);
                    }
                    tables::connection_box(ui, core, view, snapshot, &mut state.cancelling);
                });
        });
    ui.painter()
        .rect_stroke(frame_rect, radius, theme.line_stroke(), StrokeKind::Inside);
}

/// Returns the state tag beside the title: its word and colours.
///
/// * `view` - the instance.
fn state_tag(view: &InstanceView) -> (String, egui::Color32, egui::Color32) {
    let theme = theme();
    let word = view.status.word().to_owned();
    match view.status {
        InstanceStatus::Running => (word, theme.ok_tint, theme.ok),
        InstanceStatus::Crashed => (word, theme.error_box, theme.error_text),
        InstanceStatus::Stopped => (word, theme.chip, theme.muted),
        InstanceStatus::Initializing
        | InstanceStatus::Starting
        | InstanceStatus::Restarting
        | InstanceStatus::Restoring
        | InstanceStatus::Stopping => (word, theme.warn_box, theme.warn_text),
    }
}
