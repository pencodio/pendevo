// 2.7, 2.7e, 2.7f: Import into a database.

//! Import into a database (spec: 2.7): the database of the instance whose page opened it (no
//! instance to pick, design updates AJ), the source (a dump file or one of PenDevo's backups
//! of that database; Restore on the Backups card picks the backup), back up first and drop
//! all tables, and the progress of the running import. MongoDB takes mongodump archives and drops collections
//! instead of tables; its first import gets MongoDB Database Tools first (design updates
//! AI.5). With the drop option ticked, Import first asks in the dialog itself (design updates
//! AM). On MySQL, MariaDB and PostgreSQL the dump runs as a user of the database picked in
//! Import as (2.7e); with no such user Import is greyed and + Create user opens Create user
//! with the database ticked (2.7f, design updates BE).

use std::path::PathBuf;

use eframe::egui::{self, CornerRadius, Margin, Rect, Sense, Ui, Vec2};
use pendevo_core::api::{
    BackupInfo, Command, CoreHandle, GETTING_DATABASE_TOOLS_STEP, ImportSource, InstanceView,
    Snapshot, Task, TaskKind, TaskState,
};
use pendevo_core::databases::import_user::import_users;
use pendevo_core::databases::instance::Engine;

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::{self, FIELD_HEIGHT, Part, create_user, db_form, drop_database};
use crate::ui::format;
use crate::ui::pages::databases::backups::{running_backup, running_import};
use crate::ui::pages::project::form;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 600.0;

/// The form.
#[derive(Debug, Clone)]
pub struct Form {
    pub instance: String,
    pub database: String,
    /// Import one of PenDevo's backups instead of a file.
    pub from_backup: bool,
    /// The backup Restore picked; `None` takes the newest backup of the database.
    pub backup: Option<PathBuf>,
    pub path: String,
    pub backup_first: bool,
    pub drop_tables: bool,
    /// The user the dump runs as (Import as, design updates BE); empty until one is listed.
    pub user: String,
    /// Import was clicked with the drop option ticked: the red box and the footer with
    /// Drop tables and import show until the user confirms, goes back or changes an option.
    pub confirm_drop: bool,
    /// The red box has just appeared: the body scrolls to it once, in case it is below the
    /// fold of a small window.
    pub scroll_to_warning: bool,
    /// Import was clicked: the import the dialog follows.
    pub following: Option<Following>,
}

/// The import an Import click started. Only a task newer than the click is read as it, so an
/// earlier import of the same database is never mistaken for it.
#[derive(Debug, Clone)]
pub struct Following {
    pub instance: String,
    pub database: String,
    /// The newest task id when Import was clicked.
    pub after: u64,
    /// The import's task has been in a snapshot. A task leaves the snapshot a few seconds
    /// after it ends; once it was seen, its absence means the import has ended.
    pub seen: bool,
    /// Cancel (or ✕) was clicked before the core took the command: the import is cancelled
    /// as soon as its task appears, and the dialog shows Cancelling… meanwhile.
    pub cancel_asked: bool,
    /// It was ✕: the dialog closes once the import has been asked to cancel.
    pub close_when_asked: bool,
}

impl Form {
    /// Creates the form.
    ///
    /// * `instance` - the instance.
    /// * `database` - the database the dialog was opened for, if any.
    pub fn new(instance: &str, database: Option<&str>) -> Form {
        Form {
            instance: instance.to_owned(),
            database: database.unwrap_or_default().to_owned(),
            from_backup: false,
            backup: None,
            path: String::new(),
            backup_first: true,
            drop_tables: true,
            user: String::new(),
            confirm_drop: false,
            scroll_to_warning: false,
            following: None,
        }
    }

    /// Creates the form of Restore on the Backups card: the backup's database, with that
    /// backup as the source.
    ///
    /// * `instance` - the instance.
    /// * `database` - the database the backup belongs to.
    /// * `backup` - the backup file.
    pub fn restore(instance: &str, database: &str, backup: &std::path::Path) -> Form {
        let mut form = Form::new(instance, Some(database));
        form.from_backup = true;
        form.backup = Some(backup.to_path_buf());
        form
    }

    /// Returns what the user can change in the form, so a change while the drop is being
    /// confirmed is noticed.
    fn choices(&self) -> (String, bool, Option<PathBuf>, String, bool, bool, String) {
        (
            self.database.clone(),
            self.from_backup,
            self.backup.clone(),
            self.path.clone(),
            self.backup_first,
            self.drop_tables,
            self.user.clone(),
        )
    }

    /// Keeps Import as on a user that may run the import: the one picked while it is still
    /// listed, otherwise the first by name, or none (design updates BE).
    ///
    /// * `view` - the instance with its users.
    fn keep_user_listed(&mut self, view: &InstanceView) {
        let listed = import_users(&view.instance, &self.database);
        if !listed.contains(&self.user) {
            self.user = listed.first().cloned().unwrap_or_default();
        }
    }

    /// Returns the backup the form imports: the one Restore picked, and only that one, while
    /// it is still a backup of the picked database (never another backup in its place,
    /// roadmap 42.4); with none picked, the newest one.
    ///
    /// * `view` - the instance.
    fn chosen_backup<'a>(&self, view: &'a InstanceView) -> Option<&'a BackupInfo> {
        let backups = backups_of(view, &self.database);
        match &self.backup {
            Some(path) => backups.iter().find(|backup| &backup.path == path).copied(),
            None => backups.first().copied(),
        }
    }

    /// Returns the line that says the backup Restore picked is gone (deleted or moved since),
    /// or `None` while it is there or none was picked.
    ///
    /// * `view` - the instance.
    fn picked_backup_gone(&self, view: &InstanceView) -> Option<String> {
        let path = self.backup.as_ref()?;
        if self.chosen_backup(view).is_some() {
            return None;
        }
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Some(format!(
            "{file} is gone, so it cannot be restored. Pick a backup on the Backups card."
        ))
    }

    /// Returns the command, or why the import cannot start.
    ///
    /// * `view` - the instance.
    fn request(&self, view: &InstanceView) -> Result<Command, String> {
        if !view
            .databases
            .iter()
            .any(|database| database.name == self.database)
        {
            return Err("Pick a database.".to_owned());
        }
        // MySQL, MariaDB and PostgreSQL run the dump as a user of the database; without one,
        // Import is greyed and its tooltip says so (2.7f).
        let is_mongodb = view.instance.engine == Engine::Mongodb;
        if !is_mongodb && !import_users(&view.instance, &self.database).contains(&self.user) {
            return Err(String::new());
        }
        let source = if self.from_backup {
            if let Some(gone) = self.picked_backup_gone(view) {
                return Err(gone);
            }
            match self.chosen_backup(view) {
                Some(backup) => ImportSource::Backup(backup.path.clone()),
                None => return Err(format!("There is no backup of {} yet.", self.database)),
            }
        } else {
            let path = self.path.trim();
            if path.is_empty() {
                return Err(String::new());
            }
            // A relative path would be read from PenDevo's own folder, not from where the
            // user thinks; the box takes full paths only, as Browse gives them (roadmap 42.7).
            if !std::path::Path::new(path).is_absolute() {
                return Err("Give the full path of the file, such as C:\\dumps\\shop.sql, or pick it with Browse.".to_owned());
            }
            let lower = path.to_lowercase();
            if is_mongodb {
                let archive = lower.ends_with(".archive.gz")
                    || lower.ends_with(".archive")
                    || lower.ends_with(".zip");
                if !archive {
                    return Err(
                        "Pick a .archive.gz, .archive or .zip file (a zipped mongodump folder)."
                            .to_owned(),
                    );
                }
            } else if !(lower.ends_with(".sql")
                || lower.ends_with(".sql.gz")
                || lower.ends_with(".zip"))
            {
                return Err("Pick a .sql, .sql.gz or .zip file.".to_owned());
            }
            ImportSource::File(path.into())
        };
        // A restore always backs the database up first (roadmap 22.7a), and both a restore
        // and an import that drops all tables load the file into a temporary database first.
        Ok(Command::ImportDatabase {
            instance: self.instance.clone(),
            database: self.database.clone(),
            source,
            backup_first: self.backup_first || self.from_backup,
            drop_tables: self.drop_tables,
            trial_load: true,
            user: (!is_mongodb).then(|| self.user.clone()),
        })
    }
}

/// Returns PenDevo's backups of a database, newest first.
///
/// * `view` - the instance.
/// * `database` - the database.
fn backups_of<'a>(view: &'a InstanceView, database: &str) -> Vec<&'a BackupInfo> {
    view.backups
        .iter()
        .filter(|backup| backup.database == database)
        .collect()
}

/// Returns whether a task imports into a database.
///
/// * `task` - the task.
/// * `instance` - the instance.
/// * `database` - the database.
fn imports_into(task: &Task, instance: &str, database: &str) -> bool {
    matches!(&task.kind, TaskKind::Import { instance: task_instance, database: task_database, .. }
        if task_instance == instance && task_database == database)
}

/// Returns the task of the import the dialog started: among the tasks, or among the imports
/// that ended and have left them already (an import that failed at once while the window was
/// not drawn), so the dialog still reads how it ended.
///
/// * `snapshot` - the tasks and the ended imports.
/// * `following` - the import that Import started.
///
/// Returns the task, or `None` while the core has not taken the command yet.
fn followed_task<'a>(snapshot: &'a Snapshot, following: &Following) -> Option<&'a Task> {
    let is_this_import = |task: &&Task| {
        task.id > following.after && imports_into(task, &following.instance, &following.database)
    };
    snapshot
        .tasks
        .iter()
        .rev()
        .find(is_this_import)
        .or_else(|| snapshot.ended_imports.iter().rev().find(is_this_import))
}

/// Returns whether the dialog stops following its import and offers Import again: the import
/// was seen and has left the snapshot, or it ended well and has left the tasks (an import
/// that failed stays shown from `ended_imports`, so the dialog still says why).
///
/// * `snapshot` - the tasks.
/// * `task` - the followed import's task, if it is still found.
/// * `seen` - whether the import's task has been in a snapshot.
fn stops_following(snapshot: &Snapshot, task: Option<&Task>, seen: bool) -> bool {
    match task {
        Some(task) => {
            task.state == TaskState::Done && !snapshot.tasks.iter().any(|known| known.id == task.id)
        }
        None => seen,
    }
}

/// Returns the newest task id in the snapshot, among the tasks and the imports that ended and
/// have left them, or 0 when there is none. An older import kept in `ended_imports` is then
/// never read as the new one.
///
/// * `snapshot` - the tasks and the ended imports.
fn newest_task_id(snapshot: &Snapshot) -> u64 {
    snapshot
        .tasks
        .iter()
        .chain(snapshot.ended_imports.iter())
        .map(|task| task.id)
        .max()
        .unwrap_or(0)
}

/// Draws Import into a database.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - instances, backups and tasks.
/// * `core` - for sending the command.
/// * `instance` - the instance.
/// * `database` - the database the dialog was opened for, if any.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
    database: Option<&str>,
) {
    let mut form = state
        .dialogs
        .import_database
        .take()
        .unwrap_or_else(|| Form::new(instance, database));
    let Some(view) = db_form::instance(snapshot, &form.instance) else {
        dialogs::close(state);
        return;
    };
    if form.database.is_empty()
        && let Some(first) = view.databases.first()
    {
        form.database = first.name.clone();
    }
    // Import as follows the picked database and the users made meanwhile (2.7e, 2.7f).
    form.keep_user_listed(view);
    // The dialog follows the import it started; until the core has taken the command, Import
    // stays disabled. Without an import of its own (opened again during one), it shows the
    // import that runs. An import whose task has left the snapshot is no longer followed, and
    // neither is one that ended well and left the tasks, so another import can start.
    if let Some(following) = form.following.as_mut() {
        let task = followed_task(snapshot, following);
        if task.is_some() {
            following.seen = true;
        }
        if stops_following(snapshot, task, following.seen) {
            form.following = None;
        }
    }
    // A Cancel clicked before the core took the command reaches the import once it appears.
    if let Some(following) = form.following.as_mut()
        && following.cancel_asked
        && let Some(task) = followed_task(snapshot, following)
    {
        following.cancel_asked = false;
        if task.state == TaskState::Running && !state.cancelling.is_asked(task.id) {
            state.cancelling.ask(core, task.id);
        }
        if following.close_when_asked {
            dialogs::close(state);
            return;
        }
    }
    let followed = form
        .following
        .as_ref()
        .and_then(|following| followed_task(snapshot, following));
    let waiting = form.following.is_some() && followed.is_none();
    let shown_task = match &form.following {
        Some(_) => followed,
        None => running_import(snapshot, &form.instance, &form.database),
    };
    let running_task = shown_task.filter(|task| task.state == TaskState::Running);
    let running = waiting || running_task.is_some();
    let finished = shown_task.is_some_and(|task| task.state == TaskState::Done);
    // An import waits for a backup of the same database to end: both would write its file.
    let request = match running_backup(snapshot, &form.instance, &form.database) {
        Some(_) => Err(format!(
            "{} is being backed up. Import once the backup has ended.",
            form.database
        )),
        None => form.request(view),
    };
    let waiting_cancel = form
        .following
        .as_ref()
        .is_some_and(|following| following.cancel_asked);
    let cancel_asked =
        waiting_cancel || running_task.is_some_and(|task| state.cancelling.is_asked(task.id));
    // While the tables are dropped there is nothing to cancel: the drop is the point of no
    // return. The step shows "Dropping… cannot be cancelled" and Cancel is hidden.
    let can_cancel = running_task.is_none_or(Task::can_cancel);
    let is_mongodb = view.instance.engine == Engine::Mongodb;
    // No user can open the database: Import is greyed and says why (2.7f).
    let no_user = !is_mongodb && form.user.is_empty();
    let mut import = false;
    let mut confirm = false;
    let mut go_back = false;
    let mut cancel = false;
    let mut create_user = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "import-database",
        "Import into a database",
        WIDTH,
        &mut form,
        |ui, form| {
            let before = form.choices();
            ui.add_enabled_ui(!running, |ui| {
                create_user = body(ui, form, snapshot, view);
            });
            // Changing an option while the drop is being confirmed goes back to Import.
            if form.confirm_drop && form.choices() != before {
                form.confirm_drop = false;
            }
            if form.confirm_drop && !running {
                ui.add_space(14.0);
                // The running projects that may use the database, as the command warns
                // (roadmap 42.7).
                let line =
                    drop_database::running_projects_line(snapshot, &form.instance, &form.database);
                if let Some(line) = line {
                    drop_database::running_projects_box(ui, &line);
                    ui.add_space(10.0);
                }
                let warning = drop_warning(ui, form, is_mongodb);
                if form.scroll_to_warning {
                    form.scroll_to_warning = false;
                    warning.scroll_to_me(None);
                }
            }
            if let Some(task) = shown_task {
                ui.add_space(14.0);
                progress(ui, task);
            }
        },
        |ui, form| {
            if form.confirm_drop && !running {
                let label = if !form.drop_tables {
                    "Back up and restore"
                } else if is_mongodb {
                    "Drop collections and import"
                } else {
                    "Drop tables and import"
                };
                let button = PenButton::new(label)
                    .kind(ButtonKind::Danger)
                    .enabled(request.is_ok());
                if ui.add(button).clicked() {
                    confirm = true;
                }
                if ui.add(PenButton::new("Go back")).clicked() {
                    go_back = true;
                }
                let problem = request.as_ref().err().filter(|problem| !problem.is_empty());
                db_form::problem(ui, problem.map(String::as_str));
                return;
            }
            if finished {
                if ui.add(PenButton::primary("Close")).clicked() {
                    cancel = true;
                }
                return;
            }
            let button = PenButton::primary("Import").enabled(request.is_ok() && !running);
            let mut clicked = ui.add(button);
            if no_user {
                clicked = clicked
                    .on_disabled_hover_text(format!("Create a user for {} first", form.database));
            }
            if clicked.clicked() {
                import = true;
            }
            if !can_cancel {
                return;
            }
            let (cancel_label, cancel_button) = if cancel_asked {
                ("Cancelling…", PenButton::new("Cancelling…").enabled(false))
            } else {
                ("Cancel", PenButton::new("Cancel"))
            };
            if ui
                .add(cancel_button)
                .accessible_name(cancel_label)
                .clicked()
            {
                cancel = true;
            }
            if !running {
                let problem = request.as_ref().err().filter(|problem| !problem.is_empty());
                db_form::problem(ui, problem.map(String::as_str));
            }
        },
    );
    if go_back {
        form.confirm_drop = false;
    }
    // + Create user opens Create user over this dialog with the database ticked; the dialog
    // comes back when it closes and lists the new user (design updates BE).
    if create_user {
        let mut create = create_user::Form::new(&form.instance);
        create.ticks.databases = vec![form.database.clone()];
        state.dialogs.create_user = Some(create);
        let instance = form.instance.clone();
        state.dialogs.import_database = Some(form);
        dialogs::open_over(state, Dialog::CreateUser(instance));
        return;
    }
    // With the drop option ticked, Import asks first; the red button starts the import. A
    // restore of a backup asks also with the option unticked (roadmap 42.6).
    if import && asks_first(&form) {
        form.confirm_drop = true;
        form.scroll_to_warning = true;
        import = false;
    }
    if confirm {
        form.confirm_drop = false;
        import = true;
    }
    if import && let Ok(command) = request {
        form.following = Some(Following {
            instance: form.instance.clone(),
            database: form.database.clone(),
            after: newest_task_id(snapshot),
            seen: false,
            cancel_asked: false,
            close_when_asked: false,
        });
        core.send(command);
    }
    if let Some(task) = running_task
        && can_cancel
        && (cancel || closed)
    {
        // Cancel stops a running import; the backup made first can restore the database.
        // The dialog stays open with Cancelling… until the import has stopped; ✕ closes it.
        state.cancelling.ask(core, task.id);
        if closed {
            dialogs::close(state);
            return;
        }
    } else if waiting && (cancel || closed) {
        // The core has not taken the command yet: the import is cancelled once it appears.
        if let Some(following) = form.following.as_mut() {
            following.cancel_asked = true;
            following.close_when_asked |= closed;
        }
    } else if cancel || closed {
        dialogs::close(state);
        return;
    }
    state.dialogs.import_database = Some(form);
}

/// Draws the instance, the database, Import as, the source and the two options.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `snapshot` - the instances.
/// * `view` - the picked instance.
///
/// Returns true when + Create user was clicked.
fn body(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, view: &InstanceView) -> bool {
    let width = ui.available_width();
    let column = ((width - 12.0) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Into database");
            let names: Vec<String> = view
                .databases
                .iter()
                .map(|database| database.name.clone())
                .collect();
            let labels: Vec<String> = if view.databases.is_empty() {
                vec!["No databases yet".to_owned()]
            } else {
                view.databases
                    .iter()
                    .map(|database| {
                        format!(
                            "{} ({})",
                            database.name,
                            format::megabytes(database.size_bytes)
                        )
                    })
                    .collect()
            };
            let mut index = names
                .iter()
                .position(|name| name == &form.database)
                .unwrap_or(0);
            if form::select_sized(
                ui,
                "Into database",
                &mut index,
                &labels,
                column,
                FIELD_HEIGHT,
            ) && let Some(name) = names.get(index)
                && name != &form.database
            {
                form.database = name.clone();
                form.backup = None;
            }
        });
        // The import goes into the instance whose page opened the dialog.
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Instance");
            let (rect, _) = ui.allocate_exact_size(Vec2::new(column, FIELD_HEIGHT), Sense::hover());
            ui.painter().text(
                egui::pos2(rect.left(), rect.center().y),
                egui::Align2::LEFT_CENTER,
                format::instance_label(&view.instance, &snapshot.components),
                theme().body(13.0),
                theme().ink2,
            );
        });
    });
    ui.add_space(14.0);
    let is_mongodb = view.instance.engine == Engine::Mongodb;
    let mut create_user = false;
    if !is_mongodb && !view.databases.is_empty() {
        create_user = import_as(ui, form, view, column);
        ui.add_space(14.0);
    }

    dialogs::label(ui, "Source");
    let file_kinds: &[(&str, Part)] = if is_mongodb {
        &[
            (".archive.gz", Part::Code),
            (" or ", Part::Plain),
            (".archive", Part::Code),
            (" from ", Part::Plain),
            ("mongodump", Part::Code),
            (", or a ", Part::Plain),
            (".zip", Part::Code),
            (" of a mongodump folder.", Part::Plain),
        ]
    } else {
        &[
            (".sql", Part::Code),
            (", ", Part::Plain),
            (".sql.gz", Part::Code),
            (" or ", Part::Plain),
            (".zip", Part::Code),
            (
                " with one .sql inside. Dumps from phpMyAdmin, Adminer, mysqldump and hosting panels work.",
                Part::Plain,
            ),
        ]
    };
    let file_choice = db_form::choice_card(ui, !form.from_backup, true, "A file", file_kinds);
    if file_choice {
        form.from_backup = false;
    }
    if !form.from_backup {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(30.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            let field = ui.available_width() - 76.0 - 6.0;
            let placeholder = if is_mongodb {
                "C:\\path\\to\\dump.archive.gz"
            } else {
                "C:\\path\\to\\dump.sql.gz"
            };
            dialogs::input(ui, "File", &mut form.path, field, true, placeholder);
            if ui.add(PenButton::new("Browse").min_width(76.0)).clicked() {
                let picked = if is_mongodb {
                    rfd::FileDialog::new()
                        .add_filter("mongodump archives", &["archive", "gz", "zip"])
                } else {
                    rfd::FileDialog::new().add_filter("SQL dumps", &["sql", "gz", "zip"])
                }
                .pick_file();
                if let Some(path) = picked {
                    form.path = path.display().to_string();
                }
            }
        });
    }
    ui.add_space(10.0);
    let others = backups_of(view, &form.database).len().saturating_sub(1);
    let backup_text = match form.chosen_backup(view) {
        Some(chosen) => {
            let file = chosen
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut text = format!(
                " · {} · made {}",
                format::megabytes(chosen.size_bytes),
                format::month_day(chosen.made_ms)
            );
            if others > 0 {
                text.push_str(&format!(
                    " · {}",
                    format::plural(others as u64, "more backup")
                ));
            }
            Some((file, text))
        }
        None => None,
    };
    let no_backup = format!("No backup of {} yet.", form.database);
    // The backup Restore picked and that is gone since: its name and a short line here, the
    // reason next to the greyed button (roadmap 42.4).
    let gone_file = form
        .backup
        .as_ref()
        .filter(|_| form.picked_backup_gone(view).is_some())
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let description: Vec<(&str, Part)> = match (&backup_text, &gone_file) {
        (Some((file, text)), _) => vec![(file.as_str(), Part::Code), (text.as_str(), Part::Plain)],
        (None, Some(file)) => vec![
            (file.as_str(), Part::Code),
            (" · deleted or moved since", Part::Plain),
        ],
        (None, None) => vec![(no_backup.as_str(), Part::Plain)],
    };
    let backup_choice = db_form::choice_card(
        ui,
        form.from_backup,
        backup_text.is_some(),
        "A PenDevo backup",
        &description,
    );
    if backup_choice {
        form.from_backup = true;
    }
    ui.add_space(14.0);

    let extension = if is_mongodb { "archive.gz" } else { "sql.gz" };
    let backup_path = format!(
        "(backups\\{}\\{}-…{extension})",
        form.instance, form.database
    );
    let (drop_name, drop_lead) = if is_mongodb {
        ("Drop all collections first", "Drop all collections in ")
    } else {
        ("Drop all tables first", "Drop all tables in ")
    };
    let database = form.database.clone();
    // A restore from one of the instance's backups always backs the database up first (roadmap
    // 22.7a, design updates AS): the box shows ticked and cannot be changed.
    if form.from_backup {
        let mut always = true;
        option_line(
            ui,
            &mut always,
            false,
            "Back up first",
            &[
                ("Back up ", Part::Plain),
                (database.as_str(), Part::Code),
                (" first ", Part::Plain),
                (backup_path.as_str(), Part::Plain),
                (" · always for a restore", Part::Plain),
            ],
        );
    } else {
        option_line(
            ui,
            &mut form.backup_first,
            true,
            "Back up first",
            &[
                ("Back up ", Part::Plain),
                (database.as_str(), Part::Code),
                (" first ", Part::Plain),
                (backup_path.as_str(), Part::Plain),
            ],
        );
    }
    ui.add_space(8.0);
    option_line(
        ui,
        &mut form.drop_tables,
        true,
        drop_name,
        &[
            (drop_lead, Part::Plain),
            (database.as_str(), Part::Code),
            (" before importing", Part::Plain),
        ],
    );
    create_user
}

/// Draws Import as: the users that may run the dump with a note (2.7e), or, with none, a
/// grey field, + Create user and why a user is needed (2.7f, design updates BE).
///
/// * `ui` - the dialog body.
/// * `form` - the form: the database and the picked user.
/// * `view` - the instance with its users.
/// * `column` - the width of each of the two columns.
///
/// Returns true when + Create user was clicked.
fn import_as(ui: &mut Ui, form: &mut Form, view: &InstanceView, column: f32) -> bool {
    let theme = theme();
    let users = import_users(&view.instance, &form.database);
    let mut create_user = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.vertical(|ui| {
            ui.set_width(column);
            dialogs::label(ui, "Import as");
            if users.is_empty() {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(column, FIELD_HEIGHT), Sense::hover());
                let painter = ui.painter();
                painter.rect(
                    rect,
                    theme.radius_control,
                    theme.subtle,
                    egui::Stroke::new(theme.stroke_line, theme.line),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    egui::pos2(rect.left() + 10.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("No user can open {}", form.database),
                    theme.body(13.0),
                    theme.muted,
                );
            } else {
                let mut index = users
                    .iter()
                    .position(|name| name == &form.user)
                    .unwrap_or(0);
                if form::select_sized(ui, "Import as", &mut index, &users, column, FIELD_HEIGHT)
                    && let Some(name) = users.get(index)
                {
                    form.user = name.clone();
                }
            }
        });
        // The right column sits on the field's line: the note's last line or the button.
        ui.vertical(|ui| {
            ui.set_width(column);
            if users.is_empty() {
                ui.add_space(ui.text_style_height(&egui::TextStyle::Body) + 4.0);
                ui.add_space((FIELD_HEIGHT - 32.0).max(0.0) / 2.0);
                if ui.add(PenButton::new("+ Create user")).clicked() {
                    create_user = true;
                }
            } else {
                pen::wrapped(
                    ui,
                    "The dump runs as this user, so it reaches only what the user can open. \
                     The user owns the imported tables, views and triggers.",
                    theme.body(12.0),
                    theme.muted,
                );
            }
        });
    });
    if users.is_empty() {
        ui.add_space(14.0);
        let database = form.database.as_str();
        egui::Frame::new()
            .fill(theme.subtle)
            .corner_radius(8)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                dialogs::paragraph(
                    ui,
                    &[
                        ("A dump runs as a user of ", Part::Plain),
                        (database, Part::Code),
                        (
                            ", so it cannot change other databases or this computer. Create a \
                             user with access to ",
                            Part::Plain,
                        ),
                        (database, Part::Code),
                        (
                            " first. Users with access to all databases cannot import.",
                            Part::Plain,
                        ),
                    ],
                    12.0,
                    theme.ink2,
                    theme.ink2,
                );
            });
    }
    create_user
}

/// Returns whether Import asks in the red box before it starts: with the drop option ticked,
/// and for every restore of one of PenDevo's backups (roadmap 42.6).
///
/// * `form` - the form.
fn asks_first(form: &Form) -> bool {
    form.drop_tables || form.from_backup
}

/// Draws the red box that asks before an import that drops every table (collection) first,
/// or before a restore that drops nothing.
///
/// * `ui` - the dialog body.
/// * `form` - the form: the database and whether a backup is made first.
/// * `is_mongodb` - MongoDB drops collections instead of tables.
///
/// Returns the box, so the body can scroll to it.
fn drop_warning(ui: &mut Ui, form: &Form, is_mongodb: bool) -> egui::Response {
    let theme = theme();
    // A restore with the drop option unticked (roadmap 42.6).
    let (lead, rest) = match (form.drop_tables, is_mongodb) {
        (false, _) => (
            "The backup is loaded on top of what is in ",
            " now; nothing is dropped first.",
        ),
        (true, true) => (
            "Every collection in ",
            " will be deleted before the import.",
        ),
        (true, false) => ("Every table in ", " will be deleted before the import."),
    };
    // A restore always backs the database up first, whatever the box says (roadmap 22.7a).
    let backup_line = if form.backup_first || form.from_backup {
        (
            "A backup is made first, so you can restore it.",
            Part::Plain,
        )
    } else {
        ("No backup will be made. This cannot be undone.", Part::Bold)
    };
    pen::error_box(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            dialogs::paragraph(
                ui,
                &[
                    (lead, Part::Plain),
                    (form.database.as_str(), Part::Code),
                    (rest, Part::Plain),
                ],
                13.0,
                theme.error_text,
                theme.error_text,
            );
            ui.add_space(4.0);
            dialogs::paragraph(ui, &[backup_line], 13.0, theme.error_text, theme.error_text);
        })
        .response
}

/// Draws a checkbox whose label has code parts.
///
/// * `ui` - the dialog body.
/// * `checked` - the checkbox.
/// * `enabled` - whether it can be changed; a disabled one is drawn greyed out.
/// * `name` - the name for screen readers.
/// * `parts` - the label.
fn option_line(ui: &mut Ui, checked: &mut bool, enabled: bool, name: &str, parts: &[(&str, Part)]) {
    let theme = theme();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
        let response = response.accessible_name(name);
        if enabled && response.clicked() {
            *checked = !*checked;
        }
        pen::paint_checkbox(ui.painter(), rect.shrink(1.0), *checked, enabled);
        let ink = if enabled { theme.ink } else { theme.muted };
        let label = dialogs::paragraph(ui, parts, 13.0, ink, ink);
        let label = ui.interact(
            label.rect,
            ui.scope_id().with(("option", name)),
            Sense::click(),
        );
        if enabled && label.clicked() {
            *checked = !*checked;
        }
    });
}

/// Draws the progress area: the file, MB read of total, percentage, bar and status line.
///
/// * `ui` - the dialog body.
/// * `task` - the import task.
fn progress(ui: &mut Ui, task: &Task) {
    let theme = theme();
    let (file, changes) = match &task.kind {
        TaskKind::Import {
            file,
            collation_changes,
            ..
        } => (file.as_str(), collation_changes.clone()),
        _ => ("", Vec::new()),
    };
    let fraction = match task.total_bytes {
        Some(total) if total > 0 => (task.done_bytes as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let (verb, color) = match &task.state {
        TaskState::Running => ("Importing ", theme.ink2),
        TaskState::Done => ("Imported ", theme.ok),
        TaskState::Failed { .. } => ("Import failed: ", theme.error_text),
        TaskState::Cancelled => ("Cancelled: ", theme.muted),
    };
    let amount = match task.total_bytes {
        Some(total) => format!(
            " · {} of {}",
            format::megabytes(task.done_bytes).trim_end_matches(" MB"),
            format::megabytes(total)
        ),
        None => format!(" · {} read", format::megabytes(task.done_bytes)),
    };
    // The first MongoDB import gets Database Tools before it reads the file.
    let getting_tools =
        task.state == TaskState::Running && task.step == GETTING_DATABASE_TOOLS_STEP;
    let tools_line = match task.total_bytes {
        Some(total) => format!(
            "{GETTING_DATABASE_TOOLS_STEP}… {} of {}",
            format::megabytes(task.done_bytes),
            format::megabytes(total)
        ),
        None => format!(
            "{GETTING_DATABASE_TOOLS_STEP}… {}",
            format::megabytes(task.done_bytes)
        ),
    };
    let headline: Vec<(&str, Part)> = if getting_tools {
        vec![(tools_line.as_str(), Part::Plain)]
    } else {
        vec![
            (verb, Part::Plain),
            (file, Part::Code),
            (amount.as_str(), Part::Plain),
        ]
    };
    let mut status = if getting_tools {
        String::new()
    } else {
        task.step.clone()
    };
    if !changes.is_empty() {
        status.push_str(&format!(" · collations mapped: {}", changes.join(", ")));
    }
    if let TaskState::Failed { message } = &task.state {
        // The core names the backup made before the import, when there is one.
        status = message.clone();
    }
    egui::Frame::new()
        .fill(theme.subtle)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            pen::text_and_buttons(
                ui,
                |ui| {
                    pen::text(
                        ui,
                        format!("{}%", crate::ui::format::percent(fraction)),
                        theme.body(12.0),
                        theme.ink2,
                    );
                },
                |ui| {
                    dialogs::paragraph(ui, &headline, 12.0, color, theme.ink);
                },
            );
            ui.add_space(6.0);
            let (bar, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
            ui.painter()
                .rect_filled(bar, CornerRadius::same(3), theme.line);
            let mut filled = bar;
            filled.set_width(bar.width() * fraction);
            ui.painter()
                .rect_filled(filled, CornerRadius::same(3), theme.primary);
            ui.add_space(6.0);
            if !status.is_empty() {
                pen::wrapped(ui, status, theme.body(12.0), theme.muted);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import(id: u64, state: TaskState) -> Task {
        Task {
            id,
            kind: TaskKind::Import {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
                file: "dump.sql".to_owned(),
                collation_changes: Vec::new(),
            },
            step: "Starting".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state,
        }
    }

    fn following(after: u64) -> Following {
        Following {
            instance: "mysql-8.4".to_owned(),
            database: "shop".to_owned(),
            after,
            seen: false,
            cancel_asked: true,
            close_when_asked: false,
        }
    }

    /// An import that failed at once and left the tasks before the dialog was drawn is still
    /// found, so the dialog shows the failure and Cancel closes it instead of waiting.
    #[test]
    fn an_import_that_ended_unseen_is_still_followed() {
        let failed = import(
            5,
            TaskState::Failed {
                message: "dump.sql does not exist.".to_owned(),
            },
        );
        let snapshot = Snapshot {
            ended_imports: vec![failed],
            ..Snapshot::default()
        };
        let task = followed_task(&snapshot, &following(4)).expect("the import was lost");
        assert!(matches!(&task.state, TaskState::Failed { .. }));
        // A new Import click never reads the old import as its own.
        let after = newest_task_id(&snapshot);
        assert_eq!(after, 5);
        assert!(followed_task(&snapshot, &following(after)).is_none());
    }

    /// A finished import is shown while its task is in the tasks; once it has left them, the
    /// dialog offers Import again instead of only Close. A failed one stays shown.
    #[test]
    fn a_finished_import_that_left_the_tasks_is_no_longer_followed() {
        let done = import(5, TaskState::Done);
        let shown = Snapshot {
            tasks: vec![done.clone()],
            ended_imports: vec![done.clone()],
            ..Snapshot::default()
        };
        let task = followed_task(&shown, &following(4));
        assert!(!stops_following(&shown, task, true));

        let left = Snapshot {
            ended_imports: vec![done],
            ..Snapshot::default()
        };
        let task = followed_task(&left, &following(4));
        assert!(task.is_some(), "ended_imports still keeps it");
        assert!(stops_following(&left, task, true));

        let failed = Snapshot {
            ended_imports: vec![import(
                5,
                TaskState::Failed {
                    message: "dump.sql does not exist.".to_owned(),
                },
            )],
            ..Snapshot::default()
        };
        let task = followed_task(&failed, &following(4));
        assert!(!stops_following(&failed, task, false));
        assert!(!stops_following(&failed, task, true));
        // An import not taken yet is waited for; one seen and gone is dropped.
        assert!(!stops_following(&Snapshot::default(), None, false));
        assert!(stops_following(&Snapshot::default(), None, true));
    }

    /// Restore keeps the backup it picked: when that one is gone, Restore is greyed with a
    /// line saying so, never another backup in its place (roadmap 42.4).
    #[test]
    fn a_picked_backup_that_is_gone_is_never_replaced_by_another() {
        let snapshot = crate::dev::fixtures::snapshot("2.7b");
        let view = snapshot
            .instances
            .iter()
            .find(|view| view.instance.name == "mysql-8.4")
            .unwrap();
        let there = backups_of(view, "shop")[1].path.clone();
        let form = Form::restore("mysql-8.4", "shop", &there);
        assert_eq!(
            form.chosen_backup(view).map(|backup| &backup.path),
            Some(&there)
        );
        assert!(form.picked_backup_gone(view).is_none());

        let gone = there.with_file_name("shop-2026-11-20-0915.sql.gz");
        let mut form = Form::restore("mysql-8.4", "shop", &gone);
        form.keep_user_listed(view);
        assert!(form.chosen_backup(view).is_none());
        let line = form.picked_backup_gone(view).unwrap();
        assert!(
            line.starts_with("shop-2026-11-20-0915.sql.gz is gone"),
            "{line}"
        );
        assert_eq!(form.request(view).err(), Some(line));

        // The file box takes full paths only (roadmap 42.7).
        let mut form = Form::new("mysql-8.4", Some("shop"));
        form.keep_user_listed(view);
        form.path = "dumps\\shop.sql".to_owned();
        let relative = form.request(view).unwrap_err();
        assert!(relative.starts_with("Give the full path"), "{relative}");
        form.path = "C:\\dumps\\shop.sql".to_owned();
        assert!(form.request(view).is_ok());

        // With none picked, the newest backup is the source.
        let mut form = Form::new("mysql-8.4", Some("shop"));
        form.from_backup = true;
        assert_eq!(
            form.chosen_backup(view).map(|backup| &backup.path),
            Some(&backups_of(view, "shop")[0].path)
        );
    }
}
