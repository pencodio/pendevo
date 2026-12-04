// 3.1: Services.

//! The Services page (spec: 3.1): the Web proxy and Mailpit cards. The page itself never
//! scrolls.

use eframe::egui::{self, Align, Layout, Margin, Pos2, Rect, Ui, UiBuilder, Vec2};
use pendevo_core::api::{Command, CoreHandle, OpenTarget, ProcessState, SharedService, Snapshot};

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::dialogs::{self, Part};
use crate::ui::format::{self, now_ms};
use crate::ui::pen::{self, ButtonKind, DotStyle, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::services_strip::state_color;

/// Draws the Services page.
///
/// * `ui` - the central panel.
/// * `state` - the UI state, for opening dialogs and Projects.
/// * `snapshot` - the shared services and projects.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let full = ui.max_rect();
    let rect = Rect::from_min_max(
        Pos2::new(full.left() + 32.0, full.top() + 24.0),
        Pos2::new(full.right() - 32.0, full.bottom() - 22.0),
    );
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut page;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    pen::text(ui, "Services", theme.bold(24.0), theme.ink);
    pen::text(
        ui,
        "Shared services that are not databases.",
        theme.body(13.0),
        theme.muted,
    );
    ui.add_space(14.0);
    proxy_card(ui, state, snapshot, core);
    ui.add_space(12.0);
    mailpit_card(ui, state, snapshot, core);
}

/// Draws a shared service card: the status dot, the name with its state tag, the summary
/// line, Start when PenDevo opens, and the buttons on the right.
///
/// * `ui` - the page.
/// * `service` - the service.
/// * `name` - "Web proxy" or "Mailpit".
/// * `summary` - the summary line.
/// * `start_on_open` - the checkbox; set when it was clicked.
/// * `buttons` - draws the buttons, right to left.
fn service_card(
    ui: &mut Ui,
    service: &SharedService,
    name: &str,
    summary: &[(&str, Part)],
    start_on_open: &mut bool,
    buttons: impl FnOnce(&mut Ui),
) -> bool {
    let theme = theme();
    let mut changed = false;
    let inner = pen::card(Margin {
        left: 40,
        right: 18,
        top: 14,
        bottom: 12,
    })
    .show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                buttons(ui);
            },
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        pen::text(ui, name, theme.bold(17.0), theme.ink);
                        let (word, fill, color) = state_tag(service);
                        pen::tag(ui, word, fill, color);
                    });
                    ui.add_space(4.0);
                    dialogs::paragraph(ui, summary, 12.0, theme.muted, theme.ink2);
                    ui.add_space(6.0);
                    let label = egui::RichText::new("Start when PenDevo opens")
                        .font(theme.body(12.0))
                        .color(theme.ink2);
                    if pen::checkbox(ui, start_on_open, label, true).changed() {
                        changed = true;
                    }
                });
            },
        );
    });
    let rect = inner.response.rect;
    pen::paint_dot(
        ui.painter(),
        Pos2::new(rect.left() + 19.0, rect.center().y),
        9.0,
        state_color(&service.state),
        DotStyle::Filled,
    );
    changed
}

/// Returns the state tag of a shared service: word, fill and text colour.
///
/// * `service` - the service.
fn state_tag(service: &SharedService) -> (&'static str, egui::Color32, egui::Color32) {
    let theme = theme();
    if service.version.is_none() {
        return ("Not installed", theme.chip, theme.muted);
    }
    match &service.state {
        ProcessState::Running => ("Running", theme.ok_tint, theme.ok),
        ProcessState::Starting => ("Starting", theme.warn_box, theme.warn_text),
        ProcessState::Stopping => ("Stopping", theme.warn_box, theme.warn_text),
        ProcessState::Crashed { .. } | ProcessState::Failed { .. } => {
            ("Crashed", theme.error_box, theme.error_text)
        }
        _ => ("Stopped", theme.chip, theme.muted),
    }
}

/// Returns the Stop button of a shared service card (red outline, design-updates AH).
///
/// * `busy` - whether the service is starting or stopping (the button is greyed out).
fn stop_button(busy: bool) -> PenButton {
    PenButton::new("Stop")
        .kind(ButtonKind::DangerOutline)
        .enabled(!busy)
}

/// Returns whether a shared service is stopped (Start is shown instead of Stop).
///
/// * `service` - the service.
fn is_stopped(service: &SharedService) -> bool {
    matches!(
        service.state,
        ProcessState::Stopped
            | ProcessState::Crashed { .. }
            | ProcessState::Failed { .. }
            | ProcessState::Skipped
    )
}

/// Draws the Web proxy card.
///
/// * `ui` - the page.
/// * `state` - for opening the Service log dialog.
/// * `snapshot` - the proxy and the data folder.
/// * `core` - for sending commands.
fn proxy_card(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let proxy = &snapshot.proxy;
    let port = proxy
        .port
        .map(|port| port.0)
        .unwrap_or(snapshot.settings.proxy.port.0);
    let address = format!("127.0.0.1:{port}");
    let domains = format!("*.{}", snapshot.settings.proxy.domain_suffix);
    let mut details = String::new();
    if let Some(routes) = proxy.count {
        details.push_str(&format!(" · {}", format::plural(routes, "route")));
    }
    match &proxy.version {
        Some(version) => {
            details.push_str(&format!(" · Nginx {version}"));
            if let Some(reloaded) = proxy.last_reload_ms {
                details.push_str(&format!(", reloaded {}", format::ago(reloaded, now_ms())));
            }
        }
        None => details.push_str(" · Nginx is not installed (Components)"),
    }
    let summary = [
        ("Listens on ", Part::Plain),
        (address.as_str(), Part::Code),
        (" · ", Part::Plain),
        (domains.as_str(), Part::Code),
        (details.as_str(), Part::Plain),
    ];
    let mut start_on_open = proxy.start_on_open;
    let installed = proxy.version.is_some();
    let changed = service_card(ui, proxy, "Web proxy", &summary, &mut start_on_open, |ui| {
        let busy = proxy.busy;
        if is_stopped(proxy) {
            let start = PenButton::new("Start")
                .kind(ButtonKind::PrimaryOutline)
                .enabled(installed && !busy);
            if ui.add(start).clicked() {
                core.send(Command::StartProxy);
            }
        } else if ui.add(stop_button(busy)).clicked() {
            core.send(Command::StopProxy);
        }
        if ui.add(PenButton::new("Log")).clicked() {
            state.dialog = Some(Dialog::ServiceLog(ServiceLog::Proxy));
        }
        if ui.add(PenButton::new("Config")).clicked() {
            core.send(Command::Open(OpenTarget::Folder(
                snapshot.folders.paths().proxy(),
            )));
        }
        let running = proxy.state == ProcessState::Running;
        if ui
            .add(PenButton::new("Reload").enabled(running && !busy))
            .clicked()
        {
            core.send(Command::ReloadProxy);
        }
        let url = snapshot
            .https
            .url("localhost", pendevo_core::ports::Port(port));
        if ui
            .add(PenButton::new("Open localhost").enabled(running))
            .clicked()
        {
            core.send(Command::Open(OpenTarget::Url(url)));
        }
    });
    if changed {
        core.send(Command::SetSharedStartOnOpen {
            mailpit: false,
            on: start_on_open,
        });
    }
}

/// Draws the Mailpit card.
///
/// * `ui` - the page.
/// * `state` - for opening the Service log dialog.
/// * `snapshot` - Mailpit and the port settings.
/// * `core` - for sending commands.
fn mailpit_card(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let mailpit = &snapshot.mailpit;
    let smtp = mailpit
        .port
        .unwrap_or(snapshot.settings.ports.mailpit_smtp)
        .0;
    let inbox = mailpit
        .ui_port
        .unwrap_or(snapshot.settings.ports.mailpit_ui)
        .0;
    let smtp_text = format!("127.0.0.1:{smtp}");
    let inbox_text = format!(":{inbox}");
    let count = match mailpit.count {
        Some(count) => format!(" · {}", format::plural(count, "message")),
        None => String::new(),
    };
    let summary = [
        ("Catches mail from PHP mail() and SMTP · SMTP ", Part::Plain),
        (smtp_text.as_str(), Part::Code),
        (" · inbox ", Part::Plain),
        (inbox_text.as_str(), Part::Code),
        (count.as_str(), Part::Plain),
    ];
    let mut start_on_open = mailpit.start_on_open;
    let installed = mailpit.version.is_some();
    let changed = service_card(ui, mailpit, "Mailpit", &summary, &mut start_on_open, |ui| {
        let busy = mailpit.busy;
        let running = mailpit.state == ProcessState::Running;
        if is_stopped(mailpit) {
            let start = PenButton::new("Start")
                .kind(ButtonKind::PrimaryOutline)
                .enabled(installed && !busy);
            if ui.add(start).clicked() {
                core.send(Command::StartMailpit);
            }
        } else {
            if ui.add(stop_button(busy)).clicked() {
                core.send(Command::StopMailpit);
            }
            if ui
                .add(PenButton::new("Restart").enabled(running && !busy))
                .clicked()
            {
                core.send(Command::RestartMailpit);
            }
        }
        if ui.add(PenButton::new("Log")).clicked() {
            state.dialog = Some(Dialog::ServiceLog(ServiceLog::Mailpit));
        }
        if ui
            .add(PenButton::primary("Open inbox").enabled(running))
            .clicked()
        {
            core.send(Command::Open(OpenTarget::Url(format!(
                "http://127.0.0.1:{inbox}/"
            ))));
        }
    });
    if changed {
        core.send(Command::SetSharedStartOnOpen {
            mailpit: true,
            on: start_on_open,
        });
    }
}
