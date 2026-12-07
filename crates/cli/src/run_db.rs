//! `pendevo db`: the database commands and the target and file paths they send.

use std::io::Write;
use std::path::PathBuf;

use pendevo_core::command_pipe::protocol::{Answer, DatabaseTarget, Request, RestoreSource};

use crate::args::{DbCommand, Invocation};
use crate::launch::{ask, ensure_app, project_or_folder, unexpected};
use crate::{Done, Failed, Setup, exit, output, to_json};

/// Carries out a `pendevo db` command: sends its request and waits for the answer, which
/// comes once the work is done or the time is up.
///
/// * `invocation` - the command line.
/// * `db` - the db command.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `err` - stderr, for progress lines.
pub(crate) fn run_db(
    invocation: &Invocation,
    db: &DbCommand,
    setup: &Setup,
    err: &mut dyn Write,
) -> Result<Done, Failed> {
    let json = invocation.json;
    ensure_app(setup, json, err)?;
    let timeout_secs = invocation.timeout_secs;
    let (request, progress) = db_request(db, setup, timeout_secs)?;
    if let Some(progress) = progress
        && !json
    {
        let _ = writeln!(err, "{progress} (waiting up to {timeout_secs} s)...");
    }
    match ask(setup, &request)? {
        Answer::Databases(list) => Ok(Done {
            text: output::database_list(&list),
            result: to_json(&list),
        }),
        Answer::DatabaseCreated(created) => Ok(Done {
            text: output::new_database(&created),
            result: to_json(&created),
        }),
        Answer::DatabaseTask(outcome) => Ok(Done {
            text: output::database_task(&outcome),
            result: to_json(&outcome),
        }),
        Answer::Backups(list) => Ok(Done {
            text: output::backups(&list),
            result: to_json(&list),
        }),
        Answer::BackupDeleted(deleted) => Ok(Done {
            text: format!("{}\n", deleted.message),
            result: to_json(&deleted),
        }),
        _ => Err(unexpected()),
    }
}

/// Returns the request of a db command and the progress line printed while it runs (`None`
/// for the commands that print none).
///
/// * `db` - the db command.
/// * `setup` - the pipe, the current folder and where the app is.
/// * `timeout_secs` - how long PenDevo may take.
fn db_request(
    db: &DbCommand,
    setup: &Setup,
    timeout_secs: u64,
) -> Result<(Request, Option<String>), Failed> {
    let pair = match db {
        DbCommand::List { instance } => (
            Request::DatabaseList {
                instance: instance.clone(),
            },
            None,
        ),
        DbCommand::Create {
            database,
            instance,
            user,
            password,
            charset,
            collation,
            write_env,
        } => {
            let target = create_target(setup, database, instance.as_deref(), *write_env)?;
            (
                Request::CreateDatabase {
                    target,
                    charset: charset.clone(),
                    collation: collation.clone(),
                    user: user.clone(),
                    password: password.clone(),
                    write_env: *write_env,
                    timeout_secs,
                },
                Some(format!("Creating database {database}")),
            )
        }
        DbCommand::Drop { database, instance } => (
            Request::DropDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                timeout_secs,
            },
            Some(format!("Backing up and dropping {database}")),
        ),
        DbCommand::Backup { database, instance } => (
            Request::BackupDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                timeout_secs,
            },
            Some(format!("Backing up {database}")),
        ),
        DbCommand::Import {
            database,
            file,
            instance,
            backup_first,
            drop_tables,
            quick,
            user,
        } => (
            Request::ImportDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                file: full_path(setup, file)?,
                backup_first: *backup_first,
                drop_tables: *drop_tables,
                quick: *quick,
                user: user.clone(),
                timeout_secs,
            },
            Some(format!("Importing into {database}")),
        ),
        DbCommand::Backups {
            database,
            instance,
            delete,
        } => (
            backups_request(
                setup,
                database.as_deref(),
                instance.as_deref(),
                delete.as_deref(),
                timeout_secs,
            )?,
            None,
        ),
        DbCommand::Restore {
            database,
            file,
            instance,
            quick,
            user,
        } => {
            let source = match file {
                Some(file) => RestoreSource::File {
                    typed: file.clone(),
                    path: full_path(setup, std::path::Path::new(file))?,
                },
                None => RestoreSource::Latest,
            };
            (
                Request::RestoreDatabase {
                    target: database_target(setup, database, instance.as_deref())?,
                    source,
                    quick: *quick,
                    user: user.clone(),
                    timeout_secs,
                },
                Some(format!("Checking the backup and restoring {database}")),
            )
        }
        DbCommand::Export {
            database,
            file,
            instance,
        } => (
            Request::ExportDatabase {
                target: database_target(setup, database, instance.as_deref())?,
                file: full_path(setup, file)?,
                timeout_secs,
            },
            Some(format!("Exporting {database}")),
        ),
    };
    Ok(pair)
}

/// Returns the database `pendevo db create` makes. With `--write-env` the project of the
/// current folder is sent along too, so PenDevo knows which `.env` to write.
///
/// * `setup` - the setup.
/// * `database` - the database.
/// * `instance` - the instance given with `--instance`, if any.
/// * `write_env` - `--write-env` was given.
fn create_target(
    setup: &Setup,
    database: &str,
    instance: Option<&str>,
    write_env: bool,
) -> Result<DatabaseTarget, Failed> {
    let mut target = database_target(setup, database, instance)?;
    if write_env && target.project.is_none() {
        target.project = Some(project_or_folder(setup, None).map_err(|failed| {
            if failed.kind != "not_found" {
                return failed;
            }
            Failed::new(
                exit::NOT_FOUND,
                "not_found",
                "--write-env writes the .env of the project of the current folder, and \
                 no PenDevo project holds this folder. Run the command in the project \
                 folder, or leave out --write-env and copy the lines it prints."
                    .to_owned(),
            )
        })?);
    }
    Ok(target)
}

/// Returns the request of `pendevo db backups`: the list of backups, or the deletion of one.
///
/// * `setup` - the setup.
/// * `database` - the database whose backups to list, or `None` for every database.
/// * `instance` - the instance given with `--instance`, if any.
/// * `delete` - the backup file to delete (`--delete`), if any.
/// * `timeout_secs` - how long PenDevo may take.
fn backups_request(
    setup: &Setup,
    database: Option<&str>,
    instance: Option<&str>,
    delete: Option<&str>,
    timeout_secs: u64,
) -> Result<Request, Failed> {
    let chosen = database_target(setup, "", instance)?;
    let request = match delete {
        Some(file) => Request::DeleteBackup {
            instance: chosen.instance,
            project: chosen.project,
            file: file.to_owned(),
            path: full_path(setup, std::path::Path::new(file))?,
            timeout_secs,
        },
        None => Request::DatabaseBackups {
            instance: chosen.instance,
            project: chosen.project,
            database: database.map(str::to_owned),
        },
    };
    Ok(request)
}

/// Returns the database a db command acts on. Without an instance, the project of the
/// current folder is sent along, so PenDevo picks the only database instance in its Start
/// with.
///
/// * `setup` - the setup.
/// * `database` - the database.
/// * `instance` - the instance given with `--instance`, if any.
fn database_target(
    setup: &Setup,
    database: &str,
    instance: Option<&str>,
) -> Result<DatabaseTarget, Failed> {
    if let Some(instance) = instance {
        return Ok(DatabaseTarget {
            database: database.to_owned(),
            instance: Some(instance.to_owned()),
            project: None,
        });
    }
    let project = project_or_folder(setup, None).map_err(|failed| {
        if failed.kind != "not_found" {
            return failed;
        }
        let folder = setup
            .folder
            .as_ref()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default();
        Failed::new(
            exit::NOT_FOUND,
            "not_found",
            format!(
                "No PenDevo project holds {folder}, so pendevo cannot pick the database \
                 instance. Name it with --instance NAME (`pendevo db list` shows them)."
            ),
        )
    })?;
    Ok(DatabaseTarget {
        database: database.to_owned(),
        instance: None,
        project: Some(project),
    })
}

/// Returns a file path as a full path: a relative one is read from the current folder.
///
/// * `setup` - the setup, with the current folder.
/// * `file` - the path typed.
pub(crate) fn full_path(setup: &Setup, file: &std::path::Path) -> Result<PathBuf, Failed> {
    if file.is_absolute() {
        return Ok(file.to_path_buf());
    }
    match &setup.folder {
        Some(folder) => Ok(folder.join(file)),
        None => Err(Failed::new(
            exit::FAILED,
            "failed",
            format!(
                "Cannot read the current folder, so {} cannot be found. Give the file's full \
                 path.",
                file.display()
            ),
        )),
    }
}
