//! Backups: Backup now, the backups list and its deletion, and the backup task that runs on a
//! worker thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use super::drop::{DropPlan, PROCESS_LIST, StepFailure, explain_drop_error, refuse_if_in_use};
use super::import::{CHECKING_BACKUP_STEP, check_space_for};
use super::{AdminOutcome, ToolsSource, UserChange, run_sql};
use crate::api::{
    BackupInfo, BackupReason, DROPPING_STEP, GETTING_DATABASE_TOOLS_STEP, NoticeAction,
    NoticeLevel, TaskKind, TaskState,
};
use crate::catalog::ComponentKind;
use crate::catalog::install::{Step, install};
use crate::databases::backup::{
    BACKUP_SUFFIX, GzipError, MONGODB_BACKUP_SUFFIX, database_of, gzip_file, list_backups,
    new_backup_path,
};
use crate::databases::instance::{Engine, Instance};
use crate::databases::safety::{
    CheckFailure, check_backup, is_safety_backup, prune_safety_backups,
};
use crate::engine::{Core, Event};
use crate::paths::Paths;
use crate::platform::windows::local_time_now;
use crate::runtime::RunError;
use crate::runtime::mongodb::installed_client;
use crate::runtime::mysql;

impl Core {
    /// Reads an instance's backup folder again on a worker thread; the list reaches the
    /// snapshot with [`Event::BackupsRead`]. A read asked while one runs follows it.
    ///
    /// * `name` - the instance.
    pub(in crate::engine) fn refresh_backups(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &mut self.instances[index];
        if entry.backups_reading {
            entry.backups_read_again = true;
            return;
        }
        entry.backups_reading = true;
        let folder = self.paths.instance_backups(name);
        let events = self.events.clone();
        let instance = name.to_owned();
        std::thread::spawn(move || {
            let backups = list_backups(&folder);
            let _ = events.send(Event::BackupsRead { instance, backups });
        });
    }

    /// Reads an instance's backup folder for its page, unless it has been read already
    /// (design updates AJ). Backups, imports and deletions read it again by themselves.
    ///
    /// * `name` - the instance.
    pub(in crate::engine) fn read_backups(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &self.instances[index];
        if entry.backups_read || entry.backups_reading {
            return;
        }
        self.refresh_backups(name);
    }

    /// Keeps the backups a worker read, and reads again when that was asked meanwhile.
    ///
    /// * `name` - the instance.
    /// * `backups` - the backups, newest first.
    pub(in crate::engine) fn on_backups_read(&mut self, name: &str, backups: Vec<BackupInfo>) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &mut self.instances[index];
        entry.backups = backups;
        entry.backups_read = true;
        entry.backups_reading = false;
        if entry.backups_read_again {
            entry.backups_read_again = false;
            self.refresh_backups(name);
        }
    }

    /// Deletes one backup file of an instance on a worker thread, then reads the folder
    /// again. Refused while a backup or import of the backup's database runs, and for any
    /// file that is not one of PenDevo's backups in the instance's backup folder.
    ///
    /// * `name` - the instance.
    /// * `path` - the backup file.
    pub(in crate::engine) fn delete_backup(&mut self, name: &str, path: &std::path::Path) {
        if let Err(message) = self.check_backup_delete(name, path) {
            self.notify(NoticeLevel::Error, message);
            return;
        }
        let folder = self.paths.instance_backups(name);
        let events = self.events.clone();
        let instance = name.to_owned();
        let path = path.to_path_buf();
        if let Some(index) = self.instance_index(name) {
            // The worker reads the folder itself once the file is gone.
            self.instances[index].backups_reading = true;
        }
        std::thread::spawn(move || {
            let file = path
                .file_name()
                .map(|file| file.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (level, text) = match std::fs::remove_file(&path) {
                Ok(()) => (NoticeLevel::Success, format!("Deleted the backup {file}.")),
                Err(error) => (
                    NoticeLevel::Error,
                    format!("Cannot delete the backup {file}: {error}"),
                ),
            };
            let _ = events.send(Event::Notice { level, text });
            let backups = list_backups(&folder);
            let _ = events.send(Event::BackupsRead { instance, backups });
        });
    }

    /// Checks a Delete of a backup before the file is touched.
    ///
    /// * `name` - the instance.
    /// * `path` - the backup file.
    ///
    /// Returns why the file cannot be deleted, if it cannot.
    fn check_backup_delete(&self, name: &str, path: &std::path::Path) -> Result<(), String> {
        if self.instance_index(name).is_none() {
            return Err(format!("There is no instance named {name}."));
        }
        let file = path
            .file_name()
            .map(|file| file.to_string_lossy().into_owned())
            .unwrap_or_default();
        let in_folder = path.parent() == Some(self.paths.instance_backups(name).as_path());
        let Some(database) = database_of(&file).filter(|_| in_folder) else {
            return Err(format!("{file} is not a backup of {name}."));
        };
        if let Some(task) = self.running_database_task(name, Some(&database)) {
            return Err(format!(
                "{file} cannot be deleted while {task} runs. Wait for it to end, then try again."
            ));
        }
        let restoring = self
            .instance_index(name)
            .is_some_and(|index| self.instances[index].busy() == Some("Restoring"));
        if restoring {
            return Err(format!(
                "{file} cannot be deleted while {name} is restored. Wait for it to end, then try again."
            ));
        }
        Ok(())
    }

    /// Backs up a database into `<data>\backups\<instance>` as a task.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    pub(in crate::engine) fn backup_database(&mut self, name: &str, database: &str) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        if !self.has_database(name, database) {
            self.notify(
                NoticeLevel::Error,
                format!("{name} has no database named {database}."),
            );
            return;
        }
        self.start_backup(instance, database, None);
    }

    /// Starts the backup task, and the drop after it when asked.
    ///
    /// * `instance` - a running SQL instance.
    /// * `database` - the database.
    /// * `then_drop` - the drop to run once the backup is safe.
    ///
    /// Returns the backup task's id, or `None` when the backup was refused.
    pub(super) fn start_backup(
        &mut self,
        instance: Instance,
        database: &str,
        then_drop: Option<DropPlan>,
    ) -> Option<u64> {
        if self.refuses_start_while_closing("A backup") {
            return None;
        }
        let kind = TaskKind::Backup {
            instance: instance.name.clone(),
            database: database.to_owned(),
        };
        // A backup and an import of one database never run together: the import's own backup
        // would race this one, and the dump would read a half imported database.
        if self.import_runs(&instance.name, database) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{database} cannot be backed up while the import into {database} runs. Wait for it to end or cancel it, then try again."
                ),
            );
            return None;
        }
        if let Some(job) = self.pending_user_job(&instance) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{database} cannot be backed up while {job} runs on {}. Wait for it to end, then try again.",
                    instance.name
                ),
            );
            return None;
        }
        let already_running = self
            .tasks
            .iter()
            .any(|entry| entry.task.state == TaskState::Running && entry.task.kind == kind);
        if already_running {
            self.notify(
                NoticeLevel::Info,
                format!("{database} is being backed up already."),
            );
            return None;
        }
        let (id, cancel) = self.add_task(kind, "Dumping");
        let events = self.events.clone();
        let paths = self.paths.clone();
        let database = database.to_owned();
        let tools = self.tools_source();
        let reason = if then_drop.is_some() {
            BackupReason::BeforeDrop
        } else {
            BackupReason::Manual
        };
        let database_bytes = self.database_size(&instance.name, &database);
        std::thread::spawn(move || {
            // A drop checks the free space for its backup first (roadmap 22.7a).
            if then_drop.is_some()
                && let Err(message) = check_space_for(&paths, &instance.name, database_bytes, 0)
            {
                let _ = events.send(Event::TaskFinished {
                    id,
                    state: TaskState::Failed {
                        message: format!("{message} {database} was not dropped."),
                    },
                });
                return;
            }
            let made = make_backup(
                &paths,
                &instance,
                &database,
                &BackupTask {
                    id,
                    cancel: &cancel,
                    events: &events,
                    compress_step: "Compressing",
                    tools: &tools,
                    reason,
                    spare: None,
                },
            );
            let mut run =
                |sql: &str| run_sql(&paths, &instance, sql).map_err(|error| error.to_string());
            let task = TaskRef {
                id,
                instance: &instance.name,
                database: &database,
                events: &events,
            };
            end_backup(&task, made, then_drop, &cancel, &mut run);
            let _ = events.send(Event::BackupMade {
                instance: instance.name.clone(),
            });
        });
        Some(id)
    }
}

/// Dumps one database to a plain `.sql` file with `mysqldump` or `pg_dump`.
///
/// * `paths` - the app folders.
/// * `instance` - a running SQL instance.
/// * `database` - the database.
/// * `target` - the file to write.
/// * `cancel` - stops the dump when `true`.
fn dump_database(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    target: &std::path::Path,
    cancel: &AtomicBool,
) -> Result<(), RunError> {
    if instance.engine == Engine::Postgresql {
        crate::runtime::postgres::dump_database(paths, instance, database, target, cancel)
    } else {
        mysql::dump_database(paths, instance, database, target, cancel)
    }
}

/// The task a backup reports to, and what it needs for MongoDB.
pub(super) struct BackupTask<'a> {
    pub(super) id: u64,
    pub(super) cancel: &'a Arc<AtomicBool>,
    pub(super) events: &'a Sender<Event>,
    /// The step text while the dump is compressed (SQL engines).
    pub(super) compress_step: &'a str,
    /// Where MongoDB Database Tools come from when they are missing.
    pub(super) tools: &'a ToolsSource,
    /// Why the backup is made; it goes into the file name. A safety backup (before a drop,
    /// an import or a restore) is read back whole once made, and older ones are pruned.
    pub(super) reason: BackupReason,
    /// A file pruning must keep: the backup a restore loads.
    pub(super) spare: Option<&'a Path>,
}

/// Makes a backup (see [`dump_backup`]). A safety backup is then read back whole (a full
/// gzip pass and the engine's dump header) and removed again when it does not read back, so
/// nothing is changed on a backup that could not restore it; once it reads back, the safety
/// backups of the database beyond the newest five are removed (roadmap 22.7a).
///
/// * `paths` - the app folders.
/// * `instance` - a running instance with databases.
/// * `database` - the database.
/// * `task` - the task, its cancel flag and where progress goes.
///
/// Returns the backup file.
pub(super) fn make_backup(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    task: &BackupTask<'_>,
) -> Result<PathBuf, StepFailure> {
    let path = dump_backup(paths, instance, database, task)?;
    if !is_safety_backup(Some(task.reason)) {
        return Ok(path);
    }
    let _ = task.events.send(Event::TaskProgress {
        id: task.id,
        step: CHECKING_BACKUP_STEP.to_owned(),
        done: 0,
        total: None,
    });
    match check_backup(&path, instance.engine, task.cancel) {
        Ok(()) => {}
        Err(CheckFailure::Cancelled) => return Err(StepFailure::Cancelled),
        Err(CheckFailure::Refused(message)) => {
            let _ = std::fs::remove_file(&path);
            return Err(StepFailure::Failed(format!(
                "The backup made first did not read back whole, so it was removed and nothing was changed: {message}"
            )));
        }
    }
    let spare: Vec<&Path> = task.spare.into_iter().collect();
    prune_safety_backups(&paths.instance_backups(&instance.name), database, &spare);
    Ok(path)
}

/// Dumps a database and compresses the dump into a new backup file, reporting progress. A
/// MongoDB database is written by `mongodump --archive --gzip` straight into its
/// `.archive.gz`, after MongoDB Database Tools are downloaded when they are missing.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance with databases.
/// * `database` - the database.
/// * `task` - the task, its cancel flag and where progress goes.
///
/// Returns the backup file.
fn dump_backup(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    task: &BackupTask<'_>,
) -> Result<PathBuf, StepFailure> {
    let BackupTask {
        id,
        cancel,
        events,
        compress_step,
        tools,
        reason,
        spare: _,
    } = *task;
    if instance.engine == Engine::Mongodb {
        ensure_database_tools(paths, tools, id, cancel, events)?;
        let _ = events.send(Event::TaskProgress {
            id,
            step: "Dumping".to_owned(),
            done: 0,
            total: None,
        });
        let folder = paths.instance_backups(&instance.name);
        let target = new_backup_path(
            &folder,
            database,
            &local_time_now(),
            reason,
            MONGODB_BACKUP_SUFFIX,
        );
        return match crate::runtime::mongodb::dump_database(
            paths, instance, database, &target, cancel,
        ) {
            Ok(()) => Ok(target),
            Err(_) if cancel.load(Ordering::SeqCst) => Err(StepFailure::Cancelled),
            Err(error) => Err(StepFailure::Failed(error.to_string())),
        };
    }
    let dump = paths
        .run()
        .join(format!("{}-{database}-backup-{id}.sql", instance.name));
    if let Err(error) = dump_database(paths, instance, database, &dump, cancel) {
        if cancel.load(Ordering::SeqCst) {
            return Err(StepFailure::Cancelled);
        }
        return Err(StepFailure::Failed(error.to_string()));
    }
    let total = std::fs::metadata(&dump)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    let folder = paths.instance_backups(&instance.name);
    let target = new_backup_path(&folder, database, &local_time_now(), reason, BACKUP_SUFFIX);
    let mut report = |done: u64| {
        let _ = events.send(Event::TaskProgress {
            id,
            step: compress_step.to_owned(),
            done,
            total: Some(total),
        });
    };
    let result = gzip_file(&dump, &target, cancel, &mut report);
    let _ = std::fs::remove_file(&dump);
    match result {
        Ok(()) => Ok(target),
        Err(GzipError::Cancelled) => Err(StepFailure::Cancelled),
        Err(error) => Err(StepFailure::Failed(error.to_string())),
    }
}

/// Makes sure MongoDB Database Tools are installed before a MongoDB Backup or Import: the
/// first one downloads the newest release (the click is the user action), reporting the
/// download as the task's [`GETTING_DATABASE_TOOLS_STEP`], and carries on (design updates
/// AI.5).
///
/// * `paths` - the app folders.
/// * `tools` - the release and the HTTPS client.
/// * `id` - the task.
/// * `cancel` - the task's cancel flag; it stops the download too.
/// * `events` - where progress goes.
pub(super) fn ensure_database_tools(
    paths: &Paths,
    tools: &ToolsSource,
    id: u64,
    cancel: &AtomicBool,
    events: &Sender<Event>,
) -> Result<(), StepFailure> {
    if installed_client(paths, ComponentKind::MongodbTools).is_some() {
        return Ok(());
    }
    let Some(release) = &tools.release else {
        return Err(StepFailure::Failed(
            "MongoDB Database Tools are not installed and not in the catalog. Check for new versions in Components, then try again.".to_owned(),
        ));
    };
    tracing::info!(
        "Downloading MongoDB Database Tools {} for a backup or import",
        release.version
    );
    let _ = events.send(Event::TaskProgress {
        id,
        step: GETTING_DATABASE_TOOLS_STEP.to_owned(),
        done: 0,
        total: release.size,
    });
    let mut progress = |step: Step| {
        if let Step::Downloading { done, total } = step {
            let _ = events.send(Event::TaskProgress {
                id,
                step: GETTING_DATABASE_TOOLS_STEP.to_owned(),
                done,
                total,
            });
        }
    };
    let result = install(
        &tools.downloader,
        release,
        &paths.bin(),
        &paths.downloads(),
        &mut progress,
        cancel,
    );
    match result {
        Ok(_) => {
            let _ = events.send(Event::MongodbClientInstalled);
            Ok(())
        }
        Err(_) if cancel.load(Ordering::SeqCst) => Err(StepFailure::Cancelled),
        Err(error) => Err(StepFailure::Failed(format!(
            "MongoDB Database Tools could not be installed: {error}"
        ))),
    }
}

/// The task a worker reports on.
struct TaskRef<'a> {
    id: u64,
    instance: &'a str,
    database: &'a str,
    events: &'a Sender<Event>,
}

/// Ends a backup task, and drops the database after it when asked. The drop is the point of
/// no return: Cancel is read right before it, and the task is reported Done only once the drop
/// has run, or Failed with the error when the drop failed.
///
/// * `task` - the backup task.
/// * `made` - the backup file, or why there is none.
/// * `then_drop` - the drop to run once the backup is safe.
/// * `cancel` - the task's cancel flag.
/// * `run` - runs SQL on the instance and returns its output.
fn end_backup(
    task: &TaskRef<'_>,
    made: Result<PathBuf, StepFailure>,
    then_drop: Option<DropPlan>,
    cancel: &AtomicBool,
    run: &mut dyn FnMut(&str) -> Result<String, String>,
) {
    let database = task.database;
    let finish = |state: TaskState| {
        let _ = task.events.send(Event::TaskFinished { id: task.id, state });
    };
    let notice = |level: NoticeLevel, text: String| {
        let _ = task.events.send(Event::Notice { level, text });
    };
    let path = match made {
        Ok(path) => path,
        Err(failure) => {
            finish(match failure {
                StepFailure::Cancelled => TaskState::Cancelled,
                StepFailure::Failed(message) => TaskState::Failed { message },
            });
            if then_drop.is_some() {
                notice(
                    NoticeLevel::Warning,
                    format!("{database} was not dropped, because no backup was made."),
                );
            }
            return;
        }
    };
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(plan) = then_drop else {
        finish(TaskState::Done);
        let _ = task.events.send(Event::NoticeWithAction {
            level: NoticeLevel::Success,
            text: format!("Backed up {database} to {file}."),
            action: NoticeAction::ShowInFolder(path),
        });
        return;
    };
    if cancel.load(Ordering::SeqCst) {
        finish(TaskState::Cancelled);
        notice(
            NoticeLevel::Warning,
            format!("{database} was not dropped. Its backup {file} was kept."),
        );
        return;
    }
    // MariaDB drops a database table by table, so a drop stopped by the lock wait can leave
    // it half dropped: a database another connection uses is refused before anything goes.
    if plan.check_in_use
        && let Ok(connections) = run(PROCESS_LIST)
        && let Err(message) = refuse_if_in_use(database, &connections)
    {
        finish(TaskState::Failed {
            message: format!("{message} Its backup {file} was kept."),
        });
        return;
    }
    // A Cancel pressed during the in-use check still keeps the database.
    if cancel.load(Ordering::SeqCst) {
        finish(TaskState::Cancelled);
        notice(
            NoticeLevel::Warning,
            format!("{database} was not dropped. Its backup {file} was kept."),
        );
        return;
    }
    let _ = task.events.send(Event::TaskProgress {
        id: task.id,
        step: DROPPING_STEP.to_owned(),
        done: 0,
        total: None,
    });
    if let Err(error) = run(&plan.statement) {
        let message = format!(
            "{} Its backup {file} was kept.",
            explain_drop_error(database, &error)
        );
        finish(TaskState::Failed { message });
        return;
    }
    if !plan.revokes.is_empty() {
        let _ = run(&plan.revokes.join("\n"));
    }
    let _ = task.events.send(Event::AdminDone(AdminOutcome {
        instance: task.instance.to_owned(),
        result: Ok(format!(
            "Dropped {database}. Its backup {file} can bring it back: create {database} again, then restore the backup."
        )),
        changes: vec![UserChange::ForgetDatabase(database.to_owned())],
        job: false,
        created: None,
        listed: false,
    }));
    finish(TaskState::Done);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::databases::drop::connections_using;
    use crate::engine::databases::test_support::instance;

    fn drop_plan() -> DropPlan {
        DropPlan {
            statement: "DROP DATABASE shop;".to_owned(),
            revokes: Vec::new(),
            check_in_use: false,
        }
    }

    /// Runs the end of a backup that drops the database after it, and returns the SQL that
    /// ran and the events in the order they were sent.
    fn end_backup_with(cancelled: bool) -> (Vec<String>, Vec<Event>) {
        end_backup_running(cancelled, Ok(()))
    }

    /// Like [`end_backup_with`], with the drop ending as given.
    fn end_backup_running(
        cancelled: bool,
        drop_result: Result<(), String>,
    ) -> (Vec<String>, Vec<Event>) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let task = TaskRef {
            id: 4,
            instance: "mysql-84",
            database: "shop",
            events: &sender,
        };
        let cancel = AtomicBool::new(cancelled);
        let mut ran = Vec::new();
        let mut run = |sql: &str| {
            ran.push(sql.to_owned());
            drop_result.clone().map(|()| String::new())
        };
        end_backup(
            &task,
            Ok(PathBuf::from("shop-2026-12-03-0905.sql.gz")),
            Some(drop_plan()),
            &cancel,
            &mut run,
        );
        drop(sender);
        (ran, receiver.try_iter().collect())
    }

    /// A database another connection uses (a running project) is refused before anything is
    /// dropped: MariaDB drops table by table, so the lock wait alone could leave it half gone.
    #[test]
    fn a_database_in_use_is_refused_before_anything_is_dropped() {
        let list = "5\tshop\tlocalhost:50112\tshop\tSleep\t3\t\tNULL\n\
                    9\tpendevo_admin\tlocalhost:50120\tNULL\tQuery\t0\tstarting\tSHOW PROCESSLIST\n";
        assert_eq!(connections_using(list, "shop"), 1);
        assert_eq!(connections_using(list, "blog"), 0);
        assert_eq!(
            refuse_if_in_use("shop", list).unwrap_err(),
            "A project is using shop; stop it and try again."
        );

        let (sender, receiver) = std::sync::mpsc::channel();
        let task = TaskRef {
            id: 4,
            instance: "mariadb-11",
            database: "shop",
            events: &sender,
        };
        let mut ran = Vec::new();
        let mut run = |sql: &str| {
            ran.push(sql.to_owned());
            Ok(if sql == PROCESS_LIST {
                list.to_owned()
            } else {
                String::new()
            })
        };
        let plan = DropPlan {
            check_in_use: true,
            ..drop_plan()
        };
        end_backup(
            &task,
            Ok(PathBuf::from("shop-2026-12-03-0905.sql.gz")),
            Some(plan),
            &AtomicBool::new(false),
            &mut run,
        );
        drop(sender);
        assert_eq!(ran, [PROCESS_LIST]);
        let events: Vec<Event> = receiver.try_iter().collect();
        assert!(events.iter().any(|event| matches!(
            event,
            Event::TaskFinished { state: TaskState::Failed { message }, .. }
                if message.starts_with("A project is using shop") && message.contains("was kept")
        )));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::TaskProgress { .. }))
        );
    }

    #[test]
    fn a_cancel_after_the_backup_keeps_the_database() {
        let (ran, events) = end_backup_with(true);
        assert!(ran.is_empty(), "{ran:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            Event::TaskFinished {
                state: TaskState::Cancelled,
                ..
            }
        )));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::AdminDone(_)))
        );
    }

    #[test]
    fn a_drop_after_a_backup_is_done_only_once_the_drop_ran() {
        let (ran, events) = end_backup_with(false);
        assert_eq!(ran, ["DROP DATABASE shop;"]);
        let dropped = events
            .iter()
            .position(|event| matches!(event, Event::AdminDone(_)))
            .expect("no AdminDone");
        let done = events
            .iter()
            .position(|event| {
                matches!(
                    event,
                    Event::TaskFinished {
                        state: TaskState::Done,
                        ..
                    }
                )
            })
            .expect("no Done");
        assert!(dropped < done, "{events:?}");
    }

    /// The drop is the point of no return: its step offers no Cancel.
    #[test]
    fn the_drop_after_a_backup_shows_a_step_without_cancel() {
        let (_, events) = end_backup_with(false);
        let step = events
            .iter()
            .find_map(|event| match event {
                Event::TaskProgress { step, .. } => Some(step.clone()),
                _ => None,
            })
            .expect("no step");
        assert_eq!(step, DROPPING_STEP);
        let task = crate::api::Task {
            id: 4,
            kind: TaskKind::Backup {
                instance: "mysql-84".to_owned(),
                database: "shop".to_owned(),
            },
            step,
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        };
        assert!(!task.can_cancel());
        assert!(
            crate::api::Task {
                step: "Dumping".to_owned(),
                ..task
            }
            .can_cancel()
        );
    }

    #[test]
    fn a_failed_drop_is_reported_failed_with_the_error() {
        let (_, events) = end_backup_running(
            false,
            Err("MySQL mysql-84 refused the statement: ERROR 1205 (HY000): Lock wait timeout exceeded; try restarting transaction".to_owned()),
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::AdminDone(_))),
            "{events:?}"
        );
        let message = events
            .iter()
            .find_map(|event| match event {
                Event::TaskFinished {
                    state: TaskState::Failed { message },
                    ..
                } => Some(message.clone()),
                _ => None,
            })
            .expect("not Failed");
        assert_eq!(
            message,
            "A project is using shop; stop it and try again. Its backup shop-2026-12-03-0905.sql.gz was kept."
        );
    }

    /// A Cancel pressed while the drop checks whether the database is in use keeps the
    /// database: nothing is dropped and the task ends Cancelled.
    #[test]
    fn a_cancel_during_the_in_use_check_keeps_the_database() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let task = TaskRef {
            id: 4,
            instance: "mariadb-11",
            database: "shop",
            events: &sender,
        };
        let cancel = AtomicBool::new(false);
        let mut ran = Vec::new();
        let mut run = |sql: &str| {
            ran.push(sql.to_owned());
            if sql == PROCESS_LIST {
                cancel.store(true, Ordering::SeqCst);
            }
            Ok(String::new())
        };
        let plan = DropPlan {
            check_in_use: true,
            ..drop_plan()
        };
        end_backup(
            &task,
            Ok(PathBuf::from("shop-2026-12-03-0905.sql.gz")),
            Some(plan),
            &cancel,
            &mut run,
        );
        drop(sender);
        assert_eq!(ran, [PROCESS_LIST]);
        let events: Vec<Event> = receiver.try_iter().collect();
        assert!(events.iter().any(|event| matches!(
            event,
            Event::TaskFinished {
                state: TaskState::Cancelled,
                ..
            }
        )));
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::TaskProgress { .. } | Event::AdminDone(_)))
        );
    }

    /// An import is refused while a backup of the same database runs, and a backup while an
    /// import into it runs, so the two never write the same backup file.
    #[test]
    fn a_backup_and_an_import_of_one_database_never_run_together() {
        let root =
            std::env::temp_dir().join(format!("pendevo-backup-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut instance = instance();
        instance.name = "mysql-8.4".to_owned();
        core.add_task(
            TaskKind::Backup {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
            },
            "Dumping",
        );
        core.add_task(
            TaskKind::Import {
                instance: "mysql-8.4".to_owned(),
                database: "blog".to_owned(),
                file: "blog.sql".to_owned(),
                collation_changes: Vec::new(),
            },
            "Importing",
        );
        let refused = core
            .check_import("mysql-8.4", "shop", std::path::Path::new("shop.sql"), false)
            .unwrap_err();
        assert!(
            refused.starts_with("shop cannot be imported into while the backup of shop runs."),
            "{refused}"
        );
        let tasks_before = core.tasks.len();
        core.start_backup(instance, "blog", None);
        assert_eq!(core.tasks.len(), tasks_before, "a backup started");
        let said = core.notices.iter().any(|notice| {
            notice
                .text
                .starts_with("blog cannot be backed up while the import into blog runs.")
        });
        assert!(said);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Delete of a backup takes only a PenDevo backup in the instance's backup folder, is
    /// refused while a backup of its database runs, and reads the folder again afterwards.
    /// The folder is not read at start, only when the page asks.
    #[test]
    fn a_backup_is_deleted_only_when_safe_and_the_list_follows() {
        let root =
            std::env::temp_dir().join(format!("pendevo-backup-delete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let folder = paths.instance_backups("mysql-8.4");
        std::fs::create_dir_all(&folder).unwrap();
        let shop = folder.join("shop-2026-12-03-0905-manual.sql.gz");
        let blog = folder.join("blog-2026-12-03-0905.sql.gz");
        let notes = folder.join("notes.txt");
        for path in [&shop, &blog, &notes] {
            std::fs::write(path, b"x").unwrap();
        }
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut instance = instance();
        instance.name = "mysql-8.4".to_owned();
        let entry = crate::engine::InstanceEntry::new(instance, &core.paths, core.clock());
        core.instances.push(entry);
        assert!(!core.instances[0].backups_read, "read at start");

        let wait_for_backups = |core: &mut Core| {
            for _ in 0..100 {
                if let Ok(event) = core
                    .events_in
                    .recv_timeout(std::time::Duration::from_millis(100))
                {
                    let done = matches!(event, Event::BackupsRead { .. });
                    core.on_event(event);
                    if done {
                        return;
                    }
                }
            }
            panic!("the backup folder was never read");
        };
        core.read_backups("mysql-8.4");
        wait_for_backups(&mut core);
        assert!(core.instances[0].backups_read);
        assert_eq!(core.instances[0].backups.len(), 2);

        let refused = core.check_backup_delete("mysql-8.4", &notes).unwrap_err();
        assert!(
            refused.contains("is not a backup of mysql-8.4"),
            "{refused}"
        );
        let elsewhere = root.join("shop-2026-12-03-0905.sql.gz");
        assert!(core.check_backup_delete("mysql-8.4", &elsewhere).is_err());
        core.add_task(
            TaskKind::Backup {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
            },
            "Dumping",
        );
        let refused = core.check_backup_delete("mysql-8.4", &shop).unwrap_err();
        assert!(
            refused.contains("while the backup of shop runs"),
            "{refused}"
        );
        core.delete_backup("mysql-8.4", &shop);
        assert!(shop.exists());

        core.delete_backup("mysql-8.4", &blog);
        wait_for_backups(&mut core);
        assert!(!blog.exists());
        assert!(shop.exists() && notes.exists());
        let left: Vec<&str> = core.instances[0]
            .backups
            .iter()
            .map(|backup| backup.database.as_str())
            .collect();
        assert_eq!(left, ["shop"]);
        assert_eq!(
            core.instances[0].backups[0].reason,
            Some(BackupReason::Manual)
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }
}
