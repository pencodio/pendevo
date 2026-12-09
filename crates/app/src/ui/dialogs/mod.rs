// 1.3p, 1.3pb, 1.4 to 1.8b, 2.2 to 2.9, 3.3, 3.4: the frame every dialog shares, and which dialog is open.

//! The modal dialogs (spec: UI rules 8): New project, On start commands, Delete project and
//! the Stop… question for a process started from a terminal. They share one frame: a title
//! bar with a close button, a body that scrolls when it is taller than the window, and a
//! footer with the buttons. The page behind is dimmed, the sidebar is not (as in the designs).

pub mod add_instance;
pub mod change_suffix;
pub mod confirm_quit;
pub mod create_database;
pub mod create_user;
pub mod db_form;
pub mod delete_project;
pub mod disconnect_cloudflare;
pub mod drop_database;
pub mod duplicate_project;
pub mod edit_access;
pub mod import_database;
pub mod install_component;
pub mod install_proxy;
pub mod instance_config;
pub mod leftovers;
pub mod needs_a_look;
pub mod new_project;
pub mod on_start;
pub mod orphans;
pub mod remove_instance;
pub mod renew_https;
pub mod reset_password;
pub mod service_log;
pub mod share_project;
pub mod stop_external;
pub mod update;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Id, Key, LayerId, Layout, Margin, Order,
    Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, text::LayoutJob,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{CoreHandle, ProjectStatus, Snapshot, TaskState};
use pendevo_core::settings::CloseAction;

use crate::app::{Dialog, UiState};
use crate::ui::format;
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Height of the title bar: 18 + 32 + 18 and the line under it.
const HEADER_HEIGHT: f32 = 69.0;

/// Height of the footer: 14 + 32 + 14 and the line above it.
const FOOTER_HEIGHT: f32 = 61.0;

/// Height of text fields, dropdowns and segmented controls in dialogs.
pub const FIELD_HEIGHT: f32 = 34.0;

/// The forms of the open dialogs, kept between frames.
#[derive(Debug, Clone)]
pub struct DialogForms {
    pub new_project: Option<new_project::Form>,
    pub on_start: Option<on_start::Form>,
    /// What was typed in Delete project's or Drop database's confirmation field.
    pub delete_typed: String,
    /// The outcome Delete project waits for while a code folder goes to the Recycle Bin.
    pub delete_waiting: Option<delete_project::DeleteWait>,
    pub add_instance: Option<add_instance::Form>,
    pub create_database: Option<create_database::Form>,
    pub create_user: Option<create_user::Form>,
    pub edit_access: Option<edit_access::Form>,
    pub reset_password: Option<reset_password::Form>,
    pub instance_config: Option<instance_config::Form>,
    pub import_database: Option<import_database::Form>,
    pub service_log: service_log::ServiceLogState,
    pub install_component: Option<install_component::Form>,
    pub duplicate_project: Option<duplicate_project::Form>,
    pub share_project: Option<share_project::Form>,
    /// "Open a terminal in the folder after creating", remembered for the session.
    pub open_terminal: bool,
}

impl Default for DialogForms {
    fn default() -> DialogForms {
        DialogForms {
            new_project: None,
            on_start: None,
            delete_typed: String::new(),
            delete_waiting: None,
            add_instance: None,
            create_database: None,
            create_user: None,
            edit_access: None,
            reset_password: None,
            instance_config: None,
            import_database: None,
            service_log: service_log::ServiceLogState::default(),
            install_component: None,
            duplicate_project: None,
            share_project: None,
            open_terminal: true,
        }
    }
}

impl DialogForms {
    /// Forgets the forms of closed dialogs; remembered choices stay.
    pub fn clear(&mut self) {
        self.new_project = None;
        self.on_start = None;
        self.delete_typed.clear();
        self.delete_waiting = None;
        self.add_instance = None;
        self.create_database = None;
        self.create_user = None;
        self.edit_access = None;
        self.reset_password = None;
        self.instance_config = None;
        self.import_database = None;
        self.service_log = service_log::ServiceLogState::default();
        self.install_component = None;
        self.duplicate_project = None;
        self.share_project = None;
    }
}

/// Draws the open dialog, if any, above the page.
///
/// * `ctx` - the egui context.
/// * `page` - the page area: it is dimmed and the dialog is centred on it.
/// * `state` - the UI state with the open dialog and its form.
/// * `snapshot` - the latest snapshot.
/// * `core` - for sending commands.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let Some(dialog) = state.dialog.clone() else {
        return;
    };
    dim_page(ctx, page);
    match dialog {
        Dialog::NewProject => new_project::show(ctx, page, state, snapshot, core),
        Dialog::Leftovers => leftovers::show(ctx, page, state, snapshot, core),
        Dialog::ConfirmQuit => match confirm_quit::show(ctx, page, state, snapshot) {
            Some(confirm_quit::Answer::Quit) => {
                confirm_quit::remember(state, snapshot, core, CloseAction::Quit);
                state.quit_confirmed = true;
            }
            Some(confirm_quit::Answer::Tray) => {
                confirm_quit::remember(state, snapshot, core, CloseAction::KeepInTray);
                state.hide_requested = true;
            }
            Some(confirm_quit::Answer::Stay) | None => {}
        },
        Dialog::Orphans => orphans::show(ctx, page, state, snapshot, core),
        Dialog::RenewHttps => renew_https::show(ctx, page, state, snapshot, core),
        Dialog::DisconnectCloudflare => {
            disconnect_cloudflare::show(ctx, page, state, snapshot, core)
        }
        Dialog::Update(version) => update::show(ctx, page, state, snapshot, core, &version),
        Dialog::UpdateRolledBack => match &snapshot.update.rolled_back {
            Some(rolled_back) => update::show_rolled_back(ctx, page, state, core, rolled_back),
            None => close(state),
        },
        Dialog::ChangeSuffix(settings) => {
            change_suffix::show(ctx, page, state, snapshot, core, &settings)
        }
        Dialog::OnStart(id) => on_start::show_for_project(ctx, page, state, snapshot, core, &id),
        Dialog::DeleteProject(id) => delete_project::show(ctx, page, state, snapshot, core, &id),
        Dialog::DuplicateProject(id) => {
            duplicate_project::show(ctx, page, state, snapshot, core, &id)
        }
        Dialog::ShareProject(id) => share_project::show(ctx, page, state, snapshot, core, &id),
        Dialog::ProjectProblems(id) => needs_a_look::show(ctx, page, state, snapshot, &id),
        Dialog::StopExternal(id) => stop_external::show(ctx, page, state, snapshot, core, &id),
        Dialog::AddInstance => add_instance::show(ctx, page, state, snapshot, core),
        Dialog::CreateDatabase(instance) => {
            create_database::show(ctx, page, state, snapshot, core, &instance)
        }
        Dialog::DropDatabase(instance, database) => {
            drop_database::show_drop(ctx, page, state, snapshot, core, &instance, &database)
        }
        Dialog::ImportDatabase(instance, database) => import_database::show(
            ctx,
            page,
            state,
            snapshot,
            core,
            &instance,
            database.as_deref(),
        ),
        Dialog::CreateUser(instance) => {
            create_user::show(ctx, page, state, snapshot, core, &instance)
        }
        Dialog::EditAccess(instance, user) => {
            edit_access::show(ctx, page, state, snapshot, core, &instance, &user)
        }
        Dialog::ResetPassword(instance, user) => {
            reset_password::show(ctx, page, state, snapshot, core, &instance, Some(&user))
        }
        Dialog::DeleteUser(instance, user) => {
            drop_database::show_delete_user(ctx, page, state, snapshot, core, &instance, &user)
        }
        Dialog::RootPassword(instance) => {
            reset_password::show(ctx, page, state, snapshot, core, &instance, None)
        }
        Dialog::InstanceConfig(instance) => {
            instance_config::show(ctx, page, state, snapshot, core, &instance)
        }
        Dialog::RemoveInstance(instance) => {
            remove_instance::show(ctx, page, state, snapshot, core, &instance)
        }
        Dialog::ServiceLog(which) => service_log::show(ctx, page, state, snapshot, core, &which),
        Dialog::InstallComponent(kind) => {
            install_component::show(ctx, page, state, snapshot, core, kind)
        }
    }
}

/// Dims the page under a dialog.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
pub fn dim_page(ctx: &egui::Context, page: Rect) {
    let scrim = LayerId::new(Order::Middle, Id::unique("dialog-scrim"));
    ctx.layer_painter(scrim)
        .rect_filled(page, CornerRadius::ZERO, theme().overlay);
}

/// Closes the open dialog and forgets its form. When it was opened over another dialog
/// (see [`open_over`]), that dialog comes back with its form as it was.
///
/// * `state` - the UI state.
pub fn close(state: &mut UiState) {
    state.dialog = state.dialog_below.take();
    if state.dialog.is_some() {
        state.dialogs.service_log = service_log::ServiceLogState::default();
    } else {
        state.dialogs.clear();
    }
}

/// Opens a dialog over the open one, which keeps its form and comes back when the new
/// dialog closes: Quit PenDevo? when the window is closed, and a toast's View log. A New
/// project or an Import that still runs is so never hidden for good.
///
/// * `state` - the UI state.
/// * `dialog` - the dialog to open.
pub fn open_over(state: &mut UiState, dialog: Dialog) {
    if state.dialog.as_ref() == Some(&dialog) {
        return;
    }
    if state.dialog_below.is_none() {
        state.dialog_below = state.dialog.take();
    }
    state.dialog = Some(dialog);
}

/// Draws a dialog: title bar, scrolling body and footer.
///
/// * `ctx` - the egui context.
/// * `page` - the page area the dialog is centred on.
/// * `id` - a name unique among the dialogs.
/// * `title` - the title.
/// * `width` - the dialog's width.
/// * `data` - what the body and the footer both read or change, such as the form.
/// * `body` - draws the body, inside 24 × 18 points of padding.
/// * `footer` - draws the footer, laid out right to left: the primary button first.
///
/// Returns true when the close button or Escape asked to close the dialog.
#[expect(
    clippy::too_many_arguments,
    reason = "every dialog passes the same frame parts; a struct would only rename them"
)]
pub fn frame<T>(
    ctx: &egui::Context,
    page: Rect,
    id: &str,
    title: &str,
    width: f32,
    data: &mut T,
    body: impl FnOnce(&mut Ui, &mut T),
    footer: impl FnOnce(&mut Ui, &mut T),
) -> bool {
    let parts = FrameParts {
        id,
        title,
        width,
        height: None,
        max_height: None,
        closable: true,
        body_limit: None,
    };
    draw_frame(ctx, page, &parts, data, body, footer)
}

/// The tallest a dialog drawn with [`growing_frame`] gets in a tall window.
const GROWING_MAX_HEIGHT: f32 = 900.0;

/// Returns how tall a dialog that grows with the window may get: the page less 20 points
/// above and below, at least the theme's dialog maximum and at most 900 points (as Install
/// component, design updates).
///
/// * `page` - the page area the dialog is centred on.
pub fn growing_height(page: Rect) -> f32 {
    (page.height() - 40.0).clamp(theme().dialog_max_height, GROWING_MAX_HEIGHT)
}

/// Draws a dialog like [`frame`] that fits its content but may grow with the window up to
/// [`growing_height`] before its body scrolls; the footer always stays.
///
/// * `ctx` - the egui context.
/// * `page` - the page area the dialog is centred on.
/// * `id` - a name unique among the dialogs.
/// * `title` - the title.
/// * `width` - the dialog's width.
/// * `data` - what the body and the footer both read or change, such as the form.
/// * `body` - draws the body, inside 24 × 18 points of padding.
/// * `footer` - draws the footer, laid out right to left: the primary button first.
///
/// Returns true when the close button or Escape asked to close the dialog.
#[expect(
    clippy::too_many_arguments,
    reason = "every dialog passes the same frame parts; a struct would only rename them"
)]
pub fn growing_frame<T>(
    ctx: &egui::Context,
    page: Rect,
    id: &str,
    title: &str,
    width: f32,
    data: &mut T,
    body: impl FnOnce(&mut Ui, &mut T),
    footer: impl FnOnce(&mut Ui, &mut T),
) -> bool {
    let parts = FrameParts {
        id,
        title,
        width,
        height: None,
        max_height: Some(growing_height(page)),
        closable: true,
        body_limit: None,
    };
    draw_frame(ctx, page, &parts, data, body, footer)
}

/// Draws a dialog like [`frame`], but always `height` points tall (no more than the page
/// leaves room for): its body keeps that height even when its content is shorter. Use
/// [`body_height`] to learn how tall the body's content area is.
///
/// * `ctx` - the egui context.
/// * `page` - the page area the dialog is centred on.
/// * `id` - a name unique among the dialogs.
/// * `title` - the title.
/// * `width` - the dialog's width.
/// * `height` - the dialog's height.
/// * `data` - what the body and the footer both read or change, such as the form.
/// * `body` - draws the body, inside 24 × 18 points of padding.
/// * `footer` - draws the footer, laid out right to left: the primary button first.
///
/// Returns true when the close button or Escape asked to close the dialog.
#[expect(
    clippy::too_many_arguments,
    reason = "every dialog passes the same frame parts; a struct would only rename them"
)]
pub fn sized_frame<T>(
    ctx: &egui::Context,
    page: Rect,
    id: &str,
    title: &str,
    width: f32,
    height: f32,
    data: &mut T,
    body: impl FnOnce(&mut Ui, &mut T),
    footer: impl FnOnce(&mut Ui, &mut T),
) -> bool {
    let parts = FrameParts {
        id,
        title,
        width,
        height: Some(height),
        max_height: None,
        closable: true,
        body_limit: None,
    };
    draw_frame(ctx, page, &parts, data, body, footer)
}

/// Returns the height of the content area in the body of a dialog drawn with [`sized_frame`]:
/// the dialog's height less the title bar, the footer and the body's padding.
///
/// * `page` - the page area the dialog is centred on.
/// * `height` - the dialog's height, as given to [`sized_frame`].
pub fn body_height(page: Rect, height: f32) -> f32 {
    let height = height.min(page.height() - 40.0);
    (height - HEADER_HEIGHT - FOOTER_HEIGHT).max(80.0) - 36.0
}

/// Draws a dialog that only its own buttons can close: no ✕, and Escape does nothing.
///
/// * `ctx` - the egui context.
/// * `page` - the page area the dialog is centred on.
/// * `id` - a name unique among the dialogs.
/// * `title` - the title.
/// * `width` - the dialog's width.
/// * `data` - what the body and the footer both read or change.
/// * `body` - draws the body, inside 24 × 18 points of padding.
/// * `footer` - draws the footer, laid out right to left: the primary button first.
#[expect(
    clippy::too_many_arguments,
    reason = "every dialog passes the same frame parts; a struct would only rename them"
)]
pub fn fixed_frame<T>(
    ctx: &egui::Context,
    page: Rect,
    id: &str,
    title: &str,
    width: f32,
    data: &mut T,
    body: impl FnOnce(&mut Ui, &mut T),
    footer: impl FnOnce(&mut Ui, &mut T),
) {
    let parts = FrameParts {
        id,
        title,
        width,
        height: None,
        max_height: None,
        closable: false,
        body_limit: None,
    };
    draw_frame(ctx, page, &parts, data, body, footer);
}

/// Draws a dialog like [`frame`] whose body, with 16 points of padding above and below, is
/// at most `body_limit` points tall; a longer body scrolls while the title bar and the
/// footer stay (the "needs a look" dialog, design updates BA.4).
///
/// * `ctx` - the egui context.
/// * `page` - the page area the dialog is centred on.
/// * `id` - a name unique among the dialogs.
/// * `title` - the title.
/// * `width` - the dialog's width.
/// * `body_limit` - the body's largest height, padding included.
/// * `data` - what the body and the footer both read or change.
/// * `body` - draws the body, inside 24 × 16 points of padding.
/// * `footer` - draws the footer, laid out right to left: the primary button first.
///
/// Returns true when the close button or Escape asked to close the dialog.
#[expect(
    clippy::too_many_arguments,
    reason = "every dialog passes the same frame parts; a struct would only rename them"
)]
pub fn limited_frame<T>(
    ctx: &egui::Context,
    page: Rect,
    id: &str,
    title: &str,
    width: f32,
    body_limit: f32,
    data: &mut T,
    body: impl FnOnce(&mut Ui, &mut T),
    footer: impl FnOnce(&mut Ui, &mut T),
) -> bool {
    let parts = FrameParts {
        id,
        title,
        width,
        height: None,
        max_height: None,
        closable: true,
        body_limit: Some(body_limit),
    };
    draw_frame(ctx, page, &parts, data, body, footer)
}

/// What a dialog frame shows around its body and footer.
#[derive(Clone, Copy)]
struct FrameParts<'a> {
    /// A name unique among the dialogs.
    id: &'a str,
    title: &'a str,
    width: f32,
    /// A fixed height; `None` fits the content, up to `max_height`.
    height: Option<f32>,
    /// The tallest a dialog that fits its content gets; `None` for the theme's dialog maximum.
    max_height: Option<f32>,
    /// Whether the ✕ button and Escape close it.
    closable: bool,
    /// The tallest the body gets, with its 16-point top and bottom padding; a longer body
    /// scrolls. `None` for the usual body with 18-point padding, limited only by the dialog's
    /// height.
    body_limit: Option<f32>,
}

/// Draws a dialog frame for [`frame`] and [`fixed_frame`].
///
/// * `ctx` - the egui context.
/// * `page` - the page area the dialog is centred on.
/// * `parts` - the id, title, width and whether it can be closed.
/// * `data` - what the body and the footer both read or change.
/// * `body` - draws the body.
/// * `footer` - draws the footer.
///
/// Returns true when the close button or Escape asked to close the dialog.
fn draw_frame<T>(
    ctx: &egui::Context,
    page: Rect,
    parts: &FrameParts<'_>,
    data: &mut T,
    body: impl FnOnce(&mut Ui, &mut T),
    footer: impl FnOnce(&mut Ui, &mut T),
) -> bool {
    let FrameParts {
        id,
        title,
        width,
        height,
        max_height,
        closable,
        body_limit,
    } = *parts;
    // Escape closes an open dropdown or list first, not the dialog under it.
    let popup_was_open = egui::Popup::is_any_open(ctx);
    let theme = theme();
    let modal_id = Id::unique(("dialog", id));
    let offset = page.center() - ctx.content_rect().center();
    let area = egui::Modal::default_area(modal_id).anchor(Align2::CENTER_CENTER, offset);
    let max_height = height
        .or(max_height)
        .unwrap_or(theme.dialog_max_height)
        .min(page.height() - 40.0);
    let mut body_height = (max_height - HEADER_HEIGHT - FOOTER_HEIGHT).max(80.0);
    if let Some(limit) = body_limit {
        body_height = body_height.min(limit);
    }
    let body_margin_y = if body_limit.is_some() { 16 } else { 18 };
    let response = egui::Modal::new(modal_id)
        .area(area)
        .backdrop_color(Color32::TRANSPARENT)
        .frame(
            Frame::new()
                .fill(theme.surface)
                .corner_radius(CornerRadius::same(theme.radius_dialog)),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut close = false;
            Frame::new()
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    ui.set_width(width - 48.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(width - 48.0, 32.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            if closable {
                                let button = PenButton::new("").icon(icon::X).min_width(32.0);
                                if ui.add(button).accessible_name("Close").clicked() {
                                    close = true;
                                }
                            } else {
                                // Keeps the title bar as tall as with the ✕ button.
                                ui.allocate_exact_size(Vec2::new(0.0, 32.0), Sense::hover());
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                pen::text(ui, title, theme.bold(20.0), theme.ink);
                            });
                        },
                    );
                });
            divider(ui, width);
            ScrollArea::vertical()
                .id_salt(("dialog-body", id))
                .max_height(body_height)
                .auto_shrink([false, height.is_none()])
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(Margin::symmetric(24, body_margin_y))
                        .show(ui, |ui| {
                            ui.set_width(width - 48.0);
                            body(ui, data);
                        });
                });
            divider(ui, width);
            Frame::new()
                .inner_margin(Margin::symmetric(24, 14))
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(width - 48.0, 32.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            footer(ui, data);
                        },
                    );
                });
            close
        });
    let escape = closable && !popup_was_open && ctx.input(|input| input.key_pressed(Key::Escape));
    response.inner || escape
}

/// Paints the 1-point line between the parts of a dialog.
///
/// * `ui` - the dialog.
/// * `width` - the dialog's width.
fn divider(ui: &mut Ui, width: f32) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.divider);
}

/// How a part of a [`paragraph`] is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Plain,
    /// Mono, in the ink colour: commands, file names and domains.
    Code,
    Bold,
}

/// Draws wrapped text made of plain, code and bold parts.
///
/// * `ui` - where to draw.
/// * `parts` - the text and how to draw each part.
/// * `size` - the font size.
/// * `color` - the colour of plain and bold parts.
/// * `code_color` - the colour of code parts.
///
/// Returns the response of the text.
pub fn paragraph(
    ui: &mut Ui,
    parts: &[(&str, Part)],
    size: f32,
    color: Color32,
    code_color: Color32,
) -> egui::Response {
    let theme = theme();
    let mut job = LayoutJob::default();
    for (text, part) in parts {
        let format = match part {
            Part::Plain => egui::TextFormat::simple(theme.body(size), color),
            Part::Code => egui::TextFormat::simple(theme.mono(size), code_color),
            Part::Bold => egui::TextFormat::simple(theme.bold(size), color),
        };
        job.append(text, 0.0, format);
    }
    job.wrap.max_width = ui.available_width();
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    response
}

/// Draws the label above a form field.
///
/// * `ui` - where to draw.
/// * `text` - the label.
pub fn label(ui: &mut Ui, text: &str) {
    let theme = theme();
    pen::text(ui, text, theme.body(13.0), theme.ink);
    ui.add_space(4.0);
}

/// Draws a text field with a grey border, [`FIELD_HEIGHT`] tall.
///
/// * `ui` - where to draw.
/// * `name` - what the field holds, for screen readers.
/// * `text` - the text, changed as the user types.
/// * `width` - the field's width.
/// * `mono` - use the 12-point mono font (paths, domains); otherwise the 13-point body font.
/// * `hint` - grey text shown while the field is empty.
///
/// Returns the text edit's response.
pub fn input(
    ui: &mut Ui,
    name: &str,
    text: &mut String,
    width: f32,
    mono: bool,
    hint: &str,
) -> egui::Response {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, FIELD_HEIGHT), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        theme.surface,
        Stroke::new(theme.stroke_line, theme.control),
        StrokeKind::Inside,
    );
    edit_in(
        ui,
        rect.shrink2(Vec2::new(10.0, 1.0)),
        name,
        text,
        mono,
        hint,
    )
}

/// Draws a frameless single-line text edit inside a rectangle.
///
/// * `ui` - where to draw.
/// * `rect` - the space for the text.
/// * `name` - what the field holds, for screen readers.
/// * `text` - the text, changed as the user types.
/// * `mono` - use the 12-point mono font; otherwise the 13-point body font.
/// * `hint` - grey text shown while the field is empty.
///
/// Returns the text edit's response.
pub fn edit_in(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    text: &mut String,
    mono: bool,
    hint: &str,
) -> egui::Response {
    let theme = theme();
    let font = if mono {
        theme.mono(12.0)
    } else {
        theme.body(13.0)
    };
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child
        .add(
            egui::TextEdit::singleline(text)
                .frame(Frame::NONE)
                .font(font.clone())
                .text_color(theme.ink)
                .hint_text(egui::RichText::new(hint).font(font).color(theme.disabled))
                .margin(Margin::ZERO)
                .align(Align2::LEFT_CENTER)
                .min_size(rect.size())
                .desired_width(rect.width()),
        )
        .accessible_name(name)
}

/// Returns what runs and would stop, for Quit and Update PenDevo: running projects first,
/// then database instances, Mailpit and the running tasks, which are cancelled.
///
/// * `snapshot` - the latest snapshot.
/// * `cancelled` - what happens to a running task, after its title ("cancelled on quit").
///
/// Returns one line per project, service or task, for example "shop-api" or
/// "MySQL 8.4 · :3307".
pub fn running_items(snapshot: &Snapshot, cancelled: &str) -> Vec<String> {
    let mut items = Vec::new();
    for view in &snapshot.projects {
        let runs = matches!(
            view.status,
            ProjectStatus::Starting | ProjectStatus::Running | ProjectStatus::Stopping
        );
        if runs {
            items.push(view.project.name.to_string());
        }
    }
    for view in &snapshot.instances {
        if view.state.is_up() {
            items.push(format!(
                "{} · :{}",
                format::instance_label(&view.instance, &snapshot.components),
                view.instance.port.0
            ));
        }
    }
    if snapshot.mailpit.state.is_up() {
        items.push("Mailpit".to_owned());
    }
    for task in &snapshot.tasks {
        if task.state == TaskState::Running {
            items.push(format!("{} · {cancelled}", format::task_title(&task.kind)));
        }
    }
    items
}
