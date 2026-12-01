// 3.4: Service log.

//! The Service log dialog (spec: 3.4): the log of a shared service (the Web proxy, Mailpit) or
//! a database instance, with a tab per log file, Follow new lines, Clear view, Open file and
//! Show in folder, and the dark log panel that scrolls inside itself.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Pos2, Rect, Sense,
    Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{Command, CoreHandle, LogFile, OpenTarget, ProcessState, Snapshot};

use crate::app::UiState;
use crate::ui::dialogs;
use crate::ui::format;
use crate::ui::pen::{self, ButtonSize, DotStyle, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::log_view::{self, LogViewState};
use crate::ui::widgets::services_strip::state_color;

/// Size of the dialog (spec: 860 × 560).
const WIDTH: f32 = 860.0;
const HEIGHT: f32 = 560.0;

/// Height of the tab row.
const TAB_HEIGHT: f32 = 34.0;

/// Which service's log is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceLog {
    Proxy,
    Mailpit,
    /// A database instance, by name.
    Instance(String),
}

/// What the dialog remembers between frames.
#[derive(Debug, Clone, Default)]
pub struct ServiceLogState {
    /// The picked file tab.
    pub tab: usize,
    pub view: LogViewState,
}

/// What the dialog shows about a service.
struct Shown<'a> {
    title: String,
    /// Engine, address and uptime.
    line: String,
    state: ProcessState,
    logs: &'a [LogFile],
}

/// Collects the title, the line under it, the state and the log files of a service.
///
/// * `snapshot` - the services and instances.
/// * `which` - the service.
///
/// Returns `None` when the instance no longer exists.
fn shown<'a>(snapshot: &'a Snapshot, which: &ServiceLog) -> Option<Shown<'a>> {
    let since = |state: &ProcessState, started: Option<u64>| match (state, started) {
        (ProcessState::Running, Some(started)) => {
            format!("running since {}", format::clock(started))
        }
        (state, _) => format::process_state_word(state).to_lowercase(),
    };
    match which {
        ServiceLog::Proxy => {
            let proxy = &snapshot.proxy;
            let port = proxy.port.unwrap_or(snapshot.settings.proxy.port).0;
            let version = proxy.version.clone().unwrap_or_default();
            Some(Shown {
                title: "Web proxy log".to_owned(),
                line: format!(
                    "Nginx {version} · 127.0.0.1:{port} · {}",
                    since(&proxy.state, proxy.started_ms)
                ),
                state: proxy.state.clone(),
                logs: &proxy.logs,
            })
        }
        ServiceLog::Mailpit => {
            let mailpit = &snapshot.mailpit;
            let smtp = mailpit
                .port
                .unwrap_or(snapshot.settings.ports.mailpit_smtp)
                .0;
            let version = mailpit.version.clone().unwrap_or_default();
            Some(Shown {
                title: "Mailpit log".to_owned(),
                line: format!(
                    "Mailpit {version} · SMTP 127.0.0.1:{smtp} · {}",
                    since(&mailpit.state, mailpit.started_ms)
                ),
                state: mailpit.state.clone(),
                logs: &mailpit.logs,
            })
        }
        ServiceLog::Instance(name) => {
            let view = snapshot
                .instances
                .iter()
                .find(|view| &view.instance.name == name)?;
            Some(Shown {
                title: format!(
                    "{} log",
                    format::instance_label(&view.instance, &snapshot.components)
                ),
                line: format!(
                    "{} {} · 127.0.0.1:{} · {}",
                    format::engine_name(view.instance.engine),
                    snapshot
                        .components
                        .version_of(view.instance.engine.component(), &view.instance.version),
                    view.instance.port.0,
                    since(&view.state, view.started_ms)
                ),
                state: view.state.clone(),
                logs: &view.logs,
            })
        }
    }
}

/// Draws the Service log dialog.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the picked tab and the log view.
/// * `snapshot` - the service and its logs.
/// * `core` - for Clear view, Open file and Show in folder.
/// * `which` - the service.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    which: &ServiceLog,
) {
    let Some(shown) = shown(snapshot, which) else {
        dialogs::close(state);
        return;
    };
    let theme = theme();
    let height = HEIGHT.min(page.height() - 40.0);
    let modal_id = Id::unique("service-log");
    let offset = page.center() - ctx.content_rect().center();
    let area = egui::Modal::default_area(modal_id).anchor(Align2::CENTER_CENTER, offset);
    let log_state = &mut state.dialogs.service_log;
    if log_state.tab >= shown.logs.len() {
        log_state.tab = 0;
    }
    let response = egui::Modal::new(modal_id)
        .area(area)
        .backdrop_color(Color32::TRANSPARENT)
        .frame(
            Frame::new()
                .fill(theme.surface)
                .corner_radius(CornerRadius::same(theme.radius_dialog))
                .inner_margin(Margin {
                    left: 20,
                    right: 20,
                    top: 16,
                    bottom: 20,
                }),
        )
        .show(ctx, |ui| {
            let inner = Vec2::new(WIDTH - 40.0, height - 36.0);
            let (rect, _) = ui.allocate_exact_size(inner, Sense::hover());
            let mut body = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            body.spacing_mut().item_spacing = Vec2::ZERO;
            let close = header(&mut body, &shown, log_state, core);
            tabs(&mut body, &shown, log_state, core);
            body.add_space(12.0);
            if let Some(file) = shown.logs.get(log_state.tab) {
                let key = format!("service-log/{}", file.path.display());
                let sources = [log_view::Source {
                    prefix: "",
                    color_index: 0,
                    buffer: &file.buffer,
                }];
                log_view::show(&mut body, &mut log_state.view, &key, &sources);
            } else {
                let rest = body.available_rect_before_wrap();
                body.painter()
                    .rect_filled(rest, CornerRadius::same(10), theme.log_bg);
                body.painter().text(
                    rest.center(),
                    Align2::CENTER_CENTER,
                    "No log yet. Start the service to see its output here.",
                    theme.body(13.0),
                    theme.log_dim,
                );
            }
            close
        });
    let escape = ctx.input(|input| input.key_pressed(Key::Escape));
    if response.inner || escape {
        dialogs::close(state);
    }
}

/// Draws the status dot, the title and the line under it, and Follow new lines, Clear view
/// and the close button on the right.
///
/// * `ui` - the dialog.
/// * `shown` - the service.
/// * `log_state` - Follow and the picked tab.
/// * `core` - for Clear view.
///
/// Returns whether the close button was clicked.
fn header(
    ui: &mut Ui,
    shown: &Shown<'_>,
    log_state: &mut ServiceLogState,
    core: &CoreHandle,
) -> bool {
    let theme = theme();
    let mut close = false;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, 44.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let button = PenButton::new("").icon(icon::X).min_width(32.0);
            if ui.add(button).accessible_name("Close").clicked() {
                close = true;
            }
            let file = shown.logs.get(log_state.tab);
            if ui
                .add(PenButton::new("Clear view").enabled(file.is_some()))
                .clicked()
                && let Some(file) = file
            {
                core.send(Command::ClearLog(file.buffer.clone()));
            }
            pen::checkbox(
                ui,
                &mut log_state.view.follow,
                egui::RichText::new("Follow new lines")
                    .font(theme.body(12.0))
                    .color(theme.muted),
                true,
            );
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                pen::status_dot(ui, 9.0, state_color(&shown.state), DotStyle::Filled);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    pen::text(ui, &shown.title, theme.bold(20.0), theme.ink);
                    pen::text(ui, &shown.line, theme.body(12.0), theme.muted);
                });
            });
        },
    );
    ui.add_space(8.0);
    close
}

/// Draws a tab per log file, and the file's size, Open file and Show in folder on the right.
///
/// * `ui` - the dialog.
/// * `shown` - the service.
/// * `log_state` - the picked tab.
/// * `core` - for Open file and Show in folder.
fn tabs(ui: &mut Ui, shown: &Shown<'_>, log_state: &mut ServiceLogState, core: &CoreHandle) {
    let theme = theme();
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, TAB_HEIGHT), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(row.left(), row.bottom() - 0.5),
            Pos2::new(row.right(), row.bottom() - 0.5),
        ],
        theme.line_stroke(),
    );
    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(Layout::left_to_right(Align::Center)),
    );
    left.spacing_mut().item_spacing.x = 4.0;
    for (index, file) in shown.logs.iter().enumerate() {
        let picked = index == log_state.tab;
        let name = file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let color = if picked { theme.ink } else { theme.muted };
        let mut parts = Vec::new();
        if file.label != name {
            parts.push((file.label.as_str(), theme.bold(13.0), color));
            parts.push((" ", theme.body(13.0), color));
        }
        parts.push((name.as_str(), theme.mono(13.0), color));
        let response = left
            .scope(|ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(12, 0))
                    .show(ui, |ui| {
                        ui.set_height(TAB_HEIGHT);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            pen::spans(ui, &parts);
                        });
                    })
                    .response
            })
            .inner;
        let tab = left
            .interact(
                response.rect,
                left.scope_id().with(("log-tab", index)),
                Sense::click(),
            )
            .accessible_name(file.label.as_str());
        if tab.clicked() {
            log_state.tab = index;
        }
        if picked {
            let rect = response.rect;
            left.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(rect.left(), row.bottom() - 2.0),
                    Pos2::new(rect.right(), row.bottom()),
                ),
                CornerRadius::ZERO,
                theme.primary,
            );
        }
    }
    let Some(file) = shown.logs.get(log_state.tab) else {
        return;
    };
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                row.min,
                Pos2::new(row.right(), row.bottom() - 6.0),
            ))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 6.0;
    let folder = PenButton::new("Show in folder").size(ButtonSize::Small);
    if right.add(folder).clicked() {
        core.send(Command::Open(OpenTarget::ShowInFolder(file.path.clone())));
    }
    let open = PenButton::new("Open file").size(ButtonSize::Small);
    if right.add(open).clicked() {
        core.send(Command::Open(OpenTarget::InEditor(file.path.clone())));
    }
    right.add_space(4.0);
    pen::text(
        &mut right,
        format::file_size(file.size),
        theme.body(12.0),
        theme.muted,
    );
}
