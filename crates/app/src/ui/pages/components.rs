// 3.2: Components.

//! The Components page (spec: 3.2): what is downloaded into the bin folder, grouped as PHP,
//! Web servers, Databases, and JavaScript and tools. Each row is a version with a note and
//! Installed + Remove, Install, or the download's progress with Cancel. Remove is blocked while
//! a project or instance uses the version.

use std::cmp::Ordering;

use eframe::egui::{
    self, Align, CornerRadius, Layout, Margin, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{Command, CoreHandle, Snapshot, Task, TaskKind, TaskState};
use pendevo_core::catalog::{ComponentKind, Release, compare_versions};

use crate::app::{Dialog, UiState};
use crate::ui::format::{self, now_ms};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::card_row;

/// Height of one version row.
const ROW_HEIGHT: f32 = 51.0;

/// Width of the progress bar in a downloading row.
const BAR_WIDTH: f32 = 96.0;

/// The groups of the page, each with its kinds.
const GROUPS: [(&str, &[ComponentKind]); 4] = [
    ("PHP", &[ComponentKind::Php]),
    (
        "Web servers",
        &[ComponentKind::Apache, ComponentKind::Nginx],
    ),
    ("Databases", &[ComponentKind::Mysql, ComponentKind::Redis]),
    (
        "JavaScript and tools",
        &[
            ComponentKind::Node,
            ComponentKind::Bun,
            ComponentKind::Mailpit,
            ComponentKind::Composer,
        ],
    ),
];

/// One version on the page.
pub struct VersionRow<'a> {
    pub kind: ComponentKind,
    pub version: String,
    pub installed: bool,
    pub release: Option<&'a Release>,
    /// Projects and instances that use it.
    pub used_by_projects: Vec<String>,
    pub used_by_instances: Vec<String>,
    /// The download running for it.
    pub task: Option<&'a Task>,
}

/// Returns the running install task of a version.
///
/// * `snapshot` - the tasks.
/// * `kind` - the component.
/// * `version` - the version.
pub fn install_task<'a>(
    snapshot: &'a Snapshot,
    kind: ComponentKind,
    version: &str,
) -> Option<&'a Task> {
    snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Install { kind: task_kind, version: task_version }
                if *task_kind == kind && task_version == version)
    })
}

/// Returns every version of a component, installed or in the catalog, newest first.
///
/// * `snapshot` - installed versions, the catalog and tasks.
/// * `kind` - the component.
pub fn versions(snapshot: &Snapshot, kind: ComponentKind) -> Vec<VersionRow<'_>> {
    let mut rows: Vec<VersionRow<'_>> = Vec::new();
    for installed in snapshot
        .components
        .installed
        .iter()
        .filter(|installed| installed.kind == kind)
    {
        rows.push(VersionRow {
            kind,
            version: installed.version.clone(),
            installed: true,
            release: None,
            used_by_projects: installed.used_by_projects.clone(),
            used_by_instances: installed.used_by_instances.clone(),
            task: None,
        });
    }
    for release in snapshot
        .components
        .catalog
        .iter()
        .filter(|release| release.kind == kind)
    {
        match rows.iter_mut().find(|row| row.version == release.version) {
            Some(row) => row.release = Some(release),
            None => rows.push(VersionRow {
                kind,
                version: release.version.clone(),
                installed: false,
                release: Some(release),
                used_by_projects: Vec::new(),
                used_by_instances: Vec::new(),
                task: None,
            }),
        }
    }
    for row in &mut rows {
        row.task = install_task(snapshot, kind, &row.version);
    }
    rows.sort_by(|first, second| newest_first(&first.version, &second.version));
    rows
}

/// Orders versions newest first.
///
/// * `first` - a version.
/// * `second` - another version.
fn newest_first(first: &str, second: &str) -> Ordering {
    compare_versions(second, first)
}

/// Returns when the version lists were checked: "today 09:12" or "Nov 29 09:12".
///
/// * `checked_at` - Unix seconds, if they were ever checked.
pub fn checked_text(checked_at: Option<u64>) -> String {
    let Some(seconds) = checked_at else {
        return "never checked".to_owned();
    };
    let at_ms = seconds * 1000;
    let day = 86_400_000;
    if at_ms / day == now_ms() / day {
        format!("today {}", format::clock(at_ms))
    } else {
        format!("{} {}", format::month_day(at_ms), format::clock(at_ms))
    }
}

/// Draws the Components page.
///
/// * `ui` - the central panel.
/// * `state` - for opening Install component.
/// * `snapshot` - components, catalog and tasks.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let full = ui.max_rect();
    let rect = Rect::from_min_max(
        Pos2::new(full.left() + 32.0, full.top() + 24.0),
        Pos2::new(full.right() - 32.0, full.bottom()),
    );
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut page;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let components = &snapshot.components;
    pen::text_and_buttons(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if ui.add(PenButton::primary("+ Install component")).clicked() {
                state.dialog = Some(Dialog::InstallComponent(None));
            }
            let check = if components.refreshing {
                PenButton::new("Checking…").enabled(false)
            } else {
                PenButton::new("Check for new versions")
            };
            if ui.add(check).clicked() {
                core.send(Command::RefreshCatalog);
            }
        },
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                pen::text(ui, "Components", theme.bold(24.0), theme.ink);
                pen::text(
                    ui,
                    format!(
                        "Downloaded into bin\\ · version lists checked {}",
                        checked_text(components.checked_at)
                    ),
                    theme.body(13.0),
                    theme.muted,
                );
            });
        },
    );
    ui.add_space(14.0);
    ScrollArea::vertical()
        .id_salt("components")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(rect.width());
            let padding = Margin {
                left: 14,
                right: 14,
                top: 12,
                bottom: 4,
            };
            for (index, pair) in GROUPS.chunks(2).enumerate() {
                let (left_title, left_kinds) = pair[0];
                let (right_title, right_kinds) = pair[1];
                card_row::pair(
                    ui,
                    &format!("components-{index}"),
                    padding,
                    &mut (),
                    |ui, _| group(ui, snapshot, core, left_title, left_kinds),
                    |ui, _| group(ui, snapshot, core, right_title, right_kinds),
                );
                ui.add_space(card_row::GAP);
            }
            pen::wrapped(
                ui,
                "Remove is blocked while a project uses that version. Apache, Nginx and MySQL versions not listed can be added in catalog.extra.json.",
                theme.body(12.0),
                theme.muted,
            );
            ui.add_space(20.0);
        });
}

/// Draws one group card: its title and a row per version.
///
/// * `ui` - the card.
/// * `snapshot` - components and tasks.
/// * `core` - for sending commands.
/// * `title` - the group title.
/// * `kinds` - the components in the group.
fn group(
    ui: &mut Ui,
    snapshot: &Snapshot,
    core: &CoreHandle,
    title: &str,
    kinds: &[ComponentKind],
) {
    let theme = theme();
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    pen::text(ui, title, theme.bold(13.0), theme.ink);
    ui.add_space(10.0);
    for kind in kinds {
        let rows = versions(snapshot, *kind);
        if rows.is_empty() {
            empty_row(ui, *kind);
        }
        for row in &rows {
            version_row(ui, snapshot, core, row);
        }
    }
}

/// Draws a row for a component with no version known yet.
///
/// * `ui` - the card.
/// * `kind` - the component.
fn empty_row(ui: &mut Ui, kind: ComponentKind) {
    let theme = theme();
    let rect = row_rect(ui);
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left(), rect.top() + 16.0),
        egui::Align2::LEFT_CENTER,
        kind.display_name(),
        theme.body(13.0),
        theme.ink,
    );
    painter.text(
        Pos2::new(rect.left(), rect.top() + 33.0),
        egui::Align2::LEFT_CENTER,
        "no version listed · Check for new versions",
        theme.body(12.0),
        theme.muted,
    );
}

/// Takes the space of one row and draws the line above it.
///
/// * `ui` - the card.
///
/// Returns the row's rect.
fn row_rect(ui: &mut Ui) -> Rect {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    ui.painter()
        .line_segment([rect.left_top(), rect.right_top()], theme.line_stroke());
    rect
}

/// Returns the grey note under a version: what uses it, LTS, end of life, the build.
///
/// * `snapshot` - instances, for their names.
/// * `row` - the version.
pub fn note(snapshot: &Snapshot, row: &VersionRow<'_>) -> String {
    if let Some(task) = row.task {
        let step = if task.step.is_empty() {
            "downloading".to_owned()
        } else {
            task.step.to_lowercase()
        };
        return format!("{step}…");
    }
    let mut parts: Vec<String> = Vec::new();
    if let Some(release) = row.release {
        if row.kind == ComponentKind::Nginx && !release.build.is_empty() {
            parts.push(release.build.clone());
        }
        if release.lts {
            parts.push("LTS".to_owned());
        }
        if let Some(note) = &release.note {
            parts.push(note.clone());
        }
    }
    if !row.used_by_projects.is_empty() {
        parts.push(format!(
            "used by {}",
            format::plural(row.used_by_projects.len() as u64, "project")
        ));
    }
    for name in &row.used_by_instances {
        let label = snapshot
            .instances
            .iter()
            .find(|view| &view.instance.name == name)
            .map(|view| format::instance_label(&view.instance))
            .unwrap_or_else(|| name.clone());
        parts.push(format!("runs instance {label}"));
    }
    if row.installed && row.kind == ComponentKind::Mailpit {
        parts.push("runs the Mailpit service".to_owned());
    }
    if row.release.is_some_and(|release| release.end_of_life) {
        parts.push("end of life, for old sites".to_owned());
    }
    parts.join(" · ")
}

/// Draws one version row.
///
/// * `ui` - the card.
/// * `snapshot` - for the note.
/// * `core` - for Install, Remove and Cancel.
/// * `row` - the version.
fn version_row(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, row: &VersionRow<'_>) {
    let theme = theme();
    let rect = row_rect(ui);
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 10.0;
    let name = format!("{} {}", row.kind.display_name(), row.version);
    if let Some(task) = row.task {
        if right
            .add(PenButton::new("Cancel").min_width(70.0))
            .clicked()
        {
            core.send(Command::CancelTask(task.id));
        }
        progress(&mut right, task);
    } else if row.installed {
        let users: Vec<String> = row
            .used_by_projects
            .iter()
            .chain(row.used_by_instances.iter())
            .cloned()
            .collect();
        let remove = right
            .add(
                PenButton::new("Remove")
                    .min_width(74.0)
                    .enabled(users.is_empty()),
            )
            .accessible_name(format!("Remove {name}"));
        let remove = if users.is_empty() {
            remove
        } else {
            remove.on_disabled_hover_text(format!("Used by {}", users.join(", ")))
        };
        if remove.clicked() {
            core.send(Command::RemoveComponent {
                kind: row.kind,
                version: row.version.clone(),
            });
        }
        pen::tag(&mut right, "Installed", theme.ok_tint, theme.ok);
    } else {
        let install = right
            .add(PenButton::new("Install").min_width(66.0))
            .accessible_name(format!("Install {name}"));
        if install.clicked() {
            core.send(Command::Install {
                kind: row.kind,
                version: row.version.clone(),
            });
        }
    }
    let text_right = right.min_rect().left() - 12.0;
    let text_rect = Rect::from_min_max(rect.min, Pos2::new(text_right, rect.max.y));
    ui.painter().with_clip_rect(text_rect).text(
        Pos2::new(rect.left(), rect.top() + 16.0),
        egui::Align2::LEFT_CENTER,
        &name,
        theme.body(13.0),
        theme.ink,
    );
    let mut note_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                Pos2::new(rect.left(), rect.top() + 25.0),
                Pos2::new(text_right, rect.bottom()),
            ))
            .layout(Layout::top_down(Align::Min)),
    );
    note_ui.add(
        egui::Label::new(
            egui::RichText::new(note(snapshot, row))
                .font(theme.body(12.0))
                .color(theme.muted),
        )
        .wrap(),
    );
}

/// Draws a download's bar and "62% · 18 MB".
///
/// * `ui` - the row's right side, laid out right to left.
/// * `task` - the download.
fn progress(ui: &mut Ui, task: &Task) {
    let theme = theme();
    let fraction = match task.total_bytes {
        Some(total) if total > 0 => (task.done_bytes as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let text = format!(
        "{}% · {}",
        (fraction * 100.0).round() as u32,
        format::megabytes(task.done_bytes)
    );
    ui.allocate_ui_with_layout(
        Vec2::new(84.0, ROW_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            ui.add_space(9.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .font(theme.body(12.0))
                        .color(theme.muted),
                )
                .wrap(),
            );
        },
    );
    let (bar, _) = ui.allocate_exact_size(Vec2::new(BAR_WIDTH, 6.0), Sense::hover());
    ui.painter()
        .rect_filled(bar, CornerRadius::same(3), theme.line);
    let mut filled = bar;
    filled.set_width(bar.width() * fraction);
    ui.painter()
        .rect_filled(filled, CornerRadius::same(3), theme.primary);
}
