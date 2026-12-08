// 1.3 to 1.3i, 1.3n, 1.3r, 1.3s, 1.3t, 1.3u: the header of the project page.

//! The project page header: back button, name, status line and the main actions
//! (spec: Project menu and Project settings → project page).

use eframe::egui::{self, Align, Layout, Pos2, Rect, Sense, Ui, UiBuilder, Vec2, text::LayoutJob};
use pendevo_core::api::{Command, CoreHandle, OpenTarget, ProjectStatus, ProjectView, Snapshot};

use crate::app::{Dialog, Page, UiState};
use crate::ui::format;
use crate::ui::pages::projects::{open_link, row};
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton};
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

    // The name and the status line end before the buttons (design updates BL 11).
    let text_left = rect.left() + 44.0;
    let text_right = actions_ui.min_rect().left() - 12.0;
    let text_width = (text_right - text_left).max(40.0);
    let mut name_job =
        LayoutJob::simple_singleline(view.name().to_owned(), theme.bold(24.0), theme.ink);
    name_job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
    let name_galley = ui.fonts_mut(|fonts| fonts.layout_job(name_job));
    let name_top = rect.top() + 19.0 - name_galley.size().y / 2.0;
    ui.painter()
        .galley(Pos2::new(text_left, name_top), name_galley, theme.ink);
    let missing = missing_build::missing_builds(view);
    let preview = state.projects.preview_domain_tip.as_ref() == Some(&view.project.name);
    status_line(
        ui,
        StatusLine {
            left_center: Pos2::new(text_left, rect.top() + 45.0),
            right: text_right,
            missing: &missing_build::missing_text(&missing),
            preview,
        },
        view,
        snapshot,
        core,
    );
}

/// Where the status line goes and what it shows besides the project.
struct StatusLine<'a> {
    /// The middle of the line's left edge.
    left_center: Pos2,
    /// The line ends here, before the header buttons.
    right: f32,
    /// The words for the missing builds; empty when none is missing.
    missing: &'a str,
    /// Draw the domain hovered with its tooltip (design preview only).
    preview: bool,
}

/// Draws Open and Stop, Restart or Start, depending on the status, then the terminal icon in
/// every status; a running project also gets Share ("Shared", blue and inert, while shared)
/// (1.3n). A project with a missing build gets only Install.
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
    // Share (running only), then the terminal icon right after the status's buttons in every
    // status (design updates O.10).
    if view.status == ProjectStatus::Running {
        row::share_header_button(ui, state, view);
    }
    row::terminal_button(ui, state, view, core, ButtonSize::Normal);
    match view.status {
        ProjectStatus::Running | ProjectStatus::Starting | ProjectStatus::Stopping => {
            let can_stop = enabled && view.status != ProjectStatus::Stopping;
            let stop = PenButton::new("Stop")
                .kind(ButtonKind::DangerOutline)
                .enabled(can_stop);
            if ui.add(stop).clicked() {
                core.send(Command::StopProject(id));
            }
            if ui.add(PenButton::new("Open")).clicked() {
                core.send(Command::Open(OpenTarget::Url(open_link::browser_url(
                    view, snapshot,
                ))));
            }
        }
        ProjectStatus::Crashed => {
            // Restart also opens the project's address, as Start does (design updates BL 14).
            let preview = state.projects.preview_start_tip.as_ref() == Some(&id);
            let restart = PenButton::primary("Restart").enabled(enabled);
            let tip = open_link::restart_tooltip(view, snapshot);
            let response = open_link::button_tip(ui.add(restart), tip, preview);
            if response.clicked() {
                open_link::restart(view, snapshot, core);
            }
        }
        ProjectStatus::Stopped => {
            // Start also opens the project's address (design updates BL 9).
            let preview = state.projects.preview_start_tip.as_ref() == Some(&id);
            let start = PenButton::new("Start")
                .kind(ButtonKind::PrimaryOutline)
                .enabled(enabled)
                .selected(preview);
            let response = open_link::start_tip(ui.add(start), view, snapshot, preview);
            if response.clicked() {
                open_link::start(view, snapshot, core);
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
/// the status word when a build is missing. The domain is a link, cut with an ellipsis at
/// 280 points at most; the folder is cut in the middle to fit what is left, with the full
/// path as its tooltip; nothing runs under the header buttons (design updates BL 10, 11).
///
/// * `ui` - where to paint.
/// * `line` - where the line goes, the missing builds and the preview.
/// * `view` - the project.
/// * `snapshot` - for the domain link.
/// * `core` - for opening the address.
fn status_line(
    ui: &mut Ui,
    line: StatusLine<'_>,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let left_center = line.left_center;
    let (color, style) = row::status_dot(view.status);
    pen::paint_dot(
        ui.painter(),
        Pos2::new(left_center.x + 4.0, left_center.y),
        8.0,
        color,
        style,
    );
    let plain = |color| egui::TextFormat::simple(theme.body(12.0), color);
    let mut job = LayoutJob::default();
    job.append(
        &format!("{} · ", format::status_word(view.status)),
        0.0,
        plain(theme.muted),
    );
    if !line.missing.is_empty() {
        job.append(line.missing, 0.0, plain(theme.error_text));
        job.append(" · ", 0.0, plain(theme.muted));
    }
    let mut x = paint_piece(ui, job, left_center.x + 12.0, left_center.y, line.right);

    let mut middle = String::from(" · ");
    if let Some(framework) = &view.framework {
        middle.push_str(framework);
        middle.push_str(" · ");
    }
    let middle_width = ui
        .painter()
        .layout_no_wrap(middle.clone(), theme.body(12.0), theme.muted)
        .size()
        .x;

    // The domain: at most 280 points, never past the buttons, and it leaves the folder some
    // room before the folder is cut short.
    let room_for_domain = line.right - x - middle_width - FOLDER_MIN_WIDTH;
    let domain_width = room_for_domain
        .clamp(DOMAIN_MIN_WIDTH, DOMAIN_MAX_WIDTH)
        .min(line.right - x);
    if domain_width > 20.0 {
        let rect = open_link::domain_link(
            ui,
            Pos2::new(x, left_center.y),
            domain_width,
            view,
            snapshot,
            core,
            line.preview,
            "header",
        );
        x = rect.right();
    }

    let mut job = LayoutJob::default();
    job.append(&middle, 0.0, plain(theme.muted));
    x = paint_piece(ui, job, x, left_center.y, line.right);

    // The folder, cut in the middle to fit what is left.
    let folder = view.project.folder.display().to_string();
    let font = theme.mono(12.0);
    let room = line.right - x;
    if room <= 12.0 {
        return;
    }
    let shown = open_link::middle_cut(ui, &folder, &font, room);
    let galley = ui
        .painter()
        .layout_no_wrap(shown.clone(), font, theme.muted);
    let rect = Rect::from_min_size(
        Pos2::new(x, left_center.y - galley.size().y / 2.0),
        galley.size(),
    );
    ui.painter().galley(rect.min, galley, theme.muted);
    if shown != folder {
        ui.interact(
            rect,
            egui::Id::unique(("project-header-folder", view.name())),
            Sense::hover(),
        )
        .on_hover_text(folder);
    }
}

/// The widest the domain in the status line may be, in points (design updates BL 11).
const DOMAIN_MAX_WIDTH: f32 = 280.0;

/// The narrowest the domain is cut to, to leave the folder room, in points.
const DOMAIN_MIN_WIDTH: f32 = 120.0;

/// The room the folder keeps before the domain is cut further, in points.
const FOLDER_MIN_WIDTH: f32 = 150.0;

/// Paints one piece of the status line, cut with an ellipsis before the line's end.
///
/// * `ui` - where to paint.
/// * `job` - the text.
/// * `left` - where it starts.
/// * `center_y` - the middle of the line.
/// * `right` - where the line ends.
///
/// Returns where the next piece starts.
fn paint_piece(ui: &Ui, mut job: LayoutJob, left: f32, center_y: f32, right: f32) -> f32 {
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(1.0));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let width = galley.size().x;
    let top = center_y - galley.size().y / 2.0;
    ui.painter()
        .galley(Pos2::new(left, top), galley, theme().muted);
    left + width
}
