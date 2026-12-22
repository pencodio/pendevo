// 2.1, 2.1p, 2.1m, 2.1mb, 2.1bk, 2.1bkf, 2.1s, 2.1sb, 2.1g, 2.1gf, 2.1t, 2.1c, 2.1cb, 2.1cm,
// 2.1cr, 2.1cs, 2.1ct, 2.1cu, 2.1i, 2.1ig, 2.1id, 2.1ir, 2.1n (a preview variant: no instance
// yet): Databases.

//! The Databases page (spec: 2.1): the instances in folding groups by engine on the left, by
//! name (design updates BZ), with an engine filter from six instances up (design updates AP), and the
//! selected instance on the right: its header, the connection strip under it (design updates
//! BD), then its databases, users and backups (design updates AJ) in a scrolling frame; a
//! Meilisearch instance shows its indexes and dumps instead (design updates AO).

pub mod backups;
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

/// Size of the spinner beside the state tag while a restore runs.
const TITLE_SPINNER: f32 = 14.0;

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
    /// The Meilisearch instance whose Copy .env shows its tooltip without a pointer (design
    /// preview only).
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
    /// Only this engine's group is shown (the engine filter, design updates AP.3); kept while
    /// PenDevo runs, never saved.
    pub filter: Option<Engine>,
    /// The folded groups, loaded once from the settings and saved there at each change.
    pub folded: Vec<Engine>,
    /// Whether `folded` was loaded from the settings.
    pub folded_loaded: bool,
    /// The instance line drawn as hovered without a pointer (design preview only).
    pub preview_hover: Option<String>,
    /// The instance line whose tooltip shows without a pointer (design preview only).
    pub preview_row_tip: Option<String>,
    /// The tooltip of the connection strip shown without a pointer (design preview only).
    pub preview_strip_tip: Option<connection::StripTip>,
    /// How far the cards are scrolled down, held in place (design preview only).
    pub preview_scroll: Option<f32>,
    /// The Meilisearch instance whose Copy key menu is open (design updates BG.3).
    pub key_menu: Option<String>,
    /// The instance and database whose row Copy menu is open (design updates BZ.4).
    pub row_menu: Option<(String, String)>,
    /// The first item of the open row Copy menu drawn as hovered (design preview only).
    pub preview_menu_highlight: bool,
}

impl DatabasesState {
    /// Closes the open Copy menu of a database row and the open Copy key menu.
    pub fn close_menus(&mut self) {
        self.row_menu = None;
        self.key_menu = None;
    }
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
        .rect_filled(list_rect, CornerRadius::ZERO, theme.surface);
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
    instance_list(&mut list, state, snapshot, core, selected.as_deref());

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

/// The groups of the list in their order: the engine, the header label and the filter chip
/// label (design updates AP.2, AP.3).
const GROUPS: [(Engine, &str, &str); 6] = [
    (Engine::Mysql, "MYSQL", "MySQL"),
    (Engine::Mariadb, "MARIADB", "MariaDB"),
    (Engine::Postgresql, "POSTGRESQL", "Postgres"),
    (Engine::Mongodb, "MONGODB", "Mongo"),
    (Engine::Redis, "CACHE", "Redis"),
    (Engine::Meilisearch, "SEARCH", "Meili"),
];

/// The engine filter shows from this many instances up (design updates AP.3).
const FILTER_FROM: usize = 6;

/// Height of one instance line (design updates BZ.1).
const ROW_HEIGHT: f32 = 42.0;

/// How far the middle of an instance line's first line is below the line's top.
const NAME_MIDDLE: f32 = 13.0;

/// How far the middle of an instance line's second line is below the line's top.
const VERSION_MIDDLE: f32 = 29.5;

/// Space between two instance lines, so their fills never touch (design updates AP.9).
const ROW_GAP: f32 = 2.0;

/// Space between a group header and its first instance line (design updates AP.9).
const HEADER_GAP: f32 = 4.0;

/// How far the instance lines start in from the group header band (design updates AP.8).
const ROW_INDENT: f32 = 12.0;

/// Space between two groups (design updates AP.8).
const GROUP_GAP: f32 = 10.0;

/// Height of a group header (design updates AP.2).
const HEADER_HEIGHT: f32 = 22.0;

/// Height of an engine filter chip (design updates AP.3).
const CHIP_HEIGHT: f32 = 22.0;

/// Draws the title, the engine filter, the instances grouped by engine and + Add instance.
///
/// * `ui` - the list column.
/// * `state` - the UI state; a click selects an instance, folds a group or sets the filter.
/// * `snapshot` - the instances and the saved folded groups.
/// * `core` - for saving the folded groups.
/// * `selected` - the selected instance.
fn instance_list(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    selected: Option<&str>,
) {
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
    if !state.databases.folded_loaded {
        state.databases.folded = snapshot.settings.databases_folded.clone();
        state.databases.folded_loaded = true;
    }
    let count_of = |engine: Engine| {
        snapshot
            .instances
            .iter()
            .filter(|view| view.instance.engine == engine)
            .count()
    };
    // The filter goes back to All when the row is not shown or its engine has no instance left.
    let show_filter = snapshot.instances.len() >= FILTER_FROM;
    if !show_filter
        || state
            .databases
            .filter
            .is_some_and(|engine| count_of(engine) == 0)
    {
        state.databases.filter = None;
    }
    let mut top = rect.top() + 66.0;
    if show_filter {
        // The title has less room under it when the filter row shows (design updates AP.8).
        top = rect.top() + 62.0;
        let chips_rect = Rect::from_min_max(
            Pos2::new(inner.left(), top),
            Pos2::new(inner.right(), rect.bottom()),
        );
        let mut chips = ui.new_child(
            UiBuilder::new()
                .max_rect(chips_rect)
                .layout(Layout::left_to_right(Align::Min).with_main_wrap(true)),
        );
        chips.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
        let all = state.databases.filter.is_none();
        if filter_chip(&mut chips, "All", snapshot.instances.len(), all).clicked() {
            state.databases.filter = None;
        }
        for (engine, _, short) in GROUPS {
            let count = count_of(engine);
            if count == 0 {
                continue;
            }
            let on = state.databases.filter == Some(engine);
            if filter_chip(&mut chips, short, count, on).clicked() {
                // Clicking the selected engine again goes back to All.
                state.databases.filter = if on { None } else { Some(engine) };
            }
        }
        top = chips.min_rect().bottom() + 6.0;
    }
    let button_top = rect.bottom() - 20.0 - 32.0;
    let list_rect = Rect::from_min_max(
        Pos2::new(inner.left(), top),
        Pos2::new(inner.right(), button_top - 8.0),
    );
    let mut list = ui.new_child(
        UiBuilder::new()
            .max_rect(list_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let mut fold_changed = false;
    ScrollArea::vertical()
        .id_salt("instance-list")
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut first = true;
            for (engine, label, _) in GROUPS {
                if state
                    .databases
                    .filter
                    .is_some_and(|filter| filter != engine)
                {
                    continue;
                }
                let views: Vec<&InstanceView> = snapshot
                    .instances
                    .iter()
                    .filter(|view| view.instance.engine == engine)
                    .collect();
                if views.is_empty() {
                    continue;
                }
                if !first {
                    ui.add_space(GROUP_GAP);
                }
                first = false;
                let folded = state.databases.folded.contains(&engine);
                if group_header(ui, label, &views, folded).clicked() {
                    if folded {
                        state.databases.folded.retain(|other| *other != engine);
                    } else {
                        state.databases.folded.push(engine);
                    }
                    fold_changed = true;
                }
                if folded {
                    continue;
                }
                ui.add_space(HEADER_GAP);
                for (index, view) in views.into_iter().enumerate() {
                    if index > 0 {
                        ui.add_space(ROW_GAP);
                    }
                    let is_selected = selected == Some(view.instance.name.as_str());
                    if instance_item(ui, state, view, is_selected, &snapshot.components).clicked() {
                        state.databases.selected = Some(view.instance.name.clone());
                    }
                }
            }
        });
    if fold_changed {
        let mut settings = snapshot.settings.clone();
        settings.databases_folded = state.databases.folded.clone();
        core.send(Command::SaveSettings(pendevo_core::api::Save::new(
            settings,
            Some(snapshot.settings.clone()),
        )));
    }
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

/// Draws one round chip of the engine filter: its label and count.
///
/// * `ui` - the filter row.
/// * `label` - "All" or the short engine name.
/// * `count` - how many instances it stands for.
/// * `selected` - whether it is the selected chip.
///
/// Returns the chip's response.
fn filter_chip(ui: &mut Ui, label: &str, count: usize, selected: bool) -> egui::Response {
    let theme = theme();
    let (fill, border, label_color, count_color) = if selected {
        (
            theme.primary,
            theme.primary,
            theme.on_primary,
            theme.primary_tint,
        )
    } else {
        (theme.surface, theme.hatch, theme.ink, theme.muted)
    };
    let label_galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme.body(12.0), label_color);
    let count_galley =
        ui.painter()
            .layout_no_wrap(count.to_string(), theme.body(11.0), count_color);
    let width = 7.0 + label_galley.size().x + 3.0 + count_galley.size().x + 7.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, CHIP_HEIGHT), Sense::click());
    let response = response.accessible_name(format!("{label} {count}"));
    let painter = ui.painter();
    // Fully round: half the chip height.
    let radius = CornerRadius::same(11);
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let middle = rect.center().y;
    let label_left = rect.left() + 7.0;
    let count_left = label_left + label_galley.size().x + 3.0;
    let label_top = middle - label_galley.size().y / 2.0;
    let count_top = middle - count_galley.size().y / 2.0;
    painter.galley(Pos2::new(label_left, label_top), label_galley, label_color);
    painter.galley(Pos2::new(count_left, count_top), count_galley, count_color);
    response
}

/// Draws the header of an engine group: the chevron, "MYSQL · 3" and at the right what runs
/// and what crashed, on a band (design updates AP.2, AP.8).
///
/// * `ui` - the list.
/// * `label` - the group label, "MYSQL".
/// * `views` - the group's instances.
/// * `folded` - whether the group is folded.
///
/// Returns the header's response; a click folds or opens the group.
fn group_header(ui: &mut Ui, label: &str, views: &[&InstanceView], folded: bool) -> egui::Response {
    let theme = theme();
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, HEADER_HEIGHT), Sense::click());
    let response = response.accessible_name(format!("{label} {}", views.len()));
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), theme.subtle);
    let middle = rect.center().y;
    // The chevron: down while open, right while folded.
    let chevron = Pos2::new(rect.left() + 6.0 + 5.0, middle);
    let points = if folded {
        vec![
            chevron + Vec2::new(-1.25, -2.5),
            chevron + Vec2::new(1.25, 0.0),
            chevron + Vec2::new(-1.25, 2.5),
        ]
    } else {
        vec![
            chevron + Vec2::new(-2.5, -1.25),
            chevron + Vec2::new(0.0, 1.25),
            chevron + Vec2::new(2.5, -1.25),
        ]
    };
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(1.25, theme.ink2),
    ));
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &format!("{label} · {}", views.len()),
        0.0,
        egui::TextFormat {
            font_id: theme.bold(11.0),
            color: theme.ink2,
            extra_letter_spacing: 0.44,
            ..Default::default()
        },
    );
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    painter.galley(
        Pos2::new(rect.left() + 22.0, middle - galley.size().y / 2.0),
        galley,
        theme.ink2,
    );
    let running = views
        .iter()
        .filter(|view| view.status == InstanceStatus::Running)
        .count();
    let crashed = views
        .iter()
        .filter(|view| view.status == InstanceStatus::Crashed)
        .count();
    let mut right = rect.right() - 10.0;
    if crashed > 0 {
        let crashed_rect = painter.text(
            Pos2::new(right, middle),
            Align2::RIGHT_CENTER,
            format!("{crashed} crashed"),
            theme.body(11.0),
            theme.error_text,
        );
        right = crashed_rect.left();
        if running > 0 {
            let joiner = painter.text(
                Pos2::new(right, middle),
                Align2::RIGHT_CENTER,
                " · ",
                theme.body(11.0),
                theme.ink2,
            );
            right = joiner.left();
        }
    }
    if running > 0 {
        painter.text(
            Pos2::new(right, middle),
            Align2::RIGHT_CENTER,
            format!("{running} running"),
            theme.body(11.0),
            theme.ink2,
        );
    }
    response
}

/// Draws one instance line in the list: status dot, name and port, the engine and version under
/// them, with the address and the database count in its tooltip, indented under its group
/// header (design updates BZ.1, AP.8).
///
/// * `ui` - the list.
/// * `state` - the UI state, for the line drawn as hovered and the tooltip shown without a
///   pointer in the design preview.
/// * `view` - the instance.
/// * `selected` - whether it is the selected one.
/// * `components` - for the engine and version.
///
/// Returns the line's response.
fn instance_item(
    ui: &mut Ui,
    state: &UiState,
    view: &InstanceView,
    selected: bool,
    components: &Components,
) -> egui::Response {
    let theme = theme();
    let width = ui.available_width();
    let name = view.instance.name.as_str();
    let version = format::instance_label(&view.instance, components);
    let (line, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    let rect = line.with_min_x(line.left() + ROW_INDENT);
    let response = ui
        .interact(
            rect,
            ui.scope_id().with(("instance-line", &view.instance.name)),
            Sense::click(),
        )
        .accessible_name(name);
    let preview_hover =
        state.databases.preview_hover.as_deref() == Some(view.instance.name.as_str());
    let fill = if selected {
        Some(theme.chip)
    } else if response.hovered() || preview_hover {
        // One step lighter than the group header band (design updates AP.8).
        Some(theme.sidebar)
    } else {
        None
    };
    let painter = ui.painter();
    if let Some(fill) = fill {
        painter.rect_filled(rect, CornerRadius::same(6), fill);
    }
    let middle = rect.top() + NAME_MIDDLE;
    pen::paint_dot(
        painter,
        Pos2::new(rect.left() + 12.0, middle),
        8.0,
        dot_color(view.status),
        DotStyle::Filled,
    );
    let port_rect = painter.text(
        Pos2::new(rect.right() - 6.0, middle),
        Align2::RIGHT_CENTER,
        format!(":{}", view.instance.port.0),
        theme.mono(12.0),
        theme.muted,
    );
    let label_left = rect.left() + 22.0;
    let font = if selected {
        theme.bold(13.0)
    } else {
        theme.body(13.0)
    };
    paint_cut_text(
        ui,
        name,
        font,
        theme.ink,
        Pos2::new(label_left, middle),
        port_rect.left() - 6.0 - label_left,
    );
    paint_cut_text(
        ui,
        &version,
        theme.body(11.0),
        theme.muted,
        Pos2::new(label_left, rect.top() + VERSION_MIDDLE),
        rect.right() - 6.0 - label_left,
    );
    let detail = format!(
        "127.0.0.1:{} · {}",
        view.instance.port.0,
        state_line(ui, view)
    );
    let pinned = state.databases.preview_row_tip.as_deref() == Some(view.instance.name.as_str());
    let mut tooltip = if pinned {
        egui::Tooltip::for_widget(&response)
    } else {
        egui::Tooltip::for_enabled(&response)
    };
    tooltip.popup = tooltip.popup.align(egui::RectAlign::RIGHT_START).gap(8.0);
    tooltip.show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        pen::text(ui, name, theme.bold(12.0), theme.ink);
        pen::text(ui, &version, theme.body(12.0), theme.ink);
        pen::text(ui, &detail, theme.mono(12.0), theme.ink);
    });
    response
}

/// Paints one line of text, cut with "…".
///
/// * `ui` - where to paint.
/// * `text` - the text.
/// * `font` - its font.
/// * `color` - its colour.
/// * `left_middle` - where its left edge and vertical middle go.
/// * `width` - the widest it may be.
fn paint_cut_text(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    left_middle: Pos2,
    width: f32,
) {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width.max(10.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(
        Pos2::new(left_middle.x, left_middle.y - galley.size().y / 2.0),
        galley,
        color,
    );
}

/// Returns the colour of an instance's status dot: green running, grey stopped, red crashed,
/// blue while it comes up and amber while it stops, as on the Services strip.
///
/// * `status` - the instance's status.
fn dot_color(status: InstanceStatus) -> egui::Color32 {
    let theme = theme();
    match status {
        InstanceStatus::Running => theme.ok,
        InstanceStatus::Crashed => theme.error_dot,
        InstanceStatus::Stopped => theme.disabled,
        InstanceStatus::Initializing
        | InstanceStatus::Starting
        | InstanceStatus::Restarting
        | InstanceStatus::Restoring => theme.primary,
        InstanceStatus::Stopping => theme.warn,
    }
}

/// Returns what follows the address in a line's tooltip: "3 databases" or "3 indexes" while
/// it runs, otherwise its state ("running" for Redis, "starting · 2:31" while it comes up).
///
/// * `ui` - asks for a repaint while the time spent shows.
/// * `view` - the instance.
fn state_line(ui: &Ui, view: &InstanceView) -> String {
    count_line(view).unwrap_or_else(|| format::instance_status_text(ui, view, " ").to_lowercase())
}

/// Returns the database count ("3 databases") or, for Meilisearch, the index count ("3
/// indexes") of a running instance; `None` for Redis and while the instance does not run.
///
/// * `view` - the instance.
fn count_line(view: &InstanceView) -> Option<String> {
    if view.status != InstanceStatus::Running {
        return None;
    }
    if view.instance.engine.has_databases() {
        return Some(format::plural(view.databases.len() as u64, "database"));
    }
    if view.instance.engine == Engine::Meilisearch {
        return Some(search::index_count(view.indexes.len()));
    }
    None
}

/// Draws the right side when there is no instance yet.
///
/// * `ui` - the detail area.
/// * `state` - the UI state; the button opens Add database instance.
fn no_instances(ui: &mut Ui, state: &mut UiState) {
    let theme = theme();
    let rect = ui.max_rect();
    pen::hatch(ui.painter(), rect);
    let box_rect = Rect::from_center_size(rect.center(), Vec2::new(400.0, 170.0));
    let mut inner = ui.new_child(UiBuilder::new().max_rect(box_rect));
    pen::card(Margin::same(20)).show(&mut inner, |ui| {
        ui.set_width(360.0);
        pen::text(ui, "No database instances yet", theme.bold(16.0), theme.ink);
        ui.add_space(6.0);
        pen::wrapped(
            ui,
            "Add a MySQL, MariaDB, PostgreSQL, MongoDB, Redis or Meilisearch instance. Each one \
             has its own port and data folder.",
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
    // Selecting another instance closes the menu left open on the last one.
    let menu_instances = [
        state.databases.key_menu.as_ref(),
        state
            .databases
            .row_menu
            .as_ref()
            .map(|(instance, _)| instance),
    ];
    if menu_instances
        .into_iter()
        .flatten()
        .any(|instance| instance != &name)
    {
        state.databases.close_menus();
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
    // Stop works at any moment of a start, also a long one (design updates AZ).
    let stoppable_start = matches!(
        view.status,
        InstanceStatus::Starting | InstanceStatus::Initializing | InstanceStatus::Restarting
    );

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
                            .enabled((running && !busy) || stoppable_start),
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
                let (word, fill, color) = state_tag(ui, view);
                let restoring = view.status == InstanceStatus::Restoring;
                let mut tag_room = ui.spacing().item_spacing.x + pen::tag_width(ui, &word);
                if restoring {
                    tag_room += ui.spacing().item_spacing.x + TITLE_SPINNER;
                }
                // A name too long to fit is cut, so the state tag stays clear of the buttons.
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() - tag_room).max(0.0));
                    pen::text(ui, &name, theme.bold(20.0), theme.ink);
                });
                pen::tag(ui, &word, fill, color);
                if restoring {
                    pen::spinner(ui, TITLE_SPINNER, theme.warn_text);
                }
            });
        },
    );
    ui.add_space(4.0);

    // Server version, disk size and data folder, with Start when PenDevo opens at the right
    // end of the line (design updates BD).
    ui.allocate_ui_with_layout(
        Vec2::new(rect.width(), 22.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            let mut start_on_open = view.instance.start_on_open;
            let label = egui::RichText::new("Start when PenDevo opens")
                .size(12.0)
                .color(theme.ink2);
            if pen::checkbox(ui, &mut start_on_open, label, true).changed() {
                core.send(Command::SetInstanceStartOnOpen {
                    instance: name.clone(),
                    on: start_on_open,
                });
            }
            ui.add_space(16.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                info_line(ui, snapshot, view);
            });
        },
    );
    if let Some(line) = &view.start_line {
        // A long start shows the server's last log line, so it is seen working (AZ).
        ui.add_space(6.0);
        start_line(ui, line, rect.width());
    }
    ui.add_space(12.0);
    connection::strip(ui, state, snapshot, core, view);
    ui.add_space(12.0);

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
    let mut area = ScrollArea::vertical()
        .id_salt(("instance-detail", name.as_str()))
        .auto_shrink([false, false]);
    if let Some(offset) = state.databases.preview_scroll {
        area = area.vertical_scroll_offset(offset);
    }
    area.show(&mut scroller, |ui| {
        egui::Frame::NONE
            .inner_margin(Margin::same(FRAME_PADDING))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                if is_search {
                    search::indexes_card(ui, view);
                    ui.add_space(12.0);
                    search::backups_card(ui, state, snapshot, core, view);
                } else if has_databases {
                    tables::databases_card(ui, state, snapshot, core, view);
                    ui.add_space(12.0);
                    if auth_off {
                        tables::users_off_card(ui, state, view);
                    } else {
                        tables::users_card(ui, state, view);
                    }
                    ui.add_space(12.0);
                    backups::backups_card(ui, state, snapshot, core, view);
                } else {
                    tables::redis_card(ui, view);
                }
            });
    });
    ui.painter()
        .rect_stroke(frame_rect, radius, theme.line_stroke(), StrokeKind::Inside);
}

/// Draws the line under the title: "MySQL 8.4.11 · 88 MB · 3 databases · data\mysql-8.4", in
/// one line cut with "…" (the whole line shows on hover). The address is in the strip.
///
/// * `ui` - the room left of Start when PenDevo opens, left to right.
/// * `snapshot` - the folders and the installed builds.
/// * `view` - the instance.
fn info_line(ui: &mut Ui, snapshot: &Snapshot, view: &InstanceView) {
    let theme = theme();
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
        "{} {}",
        format::engine_name(view.instance.engine),
        snapshot
            .components
            .version_of(view.instance.engine.component(), &view.instance.version)
    );
    if let Some(bytes) = view.disk_bytes {
        line.push_str(&format!(" · {}", format::megabytes(bytes)));
    }
    if let Some(count) = count_line(view) {
        line.push_str(&format!(" · {count}"));
    }
    line.push_str(" · ");
    let folder_text = shown_folder.display().to_string();
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &line,
        0.0,
        egui::TextFormat::simple(theme.body(12.0), theme.muted),
    );
    job.append(
        &folder_text,
        0.0,
        egui::TextFormat::simple(theme.mono(12.0), theme.ink2),
    );
    job.wrap.max_width = ui.available_width().max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let elided = galley.elided;
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, theme.muted);
    if elided {
        response.on_hover_text(format!("{line}{folder_text}"));
    }
}

/// Draws the last line of the server log during a long start, in one line cut with "…"; the
/// whole line shows on hover.
///
/// * `ui` - where to draw.
/// * `line` - the log line.
/// * `width` - the widest it may be.
fn start_line(ui: &mut Ui, line: &str, width: f32) {
    let theme = theme();
    let mut job = egui::text::LayoutJob::simple(
        line.to_owned(),
        theme.mono(12.0),
        theme.ink2,
        width.max(10.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, theme.ink2);
    response.on_hover_text(line);
}

/// Returns the state tag beside the title: its word, with the time spent while it comes up
/// ("Starting · 2:31"), and its colours.
///
/// * `ui` - asks for a repaint while the time spent shows.
/// * `view` - the instance.
fn state_tag(ui: &Ui, view: &InstanceView) -> (String, egui::Color32, egui::Color32) {
    let theme = theme();
    let word = format::instance_status_text(ui, view, " · ");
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
