//! Databases, users and backups in the engine (spec: "Databases list", "Create database",
//! "Users list", "Root password", "Backups"). The SQL runs on worker threads, as
//! `pendevo_admin` through the instance's `mysql` client, or as `postgres` through `psql` on
//! PostgreSQL; the command thread then saves what changed. MongoDB (roadmap milestone 17)
//! takes `mongosh` scripts in place of SQL, and backs up and imports with MongoDB Database
//! Tools, which its first Backup or Import downloads.

mod backups;
mod drop;
mod import;
pub(super) use self::import::ImportOptions;
#[cfg(test)]
mod test_support;
mod users;

use self::drop::StepwiseDelete;
use self::users::explain_admin_error;
use super::{Core, Event};
use crate::api::{NoticeLevel, TaskKind, TaskState};
use crate::catalog::download::Downloader;
use crate::catalog::{ComponentKind, Release};
use crate::databases::admin::Access;
use crate::databases::instance::{DbUser, Engine, Instance};
use crate::databases::mongodb::NEW_PASSWORD_VARIABLE;
use crate::databases::secret::Secret;
use crate::paths::Paths;
use crate::runtime::RunError;
use crate::runtime::mysql::{self, DatabaseSize};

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
                        let list = crate::runtime::database_helpers::parse_database_sizes(&output);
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
            self.instances[index].databases_read = true;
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
                TaskKind::DropDatabase { instance, database } => {
                    (instance, database, format!("the drop of {database}"))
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

/// Returns the users PenDevo created on an instance whose access is "All databases".
///
/// * `instance` - the instance.
fn all_databases_users(instance: &Instance) -> Vec<&str> {
    instance
        .users
        .iter()
        .filter(|user| user.access == Access::All)
        .map(|user| user.name.as_str())
        .collect()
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
    use crate::engine::databases::test_support::instance;
    use crate::ports::Port;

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
        let entry = crate::engine::InstanceEntry::new(instance.clone(), &core.paths, core.clock());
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
        core.start_backup(instance.clone(), "blog");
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
    fn a_dropped_database_leaves_every_access_list() {
        let mut instance = instance();
        apply_change(&mut instance, UserChange::ForgetDatabase("shop".to_owned()));
        assert_eq!(
            instance.users[0].access,
            Access::Databases(vec!["blog".to_owned()])
        );
        assert_eq!(instance.users[1].access, Access::All);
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
        let mut entry = crate::engine::InstanceEntry::new(instance(), &core.paths, core.clock());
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
}
