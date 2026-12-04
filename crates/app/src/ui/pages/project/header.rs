// 1.3 to 1.3i: the header of the project page.

//! The project page header: back button, name, status line and the main actions
//! (spec: Project menu and Project settings → project page).

use eframe::egui::{
    self, Align, Align2, Layout, Pos2, Rect, Sense, Ui, UiBuilder, Vec2, text::LayoutJob,
};
use pendevo_core::api::{Command, CoreHandle, OpenTarget, ProjectStatus, ProjectView, Snapshot};

use egui_phosphor::regular as icon;

use crate::app::{Dialog, Page, UiState};
use crate::ui::format;
use crate::ui::pages::projects::row;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::missing_build;
use crate::ui::widgets::project_menu;

/// Height of the header: the title line and the status line.
const HEIGHT: f32 = 53.0;

/// Draws the arrow of the Back button. The "←" glyph of the UI font is too small and
/// thin at button size, so the arrow is drawn with lines.
///
/// * `painter` - where to draw.
/// * `center` - the middle of the button.
fn paint_back_arrow(painter: &egui::Painter, center: Pos2) {
    let stroke = egui::Stroke::new(1.6, theme().ink);
    let tip = Pos2::new(center.x - 6.0, center.y);
    let tail = Pos2::new(center.x + 6.0, center.y);
    painter.line_segment([tip, tail], stroke);
    painter.line_segment([tip, Pos2::new(tip.x + 5.0, center.y - 5.0)], stroke);
    painter.line_segment([tip, Pos2::new(tip.x + 5.0, center.y + 5.0)], stroke);
}

/// Draws the header.
///
/// * `ui` - the page, inside its margins.
/// * `state` - the UI state; Back and the menu change it.
/// * `view` - the project.
/// * `snapshot` - for the menu.
/// * `core` - for sending commands.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let id = view.project.name.clone();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
    let button_band = Rect::from_min_max(
        Pos2::new(rect.left(), rect.center().y - 16.0),
        Pos2::new(rect.right(), rect.center().y + 16.0),
    );
    let mut back_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(button_band.min, Vec2::new(32.0, 32.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let back = back_ui
        .add(PenButton::new("").min_width(32.0))
        .on_hover_text("Back to Projects");
    paint_back_arrow(ui.painter(), back.rect.center());
    if back.clicked() {
        state.navigate(Page::Projects);
    }
    let mut actions_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(button_band)
            .layout(Layout::right_to_left(Align::Center)),
    );
    actions_ui.spacing_mut().item_spacing.x = 6.0;
    let menu_open = state.projects.menu.as_ref() == Some(&id);
    let menu = actions_ui.add(PenButton::new("···").selected(menu_open));
    if menu.clicked() {
        state.projects.menu = if menu_open { None } else { Some(id) };
    }
    project_menu::show(&menu, state, view, snapshot, core);
    actions(&mut actions_ui, state, view, snapshot, core);

    let text_left = rect.left() + 44.0;
    let painter = ui.painter();
    painter.text(
        Pos2::new(text_left, rect.top() + 19.0),
        Align2::LEFT_CENTER,
        view.name(),
        theme.bold(24.0),
        theme.ink,
    );
    let missing = missing_build::missing_builds(view);
    status_line(
        ui,
        Pos2::new(text_left, rect.top() + 45.0),
        view,
        &missing_build::missing_text(&missing),
    );
}

/// Draws Open and Stop, Restart or Start, depending on the status.
///
/// * `ui` - the right-to-left action row.
/// * `state` - the UI state, for the Stop dialog.
/// * `view` - the project.
/// * `snapshot` - for the project address (HTTP or HTTPS).
/// * `core` - for sending commands.
fn actions(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let id = view.project.name.clone();
    let enabled = !view.busy;
    let missing = missing_build::missing_builds(view);
    if !missing.is_empty() {
        // A missing build cannot start: Install takes the place of Start or Restart (1.3i).
        missing_build::install_button(ui, view, &missing, snapshot, core, false);
        return;
    }
    match view.status {
        ProjectStatus::Running | ProjectStatus::Starting | ProjectStatus::Stopping => {
            if view.status == ProjectStatus::Running {
                let shared = view.share.is_some();
                let (label, kind) = if shared {
                    ("Stop sharing", ButtonKind::PrimaryOutline)
                } else {
                    ("Share", ButtonKind::Secondary)
                };
                let button = PenButton::new(label)
                    .icon(icon::SHARE_NETWORK)
                    .kind(kind)
                    .enabled(enabled);
                if ui.add(button).clicked() {
                    if shared {
                        core.send(Command::StopShare(id.clone()));
                    } else {
                        state.dialog = Some(Dialog::ShareProject(id.clone()));
                    }
                }
            }
            let can_stop = enabled && view.status != ProjectStatus::Stopping;
            let stop = PenButton::new("Stop")
                .kind(ButtonKind::DangerOutline)
                .enabled(can_stop);
            if ui.add(stop).clicked() {
                core.send(Command::StopProject(id));
            }
            if ui.add(PenButton::new("Open")).clicked() {
                core.send(Command::Open(OpenTarget::Url(row::project_url(
                    view, snapshot,
                ))));
            }
        }
        ProjectStatus::Crashed => {
            if ui
                .add(PenButton::primary("Restart").enabled(enabled))
                .clicked()
            {
                core.send(Command::RestartProject(id));
            }
        }
        ProjectStatus::Stopped => {
            if ui
                .add(
                    PenButton::new("Start")
                        .kind(ButtonKind::PrimaryOutline)
                        .enabled(enabled),
                )
                .clicked()
            {
                core.send(Command::StartProject(id));
            }
        }
        ProjectStatus::NotSetUp => {
            let button = PenButton::new("Set start command").kind(ButtonKind::Secondary);
            if ui.add(button).clicked() {
                state.dialog = Some(Dialog::OnStart(id));
            }
        }
        ProjectStatus::InTerminal => {
            if ui
                .add(PenButton::new("Stop…").kind(ButtonKind::DangerOutline))
                .clicked()
            {
                state.dialog = Some(Dialog::StopExternal(id));
            }
            if ui.add(PenButton::new("Open")).clicked() {
                core.send(Command::Open(OpenTarget::Url(row::project_url(
                    view, snapshot,
                ))));
            }
        }
    }
}

/// Paints "● Running · domain · framework · folder", with "PHP 8.4.15 missing" in red after
/// the status word when a build is missing.
///
/// * `ui` - where to paint.
/// * `left_center` - the middle of the line's left edge.
/// * `view` - the project.
/// * `missing` - the words for the missing builds; empty when none is missing.
fn status_line(ui: &Ui, left_center: Pos2, view: &ProjectView, missing: &str) {
    let theme = theme();
    let (color, style) = row::status_dot(view.status);
    let painter = ui.painter();
    pen::paint_dot(
        painter,
        Pos2::new(left_center.x + 4.0, left_center.y),
        8.0,
        color,
        style,
    );
    let mut job = LayoutJob::default();
    job.append(
        &format!("{} · ", format::status_word(view.status)),
        0.0,
        egui::TextFormat::simple(theme.body(12.0), theme.muted),
    );
    if !missing.is_empty() {
        job.append(
            missing,
            0.0,
            egui::TextFormat::simple(theme.body(12.0), theme.error_text),
        );
        job.append(
            " · ",
            0.0,
            egui::TextFormat::simple(theme.body(12.0), theme.muted),
        );
    }
    let mut text = format!("{} · ", view.project.domain);
    if let Some(framework) = &view.framework {
        text.push_str(framework);
        text.push_str(" · ");
    }
    job.append(
        &text,
        0.0,
        egui::TextFormat::simple(theme.body(12.0), theme.muted),
    );
    job.append(
        &view.project.folder.display().to_string(),
        0.0,
        egui::TextFormat::simple(theme.mono(12.0), theme.muted),
    );
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let top = left_center.y - galley.size().y / 2.0;
    painter.galley(Pos2::new(left_center.x + 12.0, top), galley, theme.muted);
}
