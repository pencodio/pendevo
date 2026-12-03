// 1.1j, 1.1k: the Projects screen while PenDevo loads at start.

//! The Loading state (design updates W): until the engine's first full snapshot the Projects
//! screen shows placeholders, the stage the engine is in and a thin bar that moves by stage
//! and, during the bin scan, by build folder. Everything that sends a command is greyed out.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{StartProgress, StartStage};
use pendevo_core::settings::ProjectSort;

use super::list::{search_box, sort_name};
use crate::ui::pen::{self, ButtonSize, PenButton, Segment};
use crate::ui::theme::theme;
use crate::ui::widgets::list_columns::ListColumns;

/// The opacity of controls that cannot be used while PenDevo loads.
pub const LOCKED_OPACITY: f32 = 0.55;

/// The width of the progress bar under the status line.
const BAR_WIDTH: f32 = 320.0;

/// The height of the block with the status line and the bar.
const STATUS_HEIGHT: f32 = 59.0;

/// The widths of the name and domain bars of the seven placeholder rows.
const PLACEHOLDER_ROWS: [(f32, f32); 7] = [
    (110.0, 140.0),
    (92.0, 120.0),
    (124.0, 150.0),
    (84.0, 110.0),
    (100.0, 132.0),
    (116.0, 128.0),
    (88.0, 118.0),
];

/// Returns the status line for what the engine is loading, such as "Reading projects (12)…"
/// or "Scanning components in bin (5 of 14)…". A failed load shows why instead.
///
/// * `progress` - what the engine reported.
pub fn stage_text(progress: &StartProgress) -> String {
    if let Some(failed) = &progress.failed {
        return failed.clone();
    }
    match progress.stage {
        StartStage::Settings => "Reading settings…".to_owned(),
        StartStage::Projects => with_count("Reading projects", progress.projects),
        StartStage::Databases => with_count("Reading databases", progress.databases),
        StartStage::Https => "Checking HTTPS…".to_owned(),
        StartStage::Tools => "Looking for tools…".to_owned(),
        StartStage::Leftovers => "Looking for services left running…".to_owned(),
        StartStage::BinScan => match progress.folders {
            Some((done, total)) => format!("Scanning components in bin ({done} of {total})…"),
            None => "Scanning components in bin…".to_owned(),
        },
        StartStage::Repin => "Updating version pins…".to_owned(),
        StartStage::Components => "Listing components…".to_owned(),
        StartStage::PathSlots => "Checking the terminal PATH…".to_owned(),
        StartStage::Snapshot => "Preparing the pages…".to_owned(),
    }
}

/// Returns a stage's text with its count in brackets when the count is known.
///
/// * `text` - the text without the ellipsis.
/// * `count` - the count, if known.
fn with_count(text: &str, count: Option<usize>) -> String {
    match count {
        Some(count) => format!("{text} ({count})…"),
        None => format!("{text}…"),
    }
}

/// Returns how full the bar is, from 0 to 1: each of the eleven stages is an equal part, and
/// during the bin scan each folder done adds its share of that stage's part.
///
/// * `progress` - what the engine reported.
pub fn bar_fraction(progress: &StartProgress) -> f32 {
    let stages = StartStage::ALL.len() as f32;
    let mut done = progress.furthest.index() as f32;
    if progress.furthest == StartStage::BinScan
        && let Some((folders_done, total)) = progress.folders
        && total > 0
    {
        done += folders_done.min(total) as f32 / total as f32;
    }
    (done / stages).clamp(0.0, 1.0)
}

/// Draws the Projects screen in its Loading state.
///
/// * `ui` - the central panel's ui.
/// * `progress` - what the engine reported.
/// * `status_shown` - whether the status line and the bar show yet (after 0.3 s).
pub fn show(ui: &mut Ui, progress: &StartProgress, status_shown: bool) {
    let wide = ui.available_width() >= ListColumns::WIDE_FROM;
    egui::Frame::new()
        .inner_margin(Margin {
            left: 32,
            right: 32,
            top: 24,
            bottom: 16,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
            header(ui);
            ui.add_space(16.0);
            services_placeholder(ui);
            ui.add_space(10.0);
            toolbar(ui);
            ui.add_space(10.0);
            list(ui, progress, status_shown, wide);
        });
}

/// Title, "Loading…", and the greyed search box and + New project.
fn header(ui: &mut Ui) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::hover());
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left(), rect.top() + 18.0),
        Align2::LEFT_CENTER,
        "Projects",
        theme.bold(24.0),
        theme.ink,
    );
    painter.text(
        Pos2::new(rect.left(), rect.top() + 46.0),
        Align2::LEFT_CENTER,
        "Loading…",
        theme.body(13.0),
        theme.muted,
    );
    let mut right = locked_child(ui, rect, Layout::right_to_left(Align::Center));
    right.spacing_mut().item_spacing.x = 16.0;
    right.add(PenButton::primary("+ New project"));
    let mut search = String::new();
    search_box(&mut right, &mut search);
}

/// The Services strip with three blank chips and no Manage link.
fn services_placeholder(ui: &mut Ui) {
    let theme = theme();
    pen::card(Margin::symmetric(14, 10))
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                pen::text(ui, "Services", theme.body(13.0), theme.muted);
                ui.add_space(4.0);
                for width in [112.0, 96.0, 104.0] {
                    let (chip, _) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
                    ui.painter().rect_filled(
                        chip,
                        CornerRadius::same(theme.radius_chip),
                        theme.subtle,
                    );
                }
            });
        });
}

/// The greyed status tabs without counts, Filter and Sort.
fn toolbar(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
    let mut row = locked_child(ui, rect, Layout::left_to_right(Align::Center));
    row.spacing_mut().item_spacing.x = 10.0;
    let mut selected = 0;
    let segments = [
        Segment::new("All"),
        Segment::new("Running"),
        Segment::new("Crashed"),
        Segment::new("Stopped"),
    ];
    pen::segmented(&mut row, &mut selected, &segments, 30.0, 13.0);
    row.add(
        PenButton::new("Filter")
            .icon(icon::FUNNEL)
            .size(ButtonSize::Toolbar),
    );
    let mut right = locked_child(&mut row, rect, Layout::right_to_left(Align::Center));
    right.add(
        PenButton::new(format!("Sort: {}", sort_name(ProjectSort::Name)))
            .size(ButtonSize::Select)
            .trailing_icon(icon::CARET_DOWN),
    );
}

/// Returns a child ui in `rect` whose widgets are drawn greyed out and cannot be used.
///
/// * `ui` - the parent ui.
/// * `rect` - where the child draws.
/// * `layout` - the child's layout.
fn locked_child(ui: &mut Ui, rect: Rect, layout: Layout) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    child.disable();
    child.set_opacity(LOCKED_OPACITY);
    child
}

/// The bordered list: its header row, the status line with the bar, and placeholder rows.
fn list(ui: &mut Ui, progress: &StartProgress, status_shown: bool, wide: bool) {
    let theme = theme();
    let size = Vec2::new(ui.available_width(), ui.available_height());
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let radius = theme.radius_card;
    painter.rect_filled(rect, CornerRadius::same(radius), theme.surface);

    let columns = ListColumns::new(rect.left(), rect.width(), wide);
    let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), theme.list_header_height));
    painter.rect_filled(
        header,
        CornerRadius {
            nw: radius,
            ne: radius,
            sw: 0,
            se: 0,
        },
        theme.subtle,
    );
    let mut titles = vec![
        (columns.name.left, "Project"),
        (columns.runtime.left, "Runtime"),
        (columns.server.left, "Server"),
        (columns.status.left, "Status"),
    ];
    if let Some(port) = columns.port {
        titles.push((port.left, "Port"));
    }
    if let Some(on_start) = columns.on_start {
        titles.push((on_start.left, "On start"));
    }
    for (left, title) in titles {
        painter.text(
            Pos2::new(left, header.center().y),
            Align2::LEFT_CENTER,
            title,
            theme.body(12.0),
            theme.muted,
        );
    }

    // The status block keeps its place while it is still hidden, so the rows do not move
    // when it appears.
    let status = Rect::from_min_size(
        Pos2::new(rect.left(), header.bottom()),
        Vec2::new(rect.width(), STATUS_HEIGHT),
    );
    divider(&painter, status);
    if status_shown || progress.failed.is_some() {
        let text_left = rect.left() + 58.0;
        let color = if progress.failed.is_some() {
            theme.error_text
        } else {
            theme.ink2
        };
        painter.text(
            Pos2::new(text_left, status.top() + 24.0),
            Align2::LEFT_CENTER,
            stage_text(progress),
            theme.body(13.0),
            color,
        );
        if progress.failed.is_none() {
            let track = Rect::from_min_size(
                Pos2::new(text_left, status.top() + 41.0),
                Vec2::new(BAR_WIDTH, 4.0),
            );
            painter.rect_filled(track, CornerRadius::same(2), theme.chip);
            let fill = Rect::from_min_size(
                track.min,
                Vec2::new(BAR_WIDTH * bar_fraction(progress), 4.0),
            );
            painter.rect_filled(fill, CornerRadius::same(2), theme.primary);
        }
    }

    let mut top = status.bottom();
    for (name_width, domain_width) in PLACEHOLDER_ROWS {
        let row = Rect::from_min_size(
            Pos2::new(rect.left(), top),
            Vec2::new(rect.width(), theme.row_height),
        );
        divider(&painter, row);
        let y = row.center().y;
        painter.circle_filled(Pos2::new(columns.dot.left + 5.0, y), 4.5, theme.line);
        let name_left = columns.name.left;
        grey_bar(&painter, name_left, y, name_width, 12.0);
        // The domain bar shrinks to the name column, as a narrow window leaves less room.
        let domain_left = name_left + name_width + 10.0;
        let domain_width = domain_width
            .min(columns.name.right() - domain_left)
            .max(0.0);
        grey_bar(&painter, domain_left, y, domain_width, 8.0);
        grey_bar(&painter, columns.runtime.left, y, 56.0, 14.0);
        grey_bar(&painter, columns.server.left, y, 48.0, 14.0);
        grey_bar(&painter, columns.status.left, y, 52.0, 10.0);
        top = row.bottom();
    }

    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(radius),
        theme.line_stroke(),
        egui::StrokeKind::Inside,
    );
}

/// Draws the 1-point line at the top of a row.
fn divider(painter: &egui::Painter, row: Rect) {
    let theme = theme();
    painter.line_segment(
        [
            Pos2::new(row.left(), row.top() + 0.5),
            Pos2::new(row.right(), row.top() + 0.5),
        ],
        egui::Stroke::new(theme.stroke_line, theme.divider),
    );
}

/// Draws one grey placeholder bar, centred on a line.
///
/// * `painter` - where to draw.
/// * `left` - its left edge.
/// * `center_y` - the line it is centred on.
/// * `width` - its width.
/// * `height` - its height.
fn grey_bar(painter: &egui::Painter, left: f32, center_y: f32, width: f32, height: f32) {
    let theme = theme();
    let bar = Rect::from_min_size(
        Pos2::new(left, center_y - height / 2.0),
        Vec2::new(width, height),
    );
    painter.rect_filled(bar, CornerRadius::same(theme.radius_chip), theme.chip);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(stage: StartStage) -> StartProgress {
        StartProgress {
            stage,
            furthest: stage,
            ..StartProgress::default()
        }
    }

    #[test]
    fn each_stage_has_the_text_of_design_updates_w() {
        let mut projects = at(StartStage::Projects);
        assert_eq!(stage_text(&projects), "Reading projects…");
        projects.projects = Some(12);
        assert_eq!(stage_text(&projects), "Reading projects (12)…");
        let mut databases = at(StartStage::Databases);
        databases.databases = Some(3);
        assert_eq!(stage_text(&databases), "Reading databases (3)…");
        let mut bin = at(StartStage::BinScan);
        assert_eq!(stage_text(&bin), "Scanning components in bin…");
        bin.folders = Some((5, 14));
        assert_eq!(stage_text(&bin), "Scanning components in bin (5 of 14)…");
        let texts: Vec<String> = [
            StartStage::Settings,
            StartStage::Https,
            StartStage::Tools,
            StartStage::Leftovers,
            StartStage::Repin,
            StartStage::Components,
            StartStage::PathSlots,
            StartStage::Snapshot,
        ]
        .into_iter()
        .map(|stage| stage_text(&at(stage)))
        .collect();
        assert_eq!(
            texts,
            [
                "Reading settings…",
                "Checking HTTPS…",
                "Looking for tools…",
                "Looking for services left running…",
                "Updating version pins…",
                "Listing components…",
                "Checking the terminal PATH…",
                "Preparing the pages…",
            ]
        );
    }

    #[test]
    fn a_failed_load_shows_why() {
        let progress = StartProgress {
            failed: Some("PenDevo could not load: disk error".to_owned()),
            ..at(StartStage::Projects)
        };
        assert_eq!(stage_text(&progress), "PenDevo could not load: disk error");
    }

    #[test]
    fn the_bar_moves_by_stage_and_by_folder() {
        let percent = |progress: &StartProgress| (bar_fraction(progress) * 100.0).round();
        assert_eq!(percent(&at(StartStage::Settings)), 0.0);
        // 1.1j: one stage done.
        assert_eq!(percent(&at(StartStage::Projects)), 9.0);
        // 1.1k: six stages done and 5 of 14 folders.
        let mut bin = at(StartStage::BinScan);
        bin.folders = Some((5, 14));
        assert_eq!(percent(&bin), 58.0);
        assert_eq!(percent(&at(StartStage::Snapshot)), 91.0);
        // A stage that runs again later does not move the bar back.
        let back = StartProgress {
            stage: StartStage::Projects,
            furthest: StartStage::Tools,
            ..StartProgress::default()
        };
        assert_eq!(percent(&back), 36.0);
    }
}
