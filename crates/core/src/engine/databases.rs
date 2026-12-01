//! Databases, users and backups in the engine (spec: "Databases list", "Create database",
//! "Users list", "Root password", "Backups"). The SQL runs as `pendevo_admin` through the
//! instance's `mysql` client on worker threads; the command thread then saves what changed.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use super::{Core, Event};
use crate::api::{NoticeLevel, TaskKind, TaskState};
use crate::databases::admin::{self, Access};
use crate::databases::backup::{GzipError, gzip_file, list_backups, new_backup_path};
use crate::databases::instance::{DbUser, Engine, Instance};
use crate::databases::secret::Secret;
use crate::paths::Paths;
use crate::platform::windows::local_time_now;
use crate::runtime::mysql::{DatabaseSize, dump_database, list_databases, run_sql};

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
    /// Returns a copy of a MySQL instance that can take SQL now, or tells the user why not.
    ///
    /// * `name` - the instance.
    fn ready_mysql(&mut self, name: &str) -> Option<Instance> {
        let index = self.instance_index(name)?;
        let entry = &self.instances[index];
        if entry.instance.engine != Engine::Mysql {
            self.notify(
                NoticeLevel::Error,
                format!("{name} is not a MySQL instance."),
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
    /// * `instance` - a running MySQL instance.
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
        if entry.instance.engine != Engine::Mysql || !entry.is_running() {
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
        let Some(instance) = self.ready_mysql(name) else {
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
        match admin::create_database(database, charset, collation) {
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
        let created = match admin::create_user(user, password, access) {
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
        let Some(instance) = self.ready_mysql(name) else {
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
        let Some(instance) = self.ready_mysql(name) else {
            return;
        };
        let Some(known) = self.known_user(&instance, user) else {
            return;
        };
        let statements = match admin::change_access(user, &known.access, &access) {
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
        let Some(instance) = self.ready_mysql(name) else {
            return;
        };
        if self.known_user(&instance, user).is_none() {
            return;
        }
        let statements = match admin::reset_password(user, password) {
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

    /// Deletes a user from both hosts.
    ///
    /// * `name` - the instance.
    /// * `user` - the user name.
    pub(super) fn delete_user(&mut self, name: &str, user: &str) {
        let Some(instance) = self.ready_mysql(name) else {
            return;
        };
        let statement = match admin::delete_user(user) {
            Ok(statement) => statement,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        let success = format!("Deleted user {user} from {name}.");
        let change = UserChange::Remove(user.to_owned());
        self.run_admin(instance, vec![statement], success, vec![change]);
    }

    /// Sets or changes root's password; an empty password removes it.
    ///
    /// * `name` - the instance.
    /// * `password` - the new root password.
    pub(super) fn set_root_password(&mut self, name: &str, password: &str) {
        let Some(instance) = self.ready_mysql(name) else {
            return;
        };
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
        let Some(instance) = self.ready_mysql(name) else {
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
        let Some(instance) = self.ready_mysql(name) else {
            return;
        };
        let statement = match admin::drop_database(database) {
            Ok(statement) => statement,
            Err(error) => {
                self.notify(NoticeLevel::Error, error.0);
                return;
            }
        };
        let mut revokes = Vec::new();
        for user in &instance.users {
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
    /// * `instance` - a running MySQL instance.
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
            let result = make_backup(&paths, &instance, &database, id, &cancel, &events);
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

/// Dumps a database and compresses the dump into a new backup file, reporting progress.
///
/// * `paths` - the app folders.
/// * `instance` - a running MySQL instance.
/// * `database` - the database.
/// * `id` - the task.
/// * `cancel` - the task's cancel flag.
/// * `events` - where progress goes.
///
/// Returns the backup file.
fn make_backup(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    id: u64,
    cancel: &Arc<AtomicBool>,
    events: &Sender<Event>,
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
            step: "Compressing".to_owned(),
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
