// 3.2, 3.2c, 3.2d: Components.

//! The Components page (design updates B, C and E): the builds in `<data>\bin`, one row each,
//! with tabs per component on the left. PHP rows are grouped by series with the Xdebug of the
//! series below them; folders that cannot be used come first under NEEDS ATTENTION. Remove
//! is greyed out while a project, an instance or the Web proxy uses the build. MongoDB Shell
//! and MongoDB Database Tools, which PenDevo installs for MongoDB, are listed in the MongoDB tab
//! under their own titles.
//!
//! Check for new versions reads every official source at the same time (roadmap 22.8a, design
//! updates AT): the button counts the sources done, each tab shows a spinner until its source
//! is read, then how many new versions it found (until the tab is opened), or a warning when
//! it could not be read; the open tab then says why, with Try again.

use std::cmp::Ordering;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Galley, Layout, Margin, Pos2, Rect,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, InstalledComponent, OpenTarget, Snapshot, SourceState, Task, TaskKind,
    TaskState, VersionCheck,
};
use pendevo_core::builds::detect::Health;
use pendevo_core::builds::vcruntime::DOWNLOAD_PAGE;
use pendevo_core::builds::{Arch, main_file_name, series};
use pendevo_core::catalog::{ComponentKind, Release, compare_versions};
use pendevo_core::project::Runtime;
use std::sync::Arc;

use crate::app::{Dialog, UiState};
use crate::ui::format::{self, now_ms};
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// The components that have a tab, in the order of the tabs.
const TABS: [ComponentKind; 16] = [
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

/// Width of the tab list on the left.
const TAB_WIDTH: f32 = 150.0;
/// Height of one tab.
const TAB_HEIGHT: f32 = 32.0;
/// Space between the tab list's frame line and its tabs.
const TAB_FRAME_PADDING: i8 = 3;
/// Width of the Folder (folder name over version and build), Size and actions columns; Used
/// by takes the rest.
const FOLDER_WIDTH: f32 = 220.0;
const SIZE_WIDTH: f32 = 52.0;
const ACTIONS_WIDTH: f32 = 112.0;
/// Space between columns and at the sides of the table.
const COLUMN_GAP: f32 = 10.0;
const SIDE_PADDING: f32 = 12.0;
/// Height of a build row (folder name line and version line) and of a single-line row.
const BUILD_ROW_HEIGHT: f32 = 42.0;
const LINE_ROW_HEIGHT: f32 = 40.0;
/// Height of a section title row (NEEDS ATTENTION, PHP 8.4).
const SECTION_HEIGHT: f32 = 25.0;
/// Height of the column titles.
const HEADER_HEIGHT: f32 = 30.0;
/// Indent of an Xdebug row under its PHP series.
const CHILD_INDENT: f32 = 28.0;
/// Width of the progress bar of a download.
const BAR_WIDTH: f32 = 96.0;

/// What the Components page remembers between frames.
#[derive(Debug, Clone, Default)]
pub struct ComponentsState {
    /// The selected tab; `None` is All.
    pub tab: Option<ComponentKind>,
    /// The text of the search box.
    pub search: String,
    /// The sources whose new versions were seen, with the check they come from: a tab shows
    /// "N new" until it is opened.
    pub seen: Vec<(ComponentKind, u64)>,
}

/// What a tab shows of Check for new versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabCheck {
    /// Not checked, up to date, or new versions already seen.
    Nothing,
    /// Its source is being read.
    Checking,
    /// Versions PenDevo did not list before, not seen yet.
    New(usize),
    /// Its source could not be read; the reasons, one per source.
    Failed(Vec<(ComponentKind, String)>),
}

/// Returns the components whose versions a tab shows: its own, and for MongoDB also MongoDB
/// Shell and MongoDB Database Tools.
///
/// * `tab` - the tab's component.
fn tab_kinds(tab: ComponentKind) -> Vec<ComponentKind> {
    ComponentKind::ALL
        .into_iter()
        .filter(|kind| tab_of(*kind) == Some(tab))
        .collect()
}

/// Returns what a tab shows of Check for new versions: a spinner while one of its sources is
/// read, else a warning when one failed, else the new versions not seen yet.
///
/// * `check` - the sources' results.
/// * `tab` - the tab's component.
/// * `seen` - the sources whose new versions were seen.
pub fn tab_check(
    check: &VersionCheck,
    tab: ComponentKind,
    seen: &[(ComponentKind, u64)],
) -> TabCheck {
    let mut checking = false;
    let mut failed = Vec::new();
    let mut new = 0;
    for kind in tab_kinds(tab) {
        let Some(source) = check.source(kind) else {
            continue;
        };
        match &source.state {
            SourceState::Checking => checking = true,
            SourceState::Failed { reason, .. } => failed.push((kind, reason.clone())),
            SourceState::Done { new_versions, .. } => {
                if !seen.contains(&(kind, source.run)) {
                    new += new_versions.len();
                }
            }
        }
    }
    if checking {
        TabCheck::Checking
    } else if !failed.is_empty() {
        TabCheck::Failed(failed)
    } else if new > 0 {
        TabCheck::New(new)
    } else {
        TabCheck::Nothing
    }
}

/// Marks a tab's new versions as seen.
///
/// * `state` - the page's state.
/// * `check` - the sources' results.
/// * `tab` - the tab that was opened.
fn mark_seen(state: &mut ComponentsState, check: &VersionCheck, tab: ComponentKind) {
    for kind in tab_kinds(tab) {
        if let Some(source) = check.source(kind)
            && !state.seen.contains(&(kind, source.run))
        {
            state.seen.push((kind, source.run));
        }
    }
}

/// Returns the running install task of a build: the x64 and x86 builds of one version are
/// different tasks.
///
/// * `snapshot` - the tasks.
/// * `kind` - the component.
/// * `version` - the version.
/// * `arch` - the processor of the build.
pub fn install_task<'a>(
    snapshot: &'a Snapshot,
    kind: ComponentKind,
    version: &str,
    arch: Arch,
) -> Option<&'a Task> {
    snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Install { kind: task_kind, version: task_version, arch: task_arch }
                if *task_kind == kind && task_version == version && *task_arch == arch)
    })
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

/// One line of the table.
enum Line<'a> {
    /// A section title: NEEDS ATTENTION, INSTALLING, PHP 8.4, MySQL.
    Section { title: String, attention: bool },
    /// A build folder.
    Build(&'a InstalledComponent),
    /// The Xdebug of a PHP series.
    Xdebug(XdebugRow),
    /// A download that is running.
    Download(&'a Task),
    /// Nothing to show.
    Empty(String),
}

/// The Xdebug row under a PHP series.
struct XdebugRow {
    series: String,
    version: String,
    /// The PHP builds of the series that have Xdebug, and how many builds the series has.
    with_xdebug: usize,
    builds: usize,
    /// Projects of the series that have Xdebug on.
    on_in: Vec<String>,
}

/// Returns the tab a component's builds are listed in: its own, or MongoDB for MongoDB Shell
/// and MongoDB Database Tools, which PenDevo installs for MongoDB. The CA bundle has none.
///
/// * `kind` - the component.
fn tab_of(kind: ComponentKind) -> Option<ComponentKind> {
    match kind {
        ComponentKind::Mongosh | ComponentKind::MongodbTools => Some(ComponentKind::Mongodb),
        _ if TABS.contains(&kind) => Some(kind),
        _ => None,
    }
}

/// Returns whether a component's builds are listed under a tab; `None` is All.
///
/// * `tab` - the selected tab.
/// * `kind` - the component.
fn in_tab(tab: Option<ComponentKind>, kind: ComponentKind) -> bool {
    match tab_of(kind) {
        Some(own) => tab.is_none_or(|selected| selected == own),
        None => false,
    }
}

/// Returns whether a build is in the selected tab and matches the search.
///
/// * `state` - the tab and the search text.
/// * `build` - the build.
fn shown(state: &ComponentsState, build: &InstalledComponent) -> bool {
    if !in_tab(state.tab, build.kind) {
        return false;
    }
    matches_search(
        &state.search,
        build.kind,
        &build.version,
        &build.folder_name,
    )
}

/// Returns whether every word of the search is in the component's name, version or folder.
///
/// * `search` - what the user typed, such as "php 8.4" or "24.11".
/// * `kind` - the component.
/// * `version` - the version.
/// * `folder_name` - the folder name.
fn matches_search(search: &str, kind: ComponentKind, version: &str, folder_name: &str) -> bool {
    let haystack = format!(
        "{} {} {} {}",
        kind.display_name(),
        kind.folder_name(),
        version,
        folder_name
    )
    .to_lowercase();
    search
        .to_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

/// Returns the builds that cannot be used: they go under NEEDS ATTENTION.
///
/// * `build` - the build.
fn needs_attention(build: &InstalledComponent) -> bool {
    build.health != Health::Ready || build.id.is_none()
}

/// Returns the group title of a usable build: "PHP 8.4" for PHP, the component name otherwise.
///
/// * `build` - the build.
fn group_title(build: &InstalledComponent) -> String {
    if build.kind == ComponentKind::Php {
        format!("PHP {}", series(&build.version))
    } else {
        build.kind.display_name().to_owned()
    }
}

/// Returns the projects that have Xdebug on and run on one of the given builds.
///
/// * `snapshot` - the projects.
/// * `builds` - PHP builds.
fn xdebug_users(snapshot: &Snapshot, builds: &[&InstalledComponent]) -> Vec<String> {
    let mut names = Vec::new();
    for view in &snapshot.projects {
        let project = &view.project;
        let Runtime::Php(php) = &project.runtime else {
            continue;
        };
        if !project.xdebug {
            continue;
        }
        let Some(build) = snapshot.components.build(ComponentKind::Php, &php.php) else {
            continue;
        };
        if builds
            .iter()
            .any(|candidate| candidate.folder == build.folder)
        {
            names.push(project.name.to_string());
        }
    }
    names
}

/// Builds the lines of the table for the selected tab.
///
/// * `snapshot` - builds, projects and tasks.
/// * `state` - the tab and the search text.
fn lines<'a>(snapshot: &'a Snapshot, state: &ComponentsState) -> Vec<Line<'a>> {
    let mut builds: Vec<&InstalledComponent> = snapshot
        .components
        .installed
        .iter()
        .filter(|build| shown(state, build))
        .collect();
    builds.sort_by(|first, second| {
        let first_tab = TABS
            .iter()
            .position(|kind| Some(*kind) == tab_of(first.kind));
        let second_tab = TABS
            .iter()
            .position(|kind| Some(*kind) == tab_of(second.kind));
        first_tab
            .cmp(&second_tab)
            .then_with(|| first.kind.cmp(&second.kind))
            .then_with(|| newest_first(&first.version, &second.version))
            .then_with(|| first.added_by_hand.cmp(&second.added_by_hand))
            .then_with(|| first.folder_name.cmp(&second.folder_name))
    });
    let mut result: Vec<Line<'a>> = Vec::new();

    let downloads: Vec<&Task> = snapshot
        .tasks
        .iter()
        .filter(|task| {
            task.state == TaskState::Running
                && matches!(&task.kind, TaskKind::Install { kind, version, .. }
                    if in_tab(state.tab, *kind)
                        && matches_search(&state.search, *kind, version, ""))
        })
        .collect();
    if !downloads.is_empty() {
        result.push(Line::Section {
            title: format!("INSTALLING · {}", downloads.len()),
            attention: false,
        });
        for task in downloads {
            result.push(Line::Download(task));
        }
    }

    let attention: Vec<&InstalledComponent> = builds
        .iter()
        .copied()
        .filter(|build| needs_attention(build))
        .collect();
    if !attention.is_empty() {
        result.push(Line::Section {
            title: format!("NEEDS ATTENTION · {}", attention.len()),
            attention: true,
        });
        for build in attention {
            result.push(Line::Build(build));
        }
    }

    let usable: Vec<&InstalledComponent> = builds
        .iter()
        .copied()
        .filter(|build| !needs_attention(build))
        .collect();
    let mut index = 0;
    while index < usable.len() {
        let title = group_title(usable[index]);
        let mut group: Vec<&InstalledComponent> = Vec::new();
        while index < usable.len() && group_title(usable[index]) == title {
            group.push(usable[index]);
            index += 1;
        }
        result.push(Line::Section {
            title,
            attention: false,
        });
        for build in &group {
            result.push(Line::Build(build));
        }
        if group[0].kind == ComponentKind::Php
            && let Some(row) = xdebug_row(snapshot, &group)
        {
            result.push(Line::Xdebug(row));
        }
    }

    if result.is_empty() {
        let text = if state.search.trim().is_empty() {
            match state.tab {
                Some(kind) => format!(
                    "No {} builds yet. Install one, or copy an unzipped build into bin\\{} and press Rescan.",
                    kind.display_name(),
                    kind.folder_name()
                ),
                None => "Nothing installed yet. Press + Install component.".to_owned(),
            }
        } else {
            format!("No build matches “{}”.", state.search.trim())
        };
        result.push(Line::Empty(text));
    }
    result
}

/// Returns the Xdebug row of a PHP series, when one of its builds has Xdebug.
///
/// * `snapshot` - the projects.
/// * `group` - the usable builds of the series.
fn xdebug_row(snapshot: &Snapshot, group: &[&InstalledComponent]) -> Option<XdebugRow> {
    let with: Vec<&InstalledComponent> = group
        .iter()
        .copied()
        .filter(|build| build.xdebug.is_some())
        .collect();
    let newest = with
        .iter()
        .filter_map(|build| build.xdebug.clone())
        .max_by(|first, second| compare_versions(first, second))?;
    Some(XdebugRow {
        series: series(&group[0].version),
        version: series(&newest),
        with_xdebug: with.len(),
        builds: group.len(),
        on_in: xdebug_users(snapshot, &with),
    })
}

/// Counts the rows of each tab: builds, plus the Xdebug rows under PHP.
///
/// * `snapshot` - builds and projects.
///
/// Returns the count and the builds that need attention, per tab, in the order of `TABS`.
fn tab_counts(snapshot: &Snapshot) -> Vec<(usize, usize)> {
    let mut counts = Vec::new();
    for kind in TABS {
        let state = ComponentsState {
            tab: Some(kind),
            search: String::new(),
            seen: Vec::new(),
        };
        let mut rows = 0;
        let mut attention = 0;
        for line in lines(snapshot, &state) {
            match line {
                Line::Build(build) => {
                    rows += 1;
                    if needs_attention(build) {
                        attention += 1;
                    }
                }
                Line::Xdebug(_) => rows += 1,
                _ => {}
            }
        }
        counts.push((rows, attention));
    }
    counts
}

/// Returns a total size: "2.1 GB", or megabytes below 1 GB.
///
/// * `bytes` - the size in bytes.
fn total_size(bytes: u64) -> String {
    let gigabytes = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gigabytes >= 1.0 {
        format!("{gigabytes:.1} GB")
    } else {
        format::file_size(bytes)
    }
}

/// Lays out text on one line, cut with "…" when it is wider than the space.
///
/// * `ui` - for the fonts.
/// * `parts` - each part's text, font and colour.
/// * `max_width` - the space.
fn one_line(ui: &Ui, parts: &[(&str, FontId, Color32)], max_width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::default();
    for (text, font, color) in parts {
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), *color));
    }
    job.wrap = egui::text::TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

/// Draws the Components page.
///
/// * `ui` - the central panel.
/// * `state` - the tab, the search and for opening Install component.
/// * `snapshot` - builds, projects and tasks.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let full = ui.max_rect();
    let rect = Rect::from_min_max(
        Pos2::new(full.left() + 32.0, full.top() + 24.0),
        Pos2::new(full.right() - 32.0, full.bottom() - 16.0),
    );
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut page;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let components = &snapshot.components;
    let all_builds: Vec<&InstalledComponent> = components
        .installed
        .iter()
        .filter(|build| tab_of(build.kind).is_some())
        .collect();
    let total: u64 = all_builds.iter().map(|build| build.size_bytes).sum();
    pen::text_and_buttons(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if ui.add(PenButton::primary("+ Install component")).clicked() {
                state.dialog = Some(Dialog::InstallComponent(state.components.tab));
            }
            let check = if components.refreshing {
                let (done, total) = components.check.progress();
                let text = if total > 0 {
                    format!("Checking… {done} of {total}")
                } else {
                    "Checking…".to_owned()
                };
                PenButton::new(text).enabled(false)
            } else {
                PenButton::new("Check for new versions")
            };
            if ui.add(check).clicked() {
                core.send(Command::RefreshCatalog { kinds: Vec::new() });
            }
            let refresh = snapshot.tasks.iter().find(|task| {
                task.state == TaskState::Running && task.kind == TaskKind::RefreshCatalog
            });
            if let Some(task) = refresh {
                cancel::link(ui, &mut state.cancelling, core, task.id, 12.0);
            }
        },
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                pen::text(ui, "Components", theme.bold(24.0), theme.ink);
                ui.add_space(2.0);
                let rest = format!(
                    " · {} · {}",
                    format::plural(all_builds.len() as u64, "build"),
                    total_size(total)
                );
                pen::spans(
                    ui,
                    &[
                        ("Installed on this PC, in ", theme.body(13.0), theme.muted),
                        ("<data>\\bin", theme.mono(13.0), theme.muted),
                        (&rest, theme.body(13.0), theme.muted),
                    ],
                );
            });
        },
    );
    ui.add_space(14.0);
    let body = Rect::from_min_max(ui.cursor().min, rect.max);
    let tabs_rect = Rect::from_min_size(body.min, Vec2::new(TAB_WIDTH, body.height()));
    tabs(ui, tabs_rect, state, snapshot);
    let right = Rect::from_min_max(
        Pos2::new(body.left() + TAB_WIDTH + 16.0, body.top()),
        body.max,
    );
    let mut column = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(Layout::top_down(Align::Min)),
    );
    column.spacing_mut().item_spacing = Vec2::ZERO;
    builds_column(&mut column, state, snapshot, core);
}

/// Draws the tab list: All and one tab per component, with counts and a red badge for the
/// builds that need attention.
///
/// * `ui` - the page.
/// * `rect` - the space of the list.
/// * `state` - the selected tab.
/// * `snapshot` - builds, for the counts.
fn tabs(ui: &mut Ui, rect: Rect, state: &mut UiState, snapshot: &Snapshot) {
    let counts = tab_counts(snapshot);
    let all_count: usize = counts.iter().map(|(rows, _)| rows).sum();
    let check = &snapshot.components.check;
    let mut entries: Vec<(Option<ComponentKind>, &str, usize, usize, TabCheck)> =
        vec![(None, "All", all_count, 0, TabCheck::Nothing)];
    for (index, kind) in TABS.iter().enumerate() {
        let (rows, attention) = counts[index];
        let shown = tab_check(check, *kind, &state.components.seen);
        entries.push((Some(*kind), kind.display_name(), rows, attention, shown));
    }
    // The tabs scroll inside a frame like the table's when they do not fit (design updates
    // AO.11).
    let theme = theme();
    let radius = CornerRadius::same(8);
    ui.painter().rect_filled(rect, radius, theme.surface);
    let inside = rect.shrink(1.0);
    let mut list = ui.new_child(
        UiBuilder::new()
            .max_rect(inside)
            .layout(Layout::top_down(Align::Min)),
    );
    list.set_clip_rect(inside.intersect(ui.clip_rect()));
    ScrollArea::vertical()
        .id_salt("components-tabs")
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin::same(TAB_FRAME_PADDING))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                    let width = ui.available_width();
                    for (kind, label, count, attention, shown) in entries {
                        let (tab_rect, response) =
                            ui.allocate_exact_size(Vec2::new(width, TAB_HEIGHT), Sense::click());
                        let response = response.accessible_name(label);
                        if response.clicked() {
                            state.components.tab = kind;
                            if let Some(kind) = kind {
                                mark_seen(&mut state.components, check, kind);
                            }
                        }
                        let look = TabLook {
                            label,
                            count,
                            attention,
                            check: &shown,
                            selected: state.components.tab == kind,
                            hovered: response.hovered(),
                        };
                        paint_tab(ui, tab_rect, &look);
                        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                        match &shown {
                            TabCheck::Failed(reasons) => {
                                let lines: Vec<String> = reasons
                                    .iter()
                                    .map(|(kind, reason)| {
                                        format!(
                                            "Could not check {} versions: {reason}",
                                            kind.display_name()
                                        )
                                    })
                                    .collect();
                                response.on_hover_text(lines.join("\n"));
                            }
                            TabCheck::New(count) => {
                                response.on_hover_text(format!(
                                    "{} new {} to install",
                                    count,
                                    if *count == 1 { "version" } else { "versions" }
                                ));
                            }
                            _ => {}
                        }
                    }
                });
        });
    ui.painter()
        .rect_stroke(rect, radius, theme.line_stroke(), StrokeKind::Inside);
}

/// How one tab looks.
struct TabLook<'a> {
    /// The component name, or All.
    label: &'a str,
    /// The rows in the tab.
    count: usize,
    /// The builds that need attention; 0 hides the badge.
    attention: usize,
    /// What it shows of Check for new versions.
    check: &'a TabCheck,
    /// The tab is open.
    selected: bool,
    /// The pointer is over it.
    hovered: bool,
}

/// Paints one tab: its name, the count, the red badge of builds that need attention, and
/// left of them what Check for new versions found (a spinner, "2 new" or a warning).
///
/// * `ui` - the page.
/// * `rect` - the tab.
/// * `look` - what it shows.
fn paint_tab(ui: &mut Ui, rect: Rect, look: &TabLook<'_>) {
    let theme = theme();
    let painter = ui.painter().clone();
    if look.selected {
        painter.rect_filled(rect, CornerRadius::same(6), theme.chip);
    } else if look.hovered {
        painter.rect_filled(rect, CornerRadius::same(6), theme.subtle);
    }
    let font = if look.selected {
        theme.bold(13.0)
    } else {
        theme.body(13.0)
    };
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        look.label,
        font,
        theme.ink,
    );
    let count_rect = painter.text(
        Pos2::new(rect.right() - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        look.count.to_string(),
        theme.body(11.0),
        theme.disabled,
    );
    let mut right = count_rect.left() - 6.0;
    if look.attention > 0 {
        let badge = painter.layout_no_wrap(
            look.attention.to_string(),
            theme.bold(10.0),
            theme.on_primary,
        );
        let width = badge.size().x + 10.0;
        let badge_rect = Rect::from_min_size(
            Pos2::new(right - width, rect.center().y - 8.0),
            Vec2::new(width, 16.0),
        );
        painter.rect_filled(badge_rect, CornerRadius::same(8), theme.error_dot);
        painter.galley(
            badge_rect.center() - badge.size() / 2.0,
            badge,
            theme.on_primary,
        );
        right = badge_rect.left() - 5.0;
    }
    match look.check {
        TabCheck::Nothing => {}
        TabCheck::Checking => {
            let spinner_rect =
                Rect::from_center_size(Pos2::new(right - 6.0, rect.center().y), Vec2::splat(12.0));
            let mut cell = ui.new_child(
                UiBuilder::new()
                    .max_rect(spinner_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            pen::spinner(&mut cell, 12.0, theme.primary);
        }
        TabCheck::New(count) => {
            let pill = painter.layout_no_wrap(
                format!("{count} new"),
                theme.bold(10.0),
                theme.primary_dark,
            );
            let width = pill.size().x + 10.0;
            let pill_rect = Rect::from_min_size(
                Pos2::new(right - width, rect.center().y - 8.0),
                Vec2::new(width, 16.0),
            );
            painter.rect_filled(pill_rect, CornerRadius::same(8), theme.primary_tint);
            painter.galley(
                pill_rect.center() - pill.size() / 2.0,
                pill,
                theme.primary_dark,
            );
        }
        TabCheck::Failed(_) => {
            painter.text(
                Pos2::new(right, rect.center().y),
                Align2::RIGHT_CENTER,
                icon::WARNING,
                theme.body(14.0),
                theme.warn_text,
            );
        }
    }
}

/// Draws the right column: search, Open folder and Rescan, the hint, the table and the
/// footer.
///
/// * `ui` - the column.
/// * `state` - the tab and the search.
/// * `snapshot` - builds, projects and tasks.
/// * `core` - for sending commands.
fn builds_column(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let width = ui.available_width();
    let bottom = ui.max_rect().bottom();
    let (toolbar_rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    toolbar(ui, toolbar_rect, state, snapshot, core);
    if let Some(kind) = state.components.tab {
        if let TabCheck::Failed(reasons) =
            tab_check(&snapshot.components.check, kind, &state.components.seen)
        {
            ui.add_space(8.0);
            check_failed(ui, &reasons, snapshot.components.refreshing, core);
        }
        ui.add_space(8.0);
        hint(ui, kind);
    }
    ui.add_space(8.0);
    let footer = "Remove deletes the build folder and is greyed out while a project, an instance or the Web proxy uses it; hover it to see who.";
    let footer_galley =
        ui.painter()
            .layout(footer.to_owned(), theme.body(12.0), theme.muted, width);
    let footer_height = footer_galley.size().y;
    let table_bottom = bottom - footer_height - 8.0;
    let table_rect = Rect::from_min_max(
        ui.cursor().min,
        Pos2::new(ui.cursor().min.x + width, table_bottom),
    );
    table(ui, table_rect, state, snapshot, core);
    ui.painter().galley(
        Pos2::new(table_rect.left(), table_bottom + 8.0),
        footer_galley,
        theme.muted,
    );
}

/// Draws the search box, Open bin folder and Rescan.
///
/// * `ui` - the column.
/// * `rect` - the toolbar's space.
/// * `state` - the search text and the tab.
/// * `snapshot` - the bin folder.
/// * `core` - for sending commands.
fn toolbar(ui: &mut Ui, rect: Rect, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let components = &snapshot.components;
    let mut buttons = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    buttons.spacing_mut().item_spacing.x = 8.0;
    let (folder, label) = match state.components.tab {
        Some(kind) => (
            components.bin.join(kind.folder_name()),
            format!("bin\\{}", kind.folder_name()),
        ),
        None => (components.bin.clone(), "bin".to_owned()),
    };
    let rescan = if components.scanning {
        PenButton::new("Scanning…").enabled(false)
    } else {
        PenButton::new("Rescan")
    };
    let rescan = buttons
        .add(rescan.size(ButtonSize::ToolbarSmall))
        .on_hover_text(format!("Look for builds you copied into {label}"));
    if rescan.clicked() {
        core.send(Command::RescanComponents);
    }
    let open = buttons
        .add(
            PenButton::new(format!("Open {label}"))
                .icon(icon::FOLDER)
                .size(ButtonSize::ToolbarSmall),
        )
        .on_hover_text(format!("Open <data>\\{label} in Explorer"));
    if open.clicked() {
        core.send(Command::Open(OpenTarget::Folder(folder)));
    }
    let search_right = buttons.min_rect().left() - 8.0;
    let search_rect = Rect::from_min_max(rect.min, Pos2::new(search_right, rect.bottom()));
    ui.painter().rect(
        search_rect,
        CornerRadius::same(theme.radius_control),
        theme.surface,
        Stroke::new(theme.stroke_control, theme.control),
        StrokeKind::Inside,
    );
    ui.painter().text(
        Pos2::new(search_rect.left() + 17.0, search_rect.center().y),
        Align2::CENTER_CENTER,
        icon::MAGNIFYING_GLASS,
        theme.body(14.0),
        theme.muted,
    );
    let field_rect = Rect::from_min_max(
        Pos2::new(search_rect.left() + 30.0, search_rect.top() + 1.0),
        Pos2::new(search_rect.right() - 8.0, search_rect.bottom() - 1.0),
    );
    let mut field = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field
        .add(
            egui::TextEdit::singleline(&mut state.components.search)
                .frame(egui::Frame::NONE)
                .hint_text(
                    egui::RichText::new("Find a component or version, e.g. php 8.4 or 24.11")
                        .color(theme.muted),
                )
                .font(theme.body(13.0))
                .text_color(theme.ink)
                .margin(Margin::ZERO)
                .align(Align2::LEFT_CENTER)
                .min_size(field_rect.size())
                .desired_width(field_rect.width()),
        )
        .accessible_name("Find a component or version");
}

/// Draws the amber box of a source that could not be read: why, and Try again for it.
///
/// * `ui` - the column.
/// * `reasons` - each failed source and why.
/// * `refreshing` - a check runs, so Try again waits.
/// * `core` - for sending commands.
fn check_failed(
    ui: &mut Ui,
    reasons: &[(ComponentKind, String)],
    refreshing: bool,
    core: &CoreHandle,
) {
    let theme = theme();
    pen::warn_box(Margin::symmetric(10, 7))
        .corner_radius(CornerRadius::same(theme.radius_control))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            pen::text_and_buttons(
                ui,
                |ui| {
                    let button = PenButton::new("Try again")
                        .size(ButtonSize::Row)
                        .enabled(!refreshing);
                    if ui.add(button).clicked() {
                        let kinds = reasons.iter().map(|(kind, _)| *kind).collect();
                        core.send(Command::RefreshCatalog { kinds });
                    }
                },
                |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (kind, reason) in reasons {
                            pen::spans(
                                ui,
                                &[
                                    (
                                        &format!(
                                            "Could not check {} versions: ",
                                            kind.display_name()
                                        ),
                                        theme.bold(12.0),
                                        theme.warn_text,
                                    ),
                                    (reason, theme.body(12.0), theme.warn_text),
                                ],
                            );
                        }
                    });
                },
            );
        });
}

/// Draws the grey hint on how to add a build by hand.
///
/// * `ui` - the column.
/// * `kind` - the selected component.
fn hint(ui: &mut Ui, kind: ComponentKind) {
    let theme = theme();
    let folder = format!("bin\\{}", kind.folder_name());
    let first = if kind == ComponentKind::Adminer {
        "Copy a folder with adminer.php into ".to_owned()
    } else {
        format!("Copy an unzipped {} build into ", kind.display_name())
    };
    let mut parts: Vec<(&str, FontId, Color32)> = vec![
        (&first, theme.body(12.0), theme.ink2),
        (&folder, theme.mono(12.0), theme.ink2),
        (
            " and press Rescan; it is picked up with its folder name as is.",
            theme.body(12.0),
            theme.ink2,
        ),
    ];
    if kind == ComponentKind::Php {
        parts.push((
            " Copy only the PHP folder (e.g. ",
            theme.body(12.0),
            theme.ink2,
        ));
        parts.push(("xampp\\php", theme.mono(12.0), theme.ink2));
        parts.push(("), not all of xampp.", theme.body(12.0), theme.ink2));
    }
    pen::subtle_box(Margin::symmetric(10, 7))
        .corner_radius(CornerRadius::same(theme.radius_control))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            pen::spans(ui, &parts);
        });
}

/// Draws the table: column titles and the lines, scrolling.
///
/// * `ui` - the column.
/// * `rect` - the table's space.
/// * `state` - the tab and the search.
/// * `snapshot` - builds, projects and tasks.
/// * `core` - for sending commands.
fn table(ui: &mut Ui, rect: Rect, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let radius = CornerRadius::same(8);
    ui.painter().rect_filled(rect, radius, theme.surface);
    let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEADER_HEIGHT));
    ui.painter().rect_filled(
        header,
        CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        theme.subtle,
    );
    let columns = Columns::new(header, 0.0);
    let font = theme.body(12.0);
    let y = header.center().y;
    let painter = ui.painter();
    painter.text(
        Pos2::new(columns.folder.left(), y),
        Align2::LEFT_CENTER,
        "Folder",
        font.clone(),
        theme.muted,
    );
    painter.text(
        Pos2::new(columns.used_by.left(), y),
        Align2::LEFT_CENTER,
        "Used by",
        font.clone(),
        theme.muted,
    );
    painter.text(
        Pos2::new(columns.size.right(), y),
        Align2::RIGHT_CENTER,
        "Size",
        font,
        theme.muted,
    );
    let list_rect = Rect::from_min_max(Pos2::new(rect.left(), header.bottom()), rect.max);
    let mut list = ui.new_child(
        UiBuilder::new()
            .max_rect(list_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    list.set_clip_rect(list_rect.intersect(ui.clip_rect()));
    ScrollArea::vertical()
        .id_salt("components-builds")
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for line in lines(snapshot, &state.components) {
                match line {
                    Line::Section { title, attention } => section_row(ui, &title, attention),
                    Line::Build(build) => build_row(ui, snapshot, core, build),
                    Line::Xdebug(row) => xdebug_line(ui, core, &row),
                    Line::Download(task) => download_row(ui, core, &mut state.cancelling, task),
                    Line::Empty(text) => empty_row(ui, &text),
                }
            }
        });
    ui.painter()
        .rect_stroke(rect, radius, theme.line_stroke(), StrokeKind::Inside);
}

/// The x ranges of the columns of a row.
struct Columns {
    folder: Rect,
    used_by: Rect,
    size: Rect,
    actions: Rect,
}

impl Columns {
    /// Splits a row into the four columns.
    ///
    /// * `row` - the row.
    /// * `indent` - the space on the left when it is more than the usual 12 points (Xdebug rows).
    fn new(row: Rect, indent: f32) -> Columns {
        let shift = (indent - SIDE_PADDING).max(0.0);
        // An indented row keeps its other columns where the rows above have them.
        let folder_left = row.left() + SIDE_PADDING + shift;
        let used_left = row.left() + SIDE_PADDING + FOLDER_WIDTH + COLUMN_GAP;
        let actions_right = row.right() - SIDE_PADDING;
        let actions_left = actions_right - ACTIONS_WIDTH;
        let size_right = actions_left - COLUMN_GAP;
        let size_left = size_right - SIZE_WIDTH;
        let used_right = (size_left - COLUMN_GAP).max(used_left);
        let span = |left: f32, right: f32| {
            Rect::from_min_max(Pos2::new(left, row.top()), Pos2::new(right, row.bottom()))
        };
        Columns {
            folder: span(folder_left, used_left - COLUMN_GAP),
            used_by: span(used_left, used_right),
            size: span(size_left, size_right),
            actions: span(actions_left, actions_right),
        }
    }
}

/// Takes the space of a row and draws its top line and background.
///
/// * `ui` - the list.
/// * `height` - the row height.
/// * `fill` - the background, if any.
fn take_row(ui: &mut Ui, height: f32, fill: Option<Color32>) -> Rect {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    }
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(theme.stroke_line, theme.divider),
    );
    rect
}

/// Draws a section title: NEEDS ATTENTION · 2, PHP 8.4.
///
/// * `ui` - the list.
/// * `title` - the text.
/// * `attention` - red text on a pink background.
fn section_row(ui: &mut Ui, title: &str, attention: bool) {
    let theme = theme();
    let (fill, color) = if attention {
        (theme.error_row, theme.error_text)
    } else {
        (theme.paper, theme.muted)
    };
    let rect = take_row(ui, SECTION_HEIGHT, Some(fill));
    let mut job = egui::text::LayoutJob::default();
    let mut format = egui::TextFormat::simple(theme.bold(11.0), color);
    format.extra_letter_spacing = 0.44;
    job.append(title, 0.0, format);
    let galley = ui.painter().layout_job(job);
    let pos = Pos2::new(
        rect.left() + SIDE_PADDING,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(pos, galley, color);
}

/// Returns the names shown in Used by and in Remove's hover: projects, instances and the
/// Web proxy.
///
/// * `snapshot` - instances, for their names.
/// * `build` - the build.
fn users(snapshot: &Snapshot, build: &InstalledComponent) -> Vec<String> {
    let mut names = build.used_by_projects.clone();
    for name in &build.used_by_instances {
        let label = snapshot
            .instances
            .iter()
            .find(|view| &view.instance.name == name)
            .map(|view| format::instance_label(&view.instance, &snapshot.components))
            .unwrap_or_else(|| name.clone());
        names.push(label);
    }
    if build.used_by_proxy {
        names.push("Web proxy".to_owned());
    }
    names
}

/// Returns whether a build is the newest usable Adminer, the one the Adminer button opens.
///
/// * `snapshot` - the installed builds.
/// * `build` - an Adminer build.
fn is_newest_adminer(snapshot: &Snapshot, build: &InstalledComponent) -> bool {
    let newest = snapshot
        .components
        .installed
        .iter()
        .filter(|other| other.kind == ComponentKind::Adminer && other.is_usable())
        .map(|other| other.version.as_str())
        .max_by(|first, second| compare_versions(first, second));
    newest == Some(build.version.as_str())
}

/// Returns whether a build is the newest usable Git, the one project terminals get.
///
/// * `snapshot` - the installed builds.
/// * `build` - a Git build.
fn is_newest_git(snapshot: &Snapshot, build: &InstalledComponent) -> bool {
    let newest = snapshot
        .components
        .installed
        .iter()
        .filter(|other| other.kind == ComponentKind::Git && other.is_usable())
        .max_by(|first, second| compare_versions(&first.version, &second.version));
    newest.is_some_and(|newest| newest.folder == build.folder)
}

/// Returns the catalog release of a build's version, for "end of life".
///
/// * `snapshot` - the catalog.
/// * `build` - the build.
fn release_of<'a>(snapshot: &'a Snapshot, build: &InstalledComponent) -> Option<&'a Release> {
    snapshot
        .components
        .catalog
        .iter()
        .find(|release| release.kind == build.kind && release.version == build.version)
}

/// Draws a chip in the Used by column and returns its width.
///
/// * `ui` - the list.
/// * `left` - its left edge.
/// * `center_y` - the middle of the line.
/// * `text` - the label.
/// * `fill` - the background.
/// * `color` - the text colour.
fn paint_chip(ui: &Ui, left: f32, center_y: f32, text: &str, fill: Color32, color: Color32) -> f32 {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(12.0), color);
    let rect = Rect::from_min_size(
        Pos2::new(left, center_y - 10.0),
        Vec2::new(galley.size().x + 16.0, 20.0),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme.radius_chip), fill);
    ui.painter().galley(
        Pos2::new(rect.left() + 8.0, center_y - galley.size().y / 2.0),
        galley,
        color,
    );
    rect.width()
}

/// Returns the line under a build's folder name: "8.4.16 · NTS x64", or "—" when the version
/// is not known.
///
/// * `build` - the build.
///
/// Returns the version and the build words.
fn build_detail(build: &InstalledComponent) -> String {
    let version = if build.version.is_empty() {
        "—"
    } else {
        build.version.as_str()
    };
    if build.build.is_empty() {
        version.to_owned()
    } else {
        format!("{version} · {}", build.build)
    }
}

/// Draws one build: its folder name with the version and build below it, used by or what is
/// wrong, size, Open folder and Remove.
///
/// * `ui` - the list.
/// * `snapshot` - instances and the catalog.
/// * `core` - for Open folder, Remove and Get it.
/// * `build` - the build.
fn build_row(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, build: &InstalledComponent) {
    let theme = theme();
    let attention = needs_attention(build);
    let fill = if attention {
        Some(theme.error_row)
    } else {
        None
    };
    let rect = take_row(ui, BUILD_ROW_HEIGHT, fill);
    let columns = Columns::new(rect, 0.0);
    let line_y = rect.top() + 6.0 + 9.0;
    let detail_y = rect.top() + 6.0 + 22.0;
    let painter = ui.painter().clone();
    let name = one_line(
        ui,
        &[(&build.folder_name, theme.mono(12.0), theme.ink)],
        columns.folder.width(),
    );
    let name_rect = Rect::from_min_size(
        Pos2::new(columns.folder.left(), line_y - name.size().y / 2.0),
        name.size(),
    );
    let full_name =
        ui.painter()
            .layout_no_wrap(build.folder_name.clone(), theme.mono(12.0), theme.ink);
    let name_is_cut = full_name.size().x > columns.folder.width();
    painter.galley(name_rect.min, name, theme.ink);
    if name_is_cut {
        ui.interact(
            name_rect,
            egui::Id::unique(("folder-name", &build.folder)),
            Sense::hover(),
        )
        .on_hover_text(&build.folder_name);
    }
    let detail = one_line(
        ui,
        &[(&build_detail(build), theme.body(11.0), theme.muted)],
        columns.folder.width(),
    );
    painter.galley(
        Pos2::new(columns.folder.left(), detail_y - detail.size().y / 2.0),
        detail,
        theme.muted,
    );
    used_by_cell(ui, snapshot, core, build, columns.used_by, line_y);
    painter.text(
        Pos2::new(columns.size.right(), line_y),
        Align2::RIGHT_CENTER,
        format::file_size(build.size_bytes),
        theme.body(12.0),
        theme.muted,
    );

    let mut actions = ui.new_child(
        UiBuilder::new()
            .max_rect(columns.actions)
            .layout(Layout::right_to_left(Align::Center)),
    );
    actions.spacing_mut().item_spacing.x = 6.0;
    let names = users(snapshot, build);
    let removable = !matches!(build.health, Health::NotRecognised { .. });
    if removable {
        let remove = actions
            .add(
                PenButton::new("Remove")
                    .size(ButtonSize::RowSmall)
                    .enabled(names.is_empty()),
            )
            .accessible_name(format!("Remove {}", build.folder_name));
        let remove = if names.is_empty() {
            if build.used_by_adminer {
                remove.on_hover_text("Stops Adminer first")
            } else {
                remove
            }
        } else {
            remove.on_disabled_hover_text(format!("Used by {}", names.join(", ")))
        };
        if remove.clicked() {
            core.send(Command::RemoveComponent {
                kind: build.kind,
                folder: build.folder_name.clone(),
            });
        }
    }
    let open = actions
        .add(
            PenButton::new("")
                .icon(icon::FOLDER)
                .size(ButtonSize::RowSmall)
                .min_width(30.0),
        )
        .accessible_name("Open folder")
        .on_hover_text(format!(
            "Open bin\\{}\\{} in Explorer",
            build.kind.folder_name(),
            build.folder_name
        ));
    if open.clicked() {
        core.send(Command::Open(OpenTarget::Folder(build.folder.clone())));
    }
}

/// Draws the Used by cell: chips and names, or what is wrong with the build.
///
/// * `ui` - the list.
/// * `snapshot` - instances and the catalog.
/// * `core` - for Get it.
/// * `build` - the build.
/// * `cell` - the column.
/// * `line_y` - the middle of the first line.
fn used_by_cell(
    ui: &mut Ui,
    snapshot: &Snapshot,
    core: &CoreHandle,
    build: &InstalledComponent,
    cell: Rect,
    line_y: f32,
) {
    let theme = theme();
    let body = theme.body(12.0);
    match &build.health {
        Health::CantRun { dll, runtime, arch } => {
            let need = format!(" needs {} {}", runtime.label(), arch.label());
            let first = one_line(
                ui,
                &[
                    ("Can’t run:", theme.bold(12.0), theme.error_text),
                    (&need, body.clone(), theme.ink2),
                    (" · ", body.clone(), theme.ink2),
                ],
                cell.width() - 40.0,
            );
            let first_rect = Rect::from_min_size(
                Pos2::new(cell.left(), line_y - first.size().y / 2.0),
                first.size(),
            );
            ui.painter().galley(first_rect.min, first, theme.ink2);
            if !dll.is_empty() {
                ui.interact(
                    first_rect,
                    egui::Id::unique(("cant-run", &build.folder_name)),
                    Sense::hover(),
                )
                .on_hover_text(format!("{dll} missing"));
            }
            let link = ui
                .painter()
                .layout_no_wrap("Get it".to_owned(), body, theme.primary);
            let link_rect = Rect::from_min_size(
                Pos2::new(first_rect.right(), line_y - link.size().y / 2.0),
                link.size(),
            );
            ui.painter().galley(link_rect.min, link, theme.primary);
            let response = ui
                .interact(
                    link_rect,
                    egui::Id::unique(("get-it", &build.folder_name)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(DOWNLOAD_PAGE);
            if response.clicked() {
                core.send(Command::Open(OpenTarget::Url(DOWNLOAD_PAGE.to_owned())));
            }
        }
        Health::NotRecognised { reason } => {
            let text = format!(" {reason}");
            problem(ui, cell, line_y, "Not recognised:", &text, theme.warn_text);
        }
        Health::VersionUnknown => {
            problem(
                ui,
                cell,
                line_y,
                "Version unknown:",
                " it did not say its version",
                theme.warn_text,
            );
        }
        Health::MainFileMissing => {
            let text = format!(" no {} inside", main_file_name(build.kind));
            problem(ui, cell, line_y, "Missing:", &text, theme.error_text);
        }
        Health::Ready => {
            let mut left = cell.left();
            if build.added_by_hand {
                left += paint_chip(
                    ui,
                    left,
                    line_y,
                    "added by hand",
                    theme.warn_box,
                    theme.warn_text,
                ) + 6.0;
            }
            if release_of(snapshot, build)
                .is_some_and(|release| release.is_end_of_life(&format::today()))
            {
                left += paint_chip(
                    ui,
                    left,
                    line_y,
                    "end of life",
                    theme.error_box,
                    theme.error_text,
                ) + 6.0;
            }
            if let Some(says) = &build.folder_name_says {
                let text = format!("folder name says {says}");
                left += paint_chip(ui, left, line_y, &text, theme.warn_box, theme.warn_text) + 6.0;
            }
            let mut names = users(snapshot, build);
            if build.used_by_adminer {
                names.push("Adminer (open now)".to_owned());
            }
            if build.on_terminal_path {
                names.push("Terminal PATH".to_owned());
            }
            if build.kind == ComponentKind::Git && is_newest_git(snapshot, build) {
                names.push("project terminals".to_owned());
            }
            let text = if !names.is_empty() {
                names.join(", ")
            } else if build.kind == ComponentKind::Git {
                "not used".to_owned()
            } else if build.kind == ComponentKind::Adminer {
                if is_newest_adminer(snapshot, build) {
                    "opens from Databases".to_owned()
                } else {
                    "not used · only the newest opens".to_owned()
                }
            } else {
                "no projects yet".to_owned()
            };
            let galley = one_line(ui, &[(&text, body, theme.ink2)], cell.right() - left);
            ui.painter().galley(
                Pos2::new(left, line_y - galley.size().y / 2.0),
                galley,
                theme.ink2,
            );
        }
    }
}

/// Draws a bold label and the reason, such as "Not recognised: no php-cgi.exe inside".
///
/// * `ui` - the list.
/// * `cell` - the Used by column.
/// * `line_y` - the middle of the line.
/// * `label` - the bold part.
/// * `reason` - the rest.
/// * `color` - the colour of the bold part.
fn problem(ui: &Ui, cell: Rect, line_y: f32, label: &str, reason: &str, color: Color32) {
    let theme = theme();
    let galley = one_line(
        ui,
        &[
            (label, theme.bold(12.0), color),
            (reason, theme.body(12.0), theme.ink2),
        ],
        cell.width(),
    );
    ui.painter().galley(
        Pos2::new(cell.left(), line_y - galley.size().y / 2.0),
        galley,
        theme.ink2,
    );
}

/// Draws the Xdebug row of a PHP series, indented under its builds.
///
/// * `ui` - the list.
/// * `core` - for Remove.
/// * `row` - the series and who has Xdebug on.
fn xdebug_line(ui: &mut Ui, core: &CoreHandle, row: &XdebugRow) {
    let theme = theme();
    let rect = take_row(ui, LINE_ROW_HEIGHT, None);
    let columns = Columns::new(rect, CHILD_INDENT);
    let y = rect.center().y;
    let painter = ui.painter();
    painter.text(
        Pos2::new(columns.folder.left(), y),
        Align2::LEFT_CENTER,
        format!("Xdebug {}", row.version),
        theme.mono(12.0),
        theme.ink2,
    );
    let note = if !row.on_in.is_empty() {
        format!("on in {}", row.on_in.join(", "))
    } else if row.with_xdebug == row.builds && row.builds > 1 {
        format!("shared by every {} build", row.series)
    } else if row.builds > 1 {
        format!(
            "in {} of {} PHP {} builds",
            row.with_xdebug, row.builds, row.series
        )
    } else {
        "off in every project".to_owned()
    };
    let galley = one_line(
        ui,
        &[(&note, theme.body(12.0), theme.ink2)],
        columns.used_by.width(),
    );
    ui.painter().galley(
        Pos2::new(columns.used_by.left(), y - galley.size().y / 2.0),
        galley,
        theme.ink2,
    );
    let mut actions = ui.new_child(
        UiBuilder::new()
            .max_rect(columns.actions)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let remove = actions
        .add(
            PenButton::new("Remove")
                .size(ButtonSize::RowSmall)
                .enabled(row.on_in.is_empty()),
        )
        .accessible_name(format!("Remove Xdebug from PHP {}", row.series));
    let remove = if row.on_in.is_empty() {
        remove.on_hover_text(format!(
            "Delete the Xdebug DLL from every PHP {} build",
            row.series
        ))
    } else {
        remove.on_disabled_hover_text(format!("Used by {}", row.on_in.join(", ")))
    };
    if remove.clicked() {
        core.send(Command::RemoveXdebug {
            series: row.series.clone(),
        });
    }
}

/// Draws a download that is running: version, progress and Cancel (or a greyed Cancelling…
/// once Cancel was clicked).
///
/// * `ui` - the list.
/// * `core` - for Cancel.
/// * `cancelling` - the tasks already asked to cancel.
/// * `task` - the install task.
fn download_row(ui: &mut Ui, core: &CoreHandle, cancelling: &mut Cancelling, task: &Task) {
    let theme = theme();
    let TaskKind::Install { kind, version, .. } = &task.kind else {
        return;
    };
    let rect = take_row(ui, LINE_ROW_HEIGHT, None);
    let columns = Columns::new(rect, 0.0);
    let y = rect.center().y;
    let name = format!("  {}", kind.display_name());
    let label = one_line(
        ui,
        &[
            (version.as_str(), theme.mono(12.0), theme.ink),
            (name.as_str(), theme.body(12.0), theme.muted),
        ],
        columns.folder.width(),
    );
    let painter = ui.painter();
    painter.galley(
        Pos2::new(columns.folder.left(), y - label.size().y / 2.0),
        label,
        theme.ink,
    );
    let fraction = match task.total_bytes {
        Some(total) if total > 0 => (task.done_bytes as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let bar = Rect::from_min_size(
        Pos2::new(columns.used_by.left(), y - 3.0),
        Vec2::new(BAR_WIDTH, 6.0),
    );
    painter.rect_filled(bar, CornerRadius::same(3), theme.line);
    let mut filled = bar;
    filled.set_width(bar.width() * fraction);
    painter.rect_filled(filled, CornerRadius::same(3), theme.primary);
    let step = if task.step.is_empty() {
        "downloading".to_owned()
    } else {
        task.step.to_lowercase()
    };
    let text = format!(
        "{step}… {}% · {}",
        crate::ui::format::percent(fraction),
        format::megabytes(task.done_bytes)
    );
    let galley = one_line(
        ui,
        &[(&text, theme.body(12.0), theme.muted)],
        columns.used_by.width() - BAR_WIDTH - 10.0,
    );
    ui.painter().galley(
        Pos2::new(bar.right() + 10.0, y - galley.size().y / 2.0),
        galley,
        theme.muted,
    );
    let mut actions = ui.new_child(
        UiBuilder::new()
            .max_rect(columns.actions)
            .layout(Layout::right_to_left(Align::Center)),
    );
    if cancelling.is_asked(task.id) {
        actions
            .add(
                PenButton::new("Cancelling…")
                    .size(ButtonSize::RowSmall)
                    .enabled(false),
            )
            .accessible_name(format!("Cancelling {} {version}", kind.display_name()));
    } else if actions
        .add(PenButton::new("Cancel").size(ButtonSize::RowSmall))
        .accessible_name(format!("Cancel {} {version}", kind.display_name()))
        .clicked()
    {
        cancelling.ask(core, task.id);
    }
}

/// Draws the line shown when the tab or the search has no builds.
///
/// * `ui` - the list.
/// * `text` - what to say.
fn empty_row(ui: &mut Ui, text: &str) {
    let theme = theme();
    let rect = take_row(ui, 48.0, None);
    let galley = one_line(
        ui,
        &[(text, theme.body(13.0), theme.muted)],
        rect.width() - SIDE_PADDING * 2.0,
    );
    ui.painter().galley(
        Pos2::new(
            rect.left() + SIDE_PADDING,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        theme.muted,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An installed, usable build.
    fn installed(kind: ComponentKind, version: &str) -> InstalledComponent {
        InstalledComponent {
            kind,
            id: Some(format!("{}-{version}", kind.folder_name())),
            folder_name: format!("{}-{version}", kind.folder_name()),
            folder: std::path::PathBuf::new(),
            version: version.to_owned(),
            build: String::new(),
            added_by_hand: false,
            health: Health::Ready,
            folder_name_says: None,
            xdebug: None,
            php_extensions: Vec::new(),
            pecl_offers: Vec::new(),
            corepack: false,
            size_bytes: 0,
            used_by_projects: Vec::new(),
            used_by_instances: Vec::new(),
            used_by_proxy: false,
            used_by_adminer: false,
            on_terminal_path: false,
        }
    }

    /// Returns the section titles and build versions of a tab, in order.
    fn listed(snapshot: &Snapshot, tab: Option<ComponentKind>) -> Vec<String> {
        let state = ComponentsState {
            tab,
            search: String::new(),
            seen: Vec::new(),
        };
        let mut found = Vec::new();
        for line in lines(snapshot, &state) {
            match line {
                Line::Section { title, .. } => found.push(title),
                Line::Build(build) => found.push(build.version.clone()),
                _ => {}
            }
        }
        found
    }

    /// MongoDB Shell and MongoDB Database Tools are listed in the MongoDB tab, each under its
    /// own title after the MongoDB builds; the CA bundle stays out of every tab.
    #[test]
    fn the_mongodb_helpers_are_listed_in_the_mongodb_tab() {
        let mut snapshot = Snapshot::default();
        snapshot.components.installed = vec![
            installed(ComponentKind::MongodbTools, "100.20.1"),
            installed(ComponentKind::Mongosh, "2.14.3"),
            installed(ComponentKind::Mongodb, "7.0.48"),
            installed(ComponentKind::CaBundle, "2026-11-05"),
            installed(ComponentKind::Mongodb, "8.0.38"),
            installed(ComponentKind::Redis, "8.2.3"),
        ];
        let mongodb = [
            "MongoDB",
            "8.0.38",
            "7.0.48",
            "MongoDB Shell",
            "2.14.3",
            "MongoDB Database Tools",
            "100.20.1",
        ];
        assert_eq!(listed(&snapshot, Some(ComponentKind::Mongodb)), mongodb);
        let mut all = vec!["Redis".to_owned(), "8.2.3".to_owned()];
        all.extend(mongodb.iter().map(|text| (*text).to_owned()));
        assert_eq!(listed(&snapshot, None), all);
        let counts = tab_counts(&snapshot);
        let mongodb_tab = TABS
            .iter()
            .position(|kind| *kind == ComponentKind::Mongodb)
            .unwrap();
        assert_eq!(counts[mongodb_tab], (4, 0));
    }
}
