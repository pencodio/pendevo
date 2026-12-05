//! The `pendevo db` commands over the command pipe (roadmap 22.7): the databases of each
//! instance, and Create, Drop, Backup, Import and an export, each sent as the command the
//! Databases page sends and then followed in the snapshot until it ends or the time is up.
//! Nothing here does the work itself: an export is a Backup whose file is then copied.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::api::{
    Command, CoreHandle, ImportSource, InstanceStatus, InstanceView, Notice, NoticeLevel, Snapshot,
    TaskKind, TaskState,
};
use crate::command_pipe::answers::{find_project, instance_version};
use crate::command_pipe::protocol::{
    DatabaseEntry, DatabaseList, DatabaseTarget, DatabaseTaskOutcome, Failure, FailureKind,
    InstanceDatabases, NewDatabase,
};
use crate::command_pipe::server::closing_failure;
use crate::databases::admin::{DEFAULT_CHARSET, DEFAULT_COLLATION, validate_password};
use crate::databases::backup::{backup_suffix, list_backups};
use crate::databases::connection::{Login, env_lines, login_for, url};
use crate::databases::create::{check_new_database, offers_user, pick_charset, takes_charset};
use crate::databases::instance::Engine;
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
    },
    Export {
        file: PathBuf,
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
        }
    }
}

/// Makes a refusal: PenDevo does not do this, and the message says what to do instead.
///
/// * `message` - what is wrong and what to do.
fn refused(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Refused, message)
}

/// Makes the failure of work that ran and failed or did not end in time.
///
/// * `message` - what went wrong and what to do.
fn failed(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Failed, message)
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
    if let Some(name) = &target.instance {
        let view = find_instance(snapshot, name)?;
        refuse_without_databases(view)?;
        return Ok(view);
    }
    let Some(project) = &target.project else {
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

/// Returns the newest notice's id, so later notices can be told apart.
///
/// * `snapshot` - the snapshot.
fn newest_notice(snapshot: &Snapshot) -> u64 {
    snapshot
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0)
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

/// Returns the newest notice after a mark that refused or failed something about an instance
/// or a database: one that is not a success and names either.
///
/// * `notices` - the notices after the mark.
/// * `instance` - the instance.
/// * `database` - the database.
fn refusal<'a>(notices: &[&'a Notice], instance: &str, database: &str) -> Option<&'a Notice> {
    notices.iter().rev().copied().find(|notice| {
        notice.level != NoticeLevel::Success
            && (notice.text.contains(instance) || notice.text.contains(database))
    })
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
        pick_charset(request.charset, request.collation).map_err(refused)?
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
    if request.password.is_some() && request.user.is_none() {
        return Err(refused("--password goes with --user. Add --user NAME."));
    }
    check_new_database(view, database, request.user).map_err(|message| {
        refused(format!(
            "{message} Run `pendevo db list {instance}` to see its databases."
        ))
    })?;
    let user = match request.user {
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
    core.send(Command::CreateDatabase {
        instance: instance.clone(),
        name: database.to_owned(),
        charset,
        collation,
        user: user.clone(),
    });
    let deadline = Instant::now() + timeout;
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
                refusal(&notices, &instance, database)
            };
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
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "Creating {database} on {instance} did not end within {} s; it goes on in \
                 PenDevo. Run `pendevo db list {instance}` to see whether it is there.",
                timeout.as_secs()
            )));
        }
    }
}

/// Returns a new database with how a project connects to it, as Copy .env gives it: as the
/// user made with it, or else as the user Copy .env picks.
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
        message,
    }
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
        let hint = if matches!(request, TaskRequest::Import { .. }) {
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
    let folder = view.backups_folder.clone();
    let before = backup_files(&folder, &database);
    let current = core.snapshot();
    let notice_mark = newest_notice(&current);
    let task_mark = current.tasks.iter().map(|task| task.id).max().unwrap_or(0);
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
        } => Command::ImportDatabase {
            instance: instance.clone(),
            database: database.clone(),
            source: ImportSource::File(file.clone()),
            backup_first: *backup_first,
            drop_tables: *drop_tables,
        },
    };
    core.send(command);
    let watch = TaskWatch {
        instance: &instance,
        database: &database,
        import: matches!(request, TaskRequest::Import { .. }),
        task_mark,
        notice_mark,
        what: request.what(&database),
    };
    let success = watch.wait(core, timeout)?;
    let backup = new_backup(&folder, &database, &before);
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
    };
    outcome.message = match request {
        TaskRequest::Drop => format!(
            "Dropped {database} from {instance}. PenDevo backed it up first: {backup_text}."
        ),
        TaskRequest::Backup => format!("Backed up {database} on {instance} to {backup_text}."),
        TaskRequest::Import { file, .. } => {
            outcome.file = Some(file.clone());
            let done =
                success.unwrap_or_else(|| format!("Imported {} into {database}.", file.display()));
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

/// The task a database request follows.
struct TaskWatch<'a> {
    instance: &'a str,
    database: &'a str,
    /// An Import task; otherwise a Backup task (a backup, an export, or the backup and drop
    /// of a drop).
    import: bool,
    /// The newest task's id before the command was sent: only a newer task is this one.
    task_mark: u64,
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
                !self.import && instance == self.instance && database == self.database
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
    /// Returns the success notice of an import, if one came, or why the task failed, was
    /// refused or did not end in time.
    fn wait(&self, core: &CoreHandle, timeout: Duration) -> Result<Option<String>, Failure> {
        let deadline = Instant::now() + timeout;
        loop {
            std::thread::sleep(POLL);
            let snapshot = core.snapshot();
            if snapshot.closing.is_some() {
                return Err(closing_failure());
            }
            let notices = notices_after(&snapshot, self.notice_mark);
            let task = snapshot
                .tasks
                .iter()
                .find(|task| task.id > self.task_mark && self.matches(&task.kind));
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
                    return Ok(success);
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
                    if let Some(notice) = refusal(&notices, self.instance, self.database) {
                        return Err(refused(notice.text.clone()));
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(failed(format!(
                    "{} did not end within {} s; it goes on in PenDevo. Run the command with a \
                     longer --timeout next time, and see PenDevo's task list for its end.",
                    capitalize(&self.what),
                    timeout.as_secs()
                )));
            }
        }
    }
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
            status,
            logs: Vec::new(),
            backups: Vec::new(),
            backups_read: false,
            backups_folder: PathBuf::new(),
            started_ms: None,
            override_file: PathBuf::new(),
            linked_by: Vec::new(),
            indexes: Vec::new(),
        }
    }

    fn project(name: &str, start_with: &[&str]) -> ProjectView {
        let mut project = php_project(name, 8080, 9100);
        project.start_with = start_with.iter().map(|name| (*name).to_owned()).collect();
        ProjectView {
            waiting_for: None,
            failed_link: None,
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
            task_mark: 0,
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

    #[test]
    fn refusals_are_notices_that_name_the_instance_or_database() {
        let notice = |id, level, text: &str| Notice {
            id,
            level,
            text: text.to_owned(),
            at_ms: 0,
            action: None,
        };
        let notices = [
            notice(1, NoticeLevel::Error, "blog crashed."),
            notice(
                2,
                NoticeLevel::Warning,
                "Start mysql-8.4 first, then try again.",
            ),
            notice(
                3,
                NoticeLevel::Success,
                "Created database shop on mysql-8.4.",
            ),
        ];
        let refs: Vec<&Notice> = notices.iter().collect();
        assert_eq!(refusal(&refs, "mysql-8.4", "shop").unwrap().id, 2);
        assert!(refusal(&refs[..1], "mysql-8.4", "shop").is_none());
    }
}
