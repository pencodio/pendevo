//! `pendevo db`: the database commands and the target and file paths they send.

use std::io::Write;
use std::path::PathBuf;

use pendevo_core::command_pipe::protocol::{
    Answer, DatabaseTarget, NewDatabase, Request, RestoreSource,
};

use crate::args::{DbCommand, Invocation};
use crate::launch::{ask, ensure_app, project_or_folder, unexpected};
use crate::{Done, Failed, Setup, exit, output, secrets, to_json};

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
        Answer::DatabaseCreated(created) => Ok(new_database_done(*created, show_secrets(db))),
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

/// Returns whether a db command asked to print passwords (`db create --show-secrets`).
///
/// * `db` - the db command.
fn show_secrets(db: &DbCommand) -> bool {
    matches!(
        db,
        DbCommand::Create {
            show_secrets: true,
            ..
        }
    )
}

/// Returns the output of `pendevo db create`, its password hidden unless `show_secrets`.
///
/// * `created` - the new database, as PenDevo answered.
/// * `show_secrets` - print the password instead of hiding it.
pub(crate) fn new_database_done(mut created: NewDatabase, show_secrets: bool) -> Done {
    let mut hid_any = false;
    if !show_secrets {
        let before = created.clone();
        secrets::hide_in_new_database(&mut created);
        hid_any = before != created;
    }
    let mut text = output::new_database(&created);
    if hid_any {
        text.push_str(secrets::HIDDEN_NOTE);
    }
    let mut result = to_json(&created);
    secrets::mark_result(&mut result, !show_secrets);
    Done { text, result }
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
            no_user,
            ..
        } => {
            let target = create_target(setup, database, instance.as_deref(), *write_env)?;
            (
                Request::CreateDatabase {
                    target,
                    charset: charset.clone(),
                    collation: collation.clone(),
                    user: user.clone(),
                    password: password.clone(),
                    default_user: !*no_user,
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
            Some(format!("Dropping {database}")),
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

/// Returns a path typed on the command line as a full, normalized path (roadmap 42.12): a
/// relative one is read from the current folder, a drive-relative one such as `D:dumps` from
/// that drive's current folder, and `.` and `..` are resolved, so PenDevo gets the path as the
/// user means it.
///
/// * `setup` - the setup, with the current folder.
/// * `file` - the path typed.
///
/// Returns the full path, or the failure when the current folder cannot be read.
pub(crate) fn full_path(setup: &Setup, file: &std::path::Path) -> Result<PathBuf, Failed> {
    let folder = setup.folder.as_deref();
    let joined = if file.is_absolute() {
        file.to_path_buf()
    } else if let Some(letter) = drive_of(file) {
        // `D:dumps`: from the current folder when it is on D:, otherwise from the current
        // folder Windows keeps for that drive.
        match folder {
            Some(folder) if drive_of(folder) == Some(letter) => {
                folder.join(file.components().skip(1).collect::<PathBuf>())
            }
            _ => file.to_path_buf(),
        }
    } else {
        match folder {
            Some(folder) => folder.join(file),
            None => {
                return Err(Failed::new(
                    exit::FAILED,
                    "failed",
                    format!(
                        "Cannot read the current folder, so {} cannot be found. Give the \
                         file's full path.",
                        file.display()
                    ),
                ));
            }
        }
    };
    Ok(std::path::absolute(&joined).unwrap_or(joined))
}

/// Returns the drive letter a path starts with, such as `D` for `D:dumps` or `D:\dumps`.
///
/// * `path` - the path.
///
/// Returns the upper-case letter, or `None` for a path without a drive.
fn drive_of(path: &std::path::Path) -> Option<u8> {
    match path.components().next() {
        Some(std::path::Component::Prefix(prefix)) => match prefix.kind() {
            std::path::Prefix::Disk(letter) | std::path::Prefix::VerbatimDisk(letter) => {
                Some(letter.to_ascii_uppercase())
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MASK;

    /// Every path option reaches PenDevo full and normalized (roadmap 42.12).
    #[test]
    fn typed_paths_become_full_normalized_paths() {
        let setup = Setup {
            pipe: Err(String::new()),
            folder: Some(PathBuf::from("D:\\work\\shop")),
            command_exe: None,
            ready_wait: std::time::Duration::from_secs(1),
            app_paths: None,
        };
        let full = |typed: &str| full_path(&setup, std::path::Path::new(typed)).unwrap();
        assert_eq!(full("."), PathBuf::from("D:\\work\\shop"));
        assert_eq!(full(".."), PathBuf::from("D:\\work"));
        assert_eq!(
            full("..\\blog\\.\\db.sql"),
            PathBuf::from("D:\\work\\blog\\db.sql")
        );
        assert_eq!(
            full("dumps/shop.sql"),
            PathBuf::from("D:\\work\\shop\\dumps\\shop.sql")
        );
        assert_eq!(
            full("d:dumps\\x.sql"),
            PathBuf::from("D:\\work\\shop\\dumps\\x.sql")
        );
        assert_eq!(full("\\dumps\\x.sql"), PathBuf::from("D:\\dumps\\x.sql"));
        assert_eq!(full("E:\\a\\..\\b.sql"), PathBuf::from("E:\\b.sql"));
        let other_drive = full("Q:x.sql");
        assert!(other_drive.is_absolute(), "{}", other_drive.display());
        assert!(
            other_drive.to_string_lossy().starts_with("Q:\\"),
            "{}",
            other_drive.display()
        );
    }

    /// A new MySQL database with the user `shop` and the password `Xy12`.
    fn created() -> NewDatabase {
        NewDatabase {
            instance: "mysql-8.4".to_owned(),
            engine: "MySQL".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: 3307,
            database: "shop".to_owned(),
            user: Some("shop".to_owned()),
            password: Some("Xy12".to_owned()),
            url: "mysql://shop:Xy12@127.0.0.1:3307/shop".to_owned(),
            env_lines: "DB_HOST=127.0.0.1\nDB_PORT=3307\nDB_USER=shop\nDB_PASSWORD=Xy12\n\
                        DB_NAME=shop\nDATABASE_URL=mysql://shop:Xy12@127.0.0.1:3307/shop\n"
                .to_owned(),
            env: None,
            message: "Created database shop and user shop on mysql-8.4.".to_owned(),
        }
    }

    #[test]
    fn db_create_hides_the_password_in_text_and_json() {
        let done = new_database_done(created(), false);
        assert!(!done.text.contains("Xy12"), "{}", done.text);
        assert!(
            done.text.contains(&format!("Password  {MASK}\n")),
            "{}",
            done.text
        );
        assert!(
            done.text.contains(&format!(
                "URL       mysql://shop:{MASK}@127.0.0.1:3307/shop\n"
            )),
            "{}",
            done.text
        );
        assert!(
            done.text.contains(&format!("DB_PASSWORD={MASK}\n")),
            "{}",
            done.text
        );
        assert!(
            done.text
                .ends_with("\nPasswords are hidden. Add --show-secrets to print them.\n"),
            "{}",
            done.text
        );
        assert!(!done.result.to_string().contains("Xy12"), "{}", done.result);
        assert_eq!(done.result["secrets_hidden"], true);
        assert_eq!(done.result["password"], MASK);
        assert_eq!(done.result["user"], "shop");
        assert_eq!(
            done.result["url"],
            format!("mysql://shop:{MASK}@127.0.0.1:3307/shop")
        );
    }

    #[test]
    fn db_create_with_show_secrets_prints_the_password() {
        let done = new_database_done(created(), true);
        assert!(done.text.contains("Password  Xy12\n"), "{}", done.text);
        assert!(done.text.contains("DB_PASSWORD=Xy12\n"), "{}", done.text);
        assert!(!done.text.contains("Passwords are hidden"), "{}", done.text);
        assert_eq!(done.result["secrets_hidden"], false);
        assert_eq!(done.result["password"], "Xy12");
        assert_eq!(done.result["url"], "mysql://shop:Xy12@127.0.0.1:3307/shop");
    }

    #[test]
    fn a_login_without_a_password_has_nothing_to_hide() {
        let mut open = created();
        open.password = None;
        open.url = "mysql://root@127.0.0.1:3307/shop".to_owned();
        open.env_lines = "DB_USER=root\nDB_PASSWORD=\n".to_owned();
        let done = new_database_done(open, false);
        assert!(!done.text.contains("Passwords are hidden"), "{}", done.text);
        assert_eq!(done.result["password"], serde_json::Value::Null);
        assert_eq!(done.result["secrets_hidden"], true);
    }
}
