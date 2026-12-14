// 1.3 to 1.3n, 1.3o: the project page.

//! The project page (spec: Project menu and Project settings): header, the tab list on the
//! left, the open tab, and the Save footer shared by the settings tabs. Settings tabs edit a
//! draft copy of the project; Save sends the whole project to the core.

pub mod behaviour;
pub mod form;
pub mod header;
pub mod logs;
pub mod needs_a_look;
pub mod other;
pub mod php;
pub mod runtime;

use std::collections::HashMap;

use eframe::egui::{
    self, Align, CornerRadius, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{
    Command, Components, CoreHandle, ProcessState, ProjectStatus, ProjectView, Save, SaveOutcome,
    Snapshot,
};
use pendevo_core::project::{self, Project, ProjectId, RunIn, Runtime};

use crate::app::{Page, ProjectTab, UiState};
use crate::ui::format;
use crate::ui::pages::projects::row;
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::log_view::LogViewState;
use crate::ui::widgets::outside_changes::{self, Choice, OutsideChange};

/// The source shown in the Logs tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogSource {
    /// Every process merged by time.
    All,
    /// One process, by its key.
    Process(String),
}

/// What the project page remembers while it is open.
#[derive(Debug, Clone, Default)]
pub struct ProjectPageState {
    /// The project the rest belongs to; another project resets everything.
    pub project: Option<ProjectId>,
    /// The project as last saved, which the draft is compared with.
    pub saved: Option<Project>,
    /// The project with the user's unsaved edits.
    pub draft: Option<Project>,
    /// The text of form fields while they are edited, by field name.
    pub fields: HashMap<&'static str, String>,
    /// The source picked in the Logs tab; `None` picks one by the rules of the spec.
    pub log_source: Option<LogSource>,
    pub log_view: LogViewState,
    /// The "+N ▾" list of the source picker is open.
    pub more_sources_open: bool,
    /// The Open file ▾ menu is open.
    pub open_file_menu: bool,
    /// The user unticked "Add the site address settings to wp-config.php" under a changed
    /// domain of a WordPress project.
    pub keep_wordpress_address: bool,
    /// The Start with list of the Runtime tab is open.
    pub start_with_open: bool,
    /// Settings changed outside the page while the draft has unsaved edits (1.3k).
    pub outside_changes: Vec<OutsideChange>,
    /// The page's own Save on its way to the engine; the change of the real project its
    /// outcome reports is that save, not a change made elsewhere (roadmap 22.12, 42.4).
    pub saving: Option<Saving>,
}

/// The project page's own Save on its way to the engine.
#[derive(Debug, Clone)]
pub struct Saving {
    /// The save's request id, under which the engine keeps its outcome.
    pub request: u64,
    /// The project it sent.
    pub sent: Project,
}

impl ProjectPageState {
    /// Keeps the draft in step with the core (roadmap 22.12). `saved` is the page's starting
    /// copy of the project. A new project starts over; the page's own Save becomes the new
    /// starting copy; a change made elsewhere replaces a draft without edits, and with unsaved
    /// edits it is listed in the band until the user picks Keep my edits or Load the new
    /// values. A Save the engine refused leaves the edits unsaved in the draft, and a later
    /// change made elsewhere shows in the band (roadmap 42.4).
    ///
    /// * `view` - the project from the snapshot.
    /// * `components` - the installed builds, to name a changed build by its version.
    /// * `saves` - the outcomes of the saves, from the snapshot.
    pub fn sync(&mut self, view: &ProjectView, components: &Components, saves: &[SaveOutcome]) {
        let name = &view.project.name;
        if self.project.as_ref() != Some(name) {
            *self = ProjectPageState {
                project: Some(name.clone()),
                ..ProjectPageState::default()
            };
        }
        let real = &view.project;
        let own_saved = match &self.saving {
            Some(saving) => saves
                .iter()
                .find(|outcome| outcome.request == saving.request)
                .map(|outcome| outcome.saved),
            None => None,
        };
        // A refused Save changed nothing: the page stops waiting for it and keeps the edits.
        if own_saved == Some(false)
            || (own_saved == Some(true) && self.saved.as_ref() == Some(real))
        {
            self.saving = None;
        }
        if self.saved.as_ref() == Some(real) {
            return;
        }
        let (Some(saved), Some(draft)) = (&self.saved, &mut self.draft) else {
            self.load_new_values(real);
            return;
        };
        // What the page never edits follows the real project: Xdebug is switched at once,
        // and the reinstall mark and the remembered builds are PenDevo's own.
        draft.xdebug = real.xdebug;
        draft.needs_reinstall = real.needs_reinstall;
        draft.pinned_builds = real.pinned_builds.clone();
        if own_saved == Some(true)
            && let Some(saving) = self.saving.take()
        {
            // The page's own Save arrived; edits made since it was sent stay.
            if *draft == saving.sent {
                self.load_new_values(real);
            } else {
                self.saved = Some(real.clone());
            }
            return;
        }
        let unedited = changes(saved, draft).is_empty();
        let outside = pendevo_core::setting_changes::project_changes(saved, real, components);
        if unedited {
            self.load_new_values(real);
        } else if outside.is_empty() {
            self.saved = Some(real.clone());
            self.outside_changes.clear();
        } else {
            self.outside_changes = outside;
        }
    }

    /// Keep my edits: the band goes, the real project becomes the starting copy, and Save
    /// writes the draft as it is.
    ///
    /// * `real` - the project as saved now.
    pub fn keep_my_edits(&mut self, real: &Project) {
        self.saved = Some(real.clone());
        self.outside_changes.clear();
    }

    /// Load the new values: every unsaved edit is dropped and the real project becomes both
    /// the draft and the starting copy, so Save is not lit.
    ///
    /// * `real` - the project as saved now.
    pub fn load_new_values(&mut self, real: &Project) {
        self.saved = Some(real.clone());
        self.draft = Some(real.clone());
        self.fields.clear();
        self.keep_wordpress_address = false;
        self.outside_changes.clear();
    }

    /// Throws the edits away.
    pub fn cancel(&mut self) {
        self.draft = self.saved.clone();
        self.fields.clear();
        self.keep_wordpress_address = false;
    }

    /// Opens the page of a project on a tab, with a log source picked.
    ///
    /// * `id` - the project.
    /// * `source` - the process to show in the Logs tab, or `None` for the default.
    pub fn open(&mut self, id: &ProjectId, source: Option<String>) {
        if self.project.as_ref() != Some(id) {
            *self = ProjectPageState {
                project: Some(id.clone()),
                ..ProjectPageState::default()
            };
        }
        self.log_source = source.map(LogSource::Process);
    }
}

/// Returns the tab the page opens on: Logs when the project crashed or is starting,
/// otherwise General.
///
/// * `status` - the project's status.
pub fn first_tab(status: ProjectStatus) -> ProjectTab {
    match status {
        ProjectStatus::Crashed | ProjectStatus::Starting => ProjectTab::Logs,
        _ => ProjectTab::General,
    }
}

/// One unsaved change: the tab it belongs to and the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub tab: ProjectTab,
    pub field: &'static str,
}

/// Returns every field that differs between the saved project and the draft.
///
/// * `saved` - the project as saved.
/// * `draft` - the edited copy.
pub fn changes(saved: &Project, draft: &Project) -> Vec<Change> {
    let mut list = Vec::new();
    let mut add = |differs: bool, tab: ProjectTab, field: &'static str| {
        if differs {
            list.push(Change { tab, field });
        }
    };
    add(
        saved.web_root != draft.web_root,
        ProjectTab::General,
        "web_root",
    );
    add(saved.domain != draft.domain, ProjectTab::General, "domain");
    add(
        saved.aliases != draft.aliases,
        ProjectTab::General,
        "aliases",
    );
    match (&saved.runtime, &draft.runtime) {
        (Runtime::Php(old), Runtime::Php(new)) => {
            add(old.php != new.php, ProjectTab::Runtime, "php");
            add(
                old.web_server != new.web_server,
                ProjectTab::Runtime,
                "web_server",
            );
            add(old.node != new.node, ProjectTab::Runtime, "node");
            add(
                old.backend_port != new.backend_port,
                ProjectTab::Runtime,
                "backend_port",
            );
            add(
                old.fastcgi_port != new.fastcgi_port,
                ProjectTab::Runtime,
                "fastcgi_port",
            );
            add(old.workers != new.workers, ProjectTab::Runtime, "workers");
        }
        (Runtime::Js(old), Runtime::Js(new)) => {
            add(
                old.engine != new.engine || old.version != new.version,
                ProjectTab::Runtime,
                "js",
            );
            add(
                old.app_port != new.app_port,
                ProjectTab::Runtime,
                "app_port",
            );
        }
        _ => add(true, ProjectTab::Runtime, "runtime"),
    }
    add(
        saved.commands != draft.commands,
        ProjectTab::Runtime,
        "commands",
    );
    add(
        saved.start_with != draft.start_with,
        ProjectTab::Runtime,
        "start_with",
    );
    let (old_php, new_php) = (&saved.php, &draft.php);
    add(
        old_php.memory_limit != new_php.memory_limit,
        ProjectTab::Php,
        "memory_limit",
    );
    add(
        old_php.upload_max_filesize != new_php.upload_max_filesize,
        ProjectTab::Php,
        "upload_max_filesize",
    );
    add(
        old_php.max_execution_time != new_php.max_execution_time,
        ProjectTab::Php,
        "max_execution_time",
    );
    add(
        old_php.max_input_vars != new_php.max_input_vars,
        ProjectTab::Php,
        "max_input_vars",
    );
    add(
        old_php.display_errors != new_php.display_errors,
        ProjectTab::Php,
        "display_errors",
    );
    add(
        old_php.date_timezone != new_php.date_timezone,
        ProjectTab::Php,
        "date_timezone",
    );
    let mut names: Vec<&String> = old_php.extensions.keys().collect();
    names.extend(new_php.extensions.keys());
    names.sort();
    names.dedup();
    for name in names {
        add(
            old_php.extensions.get(name) != new_php.extensions.get(name),
            ProjectTab::Php,
            "php_extensions",
        );
    }
    add(saved.node != draft.node, ProjectTab::Node, "node_options");
    add(
        saved.environment != draft.environment,
        ProjectTab::Environment,
        "environment",
    );
    add(
        saved.proxy_read_timeout_secs != draft.proxy_read_timeout_secs,
        ProjectTab::Proxy,
        "proxy_read_timeout",
    );
    add(
        saved.url_rewriting != draft.url_rewriting,
        ProjectTab::Proxy,
        "url_rewriting",
    );
    let (old_behaviour, new_behaviour) = (&saved.behaviour, &draft.behaviour);
    add(
        old_behaviour.run_in != new_behaviour.run_in,
        ProjectTab::Behaviour,
        "run_in",
    );
    add(
        old_behaviour.keep_window_open != new_behaviour.keep_window_open,
        ProjectTab::Behaviour,
        "keep_window_open",
    );
    add(
        old_behaviour.restart_on_crash != new_behaviour.restart_on_crash,
        ProjectTab::Behaviour,
        "restart_on_crash",
    );
    add(
        old_behaviour.start_on_open != new_behaviour.start_on_open,
        ProjectTab::Behaviour,
        "start_on_open",
    );
    add(
        old_behaviour.live_reload != new_behaviour.live_reload,
        ProjectTab::Behaviour,
        "live_reload",
    );
    add(
        old_behaviour.live_skip_paths != new_behaviour.live_skip_paths,
        ProjectTab::Behaviour,
        "live_skip_paths",
    );
    list
}

/// Returns whether a field has an unsaved change.
///
/// * `changes` - the changes of the draft.
/// * `field` - the field name used in [`changes`].
pub fn is_changed(changes: &[Change], field: &str) -> bool {
    changes.iter().any(|change| change.field == field)
}

/// Returns whether the project's processes are up, so saving restarts something.
///
/// * `status` - the project's status.
fn is_up(status: ProjectStatus) -> bool {
    matches!(status, ProjectStatus::Running | ProjectStatus::Starting)
}

/// The fields whose save never reaches a process spec or a server config, so a running
/// project keeps running. Checked in the core:
/// * `start_on_open`: only the app-start wake and `set_project_start_on_open` read it; no
///   process spec or server config does.
/// * `start_with`: only the start routines read it (`wake/status.rs`, `api/mod.rs`); the
///   running processes do not change.
/// * `live_reload`: only `services/proxy.rs` (`has_live_reload`) and the watch in
///   `engine/live_reload.rs` read it; the route is written again and the proxy reloads.
/// * `live_skip_paths`: only `services/proxy.rs` reads it, into the route, like `live_reload`.
/// * `proxy_read_timeout`: only `services/proxy.rs` writes it, into the route.
///
/// Every other field, including domain, aliases, web root, environment, On start commands and
/// keep window open, counts as restarting: the button may overstate, never understate.
const SAVE_WITHOUT_RESTART_FIELDS: [&str; 5] = [
    "start_on_open",
    "start_with",
    "live_reload",
    "live_skip_paths",
    "proxy_read_timeout",
];

/// Returns whether a changed field is in [`SAVE_WITHOUT_RESTART_FIELDS`].
///
/// * `field` - the field name used in [`changes`].
fn restarts_nothing(field: &str) -> bool {
    SAVE_WITHOUT_RESTART_FIELDS.contains(&field)
}

/// Returns whether saving the changes may restart something of the running project. It is the
/// one rule behind both the footer text ([`save_note`]) and the Save button label
/// ([`save_label`]): only changes that are all in [`SAVE_WITHOUT_RESTART_FIELDS`] restart
/// nothing.
///
/// * `changes` - the changes of the draft.
///
/// Returns `true` when saving may restart something of the project.
fn save_restarts_something(changes: &[Change]) -> bool {
    !changes.iter().all(|change| restarts_nothing(change.field))
}

/// Returns the label of the Save button: "Save and restart" only when the project is up
/// (running or starting, which the core restarts whole) and the save may restart something of
/// it, otherwise "Save".
///
/// * `view` - the project as the core shows it.
/// * `changes` - the changes of the draft.
pub fn save_label(view: &ProjectView, changes: &[Change]) -> &'static str {
    if is_up(view.status) && save_restarts_something(changes) {
        "Save and restart"
    } else {
        "Save"
    }
}

/// Returns the footer text that says what saving will restart.
///
/// * `view` - the project as the core shows it.
/// * `saved` - the saved project.
/// * `draft` - the edited copy.
/// * `changes` - the changes of the draft.
/// * `components` - the installed builds, for the version a build id pins.
pub fn save_note(
    view: &ProjectView,
    saved: &Project,
    draft: &Project,
    changes: &[Change],
    components: &Components,
) -> String {
    let count = format::plural(changes.len() as u64, "unsaved change");
    let reinstall = runtime::needs_reinstall(saved, draft, components);
    if !is_up(view.status) {
        let mut text = format!(
            "{count} · {} is not running, so nothing restarts now",
            view.name()
        );
        if reinstall {
            text.push_str("; dependencies reinstall on the next Start");
        }
        return text;
    }
    // Live reload and the read timeout only write the proxy route again (design updates BX 4).
    if !save_restarts_something(changes) {
        if is_changed(changes, "proxy_read_timeout") {
            return format!("{count} · saving reloads the Web proxy; nothing else restarts");
        }
        if is_changed(changes, "live_reload") || is_changed(changes, "live_skip_paths") {
            return format!("{count} · saving reloads the Web proxy; nothing restarts");
        }
        if changes.iter().all(|change| change.field == "start_with") {
            return format!("{count} · used from the next start; nothing restarts now");
        }
        return format!("{count} · nothing restarts now");
    }
    let what = if let (Runtime::Php(old), Runtime::Php(new)) = (&saved.runtime, &draft.runtime)
        && old.web_server.kind != new.web_server.kind
    {
        format!(
            "saving stops {} and starts {} {} on :{} for this project only (about 2 seconds)",
            format::web_server_name(old.web_server.kind),
            format::web_server_name(new.web_server.kind),
            components.version_of(new.web_server.kind.component(), &new.web_server.version),
            new.backend_port,
        )
    } else if is_changed(changes, "run_in") {
        let app = view
            .processes
            .iter()
            .find(|process| process.kind == pendevo_core::api::ProcessKind::App)
            .map(|process| process.prefix.clone())
            .unwrap_or_else(|| "the app".to_owned());
        match draft.behaviour.run_in {
            RunIn::TerminalWindow => {
                format!("saving stops {app} here and starts it again in a terminal window")
            }
            RunIn::Logs => format!("saving closes the terminal window and runs {app} here"),
        }
    } else if changes.iter().any(|change| {
        change.tab == ProjectTab::Php || matches!(change.field, "php" | "workers" | "fastcgi_port")
    }) {
        let server = match &draft.runtime {
            Runtime::Php(php) => format::web_server_name(php.web_server.kind),
            Runtime::Js(_) => "the web server",
        };
        format!("saving restarts php-cgi and {server} for this project only (about 1 second)")
    } else if is_changed(changes, "url_rewriting")
        && changes.iter().all(|change| {
            matches!(change.tab, ProjectTab::General | ProjectTab::Proxy)
                || restarts_nothing(change.field)
        })
    {
        // Only the project's nginx.conf changes; php-cgi keeps its config.
        "saving restarts Nginx for this project only; php-cgi keeps running".to_owned()
    } else {
        "saving restarts the processes of this project only".to_owned()
    };
    format!("{count} · {what}")
}

/// Draws the project page.
///
/// * `ui` - the central panel's ui.
/// * `state` - the UI state.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
/// * `id` - the project.
/// * `tab` - the open tab.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    id: &ProjectId,
    tab: ProjectTab,
) {
    let Some(view) = snapshot
        .projects
        .iter()
        .find(|project| &project.project.name == id)
    else {
        // The project was deleted while its page was open.
        state.navigate(Page::Projects);
        return;
    };
    state
        .project
        .sync(view, &snapshot.components, &snapshot.saves);
    if std::mem::take(&mut state.check_opened_project) {
        core.send(Command::CheckProject(id.clone()));
    }
    let settings_tab = tab != ProjectTab::Logs;
    if settings_tab {
        footer(ui, state, view, snapshot, core);
    }
    let full = ui.available_rect_before_wrap();
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(full)
            .layout(Layout::top_down(Align::Min)),
    );
    egui::Frame::new()
        .inner_margin(Margin {
            left: 32,
            right: 32,
            top: 20,
            bottom: 14,
        })
        .show(&mut page, |ui| {
            header::show(ui, state, view, snapshot, core);
        });
    if let Some(share) = &view.share {
        // The same blue bar as the project's open row (1.3n).
        egui::Frame::new()
            .inner_margin(Margin {
                left: 32,
                right: 32,
                top: 0,
                bottom: 12,
            })
            .show(&mut page, |ui| {
                row::share_bar(ui, state, view, share, core);
            });
    }
    if let Some(warning) = view.http.warning() {
        // No HTTP answer within the start timeout: the project runs on (1.3m).
        let mut view_log = false;
        egui::Frame::new()
            .inner_margin(Margin {
                left: 32,
                right: 32,
                top: 0,
                bottom: 12,
            })
            .show(&mut page, |ui| {
                pen::warn_box(Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    pen::text_and_buttons(
                        ui,
                        |ui| {
                            if tab != ProjectTab::Logs {
                                view_log = ui
                                    .add(PenButton::new("View log").size(ButtonSize::Small))
                                    .clicked();
                            }
                        },
                        |ui| {
                            pen::wrapped(
                                ui,
                                format!("{warning} · PenDevo keeps checking"),
                                theme().body(12.0),
                                theme().warn_text,
                            );
                        },
                    );
                });
            });
        if view_log {
            state.navigate(Page::Project(id.clone(), ProjectTab::Logs));
        }
    }
    if !state.project.outside_changes.is_empty() {
        let mut choice = None;
        egui::Frame::new()
            .inner_margin(Margin {
                left: 32,
                right: 32,
                top: 0,
                bottom: 12,
            })
            .show(&mut page, |ui| {
                choice = outside_changes::show(ui, &state.project.outside_changes);
            });
        match choice {
            Some(Choice::KeepMyEdits) => state.project.keep_my_edits(&view.project),
            Some(Choice::LoadTheNewValues) => state.project.load_new_values(&view.project),
            None => {}
        }
    }
    if !view.problems.is_empty() {
        // What the project check found, under the other bands (1.3o).
        let mut details = false;
        egui::Frame::new()
            .inner_margin(Margin {
                left: 32,
                right: 32,
                top: 0,
                bottom: 12,
            })
            .show(&mut page, |ui| {
                details = needs_a_look::band(ui, view);
            });
        if details {
            state.dialog = Some(crate::app::Dialog::ProjectProblems(id.clone()));
        }
    }
    let body = Rect::from_min_max(
        Pos2::new(full.left() + 32.0, page.cursor().top()),
        Pos2::new(full.right() - 32.0, full.bottom() - 12.0),
    );
    let nav_rect = Rect::from_min_size(body.min, Vec2::new(150.0, body.height()));
    let mut nav = page.new_child(UiBuilder::new().max_rect(nav_rect));
    tab_list(&mut nav, state, view, tab, &snapshot.components);
    let content_rect = Rect::from_min_max(Pos2::new(nav_rect.right() + 20.0, body.top()), body.max);
    let mut content = page.new_child(
        UiBuilder::new()
            .max_rect(content_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    content.set_clip_rect(
        content_rect
            .expand2(Vec2::new(4.0, 0.0))
            .intersect(ui.clip_rect()),
    );
    if tab == ProjectTab::Logs {
        logs::show(&mut content, state, view, snapshot, core);
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt(("project-tab", tab))
        .auto_shrink([false, false])
        .show(&mut content, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.set_width(ui.available_width() - 4.0);
            match tab {
                ProjectTab::Logs => {}
                ProjectTab::General => {
                    let recycled =
                        crate::ui::dialogs::delete_project::removes_code_folder(view, snapshot);
                    other::general(
                        ui,
                        state,
                        view,
                        &snapshot.settings.proxy.domain_suffix,
                        recycled,
                    )
                }
                ProjectTab::Runtime => runtime::show(ui, state, view, snapshot),
                ProjectTab::Php => php::show(ui, state, view, snapshot, core),
                ProjectTab::Node => other::node(ui, state, view),
                ProjectTab::Environment => other::environment(ui, state),
                ProjectTab::Proxy => other::proxy(ui, state, view),
                ProjectTab::Behaviour => behaviour::show(ui, state, view, snapshot, core),
            }
        });
}

/// Draws the tab list on the left.
///
/// * `ui` - the 150-point column.
/// * `state` - the UI state; a click opens a tab.
/// * `view` - the project.
/// * `current` - the open tab.
/// * `components` - the installed builds, for the Runtime hint.
fn tab_list(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    current: ProjectTab,
    components: &Components,
) {
    let theme = theme();
    let tabs = [
        (ProjectTab::Logs, "Logs"),
        (ProjectTab::General, "General"),
        (ProjectTab::Runtime, "Runtime"),
        (ProjectTab::Php, "PHP"),
        (ProjectTab::Node, "Node"),
        (ProjectTab::Environment, "Environment"),
        (ProjectTab::Proxy, "Proxy"),
        (ProjectTab::Behaviour, "Behaviour"),
    ];
    let page = &state.project;
    let changes = match (&page.saved, &page.draft) {
        (Some(saved), Some(draft)) => changes(saved, draft),
        _ => Vec::new(),
    };
    let is_php = matches!(view.project.runtime, Runtime::Php(_));
    let mut clicked = None;
    let mut top = ui.max_rect().top();
    let left = ui.max_rect().left();
    for (tab, label) in tabs {
        if tab == ProjectTab::Php && !is_php {
            continue;
        }
        let rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(150.0, 34.0));
        top += 36.0;
        let response = ui.interact(
            rect,
            ui.scope_id().with(("project-tab", label)),
            Sense::click(),
        );
        let selected = tab == current;
        let painter = ui.painter();
        if selected {
            painter.rect(
                rect,
                CornerRadius::same(6),
                theme.surface,
                theme.line_stroke(),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(6), theme.chip);
        }
        let font = if selected {
            theme.bold(13.0)
        } else {
            theme.body(13.0)
        };
        let color = if selected { theme.ink } else { theme.ink2 };
        painter.text(
            Pos2::new(rect.left() + 12.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            color,
        );
        let (hint, hint_color) = tab_hint(tab, view, &changes, components);
        if !hint.is_empty() {
            painter.text(
                Pos2::new(rect.right() - 12.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                hint,
                if selected {
                    theme.bold(11.0)
                } else {
                    theme.body(11.0)
                },
                hint_color,
            );
        }
        if response.clicked() {
            clicked = Some(tab);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if let Some(tab) = clicked {
        state.navigate(Page::Project(view.project.name.clone(), tab));
    }
}

/// Returns the small text at the right of a tab and its colour.
///
/// * `tab` - the tab.
/// * `view` - the project.
/// * `changes` - the unsaved changes.
/// * `components` - the installed builds, for the Runtime hint.
fn tab_hint(
    tab: ProjectTab,
    view: &ProjectView,
    changes: &[Change],
    components: &Components,
) -> (String, egui::Color32) {
    let theme = theme();
    let unsaved = changes.iter().filter(|change| change.tab == tab).count();
    let project = &view.project;
    if tab == ProjectTab::Php {
        let set = php::overrides_set(&project.php);
        let count = unsaved.max(set);
        if count > 0 {
            return (format!("{count} changed"), theme.disabled);
        }
        return (String::new(), theme.disabled);
    }
    if unsaved > 0 {
        return (format!("{unsaved} changed"), theme.disabled);
    }
    let text = match tab {
        ProjectTab::Logs => {
            if project.behaviour.run_in == RunIn::TerminalWindow {
                "terminal".to_owned()
            } else if let Some(code) =
                view.processes
                    .iter()
                    .find_map(|process| match process.state {
                        ProcessState::Crashed {
                            exit_code: Some(code),
                            ..
                        } => Some(code),
                        ProcessState::Failed { exit_code } => Some(exit_code),
                        _ => None,
                    })
            {
                return (format!("exit {code}"), theme.error_text);
            } else {
                String::new()
            }
        }
        ProjectTab::Runtime => format::runtime_label(&project.runtime, components),
        ProjectTab::Node => match &project.runtime {
            Runtime::Js(_) => format!("{} s", project.node.start_timeout_secs),
            Runtime::Php(_) => String::new(),
        },
        ProjectTab::Environment if !project.environment.is_empty() => {
            project.environment.len().to_string()
        }
        _ => String::new(),
    };
    (text, theme.disabled)
}

/// Tells whether the General tab offers to add the site address settings to `wp-config.php`:
/// the domain changed and WordPress takes its address from the database.
///
/// * `view` - the project, with what its folder holds.
/// * `saved` - the project as saved.
/// * `draft` - the project with the user's edits.
pub fn wordpress_address_offered(view: &ProjectView, saved: &Project, draft: &Project) -> bool {
    saved.domain != draft.domain
        && matches!(
            view.folder_info.wordpress,
            Some(pendevo_core::wordpress::SiteAddress::Fixed { .. })
        )
}

/// Draws the Save footer of the settings tabs.
///
/// * `ui` - the central panel's ui.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `snapshot` - the installed builds, for the save note.
/// * `core` - for sending the save.
fn footer(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    let save_shortcut = state.save_shortcut;
    let page = &mut state.project;
    let (Some(saved), Some(draft)) = (page.saved.clone(), page.draft.clone()) else {
        return;
    };
    let changes = changes(&saved, &draft);
    egui::Panel::bottom("project-footer")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(56.0)
        .frame(
            egui::Frame::new()
                .fill(theme.surface)
                .inner_margin(Margin::symmetric(32, 12)),
        )
        .show(ui, |ui| {
            let rect = ui.max_rect().expand2(Vec2::new(32.0, 12.0));
            ui.painter().line_segment(
                [
                    Pos2::new(rect.left(), rect.top() + 0.5),
                    Pos2::new(rect.right(), rect.top() + 0.5),
                ],
                theme.line_stroke(),
            );
            // A new domain or alias outside the suffix and .localhost blocks Save (security
            // review L3); the General tab says which one under its field.
            let domain_problem = project::check_new_domains(
                Some(&saved),
                &draft,
                &snapshot.settings.proxy.domain_suffix,
            )
            .err();
            let (note, note_color) = if changes.is_empty() {
                ("No unsaved changes".to_owned(), theme.muted)
            } else if let Some(problem) = &domain_problem {
                (problem.clone(), theme.error_text)
            } else {
                (
                    save_note(view, &saved, &draft, &changes, &snapshot.components),
                    theme.muted,
                )
            };
            let has_changes = !changes.is_empty();
            let save_label = save_label(view, &changes);
            pen::text_and_buttons(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let can_save = has_changes && !view.busy && domain_problem.is_none();
                    let save = PenButton::primary(save_label).enabled(can_save);
                    if ui.add(save).clicked() || (save_shortcut && can_save) {
                        // Based on the starting copy: a change made elsewhere meanwhile makes
                        // the engine refuse the save instead of putting it back (roadmap 42.4).
                        let save = Save::new(draft.clone(), Some(saved.clone()));
                        page.saving = Some(Saving {
                            request: save.request,
                            sent: draft.clone(),
                        });
                        core.send(Command::SaveProject(save));
                        if wordpress_address_offered(view, &saved, &draft)
                            && !page.keep_wordpress_address
                        {
                            core.send(Command::AddWordPressSiteAddress(vec![draft.name.clone()]));
                        }
                        page.keep_wordpress_address = false;
                    }
                    let cancel = PenButton::new("Cancel")
                        .kind(ButtonKind::Secondary)
                        .enabled(has_changes);
                    if ui.add(cancel).clicked() {
                        page.cancel();
                    }
                },
                |ui| {
                    pen::wrapped(ui, note, theme.body(12.0), note_color);
                },
            );
        });
}

#[cfg(test)]
mod outside_change_tests {
    use super::*;

    /// A project page opened on joomla-demo, and the project as the core shows it.
    fn opened() -> (ProjectPageState, ProjectView, Components) {
        let snapshot = crate::dev::fixtures::snapshot("1.3");
        let view = snapshot
            .projects
            .iter()
            .find(|view| view.name() == "joomla-demo")
            .unwrap()
            .clone();
        let mut page = ProjectPageState::default();
        page.sync(&view, &snapshot.components, &[]);
        (page, view, snapshot.components.clone())
    }

    #[test]
    fn without_edits_the_page_just_shows_the_new_values() {
        let (mut page, mut view, components) = opened();
        view.project.php.memory_limit = Some("1G".to_owned());
        page.sync(&view, &components, &[]);
        assert!(page.outside_changes.is_empty());
        assert_eq!(page.draft.as_ref(), Some(&view.project));
        assert_eq!(page.saved.as_ref(), Some(&view.project));
    }

    #[test]
    fn with_edits_the_band_lists_the_change_and_keep_my_edits_keeps_the_draft() {
        let (mut page, mut view, components) = opened();
        page.draft.as_mut().unwrap().php.max_input_vars = Some(5000);
        view.project.php.memory_limit = Some("1G".to_owned());
        page.sync(&view, &components, &[]);
        assert_eq!(page.outside_changes.len(), 1);
        assert_eq!(page.outside_changes[0].setting, "PHP › memory_limit");
        assert_eq!(page.outside_changes[0].new, "1G");
        // Still there on the next frame.
        page.sync(&view, &components, &[]);
        assert_eq!(page.outside_changes.len(), 1);

        page.keep_my_edits(&view.project);
        page.sync(&view, &components, &[]);
        assert!(page.outside_changes.is_empty());
        let draft = page.draft.clone().unwrap();
        assert_eq!(draft.php.max_input_vars, Some(5000));
        // Save writes the draft as it is, over the change made elsewhere.
        let fields: Vec<&str> = changes(page.saved.as_ref().unwrap(), &draft)
            .iter()
            .map(|change| change.field)
            .collect();
        assert_eq!(fields, ["memory_limit", "max_input_vars"]);
    }

    #[test]
    fn load_the_new_values_drops_the_edits_and_leaves_save_unlit() {
        let (mut page, mut view, components) = opened();
        page.draft.as_mut().unwrap().php.max_input_vars = Some(5000);
        view.project.php.memory_limit = Some("1G".to_owned());
        page.sync(&view, &components, &[]);
        page.load_new_values(&view.project);
        assert!(page.outside_changes.is_empty());
        let (saved, draft) = (page.saved.clone().unwrap(), page.draft.clone().unwrap());
        assert_eq!(draft, view.project);
        assert!(changes(&saved, &draft).is_empty(), "Save is not lit");
    }

    #[test]
    fn the_page_s_own_save_is_not_a_change_made_elsewhere() {
        let (mut page, mut view, components) = opened();
        page.draft.as_mut().unwrap().php.max_input_vars = Some(5000);
        page.saving = Some(Saving {
            request: 3,
            sent: page.draft.clone().unwrap(),
        });
        view.project = page.draft.clone().unwrap();
        let outcomes = [SaveOutcome {
            request: 3,
            saved: true,
            message: "Saved.".to_owned(),
        }];
        page.sync(&view, &components, &outcomes);
        assert!(page.outside_changes.is_empty());
        assert_eq!(page.saved.as_ref(), Some(&view.project));
        assert!(changes(page.saved.as_ref().unwrap(), page.draft.as_ref().unwrap()).is_empty());
        assert!(page.saving.is_none());
    }

    /// A Save the engine refused because the project changed elsewhere keeps the edits, and
    /// the band lists the other change (roadmap 42.4).
    #[test]
    fn a_refused_save_keeps_the_edits_and_shows_the_other_change() {
        let (mut page, mut view, components) = opened();
        page.draft.as_mut().unwrap().php.max_input_vars = Some(5000);
        page.saving = Some(Saving {
            request: 4,
            sent: page.draft.clone().unwrap(),
        });
        // The other change lands before the outcome: the page keeps waiting.
        view.project.php.memory_limit = Some("1G".to_owned());
        page.sync(&view, &components, &[]);
        assert!(page.saving.is_some());
        let outcomes = [SaveOutcome {
            request: 4,
            saved: false,
            message: "joomla-demo changed elsewhere".to_owned(),
        }];
        page.sync(&view, &components, &outcomes);
        assert!(page.saving.is_none());
        assert_eq!(page.draft.as_ref().unwrap().php.max_input_vars, Some(5000));
        assert_eq!(page.outside_changes.len(), 1);
        assert_eq!(page.outside_changes[0].setting, "PHP › memory_limit");
    }

    #[test]
    fn an_xdebug_switch_is_not_a_change_made_elsewhere() {
        let (mut page, mut view, components) = opened();
        page.draft.as_mut().unwrap().php.max_input_vars = Some(5000);
        view.project.xdebug = !view.project.xdebug;
        page.sync(&view, &components, &[]);
        assert!(page.outside_changes.is_empty());
        assert_eq!(page.draft.as_ref().unwrap().xdebug, view.project.xdebug);
        assert_eq!(page.draft.as_ref().unwrap().php.max_input_vars, Some(5000));
    }
}

#[cfg(test)]
mod live_reload_note_tests {
    use super::*;

    /// A running joomla-demo, the saved project and the draft with the live reload switch
    /// turned on.
    fn running_with_the_switch_on() -> (ProjectView, Project, Project, Components) {
        let snapshot = crate::dev::fixtures::snapshot("1.3");
        let mut view = snapshot
            .projects
            .iter()
            .find(|view| view.name() == "joomla-demo")
            .unwrap()
            .clone();
        view.status = ProjectStatus::Running;
        view.project.behaviour.live_reload = false;
        let saved = view.project.clone();
        let mut draft = saved.clone();
        draft.behaviour.live_reload = true;
        (view, saved, draft, snapshot.components)
    }

    #[test]
    fn the_switch_is_a_change_of_the_behaviour_tab() {
        let (_, saved, draft, _) = running_with_the_switch_on();
        let list = changes(&saved, &draft);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tab, ProjectTab::Behaviour);
        assert!(is_changed(&list, "live_reload"));
    }

    #[test]
    fn saving_only_the_switch_on_a_running_project_restarts_nothing() {
        let (view, saved, draft, components) = running_with_the_switch_on();
        let list = changes(&saved, &draft);
        assert_eq!(
            save_note(&view, &saved, &draft, &list, &components),
            "1 unsaved change · saving reloads the Web proxy; nothing restarts"
        );
    }

    #[test]
    fn the_switch_with_a_proxy_change_keeps_the_proxy_text() {
        let (view, saved, mut draft, components) = running_with_the_switch_on();
        draft.proxy_read_timeout_secs += 10;
        let list = changes(&saved, &draft);
        assert_eq!(
            save_note(&view, &saved, &draft, &list, &components),
            "2 unsaved changes · saving reloads the Web proxy; nothing else restarts"
        );
    }

    #[test]
    fn the_switch_with_url_rewriting_says_nginx_restarts() {
        let (view, saved, mut draft, components) = running_with_the_switch_on();
        draft.url_rewriting = pendevo_core::project::UrlRewriting::FrontController;
        let list = changes(&saved, &draft);
        assert_eq!(
            save_note(&view, &saved, &draft, &list, &components),
            "2 unsaved changes · saving restarts Nginx for this project only; php-cgi keeps running"
        );
    }

    #[test]
    fn the_switch_with_start_with_or_start_on_open_restarts_nothing() {
        let (view, saved, mut draft, components) = running_with_the_switch_on();
        draft.start_with = vec!["mysql-8.4".to_owned()];
        draft.behaviour.start_on_open = !draft.behaviour.start_on_open;
        let list = changes(&saved, &draft);
        assert_eq!(list.len(), 3);
        assert_eq!(
            save_note(&view, &saved, &draft, &list, &components),
            "3 unsaved changes · saving reloads the Web proxy; nothing restarts"
        );
    }

    #[test]
    fn start_on_open_alone_restarts_nothing() {
        let (view, saved, mut draft, components) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.behaviour.start_on_open = !draft.behaviour.start_on_open;
        let list = changes(&saved, &draft);
        assert_eq!(
            save_note(&view, &saved, &draft, &list, &components),
            "1 unsaved change · nothing restarts now"
        );
    }

    #[test]
    fn the_switch_with_a_restarting_change_says_the_project_restarts() {
        let (view, saved, mut draft, components) = running_with_the_switch_on();
        draft.behaviour.restart_on_crash = !draft.behaviour.restart_on_crash;
        let list = changes(&saved, &draft);
        assert_eq!(
            save_note(&view, &saved, &draft, &list, &components),
            "2 unsaved changes · saving restarts the processes of this project only"
        );
    }

    /// The label of the Save button for the draft, as the page draws it.
    fn label_for(view: &ProjectView, saved: &Project, draft: &Project) -> &'static str {
        let list = changes(saved, draft);
        save_label(view, &list)
    }

    /// A running Node or Bun project of the fixtures and a copy of it.
    fn running_js_project() -> (ProjectView, Project, Project) {
        let snapshot = crate::dev::fixtures::snapshot("1.3");
        let mut view = snapshot
            .projects
            .iter()
            .find(|view| matches!(view.project.runtime, Runtime::Js(_)))
            .unwrap()
            .clone();
        view.status = ProjectStatus::Running;
        let saved = view.project.clone();
        let draft = saved.clone();
        (view, saved, draft)
    }

    #[test]
    fn the_skipped_paths_are_a_change_that_restarts_nothing() {
        let (view, saved, mut draft, components) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.behaviour.live_skip_paths.push("/admin".to_owned());
        let list = changes(&saved, &draft);
        assert_eq!(list.len(), 1);
        assert!(is_changed(&list, "live_skip_paths"));
        assert!(!save_restarts_something(&list));
        assert_eq!(label_for(&view, &saved, &draft), "Save");
        assert_eq!(
            save_note(&view, &saved, &draft, &list, &components),
            "1 unsaved change · saving reloads the Web proxy; nothing restarts"
        );
    }

    #[test]
    fn the_label_is_save_for_live_reload_only() {
        let (view, saved, draft, _) = running_with_the_switch_on();
        assert_eq!(label_for(&view, &saved, &draft), "Save");
    }

    #[test]
    fn the_label_is_save_for_start_with_and_start_on_open_only() {
        let (view, saved, mut draft, _) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.start_with = vec!["mysql-8.4".to_owned()];
        assert_eq!(label_for(&view, &saved, &draft), "Save");
        draft.behaviour.start_on_open = !draft.behaviour.start_on_open;
        assert_eq!(label_for(&view, &saved, &draft), "Save");
    }

    #[test]
    fn the_label_is_save_for_the_proxy_read_timeout_only() {
        let (view, saved, mut draft, _) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.proxy_read_timeout_secs += 10;
        assert_eq!(label_for(&view, &saved, &draft), "Save");
    }

    #[test]
    fn the_label_is_save_and_restart_for_an_alias_on_a_php_project() {
        let (view, saved, mut draft, _) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.aliases.push("extra.localhost".to_owned());
        assert_eq!(label_for(&view, &saved, &draft), "Save and restart");
    }

    #[test]
    fn the_label_is_save_and_restart_for_a_domain_on_a_php_project() {
        let (view, saved, mut draft, _) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.domain = "renamed.localhost".to_owned();
        assert_eq!(label_for(&view, &saved, &draft), "Save and restart");
    }

    #[test]
    fn the_label_is_save_and_restart_for_a_web_root_on_a_php_project() {
        let (view, saved, mut draft, _) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.web_root = "public".to_owned();
        assert_eq!(label_for(&view, &saved, &draft), "Save and restart");
    }

    #[test]
    fn the_label_is_save_and_restart_for_an_alias_on_a_node_project() {
        let (view, saved, mut draft) = running_js_project();
        draft.aliases.push("shop.test".to_owned());
        assert_eq!(label_for(&view, &saved, &draft), "Save and restart");
    }

    #[test]
    fn the_label_is_save_and_restart_for_a_starting_project() {
        let (mut view, saved, mut draft, _) = running_with_the_switch_on();
        view.status = ProjectStatus::Starting;
        draft.behaviour.live_reload = false;
        draft.behaviour.restart_on_crash = !draft.behaviour.restart_on_crash;
        assert_eq!(label_for(&view, &saved, &draft), "Save and restart");
        let (mut view, saved, draft, _) = running_with_the_switch_on();
        view.status = ProjectStatus::Starting;
        assert_eq!(label_for(&view, &saved, &draft), "Save");
    }

    #[test]
    fn the_label_is_save_and_restart_for_url_rewriting() {
        let (view, saved, mut draft, _) = running_with_the_switch_on();
        draft.behaviour.live_reload = false;
        draft.url_rewriting = pendevo_core::project::UrlRewriting::FrontController;
        assert_eq!(label_for(&view, &saved, &draft), "Save and restart");
    }

    #[test]
    fn the_label_is_save_and_restart_for_a_php_version_change() {
        let (view, saved, mut draft, _) = running_with_the_switch_on();
        if let Runtime::Php(php) = &mut draft.runtime {
            php.php = "other-php-version".to_owned();
        }
        assert_eq!(label_for(&view, &saved, &draft), "Save and restart");
    }

    #[test]
    fn the_label_is_save_for_a_stopped_project_even_with_a_restarting_change() {
        let (mut view, saved, mut draft, _) = running_with_the_switch_on();
        if let Runtime::Php(php) = &mut draft.runtime {
            php.php = "other-php-version".to_owned();
        }
        view.status = ProjectStatus::Stopped;
        assert_eq!(label_for(&view, &saved, &draft), "Save");
    }
}
