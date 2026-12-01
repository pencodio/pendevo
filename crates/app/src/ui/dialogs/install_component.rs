// 3.3: Install component.

//! Install component (spec: 3.3): a tab per component, the versions from its official source
//! with Installed, the build or End of life, "Install the CA bundle too" for PHP, and the
//! progress of the download (verify, unzip, check).

use eframe::egui::{self, CornerRadius, Margin, Rect, Sense, Ui, Vec2};
use pendevo_core::api::{Command, CoreHandle, Snapshot, Task};
use pendevo_core::catalog::{ComponentKind, Release};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pages::components::{self, VersionRow};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog and of its component list.
const WIDTH: f32 = 760.0;
const LIST_WIDTH: f32 = 170.0;

/// Height of a version row and of a component tab.
const ROW_HEIGHT: f32 = 38.0;
const TAB_HEIGHT: f32 = 34.0;

/// The components offered, in the order of the tabs.
const KINDS: [ComponentKind; 9] = [
    ComponentKind::Php,
    ComponentKind::Apache,
    ComponentKind::Nginx,
    ComponentKind::Mysql,
    ComponentKind::Redis,
    ComponentKind::Node,
    ComponentKind::Bun,
    ComponentKind::Mailpit,
    ComponentKind::Composer,
];

/// The form.
#[derive(Debug, Clone)]
pub struct Form {
    pub kind: ComponentKind,
    /// The picked version; the newest one not installed when none is.
    pub version: Option<String>,
    /// Install the CA bundle with PHP.
    pub ca_bundle: bool,
}

impl Form {
    /// Creates the form on a component's tab.
    ///
    /// * `kind` - the component.
    pub fn new(kind: ComponentKind) -> Form {
        Form {
            kind,
            version: None,
            ca_bundle: true,
        }
    }
}

/// Returns where a component's version list comes from.
///
/// * `kind` - the component.
fn source(kind: ComponentKind) -> &'static str {
    match kind {
        ComponentKind::Php => "windows.php.net",
        ComponentKind::Apache => "apachelounge.com",
        ComponentKind::Nginx => "nginx.org",
        ComponentKind::Mysql => "dev.mysql.com",
        ComponentKind::Node => "nodejs.org",
        ComponentKind::Composer => "getcomposer.org",
        ComponentKind::Redis
        | ComponentKind::Bun
        | ComponentKind::Mailpit
        | ComponentKind::Adminer => "GitHub releases",
        ComponentKind::CaBundle => "curl.se",
    }
}

/// Returns the program checked after unpacking.
///
/// * `kind` - the component.
fn checked_program(kind: ComponentKind) -> &'static str {
    match kind {
        ComponentKind::Php => "php-cgi.exe",
        ComponentKind::Apache => "httpd.exe",
        ComponentKind::Nginx => "nginx.exe",
        ComponentKind::Mysql => "mysqld.exe",
        ComponentKind::Redis => "redis-server.exe",
        ComponentKind::Node => "node.exe",
        ComponentKind::Bun => "bun.exe",
        ComponentKind::Mailpit => "mailpit.exe",
        ComponentKind::Composer => "composer.phar",
        ComponentKind::CaBundle => "cacert.pem",
        ComponentKind::Adminer => "adminer.php",
    }
}

/// Returns the file a release downloads.
///
/// * `release` - the release.
fn file_name(release: &Release) -> String {
    if let Some(name) = &release.file_name {
        return name.clone();
    }
    release
        .urls
        .first()
        .and_then(|url| url.rsplit('/').next())
        .unwrap_or_default()
        .to_owned()
}

/// Returns the version picked: the user's pick, else the newest one that is not installed and
/// not end of life.
///
/// * `form` - the form.
/// * `rows` - the component's versions.
fn picked(form: &Form, rows: &[VersionRow<'_>]) -> Option<String> {
    if let Some(version) = &form.version
        && rows.iter().any(|row| &row.version == version)
    {
        return Some(version.clone());
    }
    rows.iter()
        .find(|row| !row.installed && !row.release.is_some_and(|release| release.end_of_life))
        .or_else(|| rows.iter().find(|row| !row.installed))
        .map(|row| row.version.clone())
}

/// Returns the newest CA bundle in the catalog, when none is installed.
///
/// * `snapshot` - components and catalog.
fn missing_ca_bundle(snapshot: &Snapshot) -> Option<String> {
    let installed = snapshot
        .components
        .installed
        .iter()
        .any(|component| component.kind == ComponentKind::CaBundle);
    if installed {
        return None;
    }
    components::versions(snapshot, ComponentKind::CaBundle)
        .first()
        .map(|row| row.version.clone())
}

/// Draws Install component.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - components, catalog and tasks.
/// * `core` - for sending the command.
/// * `kind` - the tab to open on, if any.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    kind: Option<ComponentKind>,
) {
    let mut form = state
        .dialogs
        .install_component
        .take()
        .unwrap_or_else(|| Form::new(kind.unwrap_or(ComponentKind::Php)));
    let rows = components::versions(snapshot, form.kind);
    let version = picked(&form, &rows);
    let row = version
        .as_ref()
        .and_then(|version| rows.iter().find(|row| &row.version == version));
    let task = row.and_then(|row| row.task);
    let can_install = row.is_some_and(|row| !row.installed && row.task.is_none());
    let ca_bundle = if form.kind == ComponentKind::Php {
        missing_ca_bundle(snapshot)
    } else {
        None
    };
    let button = match &version {
        Some(version) => format!("Install {} {}", form.kind.display_name(), version),
        None => "Install".to_owned(),
    };
    let mut install = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "install-component",
        "Install component",
        WIDTH,
        &mut form,
        |ui, form| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.vertical(|ui| {
                    ui.set_width(LIST_WIDTH);
                    tab_list(ui, form);
                });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let width = ui.available_width();
                    ui.set_width(width);
                    version_list(ui, snapshot, form, &rows, version.as_deref());
                    if ca_bundle.is_some() {
                        ui.add_space(12.0);
                        pen::checkbox(
                            ui,
                            &mut form.ca_bundle,
                            egui::RichText::new(
                                "Install the CA bundle too, so cURL and HTTPS work",
                            )
                            .font(theme().body(13.0))
                            .color(theme().ink),
                            true,
                        );
                    }
                    if let (Some(task), Some(row)) = (task, row) {
                        ui.add_space(12.0);
                        progress(ui, task, row);
                    }
                });
            });
        },
        |ui, _| {
            if ui
                .add(PenButton::primary(button.as_str()).enabled(can_install))
                .clicked()
            {
                install = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if install && let Some(version) = &version {
        core.send(Command::Install {
            kind: form.kind,
            version: version.clone(),
        });
        if form.ca_bundle
            && let Some(ca_version) = &ca_bundle
        {
            core.send(Command::Install {
                kind: ComponentKind::CaBundle,
                version: ca_version.clone(),
            });
        }
        form.version = Some(version.clone());
    }
    // Closing the dialog does not stop a download: it goes on, with its progress and Cancel
    // on the Components page.
    if closed || cancel {
        dialogs::close(state);
        return;
    }
    state.dialogs.install_component = Some(form);
}

/// Draws the component tabs on the left.
///
/// * `ui` - the list column.
/// * `form` - the form; a click changes its component.
fn tab_list(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    for kind in KINDS {
        let selected = kind == form.kind;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(LIST_WIDTH, TAB_HEIGHT), Sense::click());
        let response = response.accessible_name(kind.display_name());
        if selected {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme.radius_control), theme.chip);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme.radius_control), theme.subtle);
        }
        let font = if selected {
            theme.bold(13.0)
        } else {
            theme.body(13.0)
        };
        ui.painter().text(
            egui::pos2(rect.left() + 10.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            kind.display_name(),
            font,
            theme.ink,
        );
        if response.clicked() && !selected {
            form.kind = kind;
            form.version = None;
        }
    }
}

/// Draws the box with the source line and a row per version.
///
/// * `ui` - the right column.
/// * `snapshot` - for when the lists were checked.
/// * `form` - the form; a click picks a version.
/// * `rows` - the versions.
/// * `picked` - the picked version.
fn version_list(
    ui: &mut Ui,
    snapshot: &Snapshot,
    form: &mut Form,
    rows: &[VersionRow<'_>],
    picked: Option<&str>,
) {
    let theme = theme();
    let width = ui.available_width();
    egui::Frame::new()
        .stroke(theme.line_stroke())
        .corner_radius(CornerRadius::same(theme.radius_card))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(width - 2.0);
            let (head, _) = ui.allocate_exact_size(Vec2::new(width - 2.0, 33.0), Sense::hover());
            let corner = theme.radius_card;
            ui.painter().rect_filled(
                head,
                CornerRadius {
                    nw: corner,
                    ne: corner,
                    sw: 0,
                    se: 0,
                },
                theme.subtle,
            );
            ui.painter().text(
                egui::pos2(head.left() + 12.0, head.center().y),
                egui::Align2::LEFT_CENTER,
                format!(
                    "Versions from {} · checked {}",
                    source(form.kind),
                    components::checked_text(snapshot.components.checked_at)
                ),
                theme.body(12.0),
                theme.muted,
            );
            if rows.is_empty() {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(width - 2.0, ROW_HEIGHT), Sense::hover());
                ui.painter().text(
                    egui::pos2(rect.left() + 12.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "No versions listed. Check for new versions on the Components page.",
                    theme.body(13.0),
                    theme.muted,
                );
            }
            for row in rows {
                if version_row(ui, form.kind, row, picked == Some(row.version.as_str())) {
                    form.version = Some(row.version.clone());
                }
            }
        });
}

/// Draws one version: a radio button, the name, and Installed, End of life or the build.
///
/// * `ui` - the version box.
/// * `kind` - the component.
/// * `row` - the version.
/// * `selected` - whether it is picked.
///
/// Returns whether it was clicked.
fn version_row(ui: &mut Ui, kind: ComponentKind, row: &VersionRow<'_>, selected: bool) -> bool {
    let theme = theme();
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::click());
    let name = format!("{} {}", kind.display_name(), row.version);
    let response = response.accessible_name(name.as_str());
    let painter = ui.painter();
    painter.line_segment([rect.left_top(), rect.right_top()], theme.line_stroke());
    if selected {
        painter.rect_filled(
            rect.shrink2(Vec2::new(0.0, 0.5)),
            CornerRadius::ZERO,
            theme.primary_tint,
        );
    }
    let center = egui::pos2(rect.left() + 23.0, rect.center().y);
    if row.installed {
        painter.circle(center, 6.0, theme.surface, theme.line_stroke_of(theme.line));
    } else if selected {
        painter.circle(
            center,
            6.0,
            theme.surface,
            egui::Stroke::new(1.0, theme.primary),
        );
        painter.circle_filled(center, 3.5, theme.primary);
    } else {
        painter.circle(
            center,
            6.0,
            theme.surface,
            egui::Stroke::new(1.0, theme.ink2),
        );
    }
    painter.text(
        egui::pos2(rect.left() + 43.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &name,
        theme.body(13.0),
        if row.installed { theme.ink2 } else { theme.ink },
    );
    let end_of_life = row.release.is_some_and(|release| release.end_of_life);
    let tag = if row.installed {
        Some(("Installed", theme.ok_tint, theme.ok))
    } else if end_of_life {
        Some(("End of life", theme.chip, theme.ink2))
    } else {
        None
    };
    let right = Rect::from_min_max(rect.min, egui::pos2(rect.right() - 12.0, rect.max.y));
    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    match tag {
        Some((word, fill, color)) => {
            pen::tag(&mut right_ui, word, fill, color);
        }
        None => {
            let build = row
                .release
                .map(|release| release.build.clone())
                .unwrap_or_default();
            pen::text(&mut right_ui, build, theme.body(12.0), theme.muted);
        }
    }
    !row.installed && response.clicked()
}

/// Draws the download's progress: file, percentage, bar and the steps after it.
///
/// * `ui` - the right column.
/// * `task` - the download.
/// * `row` - the version being installed.
fn progress(ui: &mut Ui, task: &Task, row: &VersionRow<'_>) {
    let theme = theme();
    let fraction = match task.total_bytes {
        Some(total) if total > 0 => (task.done_bytes as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let name = format!("{} {}", row.kind.display_name(), row.version);
    let file = row.release.map(file_name).unwrap_or_default();
    let step = if task.step.is_empty() {
        "Downloading".to_owned()
    } else {
        task.step.clone()
    };
    let heading = format!("{step} {name} · ");
    let folder = format!(
        "Then: verify, unzip into bin\\{}\\{}, check {}",
        row.kind.folder_name(),
        row.version,
        checked_program(row.kind)
    );
    pen::subtle_box(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                pen::text(
                    ui,
                    format!("{}%", (fraction * 100.0).round() as u32),
                    theme.body(12.0),
                    theme.ink2,
                );
            },
            |ui| {
                dialogs::paragraph(
                    ui,
                    &[(heading.as_str(), Part::Plain), (file.as_str(), Part::Code)],
                    12.0,
                    theme.ink2,
                    theme.ink,
                );
            },
        );
        ui.add_space(6.0);
        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
        ui.painter()
            .rect_filled(bar, CornerRadius::same(3), theme.line);
        let mut filled = bar;
        filled.set_width(bar.width() * fraction);
        ui.painter()
            .rect_filled(filled, CornerRadius::same(3), theme.primary);
        ui.add_space(6.0);
        pen::text(ui, folder, theme.body(12.0), theme.muted);
    });
}
