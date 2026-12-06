// 3.3, 3.3b, 3.3c, 3.3d: Install component.

//! Install component (design updates C, D, AB and AD): a tab per component, a search box, every
//! release grouped by series (supported series first, end-of-life ones below) with Installed, and the
//! notes an old build needs before it is installed: a missing Visual C++ runtime, a SHA-1 or
//! no published checksum, x86 limits and end of life. The footer names the folder it goes to.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{Command, CoreHandle, OpenTarget, Snapshot, Task, TaskKind, TaskState};
use pendevo_core::builds::names::guess_from_folder_name;
use pendevo_core::builds::vcruntime::{DOWNLOAD_PAGE, VcRuntime, runtime_of_toolset};
use pendevo_core::builds::{Arch, main_file_name, series};
use pendevo_core::catalog::install::install_folder_name;
use pendevo_core::catalog::{ComponentKind, Release, compare_versions, php_end_of_life_year};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pages::components;
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// Width of the dialog and of its component list.
const WIDTH: f32 = 780.0;
const LIST_WIDTH: f32 = 140.0;

/// Height of a release row, a section title, a component tab and the list's top line. The
/// tabs scroll inside their frame when they do not fit the body.
const ROW_HEIGHT: f32 = 32.0;
const SECTION_HEIGHT: f32 = 25.0;
const TAB_HEIGHT: f32 = 27.0;
/// Space between the tab list's frame line and its tabs.
const TAB_FRAME_PADDING: i8 = 3;
const HEAD_HEIGHT: f32 = 30.0;

/// The shortest the release list gets when its rows do not fit: below that, the dialog's body
/// scrolls instead.
const LIST_MIN_HEIGHT: f32 = 230.0;

/// The components offered, in the order of the tabs. MongoDB Shell and MongoDB Database Tools
/// are not offered: PenDevo installs their newest release itself when MongoDB needs them.
const KINDS: [ComponentKind; 16] = [
    ComponentKind::Php,
    ComponentKind::Apache,
    ComponentKind::Nginx,
    ComponentKind::Mysql,
    ComponentKind::Mariadb,
    ComponentKind::Redis,
    ComponentKind::Postgresql,
    ComponentKind::Mongodb,
    ComponentKind::Meilisearch,
    ComponentKind::Node,
    ComponentKind::Bun,
    ComponentKind::Mailpit,
    ComponentKind::Composer,
    ComponentKind::Adminer,
    ComponentKind::Cloudflared,
    ComponentKind::Git,
];

/// The form.
#[derive(Debug, Clone)]
pub struct Form {
    pub kind: ComponentKind,
    /// The picked release: its version and processor. Nothing is picked when the dialog opens
    /// (design updates U).
    pub picked: Option<(String, Arch)>,
    /// Install the CA bundle with PHP.
    pub ca_bundle: bool,
    /// The text of the search box.
    pub search: String,
}

impl Form {
    /// Creates the form on a component's tab.
    ///
    /// * `kind` - the component.
    pub fn new(kind: ComponentKind) -> Form {
        Form {
            kind,
            picked: None,
            ca_bundle: true,
            search: String::new(),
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
        ComponentKind::Mariadb => "mariadb.org",
        ComponentKind::Postgresql => "enterprisedb.com",
        ComponentKind::Mongodb | ComponentKind::MongodbTools => "downloads.mongodb.org",
        ComponentKind::Node => "nodejs.org",
        ComponentKind::Composer => "getcomposer.org",
        ComponentKind::Redis
        | ComponentKind::Bun
        | ComponentKind::Mailpit
        | ComponentKind::Adminer
        | ComponentKind::Cloudflared
        | ComponentKind::Git
        | ComponentKind::Meilisearch
        | ComponentKind::Mongosh => "GitHub releases",
        ComponentKind::CaBundle => "curl.se",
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

/// Returns the Visual C++ runtime a release needs, read from the toolset in its file name
/// ("VC11" needs VC++ 2012).
///
/// * `release` - the release.
fn needed_runtime(release: &Release) -> Option<VcRuntime> {
    let name = file_name(release);
    let stem = name.strip_suffix(".zip").unwrap_or(&name);
    let guess = guess_from_folder_name(release.kind, stem)?;
    runtime_of_toolset(&guess.toolset?)
}

/// Returns the group a release is listed under: "PHP 8.5", "Node.js 24", "Bun 1.3", "Adminer".
///
/// * `release` - the release.
fn group_title(release: &Release) -> String {
    let name = release.kind.display_name();
    match release.kind {
        ComponentKind::Php
        | ComponentKind::Apache
        | ComponentKind::Nginx
        | ComponentKind::Mysql
        | ComponentKind::Mariadb
        | ComponentKind::Redis
        | ComponentKind::Mongodb
        | ComponentKind::Bun
        | ComponentKind::Composer
        | ComponentKind::Git
        | ComponentKind::Meilisearch => format!("{name} {}", series(&release.version)),
        ComponentKind::Node | ComponentKind::Postgresql => {
            let major = release.version.split('.').next().unwrap_or_default();
            format!("{name} {major}")
        }
        _ => name.to_owned(),
    }
}

/// One release in the list.
struct Row<'a> {
    release: &'a Release,
    /// A usable build of this version is in `bin`.
    installed: bool,
    /// The download running for it.
    task: Option<&'a Task>,
}

/// Returns whether a release's series is past its end of life today: from its last day of
/// support or the catalog's mark, for PHP, Node.js, MariaDB, Composer, PostgreSQL, MongoDB, Git
/// and Meilisearch, whose sources say when a line ends.
///
/// * `release` - the release.
/// * `today` - today's date, "YYYY-MM-DD".
fn is_end_of_life(release: &Release, today: &str) -> bool {
    match release.kind {
        ComponentKind::Php
        | ComponentKind::Node
        | ComponentKind::Mariadb
        | ComponentKind::Composer
        | ComponentKind::Postgresql
        | ComponentKind::Mongodb
        | ComponentKind::Git
        | ComponentKind::Meilisearch => release.is_end_of_life(today),
        _ => false,
    }
}

/// Returns the releases of the form's component that the search lets through, and how many
/// releases the component has in all. Supported series come first and end-of-life series below,
/// each part newest first (design updates AD).
///
/// * `snapshot` - the catalog, the builds and the tasks.
/// * `form` - the tab and the search.
fn rows<'a>(snapshot: &'a Snapshot, form: &Form) -> (Vec<Row<'a>>, usize) {
    let components = &snapshot.components;
    let all: Vec<&Release> = components
        .catalog
        .iter()
        .filter(|release| release.kind == form.kind)
        .collect();
    let words: Vec<String> = form
        .search
        .to_lowercase()
        .split_whitespace()
        .map(|word| word.to_owned())
        .collect();
    let usable = components.usable_builds(form.kind);
    let mut list: Vec<Row<'a>> = Vec::new();
    for release in &all {
        let haystack = format!(
            "{} {} {}",
            release.version,
            release.build,
            release.arch.label()
        )
        .to_lowercase();
        if !words.iter().all(|word| haystack.contains(word.as_str())) {
            continue;
        }
        list.push(Row {
            release,
            installed: usable.iter().any(|build| build.version == release.version),
            task: components::install_task(snapshot, release.kind, &release.version, release.arch),
        });
    }
    let today = format::today();
    list.sort_by(|first, second| {
        is_end_of_life(first.release, &today)
            .cmp(&is_end_of_life(second.release, &today))
            .then_with(|| compare_versions(&second.release.version, &first.release.version))
            .then_with(|| {
                first
                    .release
                    .is_archived(&today)
                    .cmp(&second.release.is_archived(&today))
            })
    });
    (list, all.len())
}

/// Returns the row the user picked, if it is listed.
///
/// * `form` - the form.
/// * `rows` - the listed releases.
fn picked<'a, 'b>(form: &Form, rows: &'b [Row<'a>]) -> Option<&'b Row<'a>> {
    let (version, arch) = form.picked.as_ref()?;
    rows.iter()
        .find(|row| &row.release.version == version && row.release.arch == *arch)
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
    snapshot
        .components
        .releases(ComponentKind::CaBundle)
        .first()
        .map(|release| release.version.clone())
}

/// Returns the running CA bundle download with its catalog release.
///
/// * `snapshot` - tasks and catalog.
fn ca_bundle_download(snapshot: &Snapshot) -> Option<(&Task, &Release)> {
    let task = snapshot.tasks.iter().rev().find(|task| {
        task.state == TaskState::Running
            && matches!(
                task.kind,
                TaskKind::Install {
                    kind: ComponentKind::CaBundle,
                    ..
                }
            )
    })?;
    let TaskKind::Install { version, arch, .. } = &task.kind else {
        return None;
    };
    let release = snapshot.components.catalog.iter().find(|release| {
        release.kind == ComponentKind::CaBundle
            && release.version == *version
            && release.arch == *arch
    })?;
    Some((task, release))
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
    let (list, total) = rows(snapshot, &form);
    let chosen = picked(&form, &list).map(|row| (row.release, row.installed, row.task));
    let can_install = chosen.is_some_and(|(_, installed, task)| !installed && task.is_none());
    let ca_bundle = if form.kind == ComponentKind::Php {
        missing_ca_bundle(snapshot)
    } else {
        None
    };
    let ca_download = if form.kind == ComponentKind::Php {
        ca_bundle_download(snapshot)
    } else {
        None
    };
    let button = match chosen {
        Some((release, _, _)) => {
            format!("Install {} {}", form.kind.display_name(), release.version)
        }
        None => "Install".to_owned(),
    };
    let mut install = false;
    let mut close = false;
    // The dialog keeps 20 points above and below it, as at the smallest window.
    let height = dialogs::growing_height(page);
    let body_height = dialogs::body_height(page, height);
    let closed = dialogs::sized_frame(
        ctx,
        page,
        "install-component",
        "Install component",
        WIDTH,
        height,
        &mut form,
        |ui, form| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                tab_list(ui, form, body_height);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let width = ui.available_width();
                    ui.set_width(width);
                    search_line(ui, form);
                    ui.add_space(10.0);
                    // The list takes the height left over by what sits under it, measured
                    // on the frame before.
                    let below_id = egui::Id::unique("install-component-below");
                    let below_before: f32 = ui.data(|data| data.get_temp(below_id)).unwrap_or(0.0);
                    let room = body_height - 40.0 - HEAD_HEIGHT - below_before;
                    release_list(
                        ui,
                        snapshot,
                        form,
                        &list,
                        total,
                        chosen.map(|row| row.0),
                        room,
                    );
                    let below = ui.vertical(|ui| {
                        if let Some((release, _, task)) = chosen {
                            notes(ui, snapshot, core, release);
                            if let Some(task) = task {
                                ui.add_space(10.0);
                                progress(ui, task, release, &mut state.cancelling, core);
                            }
                        }
                        if let Some((task, release)) = ca_download {
                            // The CA bundle started with an earlier PHP install: its progress
                            // and Cancel where it was started.
                            ui.add_space(10.0);
                            progress(ui, task, release, &mut state.cancelling, core);
                        } else if ca_bundle.is_some() {
                            ui.add_space(10.0);
                            pen::checkbox(
                                ui,
                                &mut form.ca_bundle,
                                egui::RichText::new(
                                    "Install the CA bundle too, so cURL and HTTPS work",
                                )
                                .font(theme().body(12.0))
                                .color(theme().ink),
                                true,
                            );
                        }
                    });
                    let below = below.response.rect.height();
                    if (below - below_before).abs() > 0.5 {
                        ui.data_mut(|data| data.insert_temp(below_id, below));
                        ui.ctx().request_discard("install list height");
                    }
                });
            });
        },
        |ui, _| {
            if chosen.is_some()
                && ui
                    .add(PenButton::primary(button.as_str()).enabled(can_install))
                    .clicked()
            {
                install = true;
            }
            if ui.add(PenButton::new("Close")).clicked() {
                close = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| match chosen {
                Some((release, _, _)) => goes_to(ui, release),
                None => {
                    pen::text(
                        ui,
                        "Pick a version to install.",
                        theme().body(12.0),
                        theme().muted,
                    );
                }
            });
        },
    );
    if install && let Some((release, _, _)) = chosen {
        core.send(Command::Install {
            kind: release.kind,
            version: release.version.clone(),
            arch: release.arch,
        });
        if form.ca_bundle
            && let Some(ca_version) = &ca_bundle
        {
            core.send(Command::Install {
                kind: ComponentKind::CaBundle,
                version: ca_version.clone(),
                arch: Arch::X64,
            });
        }
        form.picked = Some((release.version.clone(), release.arch));
    }
    // Closing the dialog does not stop a download: it goes on, with its progress and Cancel
    // on the Components page.
    if closed || close {
        dialogs::close(state);
        return;
    }
    state.dialogs.install_component = Some(form);
}

/// Draws "Goes to bin\php\<folder>; no project changes." in the footer.
///
/// * `ui` - the footer, left of the buttons.
/// * `release` - the picked release.
fn goes_to(ui: &mut Ui, release: &Release) {
    let theme = theme();
    let folder = format!(
        "bin\\{}\\{}",
        release.kind.folder_name(),
        install_folder_name(release)
    );
    pen::spans(
        ui,
        &[
            ("Goes to ", theme.body(12.0), theme.muted),
            (&folder, theme.mono(12.0), theme.muted),
            ("; no project changes.", theme.body(12.0), theme.muted),
        ],
    );
}

/// Draws the component tabs on the left, scrolling inside a frame like the release list's
/// when they do not fit (design updates AO.11).
///
/// * `ui` - the dialog body.
/// * `form` - the form; a click changes its component.
/// * `height` - the height of the frame: the body's.
fn tab_list(ui: &mut Ui, form: &mut Form, height: f32) {
    let theme = theme();
    let (frame_rect, _) = ui.allocate_exact_size(Vec2::new(LIST_WIDTH, height), Sense::hover());
    let radius = CornerRadius::same(8);
    ui.painter().rect_filled(frame_rect, radius, theme.surface);
    let inside = frame_rect.shrink(1.0);
    let mut list = ui.new_child(
        UiBuilder::new()
            .max_rect(inside)
            .layout(Layout::top_down(Align::Min)),
    );
    list.set_clip_rect(inside.intersect(ui.clip_rect()));
    ScrollArea::vertical()
        .id_salt("install-component-tabs")
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin::same(TAB_FRAME_PADDING))
                .show(ui, |ui| tabs(ui, form));
        });
    ui.painter()
        .rect_stroke(frame_rect, radius, theme.line_stroke(), StrokeKind::Inside);
}

/// Draws the component tabs inside the tab list's frame.
///
/// * `ui` - the inside of the frame.
/// * `form` - the form; a click changes its component.
fn tabs(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    let width = ui.available_width();
    for kind in KINDS {
        let selected = kind == form.kind;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, TAB_HEIGHT), Sense::click());
        let response = response.accessible_name(kind.display_name());
        if selected {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), theme.chip);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), theme.subtle);
        }
        let font = if selected {
            theme.bold(13.0)
        } else {
            theme.body(13.0)
        };
        ui.painter().text(
            Pos2::new(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            kind.display_name(),
            font,
            theme.ink,
        );
        if response.clicked() && !selected {
            form.kind = kind;
            form.picked = None;
        }
    }
}

/// Draws the search box.
///
/// * `ui` - the right column.
/// * `form` - the search text.
fn search_line(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    let width = ui.available_width();
    let (box_rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    ui.painter().rect(
        box_rect,
        CornerRadius::same(theme.radius_control),
        theme.surface,
        Stroke::new(theme.stroke_control, theme.control),
        StrokeKind::Inside,
    );
    ui.painter().text(
        Pos2::new(box_rect.left() + 17.0, box_rect.center().y),
        Align2::CENTER_CENTER,
        icon::MAGNIFYING_GLASS,
        theme.body(14.0),
        theme.muted,
    );
    let field_rect = Rect::from_min_max(
        Pos2::new(box_rect.left() + 30.0, box_rect.top() + 1.0),
        Pos2::new(box_rect.right() - 8.0, box_rect.bottom() - 1.0),
    );
    let mut field = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let before = form.search.clone();
    field
        .add(
            egui::TextEdit::singleline(&mut form.search)
                .frame(egui::Frame::NONE)
                .hint_text(egui::RichText::new("Find a version").color(theme.muted))
                .font(theme.mono(12.0))
                .text_color(theme.ink)
                .margin(Margin::ZERO)
                .align(Align2::LEFT_CENTER)
                .min_size(field_rect.size())
                .desired_width(field_rect.width()),
        )
        .accessible_name("Find a version");
    if form.search != before {
        form.picked = None;
    }
}

/// Draws the box with the source line, a title per series and a row per release.
///
/// * `ui` - the right column.
/// * `snapshot` - for when the lists were checked.
/// * `form` - the form; a click picks a release.
/// * `list` - the listed releases.
/// * `total` - how many releases the component has in all.
/// * `chosen` - the picked release.
/// * `room` - the height the rows may take; they scroll when they need more.
fn release_list(
    ui: &mut Ui,
    snapshot: &Snapshot,
    form: &mut Form,
    list: &[Row<'_>],
    total: usize,
    chosen: Option<&Release>,
    room: f32,
) {
    let theme = theme();
    let width = ui.available_width();
    let today = format::today();
    let only_archives = !list.is_empty() && list.iter().all(|row| row.release.is_archived(&today));
    let with_archives = list.iter().any(|row| row.release.is_archived(&today));
    let mut head_text = if only_archives {
        format!("{} archives", source(form.kind))
    } else if with_archives {
        format!(
            "{}, releases and archives · checked {}",
            source(form.kind),
            components::checked_text(snapshot.components.checked_at)
        )
    } else {
        format!(
            "{} · checked {}",
            source(form.kind),
            components::checked_text(snapshot.components.checked_at)
        )
    };
    if !form.search.trim().is_empty() {
        head_text.push_str(&format!(
            " · {} of {total} builds match “{}”",
            list.len(),
            form.search.trim()
        ));
    }
    let rows_height = list_height(list);
    let list_height = rows_height.min(room.max(LIST_MIN_HEIGHT));
    let (outer, _) =
        ui.allocate_exact_size(Vec2::new(width, HEAD_HEIGHT + list_height), Sense::hover());
    let corner = 8;
    let head = Rect::from_min_size(outer.min, Vec2::new(width, HEAD_HEIGHT));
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
    let head_galley = one_line(ui, &head_text, theme.body(12.0), theme.muted, width - 24.0);
    ui.painter().galley(
        Pos2::new(
            head.left() + 12.0,
            head.center().y - head_galley.size().y / 2.0,
        ),
        head_galley,
        theme.muted,
    );
    let list_rect = Rect::from_min_max(Pos2::new(outer.left(), head.bottom()), outer.max);
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(list_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    ScrollArea::vertical()
        .id_salt("install-releases")
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if list.is_empty() {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
                top_line(ui, rect);
                let text = if form.search.trim().is_empty() {
                    "No versions listed. Press Check for new versions on the Components page."
                } else {
                    "No build matches."
                };
                ui.painter().text(
                    Pos2::new(rect.left() + 12.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    text,
                    theme.body(12.0),
                    theme.muted,
                );
            }
            let mut last_group = String::new();
            for row in list {
                let group = group_title(row.release);
                if group != last_group {
                    section(ui, row.release, &group);
                    last_group = group;
                }
                let selected = chosen.is_some_and(|release| std::ptr::eq(release, row.release));
                if release_row(ui, row, list, selected) {
                    form.picked = Some((row.release.version.clone(), row.release.arch));
                }
            }
        });
    ui.painter().rect_stroke(
        outer,
        CornerRadius::same(corner),
        theme.line_stroke(),
        StrokeKind::Inside,
    );
}

/// Returns the height of the listed rows and their section titles.
///
/// * `list` - the listed releases.
fn list_height(list: &[Row<'_>]) -> f32 {
    if list.is_empty() {
        return ROW_HEIGHT;
    }
    let mut height = 0.0;
    let mut last_group = String::new();
    for row in list {
        let group = group_title(row.release);
        if group != last_group {
            height += SECTION_HEIGHT;
            last_group = group;
        }
        height += ROW_HEIGHT;
    }
    height
}

/// Lays out one line of text, cut with "…" when it does not fit.
///
/// * `ui` - for the fonts.
/// * `text` - the text.
/// * `font` - its font.
/// * `color` - its colour.
/// * `max_width` - the space.
fn one_line(
    ui: &Ui,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

/// Draws the divider above a row.
///
/// * `ui` - the list.
/// * `rect` - the row.
fn top_line(ui: &Ui, rect: Rect) {
    let theme = theme();
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(theme.stroke_line, theme.divider),
    );
}

/// Draws a series title: "PHP 8.5", "PHP 5.6 · end of life since 2018".
///
/// * `ui` - the list.
/// * `release` - the first release of the series.
/// * `title` - the group title.
fn section(ui: &mut Ui, release: &Release, title: &str) {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, SECTION_HEIGHT), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.paper);
    top_line(ui, rect);
    let text = section_text(release, title);
    let mut job = egui::text::LayoutJob::default();
    let mut format = egui::TextFormat::simple(theme.bold(11.0), theme.muted);
    format.extra_letter_spacing = 0.44;
    job.append(&text, 0.0, format);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        Pos2::new(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0),
        galley,
        theme.muted,
    );
}

/// Returns a series title with its end of life: "PHP 5.6 · end of life since 2018" from the
/// PHP schedule, "Node.js 18 · end of life" or "MariaDB 10.6 · end of life" from the catalog's
/// mark (Node.js, MariaDB, Composer and PostgreSQL, whose sources say when a line ends).
///
/// * `release` - the first release of the series.
/// * `title` - the group title.
fn section_text(release: &Release, title: &str) -> String {
    let mut text = title.to_owned();
    let today = format::today();
    if release.kind == ComponentKind::Php
        && let Some(year) = php_end_of_life_year(&series(&release.version), &today)
    {
        text.push_str(&format!(" · end of life since {year}"));
    } else if is_end_of_life(release, &today) {
        text.push_str(" · end of life");
    }
    text
}

/// Returns the grey note at the right of a release: its own note, "current release" for the
/// newest one of a series, or "archives". A Node.js release shows only its LTS code name, and
/// nothing for a major that is not LTS (design updates AB).
///
/// * `row` - the release.
/// * `list` - every listed release, to find the newest of the series.
fn note(row: &Row<'_>, list: &[Row<'_>]) -> String {
    if let Some(note) = &row.release.note {
        return note.clone();
    }
    if row.release.kind == ComponentKind::Node {
        return String::new();
    }
    let today = format::today();
    if row.release.is_archived(&today) {
        // "archives" only tells archived builds apart when releases are listed with them.
        let mixed = list.iter().any(|other| !other.release.is_archived(&today));
        return if mixed {
            "archives".to_owned()
        } else {
            String::new()
        };
    }
    let group = group_title(row.release);
    let newest = list
        .iter()
        .find(|other| !other.release.is_archived(&today) && group_title(other.release) == group);
    if newest.is_some_and(|newest| std::ptr::eq(newest.release, row.release)) {
        "current release".to_owned()
    } else {
        String::new()
    }
}

/// Draws one release: a radio button, the version, the build, the note and Installed.
///
/// * `ui` - the list.
/// * `row` - the release.
/// * `list` - every listed release, for the note.
/// * `selected` - whether it is picked.
///
/// Returns whether it was clicked.
fn release_row(ui: &mut Ui, row: &Row<'_>, list: &[Row<'_>], selected: bool) -> bool {
    let theme = theme();
    let release = row.release;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::click());
    let name = format!(
        "{} {} {}",
        release.kind.display_name(),
        release.version,
        release.build
    );
    let response = response.accessible_name(name.trim());
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.primary_tint);
    }
    top_line(ui, rect);
    let painter = ui.painter();
    let center = Pos2::new(rect.left() + 19.0, rect.center().y);
    if row.installed {
        painter.circle(center, 6.0, theme.chip, Stroke::new(1.0, theme.line));
    } else if selected {
        painter.circle(center, 6.0, theme.surface, Stroke::new(1.0, theme.primary));
        painter.circle_filled(center, 3.5, theme.primary);
    } else {
        painter.circle(center, 6.0, theme.surface, Stroke::new(1.0, theme.ink2));
    }
    let version_left = rect.left() + 35.0;
    painter.text(
        Pos2::new(version_left, rect.center().y),
        Align2::LEFT_CENTER,
        &release.version,
        theme.mono(12.0),
        if row.installed { theme.ink2 } else { theme.ink },
    );
    let mut right = rect.right() - 12.0;
    if row.installed {
        let galley = painter.layout_no_wrap("Installed".to_owned(), theme.body(12.0), theme.ok);
        let chip = Rect::from_min_max(
            Pos2::new(right - galley.size().x - 16.0, rect.center().y - 11.0),
            Pos2::new(right, rect.center().y + 11.0),
        );
        painter.rect_filled(chip, CornerRadius::same(theme.radius_chip), theme.ok_tint);
        painter.galley(
            Pos2::new(chip.left() + 8.0, rect.center().y - galley.size().y / 2.0),
            galley,
            theme.ok,
        );
        right = chip.left() - 10.0;
    }
    let note = note(row, list);
    if !note.is_empty() {
        let note_rect = painter.text(
            Pos2::new(right, rect.center().y),
            Align2::RIGHT_CENTER,
            note,
            theme.body(12.0),
            theme.muted,
        );
        right = note_rect.left() - 10.0;
    }
    let build_left = version_left + 70.0;
    let build = one_line(
        ui,
        &release.build,
        theme.body(12.0),
        theme.ink,
        right - build_left,
    );
    ui.painter().galley(
        Pos2::new(build_left, rect.center().y - build.size().y / 2.0),
        build,
        theme.ink,
    );
    !row.installed && response.clicked()
}

/// Draws what to check before installing the picked release: the old build box (missing
/// Visual C++ runtime, SHA-1, x86, end of life) or the checksum note.
///
/// * `ui` - the right column.
/// * `snapshot` - the runtimes found in Windows.
/// * `core` - for Open Microsoft download page.
/// * `release` - the picked release.
fn notes(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, release: &Release) {
    let theme = theme();
    let runtime = needed_runtime(release);
    let missing = runtime.filter(|runtime| {
        !snapshot
            .components
            .vc_runtimes
            .contains(&(*runtime, release.arch))
    });
    let end_of_life = if release.kind == ComponentKind::Php {
        php_end_of_life_year(&series(&release.version), &format::today())
    } else {
        None
    };
    let x86 = release.arch == Arch::X86;
    let program = if release.kind == ComponentKind::Php {
        "php -n -v".to_owned()
    } else {
        main_file_name(release.kind).to_owned()
    };
    let checksum: Option<Vec<(String, Part)>> = if release.sha256.is_some() {
        None
    } else if release.sha1.is_some() {
        Some(vec![
            ("Only SHA-1 is published (".to_owned(), Part::Plain),
            ("sha1sum.txt".to_owned(), Part::Code),
            ("). PenDevo checks it, then runs ".to_owned(), Part::Plain),
            (program, Part::Code),
            (".".to_owned(), Part::Plain),
        ])
    } else {
        Some(vec![
            (
                "No SHA-256 is published for this build. PenDevo checks the zip opens and that "
                    .to_owned(),
                Part::Plain,
            ),
            (program, Part::Code),
            (format!(" reports {}.", release.version), Part::Plain),
        ])
    };
    let old = missing.is_some() || x86 || end_of_life.is_some();
    if !old && checksum.is_none() {
        return;
    }
    ui.add_space(10.0);
    let text_color = Color32::from_rgb(0x5C, 0x3D, 0x00);
    egui::Frame::new()
        .fill(theme.warn_box)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
            if !old {
                let mut parts: Vec<(&str, Part)> = vec![("Checksum  ", Part::Bold)];
                if let Some(checksum) = &checksum {
                    for (text, part) in checksum {
                        parts.push((text.as_str(), *part));
                    }
                }
                dialogs::paragraph(ui, &parts, 12.0, text_color, text_color);
                return;
            }
            pen::text(
                ui,
                "Old build: check before you install",
                theme.bold(13.0),
                text_color,
            );
            if let Some(runtime) = missing {
                let needs = format!("{} ({})", runtime.redistributable(), release.arch.label());
                let not_found = format!(
                    ". Not found on this PC; {} will not start without it.",
                    release.kind.display_name()
                );
                pen::text_and_buttons(
                    ui,
                    |ui| {
                        let open = ui.add(
                            PenButton::new("Open Microsoft download page")
                                .size(ButtonSize::RowSmall),
                        );
                        if open.clicked() {
                            core.send(Command::Open(OpenTarget::Url(DOWNLOAD_PAGE.to_owned())));
                        }
                    },
                    |ui| {
                        dialogs::paragraph(
                            ui,
                            &[
                                ("• Needs ", Part::Plain),
                                (needs.as_str(), Part::Bold),
                                (not_found.as_str(), Part::Plain),
                            ],
                            12.0,
                            text_color,
                            text_color,
                        );
                    },
                );
            }
            if let Some(checksum) = &checksum {
                let mut parts: Vec<(&str, Part)> = vec![("• ", Part::Plain)];
                for (text, part) in checksum {
                    parts.push((text.as_str(), *part));
                }
                dialogs::paragraph(ui, &parts, 12.0, text_color, text_color);
            }
            let mut limits: Vec<String> = Vec::new();
            if x86 {
                limits.push("x86 build: 32-bit integers, files over 2 GB unsupported.".to_owned());
            }
            if let Some(year) = end_of_life {
                limits.push(format!("No security fixes since {year}."));
            }
            if !limits.is_empty() {
                let line = format!("• {}", limits.join(" "));
                dialogs::paragraph(
                    ui,
                    &[(line.as_str(), Part::Plain)],
                    12.0,
                    text_color,
                    text_color,
                );
            }
        });
}

/// Draws the install's progress: step, file, percentage, Cancel and bar.
///
/// * `ui` - the right column.
/// * `task` - the install.
/// * `release` - the release being installed.
/// * `cancelling` - the tasks already asked to cancel.
/// * `core` - for Cancel.
fn progress(
    ui: &mut Ui,
    task: &Task,
    release: &Release,
    cancelling: &mut Cancelling,
    core: &CoreHandle,
) {
    let theme = theme();
    if task.state != TaskState::Running || !matches!(task.kind, TaskKind::Install { .. }) {
        return;
    }
    let fraction = match task.total_bytes {
        Some(total) if total > 0 => (task.done_bytes as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let name = format!("{} {}", release.kind.display_name(), release.version);
    let file = file_name(release);
    let step = if task.step.is_empty() {
        "Downloading".to_owned()
    } else {
        task.step.clone()
    };
    let heading = format!("{step} {name} · ");
    pen::subtle_box(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text_and_buttons(
            ui,
            |ui| {
                cancel::link(ui, cancelling, core, task.id, 12.0);
                pen::text(
                    ui,
                    format!("{}%", crate::ui::format::percent(fraction)),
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
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Node.js release that is end of life, or not, whatever the clock says.
    fn node(version: &str, archived: bool, end_of_life: bool) -> Release {
        Release {
            kind: ComponentKind::Node,
            version: version.to_owned(),
            build: "win x64".to_owned(),
            urls: vec![format!(
                "https://nodejs.org/dist/v{version}/node-v{version}-win-x64.zip"
            )],
            sha256: Some("a".repeat(64)),
            sha256_source: None,
            sha1: None,
            archived,
            arch: Arch::X64,
            size: None,
            archive: pendevo_core::catalog::ArchiveKind::Zip,
            root: None,
            skip: Vec::new(),
            file_name: None,
            lts: false,
            end_of_life_mark: false,
            // A date on either side of any clock, so the flag decides, not the tables.
            support_until: Some(
                if end_of_life {
                    "2000-01-01"
                } else {
                    "2999-12-31"
                }
                .to_owned(),
            ),
            note: None,
        }
    }

    /// Every release is listed, archived ones too: supported majors first, end-of-life majors
    /// below, each part newest first; the search finds every release.
    #[test]
    fn every_release_is_listed_supported_series_first() {
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = vec![
            node("26.14.0", false, false),
            node("25.9.0", true, true),
            node("24.23.0", false, false),
            node("23.11.1", true, false),
            node("18.20.8", true, true),
        ];
        let mut form = Form::new(ComponentKind::Node);
        let (list, total) = rows(&snapshot, &form);
        let versions: Vec<&str> = list
            .iter()
            .map(|row| row.release.version.as_str())
            .collect();
        assert_eq!(
            versions,
            vec!["26.14.0", "24.23.0", "23.11.1", "25.9.0", "18.20.8"]
        );
        assert_eq!(total, 5);

        form.search = "18".to_owned();
        let (list, _) = rows(&snapshot, &form);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].release.version, "18.20.8");
    }

    /// An end-of-life Node.js major says so in its title; PHP keeps the year from its schedule.
    #[test]
    fn end_of_life_series_say_so_in_their_title() {
        let old = node("18.20.8", true, true);
        assert_eq!(
            section_text(&old, &group_title(&old)),
            "Node.js 18 · end of life"
        );
        let current = node("24.23.0", false, false);
        assert_eq!(section_text(&current, &group_title(&current)), "Node.js 24");
        let mut php = node("5.6.40", true, true);
        php.kind = ComponentKind::Php;
        assert_eq!(
            section_text(&php, &group_title(&php)),
            "PHP 5.6 · end of life since 2018"
        );
        let mut mariadb = node("10.6.28", true, true);
        mariadb.kind = ComponentKind::Mariadb;
        assert_eq!(
            section_text(&mariadb, &group_title(&mariadb)),
            "MariaDB 10.6 · end of life"
        );
        let mut composer = node("2.2.33", true, true);
        composer.kind = ComponentKind::Composer;
        assert_eq!(
            section_text(&composer, &group_title(&composer)),
            "Composer 2.2 · end of life"
        );
        let mut postgresql = node("14.25", true, true);
        postgresql.kind = ComponentKind::Postgresql;
        assert_eq!(
            section_text(&postgresql, &group_title(&postgresql)),
            "PostgreSQL 14 · end of life"
        );
        let mut bun = node("1.3.14", true, false);
        bun.kind = ComponentKind::Bun;
        assert_eq!(section_text(&bun, &group_title(&bun)), "Bun 1.3");
    }

    /// A Node.js row shows its LTS code name, and nothing for a major that is not LTS, never
    /// "archives" or "current release".
    #[test]
    fn node_rows_show_only_their_lts_code_name() {
        let mut hydrogen = node("18.20.8", true, true);
        hydrogen.note = Some("Hydrogen".to_owned());
        let current = node("25.9.0", false, false);
        let old = node("17.9.1", true, true);
        let row = |release| Row {
            release,
            installed: false,
            task: None,
        };
        let list = vec![row(&current), row(&hydrogen), row(&old)];
        assert_eq!(note(&list[0], &list), "");
        assert_eq!(note(&list[1], &list), "Hydrogen");
        assert_eq!(note(&list[2], &list), "");
    }

    /// The CA bundle that a PHP install started shows its progress and Cancel on the PHP tab,
    /// where its checkbox was.
    #[test]
    fn the_running_ca_bundle_download_is_found_with_its_release() {
        let bundle = Release {
            kind: ComponentKind::CaBundle,
            version: "2026-11-05".to_owned(),
            build: String::new(),
            urls: vec!["https://curl.se/ca/cacert-2026-11-05.pem".to_owned()],
            sha256: None,
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Arch::X64,
            size: Some(230_000),
            archive: pendevo_core::catalog::ArchiveKind::File,
            root: None,
            skip: Vec::new(),
            file_name: Some("cacert.pem".to_owned()),
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        };
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = vec![bundle];
        assert!(ca_bundle_download(&snapshot).is_none());
        snapshot.tasks.push(Task {
            id: 3,
            kind: TaskKind::Install {
                kind: ComponentKind::CaBundle,
                version: "2026-11-05".to_owned(),
                arch: Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        });
        let (task, release) = ca_bundle_download(&snapshot).unwrap();
        assert_eq!(task.id, 3);
        assert_eq!(release.version, "2026-11-05");
    }
}
