// 1.1, 1.1b, 1.1c, 1.1e, 1.1f, 1.1fh, 1.1g, 1.1h, 1.1q: the Projects screen layout: header, the old
// build notice (1.1q), Services strip, toolbar, list, footer.

//! Lays out the Projects screen around the rows drawn by [`super::row`].

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, ScrollArea, Sense, Ui,
    UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{CoreHandle, NoticeLevel, Snapshot};
use pendevo_core::settings::{ProjectSort, StatusTab};

use super::filter::{self, Counts};
use super::first_run;
use crate::app::{Dialog, UiState};
use crate::ui::format::{ago, now_ms};
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton, Segment};
use crate::ui::theme::theme;
use crate::ui::widgets::list_columns::ListColumns;
use crate::ui::widgets::{old_build_notice, services_strip};

/// Draws the Projects screen.
///
/// * `ui` - the central panel's ui.
/// * `state` - the UI state.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    state.projects.load(snapshot);
    let wide = ui.available_width() >= ListColumns::WIDE_FROM;

    footer(ui, snapshot);

    egui::Frame::new()
        .inner_margin(Margin {
            left: 32,
            right: 32,
            top: 24,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
            let counts = filter::counts(&snapshot.projects);
            let options = filter::FilterOptions::new(snapshot);
            header(ui, state, snapshot);
            ui.add_space(16.0);
            old_build_notice::show(ui, state, snapshot, core);
            services_strip::show(ui, state, snapshot);
            ui.add_space(10.0);
            if first_run::visible(&mut state.projects, snapshot) {
                first_run::show(ui, state, snapshot, core);
                return;
            }
            let mut changed = toolbar(ui, state, &counts, &options);
            ui.add_space(10.0);
            if state.projects.view.filter_count() > 0 {
                let shown = filter::visible(
                    &snapshot.projects,
                    &state.projects.view,
                    &state.projects.search,
                    &snapshot.components,
                )
                .len();
                changed |= filter::chip_row(ui, &mut state.projects, &options, shown, counts.all);
                ui.add_space(10.0);
            }
            changed |= project_list(ui, state, snapshot, core, wide);
            if changed {
                state.projects.save(snapshot, core);
            }
        });
    let _ = theme;
}

/// Title, count line, search box and + New project.
fn header(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot) {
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
    let count_line = filter::count_line(&snapshot.projects);
    painter.text(
        Pos2::new(rect.left(), rect.top() + 46.0),
        Align2::LEFT_CENTER,
        count_line,
        theme.body(13.0),
        theme.muted,
    );

    let can_create = snapshot.proxy.version.is_some();
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 16.0;
    // Without the Web proxy the button is a plain, greyed one (1.1h).
    let kind = if can_create {
        ButtonKind::Primary
    } else {
        ButtonKind::Secondary
    };
    let new_project = right.add(
        PenButton::new("+ New project")
            .kind(kind)
            .enabled(can_create),
    );
    if new_project.clicked() {
        state.dialog = Some(Dialog::NewProject);
    }
    search_box(&mut right, &mut state.projects.search);
}

/// The id of the search box, for Ctrl+F.
pub fn search_id() -> egui::Id {
    egui::Id::unique("project-search")
}

/// A 220-point search box with a magnifier.
pub(super) fn search_box(ui: &mut Ui, search: &mut String) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(220.0, 32.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        theme.surface,
        theme.line_stroke_of(theme.control),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 17.0, rect.center().y),
        Align2::CENTER_CENTER,
        icon::MAGNIFYING_GLASS,
        theme.body(14.0),
        theme.muted,
    );
    let field_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 32.0, rect.top() + 1.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 1.0),
    );
    let mut field = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field.add(
        egui::TextEdit::singleline(search)
            .id(search_id())
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new("Search projects").color(theme.muted))
            .font(theme.body(13.0))
            .text_color(theme.ink)
            .margin(Margin::ZERO)
            .align(Align2::LEFT_CENTER)
            .min_size(field_rect.size())
            .desired_width(field_rect.width()),
    );
}

/// Status tabs, Filter button and Sort. Returns whether the saved view changed.
fn toolbar(
    ui: &mut Ui,
    state: &mut UiState,
    counts: &Counts,
    options: &filter::FilterOptions,
) -> bool {
    let theme = theme();
    let mut changed = false;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 10.0;
    let tabs = [
        StatusTab::All,
        StatusTab::Running,
        StatusTab::Crashed,
        StatusTab::Stopped,
    ];
    let mut selected = tabs
        .iter()
        .position(|tab| *tab == state.projects.view.status)
        .unwrap_or(0);
    let segments = [
        Segment::new("All").count(counts.all),
        Segment::new("Running").count(counts.running),
        Segment::new("Crashed").count(counts.crashed),
        Segment::new("Stopped").count(counts.stopped),
    ];
    if pen::segmented(&mut row, &mut selected, &segments, 30.0, 13.0) {
        state.projects.view.status = tabs[selected];
        changed = true;
    }

    let filter_count = state.projects.view.filter_count();
    let filter_button = row.add(
        PenButton::new("Filter")
            .icon(icon::FUNNEL)
            .size(ButtonSize::Toolbar)
            .selected(state.projects.filter_open)
            .badge(filter_count),
    );
    if filter_button.clicked() {
        state.projects.filter_open = !state.projects.filter_open;
    }
    if state.projects.filter_open {
        changed |= filter::popup(&filter_button, &mut state.projects, options);
    }

    let mut right = row.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let sort = state.projects.view.sort;
    let sort_button = right.add(
        PenButton::new(format!("Sort: {}", sort_name(sort)))
            .size(ButtonSize::Select)
            .trailing_icon(icon::CARET_DOWN),
    );
    egui::Popup::menu(&sort_button)
        .id(egui::Id::unique("sort-menu"))
        .show(|ui| {
            for option in [
                ProjectSort::Name,
                ProjectSort::Status,
                ProjectSort::LastStarted,
            ] {
                let picked = ui
                    .selectable_label(sort == option, sort_name(option))
                    .clicked();
                if picked && sort != option {
                    state.projects.view.sort = option;
                    changed = true;
                }
            }
        });
    let _ = theme;
    changed
}

/// Returns the name of a sort order, as the Sort button shows it.
pub(super) fn sort_name(sort: ProjectSort) -> &'static str {
    match sort {
        ProjectSort::Name => "Name",
        ProjectSort::Status => "Status",
        ProjectSort::LastStarted => "Last started",
    }
}

/// Paints the header row of the project list, the loading list's too: the grey band with
/// rounded top corners and the column titles.
///
/// * `painter` - paints in the list.
/// * `rect` - the whole list.
/// * `columns` - where the columns start.
///
/// Returns the header row.
pub(super) fn list_header(painter: &egui::Painter, rect: Rect, columns: &ListColumns) -> Rect {
    let theme = theme();
    let radius = theme.radius_card;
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
    header
}

/// The bordered list: a fixed header row and the rows in a scroll area.
/// Returns whether the filters changed (Clear filters in the empty state).
fn project_list(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    wide: bool,
) -> bool {
    let theme = theme();
    let size = Vec2::new(ui.available_width(), ui.available_height());
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().clone();
    let radius = theme.radius_card;
    painter.rect_filled(rect, CornerRadius::same(radius), theme.surface);

    let columns = ListColumns::new(rect.left(), rect.width(), wide);
    let header = list_header(&painter, rect, &columns);

    let body = Rect::from_min_max(Pos2::new(rect.left(), header.bottom()), rect.max);
    let projects = filter::visible(
        &snapshot.projects,
        &state.projects.view,
        &state.projects.search,
        &snapshot.components,
    );
    if projects.is_empty() {
        let changed = empty_list(ui, state, snapshot, body);
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius),
            theme.line_stroke(),
            egui::StrokeKind::Inside,
        );
        return changed;
    }
    let mut list_ui = ui.new_child(UiBuilder::new().max_rect(body.shrink2(Vec2::new(0.0, 0.0))));
    list_ui.set_clip_rect(body);
    ScrollArea::vertical()
        .id_salt("project-list")
        .auto_shrink([false, false])
        .show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for project in projects {
                super::row::show(ui, state, project, &columns, snapshot, core);
            }
        });

    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        theme.line_stroke(),
        egui::StrokeKind::Inside,
    );
    false
}

/// The list body when no row is shown: "No projects yet" with + New project, or "No
/// projects match" with Clear filters. Returns whether the filters changed.
fn empty_list(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, body: Rect) -> bool {
    let theme = theme();
    let mut changed = false;
    let nothing_yet = snapshot.projects.is_empty();
    let area = body.shrink2(Vec2::new(0.0, 0.0));
    let painter = ui.painter().with_clip_rect(area);
    pen::hatch(&painter, area);
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(area.shrink(16.0))
            .layout(Layout::top_down(Align::Center).with_main_align(Align::Center)),
    );
    inner.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
    pen::card(Margin::symmetric(22, 16)).show(&mut inner, |ui| {
        ui.set_width(320.0);
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if nothing_yet {
                pen::text(ui, "No projects yet", theme.bold(17.0), theme.ink);
                pen::text(
                    ui,
                    "Create one, or add a folder you already have.",
                    theme.body(12.0),
                    theme.muted,
                );
                ui.add_space(4.0);
                let can_create = snapshot.proxy.version.is_some();
                if ui
                    .add(PenButton::primary("+ New project").enabled(can_create))
                    .clicked()
                {
                    state.dialog = Some(Dialog::NewProject);
                }
            } else {
                pen::text(ui, "No projects match", theme.bold(17.0), theme.ink);
                pen::text(
                    ui,
                    "Try another tab, search or filter.",
                    theme.body(12.0),
                    theme.muted,
                );
                ui.add_space(4.0);
                if ui
                    .add(PenButton::new("Clear filters").size(ButtonSize::Small))
                    .clicked()
                {
                    filter::clear(&mut state.projects.view);
                    state.projects.view.status = StatusTab::All;
                    state.projects.search.clear();
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Returns the footer's level and text: the latest notable event, or, while there is none
/// and no project yet (the first start, 1.1h), the welcome line with the data and projects
/// folders (spec: 1.1h).
///
/// * `snapshot` - the core's snapshot.
///
/// Returns `None` when the footer is not shown.
fn footer_line(snapshot: &Snapshot) -> Option<(NoticeLevel, String)> {
    if let Some(notice) = &snapshot.footer {
        let text = notice.text.replace("{ago}", &ago(notice.at_ms, now_ms()));
        return Some((notice.level, text));
    }
    if !snapshot.projects.is_empty() {
        return None;
    }
    Some((
        NoticeLevel::Info,
        format!(
            "Welcome to PenDevo · data in {}, projects in {}",
            snapshot.folders.data.display(),
            snapshot.folders.projects.display()
        ),
    ))
}

/// The footer line with the latest notable event, or the welcome line on the first start.
fn footer(ui: &mut Ui, snapshot: &Snapshot) {
    let theme = theme();
    let Some((level, text)) = footer_line(snapshot) else {
        return;
    };
    egui::Panel::bottom("projects-footer")
        .resizable(false)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(theme.surface)
                .inner_margin(Margin::symmetric(32, 12)),
        )
        .show(ui, |ui| {
            let rect = ui.max_rect().expand2(Vec2::new(32.0, 12.0));
            ui.painter().line_segment(
                [
                    Pos2::new(rect.left(), rect.top() + 0.5),
                    Pos2::new(rect.right(), rect.top() + 0.5),
                ],
                theme.line_stroke(),
            );
            let (line, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
            let color = match level {
                NoticeLevel::Info => theme.disabled,
                NoticeLevel::Success => theme.ok,
                NoticeLevel::Warning => theme.warn,
                NoticeLevel::Error => theme.error_dot,
            };
            let painter = ui.painter();
            painter.circle_filled(Pos2::new(line.left() + 4.0, line.center().y), 4.0, color);
            painter.text(
                Pos2::new(line.left() + 16.0, line.center().y),
                Align2::LEFT_CENTER,
                text,
                theme.body(12.0),
                theme.muted,
            );
        });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pendevo_core::api::{Folders, Notice};

    use super::*;

    /// A snapshot with no project and no notice: the first start.
    fn first_start() -> Snapshot {
        Snapshot {
            folders: Folders {
                data: PathBuf::from(r"D:\PenDevo\data"),
                projects: PathBuf::from(r"D:\PenDevo\www"),
                ..Folders::default()
            },
            ..Snapshot::default()
        }
    }

    #[test]
    fn the_first_start_welcomes_the_user_with_the_folders() {
        let (level, text) = footer_line(&first_start()).unwrap();
        assert_eq!(level, NoticeLevel::Info);
        assert_eq!(
            text,
            r"Welcome to PenDevo · data in D:\PenDevo\data, projects in D:\PenDevo\www"
        );
    }

    #[test]
    fn a_notice_takes_the_place_of_the_welcome_line() {
        let mut snapshot = first_start();
        snapshot.footer = Some(Notice {
            id: 1,
            level: NoticeLevel::Success,
            text: "Installed PHP 8.4.15.".to_owned(),
            at_ms: 0,
            action: None,
        });
        assert_eq!(
            footer_line(&snapshot),
            Some((NoticeLevel::Success, "Installed PHP 8.4.15.".to_owned()))
        );
    }
}
