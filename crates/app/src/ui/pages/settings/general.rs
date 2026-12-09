// 4.1, 4.1f, 4.1g, 4.1h, 4.1i, 4.1l, 4.1w (a preview variant): the General tab of Settings, with
// its folder warnings and its Parked folders and Updates groups.

//! The General tab of the Settings page (spec: 4.1): group General, group Parked folders
//! (design updates BC), group Editor and logs with its links, and group Updates with a newer
//! release.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, CornerRadius, Layout, Margin, Pos2, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, OpenTarget, Snapshot, TaskKind, TaskState, park_refusal,
};
use pendevo_core::settings::{CloseAction, Settings, TerminalChoice};
use pendevo_core::single_instance::same_folder;

use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, ButtonSize, PenButton};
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
    group(ui, "Parked folders", |ui| {
        parked_group(ui, form, snapshot, links.parked_error);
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
    /// Why the folder picked with Add folder cannot be parked, shown under the list.
    pub(super) parked_error: &'a mut Option<String>,
}

/// Draws the Parked folders group (4.1l): the intro, a box with one row per parked folder
/// (the projects folder first, with its checkbox) and the notes of its subfolders, then Add
/// folder. The checkbox, Add folder and Remove change the draft like any other field.
///
/// * `ui` - the group.
/// * `form` - the draft.
/// * `snapshot` - the saved parked folders, the projects and the skipped subfolders.
/// * `error` - why the last folder picked cannot be parked.
fn parked_group(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, error: &mut Option<String>) {
    let theme = theme();
    dialogs::paragraph(
        ui,
        &[
            (
                "Every subfolder of a parked folder is a project named after the folder, so a folder you make or clone there shows up in Projects by itself. Nothing starts and no database is made. Subfolders whose name starts with ",
                Part::Plain,
            ),
            ("_", Part::Code),
            (" or ", Part::Plain),
            (".", Part::Code),
            (" are skipped.", Part::Plain),
        ],
        12.0,
        theme.muted,
        theme.muted,
    );
    ui.add_space(10.0);
    let projects_folder = PathBuf::from(form.projects_folder.trim());
    let mut remove: Option<usize> = None;
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, theme.line))
        .corner_radius(CornerRadius::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut park = form.settings.park_projects_folder;
            parked_row(
                ui,
                snapshot,
                &projects_folder,
                ParkedRow::Projects(&mut park),
            );
            form.settings.park_projects_folder = park;
            for (index, folder) in form.settings.parked_folders.iter().enumerate() {
                if same_folder(folder, &projects_folder) {
                    continue;
                }
                divider(ui);
                let mut clicked = false;
                parked_row(ui, snapshot, folder, ParkedRow::Other(&mut clicked));
                if clicked {
                    remove = Some(index);
                }
            }
        });
    if let Some(index) = remove {
        form.settings.parked_folders.remove(index);
        *error = None;
    }
    if let Some(message) = error.as_deref() {
        ui.add_space(6.0);
        pen::wrapped(ui, message, theme.body(12.0), theme.error_text);
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if ui.add(PenButton::new("+ Add folder")).clicked() {
            let picked = rfd::FileDialog::new()
                .set_directory(&projects_folder)
                .pick_folder();
            if let Some(folder) = picked {
                *error = add_parked_folder(form, snapshot, &projects_folder, folder);
            }
        }
        pen::text(
            ui,
            "Removing a folder keeps the projects found in it.",
            theme.body(12.0),
            theme.muted,
        );
    });
}

/// Adds a picked folder to the draft's parked folders, unless `pendevo park` would refuse
/// it or it is in the list already.
///
/// * `form` - the draft.
/// * `snapshot` - the projects and PenDevo's folders.
/// * `projects_folder` - the projects folder of the draft.
/// * `folder` - the picked folder.
///
/// Returns why the folder was not added, or `None` when it was.
fn add_parked_folder(
    form: &mut Form,
    snapshot: &Snapshot,
    projects_folder: &Path,
    folder: PathBuf,
) -> Option<String> {
    if let Some(refusal) = park_refusal(snapshot, &folder) {
        return Some(refusal);
    }
    if same_folder(&folder, projects_folder) {
        if form.settings.park_projects_folder {
            return Some(format!("{} is in the list already.", folder.display()));
        }
        form.settings.park_projects_folder = true;
        return None;
    }
    let listed = form
        .settings
        .parked_folders
        .iter()
        .any(|parked| same_folder(parked, &folder));
    if listed {
        return Some(format!("{} is in the list already.", folder.display()));
    }
    form.settings.parked_folders.push(folder);
    None
}

/// Which row of the parked folders list is drawn, and what it can change.
enum ParkedRow<'a> {
    /// The projects folder, with its checkbox.
    Projects(&'a mut bool),
    /// Another folder; set when its Remove was clicked.
    Other(&'a mut bool),
}

/// The space the checkbox takes, kept on the other rows (with the gap after it) so the paths
/// line up.
const CHECKBOX_WIDTH: f32 = 22.0;

/// Draws one parked folder: the checkbox (projects folder only), the folder icon, the path,
/// the Projects folder tag, how many projects it gives and Remove; then the notes of its
/// subfolders.
///
/// * `ui` - the list box.
/// * `snapshot` - the saved parked folders, the projects and the skipped subfolders.
/// * `folder` - the parked folder.
/// * `row` - which row, and what it changes.
fn parked_row(ui: &mut Ui, snapshot: &Snapshot, folder: &Path, row: ParkedRow<'_>) {
    let theme = theme();
    let (park, remove) = match row {
        ParkedRow::Projects(park) => (Some(park), None),
        ParkedRow::Other(remove) => (None, Some(remove)),
    };
    let parked = park.as_deref().copied().unwrap_or(true);
    let is_projects = park.is_some();
    let saved = snapshot
        .parked
        .folders
        .iter()
        .any(|known| same_folder(known, folder));
    egui::Frame::new()
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
            let height = 24.0;
            let path_left = ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    match park {
                        Some(park) => {
                            pen::checkbox(ui, park, "", true)
                                .on_hover_text("Park the projects folder");
                        }
                        None => ui.add_space(CHECKBOX_WIDTH + 10.0),
                    }
                    pen::text(ui, icon::FOLDER, theme.body(16.0), theme.muted);
                    let path_left = ui.cursor().left();
                    let ink = if parked { theme.ink } else { theme.disabled };
                    pen::text(ui, folder.display().to_string(), theme.mono(13.0), ink);
                    if is_projects {
                        projects_folder_tag(ui, parked);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if let Some(remove) = remove {
                            let button = PenButton::new("Remove").size(ButtonSize::Tiny);
                            if ui.add(button).clicked() {
                                *remove = true;
                            }
                        }
                        let count = if !parked {
                            "Not parked".to_owned()
                        } else if saved {
                            projects_word(projects_in(snapshot, folder))
                        } else {
                            String::new()
                        };
                        pen::text(ui, count, theme.body(12.0), theme.muted);
                    });
                    path_left
                },
            );
            let indent = path_left.inner - ui.cursor().left();
            if parked && saved {
                for (name, reason) in subfolder_notes(snapshot, folder) {
                    note_row(ui, indent, &name, &reason);
                }
            }
        });
}

/// Draws the grey Projects folder tag after the projects folder's path.
///
/// * `ui` - the row.
/// * `parked` - whether the projects folder is parked; the tag is greyed when not.
fn projects_folder_tag(ui: &mut Ui, parked: bool) {
    let theme = theme();
    let ink = if parked { theme.ink2 } else { theme.disabled };
    let galley = ui
        .painter()
        .layout_no_wrap("Projects folder".to_owned(), theme.body(11.0), ink);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x + 12.0, 18.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), theme.chip);
    ui.painter().galley(
        Pos2::new(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
}

/// What a note under a parked folder says.
enum NoteText {
    /// A skipped subfolder: the core's reason as it is.
    Skipped(String),
    /// A subfolder registered with a number: "Named api-2: api is used by " and who has it,
    /// with whether that is a path.
    Named(String, String, bool),
}

/// Returns the notes under a parked folder: its numbered projects and its skipped
/// subfolders, by subfolder name.
///
/// * `snapshot` - the projects and the skipped subfolders.
/// * `folder` - the parked folder.
fn subfolder_notes(snapshot: &Snapshot, folder: &Path) -> Vec<(String, NoteText)> {
    let name_of = |path: &Path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut notes = Vec::new();
    for view in &snapshot.projects {
        let in_folder = view
            .project
            .folder
            .parent()
            .is_some_and(|parent| same_folder(parent, folder));
        let named = view
            .project
            .parked
            .as_ref()
            .and_then(|origin| origin.named.as_ref());
        if let (true, Some(named)) = (in_folder, named) {
            let text = format!("Named {}: {} is used by ", view.name(), named.taken);
            // A taken name is held by a project folder; a taken domain by a project's name.
            let path = !named.taken.contains('.');
            notes.push((
                name_of(&view.project.folder),
                NoteText::Named(text, named.by.clone(), path),
            ));
        }
    }
    for skipped in &snapshot.parked.skipped {
        let in_folder = skipped
            .folder
            .parent()
            .is_some_and(|parent| same_folder(parent, folder));
        if in_folder {
            notes.push((
                name_of(&skipped.folder),
                NoteText::Skipped(skipped.reason.clone()),
            ));
        }
    }
    notes
}

/// Draws one note under a parked folder: the subfolder's name in mono, then the text, which
/// wraps.
///
/// * `ui` - the folder's rows.
/// * `indent` - how far the path is from the row's left edge.
/// * `name` - the subfolder's name.
/// * `note` - what the note says.
fn note_row(ui: &mut Ui, indent: f32, name: &str, note: &NoteText) {
    let theme = theme();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(indent - 8.0);
        pen::text(ui, name, theme.mono(12.0), theme.ink2);
        match note {
            NoteText::Skipped(reason) => {
                pen::wrapped(ui, reason.as_str(), theme.body(12.0), theme.muted);
            }
            NoteText::Named(text, by, path) => {
                let by_part = if *path { Part::Code } else { Part::Plain };
                dialogs::paragraph(
                    ui,
                    &[(text.as_str(), Part::Plain), (by.as_str(), by_part)],
                    12.0,
                    theme.muted,
                    theme.muted,
                );
            }
        }
    });
}

/// Draws a 1-point line across the list box between two folders.
///
/// * `ui` - the list box.
fn divider(ui: &mut Ui) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.divider);
}

/// Returns how many projects a parked folder gives: the projects whose folder is one of its
/// direct subfolders.
///
/// * `snapshot` - the projects and the parked folders.
/// * `folder` - the parked folder.
fn projects_in(snapshot: &Snapshot, folder: &Path) -> usize {
    snapshot
        .projects
        .iter()
        .filter(|view| {
            snapshot
                .parked
                .holder_of(&view.project.folder)
                .is_some_and(|holder| same_folder(holder, folder))
        })
        .count()
}

/// Returns "8 projects", "1 project" or "No projects yet".
///
/// * `count` - how many.
fn projects_word(count: usize) -> String {
    match count {
        0 => "No projects yet".to_owned(),
        1 => "1 project".to_owned(),
        count => format!("{count} projects"),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a snapshot with PenDevo in D:\PenDevo and one project in its projects folder.
    fn snapshot() -> Snapshot {
        crate::dev::fixtures::snapshot("4.1")
    }

    #[test]
    fn add_folder_refuses_what_park_refuses_and_a_folder_listed_already() {
        let snapshot = snapshot();
        let mut form = Form::from_settings(&snapshot.settings, &snapshot);
        let www = PathBuf::from(r"D:\PenDevo\www");

        let drive = add_parked_folder(&mut form, &snapshot, &www, PathBuf::from(r"E:\"));
        assert!(drive.unwrap().contains("whole drive"));
        let own = add_parked_folder(&mut form, &snapshot, &www, PathBuf::from(r"D:\PenDevo"));
        assert!(own.unwrap().contains("own folder"));
        let inside = PathBuf::from(r"D:\PenDevo\www\joomla-demo\sites");
        let project = add_parked_folder(&mut form, &snapshot, &www, inside);
        assert!(project.unwrap().contains("joomla-demo"));
        assert!(form.settings.parked_folders.is_empty());

        let clients = PathBuf::from(r"E:\work\clients");
        assert_eq!(
            add_parked_folder(&mut form, &snapshot, &www, clients.clone()),
            None
        );
        assert_eq!(form.settings.parked_folders, vec![clients]);
        let again = add_parked_folder(
            &mut form,
            &snapshot,
            &www,
            PathBuf::from(r"E:\work\clients"),
        );
        assert!(again.unwrap().contains("in the list already"));
        let listed = add_parked_folder(&mut form, &snapshot, &www, www.clone());
        assert!(listed.unwrap().contains("in the list already"));

        // The projects folder turned off is turned on again, not added twice.
        form.settings.park_projects_folder = false;
        assert_eq!(
            add_parked_folder(&mut form, &snapshot, &www, www.clone()),
            None
        );
        assert!(form.settings.park_projects_folder);
        assert_eq!(form.settings.parked_folders.len(), 1);
    }
}
