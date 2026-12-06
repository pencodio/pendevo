// 1.1c, 1.1d, 1.1e: status tab, filters, search and sort of the project list.

//! Which projects the list shows and in what order (spec: MVP features → Filter, search and
//! sort). Choices in one group combine with OR, groups with AND; status and search apply on
//! top.

use std::cmp::Ordering;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Margin, Popup, PopupCloseBehavior, Pos2, Rect, RectAlign,
    Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};
use pendevo_core::api::{Components, ProjectStatus, ProjectView, Snapshot, StatusGroup};
use pendevo_core::catalog::{ComponentKind, compare_versions};
use pendevo_core::project::{JsEngine, Runtime, Template};
use pendevo_core::settings::{ProjectSort, ProjectsView, RuntimeFilter, StatusTab, WebServerKind};

use super::ProjectsState;
use crate::ui::format::{short_version, template_name, web_server_name};
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Project counts for the status tabs and the header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    pub running: usize,
    pub crashed: usize,
    pub stopped: usize,
}

/// Counts the projects in each status group.
///
/// * `projects` - every project.
pub fn counts(projects: &[ProjectView]) -> Counts {
    let mut counts = Counts {
        all: projects.len(),
        ..Counts::default()
    };
    for project in projects {
        match project.status.filter_group() {
            StatusGroup::Running => counts.running += 1,
            StatusGroup::Crashed => counts.crashed += 1,
            StatusGroup::Stopped => counts.stopped += 1,
        }
    }
    counts
}

/// Returns whether a project passes the status tab, the filters and the search.
///
/// * `view` - status tab and filters.
/// * `search` - the search box text.
/// * `project` - the project.
/// * `components` - the installed builds, for the PHP version a build id pins.
pub fn matches(
    view: &ProjectsView,
    search: &str,
    project: &ProjectView,
    components: &Components,
) -> bool {
    matches_status(view.status, project)
        && matches_filters(view, project, components)
        && matches_search(search, project)
}

/// Returns whether a project passes the filter choices only.
///
/// * `view` - the filters.
/// * `project` - the project.
/// * `components` - the installed builds, for the PHP version a build id pins.
pub fn matches_filters(
    view: &ProjectsView,
    project: &ProjectView,
    components: &Components,
) -> bool {
    let runtime_ok = view.runtime.is_empty()
        || view
            .runtime
            .iter()
            .any(|choice| matches_runtime(choice, &project.project.runtime, components));
    let server_ok = view.web_server.is_empty()
        || match &project.project.runtime {
            Runtime::Php(php) => view.web_server.contains(&php.web_server.kind),
            Runtime::Js(_) => false,
        };
    let template_ok = view.template.is_empty() || view.template.contains(&project.project.template);
    runtime_ok && server_ok && template_ok
}

/// Returns whether a project's runtime is one Runtime choice.
///
/// * `choice` - the choice.
/// * `runtime` - the project's runtime.
/// * `components` - the installed builds, for the PHP version a build id pins.
pub fn matches_runtime(choice: &RuntimeFilter, runtime: &Runtime, components: &Components) -> bool {
    match (choice, runtime) {
        (RuntimeFilter::Php, Runtime::Php(_)) => true,
        (RuntimeFilter::PhpVersion(version), Runtime::Php(php)) => {
            short_version(&components.version_of(ComponentKind::Php, &php.php), 2) == *version
        }
        (RuntimeFilter::Node, Runtime::Js(js)) => js.engine == JsEngine::Node,
        (RuntimeFilter::Bun, Runtime::Js(js)) => js.engine == JsEngine::Bun,
        _ => false,
    }
}

/// Returns whether a project belongs under a status tab.
///
/// * `tab` - the open status tab.
/// * `project` - the project.
fn matches_status(tab: StatusTab, project: &ProjectView) -> bool {
    let group = project.status.filter_group();
    match tab {
        StatusTab::All => true,
        StatusTab::Running => group == StatusGroup::Running,
        StatusTab::Crashed => group == StatusGroup::Crashed,
        StatusTab::Stopped => group == StatusGroup::Stopped,
    }
}

/// Returns whether a project's name or domain holds the search text, case-insensitively. An
/// empty search matches every project.
///
/// * `search` - the search box text.
/// * `project` - the project.
fn matches_search(search: &str, project: &ProjectView) -> bool {
    let needle = search.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    project.name().to_lowercase().contains(&needle)
        || project.project.domain.to_lowercase().contains(&needle)
}

/// Returns the projects to show, sorted.
///
/// * `projects` - every project.
/// * `view` - status tab, filters and sort.
/// * `search` - the search box text.
/// * `components` - the installed builds, for the PHP version a build id pins.
pub fn visible<'a>(
    projects: &'a [ProjectView],
    view: &ProjectsView,
    search: &str,
    components: &Components,
) -> Vec<&'a ProjectView> {
    let mut list: Vec<&ProjectView> = projects
        .iter()
        .filter(|project| matches(view, search, project, components))
        .collect();
    list.sort_by(|first, second| compare(view.sort, first, second));
    list
}

/// Returns the order of two projects for a sort; projects that tie are sorted by name.
///
/// * `sort` - the picked sort.
/// * `first` - one project.
/// * `second` - the other project.
fn compare(sort: ProjectSort, first: &ProjectView, second: &ProjectView) -> Ordering {
    let by_name = first.name().cmp(second.name());
    match sort {
        ProjectSort::Name => by_name,
        ProjectSort::Status => status_rank(first.status)
            .cmp(&status_rank(second.status))
            .then(by_name),
        ProjectSort::LastStarted => second
            .last_started_ms
            .unwrap_or(0)
            .cmp(&first.last_started_ms.unwrap_or(0))
            .then(by_name),
    }
}

/// Crashed first, then running, starting, stopped.
fn status_rank(status: ProjectStatus) -> u8 {
    match status {
        ProjectStatus::Crashed => 0,
        ProjectStatus::Running | ProjectStatus::InTerminal => 1,
        ProjectStatus::Starting | ProjectStatus::Stopping => 2,
        ProjectStatus::Stopped | ProjectStatus::NotSetUp => 3,
    }
}

/// Returns the line under the title: "10 projects · 4 running · 1 crashed · 5 stopped".
/// Starting, crashed and not-set-up parts appear only when there are any; projects running
/// in a terminal are counted as running and named in brackets.
///
/// * `projects` - every project.
pub fn count_line(projects: &[ProjectView]) -> String {
    if projects.is_empty() {
        return "No projects yet".to_owned();
    }
    let count = |statuses: &[ProjectStatus]| {
        projects
            .iter()
            .filter(|project| statuses.contains(&project.status))
            .count()
    };
    let in_terminal = count(&[ProjectStatus::InTerminal]);
    let running = count(&[ProjectStatus::Running, ProjectStatus::InTerminal]);
    let starting = count(&[ProjectStatus::Starting, ProjectStatus::Stopping]);
    let crashed = count(&[ProjectStatus::Crashed]);
    let not_set_up = count(&[ProjectStatus::NotSetUp]);
    let stopped = count(&[ProjectStatus::Stopped]);

    let mut parts = vec![crate::ui::format::plural(projects.len() as u64, "project")];
    if in_terminal > 0 {
        parts.push(format!("{running} running ({in_terminal} in a terminal)"));
    } else {
        parts.push(format!("{running} running"));
    }
    if starting > 0 {
        parts.push(format!("{starting} starting"));
    }
    if crashed > 0 {
        parts.push(format!("{crashed} crashed"));
    }
    if not_set_up > 0 {
        parts.push(format!("{not_set_up} not set up"));
    }
    parts.push(format!("{stopped} stopped"));
    parts.join(" · ")
}

/// One choice of the Filter popup with its project count.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice<T> {
    pub value: T,
    pub label: String,
    pub count: usize,
    /// Drawn indented under the choice before it (a PHP version under PHP).
    pub indent: bool,
}

/// Every choice the Filter popup offers, with counts over all projects.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FilterOptions {
    pub runtime: Vec<Choice<RuntimeFilter>>,
    pub web_server: Vec<Choice<WebServerKind>>,
    pub template: Vec<Choice<Template>>,
}

impl FilterOptions {
    /// Builds the choices: PHP and each installed or used PHP version, Node.js, Bun; Apache,
    /// Nginx; every template in use plus the usual ones.
    ///
    /// * `snapshot` - the core's snapshot.
    pub fn new(snapshot: &Snapshot) -> FilterOptions {
        let projects = &snapshot.projects;
        let mut php_versions: Vec<String> = Vec::new();
        for version in snapshot.components.installed_versions(ComponentKind::Php) {
            let short = short_version(&version, 2);
            if !php_versions.contains(&short) {
                php_versions.push(short);
            }
        }
        for project in projects {
            if let Runtime::Php(php) = &project.project.runtime {
                let short = short_version(
                    &snapshot.components.version_of(ComponentKind::Php, &php.php),
                    2,
                );
                if !php_versions.contains(&short) {
                    php_versions.push(short);
                }
            }
        }
        php_versions.sort_by(|first, second| compare_versions(second, first));

        let count_runtime = |choice: &RuntimeFilter| {
            projects
                .iter()
                .filter(|project| {
                    matches_runtime(choice, &project.project.runtime, &snapshot.components)
                })
                .count()
        };
        let mut runtime = vec![Choice {
            value: RuntimeFilter::Php,
            label: "PHP".to_owned(),
            count: count_runtime(&RuntimeFilter::Php),
            indent: false,
        }];
        for version in php_versions {
            let value = RuntimeFilter::PhpVersion(version.clone());
            runtime.push(Choice {
                count: count_runtime(&value),
                value,
                label: format!("PHP {version}"),
                indent: true,
            });
        }
        for (value, label) in [
            (RuntimeFilter::Node, "Node.js"),
            (RuntimeFilter::Bun, "Bun"),
        ] {
            runtime.push(Choice {
                count: count_runtime(&value),
                value,
                label: label.to_owned(),
                indent: false,
            });
        }

        let mut web_server = Vec::new();
        for kind in [WebServerKind::Apache, WebServerKind::Nginx] {
            let count = projects
                .iter()
                .filter(|project| match &project.project.runtime {
                    Runtime::Php(php) => php.web_server.kind == kind,
                    Runtime::Js(_) => false,
                })
                .count();
            web_server.push(Choice {
                value: kind,
                label: web_server_name(kind).to_owned(),
                count,
                indent: false,
            });
        }

        let mut template = Vec::new();
        for value in [
            Template::Blank,
            Template::Joomla,
            Template::WordPress,
            Template::Laravel,
            Template::NextJs,
            Template::Nuxt,
            Template::Vite,
            Template::Existing,
        ] {
            let count = projects
                .iter()
                .filter(|project| project.project.template == value)
                .count();
            if value == Template::Blank && count == 0 {
                continue;
            }
            template.push(Choice {
                value,
                label: template_name(value).to_owned(),
                count,
                indent: false,
            });
        }
        FilterOptions {
            runtime,
            web_server,
            template,
        }
    }
}

/// One chip of the active-filter row.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveChip {
    pub group: &'static str,
    pub label: String,
    pub removal: Removal,
}

/// What × on a chip removes.
#[derive(Debug, Clone, PartialEq)]
pub enum Removal {
    Runtime(RuntimeFilter),
    WebServer(WebServerKind),
    Template(Template),
}

/// Returns the chips of the active-filter row. A group with every choice ticked filters
/// nothing, so its chips are left out.
///
/// * `view` - the ticked choices.
/// * `options` - every choice.
pub fn active_chips(view: &ProjectsView, options: &FilterOptions) -> Vec<ActiveChip> {
    // Groups in the popup's order; choices in the order they were ticked.
    let mut chips = Vec::new();
    if view.runtime.len() < options.runtime.len() {
        for value in &view.runtime {
            if let Some(choice) = options.runtime.iter().find(|choice| choice.value == *value) {
                chips.push(ActiveChip {
                    group: "Runtime",
                    label: choice.label.clone(),
                    removal: Removal::Runtime(value.clone()),
                });
            }
        }
    }
    if view.web_server.len() < options.web_server.len() {
        for value in &view.web_server {
            if let Some(choice) = options
                .web_server
                .iter()
                .find(|choice| choice.value == *value)
            {
                chips.push(ActiveChip {
                    group: "Web server",
                    label: choice.label.clone(),
                    removal: Removal::WebServer(*value),
                });
            }
        }
    }
    if view.template.len() < options.template.len() {
        for value in &view.template {
            if let Some(choice) = options
                .template
                .iter()
                .find(|choice| choice.value == *value)
            {
                chips.push(ActiveChip {
                    group: "Template",
                    label: choice.label.clone(),
                    removal: Removal::Template(*value),
                });
            }
        }
    }
    chips
}

/// Removes one choice.
///
/// * `view` - the filters to change.
/// * `removal` - the choice.
pub fn remove(view: &mut ProjectsView, removal: &Removal) {
    match removal {
        Removal::Runtime(value) => view.runtime.retain(|choice| choice != value),
        Removal::WebServer(value) => view.web_server.retain(|choice| choice != value),
        Removal::Template(value) => view.template.retain(|choice| choice != value),
    }
}

/// Clears every filter choice (status and sort stay).
///
/// * `view` - the filters to clear.
pub fn clear(view: &mut ProjectsView) {
    view.runtime.clear();
    view.web_server.clear();
    view.template.clear();
}

/// Returns how many of the chips fit on two lines next to "+N more" and Clear all.
///
/// * `chip_widths` - the width of each chip.
/// * `more_width` - the width of the "+N more" chip.
/// * `clear_width` - the width of Clear all.
/// * `available` - the width of one line.
/// * `gap` - the space between chips.
pub fn chips_that_fit(
    chip_widths: &[f32],
    more_width: f32,
    clear_width: f32,
    available: f32,
    gap: f32,
) -> usize {
    for shown in (0..=chip_widths.len()).rev() {
        let mut items: Vec<f32> = chip_widths[..shown].to_vec();
        if shown < chip_widths.len() {
            items.push(more_width);
        }
        items.push(clear_width);
        if lines_needed(&items, available, gap) <= 2 {
            return shown;
        }
    }
    0
}

/// Returns how many lines items need when wrapped at a width.
fn lines_needed(widths: &[f32], available: f32, gap: f32) -> usize {
    let mut lines = 1;
    let mut x = 0.0;
    for width in widths {
        if x > 0.0 && x + width > available {
            lines += 1;
            x = 0.0;
        }
        x += width + gap;
    }
    lines
}

/// Draws the active-filter row under the toolbar: chips, "+N more", Clear all and "N of M
/// shown". Draws nothing when no filter is on.
///
/// * `ui` - where to draw.
/// * `state` - the Projects state.
/// * `options` - every filter choice.
/// * `shown` - how many projects the list shows.
/// * `total` - how many projects there are.
///
/// Returns whether the filters changed.
pub fn chip_row(
    ui: &mut Ui,
    state: &mut ProjectsState,
    options: &FilterOptions,
    shown: usize,
    total: usize,
) -> bool {
    let theme = theme();
    let chips = active_chips(&state.view, options);
    if state.view.filter_count() == 0 {
        return false;
    }
    let mut changed = false;
    let gap = 6.0;
    let painter = ui.painter().clone();
    let shown_text = format!("{shown} of {total} shown");
    let shown_galley = painter.layout_no_wrap(shown_text, theme.body(12.0), theme.muted);
    let available = ui.available_width() - shown_galley.size().x - 10.0;

    let mut galleys = Vec::new();
    let mut widths = Vec::new();
    for chip in &chips {
        let group =
            painter.layout_no_wrap(format!("{}:", chip.group), theme.body(12.0), theme.muted);
        let value =
            painter.layout_no_wrap(chip.label.clone(), theme.body(12.0), theme.primary_dark);
        widths.push((9.0 + group.size().x + 4.0 + value.size().x + 4.0 + 18.0 + 4.0).ceil());
        galleys.push((group, value));
    }
    let clear_galley =
        painter.layout_no_wrap("Clear all".to_owned(), theme.body(12.0), theme.primary);
    let clear_width = clear_galley.size().x + 8.0;
    let more_width = |hidden: usize| {
        let galley = painter.layout_no_wrap(format!("+{hidden} more"), theme.body(12.0), theme.ink);
        galley.size().x + 18.0
    };
    let fit = chips_that_fit(
        &widths,
        more_width(chips.len()),
        clear_width,
        available,
        gap,
    );
    let hidden = chips.len() - fit;

    let mut items: Vec<f32> = widths[..fit].to_vec();
    if hidden > 0 {
        items.push(more_width(hidden));
    }
    items.push(clear_width);
    let lines = lines_needed(&items, available, gap);
    let height = lines as f32 * 24.0 + (lines as f32 - 1.0) * 6.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    painter.galley(
        Pos2::new(
            rect.right() - shown_galley.size().x,
            rect.top() + 12.0 - shown_galley.size().y / 2.0,
        ),
        shown_galley,
        theme.muted,
    );

    let mut x = rect.left();
    let mut y = rect.top();
    let mut place = |width: f32| {
        if x > rect.left() && x + width > rect.left() + available {
            x = rect.left();
            y += 30.0;
        }
        let item = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, 24.0));
        x += width + gap;
        item
    };
    let mut remove_choice = None;
    for (index, chip) in chips.iter().take(fit).enumerate() {
        let item = place(widths[index]);
        let (group, value) = &galleys[index];
        painter.rect(
            item,
            CornerRadius::same(theme.radius_filter_chip),
            theme.filter_chip_fill,
            Stroke::new(1.0, theme.filter_chip_border),
            StrokeKind::Inside,
        );
        let mut text_x = item.left() + 9.0;
        painter.galley(
            Pos2::new(text_x, item.center().y - group.size().y / 2.0),
            group.clone(),
            theme.muted,
        );
        text_x += group.size().x + 4.0;
        painter.galley(
            Pos2::new(text_x, item.center().y - value.size().y / 2.0),
            value.clone(),
            theme.primary_dark,
        );
        let close = Rect::from_center_size(
            Pos2::new(item.right() - 13.0, item.center().y),
            Vec2::splat(18.0),
        );
        let response = ui.interact(
            close,
            egui::Id::unique(("filter-chip", index, chip.label.as_str())),
            Sense::click(),
        );
        if response.hovered() {
            painter.rect_filled(close, CornerRadius::same(9), theme.primary_tint);
        }
        painter.text(
            close.center(),
            Align2::CENTER_CENTER,
            "×",
            theme.body(14.0),
            theme.primary_dark,
        );
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            remove_choice = Some(chip.removal.clone());
        }
    }
    if hidden > 0 {
        let item = place(more_width(hidden));
        let response = ui.interact(item, egui::Id::unique("filter-more"), Sense::click());
        paint_dashed_rect(&painter, item, theme.control);
        painter.text(
            item.center(),
            Align2::CENTER_CENTER,
            format!("+{hidden} more"),
            theme.body(12.0),
            theme.ink,
        );
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            state.filter_open = true;
        }
    }
    let item = place(clear_width);
    let response = ui.interact(item, egui::Id::unique("filter-clear"), Sense::click());
    let clear_color = if response.hovered() {
        theme.primary_dark
    } else {
        theme.primary
    };
    painter.galley(
        Pos2::new(
            item.left() + 4.0,
            item.center().y - clear_galley.size().y / 2.0,
        ),
        clear_galley,
        clear_color,
    );
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        clear(&mut state.view);
        changed = true;
    }
    if let Some(removal) = remove_choice {
        remove(&mut state.view, &removal);
        changed = true;
    }
    changed
}

/// Paints a dashed rounded border (the "+N more" chip).
fn paint_dashed_rect(painter: &egui::Painter, rect: Rect, color: Color32) {
    let radius = rect.height() / 2.0;
    let stroke = Stroke::new(1.0, color);
    let top = rect.top() + 0.5;
    let bottom = rect.bottom() - 0.5;
    let left = rect.left() + radius;
    let right = rect.right() - radius;
    painter.extend(Shape::dashed_line(
        &[Pos2::new(left, top), Pos2::new(right, top)],
        stroke,
        3.0,
        2.0,
    ));
    painter.extend(Shape::dashed_line(
        &[Pos2::new(left, bottom), Pos2::new(right, bottom)],
        stroke,
        3.0,
        2.0,
    ));
    for (center, start) in [
        (
            Pos2::new(left, rect.center().y),
            std::f32::consts::FRAC_PI_2,
        ),
        (
            Pos2::new(right, rect.center().y),
            -std::f32::consts::FRAC_PI_2,
        ),
    ] {
        let mut points = Vec::new();
        for step in 0..=8 {
            let angle = start + std::f32::consts::PI * step as f32 / 8.0;
            points.push(Pos2::new(
                center.x + (radius - 0.5) * angle.cos(),
                center.y + (radius - 0.5) * angle.sin(),
            ));
        }
        painter.extend(Shape::dashed_line(&points, stroke, 3.0, 2.0));
    }
}

/// Draws the Filter popup under the Filter button (1.1d). It stays open while ticking and
/// closes on Done, Esc or a click outside.
///
/// * `button` - the Filter button's response.
/// * `state` - the Projects state.
/// * `options` - every filter choice.
///
/// Returns whether the filters changed.
pub fn popup(button: &Response, state: &mut ProjectsState, options: &FilterOptions) -> bool {
    let theme = theme();
    let mut changed = false;
    let mut open = state.filter_open;
    let mut done = false;
    Popup::from_response(button)
        .id(egui::Id::unique("filter-popup"))
        .open_bool(&mut open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(RectAlign::BOTTOM_START)
        .align_alternatives(&[RectAlign::TOP_START])
        .gap(4.0)
        .width(440.0)
        .frame(pen::popup_frame(Margin::symmetric(16, 14)))
        .show(|ui| {
            ui.set_width(408.0);
            ui.spacing_mut().item_spacing = Vec2::new(16.0, 2.0);
            ui.horizontal_top(|ui| {
                let column_width = (408.0 - 32.0) / 3.0;
                ui.vertical(|ui| {
                    ui.set_width(column_width);
                    group_title(ui, "Runtime");
                    for choice in &options.runtime {
                        changed |= choice_row(ui, &mut state.view.runtime, choice, column_width);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(column_width);
                    group_title(ui, "Web server");
                    for choice in &options.web_server {
                        changed |= choice_row(ui, &mut state.view.web_server, choice, column_width);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(column_width);
                    group_title(ui, "Template");
                    for choice in &options.template {
                        changed |= choice_row(ui, &mut state.view.template, choice, column_width);
                    }
                });
            });
            ui.add_space(12.0);
            let (line, _) = ui.allocate_exact_size(Vec2::new(408.0, 1.0), Sense::hover());
            ui.painter()
                .rect_filled(line, CornerRadius::ZERO, theme.chip);
            ui.add_space(10.0);
            let (footer, _) = ui.allocate_exact_size(Vec2::new(408.0, 32.0), Sense::hover());
            let mut right = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(footer)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            right.spacing_mut().item_spacing.x = 8.0;
            if right
                .add(PenButton::primary("Done").size(ButtonSize::Row))
                .clicked()
            {
                done = true;
            }
            if pen::link(&mut right, "Clear all", 12.0).clicked() {
                clear(&mut state.view);
                changed = true;
            }
            // The hint wraps in the space the buttons leave, so it never runs under them.
            let hint_width = right.min_rect().left() - footer.left() - 12.0;
            let hint = ui.painter().layout(
                "Same group: any of them.\nDifferent groups: all of them.".to_owned(),
                theme.body(12.0),
                theme.muted,
                hint_width,
            );
            let top = footer.center().y - hint.size().y / 2.0;
            ui.painter()
                .galley(Pos2::new(footer.left(), top), hint, theme.muted);
        });
    state.filter_open = open && !done;
    changed
}

/// A small uppercase group title in the Filter popup.
fn group_title(ui: &mut Ui, text: &str) {
    let theme = theme();
    pen::text(ui, text.to_uppercase(), theme.bold(11.0), theme.muted);
    ui.add_space(4.0);
}

/// One checkbox row with its count. Returns whether it was toggled.
fn choice_row<T: Clone + PartialEq>(
    ui: &mut Ui,
    ticked: &mut Vec<T>,
    choice: &Choice<T>,
    width: f32,
) -> bool {
    let theme = theme();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
    let left = rect.left() + if choice.indent { 18.0 } else { 0.0 };
    let mut checked = ticked.contains(&choice.value);
    let box_rect =
        Rect::from_center_size(Pos2::new(left + 7.0, rect.center().y), Vec2::splat(14.0));
    let painter = ui.painter();
    pen::paint_checkbox(painter, box_rect, checked, true);
    painter.text(
        Pos2::new(box_rect.right() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        &choice.label,
        theme.body(13.0),
        theme.ink,
    );
    painter.text(
        Pos2::new(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        choice.count.to_string(),
        theme.body(11.0),
        theme.disabled,
    );
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        checked = !checked;
        if checked {
            ticked.push(choice.value.clone());
        } else {
            ticked.retain(|value| *value != choice.value);
        }
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_collapse_into_more_after_two_lines() {
        let widths = [100.0; 10];
        // 4 chips per 430-point line (100 + 6 gap): two lines hold 8 items with the extra two.
        let fit = chips_that_fit(&widths, 70.0, 50.0, 430.0, 6.0);
        assert_eq!(fit, 6);
        assert_eq!(chips_that_fit(&widths[..3], 70.0, 50.0, 430.0, 6.0), 3);
    }
}
