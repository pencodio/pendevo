// 1.3: the PHP tab of the project page.

//! The PHP tab (spec: Project settings → PHP and Xdebug per project): the Xdebug switch, the
//! table of PHP settings with the defaults from Settings, the "Kept in step for you" note and
//! the php.override.ini button.

use eframe::egui::{self, Align2, CornerRadius, Margin, Pos2, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, OpenTarget, PeclOffer, PhpExtension, ProjectView, Snapshot, Task,
    TaskKind, TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::project::{PhpOverrides, ProjectId, Runtime};
use pendevo_core::settings::{PhpSettings, WebServerKind};

use crate::app::UiState;
use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// Address of the PhpStorm guide that PhpStorm help opens.
const PHPSTORM_HELP: &str = "https://www.jetbrains.com/help/phpstorm/configuring-xdebug.html";

/// The `launch.json` that Copy VS Code launch.json copies.
const VS_CODE_LAUNCH: &str = r#"{
  "version": "0.2.0",
  "configurations": [
    {
      "name": "Listen for Xdebug",
      "type": "php",
      "request": "launch",
      "port": 9003
    }
  ]
}
"#;

/// Column widths of the settings table: setting, value, default (the rest), status.
const SETTING_WIDTH: f32 = 160.0;
const VALUE_WIDTH: f32 = 170.0;
const STATUS_WIDTH: f32 = 120.0;
const GAP: f32 = 12.0;

/// Returns how many PHP settings the project sets to something other than the default.
///
/// * `php` - the project's PHP settings.
pub fn overrides_set(php: &PhpOverrides) -> usize {
    [
        php.memory_limit.is_some(),
        php.upload_max_filesize.is_some(),
        php.max_execution_time.is_some(),
        php.max_input_vars.is_some(),
        php.display_errors.is_some(),
        php.date_timezone.is_some(),
    ]
    .iter()
    .filter(|set| **set)
    .count()
        + php.extensions.len()
}

/// The PHP settings the table edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Setting {
    MemoryLimit,
    UploadMaxFilesize,
    MaxExecutionTime,
    MaxInputVars,
    DisplayErrors,
    DateTimezone,
}

impl Setting {
    /// Returns the ini name shown in the first column.
    fn name(self) -> &'static str {
        match self {
            Setting::MemoryLimit => "memory_limit",
            Setting::UploadMaxFilesize => "upload_max_filesize",
            Setting::MaxExecutionTime => "max_execution_time",
            Setting::MaxInputVars => "max_input_vars",
            Setting::DisplayErrors => "display_errors",
            Setting::DateTimezone => "date.timezone",
        }
    }

    /// Returns the project's value, or `None` when it follows the default.
    ///
    /// * `php` - the project's PHP settings.
    fn value(self, php: &PhpOverrides) -> Option<String> {
        match self {
            Setting::MemoryLimit => php.memory_limit.clone(),
            Setting::UploadMaxFilesize => php.upload_max_filesize.clone(),
            Setting::MaxExecutionTime => php.max_execution_time.map(|value| value.to_string()),
            Setting::MaxInputVars => php.max_input_vars.map(|value| value.to_string()),
            Setting::DisplayErrors => php.display_errors.map(|value| on_off(value).to_owned()),
            Setting::DateTimezone => php.date_timezone.clone(),
        }
    }

    /// Returns the default from Settings → PHP defaults, as it is typed in the field.
    ///
    /// * `defaults` - the app's PHP defaults.
    fn default_value(self, defaults: &PhpSettings) -> String {
        match self {
            Setting::MemoryLimit => defaults.memory_limit.clone(),
            Setting::UploadMaxFilesize => defaults.upload_max_filesize.clone(),
            Setting::MaxExecutionTime => defaults.max_execution_time.to_string(),
            Setting::MaxInputVars => defaults.max_input_vars.to_string(),
            Setting::DisplayErrors => on_off(defaults.display_errors).to_owned(),
            Setting::DateTimezone => defaults.date_timezone.clone(),
        }
    }

    /// Returns the default as the Default column shows it ("300 s").
    ///
    /// * `defaults` - the app's PHP defaults.
    fn default_label(self, defaults: &PhpSettings) -> String {
        match self {
            Setting::MaxExecutionTime => format!("{} s", defaults.max_execution_time),
            _ => self.default_value(defaults),
        }
    }

    /// Stores a typed value. An empty value or the default follows Settings again; a
    /// number that does not parse leaves the project unchanged.
    ///
    /// * `php` - the project's PHP settings.
    /// * `text` - what the user typed.
    /// * `defaults` - the app's PHP defaults.
    fn store(self, php: &mut PhpOverrides, text: &str, defaults: &PhpSettings) {
        let text = text.trim();
        let follows_default = text.is_empty() || text == self.default_value(defaults);
        match self {
            Setting::MemoryLimit => {
                php.memory_limit = (!follows_default).then(|| text.to_owned());
            }
            Setting::UploadMaxFilesize => {
                php.upload_max_filesize = (!follows_default).then(|| text.to_owned());
            }
            Setting::DateTimezone => {
                php.date_timezone = (!follows_default).then(|| text.to_owned());
            }
            Setting::MaxExecutionTime => {
                if follows_default {
                    php.max_execution_time = None;
                } else if let Ok(value) = text.parse() {
                    php.max_execution_time = Some(value);
                }
            }
            Setting::MaxInputVars => {
                if follows_default {
                    php.max_input_vars = None;
                } else if let Ok(value) = text.parse() {
                    php.max_input_vars = Some(value);
                }
            }
            Setting::DisplayErrors => {
                php.display_errors = if follows_default {
                    None
                } else {
                    Some(text == "On")
                };
            }
        }
    }
}

/// Returns "On" or "Off".
///
/// * `on` - the switch.
fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

/// Draws the PHP tab.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `snapshot` - for the defaults and the data folder.
/// * `core` - for Xdebug and the override file.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let Runtime::Php(runtime) = &view.project.runtime else {
        form::title(ui, "PHP", "This project does not run PHP.");
        return;
    };
    // The PHP build of the draft, so a PHP version picked in the Runtime tab shows here
    // (title and extensions) before it is saved.
    let draft_php = match state.project.draft.as_ref().map(|draft| &draft.runtime) {
        Some(Runtime::Php(draft_runtime)) => draft_runtime.php.clone(),
        _ => runtime.php.clone(),
    };
    let defaults = &snapshot.settings.php;
    form::title(
        ui,
        "PHP",
        &format!(
            "PHP {} (NTS) · empty or default values follow Settings → New projects",
            format::short_version(&draft_php, 2)
        ),
    );
    xdebug_box(ui, view, snapshot, core);
    settings_table(ui, state, defaults);
    if let Some(draft) = &state.project.draft {
        kept_in_step(ui, draft, defaults);
    }
    extensions_card(ui, state, &draft_php, snapshot, core);
    let override_file = snapshot
        .folders
        .paths()
        .project_etc(view.name())
        .join("php.override.ini");
    let theme = theme();
    pen::text_and_buttons(
        ui,
        |ui| {
            if ui.add(PenButton::new("Open php.override.ini")).clicked() {
                core.send(Command::Open(OpenTarget::InEditor(override_file.clone())));
            }
        },
        |ui| {
            pen::spans(
                ui,
                &[
                    (
                        "Any other setting goes in this project's ",
                        theme.body(12.0),
                        theme.muted,
                    ),
                    ("php.override.ini", theme.mono(12.0), theme.ink2),
                    (
                        ". PenDevo loads it last and never rewrites it.",
                        theme.body(12.0),
                        theme.muted,
                    ),
                ],
            );
        },
    );
}

/// Width of one extension in the grid of the Extensions card.
const EXTENSION_WIDTH: f32 = 150.0;

/// Draws the Extensions card: a tick box for each extension of the project's PHP build, saved
/// with the tab, then the PECL extensions PenDevo can install into that build or remove.
///
/// * `ui` - where to draw.
/// * `state` - the UI state with the draft.
/// * `php` - the PHP build id the draft pins.
/// * `snapshot` - the PHP builds and the running installs.
/// * `core` - for Install and Remove.
fn extensions_card(
    ui: &mut Ui,
    state: &mut UiState,
    php: &str,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let build = snapshot.components.installed.iter().find(|row| {
        row.kind == ComponentKind::Php && (row.id.as_deref() == Some(php) || row.version == php)
    });
    let Some(build) = build else {
        return;
    };
    let Some(draft) = state.project.draft.as_mut() else {
        return;
    };
    ui.add_space(6.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        pen::text(ui, "Extensions", theme.bold(14.0), theme.ink);
        pen::text(
            ui,
            format!(
                "In PHP {} · ticked ones load in this project; saving restarts php-cgi",
                build.version
            ),
            theme.body(12.0),
            theme.muted,
        );
    });
    form::card(ui, |ui| {
        egui::Frame::new()
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                let width = ui.available_width();
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a float-to-integer cast saturates, and the result is at least 1"
                )]
                let per_line = ((width / EXTENSION_WIDTH).floor() as usize).max(1);
                for line in build.php_extensions.chunks(per_line) {
                    let (row, _) = ui.allocate_exact_size(Vec2::new(width, 23.0), Sense::hover());
                    for (column, extension) in line.iter().enumerate() {
                        let cell = Rect::from_min_size(
                            Pos2::new(row.left() + column as f32 * EXTENSION_WIDTH, row.top()),
                            Vec2::new(EXTENSION_WIDTH - 8.0, row.height()),
                        );
                        let mut cell_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(cell)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        extension_box(&mut cell_ui, extension, &mut draft.php);
                    }
                }
                let missing: Vec<String> = draft
                    .php
                    .extensions
                    .iter()
                    .filter(|(name, on)| {
                        **on && !build
                            .php_extensions
                            .iter()
                            .any(|extension| &extension.name == *name)
                    })
                    .map(|(name, _)| name.clone())
                    .collect();
                if !missing.is_empty() {
                    ui.add_space(6.0);
                    let mut turn_off = false;
                    pen::text_and_buttons(
                        ui,
                        |ui| {
                            let button = PenButton::new("Turn off").size(ButtonSize::Row);
                            turn_off = ui.add(button).clicked();
                        },
                        |ui| {
                            pen::wrapped(
                                ui,
                                format!(
                                    "Turned on but not in this PHP build, so it does not load: {}.",
                                    missing.join(", ")
                                ),
                                theme.body(12.0),
                                theme.warn_text,
                            );
                        },
                    );
                    if turn_off {
                        for name in &missing {
                            draft.php.extensions.remove(name);
                        }
                    }
                }
                let installed_pecl: Vec<&PhpExtension> = build
                    .php_extensions
                    .iter()
                    .filter(|extension| extension.pecl)
                    .collect();
                if installed_pecl.is_empty() && build.pecl_offers.is_empty() {
                    return;
                }
                ui.add_space(10.0);
                let (line, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
                ui.painter()
                    .rect_filled(line, CornerRadius::ZERO, theme.divider);
                ui.add_space(8.0);
                pen::text(
                    ui,
                    "PECL extensions PHP does not ship",
                    theme.bold(12.0),
                    theme.ink2,
                );
                ui.add_space(2.0);
                let build_id = build.id.clone().unwrap_or_default();
                for offer in &build.pecl_offers {
                    let row = PeclRow {
                        php: &build_id,
                        name: &offer.name,
                        offer: Some(offer),
                    };
                    pecl_row(ui, &row, snapshot, &mut state.cancelling, core);
                }
                for extension in installed_pecl {
                    let row = PeclRow {
                        php: &build_id,
                        name: &extension.name,
                        offer: None,
                    };
                    pecl_row(ui, &row, snapshot, &mut state.cancelling, core);
                }
            });
    });
}

/// Draws the tick box of one extension in the draft.
///
/// * `ui` - the grid cell.
/// * `extension` - the extension of the PHP build.
/// * `php` - the draft's PHP settings.
fn extension_box(ui: &mut Ui, extension: &PhpExtension, php: &mut PhpOverrides) {
    let theme = theme();
    let mut on = match php.extensions.get(&extension.name) {
        Some(on) => *on,
        None => extension.on_by_default,
    };
    let label = egui::RichText::new(&extension.name)
        .font(theme.mono(12.0))
        .color(theme.ink);
    let response = pen::checkbox(ui, &mut on, label, true);
    if response.changed() {
        if on == extension.on_by_default {
            php.extensions.remove(&extension.name);
        } else {
            php.extensions.insert(extension.name.clone(), on);
        }
    }
    let tip = if extension.on_by_default {
        "On by default"
    } else {
        "Off by default"
    };
    response.on_hover_text(tip);
}

/// One PECL extension line of the Extensions card.
struct PeclRow<'a> {
    /// The PHP build id.
    php: &'a str,
    /// The extension.
    name: &'a str,
    /// What can be installed, or `None` when it is installed.
    offer: Option<&'a PeclOffer>,
}

/// Draws one PECL extension: Install with its size when the build lacks it, a progress line
/// and Cancel while it downloads, or Remove when it is installed.
///
/// * `ui` - where to draw.
/// * `row` - the build, the extension and its offer.
/// * `snapshot` - for the running install.
/// * `cancelling` - the tasks already asked to cancel.
/// * `core` - for Install, Remove and Cancel.
fn pecl_row(
    ui: &mut Ui,
    row: &PeclRow<'_>,
    snapshot: &Snapshot,
    cancelling: &mut Cancelling,
    core: &CoreHandle,
) {
    let theme = theme();
    let (php, name, offer) = (row.php, row.name, row.offer);
    let task = snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::PeclExtension { php: build, extension } if build == php && extension == name)
    });
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    let mut button_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    if let Some(task) = task {
        button_ui.spacing_mut().item_spacing.x = 10.0;
        button_ui.add(
            PenButton::new("Installing…")
                .size(ButtonSize::Row)
                .enabled(false),
        );
        cancel::link(&mut button_ui, cancelling, core, task.id, 12.0);
    } else {
        match offer {
            Some(offer) => {
                let label = format!("Install · {}", format::file_size(offer.size_bytes));
                let button = PenButton::new(label).size(ButtonSize::Row);
                if button_ui.add(button).clicked() {
                    core.send(Command::InstallPeclExtension {
                        php: php.to_owned(),
                        extension: name.to_owned(),
                    });
                }
            }
            None => {
                let button = PenButton::new("Remove").size(ButtonSize::Row);
                if button_ui.add(button).clicked() {
                    core.send(Command::RemovePeclExtension {
                        php: php.to_owned(),
                        extension: name.to_owned(),
                    });
                }
            }
        }
    }
    let detail = match (task, offer) {
        (Some(task), _) => match task.fraction() {
            Some(part) => format!("downloading · {}%", crate::ui::format::percent(part)),
            None => "downloading…".to_owned(),
        },
        (None, Some(offer)) => format!("{} · {}", offer.version, offer.description),
        (None, None) => "installed in this PHP build · tick it above to load it".to_owned(),
    };
    let painter = ui.painter();
    let name_rect = painter.text(
        Pos2::new(row.left(), row.center().y),
        Align2::LEFT_CENTER,
        name,
        theme.mono(12.0),
        theme.ink,
    );
    painter.text(
        Pos2::new(name_rect.right() + 10.0, row.center().y),
        Align2::LEFT_CENTER,
        detail,
        theme.body(12.0),
        theme.muted,
    );
}

/// Draws the Xdebug switch with its two help buttons. While the Xdebug DLL downloads, the
/// switch is locked and a spinner shows the progress.
///
/// * `ui` - where to draw.
/// * `view` - the project.
/// * `snapshot` - for the running Xdebug download.
/// * `core` - for switching Xdebug, opening the guide and Cancel.
fn xdebug_box(ui: &mut Ui, view: &ProjectView, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let on = view.project.xdebug;
    let download = snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Xdebug { projects, .. } if projects.contains(&view.project.name))
    });
    form::card(ui, |ui| {
        egui::Frame::new()
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                pen::text_and_buttons(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if ui.add(PenButton::new("PhpStorm help").size(ButtonSize::Row)).clicked() {
                            core.send(Command::Open(OpenTarget::Url(PHPSTORM_HELP.to_owned())));
                        }
                        let copy = PenButton::new("Copy VS Code launch.json").size(ButtonSize::Row);
                        if ui.add(copy).clicked() {
                            ui.ctx().copy_text(VS_CODE_LAUNCH.to_owned());
                        }
                    },
                    |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            if let Some(task) = download {
                                downloading(ui, task, &view.project.name, core);
                                return;
                            }
                            let switch = switch(ui, on);
                            if switch.clicked() && !view.busy {
                                core.send(Command::SetXdebug {
                                    project: view.project.name.clone(),
                                    on: !on,
                                });
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let title = if on {
                                    "Xdebug · step debugging on"
                                } else {
                                    "Xdebug · off"
                                };
                                pen::text(ui, title, theme.bold(13.0), theme.ink);
                                pen::spans(
                                    ui,
                                    &[
                                        ("Port ", theme.body(12.0), theme.muted),
                                        ("9003", theme.mono(12.0), theme.muted),
                                        (
                                            " · starts with every request · path mapping not needed (same folder)",
                                            theme.body(12.0),
                                            theme.muted,
                                        ),
                                    ],
                                );
                            });
                        });
                    },
                );
            });
    });
}

/// Draws the Xdebug row while its DLL downloads: a spinner where the switch is, and the
/// step with the progress.
///
/// * `ui` - where to draw.
/// * `task` - the running download.
/// * `project` - the project; Cancel takes only it out of the download, which goes on for
///   other projects that wait for it.
/// * `core` - for Cancel.
fn downloading(ui: &mut Ui, task: &Task, project: &ProjectId, core: &CoreHandle) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::hover());
    let spinner_rect =
        Rect::from_center_size(rect.center() + Vec2::new(0.0, 8.0), Vec2::splat(18.0));
    ui.put(spinner_rect, |ui: &mut Ui| {
        pen::spinner(ui, 18.0, theme.primary)
    });
    let php = match &task.kind {
        TaskKind::Xdebug { php, .. } => php.clone(),
        _ => String::new(),
    };
    let progress = match task.fraction() {
        Some(part) => format!(" · {}%", crate::ui::format::percent(part)),
        None => String::new(),
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        pen::text(ui, "Xdebug · downloading…", theme.bold(13.0), theme.ink);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            pen::text(
                ui,
                format!("PHP {php}{progress} · turns on when done"),
                theme.body(12.0),
                theme.muted,
            );
            if pen::link(ui, "Cancel", 12.0).clicked() {
                core.send(Command::CancelXdebug {
                    project: project.clone(),
                });
            }
        });
    });
}

/// Draws a 36 × 20 switch. Returns its response; a click means "toggle".
///
/// * `ui` - where to draw.
/// * `on` - whether it is on.
fn switch(ui: &mut Ui, on: bool) -> egui::Response {
    let theme = theme();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
    let rect = Rect::from_center_size(rect.center() + Vec2::new(0.0, 8.0), rect.size());
    let painter = ui.painter();
    let fill = if on { theme.primary } else { theme.control };
    painter.rect_filled(rect, CornerRadius::same(10), fill);
    let knob_x = if on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    painter.circle_filled(Pos2::new(knob_x, rect.center().y), 8.0, theme.surface);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Draws the table of PHP settings.
///
/// * `ui` - where to draw.
/// * `state` - the UI state with the draft and the field texts.
/// * `defaults` - the app's PHP defaults.
fn settings_table(ui: &mut Ui, state: &mut UiState, defaults: &PhpSettings) {
    let theme = theme();
    let page = &mut state.project;
    let Some(draft) = page.draft.as_mut() else {
        return;
    };
    let fields = &mut page.fields;
    form::card(ui, |ui| {
        let width = ui.available_width();
        // The header row on a grey band.
        let (header, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
        ui.painter().rect_filled(
            header,
            CornerRadius {
                nw: theme.radius_card,
                ne: theme.radius_card,
                sw: 0,
                se: 0,
            },
            theme.subtle,
        );
        let columns = columns(header);
        for (rect, text) in [
            (columns[0], "Setting"),
            (columns[1], "Value for this project"),
            (columns[2], "Default"),
        ] {
            ui.painter().text(
                Pos2::new(rect.left(), header.center().y),
                Align2::LEFT_CENTER,
                text,
                theme.body(12.0),
                theme.muted,
            );
        }
        let settings = [
            Setting::MemoryLimit,
            Setting::UploadMaxFilesize,
            Setting::MaxExecutionTime,
            Setting::MaxInputVars,
            Setting::DisplayErrors,
            Setting::DateTimezone,
        ];
        for setting in settings {
            setting_row(ui, setting, &mut draft.php, fields, defaults);
            if setting == Setting::UploadMaxFilesize {
                post_max_size_row(ui, &draft.php, defaults);
            }
        }
    });
}

/// Returns the four column rectangles of a table row.
///
/// * `row` - the row.
fn columns(row: Rect) -> [Rect; 4] {
    let left = row.left() + 14.0;
    let right = row.right() - 14.0;
    let setting = Rect::from_min_max(
        Pos2::new(left, row.top()),
        Pos2::new(left + SETTING_WIDTH, row.bottom()),
    );
    let value_left = setting.right() + GAP;
    let value = Rect::from_min_max(
        Pos2::new(value_left, row.top()),
        Pos2::new(value_left + VALUE_WIDTH, row.bottom()),
    );
    let status = Rect::from_min_max(
        Pos2::new(right - STATUS_WIDTH, row.top()),
        Pos2::new(right, row.bottom()),
    );
    let default = Rect::from_min_max(
        Pos2::new(value.right() + GAP, row.top()),
        Pos2::new(status.left() - GAP, row.bottom()),
    );
    [setting, value, default, status]
}

/// Paints the line above a row and its setting name, and returns the column rectangles.
///
/// * `ui` - the card.
/// * `name` - the ini name.
fn begin_row(ui: &mut Ui, name: &str) -> [Rect; 4] {
    let theme = theme();
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(row.left(), row.top() + 0.5),
            Pos2::new(row.right(), row.top() + 0.5),
        ],
        theme.line_stroke_of(theme.divider),
    );
    let columns = columns(row);
    ui.painter().text(
        Pos2::new(columns[0].left(), row.center().y),
        Align2::LEFT_CENTER,
        name,
        theme.mono(12.0),
        theme.ink,
    );
    columns
}

/// Draws one editable setting.
///
/// * `ui` - the card.
/// * `setting` - the setting.
/// * `php` - the draft's PHP settings.
/// * `fields` - the texts being edited.
/// * `defaults` - the app's PHP defaults.
fn setting_row(
    ui: &mut Ui,
    setting: Setting,
    php: &mut PhpOverrides,
    fields: &mut std::collections::HashMap<&'static str, String>,
    defaults: &PhpSettings,
) {
    let theme = theme();
    let columns = begin_row(ui, setting.name());
    let value_rect = Rect::from_center_size(columns[1].center(), Vec2::new(VALUE_WIDTH, 30.0));
    let mut value_ui = ui.new_child(egui::UiBuilder::new().max_rect(value_rect));
    let changed = setting.value(php).is_some();
    if setting == Setting::DisplayErrors {
        let choices = vec!["On".to_owned(), "Off".to_owned()];
        let current = setting
            .value(php)
            .unwrap_or_else(|| setting.default_value(defaults));
        let mut selected = if current == "On" { 0 } else { 1 };
        if form::select(
            &mut value_ui,
            "display_errors",
            &mut selected,
            &choices,
            VALUE_WIDTH - 18.0,
        ) {
            setting.store(php, &choices[selected], defaults);
        }
    } else {
        let text = fields.entry(setting.name()).or_insert_with(|| {
            setting
                .value(php)
                .unwrap_or_else(|| setting.default_value(defaults))
        });
        let response = form::text_field(
            &mut value_ui,
            setting.name(),
            text,
            VALUE_WIDTH,
            true,
            changed,
        );
        if response.changed() {
            setting.store(php, text, defaults);
        }
    }
    ui.painter().text(
        Pos2::new(columns[2].left(), columns[2].center().y),
        Align2::LEFT_CENTER,
        setting.default_label(defaults),
        theme.body(12.0),
        theme.muted,
    );
    let status_rect = Rect::from_center_size(columns[3].center(), Vec2::new(STATUS_WIDTH, 22.0));
    let mut status_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(status_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    status_ui.spacing_mut().item_spacing.x = 8.0;
    if changed {
        form::changed_chip(&mut status_ui);
        if pen::link(&mut status_ui, "Reset", 12.0).clicked() {
            setting.store(php, "", defaults);
            fields.remove(setting.name());
        }
    } else {
        pen::text(&mut status_ui, "default", theme.body(12.0), theme.disabled);
    }
}

/// Draws post_max_size, which follows upload_max_filesize.
///
/// * `ui` - the card.
/// * `php` - the draft's PHP settings.
/// * `defaults` - the app's PHP defaults.
fn post_max_size_row(ui: &mut Ui, php: &PhpOverrides, defaults: &PhpSettings) {
    let theme = theme();
    let columns = begin_row(ui, "post_max_size");
    let upload = php
        .upload_max_filesize
        .clone()
        .unwrap_or_else(|| defaults.upload_max_filesize.clone());
    let value = larger_size(&upload, &defaults.post_max_size);
    let value_rect = Rect::from_center_size(columns[1].center(), Vec2::new(VALUE_WIDTH, 30.0));
    let mut value_ui = ui.new_child(egui::UiBuilder::new().max_rect(value_rect));
    form::fixed_value(&mut value_ui, &value, VALUE_WIDTH);
    ui.painter().text(
        Pos2::new(columns[2].left(), columns[2].center().y),
        Align2::LEFT_CENTER,
        "≥ upload_max_filesize",
        theme.body(12.0),
        theme.muted,
    );
    let status_rect = Rect::from_center_size(columns[3].center(), Vec2::new(STATUS_WIDTH, 22.0));
    let mut status_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(status_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    pen::chip(&mut status_ui, "auto");
}

/// Returns the larger of two PHP sizes ("256M", "8M"), as written.
///
/// * `first` - a size.
/// * `second` - another size.
fn larger_size(first: &str, second: &str) -> String {
    if size_in_bytes(first) >= size_in_bytes(second) {
        first.to_owned()
    } else {
        second.to_owned()
    }
}

/// Returns a PHP size ("256M", "1G", "512K", "1048576") in bytes; 0 when it does not parse.
///
/// * `size` - the size as written in php.ini.
pub fn size_in_bytes(size: &str) -> u64 {
    let size = size.trim();
    let (number, unit) = match size.char_indices().last() {
        Some((index, last)) if last.is_ascii_alphabetic() => (&size[..index], Some(last)),
        _ => (size, None),
    };
    let Ok(number) = number.trim().parse::<u64>() else {
        return 0;
    };
    let factor = match unit.map(|unit| unit.to_ascii_uppercase()) {
        Some('K') => 1024,
        Some('M') => 1024 * 1024,
        Some('G') => 1024 * 1024 * 1024,
        _ => 1,
    };
    number.saturating_mul(factor)
}

/// Draws the blue "Kept in step for you" note.
///
/// * `ui` - where to draw.
/// * `draft` - the edited project.
/// * `defaults` - the app's PHP defaults.
fn kept_in_step(ui: &mut Ui, draft: &pendevo_core::project::Project, defaults: &PhpSettings) {
    let theme = theme();
    let Runtime::Php(runtime) = &draft.runtime else {
        return;
    };
    let upload = draft
        .php
        .upload_max_filesize
        .clone()
        .unwrap_or_else(|| defaults.upload_max_filesize.clone());
    let timeout = draft
        .php
        .max_execution_time
        .unwrap_or(defaults.max_execution_time);
    let (server, directive, timeout_directive) = match runtime.web_server.kind {
        WebServerKind::Apache => ("Apache", "LimitRequestBody", "FastCGI timeout"),
        WebServerKind::Nginx => ("Nginx", "client_max_body_size", "fastcgi_read_timeout"),
    };
    egui::Frame::new()
        .fill(theme.primary_tint)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                pen::text(ui, icon::ARROWS_CLOCKWISE, theme.body(16.0), theme.primary);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    pen::text(ui, "Kept in step for you", theme.bold(12.0), theme.ink);
                    let upload_text = format!(" → {upload} · ");
                    let timeout_text =
                        format!(" → {timeout} s (follows max_execution_time) · Proxy upload limit is unlimited.");
                    let server_text = format!("{server} upload limit ");
                    pen::spans(
                        ui,
                        &[
                            (server_text.as_str(), theme.body(12.0), theme.ink2),
                            (directive, theme.mono(12.0), theme.ink2),
                            (upload_text.as_str(), theme.body(12.0), theme.ink2),
                            (timeout_directive, theme.body(12.0), theme.ink2),
                            (timeout_text.as_str(), theme.body(12.0), theme.ink2),
                        ],
                    );
                });
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_compared_in_bytes() {
        assert_eq!(size_in_bytes("256M"), 256 * 1024 * 1024);
        assert_eq!(size_in_bytes("1G"), 1024 * 1024 * 1024);
        assert_eq!(larger_size("256M", "8M"), "256M");
        assert_eq!(larger_size("2M", "8M"), "8M");
    }

    #[test]
    fn the_default_value_clears_the_override() {
        let defaults = PhpSettings::default();
        let mut php = PhpOverrides::default();
        Setting::MemoryLimit.store(&mut php, "1G", &defaults);
        assert_eq!(php.memory_limit.as_deref(), Some("1G"));
        Setting::MemoryLimit.store(&mut php, &defaults.memory_limit, &defaults);
        assert_eq!(php.memory_limit, None);
        Setting::MaxInputVars.store(&mut php, "many", &defaults);
        assert_eq!(php.max_input_vars, None);
        assert_eq!(overrides_set(&php), 0);
    }
}
