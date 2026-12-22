//! The `pendevo db` commands over the command pipe (roadmap 22.7): the databases of each
//! instance, and Create, Drop, Backup, Import and an export, each sent as the command the
//! Databases page sends and then followed in the snapshot until it ends or the time is up.
//! Nothing here does the work itself: an export is a Backup whose file is then copied.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::api::{
    Command, CoreHandle, ImportSource, InstanceStatus, InstanceView, Notice, NoticeLevel, Snapshot,
    TaskKind, TaskState,
};
use crate::command_pipe::answers::{find_project, instance_version};
use crate::command_pipe::protocol::{
    BackupEntry, BackupList, DatabaseEntry, DatabaseList, DatabaseTarget, DatabaseTaskOutcome,
    DeletedBackup, EnvPlan, Failure, FailureKind, InstanceDatabases, NewDatabase, RestoreSource,
};
use crate::command_pipe::server::closing_failure;
use crate::command_pipe::{failed, newest_notice, refused, still_running};
use crate::databases::admin::{DEFAULT_CHARSET, DEFAULT_COLLATION, validate_password};
use crate::databases::backup::{backup_suffix, backup_time, list_backups};
use crate::databases::connection::{Login, env_lines, login_for, url};
use crate::databases::create::{check_new_database, offers_user, pick_charset, takes_charset};
use crate::databases::import_user::{NoImportUser, choose_import_user};
use crate::databases::instance::Engine;
use crate::databases::safety::restore_command;
use crate::databases::secret::generate_password;

/// How often the snapshot is checked while waiting.
const POLL: Duration = Duration::from_millis(100);

/// What `pendevo db create` asks for besides the database.
#[derive(Debug, Clone, Copy)]
pub(super) struct NewDatabaseRequest<'a> {
    pub charset: Option<&'a str>,
    pub collation: Option<&'a str>,
    pub user: Option<&'a str>,
    pub password: Option<&'a str>,
    /// Without `user`: a user named after the database, as Create database makes, when the
    /// instance has users (roadmap 42.7).
    pub default_user: bool,
}

/// A drop, backup, import or export.
#[derive(Debug, Clone)]
pub(super) enum TaskRequest {
    Drop,
    Backup,
    Import {
        file: PathBuf,
        backup_first: bool,
        drop_tables: bool,
        /// Skip the trial load.
        quick: bool,
        /// The user the file runs as (`--user`); `None` takes the only user of the database.
        user: Option<String>,
    },
    Export {
        file: PathBuf,
    },
    /// Restore a backup or a dump file (a full path) with the safety layers.
    Restore {
        file: PathBuf,
        /// Skip the trial load.
        quick: bool,
        /// The user the file runs as (`--user`); `None` takes the only user of the database.
        user: Option<String>,
    },
}

impl TaskRequest {
    /// Returns the action as a word: `drop`, `backup`, `import` or `export`.
    fn word(&self) -> &'static str {
        match self {
            TaskRequest::Drop => "drop",
            TaskRequest::Backup => "backup",
            TaskRequest::Import { .. } => "import",
            TaskRequest::Export { .. } => "export",
            TaskRequest::Restore { .. } => "restore",
        }
    }

    /// Returns whether the request replaces or deletes what the database holds: a drop, a
    /// restore, or an import that drops all tables first.
    fn replaces(&self) -> bool {
        match self {
            TaskRequest::Drop | TaskRequest::Restore { .. } => true,
            TaskRequest::Import { drop_tables, .. } => *drop_tables,
            TaskRequest::Backup | TaskRequest::Export { .. } => false,
        }
    }

    /// Returns what the task is called in messages: "the backup of shop".
    ///
    /// * `database` - the database.
    fn what(&self, database: &str) -> String {
        match self {
            TaskRequest::Drop => format!("the drop of {database}"),
            TaskRequest::Backup => format!("the backup of {database}"),
            TaskRequest::Import { .. } => format!("the import into {database}"),
            TaskRequest::Export { .. } => format!("the export of {database}"),
            TaskRequest::Restore { .. } => format!("the restore of {database}"),
        }
    }
}

/// Finds an instance by name, in any case.
///
/// * `snapshot` - the snapshot.
/// * `name` - the instance's name.
///
/// Returns the instance, or a not-found failure that says how to list them.
fn find_instance<'a>(snapshot: &'a Snapshot, name: &str) -> Result<&'a InstanceView, Failure> {
    snapshot
        .instances
        .iter()
        .find(|view| view.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            Failure::new(
                FailureKind::NotFound,
                format!(
                    "There is no database instance named {name}. Run `pendevo db list` to see \
                     them."
                ),
            )
        })
}

/// Refuses an instance whose engine has no databases: Redis, and Meilisearch, which holds
/// indexes and is backed up as a whole on its page.
///
/// * `view` - the instance.
fn refuse_without_databases(view: &InstanceView) -> Result<(), Failure> {
    let name = view.name();
    match view.instance.engine {
        Engine::Redis => Err(refused(format!(
            "{name} is a Redis instance, and Redis has no databases in PenDevo. Name a MySQL, \
             MariaDB, PostgreSQL or MongoDB instance (`pendevo db list` shows them)."
        ))),
        Engine::Meilisearch => Err(refused(format!(
            "{name} is a Meilisearch instance: it holds indexes, not databases. Back it up or \
             restore it as a whole on its page in PenDevo (Databases), or name a MySQL, \
             MariaDB, PostgreSQL or MongoDB instance."
        ))),
        Engine::Mysql | Engine::Mariadb | Engine::Postgresql | Engine::Mongodb => Ok(()),
    }
}

/// Returns why an instance has no database list now and what to do, or `None` while it
/// runs.
///
/// * `view` - the instance.
fn not_running(view: &InstanceView) -> Option<String> {
    let name = view.name();
    match view.status {
        InstanceStatus::Running => None,
        InstanceStatus::Stopped => Some(format!(
            "{name} is stopped. Run `pendevo start {name}`, then run the command again."
        )),
        InstanceStatus::Crashed => Some(format!(
            "{name} crashed. Run `pendevo logs {name}` to see why, then `pendevo start {name}`."
        )),
        status => Some(format!(
            "{name} is {}. Wait until it runs (`pendevo list` shows it), then run the command \
             again.",
            status.word().to_lowercase()
        )),
    }
}

/// Builds the answer of `pendevo db list`.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `instance` - one instance, or `None` for every instance that has databases.
///
/// Returns each instance with its databases, or why the instance cannot be listed.
pub(super) fn database_list(
    snapshot: &Snapshot,
    instance: Option<&str>,
) -> Result<DatabaseList, Failure> {
    let views: Vec<&InstanceView> = match instance {
        Some(name) => {
            let view = find_instance(snapshot, name)?;
            refuse_without_databases(view)?;
            vec![view]
        }
        None => snapshot
            .instances
            .iter()
            .filter(|view| view.instance.engine.has_databases())
            .collect(),
    };
    let mut instances = Vec::new();
    for view in views {
        let note = not_running(view);
        let databases = if note.is_none() {
            view.databases
                .iter()
                .map(|database| DatabaseEntry {
                    name: database.name.clone(),
                    size_bytes: database.size_bytes,
                })
                .collect()
        } else {
            Vec::new()
        };
        instances.push(InstanceDatabases {
            name: view.name().to_owned(),
            engine: view.instance.engine.display_name().to_owned(),
            version: instance_version(snapshot, view),
            port: view.instance.port.0,
            status: view.status.word().to_lowercase(),
            databases,
            note,
        });
    }
    Ok(DatabaseList { instances })
}

/// Picks the instance a database request acts on: the one named, or else the only database
/// instance in the project's Start with.
///
/// * `snapshot` - the snapshot.
/// * `target` - the database, the instance and the project.
///
/// Returns the instance, or what to do when there is none or more than one to pick from.
pub(super) fn choose_instance<'a>(
    snapshot: &'a Snapshot,
    target: &DatabaseTarget,
) -> Result<&'a InstanceView, Failure> {
    choose_instance_of(
        snapshot,
        target.instance.as_deref(),
        target.project.as_deref(),
    )
}

/// Picks an instance: the one named, or else the only database instance in the project's
/// Start with.
///
/// * `snapshot` - the snapshot.
/// * `instance` - the instance named with `--instance`, if any.
/// * `project` - the project of the command's folder, if any.
///
/// Returns the instance, or what to do when there is none or more than one to pick from.
fn choose_instance_of<'a>(
    snapshot: &'a Snapshot,
    instance: Option<&str>,
    project: Option<&str>,
) -> Result<&'a InstanceView, Failure> {
    if let Some(name) = instance {
        let view = find_instance(snapshot, name)?;
        refuse_without_databases(view)?;
        return Ok(view);
    }
    let Some(project) = project else {
        return Err(refused(
            "Name the instance with --instance NAME (`pendevo db list` shows them).",
        ));
    };
    let project = find_project(snapshot, project)?;
    let linked: Vec<&InstanceView> = project
        .project
        .start_with
        .iter()
        .filter_map(|name| snapshot.instances.iter().find(|view| view.name() == name))
        .filter(|view| view.instance.engine.has_databases())
        .collect();
    let name = project.name();
    match linked.as_slice() {
        [only] => Ok(only),
        [] => {
            let choices: Vec<&str> = snapshot
                .instances
                .iter()
                .filter(|view| view.instance.engine.has_databases())
                .map(InstanceView::name)
                .collect();
            let choices = if choices.is_empty() {
                "there are none yet: add one on PenDevo's Databases page".to_owned()
            } else {
                format!("choices: {}", choices.join(", "))
            };
            Err(refused(format!(
                "{name} starts with no MySQL, MariaDB, PostgreSQL or MongoDB instance, so name \
                 one with --instance NAME ({choices})."
            )))
        }
        several => {
            let names: Vec<&str> = several.iter().map(|view| view.name()).collect();
            Err(refused(format!(
                "{name} starts with several database instances ({}); name one with --instance \
                 NAME.",
                names.join(", ")
            )))
        }
    }
}

/// Returns the notices that came after a mark.
///
/// * `snapshot` - the snapshot.
/// * `mark` - the newest notice's id before the command was sent.
fn notices_after(snapshot: &Snapshot, mark: u64) -> Vec<&Notice> {
    snapshot
        .notices
        .iter()
        .filter(|notice| notice.id > mark)
        .collect()
}

/// Returns the user `pendevo db create` makes with the database: the one named, or by
/// default one named after the database, as Create database offers, when the instance has
/// users (roadmap 42.7).
///
/// * `request` - the user named and whether the default one is wanted.
/// * `instance` - the instance.
/// * `database` - the new database.
fn new_user<'a>(
    request: &NewDatabaseRequest<'a>,
    instance: &crate::databases::instance::Instance,
    database: &'a str,
) -> Option<&'a str> {
    match request.user {
        Some(user) => Some(user),
        None if request.default_user && offers_user(instance) => Some(database),
        None => None,
    }
}

/// Creates a database as Create database does, and waits until it exists.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `target` - the new database and its instance.
/// * `request` - the character set, collation and user.
/// * `timeout` - how long to wait.
///
/// Returns the new database with how to connect to it, or why it was not created.
pub(super) fn create_database(
    core: &CoreHandle,
    snapshot: &Snapshot,
    target: &DatabaseTarget,
    request: &NewDatabaseRequest<'_>,
    timeout: Duration,
) -> Result<NewDatabase, Failure> {
    let view = choose_instance(snapshot, target)?;
    if let Some(reason) = not_running(view) {
        return Err(refused(reason));
    }
    let instance = view.name().to_owned();
    let database = target.database.as_str();
    let engine = view.instance.engine;
    let (charset, collation) = if takes_charset(engine) {
        let version = snapshot
            .components
            .version_of(engine.component(), &view.instance.version);
        pick_charset(engine, &version, request.charset, request.collation).map_err(refused)?
    } else if request.charset.is_some() || request.collation.is_some() {
        let why = if engine == Engine::Postgresql {
            "they take the instance's UTF8 encoding and C locale"
        } else {
            "MongoDB stores text as UTF-8"
        };
        return Err(refused(format!(
            "{} databases have no character set or collation to pick: {why}. Leave out \
             --charset and --collation.",
            engine.display_name()
        )));
    } else {
        (DEFAULT_CHARSET.to_owned(), DEFAULT_COLLATION.to_owned())
    };
    if request.user.is_some() && !offers_user(&view.instance) {
        return Err(refused(format!(
            "Authentication is off on {instance}, so nobody signs in and a database gets no \
             user. Leave out --user, or turn authentication on in the instance's config in \
             PenDevo."
        )));
    }
    let named_user = new_user(request, &view.instance, database);
    if request.password.is_some() && named_user.is_none() {
        return Err(refused("--password goes with --user. Add --user NAME."));
    }
    check_new_database(view, database, named_user).map_err(|message| {
        let hint = if request.user.is_none() && named_user.is_some() {
            " Name another user with --user, or add --no-user."
        } else {
            ""
        };
        refused(format!(
            "{message}{hint} Run `pendevo db list {instance}` to see its databases."
        ))
    })?;
    let user = match named_user {
        Some(user) => {
            let password = match request.password {
                Some(password) => {
                    validate_password(password).map_err(|error| refused(error.0))?;
                    password.to_owned()
                }
                None => generate_password().map_err(|error| {
                    failed(format!(
                        "Cannot make a password: {error}. Give one with --password."
                    ))
                })?,
            };
            Some((user.to_owned(), password))
        }
        None => None,
    };

    let mark = newest_notice(&core.snapshot());
    // Sent with a request id: a refusal is this command's own, not another one's notice
    // about the same database (roadmap 42.5).
    let (sent, command) = Command::CreateDatabase {
        instance: instance.clone(),
        name: database.to_owned(),
        charset,
        collation,
        user: user.clone(),
    }
    .tracked();
    core.send(command);
    let deadline = crate::command_pipe::deadline_after(timeout);
    let success_start = format!("Created database {database} ");
    let success_end = format!(" on {instance}.");
    let mut seen_creating = false;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        let Some(view) = snapshot
            .instances
            .iter()
            .find(|view| view.name() == instance)
        else {
            return Err(failed(format!(
                "{instance} was removed while {database} was being created."
            )));
        };
        let creating = view.creating.iter().any(|name| name == database);
        seen_creating = seen_creating || creating;
        let listed = view.databases.iter().any(|known| known.name == database);
        let notices = notices_after(&snapshot, mark);
        let success = notices.iter().find(|notice| {
            notice.level == NoticeLevel::Success
                && notice.text.starts_with(&success_start)
                && notice.text.ends_with(&success_end)
        });
        if !creating {
            if let Some(notice) = success {
                return Ok(new_database(view, database, user, notice.text.clone()));
            }
            if seen_creating && listed {
                let message = format!("Created database {database} on {instance}.");
                return Ok(new_database(view, database, user, message));
            }
            let problem = if seen_creating {
                notices
                    .iter()
                    .rev()
                    .find(|notice| notice.level == NoticeLevel::Error)
                    .copied()
            } else {
                None
            };
            let refused = snapshot
                .request_outcome(sent)
                .filter(|_| !seen_creating)
                .and_then(|outcome| outcome.refused.clone());
            if let Some(text) = refused {
                return Err(failed(format!(
                    "{database} was not created: {text} Fix the cause, then run the command again."
                )));
            }
            if let Some(notice) = problem {
                return Err(failed(format!(
                    "{database} was not created: {} Fix the cause, then run the command again.",
                    notice.text
                )));
            }
            if seen_creating {
                return Err(failed(format!(
                    "{database} was not created on {instance}. Open PenDevo's Databases page \
                     to see why, then run the command again."
                )));
            }
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(format!(
                "Creating {database} on {instance} did not end within {} s; it goes on in \
                 PenDevo. Run `pendevo db list {instance}` to see whether it is there.",
                timeout.as_secs()
            )));
        }
    }
}

/// Returns a new database with how a project connects to it, as Copy › .env lines gives it:
/// as the user made with it, or else as the user Copy › .env lines picks.
///
/// * `view` - the instance after the database was made.
/// * `database` - the database.
/// * `user` - the user made with it and its password, if any.
/// * `message` - what was done.
fn new_database(
    view: &InstanceView,
    database: &str,
    user: Option<(String, String)>,
    message: String,
) -> NewDatabase {
    let login = match user {
        Some((user, password)) => Login { user, password },
        None => login_for(&view.instance, Some(database), true),
    };
    let instance = &view.instance;
    NewDatabase {
        instance: view.name().to_owned(),
        engine: instance.engine.display_name().to_owned(),
        host: "127.0.0.1".to_owned(),
        port: instance.port.0,
        database: database.to_owned(),
        user: (!login.user.is_empty()).then(|| login.user.clone()),
        password: (!login.password.is_empty()).then(|| login.password.clone()),
        url: url(instance, &login, Some(database)),
        env_lines: env_lines(instance, &login, database),
        env: None,
        message,
    }
}

/// Writes the Laravel lines of a new database into the `.env` of a project, as
/// `pendevo db create --write-env` does (roadmap 22.9): `.env.example` is copied first when
/// there is no `.env`, and a changed `.env` is kept as `.env.bak`.
///
/// * `snapshot` - the snapshot after the database was made.
/// * `project` - the project whose `.env` is written.
/// * `created` - the new database; gets the `.env` written.
///
/// Returns why the file could not be written, if it could not.
pub(super) fn write_database_env(
    snapshot: &Snapshot,
    project: &str,
    created: &mut NewDatabase,
) -> Result<(), Failure> {
    let view = find_project(snapshot, project)?;
    let folder = view.project.folder.clone();
    let instance = find_instance(snapshot, &created.instance)?;
    let login = Login {
        user: created.user.clone().unwrap_or_default(),
        password: created.password.clone().unwrap_or_default(),
    };
    let connection = crate::templates::env_file::current_value(&folder, "DB_CONNECTION");
    let values = crate::templates::env_file::database_values(
        &instance.instance,
        &login,
        &created.database,
        connection.as_deref(),
    );
    let written = crate::templates::env_file::write_env(&folder, &values).map_err(|message| {
        failed(format!(
            "{} was created, but the .env was not written: {message} Put the lines below in it \
             by hand.",
            created.database
        ))
    })?;
    let backup = match &written.backup {
        Some(backup) => format!(" (the old one is kept as {})", backup.display()),
        None => String::new(),
    };
    created.message = format!(
        "{} Wrote {} to {}{backup}.",
        created.message,
        written.keys.join(", "),
        written.file.display()
    );
    created.env = Some(EnvPlan {
        file: written.file,
        from_example: written.from_example,
        backup: written.backup,
        keys: written.keys,
        written: true,
    });
    Ok(())
}

/// Returns the backup files of one database in a backup folder.
///
/// * `folder` - the instance's backup folder.
/// * `database` - the database.
fn backup_files(folder: &Path, database: &str) -> HashSet<PathBuf> {
    list_backups(folder)
        .into_iter()
        .filter(|backup| backup.database == database)
        .map(|backup| backup.path)
        .collect()
}

/// Returns the newest backup of a database that was not there before.
///
/// * `folder` - the instance's backup folder.
/// * `database` - the database.
/// * `before` - the backups that were there before the task.
fn new_backup(folder: &Path, database: &str, before: &HashSet<PathBuf>) -> Option<PathBuf> {
    // The list is newest first.
    list_backups(folder)
        .into_iter()
        .find(|backup| backup.database == database && !before.contains(&backup.path))
        .map(|backup| backup.path)
}

/// Checks the file an export writes: a name that says what it holds, a folder that exists,
/// and no file there yet.
///
/// * `file` - the file.
/// * `engine` - the instance's engine, which decides the kind of dump.
/// * `database` - the database, for the example name.
fn check_export_file(file: &Path, engine: Engine, database: &str) -> Result<(), Failure> {
    let suffix = backup_suffix(engine);
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !name.ends_with(suffix) {
        return Err(refused(format!(
            "An export is a backup, a {} dump compressed with gzip, so its file name ends in \
             {suffix}: for example {database}{suffix}.",
            if engine == Engine::Mongodb {
                "mongodump"
            } else {
                "SQL"
            }
        )));
    }
    if file.exists() {
        return Err(refused(format!(
            "{} exists already. Pick another file name, or delete it first.",
            file.display()
        )));
    }
    match file.parent() {
        Some(parent) if parent.is_dir() => Ok(()),
        Some(parent) => Err(refused(format!(
            "The folder {} does not exist. Create it first, or pick another file.",
            parent.display()
        ))),
        None => Err(refused(format!(
            "{} is not a file path. Give the file to write, such as D:\\dumps\\{database}{suffix}.",
            file.display()
        ))),
    }
}

/// Drops, backs up, imports or exports a database as the Databases page does, and waits for
/// the task to end.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `target` - the database and its instance.
/// * `request` - what to do.
/// * `timeout` - how long to wait.
///
/// Returns what was done, with the backup and the file, or why it was not done.
pub(super) fn database_task(
    core: &CoreHandle,
    snapshot: &Snapshot,
    target: &DatabaseTarget,
    request: &TaskRequest,
    timeout: Duration,
) -> Result<DatabaseTaskOutcome, Failure> {
    let view = choose_instance(snapshot, target)?;
    if let Some(reason) = not_running(view) {
        return Err(refused(reason));
    }
    let instance = view.name().to_owned();
    let database = target.database.clone();
    if !view.databases.iter().any(|known| known.name == database) {
        let hint = if matches!(
            request,
            TaskRequest::Import { .. } | TaskRequest::Restore { .. }
        ) {
            format!(" Create it first with `pendevo db create {database} --instance {instance}`.")
        } else {
            String::new()
        };
        return Err(Failure::new(
            FailureKind::NotFound,
            format!(
                "{instance} has no database named {database}. Run `pendevo db list {instance}` \
                 to see its databases.{hint}"
            ),
        ));
    }
    match request {
        TaskRequest::Export { file } => check_export_file(file, view.instance.engine, &database)?,
        TaskRequest::Import { file, .. } if !file.is_absolute() => {
            return Err(refused(format!(
                "{} is not a full path. Give the dump's full path.",
                file.display()
            )));
        }
        _ => {}
    }
    let import_user = import_user_of_request(view, &database, request)?;
    let mut warnings = if request.replaces() {
        running_projects_warnings(snapshot, &instance, &database)
    } else {
        Vec::new()
    };
    let folder = view.backups_folder.clone();
    let before = backup_files(&folder, &database);
    let current = core.snapshot();
    let notice_mark = newest_notice(&current);
    let command = match request {
        TaskRequest::Drop => Command::DropDatabase {
            instance: instance.clone(),
            name: database.clone(),
        },
        TaskRequest::Backup | TaskRequest::Export { .. } => Command::BackupDatabase {
            instance: instance.clone(),
            name: database.clone(),
        },
        TaskRequest::Import {
            file,
            backup_first,
            drop_tables,
            quick,
            user: _,
        } => Command::ImportDatabase {
            instance: instance.clone(),
            database: database.clone(),
            source: ImportSource::File(file.clone()),
            backup_first: *backup_first,
            drop_tables: *drop_tables,
            trial_load: !*quick,
            user: import_user,
        },
        TaskRequest::Restore { file, quick, .. } => Command::ImportDatabase {
            instance: instance.clone(),
            database: database.clone(),
            source: ImportSource::Backup(file.clone()),
            backup_first: true,
            drop_tables: true,
            trial_load: !*quick,
            user: import_user,
        },
    };
    // Sent with a request id: the watch follows only the task this command started, never one
    // the app started meanwhile for the same database (roadmap 42.5).
    let (sent, command) = command.tracked();
    core.send(command);
    let watch = TaskWatch {
        request: sent,
        instance: &instance,
        database: &database,
        drop: matches!(request, TaskRequest::Drop),
        import: matches!(
            request,
            TaskRequest::Import { .. } | TaskRequest::Restore { .. }
        ),
        notice_mark,
        what: request.what(&database),
    };
    let (success, collation_changes) = watch.wait(core, timeout)?;
    warnings.extend(collation_warning(&instance, &collation_changes));
    // A drop makes no backup (roadmap 42.6a): a backup made meanwhile by the app is not its own.
    let backup = if matches!(request, TaskRequest::Drop) {
        None
    } else {
        new_backup(&folder, &database, &before)
    };
    let backup_text = backup
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| folder.display().to_string());
    let mut outcome = DatabaseTaskOutcome {
        action: request.word().to_owned(),
        instance: instance.clone(),
        database: database.clone(),
        message: String::new(),
        backup: backup.clone(),
        file: None,
        undo: Vec::new(),
        warnings,
    };
    let undoable = matches!(
        request,
        TaskRequest::Import { .. } | TaskRequest::Restore { .. }
    );
    if let Some(made) = backup.as_ref().filter(|_| undoable) {
        outcome
            .undo
            .push(restore_command(&instance, &database, made));
    }
    outcome.message = match request {
        TaskRequest::Drop => format!("Dropped {database} from {instance}. No backup was made."),
        TaskRequest::Restore { file, quick, .. } => {
            outcome.file = Some(file.clone());
            let checks = if *quick {
                "The file was checked first"
            } else {
                "The file was checked and loaded into a temporary database first"
            };
            format!(
                "Restored {database} on {instance} from {}. {checks}, and PenDevo backed {database} up before replacing it: {backup_text}.",
                file.display()
            )
        }
        TaskRequest::Backup => format!("Backed up {database} on {instance} to {backup_text}."),
        TaskRequest::Import { file, .. } => {
            outcome.file = Some(file.clone());
            // The core's notice names the backup by file name; the full path follows below.
            let done = success
                .map(|text| match text.split_once(" Backup made first:") {
                    Some((before, _)) => before.to_owned(),
                    None => text,
                })
                .unwrap_or_else(|| format!("Imported {} into {database}.", file.display()));
            match &backup {
                Some(path) => format!("{done} Backup made first: {}.", path.display()),
                None => done,
            }
        }
        TaskRequest::Export { file } => {
            let Some(made) = &backup else {
                return Err(failed(format!(
                    "The backup of {database} ended, but its file is not in {}. Run the \
                     command again.",
                    folder.display()
                )));
            };
            std::fs::copy(made, file).map_err(|error| {
                failed(format!(
                    "The backup {} was made, but it could not be copied to {}: {error}. Copy it \
                     yourself, or pick another file.",
                    made.display(),
                    file.display()
                ))
            })?;
            outcome.file = Some(file.clone());
            format!(
                "Exported {database} on {instance} to {}. PenDevo keeps its own backup: {}.",
                file.display(),
                made.display()
            )
        }
    };
    Ok(outcome)
}

/// Returns a warning for each running project whose Start with names the instance: it may be
/// using the database that is about to be replaced or dropped.
///
/// * `snapshot` - the snapshot.
/// * `instance` - the instance.
/// * `database` - the database.
fn running_projects_warnings(snapshot: &Snapshot, instance: &str, database: &str) -> Vec<String> {
    snapshot
        .running_projects_on(instance)
        .into_iter()
        .map(|name| {
            format!(
                "{name} is running and starts with {instance}, so it may be using {database}. \
                 Stop it first (`pendevo stop {name}`) when it writes to {database}."
            )
        })
        .collect()
}

/// Chooses the user an import or a restore runs as (roadmap 34.5): the one named with
/// `--user`, or the only user of the database. It is chosen here, so the command fails at
/// once with the choices instead of as a task.
///
/// * `view` - the instance with its users.
/// * `database` - the target database.
/// * `request` - the task asked for.
///
/// Returns the user (`None` for other tasks and on MongoDB), or a refusal that names the
/// users to pick from or says to create one.
fn import_user_of_request(
    view: &InstanceView,
    database: &str,
    request: &TaskRequest,
) -> Result<Option<String>, Failure> {
    let requested = match request {
        TaskRequest::Import { user, .. } | TaskRequest::Restore { user, .. } => user.as_deref(),
        _ => return Ok(None),
    };
    if view.instance.engine == Engine::Mongodb {
        // mongorestore always runs as pendevo_admin: a user named is refused, not ignored
        // (roadmap 42.7).
        if let Some(user) = requested {
            return Err(refused(format!(
                "--user does not go with MongoDB: {} imports and restores as pendevo_admin, so \
                 {user} would not be used. Leave out --user.",
                view.name()
            )));
        }
        return Ok(None);
    }
    choose_import_user(&view.instance, database, requested)
        .map(Some)
        .map_err(|refused_user| {
            let pick = match &refused_user {
                NoImportUser::Several(names) => {
                    format!("Pick one with --user, for example `--user {}`.", names[0])
                }
                _ => String::new(),
            };
            refused(refused_user.message(database, &pick))
        })
}

/// Restores a backup into a database with the safety layers (roadmap 22.7a), as Restore on
/// the Backups card does, and waits for the end.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `target` - the database and its instance.
/// * `source` - the newest backup, or a file name of `pendevo db backups` or a path.
/// * `quick` - skip the trial load.
/// * `user` - the user the file runs as (`--user`), or `None` for the only one.
/// * `timeout` - how long to wait.
///
/// Returns what was done, with the backup made first and the undo command.
pub(super) fn restore_database(
    core: &CoreHandle,
    snapshot: &Snapshot,
    target: &DatabaseTarget,
    source: &RestoreSource,
    quick: bool,
    user: Option<String>,
    timeout: Duration,
) -> Result<DatabaseTaskOutcome, Failure> {
    let view = choose_instance(snapshot, target)?;
    let file = restore_file(view, &target.database, source)?;
    database_task(
        core,
        snapshot,
        target,
        &TaskRequest::Restore { file, quick, user },
        timeout,
    )
}

/// Finds the file a restore loads: the newest backup of the database, a file name in the
/// instance's backup folder, or a path.
///
/// * `view` - the instance.
/// * `database` - the database.
/// * `source` - what the command named.
///
/// Returns the file, or a not-found failure that says how to list the backups.
fn restore_file(
    view: &InstanceView,
    database: &str,
    source: &RestoreSource,
) -> Result<PathBuf, Failure> {
    let instance = view.name();
    let folder = &view.backups_folder;
    let file = match source {
        RestoreSource::Latest => list_backups(folder)
            .into_iter()
            .find(|backup| backup.database == database)
            .map(|backup| backup.path)
            .ok_or_else(|| {
                Failure::new(
                    FailureKind::NotFound,
                    format!(
                        "There is no backup of {database} on {instance} yet. Run \
                         `pendevo db backups --instance {instance}` to see the backups there are."
                    ),
                )
            })?,
        RestoreSource::File { typed, path } => {
            let bare = !typed.contains(['\\', '/']);
            let in_folder = folder.join(typed);
            if bare && in_folder.is_file() {
                in_folder
            } else if path.is_file() {
                path.clone()
            } else {
                return Err(Failure::new(
                    FailureKind::NotFound,
                    format!(
                        "{typed} is neither a backup of {instance} nor a file. Run \
                         `pendevo db backups {database} --instance {instance}` to see the \
                         backups, or give the dump's path."
                    ),
                ));
            }
        }
    };
    // A backup of another database is refused; a dump from elsewhere is still taken
    // (roadmap 42.7).
    let other = list_backups(folder)
        .into_iter()
        .find(|backup| backup.path == file && backup.database != database);
    if let Some(backup) = other {
        return Err(Failure::new(
            FailureKind::Refused,
            format!(
                "{} is a backup of {}, not of {database}, so nothing was restored. Run \
                 `pendevo db backups {database} --instance {instance}` to see the backups of \
                 {database}, or import that file on purpose with `pendevo db import {database} \
                 \"{}\" --yes`.",
                file_name(&file),
                backup.database,
                file.display()
            ),
        ));
    }
    Ok(file)
}

/// Returns a file's name, or the whole path when it has none.
///
/// * `path` - the file.
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Returns a backup's kind as the JSON gives it: `manual`, `before_drop`, `before_import` or
/// `before_restore`.
///
/// * `reason` - the backup's reason.
fn kind_word(reason: crate::api::BackupReason) -> String {
    reason.tag().replace('-', "_")
}

/// Builds the answer of `pendevo db backups`: the backups in the instance's backup folder,
/// of one database or of all, newest first. The instance need not run.
///
/// * `snapshot` - the snapshot.
/// * `instance` - the instance named, if any.
/// * `project` - the project of the command's folder, if any.
/// * `database` - one database, or `None` for all.
pub(super) fn database_backups(
    snapshot: &Snapshot,
    instance: Option<&str>,
    project: Option<&str>,
    database: Option<&str>,
) -> Result<BackupList, Failure> {
    let view = choose_instance_of(snapshot, instance, project)?;
    let backups = list_backups(&view.backups_folder)
        .into_iter()
        .filter(|backup| database.is_none_or(|wanted| wanted == backup.database))
        .map(|backup| {
            let file = backup
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            BackupEntry {
                database: backup.database,
                kind: backup.reason.map(kind_word),
                time: backup_time(&file).unwrap_or_default(),
                made_ms: backup.made_ms,
                size_bytes: backup.size_bytes,
                file,
                path: backup.path,
            }
        })
        .collect();
    Ok(BackupList {
        instance: view.name().to_owned(),
        engine: view.instance.engine.display_name().to_owned(),
        folder: view.backups_folder.clone(),
        database: database.map(str::to_owned),
        backups,
    })
}

/// Deletes one backup file as Delete on the Backups card does, and waits until it is gone.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `instance` - the instance named, if any.
/// * `project` - the project of the command's folder, if any.
/// * `typed` - the file as typed: a file name of `pendevo db backups`, or a path.
/// * `path` - the same as a full path.
/// * `timeout` - how long to wait.
///
/// Returns the deleted file, or why it was not deleted.
pub(super) fn delete_backup(
    core: &CoreHandle,
    snapshot: &Snapshot,
    instance: Option<&str>,
    project: Option<&str>,
    typed: &str,
    path: &Path,
    timeout: Duration,
) -> Result<DeletedBackup, Failure> {
    let view = choose_instance_of(snapshot, instance, project)?;
    let name = view.name().to_owned();
    let folder = &view.backups_folder;
    let bare = !typed.contains(['\\', '/']);
    let file = if bare {
        folder.join(typed)
    } else {
        path.to_path_buf()
    };
    if file.parent() != Some(folder.as_path()) {
        return Err(refused(format!(
            "{} is not in {}: only PenDevo's backups of {name} are deleted here.",
            file.display(),
            folder.display()
        )));
    }
    if !file.is_file() {
        return Err(Failure::new(
            FailureKind::NotFound,
            format!(
                "There is no backup {typed} of {name}. Run `pendevo db backups --instance {name}` \
                 to see them."
            ),
        ));
    }
    let file_name = file
        .file_name()
        .map(|file_name| file_name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mark = newest_notice(&core.snapshot());
    core.send(Command::DeleteBackup {
        instance: name.clone(),
        path: file.clone(),
    });
    let deadline = crate::command_pipe::deadline_after(timeout);
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if !file.exists() {
            return Ok(DeletedBackup {
                instance: name,
                path: file,
                message: format!("Deleted the backup {file_name}."),
            });
        }
        let notices = notices_after(&snapshot, mark);
        if let Some(notice) = notices
            .iter()
            .rev()
            .find(|notice| notice.level == NoticeLevel::Error && notice.text.contains(&file_name))
        {
            return Err(failed(format!(
                "{} Fix the cause, then run the command again.",
                notice.text
            )));
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(format!(
                "Deleting {file_name} did not end within {} s. Run `pendevo db backups --instance {name}` to see whether it is gone.",
                timeout.as_secs()
            )));
        }
    }
}

/// The task a database request follows.
struct TaskWatch<'a> {
    instance: &'a str,
    database: &'a str,
    /// An Import task; otherwise a Drop database task with `drop`, or a Backup task (a
    /// backup or an export).
    import: bool,
    /// A Drop database task.
    drop: bool,
    /// The command's request id: only a task it started is followed.
    request: u64,
    /// The newest notice's id before the command was sent.
    notice_mark: u64,
    /// The task in messages: "the backup of shop".
    what: String,
}

impl TaskWatch<'_> {
    /// Returns whether a task kind is the one followed.
    ///
    /// * `kind` - the task's kind.
    fn matches(&self, kind: &TaskKind) -> bool {
        match kind {
            TaskKind::Backup { instance, database } => {
                !self.import && !self.drop && instance == self.instance && database == self.database
            }
            TaskKind::DropDatabase { instance, database } => {
                self.drop && instance == self.instance && database == self.database
            }
            TaskKind::Import {
                instance, database, ..
            } => self.import && instance == self.instance && database == self.database,
            _ => false,
        }
    }

    /// Waits until the task ends.
    ///
    /// * `core` - the handle to the engine.
    /// * `timeout` - how long to wait.
    ///
    /// Returns the success notice of an import, if one came, with the collations the import
    /// mapped (roadmap 42.7), or why the task failed, was refused or did not end in time.
    fn wait(
        &self,
        core: &CoreHandle,
        timeout: Duration,
    ) -> Result<(Option<String>, Vec<String>), Failure> {
        let deadline = crate::command_pipe::deadline_after(timeout);
        loop {
            std::thread::sleep(POLL);
            let snapshot = core.snapshot();
            if snapshot.closing.is_some() {
                return Err(closing_failure());
            }
            let notices = notices_after(&snapshot, self.notice_mark);
            let outcome = snapshot.request_outcome(self.request);
            let task = outcome.and_then(|outcome| {
                snapshot
                    .tasks
                    .iter()
                    .find(|task| outcome.tasks.contains(&task.id) && self.matches(&task.kind))
            });
            match task.map(|task| &task.state) {
                Some(TaskState::Running) => {}
                Some(TaskState::Done) => {
                    let success = notices
                        .iter()
                        .rev()
                        .find(|notice| {
                            notice.level == NoticeLevel::Success
                                && notice.text.contains(self.database)
                        })
                        .map(|notice| notice.text.clone());
                    let changes = match task.map(|task| &task.kind) {
                        Some(TaskKind::Import {
                            collation_changes, ..
                        }) => collation_changes.clone(),
                        _ => Vec::new(),
                    };
                    return Ok((success, changes));
                }
                Some(TaskState::Failed { message }) => {
                    return Err(failed(format!(
                        "{} failed: {message} Fix the cause, then run the command again; \
                         `pendevo logs {}` shows the server's log.",
                        capitalize(&self.what),
                        self.instance
                    )));
                }
                Some(TaskState::Cancelled) => {
                    return Err(failed(format!(
                        "{} was cancelled in PenDevo. Run the command again to do it.",
                        capitalize(&self.what)
                    )));
                }
                None => {
                    if let Some(outcome) = outcome.filter(|outcome| outcome.tasks.is_empty()) {
                        return Err(refused(outcome.refused.clone().unwrap_or_else(|| {
                            format!("PenDevo did not start {}.", self.what)
                        })));
                    }
                }
            }
            if crate::command_pipe::time_is_up(deadline) {
                return Err(still_running(format!(
                    "{} did not end within {} s; it goes on in PenDevo. Run the command with a \
                     longer --timeout next time, and see PenDevo's task list for its end.",
                    capitalize(&self.what),
                    timeout.as_secs()
                )));
            }
        }
    }
}

/// Returns the warning about the collations an import mapped, as the Import dialog shows
/// them (roadmap 42.7); `None` when it mapped none.
///
/// * `instance` - the instance.
/// * `changes` - "from → to" for each mapped collation.
fn collation_warning(instance: &str, changes: &[String]) -> Option<String> {
    if changes.is_empty() {
        return None;
    }
    Some(format!(
        "{instance} does not have every collation the file uses, so the import mapped them: \
         {}.",
        changes.join(", ")
    ))
}

/// Returns a text with its first letter in upper case.
///
/// * `text` - the text.
fn capitalize(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ConnectionDetails, DatabaseInfo, ProcessState, ProjectStatus, ProjectView};
    use crate::databases::instance::Instance;
    use crate::ports::Port;
    use crate::project::tests::php_project;

    fn instance(name: &str, engine: Engine, status: InstanceStatus) -> InstanceView {
        let instance = Instance {
            pinned_build: None,
            name: name.to_owned(),
            engine,
            version: "8.4.7".to_owned(),
            port: Port(3307),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        InstanceView {
            connection: ConnectionDetails::for_instance(&instance, &[]),
            instance,
            state: ProcessState::Stopped,
            pid: None,
            disk_bytes: None,
            databases: vec![DatabaseInfo {
                name: "shop".to_owned(),
                size_bytes: 2048,
                last_backup_ms: None,
            }],
            creating: Vec::new(),
            dropping: Vec::new(),
            busy: None,
            queued: false,
            status,
            logs: Vec::new(),
            backups: Vec::new(),
            backups_read: false,
            backups_folder: PathBuf::new(),
            started_ms: None,
            override_file: PathBuf::new(),
            linked_by: Vec::new(),
            indexes: Vec::new(),
            search_key: None,
            start_line: None,
            start_error: None,
        }
    }

    fn project(name: &str, start_with: &[&str]) -> ProjectView {
        let mut project = php_project(name, 8080, 9100);
        project.start_with = start_with.iter().map(|name| (*name).to_owned()).collect();
        ProjectView {
            waiting_for: None,
            failed_link: None,
            http: Default::default(),
            problems: Vec::new(),
            code_removal: None,
            live: None,
            project,
            status: ProjectStatus::Stopped,
            processes: Vec::new(),
            error: None,
            progress: None,
            suggestion: None,
            terminal_process: None,
            warning: None,
            local_url: None,
            last_started_ms: None,
            busy: false,
            log_folder: PathBuf::new(),
            framework: None,
            folder_info: Default::default(),
            newer_installed: Vec::new(),
            has_htaccess: false,
            url_rewriting: None,
            share: None,
            missing_builds: Vec::new(),
            vite_hot: false,
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            instances: vec![
                instance("mysql-8.4", Engine::Mysql, InstanceStatus::Running),
                instance("pg-18", Engine::Postgresql, InstanceStatus::Stopped),
                instance("redis-8", Engine::Redis, InstanceStatus::Running),
                instance("meili", Engine::Meilisearch, InstanceStatus::Running),
            ],
            projects: vec![
                project("shop", &["redis-8", "mysql-8.4"]),
                project("cache-only", &["redis-8"]),
                project("both", &["mysql-8.4", "pg-18"]),
            ],
            ..Snapshot::default()
        }
    }

    fn target(instance: Option<&str>, project: Option<&str>) -> DatabaseTarget {
        DatabaseTarget {
            database: "shop".to_owned(),
            instance: instance.map(str::to_owned),
            project: project.map(str::to_owned),
        }
    }

    #[test]
    fn the_list_has_the_instances_with_databases_and_how_to_start_a_stopped_one() {
        let list = database_list(&snapshot(), None).unwrap();
        let names: Vec<&str> = list.instances.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["mysql-8.4", "pg-18"]);
        let mysql = &list.instances[0];
        assert_eq!(mysql.status, "running");
        assert_eq!(mysql.databases[0].name, "shop");
        assert_eq!(mysql.databases[0].size_bytes, 2048);
        assert!(mysql.note.is_none());
        let postgres = &list.instances[1];
        assert!(
            postgres.databases.is_empty(),
            "a stopped instance lists nothing"
        );
        assert_eq!(
            postgres.note.as_deref(),
            Some("pg-18 is stopped. Run `pendevo start pg-18`, then run the command again.")
        );

        let one = database_list(&snapshot(), Some("MYSQL-8.4")).unwrap();
        assert_eq!(one.instances.len(), 1);
        let redis = database_list(&snapshot(), Some("redis-8")).unwrap_err();
        assert_eq!(redis.kind, FailureKind::Refused);
        assert!(
            redis.message.contains("Redis has no databases"),
            "{}",
            redis.message
        );
        let meili = database_list(&snapshot(), Some("meili")).unwrap_err();
        assert!(
            meili.message.contains("indexes, not databases"),
            "{}",
            meili.message
        );
        let missing = database_list(&snapshot(), Some("nope")).unwrap_err();
        assert_eq!(missing.kind, FailureKind::NotFound);
        assert!(
            missing.message.contains("pendevo db list"),
            "{}",
            missing.message
        );
    }

    #[test]
    fn the_instance_is_the_one_named_or_the_projects_only_database_instance() {
        let snapshot = snapshot();
        let pick = |instance, project| choose_instance(&snapshot, &target(instance, project));
        assert_eq!(pick(Some("pg-18"), Some("shop")).unwrap().name(), "pg-18");
        // Redis in the Start with is not a choice.
        assert_eq!(pick(None, Some("shop")).unwrap().name(), "mysql-8.4");

        let none = pick(None, Some("cache-only")).unwrap_err();
        assert_eq!(none.kind, FailureKind::Refused);
        assert!(
            none.message
                .contains("cache-only starts with no MySQL, MariaDB, PostgreSQL or MongoDB")
                && none.message.contains("--instance NAME")
                && none.message.contains("choices: mysql-8.4, pg-18"),
            "{}",
            none.message
        );
        let several = pick(None, Some("both")).unwrap_err();
        assert!(
            several
                .message
                .contains("several database instances (mysql-8.4, pg-18)"),
            "{}",
            several.message
        );
        let redis = pick(Some("redis-8"), None).unwrap_err();
        assert!(redis.message.contains("Redis"), "{}", redis.message);
        assert!(pick(None, None).unwrap_err().message.contains("--instance"));
        assert_eq!(
            pick(None, Some("gone")).unwrap_err().kind,
            FailureKind::NotFound
        );
    }

    /// A temporary backup folder with backups of shop and blog, newest last written.
    fn backup_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "pendevo-pipe-backups-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for file in [
            "shop-2026-12-01-0900-manual.sql.gz",
            "blog-2026-12-02-0900-before-drop.sql.gz",
            "shop-2026-12-05-0930-before-restore.sql.gz",
        ] {
            std::fs::write(folder.join(file), b"x").unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::write(folder.join("notes.txt"), b"x").unwrap();
        folder
    }

    #[test]
    fn backups_are_listed_with_their_time_kind_and_path() {
        let folder = backup_folder("list");
        let mut snapshot = snapshot();
        snapshot.instances[0].backups_folder = folder.clone();
        let list = database_backups(&snapshot, Some("mysql-8.4"), None, Some("shop")).unwrap();
        assert_eq!(list.instance, "mysql-8.4");
        assert_eq!(list.folder, folder);
        let rows: Vec<(&str, Option<&str>, &str)> = list
            .backups
            .iter()
            .map(|backup| {
                (
                    backup.file.as_str(),
                    backup.kind.as_deref(),
                    backup.time.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "shop-2026-12-05-0930-before-restore.sql.gz",
                    Some("before_restore"),
                    "2026-12-05 09:30"
                ),
                (
                    "shop-2026-12-01-0900-manual.sql.gz",
                    Some("manual"),
                    "2026-12-01 09:00"
                ),
            ]
        );
        // Without a database: every backup; without --instance: the project's instance,
        // stopped or not.
        let all = database_backups(&snapshot, None, Some("shop"), None).unwrap();
        assert_eq!(all.backups.len(), 3);
        let redis = database_backups(&snapshot, Some("redis-8"), None, None).unwrap_err();
        assert_eq!(redis.kind, FailureKind::Refused);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The collations an import mapped come back as a warning (roadmap 42.7).
    #[test]
    fn mapped_collations_are_reported() {
        assert_eq!(collation_warning("mariadb-11", &[]), None);
        let warning = collation_warning(
            "mariadb-11",
            &["utf8mb4_0900_ai_ci → utf8mb4_unicode_ci".to_owned()],
        )
        .unwrap();
        assert!(
            warning.ends_with("mapped them: utf8mb4_0900_ai_ci → utf8mb4_unicode_ci."),
            "{warning}"
        );
    }

    /// `pendevo db create` makes a user named after the database by default, as Create
    /// database does; the one named, or none with --no-user (roadmap 42.7).
    #[test]
    fn db_create_makes_a_user_by_default() {
        let mysql = instance("mysql-8.4", Engine::Mysql, InstanceStatus::Running).instance;
        let request = |user: Option<&'static str>, default_user: bool| NewDatabaseRequest {
            charset: None,
            collation: None,
            user,
            password: None,
            default_user,
        };
        assert_eq!(new_user(&request(None, true), &mysql, "shop"), Some("shop"));
        assert_eq!(
            new_user(&request(Some("shop_app"), true), &mysql, "shop"),
            Some("shop_app")
        );
        assert_eq!(new_user(&request(None, false), &mysql, "shop"), None);
        // MongoDB with authentication off gets none: nobody signs in.
        let mut mongo = instance("mongodb-8", Engine::Mongodb, InstanceStatus::Running).instance;
        mongo.config.auth = false;
        assert_eq!(new_user(&request(None, true), &mongo, "shop"), None);
    }

    #[test]
    fn a_restore_takes_the_newest_backup_a_backup_name_or_a_path() {
        let folder = backup_folder("restore");
        let mut view = instance("mysql-8.4", Engine::Mysql, InstanceStatus::Running);
        view.backups_folder = folder.clone();
        let latest = restore_file(&view, "shop", &RestoreSource::Latest).unwrap();
        assert_eq!(
            latest,
            folder.join("shop-2026-12-05-0930-before-restore.sql.gz")
        );
        let by_name = RestoreSource::File {
            typed: "shop-2026-12-01-0900-manual.sql.gz".to_owned(),
            path: PathBuf::from("C:\\elsewhere\\shop-2026-12-01-0900-manual.sql.gz"),
        };
        assert_eq!(
            restore_file(&view, "shop", &by_name).unwrap(),
            folder.join("shop-2026-12-01-0900-manual.sql.gz")
        );
        let outside = folder.join("notes.txt");
        let by_path = RestoreSource::File {
            typed: outside.display().to_string(),
            path: outside.clone(),
        };
        assert_eq!(restore_file(&view, "shop", &by_path).unwrap(), outside);
        // A backup of another database is refused, by name or by path (roadmap 42.7).
        let blog = "blog-2026-12-02-0900-before-drop.sql.gz";
        for typed in [blog.to_owned(), folder.join(blog).display().to_string()] {
            let other = RestoreSource::File {
                typed: typed.clone(),
                path: folder.join(blog),
            };
            let refused = restore_file(&view, "shop", &other).unwrap_err();
            assert_eq!(refused.kind, FailureKind::Refused, "{typed}");
            assert!(
                refused
                    .message
                    .contains("is a backup of blog, not of shop, so nothing was restored"),
                "{}",
                refused.message
            );
        }
        let none = restore_file(&view, "orders", &RestoreSource::Latest).unwrap_err();
        assert_eq!(none.kind, FailureKind::NotFound);
        assert!(
            none.message.contains("no backup of orders"),
            "{}",
            none.message
        );
        let missing = RestoreSource::File {
            typed: "gone.sql.gz".to_owned(),
            path: folder.join("sub").join("gone.sql.gz"),
        };
        let missing = restore_file(&view, "shop", &missing).unwrap_err();
        assert_eq!(missing.kind, FailureKind::NotFound);
        assert!(
            missing.message.contains("pendevo db backups shop"),
            "{}",
            missing.message
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A drop, a restore or an import that drops tables warns about a running project that
    /// starts with the instance.
    #[test]
    fn a_running_project_on_the_instance_is_named_in_a_warning() {
        let mut snapshot = snapshot();
        assert!(running_projects_warnings(&snapshot, "mysql-8.4", "shop").is_empty());
        snapshot.projects[0].status = ProjectStatus::Running;
        let warnings = running_projects_warnings(&snapshot, "mysql-8.4", "shop");
        assert_eq!(
            warnings,
            [
                "shop is running and starts with mysql-8.4, so it may be using shop. Stop it first (`pendevo stop shop`) when it writes to shop."
            ]
        );
        assert!(running_projects_warnings(&snapshot, "pg-18", "shop").is_empty());
        assert!(TaskRequest::Drop.replaces());
        assert!(!TaskRequest::Backup.replaces());
        let plain = TaskRequest::Import {
            file: PathBuf::new(),
            backup_first: true,
            drop_tables: false,
            quick: false,
            user: None,
        };
        assert!(!plain.replaces());
    }

    /// `pendevo db import` and `db restore` run as the user named with `--user`, or the only
    /// user of the database; none or several fail at once and say what to do (roadmap 34.5).
    #[test]
    fn an_import_runs_as_the_user_named_or_the_only_one() {
        use crate::databases::admin::Access;
        use crate::databases::instance::DbUser;
        let user = |name: &str, access: Access| DbUser {
            name: name.to_owned(),
            password: crate::databases::secret::Secret::protect("Pass-123").unwrap(),
            access,
        };
        let shop = || Access::Databases(vec!["shop".to_owned()]);
        let import = |user: Option<&str>| TaskRequest::Import {
            file: PathBuf::from("C:\\dumps\\shop.sql"),
            backup_first: true,
            drop_tables: false,
            quick: false,
            user: user.map(str::to_owned),
        };
        let restore = |user: Option<&str>| TaskRequest::Restore {
            file: PathBuf::from("C:\\dumps\\shop.sql.gz"),
            quick: false,
            user: user.map(str::to_owned),
        };
        let mut view = instance("mysql-8.4", Engine::Mysql, InstanceStatus::Running);
        view.instance.users = vec![user("admin_all", Access::All)];
        let nobody = import_user_of_request(&view, "shop", &import(None)).unwrap_err();
        assert_eq!(nobody.kind, FailureKind::Refused);
        assert!(
            nobody
                .message
                .contains("Create a user with access to shop first"),
            "{}",
            nobody.message
        );
        let all = import_user_of_request(&view, "shop", &restore(Some("admin_all"))).unwrap_err();
        assert!(
            all.message.contains("has access to all databases"),
            "{}",
            all.message
        );

        view.instance.users.push(user("shop_user", shop()));
        assert_eq!(
            import_user_of_request(&view, "shop", &import(None)).unwrap(),
            Some("shop_user".to_owned())
        );
        assert_eq!(
            import_user_of_request(&view, "shop", &restore(None)).unwrap(),
            Some("shop_user".to_owned())
        );

        view.instance.users.push(user("shop_reader", shop()));
        let several = import_user_of_request(&view, "shop", &restore(None)).unwrap_err();
        assert_eq!(
            several.message,
            "Several users can open shop: shop_reader, shop_user. Pick one with --user, for example `--user shop_reader`."
        );
        assert_eq!(
            import_user_of_request(&view, "shop", &import(Some("shop_user"))).unwrap(),
            Some("shop_user".to_owned())
        );
        let root = import_user_of_request(&view, "shop", &import(Some("root"))).unwrap_err();
        assert!(root.message.starts_with("root has access to all databases"));
        // Other tasks and MongoDB need no user.
        assert_eq!(
            import_user_of_request(&view, "shop", &TaskRequest::Backup).unwrap(),
            None
        );
        view.instance.engine = Engine::Mongodb;
        view.instance.users.clear();
        assert_eq!(
            import_user_of_request(&view, "shop", &import(None)).unwrap(),
            None
        );
        // A user named on MongoDB is refused, not ignored (roadmap 42.7).
        let mongo = import_user_of_request(&view, "shop", &restore(Some("app"))).unwrap_err();
        assert_eq!(mongo.kind, FailureKind::Refused);
        assert!(
            mongo.message.contains("--user does not go with MongoDB"),
            "{}",
            mongo.message
        );
    }

    #[test]
    fn an_instance_that_does_not_run_says_how_to_start_it() {
        let mut view = instance("mysql-8.4", Engine::Mysql, InstanceStatus::Crashed);
        let crashed = not_running(&view).unwrap();
        assert!(crashed.contains("`pendevo logs mysql-8.4`"), "{crashed}");
        view.status = InstanceStatus::Starting;
        let starting = not_running(&view).unwrap();
        assert!(starting.starts_with("mysql-8.4 is starting."), "{starting}");
        view.status = InstanceStatus::Running;
        assert!(not_running(&view).is_none());
    }

    #[test]
    fn an_export_file_says_what_it_holds_and_is_new() {
        let folder = std::env::temp_dir().join(format!("pendevo-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let check = |name: &str, engine| check_export_file(&folder.join(name), engine, "shop");
        assert!(check("shop.sql.gz", Engine::Mysql).is_ok());
        assert!(check("SHOP.SQL.GZ", Engine::Postgresql).is_ok());
        assert!(check("shop.archive.gz", Engine::Mongodb).is_ok());
        let plain = check("shop.sql", Engine::Mysql).unwrap_err();
        assert!(
            plain.message.contains("for example shop.sql.gz"),
            "{}",
            plain.message
        );
        let mongo = check("shop.sql.gz", Engine::Mongodb).unwrap_err();
        assert!(mongo.message.contains(".archive.gz"), "{}", mongo.message);
        std::fs::write(folder.join("taken.sql.gz"), "x").unwrap();
        let taken = check("taken.sql.gz", Engine::Mysql).unwrap_err();
        assert!(
            taken.message.contains("exists already"),
            "{}",
            taken.message
        );
        let nowhere = check_export_file(
            &folder.join("missing").join("shop.sql.gz"),
            Engine::Mysql,
            "shop",
        )
        .unwrap_err();
        assert!(
            nowhere.message.contains("does not exist"),
            "{}",
            nowhere.message
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_watch_follows_only_its_own_kind_of_task() {
        let watch = TaskWatch {
            instance: "mysql-8.4",
            database: "shop",
            import: false,
            drop: false,
            request: 0,
            notice_mark: 0,
            what: "the backup of shop".to_owned(),
        };
        let backup = TaskKind::Backup {
            instance: "mysql-8.4".to_owned(),
            database: "shop".to_owned(),
        };
        let other = TaskKind::Backup {
            instance: "mysql-8.4".to_owned(),
            database: "blog".to_owned(),
        };
        let import = TaskKind::Import {
            instance: "mysql-8.4".to_owned(),
            database: "shop".to_owned(),
            file: "shop.sql".to_owned(),
            collation_changes: Vec::new(),
        };
        assert!(watch.matches(&backup));
        assert!(!watch.matches(&other));
        assert!(!watch.matches(&import));
        let watch = TaskWatch {
            import: true,
            ..watch
        };
        assert!(watch.matches(&import));
        assert!(!watch.matches(&backup));
        assert_eq!(capitalize("the import into shop"), "The import into shop");
    }

    /// A watch follows only the task its own request started: a backup of the same database
    /// the app started is not taken for it, and a refusal is its own (roadmap 42.5).
    #[test]
    fn a_watch_follows_only_the_task_its_request_started() {
        use crate::api::{RequestOutcome, Task};
        let backup = |id, state| Task {
            id,
            kind: TaskKind::Backup {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
            },
            step: String::new(),
            done_bytes: 0,
            total_bytes: None,
            state,
        };
        let watch = TaskWatch {
            instance: "mysql-8.4",
            database: "shop",
            import: false,
            drop: false,
            request: 7,
            notice_mark: 0,
            what: "the backup of shop".to_owned(),
        };
        let wait = |snapshot: Snapshot| {
            let (sender, _receiver) = std::sync::mpsc::channel();
            let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(snapshot)));
            watch.wait(&CoreHandle::new(sender, slot), Duration::from_millis(300))
        };

        // The app's backup failed; this command's own backup is done.
        let mut snapshot = Snapshot {
            tasks: vec![
                backup(
                    5,
                    TaskState::Failed {
                        message: "disk full".to_owned(),
                    },
                ),
                backup(9, TaskState::Done),
            ],
            requests: vec![RequestOutcome {
                request: 7,
                tasks: vec![9],
                refused: None,
            }],
            ..Snapshot::default()
        };
        assert!(wait(snapshot.clone()).is_ok());

        // Its own task failed while the app's is done.
        snapshot.tasks = vec![
            backup(5, TaskState::Done),
            backup(
                9,
                TaskState::Failed {
                    message: "disk full".to_owned(),
                },
            ),
        ];
        let failure = wait(snapshot.clone()).unwrap_err();
        assert!(failure.message.contains("disk full"), "{}", failure.message);

        // Refused: no task, the engine's own words.
        snapshot.requests = vec![RequestOutcome {
            request: 7,
            tasks: Vec::new(),
            refused: Some("shop is being backed up already.".to_owned()),
        }];
        let failure = wait(snapshot.clone()).unwrap_err();
        assert_eq!(failure.kind, FailureKind::Refused);
        assert_eq!(failure.message, "shop is being backed up already.");

        // Not taken yet: an app's running backup is not followed, the wait runs out.
        snapshot.requests.clear();
        snapshot.tasks = vec![backup(5, TaskState::Done)];
        let failure = wait(snapshot).unwrap_err();
        assert_eq!(failure.kind, FailureKind::StillRunning);
    }
}
