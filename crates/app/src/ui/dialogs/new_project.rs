// 1.4, 1.4b, 1.4c, 1.4d, 1.4e, 1.4f, 1.4g: New project.

//! New project (spec: 1.4 and 1.4b, design updates AE and AG): template, name, folder, domain,
//! runtime and ports, the Node.js of a PHP project, the database instances it starts with, the On start summary with Edit,
//! a note on mail and databases, and what the template does. The dialog grows with the window
//! and its form scrolls under a fixed footer in a small one. Create sends one
//! [`CreateProject`] command; the core downloads missing versions first and the footer shows
//! its progress.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
    text::LayoutJob,
};
use pendevo_core::api::{
    Command, CoreHandle, CreateProject, FolderInfo, RuntimeRequest, Snapshot, Task, TaskKind,
    TaskState,
};
use pendevo_core::builds::resolve::is_build_id;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::ports::{Port, allocate};
use pendevo_core::project::{
    Commands, InstallStep, JsEngine, JsRuntime, PhpRuntime, ProjectId, Runtime, Template, WebServer,
};
use pendevo_core::settings::WebServerKind;
use pendevo_core::templates::{
    NodeMinimum, ViteFlavour, default_commands, needs_php, node_minimum, php_folder_wants_node,
    scaffold_line,
};

use crate::app::{Page, UiState};
use crate::ui::dialogs::{self, FIELD_HEIGHT, Part, on_start};
use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, ButtonSize, PenButton, Segment};
use crate::ui::theme::theme;
use crate::ui::widgets::multi_select;
/// Width of the dialog.
const WIDTH: f32 = 760.0;

/// The width of the label column of a runtime row.
const LABEL_WIDTH: f32 = 140.0;

/// The width of a build dropdown, wide enough for a full folder name.
const SELECT_WIDTH: f32 = 300.0;

/// The width of the port field.
const PORT_WIDTH: f32 = 160.0;

/// The width of the Start with field.
const START_WITH_WIDTH: f32 = 460.0;

/// Space between the label, the field and the hint of a runtime row.
const COLUMN_GAP: f32 = 16.0;

/// Space between runtime rows.
const ROW_GAP: f32 = 8.0;

/// The templates in the order of the grid.
const TEMPLATES: [Template; 8] = [
    Template::Blank,
    Template::Joomla,
    Template::WordPress,
    Template::Laravel,
    Template::NextJs,
    Template::Nuxt,
    Template::Vite,
    Template::Existing,
];

/// The runtime picked in the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    Php,
    Node,
    Bun,
}

/// The New project form.
#[derive(Debug, Clone)]
pub struct Form {
    pub template: Template,
    pub name: String,
    /// The user typed a name; it is no longer suggested.
    pub name_edited: bool,
    pub folder: String,
    /// The user typed or picked a folder; it no longer follows the name.
    pub folder_edited: bool,
    /// The domain without its suffix (`.localhost` or the one set in Settings).
    pub domain: String,
    /// The user typed a domain; it no longer follows the name.
    pub domain_edited: bool,
    pub aliases: String,
    pub runtime: RuntimeKind,
    pub php: String,
    pub web_server: WebServerKind,
    pub server_version: String,
    pub node: String,
    /// The Node.js of a PHP project other than Laravel (design updates AG.1); empty for None.
    pub php_node: String,
    /// The user picked the Node.js of a PHP project; Existing folder no longer suggests one.
    pub php_node_edited: bool,
    /// The folder Existing folder last suggested the Node.js of a PHP project for, so the
    /// folder is looked at only when it changes.
    pub php_node_folder: Option<String>,
    pub bun: String,
    /// The port typed by the user; empty for Auto.
    pub port: String,
    pub vite: ViteFlavour,
    /// The commands from On start commands, or `None` for the template's defaults.
    pub commands: Option<Commands>,
    /// On start commands is open on top of this dialog.
    pub editing_commands: Option<on_start::Form>,
    /// The name of the project being created, while the core works on it.
    pub creating: Option<String>,
    /// The newest task id in the snapshot when Create was clicked. The creation's task is
    /// newer, so an earlier create of the same name (one that was cancelled) is never read as
    /// this one.
    pub creating_after: u64,
    /// The creation's task has been in a snapshot. A task leaves the snapshot a few seconds
    /// after it ends; once it was seen, its absence means the create has ended.
    pub creating_seen: bool,
    /// Why the last create failed.
    pub error: Option<String>,
    /// The database instances the project starts with, by name.
    pub start_with: Vec<String>,
    /// The user changed Start with; it no longer follows the template's suggestion.
    pub start_with_edited: bool,
    /// The Start with list is open.
    pub start_with_open: bool,
}

impl Form {
    /// Creates an empty form for a template; names, folders and versions are filled in on
    /// the first frame.
    ///
    /// * `template` - the selected template.
    pub fn new(template: Template) -> Form {
        let runtime = match needs_php(template) {
            Some(false) => RuntimeKind::Node,
            _ => RuntimeKind::Php,
        };
        Form {
            template,
            name: String::new(),
            name_edited: false,
            folder: String::new(),
            folder_edited: false,
            domain: String::new(),
            domain_edited: false,
            aliases: String::new(),
            runtime,
            php: String::new(),
            web_server: WebServerKind::Apache,
            server_version: String::new(),
            node: String::new(),
            php_node: String::new(),
            php_node_edited: false,
            php_node_folder: None,
            bun: String::new(),
            port: String::new(),
            vite: ViteFlavour::React,
            commands: None,
            editing_commands: None,
            creating: None,
            creating_after: 0,
            creating_seen: false,
            error: None,
            start_with: Vec::new(),
            start_with_edited: false,
            start_with_open: false,
        }
    }

    /// Picks another template: the runtime follows what it needs and the commands go back to
    /// its defaults.
    ///
    /// * `template` - the new template.
    fn set_template(&mut self, template: Template) {
        if self.template == template {
            return;
        }
        self.template = template;
        match needs_php(template) {
            Some(true) => self.runtime = RuntimeKind::Php,
            Some(false) if self.runtime == RuntimeKind::Php => self.runtime = RuntimeKind::Node,
            _ => {}
        }
        self.commands = None;
        if !self.name_edited {
            self.name.clear();
        }
    }

    /// Returns the selected Node.js or Bun version.
    fn js_version(&self) -> &str {
        if self.runtime == RuntimeKind::Bun {
            &self.bun
        } else {
            &self.node
        }
    }

    /// Returns whether this is a Blank project, with PHP, Node.js or Bun (1.4b, 1.4g): it
    /// offers "Open a terminal in the folder after creating".
    fn is_blank(&self) -> bool {
        self.template == Template::Blank
    }

    /// Returns the Node.js a PHP project gets: Laravel's required one, or the one picked for
    /// the other PHP templates. `None` for None, and for Node.js and Bun projects.
    fn php_node_pin(&self) -> Option<String> {
        if self.runtime != RuntimeKind::Php {
            return None;
        }
        let pin = if self.template == Template::Laravel {
            &self.node
        } else {
            &self.php_node
        };
        if pin.is_empty() {
            None
        } else {
            Some(pin.clone())
        }
    }

    /// Fills what the user has not typed: a free name, the folder and domain from the name,
    /// and the default versions.
    ///
    /// * `snapshot` - the projects, folders, settings and components.
    fn fill(&mut self, snapshot: &Snapshot) {
        if !self.name_edited && self.name.is_empty() {
            self.name = free_name(snapshot, suggested_name(self.template));
        }
        if !self.folder_edited {
            self.folder = snapshot
                .folders
                .projects
                .join(&self.name)
                .display()
                .to_string();
        }
        if !self.domain_edited {
            self.domain = self.name.clone();
        }
        let defaults = &snapshot.settings.defaults;
        if self.php.is_empty() {
            self.php = default_version(snapshot, ComponentKind::Php, &defaults.php, None);
        }
        if self.server_version.is_empty() {
            self.server_version = default_server(snapshot, self.web_server);
        }
        // A template that needs a newer Node.js than the picked one gets the default among
        // the builds it allows.
        let minimum = node_minimum(self.template);
        if self.node.is_empty() || !node_allowed(snapshot, &self.node, minimum) {
            self.node = default_version(snapshot, ComponentKind::Node, &defaults.node, minimum);
        }
        if self.bun.is_empty() {
            self.bun = default_version(snapshot, ComponentKind::Bun, &defaults.bun, None);
        }
        // Existing folder with a package.json suggests the default Node.js for a PHP project
        // instead of None, until the user picks one.
        if self.template == Template::Existing
            && self.runtime == RuntimeKind::Php
            && !self.php_node_edited
            && self.php_node_folder.as_deref() != Some(self.folder.as_str())
        {
            let folder = self.folder.trim();
            self.php_node = if !folder.is_empty() && php_folder_wants_node(Path::new(folder)) {
                default_version(snapshot, ComponentKind::Node, &defaults.node, None)
            } else {
                String::new()
            };
            self.php_node_folder = Some(self.folder.clone());
        }
        // Joomla, WordPress and Laravel start with the first MySQL or MariaDB instance until
        // the user picks; an instance that was removed meanwhile leaves the list.
        let choices = multi_select::Choice::all(snapshot);
        if self.start_with_edited {
            self.start_with
                .retain(|name| choices.iter().any(|choice| choice.name == *name));
        } else {
            self.start_with = multi_select::suggested(self.template, &choices);
        }
    }

    /// Returns a runtime with the picked versions, for the template's default commands.
    fn runtime_for_defaults(&self) -> Runtime {
        match self.runtime {
            RuntimeKind::Php => Runtime::Php(PhpRuntime {
                php: self.php.clone(),
                web_server: WebServer {
                    kind: self.web_server,
                    version: self.server_version.clone(),
                },
                backend_port: Port(0),
                fastcgi_port: Port(0),
                workers: 1,
                node: self.php_node_pin(),
            }),
            RuntimeKind::Node | RuntimeKind::Bun => Runtime::Js(JsRuntime {
                engine: self.engine(),
                version: self.js_version().to_owned(),
                app_port: Port(0),
            }),
        }
    }

    /// Returns Node.js or Bun.
    fn engine(&self) -> JsEngine {
        if self.runtime == RuntimeKind::Bun {
            JsEngine::Bun
        } else {
            JsEngine::Node
        }
    }

    /// Returns the On start commands the project will get: the edited ones, or the
    /// template's defaults. `None` for Existing folder, whose commands come from the folder.
    fn shown_commands(&self) -> Option<Commands> {
        if let Some(commands) = &self.commands {
            return Some(commands.clone());
        }
        if self.template == Template::Existing {
            return None;
        }
        let (commands, _) = default_commands(
            self.template,
            &self.runtime_for_defaults(),
            std::path::Path::new(""),
        );
        Some(commands)
    }

    /// Returns the command that creates the project, or why it cannot be created yet.
    ///
    /// * `snapshot` - the existing projects and components.
    /// * `open_terminal` - "Open a terminal in the folder after creating".
    fn request(&self, snapshot: &Snapshot, open_terminal: bool) -> Result<CreateProject, String> {
        let name = self.name.trim();
        let id = ProjectId::new(name)?;
        for view in &snapshot.projects {
            if view.project.name == id {
                return Err(format!("A project named {name} already exists."));
            }
        }
        let folder = self.folder.trim();
        if folder.is_empty() {
            return Err("Pick a folder for the project.".to_owned());
        }
        let folder = PathBuf::from(folder);
        for view in &snapshot.projects {
            if view.project.folder == folder {
                return Err(format!(
                    "That folder belongs to the project {}.",
                    view.name()
                ));
            }
        }
        let suffix = &snapshot.settings.proxy.domain_suffix;
        let domain = full_domain(&self.domain, suffix)?;
        let aliases = parse_aliases(&self.aliases, suffix)?;
        for view in &snapshot.projects {
            let mut used = vec![view.project.domain.clone()];
            used.extend(view.project.aliases.iter().cloned());
            for name in std::iter::once(&domain).chain(aliases.iter()) {
                if used.contains(name) {
                    return Err(format!("{name} is used by the project {}.", view.name()));
                }
            }
        }
        let port = match self.port.trim() {
            "" => None,
            text => match text.parse::<u16>() {
                Ok(number) if number > 0 => Some(Port(number)),
                _ => return Err("The port must be a number from 1 to 65535.".to_owned()),
            },
        };
        let runtime = match self.runtime {
            RuntimeKind::Php => {
                if self.php.is_empty() {
                    return Err("No PHP version is installed or in the catalog.".to_owned());
                }
                if self.server_version.is_empty() {
                    return Err(format!(
                        "No {} version is installed or in the catalog.",
                        format::web_server_name(self.web_server)
                    ));
                }
                RuntimeRequest::Php {
                    php: self.php.clone(),
                    web_server: self.web_server,
                    web_server_version: self.server_version.clone(),
                    node: self.php_node_pin(),
                }
            }
            RuntimeKind::Node | RuntimeKind::Bun => {
                if self.js_version().is_empty() {
                    return Err(format!(
                        "No {} version is installed or in the catalog.",
                        format::engine_full_name(self.engine())
                    ));
                }
                RuntimeRequest::Js {
                    engine: self.engine(),
                    version: self.js_version().to_owned(),
                }
            }
        };
        Ok(CreateProject {
            name: name.to_owned(),
            folder,
            domain,
            aliases,
            template: self.template,
            runtime,
            commands: self.commands.clone(),
            vite: self.vite,
            port,
            open_terminal: self.is_blank() && open_terminal,
            start_with: self.start_with.clone(),
        })
    }
}

/// What the body asked for besides typing.
#[derive(Debug, Default)]
struct Actions {
    edit_commands: bool,
    open_databases: bool,
    browse: bool,
}

/// Draws New project and creates the project on Create.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the latest snapshot.
/// * `core` - for sending the command.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let mut form = state
        .dialogs
        .new_project
        .take()
        .unwrap_or_else(|| Form::new(Template::Blank));
    form.fill(snapshot);
    if let Some(name) = form.creating.clone() {
        match creation_state(snapshot, &name, form.creating_after, form.creating_seen) {
            Creation::Running => {
                form.creating_seen |= creation_task(snapshot, &name, form.creating_after).is_some();
            }
            Creation::Ended => form.creating = None,
            Creation::Failed(message) => {
                form.error = Some(message);
                form.creating = None;
            }
            Creation::Finished => {
                dialogs::close(state);
                return;
            }
        }
    }
    let mut open_terminal = state.dialogs.open_terminal;
    let request = form.request(snapshot, open_terminal);
    let busy = form.creating.is_some();
    // The running creation, so Cancel can stop it.
    let creation_task = form
        .creating
        .as_ref()
        .and_then(|name| creation_task(snapshot, name, form.creating_after))
        .filter(|task| task.state == TaskState::Running);
    let cancel_asked = creation_task.is_some_and(|task| state.cancelling.is_asked(task.id));
    let mut actions = Actions::default();
    let mut create = false;
    let mut cancel = false;
    let closed = dialogs::growing_frame(
        ctx,
        page,
        "new-project",
        "New project",
        WIDTH,
        &mut (&mut form, &mut open_terminal),
        |ui, (form, open_terminal)| {
            ui.add_enabled_ui(!busy, |ui| {
                body(ui, form, snapshot, open_terminal, &mut actions);
            });
        },
        |ui, (form, open_terminal)| {
            let label = if form.is_blank() && **open_terminal {
                "Create and open terminal"
            } else {
                "Create project"
            };
            let button = PenButton::primary(label).enabled(request.is_ok() && !busy);
            if ui.add(button).clicked() {
                create = true;
            }
            let cancel_button = if cancel_asked {
                PenButton::new("Cancelling…").enabled(false)
            } else {
                PenButton::new("Cancel").enabled(!busy || creation_task.is_some())
            };
            if ui.add(cancel_button).clicked() {
                cancel = true;
            }
            ui.add_space(4.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                footer_text(ui, form, snapshot, &request);
            });
        },
    );
    state.dialogs.open_terminal = open_terminal;

    if let Some(mut commands_form) = form.editing_commands.take() {
        let title = format!("On start commands · {}", form.name);
        let folder = PathBuf::from(&form.folder);
        let outcome = on_start::draw(
            ctx,
            page,
            &mut commands_form,
            &title,
            &folder,
            &FolderInfo::default(),
            "Used from the project's first start.",
        );
        match outcome {
            on_start::Outcome::Open => form.editing_commands = Some(commands_form),
            on_start::Outcome::Save(commands) => form.commands = Some(commands),
            on_start::Outcome::Cancel => {}
        }
    } else if (closed || cancel) && !busy {
        dialogs::close(state);
        return;
    } else if cancel && let Some(task) = creation_task {
        // The dialog stays open; the creation ends as Cancelled and the form can be used again.
        state.cancelling.ask(core, task.id);
    }

    if actions.edit_commands {
        let commands = form.shown_commands().unwrap_or_default();
        let engine = match form.runtime {
            RuntimeKind::Php => on_start::Engine::Php {
                with_node: form.template == Template::Laravel,
            },
            RuntimeKind::Node => on_start::Engine::Node,
            RuntimeKind::Bun => on_start::Engine::Bun,
        };
        form.editing_commands = Some(on_start::Form::new(
            on_start::Target::NewProject,
            &commands,
            &FolderInfo::default(),
            engine,
        ));
    }
    if actions.browse {
        browse(&mut form, snapshot);
    }
    if create && let Ok(request) = request {
        form.error = None;
        form.creating = Some(request.name.clone());
        form.creating_after = newest_task_id(snapshot);
        form.creating_seen = false;
        core.send(Command::CreateProject(request));
    }
    if actions.open_databases {
        dialogs::close(state);
        state.navigate(Page::Databases);
        return;
    }
    state.dialogs.new_project = Some(form);
}

/// How the creation of a project is going.
enum Creation {
    Running,
    Failed(String),
    Finished,
    /// The task left the snapshot before the dialog read how it ended (the window was not
    /// drawn for a while) and no project was saved: the form can be used again.
    Ended,
}

/// Returns the newest task id in the snapshot, among the tasks and the creates that ended and
/// have left them, or 0 when there is none. An older create of the same name kept in
/// `ended_creates` is then never read as the new one.
///
/// * `snapshot` - the tasks and the ended creates.
fn newest_task_id(snapshot: &Snapshot) -> u64 {
    snapshot
        .tasks
        .iter()
        .chain(snapshot.ended_creates.iter())
        .map(|task| task.id)
        .max()
        .unwrap_or(0)
}

/// Finds the task of the create the dialog started: among the tasks, or among the creates
/// that ended and have left them already (a create that failed at once while the window was
/// not drawn), so its message still reaches the dialog.
///
/// * `snapshot` - the tasks and the ended creates.
/// * `name` - the project being created.
/// * `after` - the newest task id when Create was clicked; older tasks are earlier creates.
///
/// Returns the task, or `None` while the core has not taken the command yet.
fn creation_task<'a>(snapshot: &'a Snapshot, name: &str, after: u64) -> Option<&'a Task> {
    let is_this_create = |task: &&Task| {
        task.id > after
            && matches!(&task.kind, TaskKind::CreateProject { name: task_name } if task_name == name)
    };
    snapshot
        .tasks
        .iter()
        .rev()
        .find(is_this_create)
        .or_else(|| snapshot.ended_creates.iter().rev().find(is_this_create))
}

/// Reads the creation task of a project from the snapshot.
///
/// * `snapshot` - the tasks and projects.
/// * `name` - the project being created.
/// * `after` - the newest task id when Create was clicked.
/// * `seen` - the task has been in an earlier snapshot.
fn creation_state(snapshot: &Snapshot, name: &str, after: u64, seen: bool) -> Creation {
    let task = creation_task(snapshot, name, after);
    match task.map(|task| &task.state) {
        Some(TaskState::Running) => Creation::Running,
        Some(TaskState::Failed { message }) => Creation::Failed(message.clone()),
        Some(TaskState::Cancelled) => Creation::Failed("Cancelled.".to_owned()),
        Some(TaskState::Done) => Creation::Finished,
        None => {
            let exists = snapshot.projects.iter().any(|view| view.name() == name);
            if exists {
                Creation::Finished
            } else if seen {
                Creation::Ended
            } else {
                Creation::Running
            }
        }
    }
}

/// Draws the text left of the footer buttons: the create progress, the last error, or why
/// Create is disabled.
///
/// * `ui` - the footer.
/// * `form` - the form.
/// * `snapshot` - for the task progress.
/// * `request` - the command, or why there is none.
fn footer_text(
    ui: &mut Ui,
    form: &Form,
    snapshot: &Snapshot,
    request: &Result<CreateProject, String>,
) {
    let theme = theme();
    if let Some(name) = &form.creating {
        let task = creation_task(snapshot, name, form.creating_after);
        let text = match task {
            Some(task) => match task.total_bytes {
                Some(total) if total > 0 => {
                    let percent = task.done_bytes.saturating_mul(100) / total;
                    format!("{} · {percent}%", task.step)
                }
                _ => task.step.clone(),
            },
            None => "Creating…".to_owned(),
        };
        pen::wrapped(ui, text, theme.body(12.0), theme.muted);
        return;
    }
    if let Some(error) = &form.error {
        pen::wrapped(ui, error.as_str(), theme.body(12.0), theme.error_text);
        return;
    }
    if let Err(problem) = request
        && !form.name.trim().is_empty()
    {
        pen::wrapped(ui, problem.as_str(), theme.body(12.0), theme.error_text);
    }
}

/// Draws the form.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `snapshot` - versions, ports and Mailpit.
/// * `open_terminal` - "Open a terminal in the folder after creating".
/// * `actions` - what was clicked.
fn body(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    open_terminal: &mut bool,
    actions: &mut Actions,
) {
    let theme = theme();
    pen::text(ui, "Template", theme.bold(13.0), theme.ink);
    ui.add_space(8.0);
    template_grid(ui, form);
    ui.add_space(16.0);
    fields(ui, form, snapshot, actions);
    ui.add_space(16.0);
    on_start_line(ui, form, actions);
    ui.add_space(10.0);
    services_note(ui, form, snapshot, actions);
    ui.add_space(16.0);
    if form.is_blank() {
        pen::checkbox(
            ui,
            open_terminal,
            "Open a terminal in the folder after creating",
            true,
        );
        ui.add_space(16.0);
    }
    template_note(ui, form, snapshot);
}

/// Draws the eight template tiles in two rows.
///
/// * `ui` - the body.
/// * `form` - the form; a click picks the template.
fn template_grid(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    let gap = 8.0;
    let width = ((ui.available_width() - 3.0 * gap) / 4.0).floor();
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    for (index, template) in TEMPLATES.iter().enumerate() {
        let column = (index % 4) as f32;
        let row = (index / 4) as f32;
        let rect = Rect::from_min_size(
            Pos2::new(left + column * (width + gap), top + row * (44.0 + gap)),
            Vec2::new(width, 44.0),
        );
        let label = template_title(*template);
        let response = ui
            .interact(
                rect,
                ui.scope_id().with(("template", index)),
                Sense::click(),
            )
            .accessible_name(label);
        if response.clicked() {
            form.set_template(*template);
        }
        let selected = form.template == *template;
        let (fill, stroke) = if selected {
            (theme.primary_tint, Stroke::new(2.0, theme.primary))
        } else if response.hovered() {
            (
                theme.subtle,
                Stroke::new(theme.stroke_control, theme.control),
            )
        } else {
            (
                theme.surface,
                Stroke::new(theme.stroke_control, theme.control),
            )
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(7),
            fill,
            stroke,
            StrokeKind::Inside,
        );
        painter.text(
            Pos2::new(rect.left() + 13.0, rect.center().y - 6.0),
            Align2::LEFT_CENTER,
            label,
            theme.body(13.0),
            theme.ink,
        );
        painter.text(
            Pos2::new(rect.left() + 13.0, rect.center().y + 11.0),
            Align2::LEFT_CENTER,
            template_detail(*template),
            theme.body(10.0),
            theme.muted,
        );
    }
    ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 2.0 * 44.0 + gap),
        Sense::hover(),
    );
}

/// Returns a template's name on its tile.
///
/// * `template` - the template.
fn template_title(template: Template) -> &'static str {
    if template == Template::Existing {
        "Existing folder"
    } else {
        format::template_name(template)
    }
}

/// Returns the small line under a template's name.
///
/// * `template` - the template.
fn template_detail(template: Template) -> &'static str {
    match template {
        Template::Blank => "PHP, Node or Bun",
        Template::Joomla | Template::WordPress => "latest · PHP",
        Template::Laravel => "Composer · PHP",
        Template::NextJs | Template::Nuxt => "Node or Bun",
        Template::Vite => "React or Vue",
        Template::Existing => "PHP or Node",
    }
}

/// Draws the fields: name, folder, domain and aliases in two columns, then the runtime rows.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - versions and ports.
/// * `actions` - Browse.
fn fields(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, actions: &mut Actions) {
    let column = ((ui.available_width() - 16.0) / 2.0).floor();
    two_columns(
        ui,
        column,
        form,
        |ui, form| {
            dialogs::label(ui, "Name");
            if dialogs::input(ui, "Name", &mut form.name, column, false, "").changed() {
                form.name_edited = true;
                form.name = form.name.to_lowercase();
            }
        },
        |ui, form| {
            dialogs::label(ui, "Folder");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let browse = PenButton::new("Browse");
                let browse_width = 72.0;
                let field = column - browse_width - 6.0;
                if dialogs::input(ui, "Folder", &mut form.folder, field, true, "").changed() {
                    form.folder_edited = true;
                }
                if ui.add(browse.min_width(browse_width)).clicked() {
                    actions.browse = true;
                }
            });
        },
    );
    ui.add_space(14.0);
    two_columns(
        ui,
        column,
        form,
        |ui, form| {
            dialogs::label(ui, "Domain");
            let suffix = &snapshot.settings.proxy.domain_suffix;
            if domain_field(ui, &mut form.domain, suffix, column).changed() {
                form.domain_edited = true;
            }
        },
        |ui, form| {
            dialogs::label(ui, "Aliases");
            dialogs::input(
                ui,
                "Aliases",
                &mut form.aliases,
                column,
                true,
                &format!(
                    "Optional, e.g. j5.{}",
                    snapshot.settings.proxy.domain_suffix
                ),
            );
        },
    );
    ui.add_space(18.0);
    runtime_rows(ui, form, snapshot);
    ui.add_space(ROW_GAP);
    start_with_row(ui, form, snapshot, actions);
}

/// Draws the Start with row (1.4c): the label, the multi-select of database instances and
/// the hint under it.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - the instances.
/// * `actions` - the Databases link.
fn start_with_row(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, actions: &mut Actions) {
    let theme = theme();
    let choices = multi_select::Choice::all(snapshot);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let (label, _) = ui.allocate_exact_size(
            Vec2::new(LABEL_WIDTH + COLUMN_GAP, FIELD_HEIGHT),
            Sense::hover(),
        );
        ui.painter().text(
            Pos2::new(label.left(), label.top() + FIELD_HEIGHT / 2.0),
            Align2::LEFT_CENTER,
            "Start with",
            theme.body(13.0),
            theme.ink,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let width = START_WITH_WIDTH.min(ui.available_width());
            let outcome = multi_select::show(
                ui,
                "Start with",
                &choices,
                &mut form.start_with,
                &mut form.start_with_open,
                width,
                FIELD_HEIGHT,
            );
            if outcome.changed {
                form.start_with_edited = true;
            }
            if outcome.open_databases {
                actions.open_databases = true;
            }
            pen::text(
                ui,
                "Started before the project; never stopped with it.",
                theme.body(12.0),
                theme.muted,
            );
        });
    });
}

/// Draws the muted line under On start (1.4): where mail from PHP goes, and where databases
/// are made. Node.js and Bun projects get only the second sentence.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - Mailpit's port.
/// * `actions` - the Databases link.
fn services_note(ui: &mut Ui, form: &Form, snapshot: &Snapshot, actions: &mut Actions) {
    let theme = theme();
    let small = theme.body(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if form.runtime == RuntimeKind::Php {
            let mail_port = snapshot
                .mailpit
                .port
                .unwrap_or(snapshot.settings.ports.mailpit_smtp);
            pen::text(
                ui,
                "Mail from PHP goes to Mailpit (",
                small.clone(),
                theme.muted,
            );
            pen::text(ui, format!(":{mail_port}"), theme.mono(12.0), theme.muted);
            pen::text(ui, "). ", small.clone(), theme.muted);
        }
        pen::text(ui, "Create databases in ", small.clone(), theme.muted);
        if pen::link(ui, "Databases", 12.0).clicked() {
            actions.open_databases = true;
        }
        pen::text(ui, ".", small, theme.muted);
    });
}

/// Lays out two equal columns side by side.
///
/// * `ui` - the body.
/// * `width` - the width of each column.
/// * `form` - the form both columns change.
/// * `left` - draws the left column.
/// * `right` - draws the right column.
fn two_columns(
    ui: &mut Ui,
    width: f32,
    form: &mut Form,
    left: impl FnOnce(&mut Ui, &mut Form),
    right: impl FnOnce(&mut Ui, &mut Form),
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
            left(ui, form)
        });
        ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
            right(ui, form)
        });
    });
}

/// Draws the domain field with its fixed ending (`.localhost` or the suffix set in Settings).
///
/// * `ui` - the column.
/// * `domain` - the domain without the ending.
/// * `ending` - the suffix without its dot.
/// * `width` - the field's width.
///
/// Returns the text edit's response.
pub fn domain_field(ui: &mut Ui, domain: &mut String, ending: &str, width: f32) -> egui::Response {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, FIELD_HEIGHT), Sense::hover());
    let suffix = ui
        .painter()
        .layout_no_wrap(format!(".{ending}"), theme.mono(12.0), theme.muted);
    let suffix_width = suffix.size().x + 20.0;
    let suffix_rect =
        Rect::from_min_max(Pos2::new(rect.right() - suffix_width, rect.top()), rect.max);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), theme.surface);
    painter.rect_filled(
        suffix_rect,
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 6,
            se: 6,
        },
        theme.paper,
    );
    painter.line_segment(
        [suffix_rect.left_top(), suffix_rect.left_bottom()],
        Stroke::new(theme.stroke_line, theme.control),
    );
    painter.galley(
        Pos2::new(
            suffix_rect.left() + 10.0,
            rect.center().y - suffix.size().y / 2.0,
        ),
        suffix,
        theme.muted,
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(theme.stroke_line, theme.control),
        StrokeKind::Inside,
    );
    let text_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 10.0, rect.top() + 1.0),
        Pos2::new(suffix_rect.left() - 6.0, rect.bottom() - 1.0),
    );
    dialogs::edit_in(ui, text_rect, "Domain", domain, true, "")
}

/// Draws the runtime and web server rows, one field per row with its label on the left and
/// the picked build's version in grey beside it (as Settings, 4.1b), so build folder names
/// show in full: Runtime (unless the template needs PHP), the PHP, Node.js or Bun build, Web
/// server and its build for PHP, Framework for Vite, and the port.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - versions and ports.
fn runtime_rows(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, ROW_GAP);
        let needs = needs_php(form.template);
        if needs != Some(true) {
            let mut kinds = Vec::new();
            if needs.is_none() {
                kinds.push(RuntimeKind::Php);
            }
            kinds.push(RuntimeKind::Node);
            kinds.push(RuntimeKind::Bun);
            field_row(ui, "Runtime", "", |ui| {
                let labels: Vec<Segment<'_>> = kinds
                    .iter()
                    .map(|kind| {
                        Segment::new(match kind {
                            RuntimeKind::Php => "PHP",
                            RuntimeKind::Node => "Node.js",
                            RuntimeKind::Bun => "Bun",
                        })
                    })
                    .collect();
                let mut selected = kinds
                    .iter()
                    .position(|kind| *kind == form.runtime)
                    .unwrap_or(0);
                if pen::segmented(ui, &mut selected, &labels, FIELD_HEIGHT, 13.0) {
                    form.runtime = kinds[selected];
                    form.commands = None;
                }
            });
        }
        match form.runtime {
            RuntimeKind::Php => {
                version_row(
                    ui,
                    "PHP version",
                    snapshot,
                    ComponentKind::Php,
                    &mut form.php,
                    None,
                );
                field_row(ui, "Web server", "", |ui| {
                    let mut selected = match form.web_server {
                        WebServerKind::Apache => 0,
                        WebServerKind::Nginx => 1,
                    };
                    let segments = [Segment::new("Apache"), Segment::new("Nginx")];
                    if pen::segmented(ui, &mut selected, &segments, FIELD_HEIGHT, 13.0) {
                        form.web_server = if selected == 0 {
                            WebServerKind::Apache
                        } else {
                            WebServerKind::Nginx
                        };
                        form.server_version = default_server(snapshot, form.web_server);
                    }
                });
                let (label, kind) = match form.web_server {
                    WebServerKind::Apache => ("Apache version", ComponentKind::Apache),
                    WebServerKind::Nginx => ("Nginx version", ComponentKind::Nginx),
                };
                version_row(ui, label, snapshot, kind, &mut form.server_version, None);
            }
            RuntimeKind::Node => {
                version_row(
                    ui,
                    "Node.js version",
                    snapshot,
                    ComponentKind::Node,
                    &mut form.node,
                    node_minimum(form.template),
                );
            }
            RuntimeKind::Bun => {
                version_row(
                    ui,
                    "Bun version",
                    snapshot,
                    ComponentKind::Bun,
                    &mut form.bun,
                    None,
                );
            }
        }
        if form.runtime != RuntimeKind::Php && form.template == Template::Vite {
            field_row(ui, "Framework", "", |ui| {
                let mut selected = match form.vite {
                    ViteFlavour::React => 0,
                    ViteFlavour::Vue => 1,
                };
                let segments = [Segment::new("React"), Segment::new("Vue")];
                if pen::segmented(ui, &mut selected, &segments, FIELD_HEIGHT, 13.0) {
                    form.vite = if selected == 0 {
                        ViteFlavour::React
                    } else {
                        ViteFlavour::Vue
                    };
                }
            });
        }
        let (label, port) = if form.runtime == RuntimeKind::Php {
            (
                "Backend port",
                next_port(snapshot, snapshot.settings.ports.web),
            )
        } else {
            (
                "App port",
                next_port(snapshot, snapshot.settings.ports.node),
            )
        };
        let hint = match port {
            Some(port) => format!("Auto ({port})"),
            None => "Auto".to_owned(),
        };
        field_row(ui, label, "", |ui| {
            dialogs::input(ui, label, &mut form.port, PORT_WIDTH, false, &hint);
        });
        if form.runtime == RuntimeKind::Php {
            php_node_row(ui, form, snapshot);
        }
    });
}

/// Draws the Node.js version row of a PHP project (1.4, 1.4f, 1.4g): the dropdown with the
/// picked build's version beside it and a grey line under it. Laravel needs a Node.js and
/// offers only the builds Vite runs on; the other templates offer None first.
///
/// * `ui` - the runtime rows.
/// * `form` - the form.
/// * `snapshot` - the components.
fn php_node_row(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let theme = theme();
    let label = "Node.js version";
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        if form.template == Template::Laravel {
            version_row(
                ui,
                label,
                snapshot,
                ComponentKind::Node,
                &mut form.node,
                node_minimum(form.template),
            );
        } else {
            let (mut values, builds) = version_choices(snapshot, ComponentKind::Node, None);
            let mut choices = vec![form::BuildChoice::plain("None")];
            choices.extend(builds);
            values.insert(0, String::new());
            let mut selected = if form.php_node.is_empty() {
                0
            } else {
                picked_index(snapshot, ComponentKind::Node, &form.php_node, &values[1..]) + 1
            };
            let hint = choices
                .get(selected)
                .map(|choice| choice.detail.clone())
                .unwrap_or_default();
            field_row(ui, label, &hint, |ui| {
                if form::build_select(
                    ui,
                    label,
                    &mut selected,
                    &choices,
                    SELECT_WIDTH,
                    FIELD_HEIGHT,
                ) && let Some(value) = values.get(selected)
                {
                    form.php_node = value.clone();
                    form.php_node_edited = true;
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(LABEL_WIDTH + COLUMN_GAP);
            if form.template == Template::Laravel {
                pen::wrapped(
                    ui,
                    "Required: Laravel builds its CSS and JS with Vite.",
                    theme.body(12.0),
                    theme.muted,
                );
            } else {
                dialogs::paragraph(
                    ui,
                    &[
                        ("For npm commands such as ", Part::Plain),
                        ("npm run build", Part::Code),
                        (". PenDevo runs ", Part::Plain),
                        ("npm install", Part::Code),
                        (" on start when package.json exists.", Part::Plain),
                    ],
                    12.0,
                    theme.muted,
                    theme.muted,
                );
            }
        });
    });
}

/// Draws one runtime row: the label on the left, the field, and a grey hint on the right, all
/// centred on the row.
///
/// * `ui` - the body.
/// * `label` - the label.
/// * `hint` - the grey text beside the field, such as "8.3.14 · NTS x64"; empty for none.
/// * `field` - draws the field, at most [`SELECT_WIDTH`] wide.
fn field_row(ui: &mut Ui, label: &str, hint: &str, field: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let width = ui.available_width();
    let field_left = LABEL_WIDTH + COLUMN_GAP;
    let hint_left = field_left + SELECT_WIDTH + COLUMN_GAP;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, FIELD_HEIGHT), Sense::hover());
    let middle = rect.center().y;
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left(), middle),
        Align2::LEFT_CENTER,
        label,
        theme.body(13.0),
        theme.ink,
    );
    if !hint.is_empty() {
        let mut job = LayoutJob::single_section(
            hint.to_owned(),
            egui::TextFormat::simple(theme.body(12.0), theme.muted),
        );
        job.wrap.max_width = (width - hint_left).max(40.0);
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        ui.painter().galley(
            Pos2::new(rect.left() + hint_left, middle - galley.size().y / 2.0),
            galley,
            theme.muted,
        );
    }
    let field_rect = Rect::from_min_size(
        Pos2::new(rect.left() + field_left, rect.top()),
        Vec2::new(SELECT_WIDTH, FIELD_HEIGHT),
    );
    let mut field_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field(&mut field_ui);
}

/// Draws a runtime row with a build dropdown and the picked build's version beside it.
///
/// * `ui` - the body.
/// * `label` - the row's label, also the dropdown's name for screen readers.
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `current` - the picked version, changed on a pick.
/// * `minimum` - the oldest Node.js the template runs on; older builds are left out.
fn version_row(
    ui: &mut Ui,
    label: &str,
    snapshot: &Snapshot,
    kind: ComponentKind,
    current: &mut String,
    minimum: Option<NodeMinimum>,
) {
    let (values, choices) = version_choices(snapshot, kind, minimum);
    let hint = choices
        .get(picked_index(snapshot, kind, current, &values))
        .map(|choice| choice.detail.clone())
        .unwrap_or_default();
    field_row(ui, label, &hint, |ui| {
        version_select(ui, label, snapshot, kind, current, SELECT_WIDTH, minimum);
    });
}

/// Returns the position of the picked version among a dropdown's values; 0 when it is not
/// there. A version (from Settings → Defaults) finds the build it resolves to.
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `current` - the picked version.
/// * `values` - the dropdown's values.
fn picked_index(
    snapshot: &Snapshot,
    kind: ComponentKind,
    current: &str,
    values: &[String],
) -> usize {
    let pin = snapshot
        .components
        .build(kind, current)
        .map(format::build_pin)
        .unwrap_or_else(|| current.to_owned());
    values
        .iter()
        .position(|value| value == current || *value == pin)
        .unwrap_or(0)
}

/// Draws a version dropdown: installed versions first, then downloadable ones.
///
/// * `ui` - where to draw.
/// * `name` - what it picks, unique in the dialog.
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `current` - the picked version, changed on a pick.
/// * `width` - the dropdown's width.
/// * `minimum` - the oldest Node.js the template runs on; older builds are left out.
fn version_select(
    ui: &mut Ui,
    name: &str,
    snapshot: &Snapshot,
    kind: ComponentKind,
    current: &mut String,
    width: f32,
    minimum: Option<NodeMinimum>,
) {
    let (values, labels) = version_choices(snapshot, kind, minimum);
    if values.is_empty() {
        let mut nothing = 0;
        form::build_select(
            ui,
            name,
            &mut nothing,
            &[form::BuildChoice::nothing("Nothing to install")],
            width,
            FIELD_HEIGHT,
        );
        return;
    }
    let mut selected = picked_index(snapshot, kind, current, &values);
    if form::build_select(ui, name, &mut selected, &labels, width, FIELD_HEIGHT)
        && let Some(value) = values.get(selected)
    {
        *current = value.clone();
    }
}

/// Returns what a build dropdown offers: the installed builds newest first, each shown by its
/// folder name with "8.4.16 · NTS x64" (design updates T) and saved as its id, then the
/// catalog's other releases as "8.2.29 (download)", saved as the version. Archived releases
/// (older builds and older Node.js majors) are not offered unless they are installed.
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `minimum` - the oldest Node.js the template runs on; older builds and releases are left
///   out.
///
/// Returns the values and the choices, in the same order.
fn version_choices(
    snapshot: &Snapshot,
    kind: ComponentKind,
    minimum: Option<NodeMinimum>,
) -> (Vec<String>, Vec<form::BuildChoice>) {
    let components = &snapshot.components;
    let new_enough = |version: &str| minimum.is_none_or(|minimum| minimum.allows(version));
    let builds = components.usable_builds(kind);
    let mut values = Vec::new();
    let mut labels = Vec::new();
    for build in &builds {
        if !new_enough(&build.version) {
            continue;
        }
        labels.push(form::BuildChoice::of_build(build));
        values.push(format::build_pin(build));
    }
    for release in components.releases(kind) {
        if release.archived
            || builds.iter().any(|build| build.version == release.version)
            || !new_enough(&release.version)
        {
            continue;
        }
        labels.push(form::BuildChoice::plain(&format!(
            "{} (download)",
            release.version
        )));
        values.push(release.version.clone());
    }
    (values, labels)
}

/// Returns what a new project starts with: the build Settings names when it is installed,
/// else the newest installed build, else the newest release in the catalog. A version saved
/// by an older PenDevo that is no longer installed is kept when it can be downloaded.
///
/// * `snapshot` - settings and components.
/// * `kind` - the component.
/// * `setting` - the default from Settings: a build id, an old version, or `None` for
///   Newest.
/// * `minimum` - the oldest Node.js the template runs on; an older default is passed over.
///
/// Returns the pin: a build id, or a version to download.
fn default_version(
    snapshot: &Snapshot,
    kind: ComponentKind,
    setting: &Option<String>,
    minimum: Option<NodeMinimum>,
) -> String {
    let (values, _) = version_choices(snapshot, kind, minimum);
    if let Some(saved) = setting {
        if let Some(build) = snapshot.components.build(kind, saved)
            && build.is_usable()
            && values.contains(&format::build_pin(build))
        {
            return format::build_pin(build);
        }
        if !is_build_id(kind, saved) && values.contains(saved) {
            return saved.clone();
        }
    }
    values.into_iter().next().unwrap_or_default()
}

/// Returns whether a picked Node.js build or version is new enough for the template.
///
/// * `snapshot` - the components.
/// * `pin` - a build id, or a version to download.
/// * `minimum` - the oldest Node.js the template runs on; `None` lets every version through.
fn node_allowed(snapshot: &Snapshot, pin: &str, minimum: Option<NodeMinimum>) -> bool {
    let Some(minimum) = minimum else {
        return true;
    };
    minimum.allows(&snapshot.components.version_of(ComponentKind::Node, pin))
}

/// Returns whether the template leaves out Node.js builds or releases that are too old.
///
/// * `snapshot` - the components.
/// * `minimum` - the oldest Node.js the template runs on.
fn leaves_out_old_node(snapshot: &Snapshot, minimum: NodeMinimum) -> bool {
    let components = &snapshot.components;
    let old_build = components
        .usable_builds(ComponentKind::Node)
        .iter()
        .any(|build| !minimum.allows(&build.version));
    let old_release = components
        .releases(ComponentKind::Node)
        .iter()
        .any(|release| !release.archived && !minimum.allows(&release.version));
    old_build || old_release
}

/// Returns the default version of a web server.
///
/// * `snapshot` - settings and components.
/// * `kind` - Apache or Nginx.
fn default_server(snapshot: &Snapshot, kind: WebServerKind) -> String {
    let defaults = &snapshot.settings.defaults;
    match kind {
        WebServerKind::Apache => {
            default_version(snapshot, ComponentKind::Apache, &defaults.apache, None)
        }
        WebServerKind::Nginx => {
            default_version(snapshot, ComponentKind::Nginx, &defaults.nginx, None)
        }
    }
}

/// Returns the port Auto will pick: the first one from the range start that nothing saved
/// uses. The core checks it again by binding when the project is created.
///
/// * `snapshot` - projects, instances and shared services.
/// * `start` - the first port of the range.
fn next_port(snapshot: &Snapshot, start: Port) -> Option<Port> {
    let mut reserved = Vec::new();
    for view in &snapshot.projects {
        reserved.extend(view.project.ports());
    }
    for view in &snapshot.instances {
        reserved.push(view.instance.port);
    }
    for service in [&snapshot.proxy, &snapshot.mailpit] {
        reserved.extend(service.port);
        reserved.extend(service.ui_port);
    }
    allocate(start, 1, &reserved, &|_| true).ok()
}

/// Draws the On start summary line with Edit.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `actions` - Edit.
fn on_start_line(ui: &mut Ui, form: &Form, actions: &mut Actions) {
    let theme = theme();
    let commands = form.shown_commands();
    let js = form.runtime != RuntimeKind::Php;
    egui::Frame::new()
        .stroke(Stroke::new(theme.stroke_line, theme.line))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            pen::text_and_buttons(
                ui,
                |ui| {
                    let edit = PenButton::new("Edit").size(ButtonSize::Small);
                    if ui
                        .add(edit)
                        .accessible_name("Edit on start commands")
                        .clicked()
                    {
                        actions.edit_commands = true;
                    }
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    pen::text(ui, "On start", theme.body(13.0), theme.ink);
                    let job = summary(commands.as_ref(), js, ui.available_width() - 4.0);
                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                    ui.label(galley);
                },
            );
        });
}

/// Returns the On start summary on one line, cut with "…": the install steps and processes,
/// for example "`composer install` if composer.json exists · no extra processes".
///
/// * `commands` - the commands; `None` when they come from the folder.
/// * `js` - the project runs Node.js or Bun.
/// * `width` - the room for the line.
fn summary(commands: Option<&Commands>, js: bool, width: f32) -> LayoutJob {
    let theme = theme();
    let plain = egui::TextFormat::simple(theme.body(13.0), theme.muted);
    let code = egui::TextFormat::simple(theme.mono(13.0), theme.ink);
    let mut job = LayoutJob::default();
    match commands {
        None => job.append(
            "Read from the folder when the project is created",
            0.0,
            plain,
        ),
        Some(commands) if js && commands.processes.is_empty() => job.append(
            "Nothing yet · PenDevo suggests one when package.json appears",
            0.0,
            plain,
        ),
        Some(commands) => {
            // One step says when it runs; several are only named (1.4f).
            let single = commands.install.len() == 1;
            for (index, step) in commands.install.iter().enumerate() {
                if index > 0 {
                    job.append(", ", 0.0, plain.clone());
                }
                let (command, file) = match step {
                    InstallStep::Composer => ("composer install", "composer.json"),
                    InstallStep::Node => ("npm install", "package.json"),
                    InstallStep::Bun => ("bun install", "package.json"),
                };
                job.append(command, 0.0, code.clone());
                if single {
                    job.append(&format!(" if {file} exists"), 0.0, plain.clone());
                }
            }
            if !commands.install.is_empty() {
                job.append(" · ", 0.0, plain.clone());
            }
            match commands.processes.split_first() {
                None => job.append("no extra processes", 0.0, plain),
                Some((first, rest)) => {
                    job.append("runs ", 0.0, plain.clone());
                    job.append(&first.command, 0.0, code);
                    if !rest.is_empty() {
                        job.append(&format!(" and {} more", rest.len()), 0.0, plain);
                    }
                }
            }
        }
    }
    job.wrap.max_width = width.max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job
}

/// Draws the grey note that says what the template does.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - the domain suffix, and the Node.js builds the template leaves out.
fn template_note(ui: &mut Ui, form: &Form, snapshot: &Snapshot) {
    let theme = theme();
    let suffix = &snapshot.settings.proxy.domain_suffix;
    let domain = format!("{}.{suffix}", form.domain);
    let engine = form.engine();
    let engine_name = format!(
        "{} {}",
        format::engine_full_name(engine),
        format::short_version(form.js_version(), 1)
    );
    let (create_one, create_two) = if engine == JsEngine::Bun {
        ("bun create astro@latest .", "bun create hono@latest .")
    } else {
        ("npm create astro@latest .", "npm create hono@latest .")
    };
    let intro = format!(
        "PenDevo creates an empty folder and opens a terminal with {engine_name} on PATH. Run any setup tool there, for example "
    );
    let scaffold = scaffold_line(form.template, engine, form.vite).unwrap_or_default();
    let php_name = format!(
        "PHP {}",
        format::short_version(
            &snapshot
                .components
                .version_of(ComponentKind::Php, &form.php),
            2
        )
    );
    let php_node_name = form.php_node_pin().map(|pin| {
        format!(
            "Node.js {}",
            format::short_version(
                &snapshot.components.version_of(ComponentKind::Node, &pin),
                1
            )
        )
    });
    let blank_php_intro = format!(
        "PenDevo creates an empty folder and opens a terminal with {} on PATH. Run any setup tool there, for example ",
        blank_php_tools(&php_name, php_node_name.as_deref())
    );
    let blank_php_end = format!(
        " {} serves the folder as soon as the project starts; nothing is written into it.",
        format::web_server_name(form.web_server)
    );
    let laravel_intro = format!(
        "Composer installs the newest Laravel that runs on {php_name} (needs Composer 2). "
    );
    let mut parts: Vec<(&str, Part)> = match form.template {
        Template::Blank if form.runtime != RuntimeKind::Php => vec![
            (intro.as_str(), Part::Plain),
            (create_one, Part::Code),
            (" or ", Part::Plain),
            (create_two, Part::Code),
            (" The project shows ", Part::Plain),
            ("Not set up yet", Part::Bold),
            (" until it has a start command.", Part::Plain),
        ],
        Template::Blank => vec![
            (blank_php_intro.as_str(), Part::Plain),
            (
                "composer create-project laravel/laravel:^10.0 .",
                Part::Code,
            ),
            (blank_php_end.as_str(), Part::Plain),
        ],
        Template::Joomla => vec![
            (
                "The latest Joomla full package is downloaded from GitHub. After the project starts, open ",
                Part::Plain,
            ),
            (domain.as_str(), Part::Code),
            (" to finish the Joomla installer.", Part::Plain),
        ],
        Template::WordPress => vec![
            (
                "The latest WordPress is downloaded from wordpress.org. After the project starts, open ",
                Part::Plain,
            ),
            (domain.as_str(), Part::Code),
            (" to finish the WordPress installer.", Part::Plain),
        ],
        Template::Laravel => vec![
            (laravel_intro.as_str(), Part::Plain),
            ("npm install", Part::Code),
            (" and ", Part::Plain),
            ("npm run build", Part::Code),
            (
                " run once when the project is created. For Vite's hot reload, run ",
                Part::Plain,
            ),
            ("npm run dev", Part::Code),
            (
                " in a terminal (the terminal icon on the project's row).",
                Part::Plain,
            ),
        ],
        Template::NextJs | Template::Nuxt | Template::Vite => vec![
            ("PenDevo runs ", Part::Plain),
            (scaffold.as_str(), Part::Code),
            (
                " in the empty folder. The first start installs the packages.",
                Part::Plain,
            ),
        ],
        Template::Existing => vec![(
            "PenDevo uses the files already in the folder and changes nothing in them. Its composer.json and package.json fill in the On start commands.",
            Part::Plain,
        )],
    };
    // Node.js builds older than the template needs are not offered; say why.
    let reason = match node_minimum(form.template) {
        Some(minimum)
            if (form.template == Template::Laravel || form.runtime == RuntimeKind::Node)
                && leaves_out_old_node(snapshot, minimum) =>
        {
            let who = match form.template {
                Template::Laravel | Template::Vite => "Vite",
                other => format::template_name(other),
            };
            format!(
                " {who} needs Node.js {}; older builds are not offered.",
                minimum.text
            )
        }
        _ => String::new(),
    };
    if !reason.is_empty() {
        parts.push((reason.as_str(), Part::Plain));
    }
    egui::Frame::new()
        .fill(theme.subtle)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            dialogs::paragraph(ui, &parts, 12.0, theme.ink2, theme.ink2);
        });
}

/// Returns what the terminal of a Blank PHP project has on PATH, for its note (1.4g): "PHP 8.4
/// and Composer", or "PHP 8.4, Composer and Node.js 24" with a Node.js chosen.
///
/// * `php_name` - the PHP, such as "PHP 8.4".
/// * `node_name` - the chosen Node.js, such as "Node.js 24"; `None` for None.
fn blank_php_tools(php_name: &str, node_name: Option<&str>) -> String {
    match node_name {
        Some(node_name) => format!("{php_name}, Composer and {node_name}"),
        None => format!("{php_name} and Composer"),
    }
}

/// Opens the Windows folder picker and takes the picked folder. For Existing folder an
/// untouched name follows the folder's name.
///
/// * `form` - the form.
/// * `snapshot` - for the projects folder the picker starts in.
fn browse(form: &mut Form, snapshot: &Snapshot) {
    let picked = rfd::FileDialog::new()
        .set_directory(&snapshot.folders.projects)
        .pick_folder();
    let Some(folder) = picked else {
        return;
    };
    form.folder = folder.display().to_string();
    form.folder_edited = true;
    if !form.name_edited
        && let Some(name) = folder.file_name()
    {
        form.name = name_from(&name.to_string_lossy());
    }
}

/// Turns a folder name into a project name: lowercase, with other characters as "-".
///
/// * `text` - the folder name.
fn name_from(text: &str) -> String {
    let mut name = String::new();
    for character in text.to_lowercase().chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            name.push(character);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    name.trim_matches('-').to_owned()
}

/// Returns the name a template suggests.
///
/// * `template` - the template.
fn suggested_name(template: Template) -> &'static str {
    match template {
        Template::Blank => "site",
        Template::Joomla => "joomla",
        Template::WordPress => "wordpress",
        Template::Laravel => "laravel",
        Template::NextJs => "next-app",
        Template::Nuxt => "nuxt-app",
        Template::Vite => "vite-app",
        Template::Existing => "project",
    }
}

/// Returns `base`, or `base-2`, `base-3`… when a project already has that name.
///
/// * `snapshot` - the projects.
/// * `base` - the name to start from.
fn free_name(snapshot: &Snapshot, base: &str) -> String {
    let taken = |name: &str| snapshot.projects.iter().any(|view| view.name() == name);
    if !taken(base) {
        return base.to_owned();
    }
    let mut number = 2;
    loop {
        let name = format!("{base}-{number}");
        if !taken(&name) {
            return name;
        }
        number += 1;
    }
}

/// Returns the full domain, or why the typed one is not allowed.
///
/// * `typed` - the domain without its suffix. A typed `.<suffix>` ending is accepted too, and
///   a name typed with `.localhost` keeps it (the proxy answers both).
/// * `suffix` - the suffix set in Settings, without its dot.
fn full_domain(typed: &str, suffix: &str) -> Result<String, String> {
    let typed = typed.trim().to_lowercase();
    let own_ending = format!(".{suffix}");
    let (name, ending) = if let Some(name) = typed.strip_suffix(&own_ending) {
        (name, suffix)
    } else if let Some(name) = typed.strip_suffix(".localhost") {
        (name, "localhost")
    } else {
        (typed.as_str(), suffix)
    };
    let allowed = !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.chars().all(|character| {
                    character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
                })
        });
    if !allowed {
        return Err("The domain may use a-z, 0-9 and -.".to_owned());
    }
    Ok(format!("{name}.{ending}"))
}

/// Reads the aliases: separated by commas or spaces, each ending in the suffix (added when
/// missing).
///
/// * `typed` - the field's text.
/// * `suffix` - the suffix set in Settings, without its dot.
fn parse_aliases(typed: &str, suffix: &str) -> Result<Vec<String>, String> {
    let mut aliases = Vec::new();
    for alias in typed.split([',', ' ']) {
        if alias.trim().is_empty() {
            continue;
        }
        let alias = full_domain(alias, suffix)
            .map_err(|_| format!("The alias {} is not a valid name.", alias.trim()))?;
        aliases.push(alias);
    }
    Ok(aliases)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Next.js needs Node.js 20.9: an older build is left out of the list and the picked
    /// default moves to a build it allows, and the note says why.
    #[test]
    fn templates_leave_out_node_builds_older_than_they_need() {
        use crate::dev::fixtures::installed_build;
        let mut snapshot = Snapshot::default();
        let old = installed_build(ComponentKind::Node, "18.20.8", "node-v18.20.8-win-x64", 30);
        let new = installed_build(ComponentKind::Node, "24.11.0", "node-v24.11.0-win-x64", 30);
        snapshot.components.installed = vec![old.clone(), new.clone()];
        snapshot.settings.defaults.node = old.id.clone();

        let (all, _) = version_choices(&snapshot, ComponentKind::Node, None);
        assert_eq!(all.len(), 2);
        let minimum = node_minimum(Template::NextJs);
        let (allowed, _) = version_choices(&snapshot, ComponentKind::Node, minimum);
        assert_eq!(allowed, [format::build_pin(&new)]);
        assert!(leaves_out_old_node(&snapshot, minimum.unwrap()));

        let mut blank = Form::new(Template::Blank);
        blank.runtime = RuntimeKind::Node;
        blank.fill(&snapshot);
        assert_eq!(blank.node, format::build_pin(&old));
        let mut next = Form::new(Template::NextJs);
        next.fill(&snapshot);
        assert_eq!(next.node, format::build_pin(&new));
        // Switching to Next.js after picking the old build moves to the new one.
        blank.set_template(Template::NextJs);
        blank.fill(&snapshot);
        assert_eq!(blank.node, format::build_pin(&new));
    }

    /// Archived releases (older Node.js majors) are not offered for download; an installed
    /// build of an archived major stays.
    #[test]
    fn archived_releases_are_offered_only_when_installed() {
        use crate::dev::fixtures::installed_build;
        let catalog = pendevo_core::catalog::Catalog::built_in().unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = catalog
            .releases(ComponentKind::Node)
            .into_iter()
            .cloned()
            .collect();
        let old = installed_build(ComponentKind::Node, "16.20.2", "node-v16.20.2-win-x64", 30);
        snapshot.components.installed = vec![old.clone()];

        let (values, _) = version_choices(&snapshot, ComponentKind::Node, None);
        assert_eq!(values[0], format::build_pin(&old));
        for release in &snapshot.components.catalog {
            assert_eq!(
                values.contains(&release.version),
                !release.archived && release.version != old.version,
                "Node.js {}",
                release.version
            );
        }
        // Only archived majors are older than Next.js needs: nothing offered is left out.
        let minimum = node_minimum(Template::NextJs).unwrap();
        snapshot.components.installed.clear();
        assert!(!leaves_out_old_node(&snapshot, minimum));
    }

    #[test]
    fn domains_get_their_suffix() {
        assert_eq!(full_domain("Shop", "localhost").unwrap(), "shop.localhost");
        assert_eq!(
            full_domain("api.shop.localhost", "localhost").unwrap(),
            "api.shop.localhost"
        );
        assert!(full_domain("shop_1", "localhost").is_err());
        assert_eq!(
            parse_aliases("j5, admin.localhost", "localhost").unwrap(),
            vec!["j5.localhost".to_owned(), "admin.localhost".to_owned()]
        );
        assert_eq!(full_domain("shop", "test").unwrap(), "shop.test");
        assert_eq!(full_domain("shop.test", "test").unwrap(), "shop.test");
        assert_eq!(
            full_domain("shop.localhost", "test").unwrap(),
            "shop.localhost"
        );
    }

    /// A create that failed at once and left the tasks before the dialog was drawn again is
    /// read from the ended creates: the dialog shows its message instead of Creating….
    #[test]
    fn a_create_that_ended_unseen_shows_its_failure() {
        let failed = Task {
            id: 5,
            kind: TaskKind::CreateProject {
                name: "shop".to_owned(),
            },
            step: "Checking".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Failed {
                message: "Port 8080 is used by another program.".to_owned(),
            },
        };
        let snapshot = Snapshot {
            ended_creates: vec![failed],
            ..Snapshot::default()
        };
        match creation_state(&snapshot, "shop", 4, false) {
            Creation::Failed(message) => assert!(message.contains("Port 8080"), "{message}"),
            _ => panic!("the create was not read as failed"),
        }
        // An earlier create of the same name is not this one.
        assert!(matches!(
            creation_state(&snapshot, "shop", 5, false),
            Creation::Running
        ));
    }

    fn ended_create(id: u64, state: TaskState) -> Task {
        Task {
            id,
            kind: TaskKind::CreateProject {
                name: "shop".to_owned(),
            },
            step: "Checking".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state,
        }
    }

    /// Cancel, wait until the task has left the tasks (more than 8 s), create again: the
    /// cancelled create kept in the ended creates is not read as the new one.
    #[test]
    fn a_create_after_a_cancelled_one_that_left_the_tasks_is_followed() {
        let snapshot = Snapshot {
            ended_creates: vec![ended_create(5, TaskState::Cancelled)],
            ..Snapshot::default()
        };
        let after = newest_task_id(&snapshot);
        assert_eq!(after, 5);
        assert!(matches!(
            creation_state(&snapshot, "shop", after, false),
            Creation::Running
        ));
    }

    /// Create, delete the project, create again and fail: the first create's Done is not read
    /// as the new one (which would close the dialog), and the new failure is shown.
    #[test]
    fn a_create_after_a_deleted_project_of_the_same_name_shows_its_failure() {
        let mut snapshot = Snapshot {
            ended_creates: vec![ended_create(5, TaskState::Done)],
            ..Snapshot::default()
        };
        let after = newest_task_id(&snapshot);
        assert!(matches!(
            creation_state(&snapshot, "shop", after, false),
            Creation::Running
        ));
        snapshot.ended_creates.push(ended_create(
            6,
            TaskState::Failed {
                message: "Port 8080 is used by another program.".to_owned(),
            },
        ));
        match creation_state(&snapshot, "shop", after, false) {
            Creation::Failed(message) => assert!(message.contains("Port 8080"), "{message}"),
            _ => panic!("the new create was not read as failed"),
        }
    }

    /// Every PHP template sends the picked Node.js: None by default, Laravel the newest build
    /// Vite runs on. Blank PHP opens a terminal like Blank Node.js.
    #[test]
    fn php_templates_send_their_node() {
        let snapshot = crate::dev::fixtures::snapshot("1.4");
        let node = default_version(&snapshot, ComponentKind::Node, &None, None);
        assert!(!node.is_empty());
        for template in [Template::Blank, Template::Joomla, Template::WordPress] {
            let mut form = Form::new(template);
            form.fill(&snapshot);
            let request = form.request(&snapshot, true).unwrap();
            let RuntimeRequest::Php { node: picked, .. } = &request.runtime else {
                panic!("PHP expected")
            };
            assert_eq!(*picked, None, "{template:?}");
            assert_eq!(request.open_terminal, template == Template::Blank);
            form.php_node = node.clone();
            let request = form.request(&snapshot, false).unwrap();
            let RuntimeRequest::Php { node: picked, .. } = &request.runtime else {
                panic!("PHP expected")
            };
            assert_eq!(picked.as_deref(), Some(node.as_str()), "{template:?}");
            assert!(!request.open_terminal);
            // With a Node.js, the On start summary names npm install too.
            let commands = form.shown_commands().unwrap();
            assert_eq!(
                commands.install,
                vec![InstallStep::Composer, InstallStep::Node]
            );
        }
        let mut laravel = Form::new(Template::Laravel);
        laravel.fill(&snapshot);
        let request = laravel.request(&snapshot, true).unwrap();
        let RuntimeRequest::Php { node: picked, .. } = &request.runtime else {
            panic!("PHP expected")
        };
        assert_eq!(picked.as_deref(), Some(node.as_str()));
        assert!(!request.open_terminal);
    }

    /// Existing folder on PHP suggests the default Node.js when the folder has a package.json,
    /// and None when it has not.
    #[test]
    fn an_existing_php_folder_with_package_json_preselects_node() {
        let snapshot = crate::dev::fixtures::snapshot("1.4");
        let folder =
            std::env::temp_dir().join(format!("pendevo-new-php-node-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut form = Form::new(Template::Existing);
        form.runtime = RuntimeKind::Php;
        form.folder = folder.display().to_string();
        form.folder_edited = true;
        form.fill(&snapshot);
        assert!(form.php_node.is_empty());

        std::fs::write(folder.join("package.json"), "{}").unwrap();
        let mut form = Form::new(Template::Existing);
        form.runtime = RuntimeKind::Php;
        form.folder = folder.display().to_string();
        form.folder_edited = true;
        form.fill(&snapshot);
        assert_eq!(
            form.php_node,
            default_version(&snapshot, ComponentKind::Node, &None, None)
        );
        // A pick made by the user stays.
        form.php_node.clear();
        form.php_node_edited = true;
        form.php_node_folder = None;
        form.fill(&snapshot);
        assert!(form.php_node.is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn blank_php_note_names_the_chosen_node() {
        assert_eq!(blank_php_tools("PHP 8.4", None), "PHP 8.4 and Composer");
        assert_eq!(
            blank_php_tools("PHP 8.4", Some("Node.js 24")),
            "PHP 8.4, Composer and Node.js 24"
        );
    }

    #[test]
    fn folder_names_become_project_names() {
        assert_eq!(name_from("My Shop (old)"), "my-shop-old");
    }
}
