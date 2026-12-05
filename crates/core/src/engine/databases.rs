//! Databases, users and backups in the engine (spec: "Databases list", "Create database",
//! "Users list", "Root password", "Backups"). The SQL runs on worker threads, as
//! `pendevo_admin` through the instance's `mysql` client, or as `postgres` through `psql` on
//! PostgreSQL; the command thread then saves what changed. MongoDB (roadmap milestone 17)
//! takes `mongosh` scripts in place of SQL, and backs up and imports with MongoDB Database
//! Tools, which its first Backup or Import downloads.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use super::{Core, Event};
use crate::api::{
    BackupInfo, BackupReason, DROPPING_STEP, GETTING_DATABASE_TOOLS_STEP, ImportSource,
    NoticeAction, NoticeLevel, PUTTING_BACK_STEP, TaskKind, TaskState,
};
use crate::catalog::download::Downloader;
use crate::catalog::install::{Step, install};
use crate::catalog::{ComponentKind, Release};
use crate::databases::admin::{self, Access};
use crate::databases::backup::{
    BACKUP_SUFFIX, GzipError, MONGODB_BACKUP_SUFFIX, database_of, gzip_file, list_backups,
    new_backup_path,
};
use crate::databases::import::{SourceKind, unzip_single_sql};
use crate::databases::instance::{DbUser, Engine, Instance};
use crate::databases::mongodb::{self, NEW_PASSWORD_VARIABLE};
use crate::databases::postgres;
use crate::databases::safety::{
    CheckFailure, check_backup, check_database_name, check_dump, check_free_space, drive_of,
    is_safety_backup, prune_safety_backups,
};
use crate::databases::secret::Secret;
use crate::paths::Paths;
use crate::platform::windows::{free_disk_bytes, local_time_now};
use crate::runtime::RunError;
use crate::runtime::mongodb::{DumpKind, installed_client};
use crate::runtime::mysql::{
    self, DatabaseSize, ImportInput, database_defaults, import_sql,
    known_collations as known_collations_of,
};
use crate::runtime::temp_files::TempFile;

/// A change to the saved instance, applied once its SQL succeeded.
#[derive(Debug)]
pub(super) enum UserChange {
    Add(DbUser),
    Access {
        user: String,
        access: Access,
    },
    Password {
        user: String,
        password: Secret,
    },
    Remove(String),
    /// Root's new password; `None` when it is empty.
    Root(Option<Secret>),
    /// A dropped database leaves every user's access list.
    ForgetDatabase(String),
}

/// What a finished SQL job reports.
#[derive(Debug)]
pub(super) struct AdminOutcome {
    pub instance: String,
    /// The success message, or why the server refused.
    pub result: Result<String, String>,
    pub changes: Vec<UserChange>,
    /// Sent by a job of [`Core::run_admin`] (not by a drop task), which then lets the next
    /// job of the instance run.
    pub job: bool,
    /// The database a Create database job made, or tried to make.
    pub created: Option<String>,
    /// The job read the database list itself and sent it before this report, so it is not
    /// read again.
    pub listed: bool,
}

/// An SQL job of [`Core::run_admin`] that waits for the job before it on the same instance.
#[derive(Debug)]
pub(super) struct AdminJob {
    instance: Instance,
    /// The SQL, one client run per step, in order; the job stops at the first step that fails.
    steps: Vec<Vec<String>>,
    success: String,
    changes: Vec<UserChange>,
    /// Set for a user's deletion on PostgreSQL: what to save when a step fails.
    stepwise: Option<StepwiseDelete>,
    /// Set for a job that changes a user, which keeps backups and imports of the instance
    /// waiting: its name for their messages ("the creation of user shop").
    user_job: Option<String>,
    /// MongoDB: the new password a script reads from [`NEW_PASSWORD_VARIABLE`] (Create
    /// user, Reset password); SQL carries it in its statements.
    new_password: Option<JobPassword>,
    /// Set for Create database: the new database, which the Databases table shows as a
    /// "Creating…" row until the job ends (design updates AL).
    creates: Option<String>,
}

/// A password handed to a `mongosh` script; it never shows in logs or debug output.
#[derive(Clone)]
pub(super) struct JobPassword(String);

impl std::fmt::Debug for JobPassword {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("JobPassword(…)")
    }
}

/// What a MongoDB Backup or Import needs to download MongoDB Database Tools when they are
/// not installed yet: the newest release of the catalog and the HTTPS client.
#[derive(Debug, Clone)]
struct ToolsSource {
    release: Option<Release>,
    downloader: Downloader,
}

/// A user's deletion on PostgreSQL, run one database at a time. When a step fails, what the
/// steps before it did stays done on the server, so it is saved too.
#[derive(Debug)]
struct StepwiseDelete {
    user: String,
    /// The user's access before the deletion.
    access: Access,
    /// The database of each step but the last, which drops the role.
    databases: Vec<String>,
}

impl StepwiseDelete {
    /// Returns the message and the changes to save when a step failed.
    ///
    /// * `failed` - the index of the step that failed.
    /// * `error` - why it failed.
    fn failed_at(&self, failed: usize, error: &str) -> (String, Vec<UserChange>) {
        let user = &self.user;
        let done = &self.databases[..failed.min(self.databases.len())];
        if done.is_empty() {
            return (format!("Could not delete user {user}: {error}"), Vec::new());
        }
        let message = match self.databases.get(failed) {
            Some(database) => format!(
                "Could not delete user {user}: it stopped in {database}. {error} What {user} owned in {} went to postgres and its rights there are gone; {user} itself is still there.",
                done.join(", ")
            ),
            None => format!(
                "Could not delete user {user}: {error} What {user} owned in every database went to postgres and its rights there are gone; {user} itself is still there."
            ),
        };
        let mut changes = Vec::new();
        if let Access::Databases(list) = &self.access {
            let left: Vec<String> = list
                .iter()
                .filter(|name| !done.contains(name))
                .cloned()
                .collect();
            if left.len() != list.len() {
                changes.push(UserChange::Access {
                    user: user.clone(),
                    access: Access::Databases(left),
                });
            }
        }
        (message, changes)
    }
}

/// SQL to run once a backup is made: dropping a database always backs it up first.
struct DropPlan {
    statement: String,
    /// Look at the server's connections first and refuse when another one uses the database
    /// (MySQL and MariaDB; PostgreSQL closes them itself).
    check_in_use: bool,
    /// REVOKE statements for users that had access to the database. They run after the
    /// drop and may fail without harm (a grant removed by hand).
    revokes: Vec<String>,
}

/// Why a backup, or a step of an import, did not finish.
enum StepFailure {
    Cancelled,
    Failed(String),
}

impl Core {
    /// Returns a copy of a MySQL, MariaDB or PostgreSQL instance that can take SQL now, or
    /// tells the user why not.
    ///
    /// * `name` - the instance.
    fn ready_sql(&mut self, name: &str) -> Option<Instance> {
        let index = self.instance_index(name)?;
        match self.sql_instance(index) {
            Ok(instance) => Some(instance),
            Err((level, text)) => {
                self.notify(level, text);
                None
            }
        }
    }

    /// Returns a copy of an instance that can take SQL now, or why not.
    ///
    /// * `index` - the instance's place in the list.
    fn sql_instance(&self, index: usize) -> Result<Instance, (NoticeLevel, String)> {
        let entry = &self.instances[index];
        let name = &entry.instance.name;
        if !entry.instance.engine.has_databases() {
            return Err((
                NoticeLevel::Error,
                format!("{name} is not a MySQL, MariaDB, PostgreSQL or MongoDB instance."),
            ));
        }
        if !entry.is_running() {
            return Err((
                NoticeLevel::Warning,
                format!("Start {name} first, then try again."),
            ));
        }
        Ok(entry.instance.clone())
    }

    /// Runs statements on a worker thread and reports an [`AdminOutcome`]. Jobs on one
    /// instance run one after the other, so two password changes end in the order they were
    /// asked for; the closing of PenDevo waits for them.
    ///
    /// * `instance` - a running SQL instance.
    /// * `statements` - the SQL, in order.
    /// * `success` - the message shown when it worked.
    /// * `changes` - what to save once it worked.
    fn run_admin(
        &mut self,
        instance: Instance,
        statements: Vec<String>,
        success: String,
        changes: Vec<UserChange>,
    ) {
        self.run_admin_job(AdminJob {
            instance,
            steps: vec![statements],
            success,
            changes,
            creates: None,
            stepwise: None,
            user_job: None,
            new_password: None,
        });
    }

    /// Runs an SQL job of one or more steps, after the job before it on the same instance.
    ///
    /// * `job` - the job.
    fn run_admin_job(&mut self, job: AdminJob) {
        let busy = self
            .admin_running
            .iter()
            .any(|(running, _)| *running == job.instance.name);
        if busy {
            self.admin_waiting.push_back(job);
            return;
        }
        self.admin_running
            .push((job.instance.name.clone(), job.user_job.clone()));
        let events = self.events.clone();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let mut failure = None;
            // PostgreSQL: Create database reads the new list in the same psql session, which
            // saves a psql run and a server connection after the CREATE DATABASE.
            let list_in_job = job.creates.is_some() && job.instance.engine == Engine::Postgresql;
            let mut listed = false;
            let last = job.steps.len().saturating_sub(1);
            for (index, step) in job.steps.iter().enumerate() {
                let password = job
                    .new_password
                    .as_ref()
                    .map(|password| password.0.as_str());
                let mut text = step.join("\n");
                let list_here = list_in_job && index == last;
                if list_here {
                    text.push('\n');
                    text.push_str(crate::runtime::postgres::LIST_DATABASES_SQL);
                }
                match run_statements(&paths, &job.instance, &text, password) {
                    Ok(output) if list_here => {
                        let list = crate::runtime::postgres::parse_database_sizes(&output);
                        let _ = events.send(Event::DatabasesRead {
                            instance: job.instance.name.clone(),
                            result: Ok(list),
                        });
                        listed = true;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        failure = Some((index, explain_admin_error(&error.to_string())));
                        break;
                    }
                }
            }
            let (result, changes) = match (failure, &job.stepwise) {
                (None, _) => (Ok(job.success), job.changes),
                (Some((index, message)), Some(stepwise)) => {
                    let (message, changes) = stepwise.failed_at(index, &message);
                    (Err(message), changes)
                }
                (Some((_, message)), None) => (Err(message), Vec::new()),
            };
            let _ = events.send(Event::AdminDone(AdminOutcome {
                instance: job.instance.name.clone(),
                result,
                changes,
                job: true,
                created: job.creates.clone(),
                listed,
            }));
        });
    }

    /// Refuses a change of a PostgreSQL user while a backup or import of the instance runs:
    /// the change would wait for the locks of `pg_dump` or `psql`, and then give up.
    ///
    /// * `instance` - the instance.
    /// * `what` - the change, for the message ("user shop").
    ///
    /// Returns whether the change was refused.
    fn refuses_user_change(&mut self, instance: &Instance, what: &str) -> bool {
        if instance.engine != Engine::Postgresql {
            return false;
        }
        let Some(task) = self.running_database_task(&instance.name, None) else {
            return false;
        };
        self.notify(
            NoticeLevel::Warning,
            format!(
                "{what} cannot be changed on {} while {task} runs. Wait for it to end or cancel it, then try again.",
                instance.name
            ),
        );
        true
    }

    /// Returns the name of a user job that runs or waits on a PostgreSQL instance, if any. A
    /// backup or an import of the instance waits for it: `pg_dump` and `psql` would hold the
    /// locks the change needs, and the change would give up.
    ///
    /// * `instance` - the instance.
    fn pending_user_job(&self, instance: &Instance) -> Option<String> {
        if instance.engine != Engine::Postgresql {
            return None;
        }
        let running = self
            .admin_running
            .iter()
            .filter(|(name, _)| *name == instance.name)
            .find_map(|(_, user_job)| user_job.clone());
        running.or_else(|| {
            self.admin_waiting
                .iter()
                .filter(|job| job.instance.name == instance.name)
                .find_map(|job| job.user_job.clone())
        })
    }

    /// Returns whether an SQL job of [`Core::run_admin`] still runs or waits.
    pub(super) fn has_admin_jobs(&self) -> bool {
        !self.admin_running.is_empty() || !self.admin_waiting.is_empty()
    }

    /// Returns whether an SQL job of one instance still runs or waits.
    ///
    /// * `name` - the instance.
    pub(super) fn has_admin_job_on(&self, name: &str) -> bool {
        self.admin_running
            .iter()
            .any(|(running, _)| running == name)
            || self
                .admin_waiting
                .iter()
                .any(|job| job.instance.name == name)
    }

    /// Starts the next waiting SQL job of an instance whose job has ended.
    ///
    /// * `name` - the instance.
    fn run_next_admin_job(&mut self, name: &str) {
        if let Some(position) = self
            .admin_running
            .iter()
            .position(|(running, _)| running == name)
        {
            self.admin_running.remove(position);
        }
        let next = self
            .admin_waiting
            .iter()
            .position(|job| job.instance.name == name);
        if let Some(job) = next.and_then(|position| self.admin_waiting.remove(position)) {
            self.run_admin_job(job);
        }
    }

    /// Shows the end of an SQL job, saves what changed and reads the database list again.
    ///
    /// * `outcome` - the job's report.
    pub(super) fn on_admin_done(&mut self, outcome: AdminOutcome) {
        if outcome.job {
            self.run_next_admin_job(&outcome.instance);
        }
        self.settle_pending_rows(&outcome);
        // A job that failed part of the way reports what its done steps changed.
        if let Some(index) = self.instance_index(&outcome.instance)
            && !outcome.changes.is_empty()
        {
            let instance = &mut self.instances[index].instance;
            for change in outcome.changes {
                apply_change(instance, change);
            }
            self.save_instances();
        }
        match outcome.result {
            Ok(message) => self.notify(NoticeLevel::Success, message),
            Err(message) => self.notify(NoticeLevel::Error, message),
        }
        if !outcome.listed {
            self.read_databases(&outcome.instance);
        }
    }

    /// Ends the "Creating…" and "Dropping…" rows a job's report settles (design updates AL):
    /// a created database joins the list at once and a dropped one leaves it, so neither row
    /// blinks while the list is read again.
    ///
    /// * `outcome` - the job's report.
    fn settle_pending_rows(&mut self, outcome: &AdminOutcome) {
        let Some(index) = self.instance_index(&outcome.instance) else {
            return;
        };
        let entry = &mut self.instances[index];
        if let Some(database) = &outcome.created {
            entry.creating.retain(|known| known != database);
            let listed = entry.databases.iter().any(|known| &known.name == database);
            if outcome.result.is_ok() && !listed {
                let at = entry
                    .databases
                    .partition_point(|known| known.name.as_str() < database.as_str());
                entry.databases.insert(
                    at,
                    DatabaseSize {
                        name: database.clone(),
                        size_bytes: 0,
                    },
                );
            }
        }
        if outcome.result.is_ok() {
            for change in &outcome.changes {
                if let UserChange::ForgetDatabase(database) = change {
                    entry.databases.retain(|known| &known.name != database);
                    entry.dropping.retain(|(known, _)| known != database);
                }
            }
        }
    }

    /// Ends the "Dropping…" row of a drop whose task ended without dropping (cancelled, or
    /// the backup or the drop failed).
    ///
    /// * `id` - the backup task.
    pub(super) fn forget_drop(&mut self, id: u64) {
        for entry in &mut self.instances {
            entry.dropping.retain(|(_, task)| *task != id);
        }
    }

    /// Reads an instance's database list on a worker thread, when it is running.
    ///
    /// * `name` - the instance.
    pub(super) fn read_databases(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &self.instances[index];
        if !entry.instance.engine.has_databases() || !entry.is_running() {
            return;
        }
        let instance = entry.instance.clone();
        let events = self.events.clone();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let result = list_databases(&paths, &instance).map_err(|error| error.to_string());
            let _ = events.send(Event::DatabasesRead {
                instance: instance.name.clone(),
                result,
            });
        });
    }

    /// Keeps a freshly read database list. A failed read keeps the old list; the error is
    /// shown when the user acts on the instance.
    ///
    /// * `name` - the instance.
    /// * `result` - the databases, or why they could not be read.
    pub(super) fn on_databases_read(
        &mut self,
        name: &str,
        result: Result<Vec<DatabaseSize>, String>,
    ) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        if let Ok(list) = result {
            self.instances[index].databases = list;
        }
    }

    /// Reads an instance's backup folder again on a worker thread; the list reaches the
    /// snapshot with [`Event::BackupsRead`]. A read asked while one runs follows it.
    ///
    /// * `name` - the instance.
    pub(super) fn refresh_backups(&mut self, name: &str) {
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
    pub(super) fn read_backups(&mut self, name: &str) {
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
    pub(super) fn on_backups_read(&mut self, name: &str, backups: Vec<BackupInfo>) {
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
    pub(super) fn delete_backup(&mut self, name: &str, path: &std::path::Path) {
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

    /// Creates a database, and optionally a user with all privileges on it (screen 2.3).
    ///
    /// * `name` - the instance.
    /// * `database` - the new database.
    /// * `charset` - its character set.
    /// * `collation` - its collation.
    /// * `user` - a new user and its password, or `None`.
    pub(super) fn create_database(
        &mut self,
        name: &str,
        database: &str,
        charset: &str,
        collation: &str,
        user: Option<(String, String)>,
    ) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        if self.has_database(name, database) {
            self.notify(
                NoticeLevel::Error,
                format!("{name} already has a database named {database}."),
            );
            return;
        }
        if self.is_creating(name, database) {
            self.notify(
                NoticeLevel::Info,
                format!("{database} is being created on {name} already."),
            );
            return;
        }
        let mut statements = Vec::new();
        let mut changes = Vec::new();
        let mut success = format!("Created database {database} on {name}.");
        let mut new_password = None;
        let created = match instance.engine {
            Engine::Postgresql => postgres::create_database(database),
            Engine::Mongodb => mongodb::create_database_script(database),
            _ => admin::create_database(database, charset, collation),
        };
        match created {
            Ok(statement) => statements.push(statement),
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        }
        if let Some((user, password)) = user {
            let access = Access::Databases(vec![database.to_owned()]);
            let Some(new_user) =
                self.new_user(&instance, &user, &password, &access, &mut statements)
            else {
                return;
            };
            changes.push(UserChange::Add(new_user));
            success = format!("Created database {database} and user {user} on {name}.");
            new_password = mongodb_password(&instance, &password);
        }
        if let Some(index) = self.instance_index(name) {
            self.instances[index].creating.push(database.to_owned());
        }
        self.run_admin_job(AdminJob {
            instance,
            steps: vec![statements],
            success,
            changes,
            creates: Some(database.to_owned()),
            stepwise: None,
            user_job: None,
            new_password,
        });
    }

    /// Returns whether a Create database of this database runs or waits.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    fn is_creating(&self, name: &str, database: &str) -> bool {
        self.instance_index(name).is_some_and(|index| {
            self.instances[index]
                .creating
                .iter()
                .any(|known| known == database)
        })
    }

    /// Returns whether the last read database list of an instance has this database.
    fn has_database(&self, name: &str, database: &str) -> bool {
        let Some(index) = self.instance_index(name) else {
            return false;
        };
        self.instances[index]
            .databases
            .iter()
            .any(|known| known.name == database)
    }

    /// Checks a new user, adds its statements and returns what to save, or tells the user
    /// what is wrong.
    ///
    /// * `instance` - the instance.
    /// * `user` - the user name.
    /// * `password` - its password.
    /// * `access` - the databases it may use.
    /// * `statements` - where the CREATE USER and GRANT statements go.
    fn new_user(
        &mut self,
        instance: &Instance,
        user: &str,
        password: &str,
        access: &Access,
        statements: &mut Vec<String>,
    ) -> Option<DbUser> {
        if instance.users.iter().any(|known| known.name == user) {
            self.notify(
                NoticeLevel::Error,
                format!("{} already has a user named {user}.", instance.name),
            );
            return None;
        }
        let statements_for_user = match instance.engine {
            Engine::Postgresql => postgres::create_user(user, password, access),
            Engine::Mongodb => admin::validate_password(password)
                .and_then(|()| mongodb::create_user_script(user, access))
                .map(|script| vec![script]),
            _ => admin::create_user(user, password, access),
        };
        let created = match statements_for_user {
            Ok(list) => list,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return None;
            }
        };
        let secret = self.protect(password)?;
        statements.extend(created);
        Some(DbUser {
            name: user.to_owned(),
            password: secret,
            access: access.clone(),
        })
    }

    /// Encrypts a password with DPAPI, or tells the user it could not.
    fn protect(&mut self, password: &str) -> Option<Secret> {
        match Secret::protect(password) {
            Ok(secret) => Some(secret),
            Err(error) => {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot encrypt the password with Windows DPAPI: {error}"),
                );
                None
            }
        }
    }

    /// Creates a user (screen 2.4).
    ///
    /// * `name` - the instance.
    /// * `user` - the user name.
    /// * `password` - its password.
    /// * `access` - the databases it may use.
    pub(super) fn create_user(&mut self, name: &str, user: &str, password: &str, access: Access) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        if self.refuses_user_change(&instance, "Users") {
            return;
        }
        let mut statements = Vec::new();
        let Some(new_user) = self.new_user(&instance, user, password, &access, &mut statements)
        else {
            return;
        };
        let new_password = mongodb_password(&instance, password);
        self.run_admin_job(AdminJob {
            instance,
            steps: vec![statements],
            success: format!("Created user {user} on {name}."),
            changes: vec![UserChange::Add(new_user)],
            creates: None,
            stepwise: None,
            user_job: Some(format!("the creation of user {user}")),
            new_password,
        });
    }

    /// Returns a user PenDevo created, or tells the user it does not know it.
    fn known_user(&mut self, instance: &Instance, user: &str) -> Option<DbUser> {
        let found = instance
            .users
            .iter()
            .find(|known| known.name == user)
            .cloned();
        if found.is_none() {
            self.notify(
                NoticeLevel::Error,
                format!("{user} was not created in PenDevo, so PenDevo cannot change it."),
            );
        }
        found
    }

    /// Grants and revokes so a user can use exactly the ticked databases (screen 2.5).
    ///
    /// * `name` - the instance.
    /// * `user` - the user name.
    /// * `access` - the wanted access.
    pub(super) fn change_access(&mut self, name: &str, user: &str, access: Access) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        let Some(known) = self.known_user(&instance, user) else {
            return;
        };
        if self.refuses_user_change(&instance, &format!("User {user}")) {
            return;
        }
        let changed = match instance.engine {
            Engine::Postgresql => postgres::change_access(user, &known.access, &access),
            Engine::Mongodb if known.access == access => Ok(Vec::new()),
            Engine::Mongodb => {
                mongodb::change_access_script(user, &access).map(|script| vec![script])
            }
            _ => admin::change_access(user, &known.access, &access),
        };
        let statements = match changed {
            Ok(list) => list,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        if statements.is_empty() {
            return;
        }
        let change = UserChange::Access {
            user: user.to_owned(),
            access,
        };
        self.run_admin_job(AdminJob {
            instance,
            steps: vec![statements],
            success: format!("Changed what {user} can use on {name}."),
            changes: vec![change],
            creates: None,
            stepwise: None,
            user_job: Some(format!("the access change of user {user}")),
            new_password: None,
        });
    }

    /// Sets a new password for a user (screen 2.6).
    ///
    /// * `name` - the instance.
    /// * `user` - the user name.
    /// * `password` - the new password.
    pub(super) fn reset_password(&mut self, name: &str, user: &str, password: &str) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        if self.known_user(&instance, user).is_none() {
            return;
        }
        let reset = match instance.engine {
            Engine::Postgresql => postgres::reset_password(user, password),
            Engine::Mongodb => admin::validate_password(password)
                .and_then(|()| mongodb::reset_password_script(user))
                .map(|script| vec![script]),
            _ => admin::reset_password(user, password),
        };
        let statements = match reset {
            Ok(list) => list,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        let Some(secret) = self.protect(password) else {
            return;
        };
        let success = format!(
            "Changed the password of {user} on {name}. Projects that connect as {user} need it in their config."
        );
        let change = UserChange::Password {
            user: user.to_owned(),
            password: secret,
        };
        let new_password = mongodb_password(&instance, password);
        self.run_admin_job(AdminJob {
            instance,
            steps: vec![statements],
            success,
            changes: vec![change],
            creates: None,
            stepwise: None,
            user_job: None,
            new_password,
        });
    }

    /// Deletes a user: from both hosts on MySQL; on PostgreSQL what it owns in each database
    /// goes to `postgres` first.
    ///
    /// * `name` - the instance.
    /// * `user` - the user name.
    pub(super) fn delete_user(&mut self, name: &str, user: &str) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        if self.refuses_user_change(&instance, &format!("User {user}")) {
            return;
        }
        let mut stepwise = None;
        let deleted = if instance.engine == Engine::Postgresql {
            let mut databases = Vec::new();
            if let Some(index) = self.instance_index(name) {
                for database in &self.instances[index].databases {
                    databases.push(database.name.clone());
                }
            }
            // A user PenDevo did not create keeps no access list; what failed is still said.
            let access = instance
                .users
                .iter()
                .find(|known| known.name == user)
                .map(|known| known.access.clone())
                .unwrap_or(Access::Databases(Vec::new()));
            let steps = postgres::delete_user(user, &databases);
            stepwise = Some(StepwiseDelete {
                user: user.to_owned(),
                access,
                databases,
            });
            steps
        } else if instance.engine == Engine::Mongodb {
            mongodb::delete_user_script(user).map(|script| vec![vec![script]])
        } else {
            admin::delete_user(user).map(|statement| vec![vec![statement]])
        };
        let steps = match deleted {
            Ok(steps) => steps,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        self.run_admin_job(AdminJob {
            instance,
            steps,
            success: format!("Deleted user {user} from {name}."),
            changes: vec![UserChange::Remove(user.to_owned())],
            creates: None,
            stepwise,
            user_job: Some(format!("the deletion of user {user}")),
            new_password: None,
        });
    }

    /// Sets or changes root's password; an empty password removes it.
    ///
    /// * `name` - the instance.
    /// * `password` - the new root password.
    pub(super) fn set_root_password(&mut self, name: &str, password: &str) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        if instance.engine == Engine::Postgresql {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{name} has no root password: postgres signs in from this computer without one."
                ),
            );
            return;
        }
        if instance.engine == Engine::Mongodb {
            self.notify(
                NoticeLevel::Error,
                format!("{name} has no root password: PenDevo signs in as pendevo_admin."),
            );
            return;
        }
        let statement = match admin::set_root_password(password) {
            Ok(statement) => statement,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        let stored = if password.is_empty() {
            None
        } else {
            match self.protect(password) {
                Some(secret) => Some(secret),
                None => return,
            }
        };
        let success = if password.is_empty() {
            format!("Root on {name} has no password now.")
        } else {
            format!("Changed the root password of {name}.")
        };
        self.run_admin(
            instance,
            vec![statement],
            success,
            vec![UserChange::Root(stored)],
        );
    }

    /// Backs up a database into `<data>\backups\<instance>` as a task.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    pub(super) fn backup_database(&mut self, name: &str, database: &str) {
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

    /// Drops a database after backing it up. Users that had access to it lose that access.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    pub(super) fn drop_database(&mut self, name: &str, database: &str) {
        if let Some(task) = self.running_database_task(name, Some(database)) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{database} cannot be dropped while {task} runs. Wait for it to end or cancel it, then try again."
                ),
            );
            return;
        }
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        let is_postgres = instance.engine == Engine::Postgresql;
        let is_mongodb = instance.engine == Engine::Mongodb;
        let statement = match drop_statement(instance.engine, database) {
            Ok(statement) => statement,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        let mut revokes = Vec::new();
        // PostgreSQL keeps grants with the database, so they go with it.
        let users_to_revoke = if is_postgres {
            &[][..]
        } else {
            &instance.users[..]
        };
        for user in users_to_revoke {
            let Access::Databases(list) = &user.access else {
                continue;
            };
            if !list.iter().any(|known| known == database) {
                continue;
            }
            let mut remaining = list.clone();
            remaining.retain(|known| known != database);
            let remaining = Access::Databases(remaining);
            let changed = if is_mongodb {
                // MongoDB keeps a role on a dropped database; a new database of that name
                // would give it back.
                mongodb::change_access_script(&user.name, &remaining).map(|script| vec![script])
            } else {
                admin::change_access(&user.name, &user.access, &remaining)
            };
            if let Ok(statements) = changed {
                revokes.extend(statements);
            }
        }
        let plan = DropPlan {
            statement,
            revokes,
            check_in_use: !is_postgres && !is_mongodb,
        };
        if let Some(id) = self.start_backup(instance, database, Some(plan))
            && let Some(index) = self.instance_index(name)
        {
            self.instances[index]
                .dropping
                .push((database.to_owned(), id));
        }
    }

    /// Names the running Backup or Import task of an instance, for refusals: "the backup of
    /// shop" or "the import into shop".
    ///
    /// * `name` - the instance.
    /// * `database` - only tasks of this database; `None` for any database of the instance.
    ///
    /// Returns the task's name, or `None` when no such task runs.
    pub(super) fn running_database_task(
        &self,
        name: &str,
        database: Option<&str>,
    ) -> Option<String> {
        self.tasks.iter().find_map(|entry| {
            if entry.task.state != TaskState::Running {
                return None;
            }
            let (task_instance, task_database, text) = match &entry.task.kind {
                TaskKind::Backup { instance, database } => {
                    (instance, database, format!("the backup of {database}"))
                }
                TaskKind::Import {
                    instance, database, ..
                } => (instance, database, format!("the import into {database}")),
                _ => return None,
            };
            let same_database = database.is_none_or(|wanted| wanted == task_database);
            (task_instance == name && same_database).then_some(text)
        })
    }

    /// Returns whether an import into a database runs.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    fn import_runs(&self, name: &str, database: &str) -> bool {
        self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running
                && matches!(&entry.task.kind, TaskKind::Import { instance, database: task_database, .. }
                    if instance == name && task_database == database)
        })
    }

    /// Starts the backup task, and the drop after it when asked.
    ///
    /// * `instance` - a running SQL instance.
    /// * `database` - the database.
    /// * `then_drop` - the drop to run once the backup is safe.
    ///
    /// Returns the backup task's id, or `None` when the backup was refused.
    fn start_backup(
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

impl Core {
    /// Returns where a MongoDB Backup or Import gets MongoDB Database Tools when they are
    /// missing: the newest release of the catalog.
    fn tools_source(&self) -> ToolsSource {
        let release = self
            .catalog
            .releases(ComponentKind::MongodbTools)
            .into_iter()
            .next()
            .cloned();
        ToolsSource {
            release,
            downloader: self.downloader.clone(),
        }
    }

    /// Imports a dump or one of PenDevo's backups into a database, as a task (dialog 2.7).
    /// A restore (one of PenDevo's backups, or `pendevo db restore`) and an import that drops
    /// all tables first get the safety layers of roadmap 22.7a: the free space and the file
    /// are checked, a backup is made first and read back whole (a restore always makes one),
    /// the file is loaded into a temporary database first when `trial_load` is set, and a
    /// failed load puts the backup back.
    ///
    /// * `name` - the instance.
    /// * `database` - the target database.
    /// * `source` - the file or backup.
    /// * `backup_first` - back the database up before the import.
    /// * `drop_tables` - empty the database before the import.
    /// * `trial_load` - load the file into a temporary database first.
    pub(super) fn import_database(
        &mut self,
        name: &str,
        database: &str,
        source: ImportSource,
        backup_first: bool,
        drop_tables: bool,
        trial_load: bool,
    ) {
        let restore = matches!(source, ImportSource::Backup(_));
        let plan = ImportPlan {
            backup_first: backup_first || restore,
            drop_tables,
            restore,
            trial_load,
        };
        let path = match source {
            ImportSource::File(path) | ImportSource::Backup(path) => path,
        };
        let checked = self.check_import(name, database, &path, drop_tables);
        let tools = self.tools_source();
        let database_bytes = self.database_size(name, database);
        let file = path
            .file_name()
            .map(|file| file.to_string_lossy().into_owned())
            .unwrap_or_default();
        let task_kind = TaskKind::Import {
            instance: name.to_owned(),
            database: database.to_owned(),
            file,
            collation_changes: Vec::new(),
        };
        let first_step = if plan.guarded() {
            CHECKING_FILE_STEP
        } else if plan.backup_first {
            "Backing up first"
        } else {
            "Starting"
        };
        // The task is made even for a refused import, so the dialog that sent the command
        // always finds it and shows why.
        let (id, cancel) = self.add_task(task_kind, first_step);
        let (instance, format) = match checked {
            Ok(checked) => checked,
            Err(message) => {
                self.finish_task_quietly(id, TaskState::Failed { message });
                return;
            }
        };
        let job = ImportJob {
            paths: self.paths.clone(),
            instance,
            database: database.to_owned(),
            path,
            format,
            id,
            cancel,
            events: self.events.clone(),
            tools,
            restore,
            database_bytes,
        };
        std::thread::spawn(move || {
            let events = job.events.clone();
            let database = job.database.clone();
            let cancel = Arc::clone(&job.cancel);
            let mut job = job;
            if !job.path.is_file() {
                let message = format!("{} does not exist.", job.path.display());
                let _ = events.send(Event::TaskFinished {
                    id,
                    state: TaskState::Failed { message },
                });
                return;
            }
            let result = run_import(&mut job, &cancel, plan);
            let (state, notice) = import_outcome(&database, result);
            let _ = events.send(Event::TaskFinished { id, state });
            if let Some((level, text)) = notice {
                let _ = events.send(Event::Notice { level, text });
            }
            let _ = events.send(Event::BackupMade {
                instance: job.instance.name.clone(),
            });
        });
    }

    /// Returns a database's size as last read from its server, or 0 when it is not known.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    fn database_size(&self, name: &str, database: &str) -> u64 {
        self.instance_index(name)
            .and_then(|index| {
                self.instances[index]
                    .databases
                    .iter()
                    .find(|known| known.name == database)
                    .map(|known| known.size_bytes)
            })
            .unwrap_or(0)
    }

    /// Checks an import request before its task starts.
    ///
    /// * `name` - the instance.
    /// * `database` - the target database.
    /// * `path` - the file to import.
    /// * `drop_tables` - whether the database is emptied first.
    ///
    /// Returns the instance and the kind of file, or why the import cannot start.
    fn check_import(
        &self,
        name: &str,
        database: &str,
        path: &std::path::Path,
        drop_tables: bool,
    ) -> Result<(Instance, ImportFormat), String> {
        // A backup and an import of one database never run together: the import's own backup
        // would race the other one for its file.
        if let Some(task) = self.running_database_task(name, Some(database)) {
            return Err(format!(
                "{database} cannot be imported into while {task} runs. Wait for it to end or cancel it, then try again."
            ));
        }
        let Some(index) = self.instance_index(name) else {
            return Err(format!("There is no instance named {name}."));
        };
        if let Some(job) = self.pending_user_job(&self.instances[index].instance) {
            return Err(format!(
                "{database} cannot be imported into while {job} runs on {name}. Wait for it to end, then try again."
            ));
        }
        let instance = self.sql_instance(index).map_err(|(_, text)| text)?;
        if !self.has_database(name, database) {
            return Err(format!("{name} has no database named {database}."));
        }
        let valid_name = match instance.engine {
            Engine::Postgresql => postgres::validate_database_name(database),
            Engine::Mongodb => mongodb::validate_database_name(database),
            _ => admin::validate_database_name(database),
        };
        if drop_tables && let Err(error) = valid_name {
            return Err(error.0);
        }
        let format = if instance.engine == Engine::Mongodb {
            let Some(kind) = DumpKind::of(path) else {
                return Err(
                    "Pick a .archive.gz, .archive or .zip file (a zipped mongodump folder)."
                        .to_owned(),
                );
            };
            ImportFormat::Mongodb(kind)
        } else {
            let Some(kind) = SourceKind::of(path) else {
                return Err("Pick a .sql, .sql.gz or .zip file.".to_owned());
            };
            ImportFormat::Sql(kind)
        };
        // Whether the file exists is checked by the worker: on a sleeping disk the check can
        // take seconds, and the command thread must not wait for it.
        Ok((instance, format))
    }

    /// Keeps the collation changes an import reported so far.
    ///
    /// * `id` - the import task.
    /// * `changes` - "from → to" for each mapped collation.
    pub(super) fn on_import_changes(&mut self, id: u64, changes: Vec<String>) {
        for entry in &mut self.tasks {
            if entry.task.id == id
                && let TaskKind::Import {
                    collation_changes, ..
                } = &mut entry.task.kind
            {
                *collation_changes = changes.clone();
            }
        }
    }
}

/// What an import reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportFormat {
    /// An SQL dump for MySQL, MariaDB or PostgreSQL.
    Sql(SourceKind),
    /// A `mongodump` archive or zipped folder for MongoDB.
    Mongodb(DumpKind),
}

/// Everything an import worker needs.
struct ImportJob {
    paths: Paths,
    instance: Instance,
    database: String,
    path: PathBuf,
    format: ImportFormat,
    id: u64,
    cancel: Arc<AtomicBool>,
    events: Sender<Event>,
    /// Where MongoDB Database Tools come from when they are missing.
    tools: ToolsSource,
    /// The source is one of PenDevo's backups (a restore): the backup made first is named
    /// "before restore", and the file must be the engine's own dump.
    restore: bool,
    /// The database's size as last read, for the free space check.
    database_bytes: u64,
}

/// What an import was asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ImportPlan {
    /// Back the database up first; always set for a restore.
    backup_first: bool,
    /// Empty the database before the load.
    drop_tables: bool,
    /// The source is one of PenDevo's backups.
    restore: bool,
    /// Load the file into a temporary database first.
    trial_load: bool,
}

impl ImportPlan {
    /// Returns whether the safety layers apply: a restore, or an import that drops all
    /// tables first (roadmap 22.7a).
    fn guarded(self) -> bool {
        self.restore || self.drop_tables
    }
}

/// The step of an Import task while the free space and the file to load are checked.
const CHECKING_FILE_STEP: &str = "Checking the file";

/// The step of a Backup or Import task while the backup made first is read back.
const CHECKING_BACKUP_STEP: &str = "Checking the backup";

/// The step of an Import task while the file is loaded into the temporary database.
const TRIAL_STEP: &str = "Trial load";

/// How an import ended well: the success message and the backup made first, if any.
#[derive(Debug, PartialEq, Eq)]
struct ImportDone {
    text: String,
    backup: Option<String>,
}

/// Why an import did not finish, with the backup made before it, if any.
#[derive(Debug, PartialEq, Eq)]
enum ImportFailure {
    Cancelled {
        backup: Option<String>,
        /// The database was changed: its tables were dropped, or the feed had begun.
        changed: bool,
    },
    Failed {
        message: String,
        backup: Option<String>,
    },
}

/// The source of an import, ready to be fed to the client.
struct Prepared {
    file: PathBuf,
    gzip: bool,
    /// Its size, for progress.
    total: Option<u64>,
    /// Every collation the server knows, in lower case (empty on PostgreSQL).
    known_collations: std::collections::HashSet<String>,
    /// What the file holds.
    format: ImportFormat,
    /// The `.sql` unpacked from a `.zip`, deleted when the import ends.
    _unpacked: Option<TempFile>,
}

/// The parts of an import that talk to the server or the disk. [`run_import`] calls them in
/// order and reads Cancel between them.
trait ImportSteps {
    /// Checks the free disk space for the backup made first and the load.
    fn check_space(&mut self) -> Result<(), String>;
    /// Checks the file to load: a whole gzip or zip, and the engine's dump (only the engine's
    /// own dump program when `strict`).
    fn check_file(&mut self, strict: bool) -> Result<(), StepFailure>;
    /// Backs the database up and reads the backup back whole. Returns the backup's file name.
    fn back_up(&mut self) -> Result<String, StepFailure>;
    /// Reads what the feed needs from the server and unpacks a `.zip`.
    fn prepare(&mut self) -> Result<Prepared, StepFailure>;
    /// Loads the source into a temporary database, dropped again afterwards.
    fn trial(&mut self, prepared: &Prepared) -> Result<(), StepFailure>;
    /// Returns the statements that empty the database.
    fn emptying_statements(&mut self) -> Result<Vec<String>, String>;
    /// Runs the statements that empty the database.
    fn empty(&mut self, statements: &[String]) -> Result<(), String>;
    /// Streams the source into the database. Returns the success message.
    fn feed(&mut self, prepared: &Prepared) -> Result<String, String>;
    /// Empties the database and loads the backup made first back into it.
    fn put_back(&mut self, backup: &str) -> Result<(), String>;
}

/// Runs an import. A restore or an import that drops all tables first checks the free space
/// and the file, backs up (and reads the backup back), unpacks, loads the file into a
/// temporary database, empties the database and feeds it; a failure after the database was
/// emptied puts the backup back. A plain import backs up when asked, unpacks and feeds. Until
/// the database is emptied (or, without "Drop all tables", until the feed begins) a Cancel
/// leaves the database as it was; emptying it is the point of no return, and after it Cancel
/// only stops the feed.
///
/// * `steps` - the parts that do the work.
/// * `cancel` - the task's cancel flag.
/// * `plan` - what was asked for.
///
/// Returns the success message and the backup made first.
fn run_import(
    steps: &mut dyn ImportSteps,
    cancel: &AtomicBool,
    plan: ImportPlan,
) -> Result<ImportDone, ImportFailure> {
    let cancelled = || cancel.load(Ordering::SeqCst);
    let untouched = |message: String| ImportFailure::Failed {
        message: format!("{message} Nothing was changed."),
        backup: None,
    };
    if plan.guarded() {
        steps.check_space().map_err(untouched)?;
        match steps.check_file(plan.restore) {
            Ok(()) => {}
            Err(StepFailure::Cancelled) => {
                return Err(ImportFailure::Cancelled {
                    backup: None,
                    changed: false,
                });
            }
            Err(StepFailure::Failed(message)) => return Err(untouched(message)),
        }
    }
    let mut backup = None;
    if plan.backup_first {
        match steps.back_up() {
            Ok(file) => backup = Some(file),
            Err(StepFailure::Cancelled) => {
                return Err(ImportFailure::Cancelled {
                    backup,
                    changed: false,
                });
            }
            Err(StepFailure::Failed(message)) => {
                return Err(ImportFailure::Failed {
                    message: format!(
                        "The backup before the import failed, so nothing was imported. {message}"
                    ),
                    backup,
                });
            }
        }
    }
    let unchanged = |backup: &Option<String>| ImportFailure::Cancelled {
        backup: backup.clone(),
        changed: false,
    };
    let fail = |message: String, backup: &Option<String>| ImportFailure::Failed {
        message,
        backup: backup.clone(),
    };
    if cancelled() {
        return Err(unchanged(&backup));
    }
    let prepared = match steps.prepare() {
        Ok(prepared) => prepared,
        Err(StepFailure::Cancelled) => return Err(unchanged(&backup)),
        Err(StepFailure::Failed(message)) => return Err(fail(message, &backup)),
    };
    if cancelled() {
        return Err(unchanged(&backup));
    }
    if plan.guarded() && plan.trial_load {
        match steps.trial(&prepared) {
            Ok(()) => {}
            Err(StepFailure::Cancelled) => return Err(unchanged(&backup)),
            Err(StepFailure::Failed(message)) => {
                return Err(fail(
                    format!("The trial load failed, so nothing was changed. {message}"),
                    &backup,
                ));
            }
        }
        if cancelled() {
            return Err(unchanged(&backup));
        }
    }
    if plan.drop_tables {
        let statements = steps
            .emptying_statements()
            .map_err(|message| fail(message, &backup))?;
        if cancelled() {
            return Err(unchanged(&backup));
        }
        if let Err(message) = steps.empty(&statements) {
            return Err(roll_back(steps, message, backup, plan.guarded()));
        }
        if cancelled() {
            return Err(ImportFailure::Cancelled {
                backup,
                changed: true,
            });
        }
    }
    match steps.feed(&prepared) {
        Ok(text) => Ok(ImportDone { text, backup }),
        Err(_) if cancelled() => Err(ImportFailure::Cancelled {
            backup,
            changed: true,
        }),
        Err(message) => Err(roll_back(steps, message, backup, plan.guarded())),
    }
}

/// Ends a load that failed after the database was changed: a restore or an import that
/// dropped all tables puts the backup made first back, and the message says so.
///
/// * `steps` - the parts that do the work.
/// * `message` - why the load failed.
/// * `backup` - the backup made first, if any.
/// * `guarded` - the safety layers apply.
fn roll_back(
    steps: &mut dyn ImportSteps,
    message: String,
    backup: Option<String>,
    guarded: bool,
) -> ImportFailure {
    let Some(file) = backup.as_deref().filter(|_| guarded) else {
        return ImportFailure::Failed { message, backup };
    };
    let message = match steps.put_back(file) {
        Ok(()) => format!(
            "{message} PenDevo put the backup made first back, so the database is as it was before."
        ),
        Err(error) => format!(
            "{message} Putting the backup made first back failed too: {error} Restore it by hand."
        ),
    };
    ImportFailure::Failed { message, backup }
}

/// Turns the end of an import into the task's state and the notice shown after it.
///
/// * `database` - the target database.
/// * `result` - what [`run_import`] returned.
fn import_outcome(
    database: &str,
    result: Result<ImportDone, ImportFailure>,
) -> (TaskState, Option<(NoticeLevel, String)>) {
    match result {
        Ok(ImportDone { text, backup }) => {
            let text = match backup {
                Some(file) => {
                    format!("{text} Backup made first: {file}; restoring it undoes the import.")
                }
                None => text,
            };
            (TaskState::Done, Some((NoticeLevel::Success, text)))
        }
        Err(ImportFailure::Cancelled { backup, changed }) => {
            let text = match (changed, backup) {
                (false, Some(file)) => format!(
                    "Import into {database} cancelled; the database was not changed. The backup made first, {file}, was kept."
                ),
                (false, None) => {
                    format!("Import into {database} cancelled; the database was not changed.")
                }
                (true, Some(file)) => format!(
                    "Import into {database} cancelled. The database may be half imported; {file} can restore it."
                ),
                (true, None) => {
                    format!("Import into {database} cancelled. The database may be half imported.")
                }
            };
            (TaskState::Cancelled, Some((NoticeLevel::Warning, text)))
        }
        Err(ImportFailure::Failed { message, backup }) => {
            let message = match backup {
                Some(file) => format!("{message} Backup made first: {file}."),
                None => message,
            };
            (TaskState::Failed { message }, None)
        }
    }
}

/// Checks the free disk space on the drive of an instance's backup folder (PenDevo's data
/// folder) before a restore, an import that drops tables, or a drop. A drive whose free
/// space cannot be read is let through.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
/// * `database_bytes` - the database's size.
/// * `file_bytes` - the size of the file to load; 0 for a drop.
fn check_space_for(
    paths: &Paths,
    instance: &str,
    database_bytes: u64,
    file_bytes: u64,
) -> Result<(), String> {
    let folder = paths.instance_backups(instance);
    let _ = std::fs::create_dir_all(&folder);
    match free_disk_bytes(&folder) {
        Ok(free) => check_free_space(database_bytes, file_bytes, free, &drive_of(&folder)),
        Err(error) => {
            tracing::warn!(
                "Cannot read the free space of {}: {error}",
                folder.display()
            );
            Ok(())
        }
    }
}

impl ImportJob {
    /// Sends the task's step and byte counts.
    fn progress(&self, step: &str, done: u64, total: Option<u64>) {
        let _ = self.events.send(Event::TaskProgress {
            id: self.id,
            step: step.to_owned(),
            done,
            total,
        });
    }

    /// Returns the collations the server knows; empty on PostgreSQL and MongoDB.
    fn collations(&self) -> Result<std::collections::HashSet<String>, String> {
        match self.format {
            ImportFormat::Sql(_) if self.instance.engine != Engine::Postgresql => {
                known_collations_of(&self.paths, &self.instance).map_err(|error| error.to_string())
            }
            _ => Ok(std::collections::HashSet::new()),
        }
    }
}

impl ImportSteps for ImportJob {
    fn check_space(&mut self) -> Result<(), String> {
        let file_bytes = std::fs::metadata(&self.path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        check_space_for(
            &self.paths,
            &self.instance.name,
            self.database_bytes,
            file_bytes,
        )
    }

    fn check_file(&mut self, strict: bool) -> Result<(), StepFailure> {
        self.progress(CHECKING_FILE_STEP, 0, None);
        match check_dump(&self.path, self.instance.engine, strict, &self.cancel) {
            Ok(()) => Ok(()),
            Err(CheckFailure::Cancelled) => Err(StepFailure::Cancelled),
            Err(CheckFailure::Refused(message)) => Err(StepFailure::Failed(message)),
        }
    }

    fn back_up(&mut self) -> Result<String, StepFailure> {
        self.progress("Backing up first", 0, None);
        let reason = if self.restore {
            BackupReason::BeforeRestore
        } else {
            BackupReason::BeforeImport
        };
        let path = make_backup(
            &self.paths,
            &self.instance,
            &self.database,
            &BackupTask {
                id: self.id,
                cancel: &self.cancel,
                events: &self.events,
                compress_step: "Compressing the backup",
                tools: &self.tools,
                reason,
                spare: Some(&self.path),
            },
        )?;
        let _ = self.events.send(Event::BackupMade {
            instance: self.instance.name.clone(),
        });
        Ok(path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default())
    }

    fn prepare(&mut self) -> Result<Prepared, StepFailure> {
        let kind = match self.format {
            ImportFormat::Sql(kind) => kind,
            ImportFormat::Mongodb(_) => {
                // mongorestore reads the file itself, a zipped folder too.
                ensure_database_tools(
                    &self.paths,
                    &self.tools,
                    self.id,
                    &self.cancel,
                    &self.events,
                )?;
                let total = std::fs::metadata(&self.path)
                    .map(|metadata| metadata.len())
                    .ok();
                return Ok(Prepared {
                    file: self.path.clone(),
                    gzip: false,
                    total,
                    known_collations: std::collections::HashSet::new(),
                    format: self.format,
                    _unpacked: None,
                });
            }
        };
        let known_collations = self.collations().map_err(StepFailure::Failed)?;
        let (file, gzip, unpacked) = match kind {
            SourceKind::Sql => (self.path.clone(), false, None),
            SourceKind::Gzip => (self.path.clone(), true, None),
            SourceKind::Zip => {
                let target = TempFile::new(
                    self.paths
                        .run()
                        .join(format!("{}-import-{}.sql", self.instance.name, self.id)),
                );
                let events = self.events.clone();
                let id = self.id;
                let result = unzip_single_sql(
                    &self.path,
                    target.path(),
                    &self.cancel,
                    &mut |done, total| {
                        let _ = events.send(Event::TaskProgress {
                            id,
                            step: "Unpacking".to_owned(),
                            done,
                            total: Some(total),
                        });
                    },
                );
                if let Err(message) = result {
                    if self.cancel.load(Ordering::SeqCst) {
                        return Err(StepFailure::Cancelled);
                    }
                    return Err(StepFailure::Failed(message));
                }
                (target.path().to_path_buf(), false, Some(target))
            }
        };
        let total = std::fs::metadata(&file).map(|metadata| metadata.len()).ok();
        Ok(Prepared {
            file,
            gzip,
            total,
            known_collations,
            format: self.format,
            _unpacked: unpacked,
        })
    }

    fn trial(&mut self, prepared: &Prepared) -> Result<(), StepFailure> {
        let engine = self.instance.engine;
        let check = check_database_name(&self.database, engine);
        self.progress(TRIAL_STEP, 0, prepared.total);
        let failed = |error: String| StepFailure::Failed(error);
        let existing = list_databases(&self.paths, &self.instance)
            .map_err(|error| failed(error.to_string()))?;
        if existing.iter().any(|known| known.name == check) {
            return Err(failed(format!(
                "{check} exists already, perhaps left from an earlier check. Drop it on the Databases page (or with `pendevo db drop {check} --yes`), then try again."
            )));
        }
        let create = match engine {
            Engine::Mongodb => None,
            Engine::Postgresql => Some(postgres::create_database(&check).map_err(|error| error.0)),
            _ => Some(
                database_defaults(&self.paths, &self.instance, &self.database)
                    .map_err(|error| error.to_string())
                    .and_then(|(charset, collation)| {
                        admin::create_database(&check, &charset, &collation)
                            .map_err(|error| error.0)
                    }),
            ),
        };
        if let Some(create) = create {
            let statement = create.map_err(failed)?;
            run_sql(&self.paths, &self.instance, &statement)
                .map_err(|error| failed(error.to_string()))?;
        }
        let cancel = Arc::clone(&self.cancel);
        let loaded = self.load(&check, prepared, false, &cancel, TRIAL_STEP);
        let dropped = drop_statement(engine, &check)
            .map_err(|error| error.0)
            .and_then(|statement| {
                run_sql(&self.paths, &self.instance, &statement).map_err(|error| error.to_string())
            });
        if let Err(error) = dropped {
            tracing::warn!("Cannot drop the trial database {check}: {error}");
        }
        match loaded {
            Ok(_) => Ok(()),
            Err(_) if self.cancel.load(Ordering::SeqCst) => Err(StepFailure::Cancelled),
            Err(message) => Err(failed(format!(
                "Loading the file into the temporary database {check} stopped: {message}"
            ))),
        }
    }

    fn emptying_statements(&mut self) -> Result<Vec<String>, String> {
        self.emptying(true)
    }

    fn empty(&mut self, statements: &[String]) -> Result<(), String> {
        self.progress(DROPPING_STEP, 0, None);
        run_sql(&self.paths, &self.instance, &statements.join("\n"))
            .map(|_| ())
            .map_err(|error| explain_drop_error(&self.database, &error.to_string()))
    }

    fn feed(&mut self, prepared: &Prepared) -> Result<String, String> {
        let database = self.database.clone();
        let cancel = Arc::clone(&self.cancel);
        self.load(&database, prepared, true, &cancel, "Importing")
    }

    fn put_back(&mut self, backup: &str) -> Result<(), String> {
        let path = self
            .paths
            .instance_backups(&self.instance.name)
            .join(backup);
        tracing::info!(
            "Putting the backup {} back into {} after a failed load",
            path.display(),
            self.database
        );
        self.progress(PUTTING_BACK_STEP, 0, None);
        let statements = self.emptying(false)?;
        run_sql(&self.paths, &self.instance, &statements.join("\n"))
            .map_err(|error| explain_drop_error(&self.database, &error.to_string()))?;
        let format = match self.format {
            ImportFormat::Mongodb(_) => ImportFormat::Mongodb(DumpKind::Archive { gzip: true }),
            ImportFormat::Sql(_) => ImportFormat::Sql(SourceKind::Gzip),
        };
        let prepared = Prepared {
            total: std::fs::metadata(&path).map(|metadata| metadata.len()).ok(),
            file: path,
            gzip: true,
            known_collations: self.collations()?,
            format,
            _unpacked: None,
        };
        // The put back cannot be cancelled: it runs with a flag of its own.
        let never = Arc::new(AtomicBool::new(false));
        let database = self.database.clone();
        self.load(&database, &prepared, true, &never, PUTTING_BACK_STEP)
            .map(|_| ())
    }
}

impl ImportJob {
    /// Returns the users whose access lists the target database by name.
    fn users_of_database(&self) -> Vec<String> {
        let mut names = Vec::new();
        for user in &self.instance.users {
            if let Access::Databases(list) = &user.access
                && list.contains(&self.database)
            {
                names.push(user.name.clone());
            }
        }
        names
    }

    /// Returns the statements that empty the database.
    ///
    /// * `check_in_use` - refuse a MySQL or MariaDB database another connection uses (not
    ///   when the backup is put back, which must go on).
    fn emptying(&self, check_in_use: bool) -> Result<Vec<String>, String> {
        if self.instance.engine == Engine::Mongodb {
            return mongodb::clear_database_script(&self.database)
                .map(|script| vec![script])
                .map_err(|error| error.0);
        }
        if self.instance.engine == Engine::Postgresql {
            let users = self.users_of_database();
            let names: Vec<&str> = users.iter().map(String::as_str).collect();
            postgres::recreate_database(&self.database, &names).map_err(|error| error.0)
        } else {
            // Nothing is dropped while another connection uses the database; see
            // [`refuse_if_in_use`].
            if check_in_use
                && let Ok(connections) = run_sql(&self.paths, &self.instance, PROCESS_LIST)
            {
                refuse_if_in_use(&self.database, &connections)?;
            }
            let (charset, collation) =
                database_defaults(&self.paths, &self.instance, &self.database)
                    .map_err(|error| error.to_string())?;
            mysql_emptying_statements(&self.database, &charset, &collation)
        }
    }

    /// Streams a source into a database: the import's database, or the trial load's
    /// temporary one.
    ///
    /// * `database` - the database to load into.
    /// * `prepared` - the source.
    /// * `as_owner` - PostgreSQL: run as the database's user, who then owns the tables
    ///   (`false` for the temporary database, loaded as `postgres`).
    /// * `cancel` - stops the load when `true`.
    /// * `step` - the step shown while it runs.
    ///
    /// Returns the success message.
    fn load(
        &self,
        database: &str,
        prepared: &Prepared,
        as_owner: bool,
        cancel: &Arc<AtomicBool>,
        step: &str,
    ) -> Result<String, String> {
        let total = prepared.total;
        self.progress(step, 0, total);
        if let ImportFormat::Mongodb(kind) = prepared.format {
            return self
                .import_mongodb(database, prepared.file.clone(), kind, cancel, step)
                .map_err(|error| error.to_string());
        }
        if self.instance.engine == Engine::Postgresql {
            let owner = if as_owner {
                self.users_of_database().into_iter().next()
            } else {
                None
            };
            return self
                .import_postgres(database, prepared, owner, cancel, step)
                .map_err(|error| error.to_string());
        }
        let changes_events = self.events.clone();
        let progress_events = self.events.clone();
        let id = self.id;
        let progress_step = step.to_owned();
        let input = ImportInput {
            file: prepared.file.clone(),
            gzip: prepared.gzip,
            known_collations: prepared.known_collations.clone(),
            read_bytes: Arc::new(AtomicU64::new(0)),
            on_changes: Box::new(move |changes| {
                let _ = changes_events.send(Event::ImportChanges { id, changes });
            }),
            on_progress: Box::new(move |done| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: progress_step.clone(),
                    done,
                    total,
                });
            }),
        };
        let changes = import_sql(&self.paths, &self.instance, database, input, cancel)
            .map_err(|error| error.to_string())?;
        let mut text = format!("Imported into {database}.");
        if !changes.is_empty() {
            text.push_str(&format!(" Collations changed: {}.", changes.join(", ")));
        }
        Ok(text)
    }

    /// Restores a `mongodump` archive or zipped folder into a MongoDB database with
    /// `mongorestore`. The collections were dropped before, when asked.
    ///
    /// * `database` - the database to load into.
    /// * `file` - the dump.
    /// * `kind` - what kind of dump it is.
    /// * `cancel` - stops the load when `true`.
    /// * `step` - the step shown while it runs.
    ///
    /// Returns the success message.
    fn import_mongodb(
        &self,
        database: &str,
        file: PathBuf,
        kind: DumpKind,
        cancel: &Arc<AtomicBool>,
        step: &str,
    ) -> Result<String, RunError> {
        let total = std::fs::metadata(&file).map(|metadata| metadata.len()).ok();
        let progress_events = self.events.clone();
        let id = self.id;
        let progress_step = step.to_owned();
        let input = crate::runtime::mongodb::ImportInput {
            file,
            kind,
            drop_first: false,
            read_bytes: Arc::new(AtomicU64::new(0)),
            on_progress: Box::new(move |done| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: progress_step.clone(),
                    done,
                    total,
                });
            }),
        };
        crate::runtime::mongodb::import_dump(&self.paths, &self.instance, database, input, cancel)?;
        Ok(format!("Imported into {database}."))
    }

    /// Streams a dump into a PostgreSQL database, as `owner` when one is given, so that user
    /// owns the tables it creates.
    ///
    /// * `database` - the database to load into.
    /// * `prepared` - the `.sql` or `.sql.gz` file.
    /// * `owner` - the user to run as, or `None` for `postgres`.
    /// * `cancel` - stops the load when `true`.
    /// * `step` - the step shown while it runs.
    ///
    /// Returns the success message.
    fn import_postgres(
        &self,
        database: &str,
        prepared: &Prepared,
        owner: Option<String>,
        cancel: &Arc<AtomicBool>,
        step: &str,
    ) -> Result<String, RunError> {
        let total = prepared.total;
        let progress_events = self.events.clone();
        let id = self.id;
        let progress_step = step.to_owned();
        let input = crate::runtime::postgres::ImportInput {
            file: prepared.file.clone(),
            gzip: prepared.gzip,
            owner: owner.clone(),
            read_bytes: Arc::new(AtomicU64::new(0)),
            on_progress: Box::new(move |done| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: progress_step.clone(),
                    done,
                    total,
                });
            }),
        };
        let skipped = crate::runtime::postgres::import_sql(
            &self.paths,
            &self.instance,
            database,
            input,
            cancel,
        )?;
        let mut text = format!("Imported into {database}.");
        if let Some(owner) = owner {
            text.push_str(&format!(" {owner} owns the imported tables."));
        }
        if skipped > 0 {
            text.push_str(&format!(
                " Skipped {skipped} line(s) that switch databases or set owners and grants."
            ));
        }
        Ok(text)
    }
}

/// Runs SQL through the instance's own client: `mysql` or `psql`; on MongoDB the text is a
/// `mongosh` script.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance with databases.
/// * `sql` - the statements.
///
/// Returns the client's output.
fn run_sql(paths: &Paths, instance: &Instance, sql: &str) -> Result<String, RunError> {
    run_statements(paths, instance, sql, None)
}

/// Runs SQL, or a `mongosh` script on MongoDB, that may need a new password.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance with databases.
/// * `text` - the statements or the script.
/// * `new_password` - MongoDB: the password the script reads from
///   [`NEW_PASSWORD_VARIABLE`]; the SQL engines carry it in their statements.
///
/// Returns the client's output.
fn run_statements(
    paths: &Paths,
    instance: &Instance,
    text: &str,
    new_password: Option<&str>,
) -> Result<String, RunError> {
    match instance.engine {
        Engine::Postgresql => crate::runtime::postgres::run_sql(paths, instance, text),
        Engine::Mongodb => {
            let mut secrets = Vec::new();
            if let Some(password) = new_password {
                secrets.push((NEW_PASSWORD_VARIABLE, password));
            }
            crate::runtime::mongodb::run_script(paths, instance, text, &secrets)
        }
        _ => mysql::run_sql(paths, instance, text),
    }
}

/// Returns the password a MongoDB job hands to its script; `None` for the SQL engines.
///
/// * `instance` - the instance.
/// * `password` - the new password.
fn mongodb_password(instance: &Instance, password: &str) -> Option<JobPassword> {
    (instance.engine == Engine::Mongodb).then(|| JobPassword(password.to_owned()))
}

/// Lists the databases of a running instance with their sizes.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance with databases.
fn list_databases(paths: &Paths, instance: &Instance) -> Result<Vec<DatabaseSize>, RunError> {
    match instance.engine {
        Engine::Postgresql => crate::runtime::postgres::list_databases(paths, instance),
        Engine::Mongodb => crate::runtime::mongodb::list_databases(paths, instance),
        _ => mysql::list_databases(paths, instance),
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
struct BackupTask<'a> {
    id: u64,
    cancel: &'a Arc<AtomicBool>,
    events: &'a Sender<Event>,
    /// The step text while the dump is compressed (SQL engines).
    compress_step: &'a str,
    /// Where MongoDB Database Tools come from when they are missing.
    tools: &'a ToolsSource,
    /// Why the backup is made; it goes into the file name. A safety backup (before a drop,
    /// an import or a restore) is read back whole once made, and older ones are pruned.
    reason: BackupReason,
    /// A file pruning must keep: the backup a restore loads.
    spare: Option<&'a Path>,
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
fn make_backup(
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
fn ensure_database_tools(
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

/// Lists the connections of a MySQL or MariaDB server: Id, User, Host, db, Command, Time,
/// State, Info (MariaDB adds Progress), one tab-separated row each.
const PROCESS_LIST: &str = "SHOW PROCESSLIST;";

/// Counts the connections whose current database is `database`.
///
/// * `process_list` - the output of [`PROCESS_LIST`] (no column names).
/// * `database` - the database.
fn connections_using(process_list: &str, database: &str) -> usize {
    process_list
        .lines()
        .filter(|line| line.split('\t').nth(3) == Some(database))
        .count()
}

/// Refuses to empty or drop a MySQL or MariaDB database that another connection uses (a
/// running project). The time limit on the drop's lock wait stays as the last guard.
///
/// * `database` - the database.
/// * `process_list` - the output of [`PROCESS_LIST`].
///
/// Returns the message when it is in use.
fn refuse_if_in_use(database: &str, process_list: &str) -> Result<(), String> {
    if connections_using(process_list, database) > 0 {
        return Err(format!(
            "A project is using {database}; stop it and try again."
        ));
    }
    Ok(())
}

/// How long a MySQL or MariaDB drop waits for the table locks of a running project.
const DROP_LOCK_WAIT_SECONDS: u32 = 30;

/// Builds the SQL that drops a database. PostgreSQL closes the connections to it itself
/// (WITH (FORCE)); MySQL and MariaDB would wait for a running project's table locks, so their
/// wait is limited to [`DROP_LOCK_WAIT_SECONDS`].
///
/// * `engine` - the instance's engine.
/// * `database` - the database.
///
/// Returns the SQL.
fn drop_statement(engine: Engine, database: &str) -> Result<String, admin::InvalidInput> {
    if engine == Engine::Postgresql {
        return postgres::drop_database(database);
    }
    if engine == Engine::Mongodb {
        return mongodb::drop_database_script(database);
    }
    let statement = admin::drop_database(database)?;
    Ok(format!(
        "{}\n{statement}",
        admin::limit_lock_wait(DROP_LOCK_WAIT_SECONDS)
    ))
}

/// Builds the statements that empty a MySQL or MariaDB database before an import, with the
/// wait for table locks limited to [`DROP_LOCK_WAIT_SECONDS`].
///
/// * `database` - the database.
/// * `charset` - its character set.
/// * `collation` - its collation.
///
/// Returns the statements in order.
fn mysql_emptying_statements(
    database: &str,
    charset: &str,
    collation: &str,
) -> Result<Vec<String>, String> {
    let mut statements = vec![admin::limit_lock_wait(DROP_LOCK_WAIT_SECONDS)];
    statements
        .extend(admin::recreate_database(database, charset, collation).map_err(|error| error.0)?);
    Ok(statements)
}

/// Turns the error of a drop into the message shown: a lock wait that timed out means a
/// project is using the database.
///
/// * `database` - the database.
/// * `error` - the client's error.
///
/// Returns the message.
fn explain_drop_error(database: &str, error: &str) -> String {
    if error.contains("Lock wait timeout exceeded") {
        format!("A project is using {database}; stop it and try again.")
    } else {
        error.to_owned()
    }
}

/// Turns the error of an SQL job into the message shown: a PostgreSQL statement that gave up
/// waiting for a lock means a running project holds it.
///
/// * `error` - the client's error.
///
/// Returns the message.
fn explain_admin_error(error: &str) -> String {
    if error.contains(postgres::LOCK_TIMEOUT_ERROR) {
        format!(
            "A running project holds a lock this change needs, and PostgreSQL gave up after {} seconds. Stop the project and try again.",
            postgres::LOCK_WAIT_SECONDS
        )
    } else {
        error.to_owned()
    }
}

/// Applies one change to the saved instance.
///
/// * `instance` - the instance.
/// * `change` - what changed.
fn apply_change(instance: &mut Instance, change: UserChange) {
    match change {
        UserChange::Add(user) => {
            instance.users.retain(|known| known.name != user.name);
            instance.users.push(user);
        }
        UserChange::Access { user, access } => {
            for known in &mut instance.users {
                if known.name == user {
                    known.access = access.clone();
                }
            }
        }
        UserChange::Password { user, password } => {
            for known in &mut instance.users {
                if known.name == user {
                    known.password = password.clone();
                }
            }
        }
        UserChange::Remove(user) => instance.users.retain(|known| known.name != user),
        UserChange::Root(password) => instance.root_password = password,
        UserChange::ForgetDatabase(database) => {
            for known in &mut instance.users {
                if let Access::Databases(list) = &mut known.access {
                    list.retain(|name| name != &database);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::databases::instance::Engine;
    use crate::ports::Port;

    /// An import that is refused at once, or that ends, is kept after its task leaves the
    /// snapshot, so Import into a database still reads how it ended.
    #[test]
    fn ended_imports_are_kept_for_the_dialog() {
        let root =
            std::env::temp_dir().join(format!("pendevo-ended-imports-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        core.import_database(
            "nowhere",
            "shop",
            ImportSource::File(root.join("dump.sql")),
            true,
            true,
            true,
        );
        let (id, _) = core.add_task(
            TaskKind::Import {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
                file: "dump.sql".to_owned(),
                collation_changes: Vec::new(),
            },
            "Starting",
        );
        core.on_task_finished(id, TaskState::Cancelled);
        core.tasks.clear();
        assert_eq!(core.ended_imports.len(), 2);
        assert!(matches!(
            &core.ended_imports[0].state,
            TaskState::Failed { message } if message.contains("nowhere")
        ));
        assert_eq!(core.ended_imports[1].state, TaskState::Cancelled);
        assert!(core.ended_creates.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A PostgreSQL user is not changed while a backup of the instance runs, and the notice
    /// names the backup; a MySQL user is.
    #[test]
    fn postgres_user_changes_wait_for_a_backup_of_the_instance() {
        let root =
            std::env::temp_dir().join(format!("pendevo-user-refused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut instance = Instance {
            pinned_build: None,
            name: "pg-18".to_owned(),
            engine: Engine::Postgresql,
            version: "18.1".to_owned(),
            port: Port(5432),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        assert!(!core.refuses_user_change(&instance, "User shop"));
        let (id, _) = core.add_task(
            TaskKind::Backup {
                instance: "pg-18".to_owned(),
                database: "shop".to_owned(),
            },
            "Backing up",
        );
        assert!(core.refuses_user_change(&instance, "User shop"));
        let said = core
            .notices
            .iter()
            .any(|notice| notice.text.contains("while the backup of shop runs"));
        assert!(said);
        instance.engine = Engine::Mysql;
        assert!(!core.refuses_user_change(&instance, "User shop"));
        core.finish_task_quietly(id, TaskState::Done);
        instance.engine = Engine::Postgresql;
        assert!(!core.refuses_user_change(&instance, "User shop"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A PostgreSQL user's deletion that fails in its second database saves what the first
    /// step did: the user stays, without the database whose rights are gone.
    #[test]
    fn a_user_deletion_that_fails_part_way_saves_what_was_done() {
        let stepwise = StepwiseDelete {
            user: "shop".to_owned(),
            access: Access::Databases(vec!["shop_db".to_owned(), "blog_db".to_owned()]),
            databases: vec!["shop_db".to_owned(), "blog_db".to_owned()],
        };
        let (message, changes) = stepwise.failed_at(0, "lock timeout");
        assert!(changes.is_empty());
        assert!(message.contains("lock timeout"), "{message}");

        let (message, changes) = stepwise.failed_at(1, "lock timeout");
        assert!(message.contains("stopped in blog_db"), "{message}");
        assert!(message.contains("shop_db"), "{message}");
        let mut instance = Instance {
            pinned_build: None,
            name: "pg-18".to_owned(),
            engine: Engine::Postgresql,
            version: "18.1".to_owned(),
            port: Port(5432),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: vec![DbUser {
                name: "shop".to_owned(),
                password: Secret::protect("x").unwrap(),
                access: stepwise.access.clone(),
            }],
            config: Default::default(),
        };
        for change in changes {
            apply_change(&mut instance, change);
        }
        assert_eq!(instance.users.len(), 1);
        assert_eq!(
            instance.users[0].access,
            Access::Databases(vec!["blog_db".to_owned()])
        );

        // The last step (the role) failed: every database was handed over.
        let (_, changes) = stepwise.failed_at(2, "error");
        for change in changes {
            apply_change(&mut instance, change);
        }
        assert_eq!(instance.users[0].access, Access::Databases(Vec::new()));
    }

    /// SQL jobs on one instance run one after the other (two Root password changes end in
    /// the order they were asked for), and the closing waits for every job before it stops
    /// the services, so a password change is never lost.
    #[test]
    fn sql_jobs_on_one_instance_run_in_turn_and_the_closing_waits_for_them() {
        let root = std::env::temp_dir().join(format!("pendevo-admin-jobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let instance = Instance {
            pinned_build: None,
            name: "mysql-8.4".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.7".to_owned(),
            port: Port(3306),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        let job = |text: &str| AdminOutcome {
            instance: "mysql-8.4".to_owned(),
            result: Err(text.to_owned()),
            changes: Vec::new(),
            job: true,
            created: None,
            listed: false,
        };
        core.run_admin(
            instance.clone(),
            vec!["SELECT 1".to_owned()],
            "first".to_owned(),
            Vec::new(),
        );
        core.run_admin(
            instance,
            vec!["SELECT 2".to_owned()],
            "second".to_owned(),
            Vec::new(),
        );
        assert_eq!(core.admin_running, vec![("mysql-8.4".to_owned(), None)]);
        assert_eq!(core.admin_waiting.len(), 1, "the second job waits");

        core.stop_all_for_exit();
        assert!(core.closing_waits_for_tasks);

        // The first job ends: the second one runs and the closing still waits.
        core.on_admin_done(job("first"));
        assert!(core.admin_waiting.is_empty());
        assert_eq!(core.admin_running.len(), 1);
        core.continue_closing();
        assert!(core.closing_waits_for_tasks);

        // A drop task's report does not end a job.
        core.on_admin_done(AdminOutcome {
            job: false,
            created: None,
            listed: false,
            ..job("drop")
        });
        assert_eq!(core.admin_running.len(), 1);

        core.on_admin_done(job("second"));
        core.continue_closing();
        assert!(!core.closing_waits_for_tasks, "the services stop now");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn user(name: &str, access: Access) -> DbUser {
        DbUser {
            name: name.to_owned(),
            password: Secret::protect("secret").unwrap(),
            access,
        }
    }

    fn instance() -> Instance {
        Instance {
            pinned_build: None,
            name: "mysql-84".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.3".to_owned(),
            port: Port(3307),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            config: Default::default(),
            users: vec![
                user(
                    "shop",
                    Access::Databases(vec!["shop".to_owned(), "blog".to_owned()]),
                ),
                user("admin", Access::All),
            ],
        }
    }

    /// Stands in for the server and the disk in an import, and records the steps it ran.
    struct FakeSteps {
        cancel: Arc<AtomicBool>,
        /// The step during which the user clicks Cancel.
        cancel_during: Option<&'static str>,
        /// The steps that fail.
        failing: Vec<&'static str>,
        ran: Vec<&'static str>,
    }

    impl FakeSteps {
        fn new(cancel_during: Option<&'static str>) -> FakeSteps {
            FakeSteps {
                cancel: Arc::new(AtomicBool::new(false)),
                cancel_during,
                failing: Vec::new(),
                ran: Vec::new(),
            }
        }

        fn failing(failing: &[&'static str]) -> FakeSteps {
            let mut steps = FakeSteps::new(None);
            steps.failing = failing.to_vec();
            steps
        }

        fn step(&mut self, name: &'static str) -> Result<(), String> {
            self.ran.push(name);
            if self.cancel_during == Some(name) {
                self.cancel.store(true, Ordering::SeqCst);
            }
            if self.failing.contains(&name) {
                return Err(format!("{name} broke."));
            }
            Ok(())
        }
    }

    impl ImportSteps for FakeSteps {
        fn check_space(&mut self) -> Result<(), String> {
            self.step("check space")
        }

        fn check_file(&mut self, _strict: bool) -> Result<(), StepFailure> {
            self.step("check file").map_err(StepFailure::Failed)
        }

        fn back_up(&mut self) -> Result<String, StepFailure> {
            // A Cancel after the compression's last check still ends in a finished backup.
            self.step("back up").map_err(StepFailure::Failed)?;
            Ok("shop-2026-12-03-0905.sql.gz".to_owned())
        }

        fn prepare(&mut self) -> Result<Prepared, StepFailure> {
            self.step("prepare").map_err(StepFailure::Failed)?;
            Ok(Prepared {
                file: PathBuf::from("dump.sql"),
                gzip: false,
                total: Some(10),
                known_collations: Default::default(),
                format: ImportFormat::Sql(SourceKind::Sql),
                _unpacked: None,
            })
        }

        fn trial(&mut self, _prepared: &Prepared) -> Result<(), StepFailure> {
            self.step("trial load").map_err(StepFailure::Failed)
        }

        fn emptying_statements(&mut self) -> Result<Vec<String>, String> {
            self.step("read defaults")?;
            Ok(vec!["DROP DATABASE shop;".to_owned()])
        }

        fn empty(&mut self, _statements: &[String]) -> Result<(), String> {
            self.step("drop all tables")
        }

        fn feed(&mut self, _prepared: &Prepared) -> Result<String, String> {
            self.step("feed")?;
            if self.cancel.load(Ordering::SeqCst) {
                return Err("stopped".to_owned());
            }
            Ok("Imported into shop.".to_owned())
        }

        fn put_back(&mut self, _backup: &str) -> Result<(), String> {
            self.step("put back")
        }
    }

    /// The plan of an import that backs up and drops all tables, with a trial load.
    fn guarded_plan() -> ImportPlan {
        ImportPlan {
            backup_first: true,
            drop_tables: true,
            restore: false,
            trial_load: true,
        }
    }

    fn import_with_cancel(
        cancel_during: Option<&'static str>,
    ) -> (Vec<&'static str>, Result<ImportDone, ImportFailure>) {
        let mut steps = FakeSteps::new(cancel_during);
        let cancel = Arc::clone(&steps.cancel);
        let result = run_import(&mut steps, &cancel, guarded_plan());
        (steps.ran, result)
    }

    fn import_failing(
        failing: &[&'static str],
        plan: ImportPlan,
    ) -> (Vec<&'static str>, Result<ImportDone, ImportFailure>) {
        let mut steps = FakeSteps::failing(failing);
        let cancel = Arc::clone(&steps.cancel);
        let result = run_import(&mut steps, &cancel, plan);
        (steps.ran, result)
    }

    fn failure_message(result: Result<ImportDone, ImportFailure>) -> String {
        match result {
            Err(ImportFailure::Failed { message, .. }) => message,
            other => panic!("not failed: {other:?}"),
        }
    }

    #[test]
    fn an_import_runs_every_step_in_order() {
        let (ran, result) = import_with_cancel(None);
        assert_eq!(
            ran,
            [
                "check space",
                "check file",
                "back up",
                "prepare",
                "trial load",
                "read defaults",
                "drop all tables",
                "feed"
            ]
        );
        assert_eq!(
            result,
            Ok(ImportDone {
                text: "Imported into shop.".to_owned(),
                backup: Some("shop-2026-12-03-0905.sql.gz".to_owned()),
            })
        );
        let (_, notice) = import_outcome("shop", result);
        assert_eq!(
            notice.unwrap().1,
            "Imported into shop. Backup made first: shop-2026-12-03-0905.sql.gz; restoring it undoes the import."
        );
    }

    /// A plain import (no drop, not a restore) skips the safety layers, and `--quick` skips
    /// the trial load.
    #[test]
    fn a_plain_import_and_a_quick_restore_skip_their_layers() {
        let plain = ImportPlan {
            backup_first: false,
            drop_tables: false,
            restore: false,
            trial_load: true,
        };
        let (ran, _) = import_failing(&[], plain);
        assert_eq!(ran, ["prepare", "feed"]);
        let quick = ImportPlan {
            backup_first: true,
            drop_tables: true,
            restore: true,
            trial_load: false,
        };
        let (ran, _) = import_failing(&[], quick);
        assert!(!ran.contains(&"trial load"), "{ran:?}");
        assert!(ran.contains(&"check file"), "{ran:?}");
    }

    /// A file that fails its check, no room on the disk, a backup that does not read back, or
    /// a failed trial load stop the import before the database is touched.
    #[test]
    fn a_failed_check_leaves_the_database_untouched() {
        for failing in ["check space", "check file", "back up", "trial load"] {
            let (ran, result) = import_failing(&[failing], guarded_plan());
            assert!(!ran.contains(&"drop all tables"), "{failing}: {ran:?}");
            assert!(!ran.contains(&"feed"), "{failing}: {ran:?}");
            assert!(!ran.contains(&"put back"), "{failing}: {ran:?}");
            let message = failure_message(result);
            assert!(
                message.to_lowercase().contains("nothing was"),
                "{failing}: {message}"
            );
        }
    }

    /// A load that fails after the tables were dropped puts the backup made first back, and
    /// says so; when the put back fails too, the message says that instead.
    #[test]
    fn a_failing_load_rolls_back() {
        let (ran, result) = import_failing(&["feed"], guarded_plan());
        assert_eq!(ran[ran.len() - 2..], ["feed", "put back"]);
        let (state, _) = import_outcome("shop", result);
        let TaskState::Failed { message } = state else {
            panic!("not failed: {state:?}");
        };
        assert_eq!(
            message,
            "feed broke. PenDevo put the backup made first back, so the database is as it was before. Backup made first: shop-2026-12-03-0905.sql.gz."
        );
        let (_, result) = import_failing(&["drop all tables"], guarded_plan());
        assert!(failure_message(result).contains("put the backup made first back"));
        let (_, result) = import_failing(&["feed", "put back"], guarded_plan());
        let message = failure_message(result);
        assert!(
            message.contains("Putting the backup made first back failed too: put back broke."),
            "{message}"
        );
        // Without a backup there is nothing to put back.
        let mut no_backup = guarded_plan();
        no_backup.backup_first = false;
        let (ran, _) = import_failing(&["feed"], no_backup);
        assert!(!ran.contains(&"put back"), "{ran:?}");
    }

    #[test]
    fn a_cancel_before_the_drop_never_drops_the_tables() {
        for step in ["back up", "prepare", "trial load", "read defaults"] {
            let (ran, result) = import_with_cancel(Some(step));
            assert!(!ran.contains(&"drop all tables"), "{step}: {ran:?}");
            assert!(!ran.contains(&"feed"), "{step}: {ran:?}");
            assert_eq!(
                result,
                Err(ImportFailure::Cancelled {
                    backup: Some("shop-2026-12-03-0905.sql.gz".to_owned()),
                    changed: false,
                }),
                "{step}"
            );
        }
    }

    #[test]
    fn a_cancel_after_the_drop_stops_the_feed_and_says_the_database_changed() {
        let (ran, result) = import_with_cancel(Some("drop all tables"));
        assert!(!ran.contains(&"feed"), "{ran:?}");
        assert!(matches!(
            result,
            Err(ImportFailure::Cancelled { changed: true, .. })
        ));
        let (ran, result) = import_with_cancel(Some("feed"));
        assert!(!ran.contains(&"put back"), "{ran:?}");
        assert!(matches!(
            result,
            Err(ImportFailure::Cancelled { changed: true, .. })
        ));
    }

    #[test]
    fn a_cancel_before_any_change_says_the_database_was_not_changed() {
        let (state, notice) = import_outcome(
            "shop",
            Err(ImportFailure::Cancelled {
                backup: None,
                changed: false,
            }),
        );
        assert_eq!(state, TaskState::Cancelled);
        let (_, text) = notice.unwrap();
        assert_eq!(
            text,
            "Import into shop cancelled; the database was not changed."
        );
        let (_, notice) = import_outcome(
            "shop",
            Err(ImportFailure::Cancelled {
                backup: None,
                changed: true,
            }),
        );
        assert!(notice.unwrap().1.contains("may be half imported"));
    }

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

    #[test]
    fn a_mysql_drop_waits_at_most_30_seconds_for_table_locks() {
        let drop = drop_statement(Engine::Mysql, "shop").unwrap();
        assert_eq!(
            drop,
            "SET SESSION lock_wait_timeout = 30;\nDROP DATABASE `shop`;"
        );
        let emptying = mysql_emptying_statements("shop", "utf8mb4", "utf8mb4_unicode_ci").unwrap();
        assert_eq!(emptying[0], "SET SESSION lock_wait_timeout = 30;");
        assert!(emptying[1].starts_with("DROP DATABASE"), "{emptying:?}");
        let postgres = drop_statement(Engine::Postgresql, "shop").unwrap();
        assert!(!postgres.contains("lock_wait_timeout"), "{postgres}");
        assert_eq!(
            explain_drop_error("shop", "ERROR 1205: Lock wait timeout exceeded"),
            "A project is using shop; stop it and try again."
        );
        assert_eq!(explain_drop_error("shop", "other"), "other");
    }

    /// A Drop is refused with an error naming the task while a backup or an import of the
    /// same database runs; another database can still be dropped past that check.
    #[test]
    fn a_drop_is_refused_while_a_backup_or_import_of_it_runs() {
        let root = std::env::temp_dir().join(format!("pendevo-drop-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let (backup, _) = core.add_task(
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
        let last_error = |core: &Core| {
            core.notices
                .iter()
                .rev()
                .find(|notice| notice.level == NoticeLevel::Error)
                .map(|notice| notice.text.clone())
                .unwrap_or_default()
        };
        core.drop_database("mysql-8.4", "shop");
        assert!(
            last_error(&core).starts_with("shop cannot be dropped while the backup of shop runs."),
            "{}",
            last_error(&core)
        );
        core.drop_database("mysql-8.4", "blog");
        assert!(
            last_error(&core)
                .starts_with("blog cannot be dropped while the import into blog runs."),
            "{}",
            last_error(&core)
        );
        core.finish_task_quietly(backup, TaskState::Done);
        assert_eq!(core.running_database_task("mysql-8.4", Some("shop")), None);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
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
        let entry = super::super::InstanceEntry::new(instance, &core.paths, core.clock());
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

    /// A PostgreSQL backup or import waits for a user job that runs or waits on the instance,
    /// and the message names the job; a MySQL instance does not wait.
    #[test]
    fn postgres_backups_and_imports_wait_for_a_user_job_of_the_instance() {
        let root = std::env::temp_dir().join(format!("pendevo-user-job-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut instance = instance();
        instance.name = "pg-18".to_owned();
        instance.engine = Engine::Postgresql;
        let entry = super::super::InstanceEntry::new(instance.clone(), &core.paths, core.clock());
        core.instances.push(entry);
        core.admin_running.push(("pg-18".to_owned(), None));
        assert!(
            core.pending_user_job(&instance).is_none(),
            "a password change"
        );

        core.admin_waiting.push_back(AdminJob {
            instance: instance.clone(),
            steps: Vec::new(),
            success: String::new(),
            changes: Vec::new(),
            creates: None,
            stepwise: None,
            user_job: Some("the deletion of user shop".to_owned()),
            new_password: None,
        });
        let refused = core
            .check_import("pg-18", "shop", std::path::Path::new("shop.sql"), false)
            .unwrap_err();
        assert!(
            refused.starts_with(
                "shop cannot be imported into while the deletion of user shop runs on pg-18."
            ),
            "{refused}"
        );
        let tasks_before = core.tasks.len();
        core.start_backup(instance.clone(), "blog", None);
        assert_eq!(core.tasks.len(), tasks_before, "a backup started");
        let said = core.notices.iter().any(|notice| {
            notice.text.starts_with(
                "blog cannot be backed up while the deletion of user shop runs on pg-18.",
            )
        });
        assert!(said);

        // The job runs now instead of waiting: still refused.
        core.admin_waiting.clear();
        core.admin_running = vec![(
            "pg-18".to_owned(),
            Some("the creation of user blog".to_owned()),
        )];
        assert_eq!(
            core.pending_user_job(&instance).as_deref(),
            Some("the creation of user blog")
        );
        instance.engine = Engine::Mysql;
        assert!(core.pending_user_job(&instance).is_none());
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_postgres_lock_timeout_says_a_project_holds_the_lock() {
        let text = explain_admin_error(
            "PostgreSQL pg-18 refused the statement: ERROR:  canceling statement due to lock timeout",
        );
        assert!(text.starts_with("A running project holds a lock"), "{text}");
        assert!(text.contains("30 seconds"), "{text}");
        assert_eq!(explain_admin_error("other"), "other");
    }

    #[test]
    fn a_dropped_database_leaves_every_access_list() {
        let mut instance = instance();
        apply_change(&mut instance, UserChange::ForgetDatabase("shop".to_owned()));
        assert_eq!(
            instance.users[0].access,
            Access::Databases(vec!["blog".to_owned()])
        );
        assert_eq!(instance.users[1].access, Access::All);
    }

    #[test]
    fn users_are_added_changed_and_removed() {
        let mut instance = instance();
        apply_change(&mut instance, UserChange::Add(user("blog", Access::All)));
        assert_eq!(instance.users.len(), 3);
        apply_change(
            &mut instance,
            UserChange::Access {
                user: "blog".to_owned(),
                access: Access::Databases(vec!["blog".to_owned()]),
            },
        );
        assert_eq!(
            instance.users[2].access,
            Access::Databases(vec!["blog".to_owned()])
        );
        apply_change(&mut instance, UserChange::Remove("shop".to_owned()));
        let names: Vec<&str> = instance
            .users
            .iter()
            .map(|known| known.name.as_str())
            .collect();
        assert_eq!(names, ["admin", "blog"]);
        let root = Secret::protect("root-secret").unwrap();
        apply_change(&mut instance, UserChange::Root(Some(root.clone())));
        assert_eq!(instance.root_password, Some(root));
    }

    /// Create database shows its row at once and keeps it through the job's end: the new
    /// database joins the list when the job succeeds and the row goes when it fails; a drop's
    /// row ends with the drop's report or with its task (design updates AL).
    #[test]
    fn creating_and_dropping_rows_last_until_the_job_ends() {
        let root =
            std::env::temp_dir().join(format!("pendevo-pending-rows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut entry = super::super::InstanceEntry::new(instance(), &core.paths, core.clock());
        entry.running_for_test = true;
        entry.databases = vec![DatabaseSize {
            name: "shop".to_owned(),
            size_bytes: 8192,
        }];
        core.instances.push(entry);
        let name = core.instances[0].instance.name.clone();
        // A job that runs keeps the next ones waiting.
        core.admin_running.push((name.clone(), None));

        core.create_database(&name, "blog", "utf8mb4", "utf8mb4_0900_ai_ci", None);
        assert_eq!(core.instances[0].creating, ["blog"]);
        assert_eq!(core.instance_view(0).creating, ["blog"]);
        // A second click while it waits is refused.
        core.create_database(&name, "blog", "utf8mb4", "utf8mb4_0900_ai_ci", None);
        assert_eq!(core.admin_waiting.len(), 1);
        assert_eq!(core.admin_waiting[0].creates.as_deref(), Some("blog"));

        let outcome = |database: &str, result: Result<String, String>| AdminOutcome {
            instance: name.clone(),
            result,
            changes: Vec::new(),
            job: false,
            created: Some(database.to_owned()),
            listed: true,
        };
        core.on_admin_done(outcome("blog", Ok("Created".to_owned())));
        assert!(core.instances[0].creating.is_empty());
        let names: Vec<&str> = core.instances[0]
            .databases
            .iter()
            .map(|database| database.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["blog", "shop"],
            "the new database is listed at once"
        );

        core.instances[0].creating.push("crm".to_owned());
        core.on_admin_done(outcome("crm", Err("refused".to_owned())));
        assert!(core.instances[0].creating.is_empty());
        assert_eq!(
            core.instances[0].databases.len(),
            2,
            "a failed create adds nothing"
        );

        // A drop: its report removes the row and the database.
        core.instances[0].dropping.push(("shop".to_owned(), 41));
        assert_eq!(core.instance_view(0).dropping, ["shop"]);
        core.on_admin_done(AdminOutcome {
            instance: name.clone(),
            result: Ok("Dropped shop.".to_owned()),
            changes: vec![UserChange::ForgetDatabase("shop".to_owned())],
            job: false,
            created: None,
            listed: false,
        });
        assert!(core.instances[0].dropping.is_empty());
        assert!(
            core.instances[0]
                .databases
                .iter()
                .all(|database| database.name != "shop")
        );

        // A drop whose task ends without dropping leaves the database.
        core.instances[0].dropping.push(("blog".to_owned(), 42));
        core.forget_drop(42);
        assert!(core.instances[0].dropping.is_empty());
        assert!(
            core.instances[0]
                .databases
                .iter()
                .any(|database| database.name == "blog")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A MongoDB instance takes mongosh scripts in place of SQL: Create user, Reset password,
    /// Edit access, Delete user and Create database each queue one script, a new password
    /// travels beside the script (hidden in debug output), and Set root password is refused.
    #[test]
    fn mongodb_jobs_are_mongosh_scripts() {
        let root =
            std::env::temp_dir().join(format!("pendevo-mongodb-jobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut mongodb = instance();
        mongodb.name = "mongodb-8.0".to_owned();
        mongodb.engine = Engine::Mongodb;
        mongodb.config.auth = true;
        let mut entry = super::super::InstanceEntry::new(mongodb, &core.paths, core.clock());
        entry.running_for_test = true;
        entry.databases = vec![DatabaseSize {
            name: "shop".to_owned(),
            size_bytes: 8192,
        }];
        core.instances.push(entry);
        // A job that runs keeps the next ones waiting, so they can be read.
        core.admin_running.push(("mongodb-8.0".to_owned(), None));

        core.create_user(
            "mongodb-8.0",
            "blog",
            "a-long-password",
            Access::Databases(vec!["blog".to_owned()]),
        );
        core.reset_password("mongodb-8.0", "shop", "new-password-1");
        core.change_access("mongodb-8.0", "shop", Access::All);
        core.delete_user("mongodb-8.0", "admin");
        core.create_database("mongodb-8.0", "blog", "", "", None);
        let jobs: Vec<&AdminJob> = core.admin_waiting.iter().collect();
        assert_eq!(jobs.len(), 5, "{jobs:?}");
        let script = |job: &AdminJob| job.steps.concat().join("\n");
        assert!(
            script(jobs[0]).contains("createUser"),
            "{}",
            script(jobs[0])
        );
        assert!(script(jobs[0]).contains(NEW_PASSWORD_VARIABLE));
        assert!(!script(jobs[0]).contains("a-long-password"));
        assert_eq!(
            jobs[0]
                .new_password
                .as_ref()
                .map(|password| password.0.as_str()),
            Some("a-long-password")
        );
        assert!(!format!("{:?}", jobs[0]).contains("a-long-password"));
        assert!(
            script(jobs[1]).contains("updateUser"),
            "{}",
            script(jobs[1])
        );
        assert_eq!(
            jobs[1]
                .new_password
                .as_ref()
                .map(|password| password.0.as_str()),
            Some("new-password-1")
        );
        assert!(
            script(jobs[2]).contains("readWriteAnyDatabase"),
            "{}",
            script(jobs[2])
        );
        assert!(script(jobs[3]).contains("dropUser"), "{}", script(jobs[3]));
        assert!(
            script(jobs[4]).contains("createCollection"),
            "{}",
            script(jobs[4])
        );
        assert!(jobs[4].new_password.is_none());

        core.set_root_password("mongodb-8.0", "secret");
        assert_eq!(core.admin_waiting.len(), 5);
        let refused = core
            .notices
            .iter()
            .any(|notice| notice.text.contains("has no root password"));
        assert!(refused);

        // A MySQL job carries no separate password.
        assert!(mongodb_password(&instance(), "x").is_none());
        assert!(
            drop_statement(Engine::Mongodb, "shop")
                .unwrap()
                .contains("dropDatabase")
        );
        assert!(drop_statement(Engine::Mongodb, "admin").is_err());
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A MongoDB import takes `.archive.gz`, `.archive` and a zipped `mongodump` folder,
    /// and refuses an SQL dump.
    #[test]
    fn mongodb_imports_read_mongodump_files() {
        let root =
            std::env::temp_dir().join(format!("pendevo-mongodb-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut mongodb = instance();
        mongodb.name = "mongodb-8.0".to_owned();
        mongodb.engine = Engine::Mongodb;
        let mut entry = super::super::InstanceEntry::new(mongodb, &core.paths, core.clock());
        entry.running_for_test = true;
        entry.databases = vec![DatabaseSize {
            name: "shop".to_owned(),
            size_bytes: 0,
        }];
        core.instances.push(entry);
        let check = |core: &Core, file: &str| {
            core.check_import("mongodb-8.0", "shop", std::path::Path::new(file), true)
                .map(|(_, format)| format)
        };
        assert_eq!(
            check(&core, "shop-2026-12-04-1000.archive.gz"),
            Ok(ImportFormat::Mongodb(DumpKind::Archive { gzip: true }))
        );
        assert_eq!(
            check(&core, "shop.archive"),
            Ok(ImportFormat::Mongodb(DumpKind::Archive { gzip: false }))
        );
        assert_eq!(
            check(&core, "dump.zip"),
            Ok(ImportFormat::Mongodb(DumpKind::ZippedFolder))
        );
        let refused = check(&core, "shop.sql").unwrap_err();
        assert!(refused.starts_with("Pick a .archive.gz"), "{refused}");
        let source = core.tools_source();
        assert!(
            source
                .release
                .is_some_and(|release| release.kind == ComponentKind::MongodbTools),
            "the built-in catalog lists MongoDB Database Tools"
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }
}
