//! Create database and the user jobs: create, edit access, reset password, delete, and the
//! root password.

use super::drop::StepwiseDelete;
use super::{AdminJob, UserChange, all_databases_users, mongodb_password};
use crate::api::NoticeLevel;
use crate::databases::admin::{self, Access};
use crate::databases::instance::{DbUser, Engine, Instance};
use crate::databases::mongodb;
use crate::databases::postgres;
use crate::databases::secret::Secret;
use crate::engine::Core;

impl Core {
    /// Creates a database, and optionally a user with all privileges on it (screen 2.3).
    ///
    /// * `name` - the instance.
    /// * `database` - the new database.
    /// * `charset` - its character set.
    /// * `collation` - its collation.
    /// * `user` - a new user and its password, or `None`.
    pub(in crate::engine) fn create_database(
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
        // PostgreSQL's "All databases" users need their grants on the new database too.
        if instance.engine == Engine::Postgresql {
            match postgres::grant_new_database(database, &all_databases_users(&instance)) {
                Ok(grants) => statements.extend(grants),
                Err(error) => {
                    self.notify(NoticeLevel::Error, error.0);
                    return;
                }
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

    /// Returns the names in the last read database list of an instance.
    ///
    /// * `name` - the instance.
    pub(super) fn database_names(&self, name: &str) -> Vec<String> {
        let mut names = Vec::new();
        if let Some(index) = self.instance_index(name) {
            for database in &self.instances[index].databases {
                names.push(database.name.clone());
            }
        }
        names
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
    pub(super) fn has_database(&self, name: &str, database: &str) -> bool {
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
            Engine::Postgresql => {
                let databases = self.database_names(&instance.name);
                postgres::create_user(user, password, access, &databases)
            }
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
    pub(in crate::engine) fn create_user(
        &mut self,
        name: &str,
        user: &str,
        password: &str,
        access: Access,
    ) {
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
    /// * `based_on` - the access the edit started from; when the user's access has changed
    ///   since (a grant made meanwhile), nothing is changed (roadmap 42.4).
    pub(in crate::engine) fn change_access(
        &mut self,
        name: &str,
        user: &str,
        access: Access,
        based_on: Option<&Access>,
    ) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        let Some(known) = self.known_user(&instance, user) else {
            return;
        };
        if based_on.is_some_and(|based_on| *based_on != known.access) {
            self.notify(
                NoticeLevel::Error,
                format!(
                    "What {user} can use on {name} changed elsewhere while Edit access was open, \
                     so nothing was changed. Open Edit access again to see it."
                ),
            );
            return;
        }
        if self.refuses_user_change(&instance, &format!("User {user}")) {
            return;
        }
        let changed = match instance.engine {
            Engine::Postgresql => {
                let databases = self.database_names(name);
                postgres::change_access(user, &known.access, &access, &databases)
            }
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
    pub(in crate::engine) fn reset_password(&mut self, name: &str, user: &str, password: &str) {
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
    pub(in crate::engine) fn delete_user(&mut self, name: &str, user: &str) {
        let Some(instance) = self.ready_sql(name) else {
            return;
        };
        // The user may have been deleted meanwhile (another Delete, the pendevo command).
        if !instance.users.iter().any(|known| known.name == user) {
            self.notify(
                NoticeLevel::Error,
                format!("{user} is not a user of {name} any more, so nothing was deleted."),
            );
            return;
        }
        if self.refuses_user_change(&instance, &format!("User {user}")) {
            return;
        }
        let mut stepwise = None;
        let deleted = if instance.engine == Engine::Postgresql {
            let databases = self.database_names(name);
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
    pub(in crate::engine) fn set_root_password(&mut self, name: &str, password: &str) {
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
}

/// Turns the error of an SQL job into the message shown: a PostgreSQL statement that gave up
/// waiting for a lock means a running project holds it.
///
/// * `error` - the client's error.
///
/// Returns the message.
pub(super) fn explain_admin_error(error: &str) -> String {
    if error.contains(postgres::LOCK_TIMEOUT_ERROR) {
        format!(
            "A running project holds a lock this change needs, and PostgreSQL gave up after {} seconds. Stop the project and try again.",
            postgres::LOCK_WAIT_SECONDS
        )
    } else {
        error.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{TaskKind, TaskState};
    use crate::databases::mongodb::NEW_PASSWORD_VARIABLE;
    use crate::engine::databases::apply_change;
    use crate::engine::databases::drop::drop_statement;
    use crate::engine::databases::test_support::{instance, user};
    use crate::ports::Port;
    use crate::runtime::mysql::DatabaseSize;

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
        let mut entry = crate::engine::InstanceEntry::new(mongodb, &core.paths, core.clock());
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
        core.change_access("mongodb-8.0", "shop", Access::All, None);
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

        // Edit access based on an older access changes nothing, so a grant made meanwhile is
        // never revoked; a user or a database that is gone is not touched (roadmap 42.4).
        let shop_access = core.instances[0]
            .instance
            .users
            .iter()
            .find(|known| known.name == "shop")
            .unwrap()
            .access
            .clone();
        let older = Access::Databases(vec!["other".to_owned()]);
        assert_ne!(older, shop_access);
        core.change_access("mongodb-8.0", "shop", Access::All, Some(&older));
        core.delete_user("mongodb-8.0", "nobody");
        core.instances[0].databases_read = true;
        core.drop_database("mongodb-8.0", "gone");
        assert_eq!(core.admin_waiting.len(), 5);
        for said in [
            "changed elsewhere while Edit access was open",
            "nobody is not a user of mongodb-8.0 any more",
            "gone is not on mongodb-8.0 any more",
        ] {
            assert!(
                core.notices.iter().any(|notice| notice.text.contains(said)),
                "{said}"
            );
        }
        core.change_access("mongodb-8.0", "shop", Access::All, Some(&shop_access));
        assert_eq!(core.admin_waiting.len(), 6);

        // A command sent with a request id keeps why it was refused under that id, and a
        // command that started work keeps no refusal (roadmap 42.5).
        let (refused_id, refused) = crate::api::Command::DeleteUser {
            instance: "mongodb-8.0".to_owned(),
            user: "nobody".to_owned(),
        }
        .tracked();
        core.handle(refused);
        let outcome = core
            .requests
            .iter()
            .find(|outcome| outcome.request == refused_id);
        let said = outcome.and_then(|outcome| outcome.refused.clone()).unwrap();
        assert!(
            said.contains("nobody is not a user of mongodb-8.0"),
            "{said}"
        );
        let (taken_id, taken) = crate::api::Command::DeleteUser {
            instance: "mongodb-8.0".to_owned(),
            user: "shop".to_owned(),
        }
        .tracked();
        core.handle(taken);
        let outcome = core
            .requests
            .iter()
            .find(|outcome| outcome.request == taken_id);
        assert_eq!(outcome.unwrap().refused, None);
        assert_eq!(core.admin_waiting.len(), 7);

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
}
