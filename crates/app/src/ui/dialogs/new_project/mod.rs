// 1.4, 1.4b, 1.4c, 1.4d, 1.4e, 1.4f, 1.4g, and the preview variants 1.4wp, 1.4nx, 1.4nu, 1.4vi,
// 1.4ex (one per template, roadmap 23.7a): New project.

//! New project (spec: 1.4 and 1.4b, design updates AE and AG): template, name, folder, domain,
//! runtime and ports, the Node.js of a PHP project, the database instances it starts with, the On start summary with Edit,
//! a note on mail and databases, and what the template does. The dialog grows with the window
//! and its form scrolls under a fixed footer in a small one. Create sends one
//! [`CreateProject`] command; the core downloads missing versions first and the footer shows
//! its progress.

mod fields;
mod form;
mod notes;
mod runtime;

use std::path::PathBuf;

use eframe::egui::{self, Align, Layout, Rect, Ui};
use pendevo_core::api::{
    Command, CoreHandle, CreateProject, FolderInfo, Snapshot, Task, TaskKind, TaskState,
};
use pendevo_core::project::Template;

use crate::app::{Page, UiState};
use crate::ui::dialogs::{self, on_start};
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::Cancelling;

pub use fields::domain_field;
use fields::{fields, template_grid};
pub use form::{Form, RuntimeKind};
use notes::{on_start_line, services_note, template_note};

/// Width of the dialog.
const WIDTH: f32 = 760.0;

/// What the body asked for besides typing.
#[derive(Debug, Default)]
struct Actions {
    /// Edit of the On start line was clicked.
    edit_commands: bool,
    /// A Databases link was clicked.
    open_databases: bool,
    /// Browse beside the folder was clicked.
    browse: bool,
}

/// How the create the dialog started is going, for the footer.
struct Progress<'a> {
    /// A create is on its way; the form is greyed out.
    busy: bool,
    /// The running creation's task, so Cancel can stop it.
    task: Option<&'a Task>,
    /// Cancel was clicked for that task.
    cancel_asked: bool,
}

/// What the footer's buttons asked for.
#[derive(Debug, Default)]
struct FooterClicks {
    /// Create was clicked.
    create: bool,
    /// Cancel was clicked.
    cancel: bool,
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
    if follow_creation(&mut form, snapshot) {
        dialogs::close(state);
        return;
    }
    let mut open_terminal = state.dialogs.open_terminal;
    let request = form.request(snapshot, open_terminal);
    let progress = progress(&form, snapshot, &state.cancelling);
    let busy = progress.busy;
    let mut actions = Actions::default();
    let mut clicks = FooterClicks::default();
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
            clicks = footer(ui, form, **open_terminal, snapshot, &request, &progress);
        },
    );
    state.dialogs.open_terminal = open_terminal;

    if form.editing_commands.is_some() {
        edit_commands(ctx, page, &mut form);
    } else if (closed || clicks.cancel) && !busy {
        dialogs::close(state);
        return;
    } else if clicks.cancel
        && let Some(task) = progress.task
    {
        // The dialog stays open; the creation ends as Cancelled and the form can be used again.
        state.cancelling.ask(core, task.id);
    }

    if actions.edit_commands {
        open_commands_editor(&mut form);
    }
    if actions.browse {
        form::browse(&mut form, snapshot);
    }
    if clicks.create
        && let Ok(request) = request
    {
        start_create(&mut form, snapshot, core, request);
    }
    if actions.open_databases {
        dialogs::close(state);
        state.navigate(Page::Databases);
        return;
    }
    state.dialogs.new_project = Some(form);
}

/// Follows the create the dialog started: a failure is shown in the footer, and an ended
/// create frees the form again.
///
/// * `form` - the form.
/// * `snapshot` - the tasks and projects.
///
/// Returns whether the project was created, so the dialog closes.
fn follow_creation(form: &mut Form, snapshot: &Snapshot) -> bool {
    let Some(name) = form.creating.clone() else {
        return false;
    };
    match creation_state(snapshot, &name, form.creating_after, form.creating_seen) {
        Creation::Running => {
            form.creating_seen |= creation_task(snapshot, &name, form.creating_after).is_some();
        }
        Creation::Ended => form.creating = None,
        Creation::Failed(message) => {
            form.error = Some(message);
            form.creating = None;
        }
        Creation::Finished => return true,
    }
    false
}

/// Returns how the create the dialog started is going.
///
/// * `form` - the form.
/// * `snapshot` - the tasks.
/// * `cancelling` - the tasks whose Cancel was clicked.
fn progress<'a>(form: &Form, snapshot: &'a Snapshot, cancelling: &Cancelling) -> Progress<'a> {
    let busy = form.creating.is_some();
    // The running creation, so Cancel can stop it.
    let creation_task = form
        .creating
        .as_ref()
        .and_then(|name| creation_task(snapshot, name, form.creating_after))
        .filter(|task| task.state == TaskState::Running);
    let cancel_asked = creation_task.is_some_and(|task| cancelling.is_asked(task.id));
    Progress {
        busy,
        task: creation_task,
        cancel_asked,
    }
}

/// Draws the footer: Create, Cancel and the text left of them.
///
/// * `ui` - the footer.
/// * `form` - the form.
/// * `open_terminal` - "Open a terminal in the folder after creating" is ticked.
/// * `snapshot` - for the task progress.
/// * `request` - the command, or why there is none.
/// * `progress` - how the create is going.
///
/// Returns what was clicked.
fn footer(
    ui: &mut Ui,
    form: &Form,
    open_terminal: bool,
    snapshot: &Snapshot,
    request: &Result<CreateProject, String>,
    progress: &Progress<'_>,
) -> FooterClicks {
    let mut clicks = FooterClicks::default();
    let label = if form.is_blank() && open_terminal {
        "Create and open terminal"
    } else {
        "Create project"
    };
    let button = PenButton::primary(label).enabled(request.is_ok() && !progress.busy);
    if ui.add(button).clicked() {
        clicks.create = true;
    }
    let cancel_button = if progress.cancel_asked {
        PenButton::new("Cancelling…").enabled(false)
    } else {
        PenButton::new("Cancel").enabled(!progress.busy || progress.task.is_some())
    };
    if ui.add(cancel_button).clicked() {
        clicks.cancel = true;
    }
    ui.add_space(4.0);
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        footer_text(ui, form, snapshot, request);
    });
    clicks
}

/// Draws On start commands on top of the dialog while it is open, and takes its commands on
/// Save.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `form` - the form with the open On start commands.
fn edit_commands(ctx: &egui::Context, page: Rect, form: &mut Form) {
    let Some(mut commands_form) = form.editing_commands.take() else {
        return;
    };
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
}

/// Opens On start commands with the commands the project will get.
///
/// * `form` - the form.
fn open_commands_editor(form: &mut Form) {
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

/// Sends the create and remembers which task will be its own.
///
/// * `form` - the form.
/// * `snapshot` - the tasks, for the newest task id.
/// * `core` - for sending the command.
/// * `request` - the command.
fn start_create(form: &mut Form, snapshot: &Snapshot, core: &CoreHandle, request: CreateProject) {
    form.error = None;
    form.creating = Some(request.name.clone());
    form.creating_after = newest_task_id(snapshot);
    form.creating_seen = false;
    core.send(Command::CreateProject(request));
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

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Returns a create of "shop" that has ended and left the tasks.
    ///
    /// * `id` - the task id.
    /// * `state` - how it ended.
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
}
