// 3.1, 3.1b: Services.

//! The Services page (spec: 3.1): the Web proxy and Mailpit cards, with Mailpit's Build list
//! (design updates AP.5). The page itself never scrolls.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Popup, PopupCloseBehavior, Pos2, Rect,
    RectAlign, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{
    Command, CoreHandle, InstalledComponent, OpenTarget, ProcessState, SharedService, Snapshot,
};
use pendevo_core::catalog::{ComponentKind, compare_versions};

use crate::app::{Dialog, Page, UiState};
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
/// * `extra` - draws a line between the summary and the checkbox, such as Mailpit's Build.
/// * `buttons` - draws the buttons, right to left.
fn service_card(
    ui: &mut Ui,
    service: &SharedService,
    name: &str,
    summary: &[(&str, Part)],
    start_on_open: &mut bool,
    extra: impl FnOnce(&mut Ui),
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
                    extra(ui);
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
        // Waits for its turn to start, as the Projects list says it (roadmap 42.9).
        ProcessState::Waiting { .. } => ("Waiting", theme.warn_box, theme.warn_text),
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
    let no_extra = |_: &mut Ui| {};
    let changed = service_card(
        ui,
        proxy,
        "Web proxy",
        &summary,
        &mut start_on_open,
        no_extra,
        |ui| {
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
        },
    );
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
    let mut open_log = false;
    let build_line = |ui: &mut Ui| {
        build_line(ui, state, snapshot, core);
        ui.add_space(6.0);
    };
    let changed = service_card(
        ui,
        mailpit,
        "Mailpit",
        &summary,
        &mut start_on_open,
        build_line,
        |ui| {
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
                open_log = true;
            }
            if ui
                .add(PenButton::primary("Open inbox").enabled(running))
                .clicked()
            {
                core.send(Command::Open(OpenTarget::Url(format!(
                    "http://127.0.0.1:{inbox}/"
                ))));
            }
        },
    );
    if open_log {
        state.dialog = Some(Dialog::ServiceLog(ServiceLog::Mailpit));
    }
    if changed {
        core.send(Command::SetSharedStartOnOpen {
            mailpit: true,
            on: start_on_open,
        });
    }
}

/// Width of Mailpit's Build list (design updates AP.5).
const BUILD_LIST_WIDTH: f32 = 256.0;

/// Height of Mailpit's Build list and of each line in it when open.
const BUILD_FIELD_HEIGHT: f32 = 28.0;

/// Height of one line of the open Build list.
const BUILD_ITEM_HEIGHT: f32 = 30.0;

/// Returns the installed Mailpit builds PenDevo can run, newest first.
///
/// * `snapshot` - the installed components.
fn mailpit_builds(snapshot: &Snapshot) -> Vec<&InstalledComponent> {
    let mut builds: Vec<&InstalledComponent> = snapshot
        .components
        .installed
        .iter()
        .filter(|build| build.kind == ComponentKind::Mailpit && build.id.is_some())
        .collect();
    builds.sort_by(|first, second| {
        compare_versions(&second.version, &first.version)
            .then_with(|| first.folder_name.cmp(&second.folder_name))
    });
    builds
}

/// Draws Mailpit's Build line: "Build", the list (Newest installed or one installed build)
/// and "Applies on the next start." (design updates AP.5). A pick is saved in the settings
/// and used the next time Mailpit starts; it never restarts Mailpit by itself. A picked build
/// that is no longer installed shows as Newest installed, which is what runs.
///
/// * `ui` - the card.
/// * `state` - whether the list is open; the Components link opens that page.
/// * `snapshot` - the installed builds and the settings.
/// * `core` - for saving the pick.
fn build_line(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let builds = mailpit_builds(snapshot);
    let picked = snapshot
        .settings
        .mailpit_build
        .as_deref()
        .and_then(|id| builds.iter().find(|build| build.id.as_deref() == Some(id)))
        .copied();
    let newest = builds.first().map(|build| build.folder_name.clone());
    let mut choice: Option<Option<String>> = None;
    let mut open_components = false;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, BUILD_FIELD_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            pen::text(ui, "Build", theme.body(12.0), theme.ink2);
            let open = state.mailpit_build_open;
            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(BUILD_LIST_WIDTH, BUILD_FIELD_HEIGHT),
                Sense::click(),
            );
            let response = response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .accessible_name("Mailpit build");
            let stroke = if open || response.has_focus() {
                Stroke::new(2.0, theme.primary)
            } else {
                Stroke::new(theme.stroke_line, theme.control)
            };
            let painter = ui.painter();
            painter.rect(
                rect,
                CornerRadius::same(6),
                theme.surface,
                stroke,
                StrokeKind::Inside,
            );
            let mut job = egui::text::LayoutJob::default();
            match picked {
                Some(build) => job.append(
                    &build.folder_name,
                    0.0,
                    egui::TextFormat::simple(theme.mono(12.0), theme.ink),
                ),
                None => {
                    job.append(
                        "Newest installed",
                        0.0,
                        egui::TextFormat::simple(theme.body(13.0), theme.ink),
                    );
                    if let Some(folder) = &newest {
                        job.append(
                            &format!(" ({folder})"),
                            0.0,
                            egui::TextFormat::simple(theme.body(13.0), theme.muted),
                        );
                    }
                }
            }
            job.wrap.max_width = BUILD_LIST_WIDTH - 10.0 - 30.0;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            job.wrap.overflow_character = Some('…');
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            let painter = ui.painter();
            painter.galley(
                Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
                galley,
                theme.ink,
            );
            painter.text(
                Pos2::new(rect.right() - 16.0, rect.center().y),
                Align2::CENTER_CENTER,
                egui_phosphor::regular::CARET_DOWN,
                theme.body(12.0),
                theme.ink2,
            );
            if response.clicked() {
                state.mailpit_build_open = !state.mailpit_build_open;
            }
            if state.mailpit_build_open {
                build_list(
                    &response,
                    &builds,
                    picked.and_then(|build| build.id.clone()),
                    newest.as_deref(),
                    &mut state.mailpit_build_open,
                    &mut choice,
                    &mut open_components,
                );
            }
            pen::text(
                ui,
                "Applies on the next start.",
                theme.body(12.0),
                theme.muted,
            );
        },
    );
    if let Some(choice) = choice {
        state.mailpit_build_open = false;
        if choice != snapshot.settings.mailpit_build {
            let mut settings = snapshot.settings.clone();
            settings.mailpit_build = choice;
            core.send(Command::SaveSettings(pendevo_core::api::Save::new(
                settings,
                Some(snapshot.settings.clone()),
            )));
        }
    }
    if open_components {
        state.mailpit_build_open = false;
        state.navigate(Page::Components);
        state.components.tab = Some(ComponentKind::Mailpit);
    }
}

/// Draws the open Build list under the field: Newest installed, each installed build by
/// folder name with its version, and the link to Components.
///
/// * `field` - the field's response, the list's anchor.
/// * `builds` - the installed builds, newest first.
/// * `picked` - the id of the picked build; `None` for Newest installed.
/// * `newest` - the folder name of the build Newest installed runs.
/// * `open` - set to false when the list closes.
/// * `choice` - set to the clicked line: `Some(None)` for Newest installed.
/// * `open_components` - set when the Components link is clicked.
fn build_list(
    field: &egui::Response,
    builds: &[&InstalledComponent],
    picked: Option<String>,
    newest: Option<&str>,
    open: &mut bool,
    choice: &mut Option<Option<String>>,
    open_components: &mut bool,
) {
    let theme = theme();
    let content = BUILD_LIST_WIDTH - 2.0;
    Popup::from_response(field)
        .id(egui::Id::unique("mailpit-build-list"))
        .open_bool(open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(RectAlign::BOTTOM_START)
        .align_alternatives(&[RectAlign::TOP_START])
        .gap(4.0)
        .width(BUILD_LIST_WIDTH)
        .accessible_name("Mailpit build: installed builds")
        .frame(pen::popup_frame(Margin::symmetric(0, 4)))
        .show(|ui| {
            ui.set_width(content);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let newest_line = build_item(
                ui,
                ("Newest installed", false),
                newest.unwrap_or_default(),
                picked.is_none(),
                content,
            );
            if newest_line.clicked() {
                *choice = Some(None);
            }
            for build in builds {
                let is_picked = picked.is_some() && build.id == picked;
                let line = build_item(
                    ui,
                    (&build.folder_name, true),
                    &build.version,
                    is_picked,
                    content,
                );
                if line.clicked() {
                    *choice = Some(build.id.clone());
                }
            }
            ui.add_space(4.0);
            let (line, _) = ui.allocate_exact_size(Vec2::new(content, 1.0), Sense::hover());
            ui.painter()
                .rect_filled(line, CornerRadius::ZERO, theme.divider);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(12.0);
                pen::text(ui, "Install more builds in ", theme.body(12.0), theme.muted);
                if pen::link(ui, "Components", 12.0).clicked() {
                    *open_components = true;
                }
                pen::text(ui, ".", theme.body(12.0), theme.muted);
            });
            ui.add_space(4.0);
        });
}

/// Draws one line of the open Build list: its title on the left, in mono for a folder name,
/// and the grey detail on the right; the picked line is tinted.
///
/// * `ui` - the list.
/// * `title` - the title, and whether it is a folder name (mono).
/// * `detail` - the grey text on the right: a version, or the build Newest installed runs.
/// * `picked` - whether it is the picked line.
/// * `width` - the list's content width.
///
/// Returns the line's response.
fn build_item(
    ui: &mut Ui,
    title: (&str, bool),
    detail: &str,
    picked: bool,
    width: f32,
) -> egui::Response {
    let theme = theme();
    let (text, is_folder) = title;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, BUILD_ITEM_HEIGHT), Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .accessible_name(text.to_owned());
    let painter = ui.painter();
    if picked {
        painter.rect_filled(rect, CornerRadius::ZERO, theme.primary_tint);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::ZERO, theme.sidebar);
    }
    let color = if picked {
        theme.primary_dark
    } else {
        theme.ink
    };
    let font = if is_folder {
        theme.mono(12.0)
    } else {
        theme.body(13.0)
    };
    let middle = rect.center().y;
    painter.text(
        Pos2::new(rect.left() + 12.0, middle),
        Align2::LEFT_CENTER,
        text,
        font,
        color,
    );
    painter.text(
        Pos2::new(rect.right() - 12.0, middle),
        Align2::RIGHT_CENTER,
        detail,
        theme.body(12.0),
        theme.muted,
    );
    response
}
