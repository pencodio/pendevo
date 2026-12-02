//! Databases, users and backups in the engine (spec: "Databases list", "Create database",
//! "Users list", "Root password", "Backups"). The SQL runs on worker threads, as
//! `pendevo_admin` through the instance's `mysql` client, or as `postgres` through `psql` on
//! PostgreSQL; the command thread then saves what changed.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use super::{Core, Event};
use crate::api::{ImportSource, NoticeLevel, TaskKind, TaskState};
use crate::databases::admin::{self, Access};
use crate::databases::backup::{GzipError, gzip_file, list_backups, new_backup_path};
use crate::databases::import::{SourceKind, unzip_single_sql};
use crate::databases::instance::{DbUser, Engine, Instance};
use crate::databases::postgres;
use crate::databases::secret::Secret;
use crate::paths::Paths;
use crate::platform::windows::local_time_now;
use crate::runtime::RunError;
use crate::runtime::mysql::{
    self, DatabaseSize, ImportInput, database_defaults, import_sql, known_collations,
};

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
}

/// SQL to run once a backup is made: dropping a database always backs it up first.
struct DropPlan {
    statement: String,
    /// REVOKE statements for users that had access to the database. They run after the
    /// drop and may fail without harm (a grant removed by hand).
    revokes: Vec<String>,
}

/// Why a backup did not finish.
enum BackupFailure {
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
        let entry = &self.instances[index];
        if !entry.instance.engine.is_sql() {
            self.notify(
                NoticeLevel::Error,
                format!("{name} is not a MySQL, MariaDB or PostgreSQL instance."),
            );
            return None;
        }
        if !entry.is_running() {
            self.notify(
                NoticeLevel::Warning,
                format!("Start {name} first, then try again."),
            );
            return None;
        }
        Some(entry.instance.clone())
    }

    /// Runs statements on a worker thread and reports an [`AdminOutcome`].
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
        let events = self.events.clone();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let result = match run_sql(&paths, &instance, &statements.join("\n")) {
                Ok(_) => Ok(success),
                Err(error) => Err(error.to_string()),
            };
            let _ = events.send(Event::AdminDone(AdminOutcome {
                instance: instance.name.clone(),
                result,
                changes,
            }));
        });
    }

    /// Shows the end of an SQL job, saves what changed and reads the database list again.
    ///
    /// * `outcome` - the job's report.
    pub(super) fn on_admin_done(&mut self, outcome: AdminOutcome) {
        match outcome.result {
            Ok(message) => {
                if let Some(index) = self.instance_index(&outcome.instance)
                    && !outcome.changes.is_empty()
                {
                    let instance = &mut self.instances[index].instance;
                    for change in outcome.changes {
                        apply_change(instance, change);
                    }
                    self.save_instances();
                }
                self.notify(NoticeLevel::Success, message);
            }
            Err(message) => self.notify(NoticeLevel::Error, message),
        }
        self.read_databases(&outcome.instance);
    }

    /// Reads an instance's database list on a worker thread, when it is running.
    ///
    /// * `name` - the instance.
    pub(super) fn read_databases(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &self.instances[index];
        if !entry.instance.engine.is_sql() || !entry.is_running() {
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

    /// Reads an instance's backup folder again.
    ///
    /// * `name` - the instance.
    pub(super) fn refresh_backups(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        self.instances[index].backups = list_backups(&self.paths.instance_backups(name));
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
        let mut statements = Vec::new();
        let mut changes = Vec::new();
        let mut success = format!("Created database {database} on {name}.");
        let created = if instance.engine == Engine::Postgresql {
            postgres::create_database(database)
        } else {
            admin::create_database(database, charset, collation)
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
        }
        self.run_admin(instance, statements, success, changes);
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
        let statements_for_user = if instance.engine == Engine::Postgresql {
            postgres::create_user(user, password, access)
        } else {
            admin::create_user(user, password, access)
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
        let mut statements = Vec::new();
        let Some(new_user) = self.new_user(&instance, user, password, &access, &mut statements)
        else {
            return;
        };
        let success = format!("Created user {user} on {name}.");
        self.run_admin(
            instance,
            statements,
            success,
            vec![UserChange::Add(new_user)],
        );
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
        let changed = if instance.engine == Engine::Postgresql {
            postgres::change_access(user, &known.access, &access)
        } else {
            admin::change_access(user, &known.access, &access)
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
        let success = format!("Changed what {user} can use on {name}.");
        let change = UserChange::Access {
            user: user.to_owned(),
            access,
        };
        self.run_admin(instance, statements, success, vec![change]);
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
        let reset = if instance.engine == Engine::Postgresql {
            postgres::reset_password(user, password)
        } else {
            admin::reset_password(user, password)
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
        self.run_admin(instance, statements, success, vec![change]);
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
        let deleted = if instance.engine == Engine::Postgresql {
            let mut databases = Vec::new();
            if let Some(index) = self.instance_index(name) {
                for database in &self.instances[index].databases {
                    databases.push(database.name.clone());
                }
            }
            postgres::delete_user(user, &databases)
        } else {
            admin::delete_user(user).map(|statement| vec![statement])
        };
        let statements = match deleted {
            Ok(statements) => statements,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        let success = format!("Deleted user {user} from {name}.");
        let change = UserChange::Remove(user.to_owned());
        self.run_admin(instance, statements, success, vec![change]);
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
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        let is_postgres = instance.engine == Engine::Postgresql;
        let dropped = if is_postgres {
            postgres::drop_database(database)
        } else {
            admin::drop_database(database)
        };
        let statement = match dropped {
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
            if let Ok(statements) =
                admin::change_access(&user.name, &user.access, &Access::Databases(remaining))
            {
                revokes.extend(statements);
            }
        }
        let plan = DropPlan { statement, revokes };
        self.start_backup(instance, database, Some(plan));
    }

    /// Starts the backup task, and the drop after it when asked.
    ///
    /// * `instance` - a running SQL instance.
    /// * `database` - the database.
    /// * `then_drop` - the drop to run once the backup is safe.
    fn start_backup(&mut self, instance: Instance, database: &str, then_drop: Option<DropPlan>) {
        let kind = TaskKind::Backup {
            instance: instance.name.clone(),
            database: database.to_owned(),
        };
        let already_running = self
            .tasks
            .iter()
            .any(|entry| entry.task.state == TaskState::Running && entry.task.kind == kind);
        if already_running {
            self.notify(
                NoticeLevel::Info,
                format!("{database} is being backed up already."),
            );
            return;
        }
        let (id, cancel) = self.add_task(kind, "Dumping");
        let events = self.events.clone();
        let paths = self.paths.clone();
        let database = database.to_owned();
        std::thread::spawn(move || {
            let result = make_backup(
                &paths,
                &instance,
                &database,
                id,
                &cancel,
                &events,
                "Compressing",
            );
            let (state, made) = match result {
                Ok(path) => (TaskState::Done, Some(path)),
                Err(BackupFailure::Cancelled) => (TaskState::Cancelled, None),
                Err(BackupFailure::Failed(message)) => (TaskState::Failed { message }, None),
            };
            let _ = events.send(Event::TaskFinished { id, state });
            match (then_drop, made) {
                (None, Some(path)) => {
                    let file = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let _ = events.send(Event::Notice {
                        level: NoticeLevel::Success,
                        text: format!("Backed up {database} to {file}."),
                    });
                }
                (Some(plan), Some(_)) => {
                    let result = match run_sql(&paths, &instance, &plan.statement) {
                        Ok(_) => Ok(format!(
                            "Dropped {database}. Its backup can be restored with Import."
                        )),
                        Err(error) => Err(error.to_string()),
                    };
                    let dropped = result.is_ok();
                    if dropped && !plan.revokes.is_empty() {
                        let _ = run_sql(&paths, &instance, &plan.revokes.join("\n"));
                    }
                    let changes = if dropped {
                        vec![UserChange::ForgetDatabase(database.clone())]
                    } else {
                        Vec::new()
                    };
                    let _ = events.send(Event::AdminDone(AdminOutcome {
                        instance: instance.name.clone(),
                        result,
                        changes,
                    }));
                }
                (Some(_), None) => {
                    let _ = events.send(Event::Notice {
                        level: NoticeLevel::Warning,
                        text: format!("{database} was not dropped, because no backup was made."),
                    });
                }
                (None, None) => {}
            }
        });
    }
}

impl Core {
    /// Imports a dump or one of PenDevo's backups into a database, as a task (dialog 2.7).
    ///
    /// * `name` - the instance.
    /// * `database` - the target database.
    /// * `source` - the file or backup.
    /// * `backup_first` - back the database up before the import.
    /// * `drop_tables` - empty the database before the import.
    pub(super) fn import_database(
        &mut self,
        name: &str,
        database: &str,
        source: ImportSource,
        backup_first: bool,
        drop_tables: bool,
    ) {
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
        let valid_name = if instance.engine == Engine::Postgresql {
            postgres::validate_database_name(database)
        } else {
            admin::validate_database_name(database)
        };
        if drop_tables && let Err(error) = valid_name {
            self.notify(NoticeLevel::Error, error.0);
            return;
        }
        let path = match source {
            ImportSource::File(path) | ImportSource::Backup(path) => path,
        };
        let Some(kind) = SourceKind::of(&path) else {
            self.notify(
                NoticeLevel::Error,
                "Pick a .sql, .sql.gz or .zip file.".to_owned(),
            );
            return;
        };
        if !path.is_file() {
            self.notify(
                NoticeLevel::Error,
                format!("{} does not exist.", path.display()),
            );
            return;
        }
        let busy = self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running
                && matches!(&entry.task.kind, TaskKind::Import { instance: task_instance, database: task_database, .. }
                    if task_instance == name && task_database == database)
        });
        if busy {
            self.notify(
                NoticeLevel::Info,
                format!("An import into {database} is running already."),
            );
            return;
        }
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
        let first_step = if backup_first {
            "Backing up first"
        } else {
            "Starting"
        };
        let (id, cancel) = self.add_task(task_kind, first_step);
        let job = ImportJob {
            paths: self.paths.clone(),
            instance,
            database: database.to_owned(),
            path,
            kind,
            backup_first,
            drop_tables,
            id,
            cancel,
            events: self.events.clone(),
        };
        std::thread::spawn(move || {
            let events = job.events.clone();
            let database = job.database.clone();
            let (state, notice) = match job.run() {
                Ok(text) => (TaskState::Done, Some((NoticeLevel::Success, text))),
                Err(ImportFailure::Cancelled { backup }) => {
                    let text = match backup {
                        Some(file) => format!(
                            "Import into {database} cancelled. The database may be half imported; {file} can restore it."
                        ),
                        None => format!(
                            "Import into {database} cancelled. The database may be half imported."
                        ),
                    };
                    (TaskState::Cancelled, Some((NoticeLevel::Warning, text)))
                }
                Err(ImportFailure::Failed { message, backup }) => {
                    let message = match backup {
                        Some(file) => format!("{message} Backup made before the import: {file}."),
                        None => message,
                    };
                    (TaskState::Failed { message }, None)
                }
            };
            let _ = events.send(Event::TaskFinished { id, state });
            if let Some((level, text)) = notice {
                let _ = events.send(Event::Notice { level, text });
            }
        });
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

/// Everything an import worker needs.
struct ImportJob {
    paths: Paths,
    instance: Instance,
    database: String,
    path: PathBuf,
    kind: SourceKind,
    backup_first: bool,
    drop_tables: bool,
    id: u64,
    cancel: Arc<AtomicBool>,
    events: Sender<Event>,
}

/// Why an import did not finish, with the backup made before it, if any.
enum ImportFailure {
    Cancelled {
        backup: Option<String>,
    },
    Failed {
        message: String,
        backup: Option<String>,
    },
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

    /// Runs the import: backup, emptying, unzipping, then streaming into the client.
    ///
    /// Returns the success message, with the collation changes or skipped lines.
    fn run(self) -> Result<String, ImportFailure> {
        let mut backup = None;
        if self.backup_first {
            match make_backup(
                &self.paths,
                &self.instance,
                &self.database,
                self.id,
                &self.cancel,
                &self.events,
                "Compressing the backup",
            ) {
                Ok(path) => {
                    backup = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                    let _ = self.events.send(Event::BackupMade {
                        instance: self.instance.name.clone(),
                    });
                }
                Err(BackupFailure::Cancelled) => return Err(ImportFailure::Cancelled { backup }),
                Err(BackupFailure::Failed(message)) => {
                    return Err(ImportFailure::Failed {
                        message: format!(
                            "The backup before the import failed, so nothing was imported. {message}"
                        ),
                        backup,
                    });
                }
            }
        }
        let fail = |message: String, backup: &Option<String>| ImportFailure::Failed {
            message,
            backup: backup.clone(),
        };
        let is_postgres = self.instance.engine == Engine::Postgresql;
        let mut known = std::collections::HashSet::new();
        if !is_postgres {
            known = known_collations(&self.paths, &self.instance)
                .map_err(|error| fail(error.to_string(), &backup))?;
        }
        if self.drop_tables {
            self.progress("Dropping all tables", 0, None);
            let statements = if is_postgres {
                let users = self.users_of_database();
                let names: Vec<&str> = users.iter().map(String::as_str).collect();
                postgres::recreate_database(&self.database, &names)
                    .map_err(|error| fail(error.0, &backup))?
            } else {
                let (charset, collation) =
                    database_defaults(&self.paths, &self.instance, &self.database)
                        .map_err(|error| fail(error.to_string(), &backup))?;
                admin::recreate_database(&self.database, &charset, &collation)
                    .map_err(|error| fail(error.0, &backup))?
            };
            run_sql(&self.paths, &self.instance, &statements.join("\n"))
                .map_err(|error| fail(error.to_string(), &backup))?;
        }
        let mut unpacked = None;
        let (file, gzip) = match self.kind {
            SourceKind::Sql => (self.path.clone(), false),
            SourceKind::Gzip => (self.path.clone(), true),
            SourceKind::Zip => {
                let target = self
                    .paths
                    .run()
                    .join(format!("{}-import-{}.sql", self.instance.name, self.id));
                let events = self.events.clone();
                let id = self.id;
                let result =
                    unzip_single_sql(&self.path, &target, &self.cancel, &mut |done, total| {
                        let _ = events.send(Event::TaskProgress {
                            id,
                            step: "Unpacking".to_owned(),
                            done,
                            total: Some(total),
                        });
                    });
                if let Err(message) = result {
                    let _ = std::fs::remove_file(&target);
                    if self.cancel.load(Ordering::SeqCst) {
                        return Err(ImportFailure::Cancelled { backup });
                    }
                    return Err(fail(message, &backup));
                }
                unpacked = Some(target.clone());
                (target, false)
            }
        };
        let total = std::fs::metadata(&file).map(|metadata| metadata.len()).ok();
        self.progress("Importing", 0, total);
        if is_postgres {
            let result = self.import_postgres(file, gzip, total);
            if let Some(path) = unpacked {
                let _ = std::fs::remove_file(path);
            }
            return match result {
                Ok(text) => Ok(text),
                Err(_) if self.cancel.load(Ordering::SeqCst) => {
                    Err(ImportFailure::Cancelled { backup })
                }
                Err(error) => Err(fail(error.to_string(), &backup)),
            };
        }
        let changes_events = self.events.clone();
        let progress_events = self.events.clone();
        let id = self.id;
        let input = ImportInput {
            file,
            gzip,
            known_collations: known,
            read_bytes: Arc::new(AtomicU64::new(0)),
            on_changes: Box::new(move |changes| {
                let _ = changes_events.send(Event::ImportChanges { id, changes });
            }),
            on_progress: Box::new(move |done| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: "Importing".to_owned(),
                    done,
                    total,
                });
            }),
        };
        let result = import_sql(
            &self.paths,
            &self.instance,
            &self.database,
            input,
            &self.cancel,
        );
        if let Some(path) = unpacked {
            let _ = std::fs::remove_file(path);
        }
        match result {
            Ok(changes) => {
                let mut text = format!("Imported into {}.", self.database);
                if !changes.is_empty() {
                    text.push_str(&format!(" Collations changed: {}.", changes.join(", ")));
                }
                Ok(text)
            }
            Err(_) if self.cancel.load(Ordering::SeqCst) => {
                Err(ImportFailure::Cancelled { backup })
            }
            Err(error) => Err(fail(error.to_string(), &backup)),
        }
    }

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

    /// Streams a dump into a PostgreSQL database. It runs as the first user with access to
    /// the database, so that user owns the tables it creates.
    ///
    /// * `file` - the `.sql` or `.sql.gz` file.
    /// * `gzip` - whether it is compressed.
    /// * `total` - its size, for progress.
    ///
    /// Returns the success message.
    fn import_postgres(
        &self,
        file: PathBuf,
        gzip: bool,
        total: Option<u64>,
    ) -> Result<String, RunError> {
        let progress_events = self.events.clone();
        let id = self.id;
        let owner = self.users_of_database().into_iter().next();
        let input = crate::runtime::postgres::ImportInput {
            file,
            gzip,
            owner: owner.clone(),
            read_bytes: Arc::new(AtomicU64::new(0)),
            on_progress: Box::new(move |done| {
                let _ = progress_events.send(Event::TaskProgress {
                    id,
                    step: "Importing".to_owned(),
                    done,
                    total,
                });
            }),
        };
        let skipped = crate::runtime::postgres::import_sql(
            &self.paths,
            &self.instance,
            &self.database,
            input,
            &self.cancel,
        )?;
        let mut text = format!("Imported into {}.", self.database);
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

/// Runs SQL through the instance's own client: `mysql` or `psql`.
///
/// * `paths` - the app folders.
/// * `instance` - a running SQL instance.
/// * `sql` - the statements.
///
/// Returns the client's output.
fn run_sql(paths: &Paths, instance: &Instance, sql: &str) -> Result<String, RunError> {
    if instance.engine == Engine::Postgresql {
        crate::runtime::postgres::run_sql(paths, instance, sql)
    } else {
        mysql::run_sql(paths, instance, sql)
    }
}

/// Lists the databases of a running SQL instance with their sizes.
///
/// * `paths` - the app folders.
/// * `instance` - a running SQL instance.
fn list_databases(paths: &Paths, instance: &Instance) -> Result<Vec<DatabaseSize>, RunError> {
    if instance.engine == Engine::Postgresql {
        crate::runtime::postgres::list_databases(paths, instance)
    } else {
        mysql::list_databases(paths, instance)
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

/// Dumps a database and compresses the dump into a new backup file, reporting progress.
///
/// * `paths` - the app folders.
/// * `instance` - a running SQL instance.
/// * `database` - the database.
/// * `id` - the task.
/// * `cancel` - the task's cancel flag.
/// * `events` - where progress goes.
/// * `compress_step` - the step text while the dump is compressed.
///
/// Returns the backup file.
fn make_backup(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    id: u64,
    cancel: &Arc<AtomicBool>,
    events: &Sender<Event>,
    compress_step: &str,
) -> Result<PathBuf, BackupFailure> {
    let dump = paths
        .run()
        .join(format!("{}-{database}-backup-{id}.sql", instance.name));
    if let Err(error) = dump_database(paths, instance, database, &dump, cancel) {
        if cancel.load(Ordering::SeqCst) {
            return Err(BackupFailure::Cancelled);
        }
        return Err(BackupFailure::Failed(error.to_string()));
    }
    let total = std::fs::metadata(&dump)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    let folder = paths.instance_backups(&instance.name);
    let target = new_backup_path(&folder, database, &local_time_now());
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
        Err(GzipError::Cancelled) => Err(BackupFailure::Cancelled),
        Err(error) => Err(BackupFailure::Failed(error.to_string())),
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

    fn user(name: &str, access: Access) -> DbUser {
        DbUser {
            name: name.to_owned(),
            password: Secret::protect("secret").unwrap(),
            access,
        }
    }

    fn instance() -> Instance {
        Instance {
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
}
