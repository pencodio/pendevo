//! Import into a database: the checks, the import plan and its steps (backup, drop, trial
//! load, load), and the roll back when a load fails.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use super::backups::{BackupTask, ensure_database_tools, make_backup};
use super::drop::{
    PROCESS_LIST, StepFailure, drop_statement, explain_drop_error, mysql_emptying_statements,
    refuse_if_in_use,
};
use super::{ToolsSource, all_databases_users, list_databases, run_sql};
use crate::api::{
    BackupReason, DROPPING_STEP, ImportSource, NoticeLevel, PUTTING_BACK_STEP, TaskKind, TaskState,
};
use crate::databases::admin::{self, Access};
use crate::databases::import::{SourceKind, unzip_single_sql};
use crate::databases::import_user::{ImportUser, choose_import_user, import_user_with_password};
use crate::databases::instance::{Engine, Instance};
use crate::databases::mongodb;
use crate::databases::postgres;
use crate::databases::safety::{
    CheckFailure, check_database_name, check_dump, check_free_space, drive_of,
};
use crate::engine::{Core, Event};
use crate::paths::Paths;
use crate::platform::windows::free_disk_bytes;
use crate::runtime::RunError;
use crate::runtime::mongodb::DumpKind;
use crate::runtime::mysql::{
    ImportInput, database_defaults, import_sql, known_collations as known_collations_of,
};
use crate::runtime::temp_files::TempFile;

impl Core {
    /// Returns whether an import into a database runs.
    ///
    /// * `name` - the instance.
    /// * `database` - the database.
    pub(super) fn import_runs(&self, name: &str, database: &str) -> bool {
        self.tasks.iter().any(|entry| {
            entry.task.state == TaskState::Running
                && matches!(&entry.task.kind, TaskKind::Import { instance, database: task_database, .. }
                    if instance == name && task_database == database)
        })
    }
}

/// What an import was asked for besides its database and file (Command::ImportDatabase).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::engine) struct ImportOptions {
    /// Back the database up before the import.
    pub backup_first: bool,
    /// Empty the database before the import.
    pub drop_tables: bool,
    /// Load the file into a temporary database first.
    pub trial_load: bool,
    /// The user the file runs as on MySQL, MariaDB and PostgreSQL; `None` takes the only
    /// user of the database (roadmap 34.5).
    pub user: Option<String>,
}

impl Core {
    /// Imports a dump or one of PenDevo's backups into a database, as a task (dialog 2.7).
    /// A restore (one of PenDevo's backups, or `pendevo db restore`) and an import that drops
    /// all tables first get the safety layers of roadmap 22.7a: the free space and the file
    /// are checked, a backup is made first and read back whole (a restore always makes one),
    /// the file is loaded into a temporary database first when `trial_load` is set, and a
    /// failed load puts the backup back. On MySQL, MariaDB and PostgreSQL every load runs as
    /// a user of the database (roadmap 34.5), never as an administrator.
    ///
    /// * `name` - the instance.
    /// * `database` - the target database.
    /// * `source` - the file or backup.
    /// * `options` - backup first, drop tables, trial load and the user.
    pub(in crate::engine) fn import_database(
        &mut self,
        name: &str,
        database: &str,
        source: ImportSource,
        options: ImportOptions,
    ) {
        let restore = matches!(source, ImportSource::Backup(_));
        let plan = ImportPlan {
            backup_first: options.backup_first || restore,
            drop_tables: options.drop_tables,
            restore,
            trial_load: options.trial_load,
        };
        let path = match source {
            ImportSource::File(path) | ImportSource::Backup(path) => path,
        };
        let checked = self
            .check_import(name, database, &path, options.drop_tables)
            .and_then(|(instance, format)| {
                let user = import_user_of(&instance, database, options.user.as_deref())?;
                Ok((instance, format, user))
            });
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
        let (instance, format, user) = match checked {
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
            user,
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
    pub(super) fn database_size(&self, name: &str, database: &str) -> u64 {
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
    pub(super) fn check_import(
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
    pub(in crate::engine) fn on_import_changes(&mut self, id: u64, changes: Vec<String>) {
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
pub(super) enum ImportFormat {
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
    /// The user every load signs in as on MySQL, MariaDB and PostgreSQL; `None` on MongoDB.
    user: Option<ImportUser>,
}

/// Chooses the user an import runs as and reads its password (roadmap 34.5). MongoDB imports
/// run as before and need none.
///
/// * `instance` - the instance with its users.
/// * `database` - the target database.
/// * `requested` - the user named in the dialog or with `--user`, if any.
///
/// Returns the user (`None` on MongoDB), or why the import is refused.
fn import_user_of(
    instance: &Instance,
    database: &str,
    requested: Option<&str>,
) -> Result<Option<ImportUser>, String> {
    if instance.engine == Engine::Mongodb {
        return Ok(None);
    }
    let name = choose_import_user(instance, database, requested)
        .map_err(|refused| refused.message(database, "Say which one the import runs as."))?;
    import_user_with_password(instance, &name).map(Some)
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
pub(super) const CHECKING_BACKUP_STEP: &str = "Checking the backup";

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
pub(super) fn check_space_for(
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
        // The trial load runs as the import's user too, so it needs the same rights on the
        // temporary database as on the real one.
        let cancel = Arc::clone(&self.cancel);
        let loaded = self
            .change_trial_access(&check, true)
            .and_then(|()| self.load(&check, prepared, &cancel, TRIAL_STEP));
        let dropped = drop_statement(engine, &check)
            .map_err(|error| error.0)
            .and_then(|statement| {
                run_sql(&self.paths, &self.instance, &statement).map_err(|error| error.to_string())
            });
        if let Err(error) = dropped {
            tracing::warn!("Cannot drop the trial database {check}: {error}");
        }
        // PostgreSQL drops the rights with the database; MySQL and MariaDB keep them by name.
        if engine.is_mysql_family()
            && let Err(error) = self.change_trial_access(&check, false)
        {
            tracing::warn!("Cannot take back the rights on the trial database {check}: {error}");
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
        self.load(&database, prepared, &cancel, "Importing")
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
        self.load(&database, &prepared, &never, PUTTING_BACK_STEP)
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
            postgres::recreate_database(
                &self.database,
                &names,
                &all_databases_users(&self.instance),
            )
            .map_err(|error| error.0)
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

    /// Returns the user the loads sign in as, or why there is none (never on MySQL, MariaDB
    /// or PostgreSQL: the import was refused before its job was made).
    fn sql_user(&self) -> Result<ImportUser, String> {
        self.user.clone().ok_or_else(|| {
            format!(
                "No user of {} was chosen for the import, so nothing was loaded.",
                self.database
            )
        })
    }

    /// Gives the import's user every right on the trial load's temporary database, or takes
    /// them back. Nothing to do on MongoDB.
    ///
    /// * `check` - the temporary database.
    /// * `grant` - give the rights (`true`) or take them back.
    fn change_trial_access(&self, check: &str, grant: bool) -> Result<(), String> {
        if self.instance.engine == Engine::Mongodb {
            return Ok(());
        }
        let user = self.sql_user()?;
        let none = Access::Databases(Vec::new());
        let only_check = Access::Databases(vec![check.to_owned()]);
        let (old, new) = if grant {
            (&none, &only_check)
        } else {
            (&only_check, &none)
        };
        let statements = if self.instance.engine == Engine::Postgresql {
            // Neither side is "All databases", so no database list is needed.
            postgres::change_access(&user.name, old, new, &[])
        } else {
            admin::change_access(&user.name, old, new)
        }
        .map_err(|error| error.0)?;
        run_sql(&self.paths, &self.instance, &statements.join("\n"))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// Streams a source into a database: the import's database, or the trial load's
    /// temporary one. On MySQL, MariaDB and PostgreSQL it runs as the import's user.
    ///
    /// * `database` - the database to load into.
    /// * `prepared` - the source.
    /// * `cancel` - stops the load when `true`.
    /// * `step` - the step shown while it runs.
    ///
    /// Returns the success message.
    pub(super) fn load(
        &self,
        database: &str,
        prepared: &Prepared,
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
        let user = self.sql_user()?;
        if self.instance.engine == Engine::Postgresql {
            return self
                .import_postgres(database, prepared, user, cancel, step)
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
            user,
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

    /// Streams a dump into a PostgreSQL database as the import's user, who then owns the
    /// tables it creates.
    ///
    /// * `database` - the database to load into.
    /// * `prepared` - the `.sql` or `.sql.gz` file.
    /// * `user` - the user to sign in as.
    /// * `cancel` - stops the load when `true`.
    /// * `step` - the step shown while it runs.
    ///
    /// Returns the success message.
    fn import_postgres(
        &self,
        database: &str,
        prepared: &Prepared,
        user: ImportUser,
        cancel: &Arc<AtomicBool>,
        step: &str,
    ) -> Result<String, RunError> {
        let total = prepared.total;
        let progress_events = self.events.clone();
        let id = self.id;
        let progress_step = step.to_owned();
        let owner = user.name.clone();
        let input = crate::runtime::postgres::ImportInput {
            file: prepared.file.clone(),
            gzip: prepared.gzip,
            user,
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
        let mut text = format!("Imported into {database}. {owner} owns the imported tables.");
        if skipped > 0 {
            text.push_str(&format!(
                " Skipped {skipped} line(s) that switch databases or set owners and grants."
            ));
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ComponentKind;
    use crate::engine::databases::test_support::instance;
    use crate::runtime::mysql::DatabaseSize;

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
            ImportOptions {
                backup_first: true,
                drop_tables: true,
                trial_load: true,
                user: None,
            },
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
        let mut entry = crate::engine::InstanceEntry::new(mongodb, &core.paths, core.clock());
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
