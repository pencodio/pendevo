//! Drop a database: the in-use check, the drop statement and the step-by-step delete.

use super::UserChange;
use crate::api::NoticeLevel;
use crate::databases::admin::{self, Access};
use crate::databases::instance::Engine;
use crate::databases::mongodb;
use crate::databases::postgres;
use crate::engine::Core;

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

/// SQL to run once a backup is made: dropping a database always backs it up first.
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
    /// Ends the "Dropping…" row of a drop whose task ended without dropping (cancelled, or
    /// the backup or the drop failed).
    ///
    /// * `id` - the backup task.
    pub(in crate::engine) fn forget_drop(&mut self, id: u64) {
        for entry in &mut self.instances {
            entry.dropping.retain(|(_, task)| *task != id);
        }
    }

    /// Drops a database after backing it up. Users that had access to it lose that access.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    pub(in crate::engine) fn drop_database(&mut self, name: &str, database: &str) {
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
    use crate::api::{TaskKind, TaskState};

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
}
