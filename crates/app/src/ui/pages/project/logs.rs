// 1.3d, 1.3er (a preview variant), 1.3e, 1.3g: the Logs tab of the project page.

//! The Logs tab (spec: Project menu and Project settings → Logs): the source picker, the line
//! with the file and its buttons (and the "high log rate" chip), the Hint box and the dark log
//! panel. A process that runs in
//! its own terminal window shows a hatched note instead of a log.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, Margin, Popup, PopupCloseBehavior, Pos2,
    Rect, RectAlign, Sense, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{
    Command, CoreHandle, OpenTarget, ProcessKind, ProcessState, ProcessView, ProjectView, Snapshot,
};
use pendevo_core::project::RunIn;
use pendevo_core::sync::lock;

use crate::app::UiState;
use crate::ui::format::{self, now_ms};
use crate::ui::pages::project::LogSource;
use crate::ui::pages::projects::row;
use crate::ui::pen::{self, ButtonKind, ButtonSize, DotStyle, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::{empty_state, hint_box, log_view, project_menu};

/// Height of a source button and the space between lines of them.
const BUTTON_HEIGHT: f32 = 26.0;
const LINE_GAP: f32 = 8.0;
const BUTTON_GAP: f32 = 6.0;

/// One button of the source picker.
struct PickerItem {
    source: LogSource,
    label: String,
    detail: String,
    dot: Option<(Color32, DotStyle)>,
    /// The process failed, so its button must stay visible.
    failed: bool,
}

/// Returns the processes that have a log or a terminal window, in the order the core lists
/// them.
///
/// * `view` - the project.
fn sources(view: &ProjectView) -> Vec<&ProcessView> {
    view.processes
        .iter()
        .filter(|process| !process.logs.is_empty() || process.terminal_window.is_some())
        .collect()
}

/// Returns the processes whose log is in PenDevo (not in a terminal window).
///
/// * `view` - the project.
fn logged(view: &ProjectView) -> Vec<&ProcessView> {
    sources(view)
        .into_iter()
        .filter(|process| process.terminal_window.is_none() && !process.logs.is_empty())
        .collect()
}

/// Returns the source the tab shows: the one picked, else a failed source, else All when
/// there are several logs, else the app process.
///
/// * `picked` - the user's pick.
/// * `view` - the project.
pub fn current_source(picked: Option<&LogSource>, view: &ProjectView) -> Option<LogSource> {
    let list = sources(view);
    let has_all = logged(view).len() >= 2;
    match picked {
        Some(LogSource::All) if has_all => return Some(LogSource::All),
        Some(LogSource::Process(key)) if list.iter().any(|process| &process.key == key) => {
            return picked.cloned();
        }
        _ => {}
    }
    if let Some(failed) = list.iter().find(|process| process.state.is_failure()) {
        return Some(LogSource::Process(failed.key.clone()));
    }
    if has_all {
        return Some(LogSource::All);
    }
    list.iter()
        .find(|process| process.kind == ProcessKind::App)
        .or_else(|| list.first())
        .map(|process| LogSource::Process(process.key.clone()))
}

/// Returns the short state after a process name: ":8081", "vite :5174", "done · before start",
/// "exit 1", "terminal window".
///
/// * `process` - the process.
/// * `view` - the project, for when it last started.
fn detail(process: &ProcessView, view: &ProjectView) -> String {
    if process.terminal_window.is_some() {
        return "terminal window".to_owned();
    }
    match &process.state {
        ProcessState::Crashed {
            exit_code: Some(code),
            ..
        } => format!("exit {code}"),
        ProcessState::Crashed { .. } => "crashed".to_owned(),
        ProcessState::Failed { exit_code } => format!("exit {exit_code}"),
        ProcessState::Done { at_ms } => {
            let this_start = view
                .last_started_ms
                .is_some_and(|started| *at_ms >= started);
            if this_start {
                "done · before start".to_owned()
            } else {
                format!("done · {}", format::ago(*at_ms, now_ms()))
            }
        }
        ProcessState::Waiting { .. } => "waiting".to_owned(),
        ProcessState::Starting => "starting".to_owned(),
        ProcessState::Stopping => "stopping".to_owned(),
        ProcessState::Stopped => "stopped".to_owned(),
        ProcessState::Skipped => "not needed".to_owned(),
        ProcessState::Running => match process.port {
            Some(port) if process.label.contains(process.prefix.as_str()) => {
                format!(":{}", port_text(port, process))
            }
            Some(port) => format!("{} :{}", process.prefix, port_text(port, process)),
            None => String::new(),
        },
    }
}

/// Returns a process's port, or its range when it listens on several ("9101-9104": php-cgi
/// of PHP 5.6 and 7.0 runs one process per worker).
///
/// * `port` - the first port.
/// * `process` - the process.
fn port_text(port: pendevo_core::ports::Port, process: &ProcessView) -> String {
    match process.last_port {
        Some(last) if last != port => format!("{port}-{last}"),
        _ => port.to_string(),
    }
}

/// Draws the Logs tab.
///
/// * `ui` - the tab's area, which the log panel fills.
/// * `state` - the UI state with the picked source.
/// * `view` - the project.
/// * `snapshot` - for the data folder.
/// * `core` - for Open file and the terminal window.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let list = sources(view);
    if list.is_empty() {
        let rect = ui.available_rect_before_wrap();
        empty_state::show(ui, rect, |ui| {
            pen::text(ui, "No logs yet", theme.bold(17.0), theme.ink);
            pen::text(
                ui,
                "Start the project to see its output here.",
                theme.body(13.0),
                theme.muted,
            );
        });
        return;
    }
    let Some(source) = current_source(state.project.log_source.as_ref(), view) else {
        return;
    };
    ui.spacing_mut().item_spacing.y = 10.0;
    picker(ui, state, view, &source);
    match &source {
        LogSource::All => {
            let processes = logged(view);
            file_line(ui, state, view, snapshot, core, &processes, None);
            if let Some(hint) = processes.iter().find_map(|process| process.hint.as_ref()) {
                hint_box::show(ui, hint);
            }
            let sources: Vec<log_view::Source<'_>> = processes
                .iter()
                .enumerate()
                .map(|(index, process)| log_view::Source {
                    prefix: process.prefix.as_str(),
                    color_index: index,
                    buffer: &process.logs[0].buffer,
                })
                .collect();
            let key = format!("{}/all", view.name());
            log_view::show(ui, &mut state.project.log_view, &key, &sources);
        }
        LogSource::Process(key) => {
            let Some(process) = view.processes.iter().find(|process| &process.key == key) else {
                return;
            };
            if process.terminal_window.is_some() {
                terminal_view(ui, view, process, core);
                return;
            }
            file_line(ui, state, view, snapshot, core, &[process], Some(process));
            if let Some(hint) = &process.hint {
                hint_box::show(ui, hint);
            }
            let sources = [log_view::Source {
                prefix: process.prefix.as_str(),
                color_index: 0,
                buffer: &process.logs[0].buffer,
            }];
            let key = format!("{}/{}", view.name(), process.key);
            log_view::show(ui, &mut state.project.log_view, &key, &sources);
        }
    }
}

/// Returns the items of the source picker.
///
/// * `view` - the project.
fn picker_items(view: &ProjectView) -> Vec<PickerItem> {
    let mut items = Vec::new();
    let logged = logged(view);
    if logged.len() >= 2 {
        let running = logged
            .iter()
            .filter(|process| process.state == ProcessState::Running)
            .count();
        items.push(PickerItem {
            source: LogSource::All,
            label: "All".to_owned(),
            detail: if running > 0 {
                format!("{running} running")
            } else {
                String::new()
            },
            dot: None,
            failed: false,
        });
    }
    for process in sources(view) {
        let dot = if process.terminal_window.is_some() {
            (theme().ok, DotStyle::Dashed)
        } else {
            row::process_dot(process)
        };
        items.push(PickerItem {
            source: LogSource::Process(process.key.clone()),
            label: process.label.clone(),
            detail: detail(process, view),
            dot: Some(dot),
            failed: process.state.is_failure(),
        });
    }
    items
}

/// Returns the width of a picker button.
///
/// * `ui` - for the fonts.
/// * `item` - the button.
fn item_width(ui: &Ui, item: &PickerItem) -> f32 {
    let theme = theme();
    let label_font = if item.dot.is_some() {
        theme.mono(13.0)
    } else {
        theme.bold(13.0)
    };
    let mut width = 20.0 + text_width(ui, &item.label, label_font);
    if item.dot.is_some() {
        width += 14.0;
    }
    if !item.detail.is_empty() {
        width += 6.0 + text_width(ui, &item.detail, theme.body(11.0));
    }
    width
}

/// Returns the width of a text in a font.
///
/// * `ui` - for the fonts.
/// * `text` - the text.
/// * `font` - the font.
fn text_width(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::BLACK)
        .size()
        .x
}

/// Draws the source picker: at most two lines of buttons, then "+N ▾".
///
/// * `ui` - the tab.
/// * `state` - the UI state; a click picks a source.
/// * `view` - the project.
/// * `current` - the source shown.
fn picker(ui: &mut Ui, state: &mut UiState, view: &ProjectView, current: &LogSource) {
    let mut items = picker_items(view);
    let mut widths: Vec<f32> = items.iter().map(|item| item_width(ui, item)).collect();
    let available = ui.available_width();
    let (mut lines, mut hidden) = place_buttons(&widths, available);
    let failed_hidden = items
        .iter()
        .zip(&lines)
        .any(|(item, line)| line.is_none() && item.failed);
    if failed_hidden {
        // A failed source is never hidden in "+N": move the failed ones to the front.
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|index| !items[*index].failed && items[*index].source != LogSource::All);
        let mut sorted_items = Vec::with_capacity(items.len());
        let mut sorted_widths = Vec::with_capacity(items.len());
        for index in order {
            sorted_widths.push(widths[index]);
            sorted_items.push(std::mem::replace(
                &mut items[index],
                PickerItem {
                    source: LogSource::All,
                    label: String::new(),
                    detail: String::new(),
                    dot: None,
                    failed: false,
                },
            ));
        }
        items = sorted_items;
        widths = sorted_widths;
        (lines, hidden) = place_buttons(&widths, available);
    }
    let used_lines = if lines.contains(&Some(1)) || hidden > 0 {
        2
    } else {
        1
    };
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    let height = used_lines as f32 * BUTTON_HEIGHT + (used_lines - 1) as f32 * LINE_GAP;
    ui.allocate_exact_size(Vec2::new(available, height), Sense::hover());
    let mut cursor = [left, left];
    let mut picked = None;
    for (index, item) in items.iter().enumerate() {
        let Some(line) = lines[index] else {
            continue;
        };
        let y = top + line as f32 * (BUTTON_HEIGHT + LINE_GAP);
        let rect = Rect::from_min_size(
            Pos2::new(cursor[line], y),
            Vec2::new(widths[index], BUTTON_HEIGHT),
        );
        cursor[line] += widths[index] + BUTTON_GAP;
        if picker_button(ui, rect, item, &item.source == current) {
            picked = Some(item.source.clone());
        }
    }
    if hidden > 0 {
        let line = used_lines - 1;
        let y = top + line as f32 * (BUTTON_HEIGHT + LINE_GAP);
        let mut more_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    Pos2::new(cursor[line], y),
                    Vec2::new(80.0, BUTTON_HEIGHT),
                ))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let more = more_ui.add(PenButton::new(format!("+{hidden} ▾")).size(ButtonSize::Small));
        if more.clicked() {
            state.project.more_sources_open = !state.project.more_sources_open;
        }
        let mut open = state.project.more_sources_open;
        Popup::from_response(&more)
            .id(egui::Id::unique(("log-sources-more", view.name())))
            .open_bool(&mut open)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .align(RectAlign::BOTTOM_START)
            .gap(4.0)
            .width(240.0)
            .frame(pen::popup_frame(Margin::same(6)))
            .show(|ui| {
                ui.set_width(226.0);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for (index, item) in items.iter().enumerate() {
                    if lines[index].is_none()
                        && project_menu::menu_item(ui, &item.label, &item.detail, false)
                    {
                        picked = Some(item.source.clone());
                    }
                }
            });
        state.project.more_sources_open = open && picked.is_none();
    }
    if let Some(source) = picked {
        state.project.log_source = Some(source);
    }
}

/// Returns the line (0 or 1) of each button, or `None` for the ones that go into "+N",
/// and how many those are.
///
/// * `widths` - the width of each button.
/// * `available` - the width of a line.
fn place_buttons(widths: &[f32], available: f32) -> (Vec<Option<usize>>, usize) {
    let more_width = 60.0;
    let mut lines = Vec::with_capacity(widths.len());
    let mut line = 0;
    let mut x = 0.0;
    let mut hidden = 0;
    for (index, width) in widths.iter().enumerate() {
        if line < 2 && x > 0.0 && x + width > available {
            line += 1;
            x = 0.0;
        }
        let remaining: f32 = widths[index..].iter().map(|width| width + BUTTON_GAP).sum();
        let rest_fits = x + remaining - BUTTON_GAP <= available;
        let fits = line == 0
            || (line == 1 && (rest_fits || x + width + BUTTON_GAP + more_width <= available));
        if line >= 2 || !fits {
            lines.push(None);
            hidden += 1;
            line = 2;
            continue;
        }
        lines.push(Some(line));
        x += width + BUTTON_GAP;
    }
    (lines, hidden)
}

/// Paints one picker button. Returns whether it was clicked.
///
/// * `ui` - the tab.
/// * `rect` - where it goes.
/// * `item` - the button.
/// * `selected` - whether it is the source shown.
fn picker_button(ui: &mut Ui, rect: Rect, item: &PickerItem, selected: bool) -> bool {
    let theme = theme();
    let id = ui.scope_id().with(("log-source", &item.label));
    let response = ui.interact(rect, id, Sense::click());
    let (fill, border) = if selected {
        (theme.primary_tint, theme.primary)
    } else if response.hovered() {
        (theme.subtle, theme.control)
    } else {
        (theme.surface, theme.control)
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(6),
        fill,
        theme.line_stroke_of(border),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + 10.0;
    if let Some((color, style)) = item.dot {
        pen::paint_dot(
            painter,
            Pos2::new(x + 4.0, rect.center().y),
            8.0,
            color,
            style,
        );
        x += 14.0;
    }
    let label_font = if item.dot.is_some() {
        theme.mono(13.0)
    } else {
        theme.bold(13.0)
    };
    let label = painter.text(
        Pos2::new(x, rect.center().y),
        Align2::LEFT_CENTER,
        &item.label,
        label_font,
        theme.ink,
    );
    if !item.detail.is_empty() {
        painter.text(
            Pos2::new(label.right() + 6.0, rect.center().y + 1.0),
            Align2::LEFT_CENTER,
            &item.detail,
            theme.body(11.0),
            theme.muted,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Returns a path with the data folder written as `<data>`.
///
/// * `path` - the path.
/// * `snapshot` - for the data folder.
fn short_path(path: &std::path::Path, snapshot: &Snapshot) -> String {
    match path.strip_prefix(&snapshot.folders.data) {
        Ok(rest) => format!("<data>\\{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Returns the state word after the file size ("running", "crashed 2 minutes ago").
///
/// * `process` - the process.
fn state_word(process: &ProcessView) -> String {
    match &process.state {
        ProcessState::Running => "running".to_owned(),
        ProcessState::Crashed { reason, .. } if !reason.is_empty() => format!("crashed · {reason}"),
        ProcessState::Crashed { .. } => "crashed".to_owned(),
        ProcessState::Failed { exit_code } => format!("failed · exit {exit_code}"),
        ProcessState::Done { .. } => "done".to_owned(),
        ProcessState::Starting => "starting".to_owned(),
        ProcessState::Stopping => "stopping".to_owned(),
        ProcessState::Waiting { on } => format!("waiting for {on}"),
        ProcessState::Stopped => "stopped".to_owned(),
        ProcessState::Skipped => "not needed".to_owned(),
    }
}

/// Draws the line under the picker: path, size and state, then Follow, Clear, Open file ▾
/// and Show in folder.
///
/// * `ui` - the tab.
/// * `state` - the UI state (Follow, the Open file menu).
/// * `view` - the project.
/// * `snapshot` - for the data folder.
/// * `core` - for the buttons.
/// * `processes` - the processes shown.
/// * `single` - the process when one source is shown.
fn file_line(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
    processes: &[&ProcessView],
    single: Option<&ProcessView>,
) {
    let theme = theme();
    let text = match single {
        Some(process) => {
            let file = &process.logs[0];
            format!(
                "{} · {} · {}",
                short_path(&file.path, snapshot),
                format::file_size(file.size),
                state_word(process)
            )
        }
        None => format!(
            "All processes · merged by time · {}\\",
            short_path(&view.log_folder, snapshot)
        ),
    };
    let page = &mut state.project;
    pen::text_and_buttons(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let folder = PenButton::new("Show in folder").size(ButtonSize::Small);
            if ui.add(folder).clicked() {
                let target = match single {
                    Some(process) => OpenTarget::ShowInFolder(process.logs[0].path.clone()),
                    None => OpenTarget::Folder(view.log_folder.clone()),
                };
                core.send(Command::Open(target));
            }
            if let Some(process) = single {
                let open = ui.add(
                    PenButton::new("Open file ▾")
                        .size(ButtonSize::Small)
                        .selected(page.open_file_menu),
                );
                if open.clicked() {
                    page.open_file_menu = !page.open_file_menu;
                }
                open_file_menu(&open, &mut page.open_file_menu, process, core);
            }
            let clear = PenButton::new("Clear")
                .size(ButtonSize::Small)
                .kind(ButtonKind::Secondary);
            if ui.add(clear).clicked() {
                // Only the view forgets the lines; `pendevo logs` keeps them (roadmap 42.9).
                for process in processes {
                    page.log_view.clear_view(&process.logs[0].buffer);
                }
            }
            ui.add_space(4.0);
            pen::checkbox(
                ui,
                &mut page.log_view.follow,
                egui::RichText::new("Follow")
                    .font(theme.body(12.0))
                    .color(theme.muted),
                true,
            );
            if writes_fast(processes) {
                ui.add_space(4.0);
                pen::colored_chip(ui, HIGH_RATE_CHIP, theme.warn_box, theme.warn_text)
                    .on_hover_text(HIGH_RATE_TIP);
            }
        },
        |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .font(theme.mono(12.0))
                        .color(theme.muted),
                )
                .truncate(),
            );
        },
    );
}

/// The chip of a source that writes more than about 2,000 lines a second (spec: "Rate hint").
const HIGH_RATE_CHIP: &str = "high log rate";

/// The chip's tooltip: what it means and that nothing is throttled.
const HIGH_RATE_TIP: &str = "This log gets more than 2,000 lines a second, so the view may skip \
                             some. The process is not slowed down and the log file keeps every \
                             line.";

/// Returns whether one of the shown processes writes its log too fast to follow.
///
/// * `processes` - the processes shown.
fn writes_fast(processes: &[&ProcessView]) -> bool {
    processes
        .iter()
        .any(|process| lock(&process.logs[0].buffer).high_rate())
}

/// Draws the Open file ▾ menu: every log file of the process and its rotated copies.
///
/// * `button` - the Open file button.
/// * `open` - whether the menu is open.
/// * `process` - the process.
/// * `core` - for opening a file.
fn open_file_menu(
    button: &egui::Response,
    open: &mut bool,
    process: &ProcessView,
    core: &CoreHandle,
) {
    if !*open {
        return;
    }
    let mut picked = None;
    Popup::from_response(button)
        .id(egui::Id::unique(("open-log-file", &process.key)))
        .open_bool(open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(RectAlign::BOTTOM_END)
        .gap(4.0)
        .width(260.0)
        .frame(pen::popup_frame(Margin::same(6)))
        .show(|ui| {
            ui.set_width(246.0);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for file in &process.logs {
                if project_menu::menu_item(ui, &file.label, &format::file_size(file.size), false) {
                    picked = Some(file.path.clone());
                }
                for rotated in &file.rotated {
                    let name = rotated
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if project_menu::menu_item(ui, &name, "older", false) {
                        picked = Some(rotated.clone());
                    }
                }
            }
        });
    if let Some(path) = picked {
        core.send(Command::Open(OpenTarget::InEditor(path)));
        *open = false;
    }
}

/// Draws the note for a process that runs in its own terminal window (1.3g).
///
/// * `ui` - the tab.
/// * `view` - the project.
/// * `process` - the process in the window.
/// * `core` - for the two buttons.
fn terminal_view(ui: &mut Ui, view: &ProjectView, process: &ProcessView, core: &CoreHandle) {
    let theme = theme();
    let Some(window) = &process.terminal_window else {
        return;
    };
    let install = view
        .processes
        .iter()
        .find(|other| other.kind == ProcessKind::Install && !other.logs.is_empty());
    match install {
        Some(install) => {
            let label = install.label.clone();
            pen::spans(
                ui,
                &[
                    ("The install step (", theme.body(12.0), theme.muted),
                    (label.as_str(), theme.mono(12.0), theme.muted),
                    (
                        ") still runs in PenDevo, so its log is here.",
                        theme.body(12.0),
                        theme.muted,
                    ),
                ],
            );
        }
        None => {
            pen::text(
                ui,
                "PenDevo keeps no log of this process.",
                theme.body(12.0),
                theme.muted,
            );
        }
    }
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    empty_state::show(ui, rect, |ui| {
        egui::Frame::new()
            .fill(theme.surface)
            .stroke(theme.line_stroke())
            .corner_radius(CornerRadius::same(theme.radius_card))
            .inner_margin(Margin::symmetric(24, 20))
            .show(ui, |ui| {
                ui.set_width(440.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    pen::text(ui, "Running in its own terminal window", theme.bold(17.0), theme.ink);
                    let mut facts = vec![
                        window.shell.clone(),
                        format!("PID {}", window.shell_pid),
                    ];
                    if let Some(port) = process.port {
                        let answering = if process.state == ProcessState::Running { " answering" } else { "" };
                        facts.push(format!(":{port}{answering}"));
                    }
                    let window_title = format!("\"{}\"", window.title);
                    let after = format!(
                        " · {}. Its output stays in that window; PenDevo keeps no log of it. Closing the window stops the app.",
                        facts.join(" · ")
                    );
                    pen::spans(
                        ui,
                        &[
                            ("Window ", theme.body(12.0), theme.muted),
                            (window_title.as_str(), theme.bold(12.0), theme.ink),
                            (after.as_str(), theme.body(12.0), theme.muted),
                        ],
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui.add(PenButton::primary("Bring window to front")).clicked() {
                            core.send(Command::BringWindowToFront {
                                project: view.project.name.clone(),
                                process: process.key.clone(),
                            });
                        }
                        if ui.add(PenButton::new("Show logs here instead")).clicked() {
                            let mut project = view.project.clone();
                            project.behaviour.run_in = RunIn::Logs;
                            core.send(Command::SaveProject(pendevo_core::api::Save::new(
                project,
                Some(view.project.clone()),
            )));
                        }
                    });
                });
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dev::fixtures;

    #[test]
    fn a_failed_source_is_picked_first() {
        let snapshot = fixtures::snapshot("1.3d");
        let shop_next = snapshot
            .projects
            .iter()
            .find(|project| project.name() == "shop-next")
            .expect("fixture");
        assert_eq!(
            current_source(None, shop_next),
            Some(LogSource::Process("app".to_owned()))
        );
        let shop_api = snapshot
            .projects
            .iter()
            .find(|project| project.name() == "shop-api")
            .expect("fixture");
        assert_eq!(current_source(None, shop_api), Some(LogSource::All));
    }

    #[test]
    fn php_cgi_with_one_process_per_worker_shows_its_port_range() {
        let snapshot = fixtures::snapshot("1.3d");
        let shop_api = snapshot
            .projects
            .iter()
            .find(|project| project.name() == "shop-api")
            .expect("fixture");
        let mut php_cgi = shop_api
            .processes
            .iter()
            .find(|process| process.key == "php-cgi")
            .expect("fixture")
            .clone();
        php_cgi.state = ProcessState::Running;
        let first = php_cgi.port.expect("fixture");
        assert_eq!(detail(&php_cgi, shop_api), format!(":{first}"));
        php_cgi.last_port = Some(pendevo_core::ports::Port(first.0 + 3));
        assert_eq!(
            detail(&php_cgi, shop_api),
            format!(":{first}-{}", first.0 + 3)
        );
    }
}
