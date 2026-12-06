// 4.1, 4.1f, 4.1g, 4.1h, 4.1i: the General tab of Settings, with its Updates group.

//! The General tab of the Settings page (spec: 4.1): group General, group Editor and logs with
//! its links, and group Updates with a newer release.

use eframe::egui::{self, Align, CornerRadius, Layout, Margin, Pos2, Sense, Ui, Vec2};
use pendevo_core::api::{Command, CoreHandle, OpenTarget, Snapshot, TaskKind, TaskState};
use pendevo_core::settings::{CloseAction, Settings, TerminalChoice};

use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

use super::form::Form;
use super::layout::{
    FIELD_HEIGHT, FIELD_WIDTH, group, row_without_label, rows, setting_row, status_row, text_field,
};

/// The choices of When the window is closed, in the order of [`CloseAction`].
const CLOSE_ACTIONS: [(CloseAction, &str); 3] = [
    (CloseAction::Ask, "Ask each time"),
    (CloseAction::KeepInTray, "Keep running in the tray"),
    (CloseAction::Quit, "Stop everything and quit"),
];

/// The choices of Terminal, in the order of [`TerminalChoice`].
const TERMINALS: [(TerminalChoice, &str); 4] = [
    (TerminalChoice::Auto, "Auto (pwsh 7 → PowerShell → cmd)"),
    (TerminalChoice::Pwsh, "PowerShell 7 (pwsh)"),
    (TerminalChoice::WindowsPowershell, "Windows PowerShell"),
    (TerminalChoice::Cmd, "cmd"),
];

/// Draws General (4.1): group General (folders, restart, closing, terminal), group Editor and
/// logs with the links to PenDevo's log, diagnostics and Clean up orphans, and group Updates
/// (4.1f to 4.1i).
///
/// * `ui` - the tab.
/// * `form` - the draft.
/// * `snapshot` - the folders and what Auto found.
/// * `core` - for the links.
/// * `links` - what the links under Editor and logs change.
pub(super) fn general_tab(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    links: Links,
) {
    group(ui, "General", |ui| {
        general_group(ui, form, snapshot);
    });
    group(ui, "Editor and logs", |ui| {
        editor_and_logs_group(ui, form, snapshot, core, links.orphans);
    });
    let response = group(ui, "Updates", |ui| {
        updates_group(ui, form, snapshot, core, links.cancelling, links.update);
    });
    if links.reveal_updates {
        response.scroll_to_me(Some(Align::Min));
    }
}

/// Draws the rows of group General: the data and projects folders with the folder warnings,
/// Restart projects, When the window is closed and Terminal.
///
/// * `ui` - the group.
/// * `form` - the draft.
/// * `snapshot` - the folders and what Auto found.
fn general_group(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let theme = theme();
    rows(ui, |ui| {
        let data = snapshot.folders.data.display().to_string();
        setting_row(ui, "Data folder", &[], |ui| {
            form::fixed_value(ui, &data, FIELD_WIDTH);
        });
        let projects_hint = [
            ("Default: next to ", false),
            ("pendevo.exe", true),
            (
                ", created on first start if missing. Moving the data folder comes with a later version; a new projects folder applies to new projects.",
                false,
            ),
        ];
        let projects_folder = &mut form.projects_folder;
        setting_row(ui, "Projects folder", &projects_hint, |ui| {
            text_field(ui, "Projects folder", projects_folder, FIELD_WIDTH, true);
        });
        for warning in &snapshot.folders.warnings {
            row_without_label(ui, |ui| {
                pen::wrapped(ui, warning.as_str(), theme.body(12.0), theme.warn_text);
            });
        }
        let settings = &mut form.settings;
        let mut restart = settings.restart_running_projects;
        row_without_label(ui, |ui| {
            pen::checkbox(
                ui,
                &mut restart,
                egui::RichText::new("Restart projects that were running when PenDevo closed")
                    .font(theme.body(13.0))
                    .color(theme.ink),
                true,
            );
        });
        settings.restart_running_projects = restart;
        close_action_row(ui, settings);
        terminal_row(ui, settings, snapshot);
    });
}

/// Draws the When the window is closed row.
///
/// * `ui` - the group.
/// * `settings` - the draft's settings; a pick changes the close action.
fn close_action_row(ui: &mut Ui, settings: &mut Settings) {
    let mut close_action = CLOSE_ACTIONS
        .iter()
        .position(|(choice, _)| *choice == settings.close_action)
        .unwrap_or(0);
    let tray_hint = [(
        "In the tray, projects and services keep running; click the tray icon to open PenDevo, or right-click it to quit.",
        false,
    )];
    setting_row(ui, "When the window is closed", &tray_hint, |ui| {
        let choices: Vec<String> = CLOSE_ACTIONS
            .iter()
            .map(|(_, name)| (*name).to_owned())
            .collect();
        form::select(
            ui,
            "When the window is closed",
            &mut close_action,
            &choices,
            FIELD_WIDTH,
        );
    });
    settings.close_action = CLOSE_ACTIONS[close_action].0;
}

/// Draws the Terminal row, with what Auto found beside it.
///
/// * `ui` - the group.
/// * `settings` - the draft's settings; a pick changes the terminal.
/// * `snapshot` - what Auto found.
fn terminal_row(ui: &mut Ui, settings: &mut Settings, snapshot: &Snapshot) {
    let mut terminal = TERMINALS
        .iter()
        .position(|(choice, _)| *choice == settings.terminal)
        .unwrap_or(0);
    let auto = format!(
        "Used by Open terminal here. Auto found {}.",
        if snapshot.auto_terminal.is_empty() {
            "nothing yet"
        } else {
            snapshot.auto_terminal.as_str()
        }
    );
    setting_row(ui, "Terminal", &[(auto.as_str(), false)], |ui| {
        let choices: Vec<String> = TERMINALS
            .iter()
            .map(|(_, name)| (*name).to_owned())
            .collect();
        form::select(ui, "Terminal", &mut terminal, &choices, FIELD_WIDTH);
    });
    settings.terminal = TERMINALS[terminal].0;
}

/// Draws the rows of group Editor and logs, and the links under them.
///
/// * `ui` - the group.
/// * `form` - the draft.
/// * `snapshot` - the data folder.
/// * `core` - for the links.
/// * `orphans` - set when Clean up orphans was clicked.
fn editor_and_logs_group(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    orphans: &mut bool,
) {
    rows(ui, |ui| {
        let editor = &mut form.editor;
        let editor_hint = [(
            "Opens project folders (Open in editor) and log files; leave it empty to use Windows defaults.",
            false,
        )];
        setting_row(ui, "Editor for code and logs", &editor_hint, |ui| {
            text_field(ui, "Editor for code and logs", editor, FIELD_WIDTH, false);
        });
        let size = &mut form.max_log_size;
        let size_hint = [(
            "A log over the limit is rotated while it runs (two old files kept).",
            false,
        )];
        setting_row(ui, "Max size of one log file (MB)", &size_hint, |ui| {
            text_field(ui, "Max size of one log file", size, 90.0, false);
        });
    });
    ui.add_space(10.0);
    links_row(ui, snapshot, core, orphans);
}

/// What the links of General and its Updates group change in the UI state.
pub(super) struct Links<'a> {
    /// Set when Clean up orphans was clicked; the caller opens the dialog.
    pub(super) orphans: &'a mut bool,
    /// The tasks whose Cancel was clicked, for the running Check for updates.
    pub(super) cancelling: &'a mut Cancelling,
    /// Set to the version when Update and restart was clicked; the caller opens the dialog.
    pub(super) update: &'a mut Option<String>,
    /// Scroll to the Updates group (the sidebar's Update available was clicked).
    pub(super) reveal_updates: bool,
}

/// Draws the links under Editor and logs.
///
/// * `ui` - the group.
/// * `snapshot` - the data folder.
/// * `core` - for the links.
/// * `orphans` - set when Clean up orphans was clicked.
fn links_row(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, orphans: &mut bool) {
    let theme = theme();
    let paths = snapshot.folders.paths();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if pen::link(ui, "Open PenDevo log", 12.0).clicked() {
            core.send(Command::Open(OpenTarget::InEditor(paths.app_log())));
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Show logs folder", 12.0).clicked() {
            core.send(Command::Open(OpenTarget::Folder(paths.logs())));
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Copy diagnostics", 12.0).clicked() {
            let native = ui
                .ctx()
                .input(|input| input.viewport().native_pixels_per_point);
            let scaling_percent = native.map(crate::ui::format::percent);
            core.send(Command::CopyDiagnostics { scaling_percent });
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Clean up orphans", 12.0).clicked() {
            core.send(Command::FindOrphans);
            *orphans = true;
        }
    });
}

/// Draws the Updates group (4.1f to 4.1i): the installed version with Check for updates and
/// what the last check found, the daily check switch, and a newer release with its notes,
/// Update and restart and Skip this version.
///
/// * `ui` - the group.
/// * `form` - the draft, for the daily check switch.
/// * `snapshot` - the update check's results and the running tasks.
/// * `core` - for Check for updates, Skip this version and the release page.
/// * `cancelling` - the tasks whose Cancel was clicked.
/// * `update` - set to the version when Update and restart was clicked.
fn updates_group(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    cancelling: &mut Cancelling,
    update: &mut Option<String>,
) {
    let theme = theme();
    let view = &snapshot.update;
    let checking = snapshot
        .tasks
        .iter()
        .find(|task| task.state == TaskState::Running && task.kind == TaskKind::CheckForUpdates);
    rows(ui, |ui| {
        status_row(
            ui,
            "Installed version",
            |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                pen::text(
                    ui,
                    format!("PenDevo {}", view.current),
                    theme.body(13.0),
                    theme.ink,
                );
                let button = PenButton::new("Check for updates").enabled(checking.is_none());
                if ui.add(button).clicked() {
                    core.send(Command::CheckForUpdates);
                }
            },
            |ui| match checking {
                Some(task) => {
                    let size = Vec2::new(ui.available_width(), FIELD_HEIGHT);
                    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        pen::spinner(ui, 12.0, theme.muted);
                        pen::text(ui, "Checking for updates…", theme.body(12.0), theme.muted);
                        cancel::link(ui, cancelling, core, task.id, 12.0);
                    });
                }
                None => {
                    let (text, colour) = update_status(view);
                    centred_text(ui, &text, colour);
                }
            },
        );
        let mut daily = form.settings.check_for_updates_daily;
        row_without_label(ui, |ui| {
            pen::checkbox(
                ui,
                &mut daily,
                egui::RichText::new("Check for updates once a day")
                    .font(theme.body(13.0))
                    .color(theme.ink),
                true,
            );
            pen::text(
                ui,
                "   Nothing is downloaded until you click Update and restart.",
                theme.body(12.0),
                theme.muted,
            );
        });
        form.settings.check_for_updates_daily = daily;
    });
    if let Some(release) = &view.available {
        ui.add_space(12.0);
        release_box(ui, release, core, update);
    }
}

/// Returns the line beside Check for updates when no check runs: what the last check found,
/// and its colour.
///
/// * `view` - the update check's results.
fn update_status(view: &pendevo_core::api::UpdateView) -> (String, egui::Color32) {
    let theme = theme();
    if let Some(error) = &view.error {
        return (
            format!("Cannot check for updates: {error}"),
            theme.error_text,
        );
    }
    let Some(checked) = view.last_check_ms else {
        return ("Not checked yet.".to_owned(), theme.muted);
    };
    let when = format::day_and_time(checked, format::now_ms());
    match &view.available {
        Some(release) => (
            format!("Checked {when}: PenDevo {} is available.", release.version),
            theme.muted,
        ),
        None => (
            format!("Checked {when}: this is the newest version."),
            theme.muted,
        ),
    }
}

/// Draws grey or red 12 pt text that wraps, centred on a field's height when it takes one line.
///
/// * `ui` - the right column of a status row.
/// * `text` - the text.
/// * `colour` - its colour.
fn centred_text(ui: &mut Ui, text: &str, colour: egui::Color32) {
    let theme = theme();
    let width = ui.available_width();
    let galley =
        ui.fonts_mut(|fonts| fonts.layout(text.to_owned(), theme.body(12.0), colour, width));
    let top = ((FIELD_HEIGHT - galley.size().y) / 2.0).max(0.0);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(width, galley.size().y + top * 2.0),
        Sense::hover(),
    );
    ui.painter()
        .galley(Pos2::new(rect.left(), rect.top() + top), galley, colour);
}

/// Draws the newer release in a blue box (4.1f): its version, date and size, the release
/// notes, Update and restart, Skip this version and the release page.
///
/// * `ui` - the group.
/// * `release` - the newer release.
/// * `core` - for Skip this version and the release page.
/// * `update` - set to the version when Update and restart was clicked.
fn release_box(
    ui: &mut Ui,
    release: &pendevo_core::update::check::AvailableUpdate,
    core: &CoreHandle,
    update: &mut Option<String>,
) {
    let theme = theme();
    egui::Frame::new()
        .fill(theme.primary_tint)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 12,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut details = Vec::new();
            if !release.published.is_empty() {
                details.push(format!(
                    "Published {}",
                    format::release_date(&release.published)
                ));
            }
            details.push(format::file_size(release.manifest.size));
            pen::text_and_buttons(
                ui,
                |ui| {
                    pen::text(ui, details.join(" · "), theme.body(12.0), theme.muted);
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    pen::text(
                        ui,
                        egui_phosphor::regular::ARROW_CIRCLE_UP,
                        theme.body(18.0),
                        theme.primary,
                    );
                    pen::text(
                        ui,
                        format!("PenDevo {} is available", release.version),
                        theme.bold(14.0),
                        theme.ink,
                    );
                },
            );
            ui.add_space(10.0);
            crate::ui::widgets::release_notes::show(ui, &release.notes, 150.0);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(PenButton::primary("Update and restart")).clicked() {
                    *update = Some(release.version.clone());
                }
                if ui.add(PenButton::new("Skip this version")).clicked() {
                    core.send(Command::SkipUpdate(release.version.clone()));
                }
                ui.add_space(8.0);
                if pen::link(ui, "Release page", 13.0).clicked() {
                    core.send(Command::Open(OpenTarget::Url(release.page.clone())));
                }
            });
        });
}
