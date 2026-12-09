// 1.1, 1.1b, 1.1f, 1.1fh, 1.1g, 1.1i, 1.1l, 1.1m, 1.1n, 1.1o, 1.1r, 1.1s, 1.1t, 1.1u, 1.1v, 1.1w, 1.1x, 1.1y: one project row and its detail area.

//! A 44-point project row (chevron, status dot, name and domain, runtime and server chips,
//! status word, actions) and, when open, its details at full width indented to the name:
//! progress, the error line, process chips, the Xdebug state, a suggestion or a warning. A
//! project that waits for a database instance it starts with shows that instance as its
//! first chip; one whose instance did not start says so, with the instance's log (1.1m). A
//! row has a terminal icon in every status but Not set up, and a stale `public/hot` shows as
//! a warning with Remove public/hot (1.1n). A started project waits for its address to answer HTTP,
//! and one that gave no answer within its start timeout runs on with a warning (1.1o).

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, Pos2, Rect, Sense, Shape, Stroke, Ui,
    UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, HttpCheck, MissingBuild, OpenTarget, ProcessKind, ProcessState,
    ProcessView, ProjectStatus, ProjectView, ProjectWarning, ShareRequest, ShareState, ShareView,
    Snapshot,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::project::Runtime;
use pendevo_core::services::php_cgi::XDEBUG_PORT;

use super::{has_details, opens_by_itself};
use crate::app::{Dialog, Page, ProjectTab, UiState};
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::format::{self, duration, now_ms};
use crate::ui::pages::projects::open_link;
use crate::ui::pen::{self, ButtonKind, ButtonSize, DotStyle, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::list_columns::{Column, ListColumns};
use crate::ui::widgets::missing_build;
use crate::ui::widgets::needs_a_look;
use crate::ui::widgets::project_menu;
use crate::ui::widgets::share_qr;

/// Draws one row and, when it is open, its details.
///
/// * `ui` - the list's ui (vertical, no item spacing).
/// * `state` - the UI state.
/// * `project` - the project.
/// * `columns` - the column positions.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    project: &ProjectView,
    columns: &ListColumns,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let id = project.project.name.clone();
    let details = has_details(project);
    let open = details && state.projects.is_open(project);
    let width = ui.available_width();

    let (rect, row_response) =
        ui.allocate_exact_size(Vec2::new(width, theme.row_height), Sense::hover());
    let hovered =
        ui.rect_contains_pointer(rect) || state.projects.preview_hover.as_ref() == Some(&id);
    let fill = row_fill(project, hovered);
    let background = ui.painter().add(Shape::Noop);
    let painter = ui.painter().clone();
    if project.status == ProjectStatus::NotSetUp {
        // A project that is not set up yet has a dashed border (1.1g).
        painter.extend(Shape::dashed_line(
            &[rect.left_top(), rect.right_top()],
            Stroke::new(theme.stroke_line, theme.control),
            3.0,
            3.0,
        ));
    } else {
        painter.line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(theme.stroke_line, theme.chip),
        );
    }
    let center_y = rect.center().y;

    // Chevron.
    if details {
        let chevron = cell(columns.chevron, rect, 26.0);
        let response = ui.interact(
            chevron,
            egui::Id::unique(("project-chevron", &id)),
            Sense::click(),
        );
        let glyph = if open {
            icon::CARET_UP
        } else {
            icon::CARET_DOWN
        };
        let color = if response.hovered() {
            theme.ink
        } else {
            theme.ink2
        };
        painter.text(
            chevron.center(),
            Align2::CENTER_CENTER,
            glyph,
            theme.body(14.0),
            color,
        );
        if response.clicked() {
            state.projects.open_rows.insert(id.clone(), !open);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    // Status dot.
    let (dot_color, dot_style) = status_dot(project.status);
    pen::paint_dot(
        &painter,
        Pos2::new(columns.dot.left + 5.0, center_y),
        9.0,
        dot_color,
        dot_style,
    );

    // Name (opens the project page) and domain.
    let name_galley =
        painter.layout_no_wrap(project.name().to_owned(), theme.bold(14.0), theme.ink);
    let name_rect = Rect::from_min_size(
        Pos2::new(columns.name.left, center_y - name_galley.size().y / 2.0),
        name_galley.size(),
    );
    let name_response = ui.interact(
        name_rect,
        egui::Id::unique(("project-name", &id)),
        Sense::click(),
    );
    let name_hovered =
        name_response.hovered() || (hovered && state.projects.preview_hover.as_ref() == Some(&id));
    let name_color = if name_hovered {
        theme.primary
    } else {
        theme.ink
    };
    painter.galley(name_rect.min, name_galley, name_color);
    let mut domain_left = name_rect.right() + 8.0;
    // The marks after the name start here, moved right by the hover arrow.
    let mut marks_left = name_rect.right();
    if project.is_new() {
        // Found in a parked folder and not opened, started or changed yet (1.1u).
        let tag_left = name_rect.right() + 8.0 + if name_hovered { 6.0 } else { 0.0 };
        let galley = painter.layout_no_wrap("New".to_owned(), theme.body(11.0), theme.primary_dark);
        let tag = Rect::from_min_size(
            Pos2::new(tag_left, center_y - 9.0),
            Vec2::new(galley.size().x + 12.0, 18.0),
        );
        painter.rect_filled(tag, CornerRadius::same(4), theme.primary_tint);
        painter.galley(
            Pos2::new(tag.left() + 6.0, center_y - galley.size().y / 2.0),
            galley,
            theme.primary_dark,
        );
        let response = ui.interact(tag, egui::Id::unique(("project-new", &id)), Sense::hover());
        let tip = new_tag_tooltip(project);
        if state.projects.preview_new_tip.as_ref() == Some(&id) {
            response.show_tooltip_ui(|ui| new_tag_tooltip_ui(ui, &tip));
        } else {
            response.on_hover_ui(|ui| new_tag_tooltip_ui(ui, &tip));
        }
        marks_left = tag.right() + 4.0 - if name_hovered { 6.0 } else { 0.0 };
        domain_left = tag.right() + 8.0 - if name_hovered { 6.0 } else { 0.0 };
    }
    let problems = needs_a_look::row_problems(project);
    if !problems.is_empty() {
        // The project check found something: the amber mark opens the page with the dialog
        // (1.1t).
        let mark_left = marks_left + 4.0 + if name_hovered { 6.0 } else { 0.0 };
        let mark = Rect::from_min_size(Pos2::new(mark_left, center_y - 9.0), Vec2::new(18.0, 18.0));
        painter.rect_filled(mark, CornerRadius::same(4), theme.warn_box);
        needs_a_look::paint_warn_triangle(&painter, mark.center(), 14.0, theme.warn);
        let label = format!("{} needs a look", project.name());
        let response = ui.interact(
            mark,
            egui::Id::unique(("project-needs-a-look", &id)),
            Sense::click(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let tip = needs_a_look::row_tooltip(&problems);
        if state.projects.preview_problem_tip.as_ref() == Some(&id) {
            response.show_tooltip_text(tip.as_str());
        }
        let response = response
            .on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            let tab = crate::ui::pages::project::first_tab(project.status);
            state.navigate(Page::Project(id.clone(), tab));
            state.dialog = Some(Dialog::ProjectProblems(id.clone()));
        }
        domain_left = mark.right() + 8.0 - if name_hovered { 6.0 } else { 0.0 };
    }
    if let Some(share) = &project.share {
        // Amber while the public address does not reach the project (1.1s).
        let (word, fill, ink) = match share.state {
            ShareState::Live => ("Shared", theme.primary_tint, theme.primary_dark),
            ShareState::Starting | ShareState::Checking => {
                ("Sharing…", theme.primary_tint, theme.primary_dark)
            }
            ShareState::NotReachable { .. } => {
                ("Not reachable yet", theme.warn_box, theme.warn_text)
            }
        };
        let tag_left = domain_left + if name_hovered { 6.0 } else { 0.0 };
        let galley = painter.layout_no_wrap(word.to_owned(), theme.body(11.0), ink);
        let tag = Rect::from_min_size(
            Pos2::new(tag_left, center_y - 9.0),
            Vec2::new(galley.size().x + 12.0, 18.0),
        );
        painter.rect_filled(tag, CornerRadius::same(4), fill);
        painter.galley(
            Pos2::new(tag.left() + 6.0, center_y - galley.size().y / 2.0),
            galley,
            ink,
        );
        domain_left = tag.right() + 8.0 - if name_hovered { 6.0 } else { 0.0 };
    }
    if name_hovered {
        painter.line_segment(
            [
                Pos2::new(name_rect.left(), name_rect.bottom() - 1.0),
                Pos2::new(name_rect.right(), name_rect.bottom() - 1.0),
            ],
            Stroke::new(1.0, theme.primary),
        );
        painter.text(
            Pos2::new(name_rect.right() + 4.0, center_y),
            Align2::LEFT_CENTER,
            "›",
            theme.body(15.0),
            theme.primary,
        );
        domain_left += 6.0;
    }
    if name_response.clicked() {
        let tab = crate::ui::pages::project::first_tab(project.status);
        state.navigate(Page::Project(id.clone(), tab));
    }
    name_response.on_hover_cursor(egui::CursorIcon::PointingHand);
    // The domain is a link to the project's address; under about 20 points it is hidden
    // (design updates BL 10, 11).
    let domain_width = columns.name.right() - domain_left;
    if domain_width > 20.0 {
        let preview = state.projects.preview_domain_tip.as_ref() == Some(&id);
        open_link::domain_link(
            ui,
            Pos2::new(domain_left, center_y + 1.0),
            domain_width,
            project,
            snapshot,
            core,
            preview,
            "row",
        );
    }

    // Runtime and server chips; the chip of a missing build is red (1.1l).
    let missing = missing_build::missing_builds(project);
    let runtime_missing = missing.iter().any(|build| {
        matches!(
            (&project.project.runtime, build.kind),
            (Runtime::Php(_), ComponentKind::Php) | (Runtime::Js(_), _)
        )
    });
    let server_missing = missing
        .iter()
        .any(|build| matches!(build.kind, ComponentKind::Apache | ComponentKind::Nginx));
    paint_chip(
        &painter,
        columns.runtime,
        center_y,
        &format::runtime_label(&project.project.runtime, &snapshot.components),
        runtime_missing,
    );
    paint_chip(
        &painter,
        columns.server,
        center_y,
        &format::server_label(project),
        server_missing,
    );

    // Port and On start on a wide window.
    if let Some(column) = columns.port {
        painter.text(
            Pos2::new(column.left, center_y),
            Align2::LEFT_CENTER,
            format!(":{}", project.project.backend_port()),
            theme.mono(12.0),
            theme.ink2,
        );
    }
    if let Some(column) = columns.on_start {
        let commands = &project.project.commands.processes;
        let on_start = match commands.first() {
            None => "—".to_owned(),
            Some(first) if commands.len() == 1 => first.command.clone(),
            Some(first) => format!("{} +{} more", first.command, commands.len() - 1),
        };
        paint_truncated(
            &painter,
            Pos2::new(column.left, center_y),
            &on_start,
            theme.mono(12.0),
            theme.ink2,
            column.width,
        );
    }

    // Status word, or what is missing (it may run into the free space of the actions).
    if missing.is_empty() {
        painter.text(
            Pos2::new(columns.status.left, center_y),
            Align2::LEFT_CENTER,
            format::status_word(project.status),
            theme.body(12.0),
            status_color(project.status),
        );
    } else {
        painter.text(
            Pos2::new(columns.status.left, center_y),
            Align2::LEFT_CENTER,
            missing_build::missing_text(&missing),
            theme.body(12.0),
            theme.error_text,
        );
    }

    // Actions.
    let actions_rect = Rect::from_min_max(
        Pos2::new(columns.actions.left, rect.top()),
        Pos2::new(columns.actions.right(), rect.bottom()),
    );
    let mut actions = ui.new_child(
        UiBuilder::new()
            .max_rect(actions_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    actions.spacing_mut().item_spacing.x = 6.0;
    row_actions(&mut actions, state, project, &missing, snapshot, core);

    let _ = row_response;
    let mut bottom = rect.bottom();
    if open {
        bottom = show_details(
            ui,
            state,
            project,
            snapshot,
            rect.left() + 58.0,
            width,
            core,
        );
    }
    let full = Rect::from_min_max(rect.min, Pos2::new(rect.right(), bottom));
    ui.painter().set(
        background,
        Shape::rect_filled(full, CornerRadius::ZERO, fill),
    );
}

/// The background of a row.
fn row_fill(project: &ProjectView, hovered: bool) -> Color32 {
    let theme = theme();
    if project.status == ProjectStatus::Crashed {
        theme.error_row
    } else if matches!(
        project.warning,
        Some(ProjectWarning::WrongPort { .. } | ProjectWarning::StaleViteHot)
    ) {
        theme.warn_row
    } else if project.status == ProjectStatus::NotSetUp {
        theme.paper
    } else if hovered {
        theme.sidebar
    } else {
        theme.surface
    }
}

/// Returns the dot colour and style of a project status.
///
/// * `status` - the status.
pub fn status_dot(status: ProjectStatus) -> (Color32, DotStyle) {
    let theme = theme();
    match status {
        ProjectStatus::Running => (theme.ok, DotStyle::Filled),
        ProjectStatus::InTerminal => (theme.ok, DotStyle::Dashed),
        ProjectStatus::Starting => (theme.primary, DotStyle::Filled),
        ProjectStatus::Stopping => (theme.warn, DotStyle::Filled),
        ProjectStatus::Crashed => (theme.error_dot, DotStyle::Filled),
        ProjectStatus::Stopped => (theme.disabled, DotStyle::Filled),
        ProjectStatus::NotSetUp => (theme.disabled, DotStyle::Dashed),
    }
}

/// Returns the colour of a status word.
///
/// * `status` - the status.
pub fn status_color(status: ProjectStatus) -> Color32 {
    let theme = theme();
    match status {
        ProjectStatus::Running | ProjectStatus::InTerminal => theme.ok,
        ProjectStatus::Starting => theme.primary,
        ProjectStatus::Stopping => theme.warn_text,
        ProjectStatus::Crashed => theme.error_text,
        ProjectStatus::Stopped | ProjectStatus::NotSetUp => theme.muted,
    }
}

/// A square cell of a column, centred on the row.
fn cell(column: Column, row: Rect, size: f32) -> Rect {
    Rect::from_center_size(
        Pos2::new(column.left + column.width / 2.0, row.center().y),
        Vec2::new(size.min(column.width), size),
    )
}

/// Paints a grey chip at the left of a column, cut to the column's width; red when it names a
/// missing build.
fn paint_chip(painter: &egui::Painter, column: Column, center_y: f32, text: &str, missing: bool) {
    let theme = theme();
    let (fill, color) = if missing {
        (theme.error_box, theme.error_text)
    } else {
        (theme.chip, theme.ink2)
    };
    let galley = painter.layout_no_wrap(text.to_owned(), theme.body(12.0), color);
    let width = (galley.size().x + 16.0).min(column.width);
    let rect = Rect::from_min_size(
        Pos2::new(column.left, center_y - 11.0),
        Vec2::new(width, 22.0),
    );
    painter.rect_filled(rect, CornerRadius::same(theme.radius_chip), fill);
    let clipped = painter.with_clip_rect(
        rect.shrink2(Vec2::new(4.0, 0.0))
            .intersect(painter.clip_rect()),
    );
    clipped.galley(
        Pos2::new(rect.left() + 8.0, center_y - galley.size().y / 2.0),
        galley,
        color,
    );
}

/// Paints text on one line, cut with an ellipsis to a width.
fn paint_truncated(
    painter: &egui::Painter,
    left_center: Pos2,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_width: f32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
    let galley = painter.layout_job(job);
    let pos = Pos2::new(left_center.x, left_center.y - galley.size().y / 2.0);
    painter.galley(pos, galley, color);
}

/// The buttons at the right of a row, added right to left.
fn row_actions(
    ui: &mut Ui,
    state: &mut UiState,
    project: &ProjectView,
    missing: &[MissingBuild],
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let id = project.project.name.clone();
    let enabled = !project.busy;
    let menu = ui.add(
        PenButton::new("···")
            .size(ButtonSize::Row)
            .selected(state.projects.menu.as_ref() == Some(&id)),
    );
    if menu.clicked() {
        if state.projects.menu.as_ref() == Some(&id) {
            state.projects.menu = None;
        } else {
            state.projects.menu = Some(id.clone());
        }
    }
    project_menu::show(&menu, state, project, snapshot, core);
    let row = |text: &str| PenButton::new(text).size(ButtonSize::Row).enabled(enabled);
    if !missing.is_empty() {
        // A missing build cannot start: Install takes the place of Start or Restart (1.1l).
        missing_build::install_button(ui, project, missing, snapshot, core, true);
        return;
    }
    // Share (running only), then the terminal icon right after the status's buttons in every
    // status but Not set up, which has its own Open terminal button (design updates AG.4).
    if project.status == ProjectStatus::Running {
        share_button(ui, state, project);
    } else if project.status == ProjectStatus::Starting {
        // Share greyed out in its Running place, so the buttons stay put when the project
        // turns Running (design updates BL 14).
        let button = PenButton::new("")
            .icon(icon::SHARE_NETWORK)
            .size(ButtonSize::Row)
            .enabled(false);
        ui.add(button)
            .accessible_name(format!("Share {}", project.name()))
            .on_disabled_hover_text("Share once the project runs");
    }
    if project.status != ProjectStatus::NotSetUp {
        terminal_button(ui, state, project, core, ButtonSize::Row);
    }
    match project.status {
        ProjectStatus::Running => {
            if ui
                .add(row("Stop").kind(ButtonKind::DangerOutline))
                .clicked()
            {
                core.send(Command::StopProject(id));
            }
            if ui.add(row("Open")).clicked() {
                core.send(Command::Open(OpenTarget::Url(project_url(
                    project, snapshot,
                ))));
            }
        }
        ProjectStatus::Crashed => {
            // Restart also opens the project's address, as Start does (design updates BL 14).
            let preview = state.projects.preview_start_tip.as_ref() == Some(&id);
            let restart = row("Restart").selected(preview);
            let tip = open_link::restart_tooltip(project, snapshot);
            let response = open_link::button_tip(ui.add(restart), tip, preview);
            if response.clicked() {
                open_link::restart(project, snapshot, core);
            }
            if ui.add(row("View log")).clicked() {
                state.navigate(Page::Project(id, ProjectTab::Logs));
            }
        }
        ProjectStatus::Starting => {
            // The buttons of a Running row, so nothing moves when it turns Running; Open
            // shows the start page with the progress (design updates BL 14).
            let stop = row("Stop").kind(ButtonKind::DangerOutline);
            if ui.add(stop).clicked() {
                core.send(Command::StopProject(id.clone()));
            }
            if open_link::starting_row_has_open(project, snapshot) {
                let preview = state.projects.preview_start_tip.as_ref() == Some(&id);
                let open = row("Open").selected(preview);
                let tip = open_link::starting_open_tooltip(project, snapshot);
                let response = open_link::button_tip(ui.add(open), tip, preview);
                if response.clicked() {
                    core.send(Command::Open(OpenTarget::Url(open_link::browser_url(
                        project, snapshot,
                    ))));
                }
            }
        }
        ProjectStatus::Stopping => {
            let stop = row("Stop").kind(ButtonKind::DangerOutline).enabled(false);
            ui.add(stop);
            if ui.add(row("View log")).clicked() {
                state.navigate(Page::Project(id, ProjectTab::Logs));
            }
        }
        ProjectStatus::Stopped => {
            // Start also opens the project's address, where the start page shows the
            // progress (design updates BL 9).
            let preview = state.projects.preview_start_tip.as_ref() == Some(&id);
            let start = row("Start")
                .kind(ButtonKind::PrimaryOutline)
                .selected(preview);
            let response = open_link::start_tip(ui.add(start), project, snapshot, preview);
            if response.clicked() {
                open_link::start(project, snapshot, core);
            }
        }
        ProjectStatus::NotSetUp => {
            if ui.add(row("Open terminal")).clicked() {
                core.send(Command::OpenTerminal(id));
            }
        }
        ProjectStatus::InTerminal => {
            if ui
                .add(row("Stop…").kind(ButtonKind::DangerOutline))
                .clicked()
            {
                state.dialog = Some(Dialog::StopExternal(id));
            }
            if ui.add(row("Open")).clicked() {
                core.send(Command::Open(OpenTarget::Url(project_url(
                    project, snapshot,
                ))));
            }
        }
    }
}

/// The tooltip of the share button while the project is shared.
/// What the New tag's tooltip says (1.1u): where the project was found and, when its name
/// got a number, why.
struct NewTip {
    /// The parked folder.
    folder: String,
    /// "Named api-2: <what was taken> is used by ", who has it, and whether that is a path.
    naming: Option<(String, String, bool)>,
}

/// Returns the New tag's tooltip of a project found in a parked folder.
///
/// * `project` - the project.
fn new_tag_tooltip(project: &ProjectView) -> NewTip {
    let origin = project.project.parked.as_ref();
    let folder = origin
        .map(|origin| origin.folder.display().to_string())
        .unwrap_or_default();
    let naming = origin
        .and_then(|origin| origin.named.as_ref())
        .map(|named| {
            // A taken name is held by a project folder; a taken domain by a project's name.
            let path = !named.taken.contains('.');
            (
                format!("Named {}: {} is used by ", project.name(), named.taken),
                named.by.clone(),
                path,
            )
        });
    NewTip { folder, naming }
}

/// Draws the New tag's tooltip: "Found in <folder> · New until you open or start it", and
/// the naming reason under it.
///
/// * `ui` - the tooltip.
/// * `tip` - what it says.
fn new_tag_tooltip_ui(ui: &mut Ui, tip: &NewTip) {
    let theme = theme();
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    ui.horizontal(|ui| {
        pen::text(ui, "Found in ", theme.body(12.0), theme.ink);
        pen::text(ui, tip.folder.as_str(), theme.mono(12.0), theme.ink);
        pen::text(
            ui,
            " · New until you open or start it",
            theme.body(12.0),
            theme.ink,
        );
    });
    if let Some((named, by, path)) = &tip.naming {
        ui.horizontal(|ui| {
            pen::text(ui, named.as_str(), theme.body(12.0), theme.ink);
            let font = if *path {
                theme.mono(12.0)
            } else {
                theme.body(12.0)
            };
            pen::text(ui, by.as_str(), font, theme.ink);
        });
    }
}

pub const SHARED_TIP: &str = "Shared · stop it with Stop sharing in the blue bar";

/// Draws the icon button next to Stop that shares a running project (design updates O.10).
/// It opens Share project; while the project is shared it stays blue but does nothing, as the
/// share is stopped in the blue bar or the ··· menu.
///
/// * `ui` - the right-to-left action cell.
/// * `state` - the UI state, for the dialog.
/// * `project` - the project.
fn share_button(ui: &mut Ui, state: &mut UiState, project: &ProjectView) {
    let button = PenButton::new("")
        .icon(icon::SHARE_NETWORK)
        .size(ButtonSize::Row);
    share_button_with(ui, state, project, button);
}

/// Draws the share button of the project page header: "Share", or "Shared" while the project
/// is shared, when it stays blue but does nothing (design updates O.10).
///
/// * `ui` - the right-to-left action row of the header.
/// * `state` - the UI state, for the dialog.
/// * `project` - the project.
pub fn share_header_button(ui: &mut Ui, state: &mut UiState, project: &ProjectView) {
    let label = if project.share.is_some() {
        "Shared"
    } else {
        "Share"
    };
    let button = PenButton::new(label).icon(icon::SHARE_NETWORK);
    share_button_with(ui, state, project, button);
}

/// Gives a share button its look and tooltip from the share state, draws it and opens Share
/// project on a click while the project is not shared.
///
/// * `ui` - where to draw.
/// * `state` - the UI state, for the dialog.
/// * `project` - the project.
/// * `button` - the button with its label, icon and size.
fn share_button_with(ui: &mut Ui, state: &mut UiState, project: &ProjectView, button: PenButton) {
    let shared = project.share.is_some();
    let (kind, tip) = if shared {
        (ButtonKind::PrimaryOutline, SHARED_TIP)
    } else {
        (ButtonKind::Secondary, "Share on the internet")
    };
    let button = button.kind(kind).enabled(!project.busy).inert(shared);
    let response = ui
        .add(button)
        .accessible_name(format!("Share {}", project.name()))
        .on_hover_text(tip);
    if response.clicked() && !shared {
        state.dialog = Some(Dialog::ShareProject(project.project.name.clone()));
    }
}

/// Draws the terminal icon button that opens a terminal with the project's runtime on
/// PATH, like Open terminal here (1.1n). The project page header has it too (1.3n).
///
/// * `ui` - the right-to-left action cell.
/// * `state` - the UI state; a preview may show the tooltip.
/// * `project` - the project.
/// * `core` - for Open terminal.
/// * `size` - the button size: `Row` in a row, `Normal` in the project page header.
pub fn terminal_button(
    ui: &mut Ui,
    state: &UiState,
    project: &ProjectView,
    core: &CoreHandle,
    size: ButtonSize,
) {
    let tip = terminal_tip(&project.project.runtime);
    let button = PenButton::new("").icon(icon::TERMINAL).size(size);
    let response = ui
        .add(button)
        .accessible_name(format!("Open terminal for {}", project.name()));
    if state.projects.preview_terminal_tip.as_ref() == Some(&project.project.name) {
        response.show_tooltip_text(tip.as_str());
    }
    let response = response.on_hover_text(tip);
    if response.clicked() {
        core.send(Command::OpenTerminal(project.project.name.clone()));
    }
}

/// Returns the tooltip of the terminal icon: what the terminal has on PATH.
///
/// * `runtime` - the project's runtime.
fn terminal_tip(runtime: &Runtime) -> String {
    match runtime {
        Runtime::Php(php) if php.node.is_some() => {
            "Open terminal with this project's PHP, Composer and Node.js".to_owned()
        }
        Runtime::Php(_) => "Open terminal with this project's PHP and Composer".to_owned(),
        Runtime::Js(js) => format!(
            "Open terminal with this project's {}",
            format::engine_full_name(js.engine)
        ),
    }
}

/// Returns the URL Open goes to.
///
/// * `project` - the project.
/// * `snapshot` - the proxy port and whether local HTTPS is on.
pub fn project_url(project: &ProjectView, snapshot: &Snapshot) -> String {
    snapshot
        .https
        .url(&project.project.domain, snapshot.settings.proxy.port)
}

/// Draws the detail area of an open row. Returns its bottom edge.
fn show_details(
    ui: &mut Ui,
    state: &mut UiState,
    project: &ProjectView,
    snapshot: &Snapshot,
    left: f32,
    width: f32,
    core: &CoreHandle,
) -> f32 {
    let theme = theme();
    let top = ui.cursor().top();
    let inner_width = width - (left - ui.max_rect().left()) - 12.0;
    let id = project.project.name.clone();
    let mut details = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(
                Pos2::new(left, top),
                Vec2::new(inner_width, f32::INFINITY),
            ))
            .layout(Layout::top_down(Align::Min)),
    );
    details.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
    let small = theme.body(12.0);

    if let Some(progress) = &project.progress {
        let mut line = progress.clone();
        let mut color = theme.ink2;
        if project.waiting_for.is_some()
            && let Some(started) = project.last_started_ms
        {
            line.push_str(&format!(
                " · {}",
                duration(now_ms().saturating_sub(started))
            ));
        }
        if let HttpCheck::Waiting { since_ms, .. } = &project.http {
            // Starting until the address answers HTTP (1.1o).
            line.push_str(&format!(
                " · {}",
                duration(now_ms().saturating_sub(*since_ms))
            ));
            color = theme.primary_dark;
        }
        pen::wrapped(&mut details, line, small.clone(), color);
    }
    if let Some(warning) = project.http.warning() {
        // No HTTP answer within the start timeout: it keeps running (1.1o).
        let mut view_log = false;
        details.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            pen::text(ui, warning, small.clone(), theme.warn_text);
            view_log = ui
                .add(PenButton::new("View log").size(ButtonSize::Tiny))
                .clicked();
        });
        if view_log {
            state.navigate(Page::Project(id.clone(), ProjectTab::Logs));
        }
    }
    if let Some(error) = &project.error {
        match &project.failed_link {
            Some(instance) => {
                let mut view_log = false;
                details.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    pen::text(
                        ui,
                        format!("{error} · the project was not started"),
                        small.clone(),
                        theme.error_text,
                    );
                    view_log = ui
                        .add(PenButton::new("View log").size(ButtonSize::Tiny))
                        .clicked();
                });
                if view_log {
                    state.dialog = Some(Dialog::ServiceLog(ServiceLog::Instance(instance.clone())));
                }
            }
            None => {
                pen::wrapped(&mut details, error, small.clone(), theme.error_text);
            }
        }
    }
    if project.status == ProjectStatus::NotSetUp && project.suggestion.is_none() {
        let mut set_start = false;
        pen::text_and_buttons(
            &mut details,
            |ui| {
                set_start = ui
                    .add(PenButton::new("Set start command").size(ButtonSize::Small))
                    .clicked();
            },
            |ui| {
                pen::spans(
                    ui,
                    &[
                        (
                            "Empty folder. Open a terminal and run a setup tool, e.g. ",
                            small.clone(),
                            theme.ink2,
                        ),
                        ("npm create astro@latest .", theme.mono(12.0), theme.ink),
                    ],
                );
            },
        );
        if set_start {
            state.dialog = Some(Dialog::OnStart(id.clone()));
        }
    }
    if !project.processes.is_empty() {
        // Chips on one line share a height, so they line up.
        let any_button = project
            .processes
            .iter()
            .any(|process| process_button(process).is_some());
        let chip_height = if any_button { 28.0 } else { 22.0 };
        details.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            if let Some(instance) = &project.waiting_for
                && let Some(view) = snapshot
                    .instances
                    .iter()
                    .find(|view| view.instance.name == *instance)
            {
                instance_chip(ui, view, chip_height);
            }
            for process in &project.processes {
                process_chip(ui, state, project, process, chip_height, core);
            }
        });
    }
    let mut start_on_open = project.project.behaviour.start_on_open;
    if pen::checkbox(
        &mut details,
        &mut start_on_open,
        "Start when PenDevo opens",
        true,
    )
    .changed()
    {
        core.send(Command::SetProjectStartOnOpen {
            project: id.clone(),
            on: start_on_open,
        });
    }
    if project.project.xdebug
        && matches!(project.project.runtime, Runtime::Php(_))
        && project.status.filter_group() == pendevo_core::api::StatusGroup::Running
    {
        pen::text(
            &mut details,
            format!("Xdebug on · port {XDEBUG_PORT}"),
            small.clone(),
            theme.muted,
        );
    }
    if let Some(terminal) = &project.terminal_process {
        pen::text(
            &mut details,
            format!(
                "Started from a terminal · {} PID {} · :{} · logs are in that terminal",
                terminal.image, terminal.pid, terminal.port
            ),
            small.clone(),
            theme.ink2,
        );
    }
    if let Some(share) = &project.share {
        share_bar(&mut details, state, project, share, core);
    }
    if let Some(suggestion) = &project.suggestion {
        suggestion_bar(&mut details, state, project, suggestion, core);
    }
    if let Some(warning) = &project.warning {
        let text = match warning {
            ProjectWarning::WrongPort {
                listening,
                expected,
            } => format!(
                "Listening on :{listening}, not on its port :{expected}, so {} can't reach it.",
                project.project.domain
            ),
            ProjectWarning::StaleViteHot => " is left from a Vite dev server that stopped. The page loads CSS and JS from Vite and looks broken.".to_owned(),
            ProjectWarning::Text(text) => text.clone(),
        };
        details.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if matches!(warning, ProjectWarning::StaleViteHot) {
                pen::text(ui, "public/hot", theme.mono(12.0), theme.warn_text);
            }
            pen::text(ui, text, small.clone(), theme.warn_text);
            ui.add_space(4.0);
            match warning {
                ProjectWarning::WrongPort { .. } => {
                    if pen::link(ui, "Fix start command", 12.0).clicked() {
                        state.dialog = Some(Dialog::OnStart(id.clone()));
                    }
                }
                ProjectWarning::StaleViteHot => {
                    if pen::link(ui, "Remove public/hot", 12.0).clicked() {
                        core.send(Command::RemoveViteHot(id.clone()));
                    }
                }
                ProjectWarning::Text(_) => {}
            }
        });
    }
    let bottom = details.min_rect().bottom() + 10.0;
    ui.allocate_rect(
        Rect::from_min_max(
            Pos2::new(ui.max_rect().left(), top),
            Pos2::new(ui.max_rect().left() + width, bottom),
        ),
        Sense::hover(),
    );
    let _ = opens_by_itself;
    bottom
}

/// The blue bar of a shared project. Live: its public address, Copy link, Open and Stop
/// sharing; Copy link copies the address and opens the popup with its QR code (1.1r). While
/// the tunnel starts or its address is checked: what runs, and Stop sharing. When the address
/// did not reach the project (1.1s): why, a hint for the user's own browser, Copy link, Check
/// again, New link (quick links only) and Stop sharing. The project page draws the same bar
/// under its header (1.3n).
///
/// * `ui` - the detail area.
/// * `state` - the UI state, for the Copy link popup.
/// * `project` - the project.
/// * `share` - how it is shared.
/// * `core` - for Open, Check again, New link and Stop sharing.
pub fn share_bar(
    ui: &mut Ui,
    state: &mut UiState,
    project: &ProjectView,
    share: &ShareView,
    core: &CoreHandle,
) {
    let theme = theme();
    let problem = match share.state {
        ShareState::NotReachable { reason, checking } => Some((reason, checking)),
        _ => None,
    };
    // Copy link works once the address is known and the check has ended.
    let copyable = match share.state {
        ShareState::Live | ShareState::NotReachable { .. } => share.url.as_ref(),
        ShareState::Starting | ShareState::Checking => None,
    };
    let quick = share.request == ShareRequest::Quick;
    egui::Frame::new()
        .fill(theme.primary_tint)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin {
            left: 10,
            right: 6,
            top: 5,
            bottom: 5,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut copy_button = None;
            let mut open = false;
            let mut stop = false;
            let mut check_again = false;
            let mut new_link = false;
            pen::text_and_buttons(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    stop = ui
                        .add(PenButton::new("Stop sharing").size(ButtonSize::Small))
                        .clicked();
                    if let Some((_, checking)) = problem {
                        if quick {
                            new_link = ui
                                .add(
                                    PenButton::new("New link")
                                        .size(ButtonSize::Small)
                                        .enabled(!checking),
                                )
                                .clicked();
                        }
                        let label = if checking {
                            "Checking…"
                        } else {
                            "Check again"
                        };
                        check_again = ui
                            .add(
                                PenButton::new(label)
                                    .size(ButtonSize::Small)
                                    .enabled(!checking),
                            )
                            .clicked();
                    } else if copyable.is_some() {
                        open = ui
                            .add(PenButton::new("Open").size(ButtonSize::Small))
                            .clicked();
                    }
                    if copyable.is_some() {
                        copy_button =
                            Some(ui.add(PenButton::new("Copy link").size(ButtonSize::Small)));
                    }
                },
                |ui| match (problem, &share.url) {
                    (Some((reason, _)), _) => {
                        pen::spans(
                            ui,
                            &[
                                ("Not reachable yet. ", theme.bold(12.0), theme.warn_text),
                                (reason.sentence(), theme.body(12.0), theme.primary_dark),
                            ],
                        );
                    }
                    (None, Some(url)) if share.state == ShareState::Live => {
                        pen::spans(
                            ui,
                            &[
                                ("Shared at ", theme.body(12.0), theme.primary_dark),
                                (url.as_str(), theme.mono(12.0), theme.primary),
                                (
                                    " · anyone with the link can open it",
                                    theme.body(12.0),
                                    theme.primary_dark,
                                ),
                            ],
                        );
                    }
                    (None, Some(url)) => {
                        pen::spans(
                            ui,
                            &[
                                ("Checking that ", theme.body(12.0), theme.primary_dark),
                                (url.as_str(), theme.mono(12.0), theme.primary),
                                (" opens the project…", theme.body(12.0), theme.primary_dark),
                            ],
                        );
                    }
                    (None, None) => {
                        pen::text(
                            ui,
                            "Starting the Cloudflare tunnel…",
                            theme.body(12.0),
                            theme.primary_dark,
                        );
                    }
                },
            );
            if problem.is_some() {
                // A hint for the user's own browser, under the buttons at the bar's width.
                ui.add_space(1.0);
                ui.horizontal_wrapped(|ui| {
                    pen::text(
                        ui,
                        "If only your browser cannot open it, turn on Secure DNS (Cloudflare) \
                         in Chrome, or wait a few minutes.",
                        theme.body(12.0),
                        theme.ink2,
                    );
                });
            }
            if let Some(url) = copyable {
                if let Some(button) = &copy_button {
                    let copied_now = button.clicked();
                    if copied_now {
                        ui.ctx().copy_text(url.clone());
                        state.projects.share_qr = Some(share_qr::OpenShareQr {
                            project: project.project.name.clone(),
                            url: url.clone(),
                        });
                    }
                    share_qr::show(button, state, &project.project.name, copied_now);
                }
                if open {
                    core.send(Command::Open(OpenTarget::Url(url.clone())));
                }
            }
            if check_again {
                core.send(Command::CheckShare(project.project.name.clone()));
            }
            if new_link {
                core.send(Command::NewShareLink(project.project.name.clone()));
            }
            if stop {
                core.send(Command::StopShare(project.project.name.clone()));
            }
        });
}

/// The blue bar "package.json found · Astro detected. Suggested start command: …".
fn suggestion_bar(
    ui: &mut Ui,
    state: &mut UiState,
    project: &ProjectView,
    suggestion: &pendevo_core::api::SuggestionView,
    core: &CoreHandle,
) {
    let theme = theme();
    egui::Frame::new()
        .fill(theme.primary_tint)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let found = match &suggestion.framework {
                Some(framework) => {
                    format!("package.json found · {framework} detected. Suggested start command: ")
                }
                None => "package.json found. Suggested start command: ".to_owned(),
            };
            let mut use_it = false;
            let mut edit = false;
            pen::text_and_buttons(
                ui,
                |ui| {
                    edit = ui
                        .add(PenButton::new("Edit").size(ButtonSize::Row))
                        .clicked();
                    use_it = ui
                        .add(PenButton::primary("Use this").size(ButtonSize::Row))
                        .clicked();
                },
                |ui| {
                    pen::spans(
                        ui,
                        &[
                            (found.as_str(), theme.body(12.0), theme.primary_dark),
                            (
                                suggestion.display_command.as_str(),
                                theme.mono(12.0),
                                theme.ink,
                            ),
                        ],
                    );
                },
            );
            if use_it {
                core.send(Command::UseSuggestion(project.project.name.clone()));
            }
            if edit {
                state.dialog = Some(Dialog::OnStart(project.project.name.clone()));
            }
        });
}

/// The chip of the database instance a starting project waits for (1.1m): status dot, name
/// in mono, port and state.
///
/// * `ui` - the wrapping line of chips.
/// * `view` - the instance.
/// * `height` - the height the chips of the line share.
fn instance_chip(ui: &mut Ui, view: &pendevo_core::api::InstanceView, height: f32) {
    let theme = theme();
    let name = ui
        .painter()
        .layout_no_wrap(view.instance.name.clone(), theme.mono(12.0), theme.ink);
    let detail = ui.painter().layout_no_wrap(
        format!(
            ":{} · {}",
            view.instance.port,
            view.status.word().to_lowercase()
        ),
        theme.body(12.0),
        theme.muted,
    );
    let width = 9.0 + 8.0 + 7.0 + name.size().x + 7.0 + detail.size().x + 9.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.ceil(), height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), theme.subtle);
    let center_y = rect.center().y;
    let x = rect.left() + 9.0;
    painter.circle_filled(
        Pos2::new(x + 4.0, center_y),
        4.0,
        crate::ui::widgets::multi_select::status_color(view.status),
    );
    let name_left = x + 8.0 + 7.0;
    let name_width = name.size().x;
    painter.galley(
        Pos2::new(name_left, center_y - name.size().y / 2.0),
        name,
        theme.ink,
    );
    painter.galley(
        Pos2::new(
            name_left + name_width + 7.0,
            center_y - detail.size().y / 2.0,
        ),
        detail,
        theme.muted,
    );
}

/// One process chip: status dot, name in mono, its state, and a small Restart or View log.
fn process_chip(
    ui: &mut Ui,
    state: &mut UiState,
    project: &ProjectView,
    process: &ProcessView,
    height: f32,
    core: &CoreHandle,
) {
    let theme = theme();
    let (dot, _) = process_dot(process);
    let name = ui
        .painter()
        .layout_no_wrap(process.label.clone(), theme.mono(12.0), theme.ink);
    let detail_text = process_detail(process);
    let detail = ui
        .painter()
        .layout_no_wrap(detail_text.clone(), theme.body(12.0), theme.muted);
    let button = process_button(process);
    let button_width = match button {
        Some(text) => {
            let galley = ui
                .painter()
                .layout_no_wrap(text.to_owned(), theme.body(12.0), theme.ink);
            (galley.size().x + 14.0).round()
        }
        None => 0.0,
    };
    let mut width = 9.0 + 8.0 + 7.0 + name.size().x;
    if !detail_text.is_empty() {
        width += 7.0 + detail.size().x;
    }
    if button.is_some() {
        width += 7.0 + button_width + 4.0;
    } else {
        width += 9.0;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.ceil(), height), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::same(6), theme.subtle);
    let center_y = rect.center().y;
    let mut x = rect.left() + 9.0;
    painter.circle_filled(Pos2::new(x + 4.0, center_y), 4.0, dot);
    x += 8.0 + 7.0;
    painter.galley(
        Pos2::new(x, center_y - name.size().y / 2.0),
        name.clone(),
        theme.ink,
    );
    x += name.size().x;
    if !detail_text.is_empty() {
        x += 7.0;
        painter.galley(
            Pos2::new(x, center_y - detail.size().y / 2.0),
            detail.clone(),
            theme.muted,
        );
        x += detail.size().x;
    }
    if let Some(text) = button {
        x += 7.0;
        let button_rect =
            Rect::from_min_size(Pos2::new(x, center_y - 11.0), Vec2::new(button_width, 22.0));
        // A child ui, so the button does not move the wrapping layout's cursor.
        let mut button_ui = ui.new_child(UiBuilder::new().max_rect(button_rect));
        let clicked = button_ui
            .add(PenButton::new(text).size(ButtonSize::Tiny))
            .clicked();
        if clicked {
            if text == "Restart" {
                core.send(Command::RestartProcess {
                    project: project.project.name.clone(),
                    process: process.key.clone(),
                });
            } else {
                state.view_log(&project.project.name, &process.key);
            }
        }
    }
}

/// The dot colour of a process state.
pub fn process_dot(process: &ProcessView) -> (Color32, DotStyle) {
    let theme = theme();
    let color = match &process.state {
        // An install step that is running is work in progress, not a running service.
        ProcessState::Running if process.kind == ProcessKind::Install => theme.primary,
        ProcessState::Running => theme.ok,
        ProcessState::Starting => theme.primary,
        ProcessState::Stopping => theme.warn,
        ProcessState::Crashed { .. } | ProcessState::Failed { .. } => theme.error_dot,
        _ => theme.disabled,
    };
    (color, DotStyle::Filled)
}

/// The text after a process name: ":8080 · 4 workers", "done · before start", "exit 1".
fn process_detail(process: &ProcessView) -> String {
    let mut parts: Vec<String> = Vec::new();
    match &process.state {
        ProcessState::Running | ProcessState::Starting => {
            if let Some(port) = process.port {
                parts.push(format!(":{port}"));
            }
            if let Some(workers) = process.workers {
                parts.push(format!("{workers} workers"));
            }
            if process.kind == ProcessKind::Install {
                parts.push("running".to_owned());
                if let Some(started) = process.started_ms {
                    parts.push(duration(now_ms().saturating_sub(started)));
                }
            }
            if process.state == ProcessState::Starting {
                parts.push("starting".to_owned());
            }
        }
        ProcessState::Done { .. } => parts.push("done · before start".to_owned()),
        ProcessState::Crashed { exit_code, .. } => {
            if let Some(port) = process.port {
                parts.push(format!(":{port}"));
            }
            match exit_code {
                Some(code) => parts.push(format!("exit {code}")),
                None => parts.push("crashed".to_owned()),
            }
        }
        ProcessState::Failed { exit_code } => parts.push(format!("failed · exit {exit_code}")),
        ProcessState::Waiting { on } => {
            if let Some(port) = process.port {
                parts.push(format!(":{port}"));
            }
            parts.push(format!("waiting for {on}"));
        }
        ProcessState::Stopping => parts.push("stopping".to_owned()),
        ProcessState::Skipped => parts.push("not needed".to_owned()),
        ProcessState::Stopped => parts.push("stopped".to_owned()),
    }
    parts.join(" · ")
}

/// The small button of a process chip, if any.
fn process_button(process: &ProcessView) -> Option<&'static str> {
    match &process.state {
        ProcessState::Crashed { .. } | ProcessState::Failed { .. } => Some("View log"),
        ProcessState::Running | ProcessState::Starting if process.kind == ProcessKind::Install => {
            Some("View log")
        }
        ProcessState::Running => Some("Restart"),
        _ => None,
    }
}
