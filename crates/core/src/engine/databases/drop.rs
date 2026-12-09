//! Drop a database: the in-use check, the drop statement and the step-by-step delete.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use super::{AdminOutcome, UserChange, run_sql};
use crate::api::{DROPPING_STEP, NoticeLevel, TaskKind, TaskState};
use crate::databases::admin::{self, Access};
use crate::databases::instance::{Engine, Instance};
use crate::databases::mongodb;
use crate::databases::postgres;
use crate::engine::{Core, Event};

/// A user's deletion on PostgreSQL, run one database at a time. When a step fails, what the
/// steps before it did stays done on the server, so it is saved too.
#[derive(Debug)]
pub(super) struct StepwiseDelete {
    pub(super) user: String,
    /// The user's access before the deletion.
    pub(super) access: Access,
    /// The database of each step but the last, which drops the role.
    pub(super) databases: Vec<String>,
}

impl StepwiseDelete {
    /// Returns the message and the changes to save when a step failed.
    ///
    /// * `failed` - the index of the step that failed.
    /// * `error` - why it failed.
    pub(super) fn failed_at(&self, failed: usize, error: &str) -> (String, Vec<UserChange>) {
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

/// What a drop runs on its worker thread. No backup is made first (roadmap 42.6a).
pub(super) struct DropPlan {
    pub(super) statement: String,
    /// Look at the server's connections first and refuse when another one uses the database
    /// (MySQL and MariaDB; PostgreSQL closes them itself).
    pub(super) check_in_use: bool,
    /// REVOKE statements for users that had access to the database. They run after the
    /// drop and may fail without harm (a grant removed by hand).
    pub(super) revokes: Vec<String>,
}

/// Why a backup, or a step of an import, did not finish.
pub(super) enum StepFailure {
    Cancelled,
    Failed(String),
}

impl Core {
    /// Ends the "Dropping…" row of a drop whose task ended.
    ///
    /// * `id` - the drop task.
    pub(in crate::engine) fn forget_drop(&mut self, id: u64) {
        for entry in &mut self.instances {
            entry.dropping.retain(|(_, task)| *task != id);
        }
    }

    /// Returns why a database cannot be dropped as it is not there any more: it is not in
    /// the instance's list once that list was read, or a drop of it runs already.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    fn drop_target_problem(&self, name: &str, database: &str) -> Option<String> {
        let entry = &self.instances[self.instance_index(name)?];
        if entry
            .dropping
            .iter()
            .any(|(dropping, _)| dropping == database)
        {
            return Some(format!(
                "{database} is being dropped on {name} already, so it was not dropped again."
            ));
        }
        let listed = entry.databases.iter().any(|known| known.name == database);
        if entry.databases_read && !listed {
            return Some(format!(
                "{database} is not on {name} any more, so nothing was dropped."
            ));
        }
        None
    }

    /// Drops a database as a task. No backup is made first: the user makes one with Backup
    /// when they want it (roadmap 42.6a). Users that had access to it lose that access.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    pub(in crate::engine) fn drop_database(&mut self, name: &str, database: &str) {
        // The database may have been dropped meanwhile (another Drop, the pendevo command).
        if let Some(problem) = self.drop_target_problem(name, database) {
            self.notify(NoticeLevel::Error, problem);
            return;
        }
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
        if let Some(id) = self.start_drop(instance, database, plan)
            && let Some(index) = self.instance_index(name)
        {
            self.instances[index]
                .dropping
                .push((database.to_owned(), id));
        }
    }

    /// Starts the drop task: its whole run is the step without Cancel ([`DROPPING_STEP`]).
    ///
    /// * `instance` - a running SQL instance.
    /// * `database` - the database.
    /// * `plan` - what the drop runs.
    ///
    /// Returns the task's id, or `None` when the drop was refused.
    fn start_drop(&mut self, instance: Instance, database: &str, plan: DropPlan) -> Option<u64> {
        if self.refuses_start_while_closing("A drop") {
            return None;
        }
        if let Some(job) = self.pending_user_job(&instance) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "{database} cannot be dropped while {job} runs on {}. Wait for it to end, then try again.",
                    instance.name
                ),
            );
            return None;
        }
        let kind = TaskKind::DropDatabase {
            instance: instance.name.clone(),
            database: database.to_owned(),
        };
        let (id, cancel) = self.add_task(kind, DROPPING_STEP);
        let events = self.events.clone();
        let paths = self.paths.clone();
        let database = database.to_owned();
        std::thread::spawn(move || {
            let mut run =
                |sql: &str| run_sql(&paths, &instance, sql).map_err(|error| error.to_string());
            let task = DropTask {
                id,
                instance: &instance.name,
                database: &database,
                events: &events,
            };
            run_drop(&task, &plan, &cancel, &mut run);
        });
        Some(id)
    }
}

/// The drop task a worker reports on.
struct DropTask<'a> {
    id: u64,
    instance: &'a str,
    database: &'a str,
    events: &'a Sender<Event>,
}

/// Runs a drop on its worker thread: the in-use check (MySQL and MariaDB), the drop and the
/// revokes. The task is reported Done only once the drop has run, or Failed with the error.
/// A Cancel (PenDevo closing) seen before the drop keeps the database.
///
/// * `task` - the drop task.
/// * `plan` - what the drop runs.
/// * `cancel` - the task's cancel flag.
/// * `run` - runs SQL on the instance and returns its output.
fn run_drop(
    task: &DropTask<'_>,
    plan: &DropPlan,
    cancel: &AtomicBool,
    run: &mut dyn FnMut(&str) -> Result<String, String>,
) {
    let database = task.database;
    let finish = |state: TaskState| {
        let _ = task.events.send(Event::TaskFinished { id: task.id, state });
    };
    // MariaDB drops a database table by table, so a drop stopped by the lock wait can leave
    // it half dropped: a database another connection uses is refused before anything goes.
    if plan.check_in_use
        && let Ok(connections) = run(PROCESS_LIST)
        && let Err(message) = refuse_if_in_use(database, &connections)
    {
        finish(TaskState::Failed { message });
        return;
    }
    if cancel.load(Ordering::SeqCst) {
        finish(TaskState::Cancelled);
        let _ = task.events.send(Event::Notice {
            level: NoticeLevel::Warning,
            text: format!("{database} was not dropped."),
        });
        return;
    }
    if let Err(error) = run(&plan.statement) {
        finish(TaskState::Failed {
            message: explain_drop_error(database, &error),
        });
        return;
    }
    if !plan.revokes.is_empty() {
        let _ = run(&plan.revokes.join("\n"));
    }
    let _ = task.events.send(Event::AdminDone(AdminOutcome {
        instance: task.instance.to_owned(),
        result: Ok(format!("Dropped {database}.")),
        changes: vec![UserChange::ForgetDatabase(database.to_owned())],
        job: false,
        created: None,
        listed: false,
    }));
    finish(TaskState::Done);
}

/// Lists the connections of a MySQL or MariaDB server: Id, User, Host, db, Command, Time,
/// State, Info (MariaDB adds Progress), one tab-separated row each.
pub(super) const PROCESS_LIST: &str = "SHOW PROCESSLIST;";

/// Counts the connections whose current database is `database`.
///
/// * `process_list` - the output of [`PROCESS_LIST`] (no column names).
/// * `database` - the database.
pub(super) fn connections_using(process_list: &str, database: &str) -> usize {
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
pub(super) fn refuse_if_in_use(database: &str, process_list: &str) -> Result<(), String> {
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
pub(super) fn drop_statement(
    engine: Engine,
    database: &str,
) -> Result<String, admin::InvalidInput> {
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
pub(super) fn mysql_emptying_statements(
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
pub(super) fn explain_drop_error(database: &str, error: &str) -> String {
    if error.contains("Lock wait timeout exceeded") {
        format!("A project is using {database}; stop it and try again.")
    } else {
        error.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn drop_plan() -> DropPlan {
        DropPlan {
            statement: "DROP DATABASE shop;".to_owned(),
            revokes: Vec::new(),
            check_in_use: false,
        }
    }

    /// Runs a drop with the given plan, cancel flag, process list and drop result, and
    /// returns the SQL that ran and the events in the order they were sent.
    fn run_drop_with(
        plan: &DropPlan,
        cancelled: bool,
        process_list: &str,
        drop_result: Result<(), String>,
    ) -> (Vec<String>, Vec<Event>) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let task = DropTask {
            id: 4,
            instance: "mariadb-11",
            database: "shop",
            events: &sender,
        };
        let mut ran = Vec::new();
        let mut run = |sql: &str| {
            ran.push(sql.to_owned());
            if sql == PROCESS_LIST {
                return Ok(process_list.to_owned());
            }
            drop_result.clone().map(|()| String::new())
        };
        run_drop(&task, plan, &AtomicBool::new(cancelled), &mut run);
        drop(sender);
        (ran, receiver.try_iter().collect())
    }

    /// The state the drop task ended with.
    fn finished(events: &[Event]) -> TaskState {
        events
            .iter()
            .find_map(|event| match event {
                Event::TaskFinished { state, .. } => Some(state.clone()),
                _ => None,
            })
            .expect("not finished")
    }

    /// A drop makes no backup: it runs only the drop and is Done once the drop ran, with a
    /// message that names no backup (roadmap 42.6a).
    #[test]
    fn a_drop_runs_only_the_drop_and_is_done_once_it_ran() {
        let (ran, events) = run_drop_with(&drop_plan(), false, "", Ok(()));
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
        let Event::AdminDone(outcome) = &events[dropped] else {
            unreachable!();
        };
        assert_eq!(outcome.result, Ok("Dropped shop.".to_owned()));
    }

    /// A database another connection uses (a running project) is refused before anything is
    /// dropped: MariaDB drops table by table, so the lock wait alone could leave it half gone.
    #[test]
    fn a_database_in_use_is_refused_before_anything_is_dropped() {
        let list = "5\tshop\tlocalhost:50112\tshop\tSleep\t3\t\tNULL\n\
                    9\tpendevo_admin\tlocalhost:50120\tNULL\tQuery\t0\tstarting\tSHOW PROCESSLIST\n";
        assert_eq!(connections_using(list, "shop"), 1);
        assert_eq!(connections_using(list, "blog"), 0);
        let plan = DropPlan {
            check_in_use: true,
            ..drop_plan()
        };
        let (ran, events) = run_drop_with(&plan, false, list, Ok(()));
        assert_eq!(ran, [PROCESS_LIST]);
        assert_eq!(
            finished(&events),
            TaskState::Failed {
                message: "A project is using shop; stop it and try again.".to_owned()
            }
        );
    }

    /// A failed drop is reported Failed with the error, and nothing is forgotten.
    #[test]
    fn a_failed_drop_is_reported_failed_with_the_error() {
        let (_, events) = run_drop_with(
            &drop_plan(),
            false,
            "",
            Err("MySQL mysql-84 refused the statement: ERROR 1205 (HY000): Lock wait timeout exceeded; try restarting transaction".to_owned()),
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::AdminDone(_)))
        );
        assert_eq!(
            finished(&events),
            TaskState::Failed {
                message: "A project is using shop; stop it and try again.".to_owned()
            }
        );
    }

    /// A Cancel (PenDevo closing) seen before the drop keeps the database.
    #[test]
    fn a_cancel_before_the_drop_keeps_the_database() {
        let (ran, events) = run_drop_with(&drop_plan(), true, "", Ok(()));
        assert!(ran.is_empty(), "{ran:?}");
        assert_eq!(finished(&events), TaskState::Cancelled);
    }

    /// The drop task runs at the step without Cancel from its start, makes no Backup task,
    /// and refuses a Backup of the same database while it runs.
    #[test]
    fn a_drop_task_has_no_cancel_and_no_backup() {
        let root = std::env::temp_dir().join(format!("pendevo-drop-task-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, std::sync::Arc::new(|| {}));
        let mut instance = crate::engine::databases::test_support::instance();
        instance.name = "mysql-8.4".to_owned();
        let (id, _) = core.add_task(
            TaskKind::DropDatabase {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
            },
            DROPPING_STEP,
        );
        let task = core.tasks.iter().find(|entry| entry.task.id == id).unwrap();
        assert!(!task.task.can_cancel());
        let tasks_before = core.tasks.len();
        assert_eq!(core.start_backup(instance, "shop"), None);
        assert_eq!(core.tasks.len(), tasks_before);
        assert!(core.notices.iter().any(|notice| {
            notice.text == "shop cannot be backed up while it is being dropped."
        }));
        assert_eq!(
            core.running_database_task("mysql-8.4", Some("shop")),
            Some("the drop of shop".to_owned())
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }
}
