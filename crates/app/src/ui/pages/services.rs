// 3.1: Services.

//! The Services page (spec: 3.1): the Web proxy and Mailpit cards, and the read-only table of
//! every project's web server and app processes. The page itself never scrolls; the table
//! scrolls inside itself under a fixed header row.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, ScrollArea, Sense, Ui,
    UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, OpenTarget, ProcessKind, ProcessState, ProcessView, ProjectView,
    SharedService, Snapshot,
};
use pendevo_core::project::Runtime;

use crate::app::{Dialog, Page, UiState};
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::dialogs::{self, Part};
use crate::ui::format::{self, now_ms};
use crate::ui::pen::{self, ButtonKind, DotStyle, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::services_strip::state_color;

/// Height of the table's title bar, header row and process rows.
const TITLE_HEIGHT: f32 = 54.0;
const HEADER_HEIGHT: f32 = 34.0;
const ROW_HEIGHT: f32 = 27.0;

/// Distances of the number columns from the table's right edge.
const PORT_FROM_RIGHT: f32 = 295.0;
const PID_FROM_RIGHT: f32 = 231.0;
const RAM_FROM_RIGHT: f32 = 171.0;
const STATUS_FROM_RIGHT: f32 = 99.0;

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
        "Shared services that are not databases, and a read-only view of every project's web server.",
        theme.body(13.0),
        theme.muted,
    );
    ui.add_space(14.0);
    proxy_card(ui, state, snapshot, core);
    ui.add_space(12.0);
    mailpit_card(ui, state, snapshot, core);
    ui.add_space(12.0);
    process_table(ui, state, snapshot);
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
        } else if ui.add(PenButton::new("Stop").enabled(!busy)).clicked() {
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
        let url = if port == 80 {
            "http://localhost/".to_owned()
        } else {
            format!("http://localhost:{port}/")
        };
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
            if ui.add(PenButton::new("Stop").enabled(!busy)).clicked() {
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

/// One row of the process table.
struct TableRow {
    /// The first row of a project: domain and project are shown.
    first: bool,
    domain: String,
    project: String,
    process: String,
    port: String,
    pid: String,
    ram: String,
    state: ProcessState,
    /// The status word, on the first row only.
    status: Option<&'static str>,
}

/// Returns the web server or app processes of a project that the table lists: install steps
/// are left out.
///
/// * `view` - the project.
fn listed(view: &ProjectView) -> Vec<&ProcessView> {
    view.processes
        .iter()
        .filter(|process| process.kind != ProcessKind::Install)
        .collect()
}

/// Returns the label of a process row: "Apache 2.4" for the web server, "php-cgi 8.3 · 4
/// workers", or the command.
///
/// * `process` - the process.
/// * `view` - its project.
fn process_label(process: &ProcessView, view: &ProjectView) -> String {
    if process.kind == ProcessKind::WebServer
        && let Runtime::Php(php) = &view.project.runtime
    {
        return format!(
            "{} {}",
            format::web_server_name(php.web_server.kind),
            format::short_version(&php.web_server.version, 2)
        );
    }
    match process.workers {
        Some(workers) => format!(
            "{} · {}",
            process.label,
            format::plural(u64::from(workers), "worker")
        ),
        None => process.label.clone(),
    }
}

/// Returns the rows of the process table, project by project.
///
/// * `snapshot` - the projects.
fn table_rows(snapshot: &Snapshot) -> Vec<TableRow> {
    let mut rows = Vec::new();
    for view in &snapshot.projects {
        let status = Some(format::status_word(view.status));
        let processes = listed(view);
        if processes.is_empty() {
            let process = match &view.project.runtime {
                Runtime::Php(php) => format!(
                    "{} {}",
                    format::web_server_name(php.web_server.kind),
                    format::short_version(&php.web_server.version, 2)
                ),
                Runtime::Js(_) => format::server_label(view),
            };
            rows.push(TableRow {
                first: true,
                domain: view.project.domain.clone(),
                project: view.project.name.to_string(),
                process,
                port: view.project.backend_port().0.to_string(),
                pid: "—".to_owned(),
                ram: "—".to_owned(),
                state: ProcessState::Stopped,
                status,
            });
            continue;
        }
        for (index, process) in processes.iter().enumerate() {
            let first = index == 0;
            let label = process_label(process, view);
            rows.push(TableRow {
                first,
                domain: view.project.domain.clone(),
                project: view.project.name.to_string(),
                process: if first {
                    label
                } else {
                    format!("{} {label}", icon::ARROW_ELBOW_DOWN_RIGHT)
                },
                port: process
                    .port
                    .map(|port| port.0.to_string())
                    .unwrap_or_else(|| "—".to_owned()),
                pid: process
                    .pid
                    .map(|pid| pid.to_string())
                    .unwrap_or_else(|| "—".to_owned()),
                ram: process
                    .ram_bytes
                    .map(format::megabytes)
                    .unwrap_or_else(|| "—".to_owned()),
                state: process.state.clone(),
                status: if first { status } else { None },
            });
        }
    }
    rows
}

/// Returns the running process count and their memory, for the table title.
///
/// * `snapshot` - the projects.
fn totals(snapshot: &Snapshot) -> (u64, u64) {
    let mut count = 0;
    let mut bytes = 0;
    for view in &snapshot.projects {
        for process in listed(view) {
            if process.pid.is_some() {
                count += 1;
                bytes += process.ram_bytes.unwrap_or(0);
            }
        }
    }
    (count, bytes)
}

/// Returns "1 running process" or "N running processes".
///
/// * `count` - the number of running processes.
fn running_processes(count: u64) -> String {
    if count == 1 {
        "1 running process".to_owned()
    } else {
        format!("{count} running processes")
    }
}

/// Draws the read-only table of project processes; it takes the rest of the page.
///
/// * `ui` - the page.
/// * `state` - for the Projects link.
/// * `snapshot` - the projects.
fn process_table(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot) {
    let theme = theme();
    let rect = ui.available_rect_before_wrap();
    let painter = ui.painter().clone();
    let corner = CornerRadius::same(theme.radius_card);
    painter.rect_filled(rect, corner, theme.surface);
    let mut content = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut content;
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    // Title bar.
    let (title, _) = ui.allocate_exact_size(Vec2::new(rect.width(), TITLE_HEIGHT), Sense::hover());
    let mut left = ui.new_child(
        UiBuilder::new()
            .max_rect(title.shrink2(Vec2::new(15.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    left.spacing_mut().item_spacing.x = 10.0;
    pen::text(
        &mut left,
        "Project web servers and apps",
        theme.bold(16.0),
        theme.ink,
    );
    left.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        pen::text(
            ui,
            "Read only · start, stop and restart from ",
            theme.body(12.0),
            theme.muted,
        );
        if pen::link(ui, "Projects", 12.0).clicked() {
            state.navigate(Page::Projects);
        }
    });
    let (count, bytes) = totals(snapshot);
    painter.text(
        Pos2::new(title.right() - 15.0, title.center().y),
        Align2::RIGHT_CENTER,
        format!(
            "{} · {}",
            running_processes(count),
            format::megabytes(bytes)
        ),
        theme.body(12.0),
        theme.muted,
    );

    // Header row.
    let columns = Columns::new(rect.width());
    let (header, _) =
        ui.allocate_exact_size(Vec2::new(rect.width(), HEADER_HEIGHT), Sense::hover());
    painter.rect_filled(header, CornerRadius::ZERO, theme.subtle);
    painter.line_segment([header.left_top(), header.right_top()], theme.line_stroke());
    painter.line_segment(
        [header.left_bottom(), header.right_bottom()],
        theme.line_stroke(),
    );
    for (title, x) in columns.titles() {
        painter.text(
            Pos2::new(header.left() + x, header.center().y),
            Align2::LEFT_CENTER,
            title,
            theme.body(12.0),
            theme.muted,
        );
    }

    // Rows, scrolling under the header.
    let rows = table_rows(snapshot);
    let body_height = (rect.bottom() - header.bottom() - 2.0).max(ROW_HEIGHT);
    ScrollArea::vertical()
        .id_salt("services-table")
        .max_height(body_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (index, row) in rows.iter().enumerate() {
                table_row(ui, &columns, row, index > 0);
            }
        });
    painter.rect_stroke(rect, corner, theme.line_stroke(), egui::StrokeKind::Inside);
}

/// Where each column of the process table starts, from the table's left edge.
struct Columns {
    domain: f32,
    project: f32,
    process: f32,
    port: f32,
    pid: f32,
    ram: f32,
    status: f32,
}

impl Columns {
    /// Lays the columns out for a table width: number columns keep their place from the
    /// right edge, and the text columns share the rest.
    ///
    /// * `width` - the table's width.
    fn new(width: f32) -> Columns {
        let port = width - PORT_FROM_RIGHT;
        let text = port - 15.0;
        Columns {
            domain: 15.0,
            project: 15.0 + (text * 0.338).round(),
            process: 15.0 + (text * 0.543).round(),
            port,
            pid: width - PID_FROM_RIGHT,
            ram: width - RAM_FROM_RIGHT,
            status: width - STATUS_FROM_RIGHT,
        }
    }

    /// Returns the header titles with their positions.
    fn titles(&self) -> [(&'static str, f32); 7] {
        [
            ("Domain", self.domain),
            ("Project", self.project),
            ("Process", self.process),
            ("Port", self.port),
            ("PID", self.pid),
            ("RAM", self.ram),
            ("Status", self.status),
        ]
    }
}

/// Draws one process row.
///
/// * `ui` - the table body.
/// * `columns` - the column positions.
/// * `row` - the row.
/// * `line_above` - draw a line above a project's first row.
fn table_row(ui: &mut Ui, columns: &Columns, row: &TableRow, line_above: bool) {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    let painter = ui.painter();
    if row.first && line_above {
        painter.line_segment([rect.left_top(), rect.right_top()], theme.line_stroke());
    }
    let y = rect.center().y;
    let at = |x: f32| Pos2::new(rect.left() + x, y);
    let clip = |painter: &egui::Painter, from: f32, to: f32| {
        painter.with_clip_rect(Rect::from_min_max(
            Pos2::new(rect.left() + from, rect.top()),
            Pos2::new(rect.left() + to - 8.0, rect.bottom()),
        ))
    };
    if row.first {
        clip(painter, columns.domain, columns.project).text(
            at(columns.domain),
            Align2::LEFT_CENTER,
            &row.domain,
            theme.mono(13.0),
            theme.ink,
        );
        clip(painter, columns.project, columns.process).text(
            at(columns.project),
            Align2::LEFT_CENTER,
            &row.project,
            theme.body(13.0),
            theme.ink,
        );
    }
    let (process_x, process_color) = if row.first {
        (columns.process, theme.ink)
    } else {
        (columns.process + 14.0, theme.muted)
    };
    clip(painter, process_x, columns.port).text(
        at(process_x),
        Align2::LEFT_CENTER,
        &row.process,
        theme.body(13.0),
        process_color,
    );
    let port_font = if row.port == "—" {
        theme.body(13.0)
    } else {
        theme.mono(13.0)
    };
    painter.text(
        at(columns.port),
        Align2::LEFT_CENTER,
        &row.port,
        port_font,
        theme.ink,
    );
    painter.text(
        at(columns.pid),
        Align2::LEFT_CENTER,
        &row.pid,
        theme.body(13.0),
        theme.ink2,
    );
    painter.text(
        at(columns.ram),
        Align2::LEFT_CENTER,
        &row.ram,
        theme.body(13.0),
        theme.ink2,
    );
    pen::paint_dot(
        painter,
        at(columns.status + 4.0),
        8.0,
        state_color(&row.state),
        DotStyle::Filled,
    );
    if let Some(status) = row.status {
        painter.text(
            at(columns.status + 14.0),
            Align2::LEFT_CENTER,
            status,
            theme.body(13.0),
            state_color(&row.state),
        );
    }
}
