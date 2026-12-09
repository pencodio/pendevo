//! Reading the `pendevo db` commands.

use std::path::PathBuf;

use super::{
    Command, DB_VALUE_OPTIONS, DEFAULT_TIMEOUT_SECS, DbCommand, Invocation, UsageError,
    option_value, split_option, timeout_seconds,
};

/// The options of `pendevo db` read so far.
#[derive(Debug, Default)]
struct DbOptions {
    instance: Option<String>,
    user: Option<String>,
    password: Option<String>,
    charset: Option<String>,
    collation: Option<String>,
    yes: bool,
    no_backup: bool,
    /// `--drop-tables`: the default of db import, still accepted (roadmap 41.4).
    drop_tables: bool,
    /// `--append`: import without deleting the tables first.
    append: bool,
    latest: bool,
    quick: bool,
    write_env: bool,
    show_secrets: bool,
    /// `--no-user`: db create makes no user.
    no_user: bool,
    delete: Option<String>,
    help: bool,
    timeout: Option<u64>,
}

/// Reads `pendevo db <command> ...`. Options may come before `db`, between `db` and the
/// command, or after it.
///
/// * `arguments` - the arguments after the program name.
/// * `word_index` - where `db` is.
///
/// Returns the db command, its help, or what is wrong with the command line.
pub(super) fn parse_db(arguments: &[String], word_index: usize) -> Result<Invocation, UsageError> {
    let json = arguments.iter().any(|argument| argument == "--json");
    let usage = |message: String, topic: &str| db_usage(message, topic, json);
    let mut options = DbOptions::default();
    let mut words: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = split_option(argument);
        if DB_VALUE_OPTIONS.contains(&name) {
            let Some(value) = option_value(arguments, &mut index, inline) else {
                return Err(usage(format!("{name} needs a value."), "db"));
            };
            if value.is_empty() {
                return Err(usage(format!("{name} needs a value."), "db"));
            }
            match name {
                "--timeout" => {
                    let seconds =
                        timeout_seconds(&value).map_err(|message| usage(message, "db"))?;
                    options.timeout = Some(seconds);
                }
                "--instance" => options.instance = Some(value),
                "--user" => options.user = Some(value),
                "--password" => options.password = Some(value),
                "--charset" => options.charset = Some(value),
                "--delete" => options.delete = Some(value),
                _ => options.collation = Some(value),
            }
            continue;
        }
        match argument {
            "--json" => {}
            "--yes" | "-y" => options.yes = true,
            "--no-backup" => options.no_backup = true,
            "--drop-tables" => options.drop_tables = true,
            "--append" => options.append = true,
            "--latest" => options.latest = true,
            "--quick" => options.quick = true,
            "--write-env" => options.write_env = true,
            "--show-secrets" => options.show_secrets = true,
            "--no-user" => options.no_user = true,
            "-h" | "--help" | "/?" => options.help = true,
            _ if argument.starts_with('-') => {
                return Err(usage(format!("Unknown option {argument} for db."), "db"));
            }
            _ => words.push(argument),
        }
    }
    let help = |topic: Option<&'static str>| Invocation {
        command: Command::Help { topic },
        json,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    };
    let Some((sub, rest)) = words.split_first() else {
        return Ok(help(crate::help::help_topic("db")));
    };
    let Some(topic) = crate::help::help_topic(&format!("db {sub}")) else {
        return Err(usage(format!("There is no command \"db {sub}\"."), "db"));
    };
    if options.help {
        return Ok(help(Some(topic)));
    }
    let line = DbLine {
        topic,
        rest,
        options: &options,
        json,
    };
    let mut allowed: Vec<&'static str> = vec!["--instance", "--timeout"];
    let command = match topic {
        "db list" => read_list(&line, &mut allowed)?,
        "db create" => read_create(&line, &mut allowed)?,
        "db drop" => read_drop(&line, &mut allowed)?,
        "db backup" => read_backup(&line)?,
        "db import" => read_import(&line, &mut allowed)?,
        "db backups" => read_backups(&line, &mut allowed)?,
        "db restore" => read_restore(&line, &mut allowed)?,
        _ => read_export(&line)?,
    };
    check_options(&line, &allowed)?;
    Ok(Invocation {
        command: Command::Db(command),
        json,
        timeout_secs: options.timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
    })
}

/// Returns a usage error of a db command that points to its help.
///
/// * `message` - what is wrong.
/// * `topic` - the command's words, such as `db create`, or `db`.
/// * `json` - `--json` was given.
fn db_usage(message: String, topic: &str, json: bool) -> UsageError {
    UsageError {
        message: format!("{message} Run `pendevo help {topic}` to see its options."),
        json,
    }
}

/// A `pendevo db` command line once its options are read: what each command's reader needs.
struct DbLine<'a> {
    /// The command's words, such as `db create`.
    topic: &'static str,
    /// The words after the command word.
    rest: &'a [&'a str],
    /// The options given.
    options: &'a DbOptions,
    /// `--json` was given.
    json: bool,
}

impl DbLine<'_> {
    /// Returns a usage error that points to this command's help.
    ///
    /// * `message` - what is wrong.
    fn usage(&self, message: String) -> UsageError {
        db_usage(message, self.topic, self.json)
    }

    /// Returns the words after the command word, when there are exactly as many as the
    /// command takes.
    ///
    /// * `count` - how many words the command takes.
    /// * `shape` - what they are, for the error: `a database name`.
    fn names(&self, count: usize, shape: &str) -> Result<Vec<String>, UsageError> {
        let topic = self.topic;
        let rest = self.rest;
        if rest.len() == count {
            return Ok(rest.iter().map(|word| (*word).to_owned()).collect());
        }
        let message = if rest.len() < count {
            format!("`pendevo {topic}` needs {shape}.")
        } else {
            format!(
                "`pendevo {topic}` takes {shape}; \"{}\" is one too many.",
                rest[count]
            )
        };
        Err(self.usage(message))
    }
}

/// Checks that every option given goes with the command.
///
/// * `line` - the command line, its options read.
/// * `allowed` - the options the command takes.
fn check_options(line: &DbLine, allowed: &[&str]) -> Result<(), UsageError> {
    let options = line.options;
    let topic = line.topic;
    let given = [
        ("--instance", options.instance.is_some()),
        ("--timeout", options.timeout.is_some()),
        ("--user", options.user.is_some()),
        ("--password", options.password.is_some()),
        ("--charset", options.charset.is_some()),
        ("--collation", options.collation.is_some()),
        ("--yes", options.yes),
        ("--no-backup", options.no_backup),
        ("--drop-tables", options.drop_tables),
        ("--append", options.append),
        ("--latest", options.latest),
        ("--quick", options.quick),
        ("--write-env", options.write_env),
        ("--show-secrets", options.show_secrets),
        ("--no-user", options.no_user),
        ("--delete", options.delete.is_some()),
    ];
    for (option, is_given) in given {
        if is_given && !allowed.contains(&option) {
            return Err(line.usage(format!("{option} does not go with `pendevo {topic}`.")));
        }
    }
    Ok(())
}

/// Reads `pendevo db list [instance]`.
///
/// * `line` - the command line, its options read.
/// * `allowed` - the options this command takes; the ones it adds are pushed here.
fn read_list(line: &DbLine, allowed: &mut Vec<&'static str>) -> Result<DbCommand, UsageError> {
    let instance = match line.rest {
        [] => line.options.instance.clone(),
        [name] if line.options.instance.is_none() => Some((*name).to_owned()),
        [_] => {
            return Err(
                line.usage("Name the instance once: as a word or with --instance.".to_owned())
            );
        }
        [_, extra, ..] => {
            return Err(line.usage(format!(
                "`pendevo db list` takes one instance; \"{extra}\" is one too many."
            )));
        }
    };
    allowed.retain(|option| *option == "--instance");
    Ok(DbCommand::List { instance })
}

/// Reads `pendevo db create <name>`: with a user named after the database by default, as
/// Create database in the app does, the one `--user` names, or none with `--no-user`
/// (roadmap 42.7).
///
/// * `line` - the command line, its options read.
/// * `allowed` - the options this command takes; the ones it adds are pushed here.
fn read_create(line: &DbLine, allowed: &mut Vec<&'static str>) -> Result<DbCommand, UsageError> {
    let name = line.names(1, "a database name")?;
    allowed.extend([
        "--user",
        "--password",
        "--no-user",
        "--charset",
        "--collation",
        "--write-env",
        "--show-secrets",
    ]);
    if line.options.no_user && (line.options.user.is_some() || line.options.password.is_some()) {
        return Err(line.usage(
            "--no-user does not go with --user or --password: leave it out to create the user."
                .to_owned(),
        ));
    }
    Ok(DbCommand::Create {
        database: name[0].clone(),
        instance: line.options.instance.clone(),
        user: line.options.user.clone(),
        password: line.options.password.clone(),
        charset: line.options.charset.clone(),
        collation: line.options.collation.clone(),
        write_env: line.options.write_env,
        show_secrets: line.options.show_secrets,
        no_user: line.options.no_user,
    })
}

/// Reads `pendevo db drop <name> --yes`.
///
/// * `line` - the command line, its options read.
/// * `allowed` - the options this command takes; the ones it adds are pushed here.
fn read_drop(line: &DbLine, allowed: &mut Vec<&'static str>) -> Result<DbCommand, UsageError> {
    let name = line.names(1, "a database name")?;
    allowed.push("--yes");
    if line.options.no_backup {
        return Err(line.usage(format!(
            "--no-backup does not go with `pendevo db drop`: a drop makes no backup. To keep a \
                 copy, run `pendevo db backup {}` first.",
            name[0]
        )));
    }
    if !line.options.yes {
        return Err(line.usage(format!(
            "`pendevo db drop {}` deletes the database for good (no backup is made). Add \
                 --yes to do it: `pendevo db drop {} --yes`.",
            name[0], name[0]
        )));
    }
    Ok(DbCommand::Drop {
        database: name[0].clone(),
        instance: line.options.instance.clone(),
    })
}

/// Reads `pendevo db backup <name>`.
///
/// * `line` - the command line, its options read.
fn read_backup(line: &DbLine) -> Result<DbCommand, UsageError> {
    let name = line.names(1, "a database name")?;
    Ok(DbCommand::Backup {
        database: name[0].clone(),
        instance: line.options.instance.clone(),
    })
}

/// Reads `pendevo db import <name> <file>`. As Import in PenDevo, it drops every table first
/// and needs `--yes`; `--append` imports on top instead (roadmap 41.4). `--drop-tables`, the
/// old way to ask for the drop, is still accepted.
///
/// * `line` - the command line, its options read.
/// * `allowed` - the options this command takes; the ones it adds are pushed here.
fn read_import(line: &DbLine, allowed: &mut Vec<&'static str>) -> Result<DbCommand, UsageError> {
    let words = line.names(2, "a database name and a file")?;
    allowed.extend([
        "--no-backup",
        "--drop-tables",
        "--append",
        "--user",
        "--yes",
    ]);
    let options = line.options;
    if options.append {
        if options.drop_tables {
            return Err(line.usage(
                "--append and --drop-tables do not go together: --append keeps the tables, \
                 an import without it drops them first."
                    .to_owned(),
            ));
        }
        if options.quick {
            return Err(line.usage(
                "--quick does not go with --append: it skips the trial load of an import that \
                 drops the tables first."
                    .to_owned(),
            ));
        }
    } else {
        allowed.push("--quick");
        if options.no_backup {
            // The backup is the way back when a load fails after the tables are dropped.
            return Err(line.usage(format!(
                "--no-backup goes only with --append: an import that drops the tables always \
                 backs {0} up first, so a failed load can put it back. Leave --no-backup out, \
                 or import on top of the tables with `pendevo db import {0} {1} --append \
                 --no-backup`.",
                words[0], words[1]
            )));
        }
        if !options.yes {
            return Err(line.usage(format!(
                "`pendevo db import {0} {1}` deletes every table in {0} before the import, \
                 after a backup, as Import in PenDevo does. Add --yes to do it: `pendevo db \
                 import {0} {1} --yes`, or import on top of the tables with `pendevo db import \
                 {0} {1} --append`.",
                words[0], words[1]
            )));
        }
    }
    Ok(DbCommand::Import {
        database: words[0].clone(),
        file: PathBuf::from(&words[1]),
        instance: options.instance.clone(),
        backup_first: !options.no_backup,
        drop_tables: !options.append,
        quick: options.quick,
        user: options.user.clone(),
    })
}

/// Reads `pendevo db backups [name]`, or `--delete FILE --yes`.
///
/// * `line` - the command line, its options read.
/// * `allowed` - the options this command takes; the ones it adds are pushed here.
fn read_backups(line: &DbLine, allowed: &mut Vec<&'static str>) -> Result<DbCommand, UsageError> {
    let database = match line.rest {
        [] => None,
        [name] => Some((*name).to_owned()),
        [_, extra, ..] => {
            return Err(line.usage(format!(
                "`pendevo db backups` takes one database; \"{extra}\" is one too many."
            )));
        }
    };
    allowed.push("--delete");
    if let Some(file) = &line.options.delete {
        allowed.push("--yes");
        if !line.options.yes {
            return Err(line.usage(format!(
                "`pendevo db backups --delete {file}` deletes the backup file. Add \
                     --yes to do it: `pendevo db backups --delete {file} --yes`."
            )));
        }
    } else {
        allowed.retain(|option| *option != "--timeout");
    }
    Ok(DbCommand::Backups {
        database,
        instance: line.options.instance.clone(),
        delete: line.options.delete.clone(),
    })
}

/// Reads `pendevo db restore <name> <file>|--latest --yes`.
///
/// * `line` - the command line, its options read.
/// * `allowed` - the options this command takes; the ones it adds are pushed here.
fn read_restore(line: &DbLine, allowed: &mut Vec<&'static str>) -> Result<DbCommand, UsageError> {
    let (database, file) = match (line.rest, line.options.latest) {
        ([name], true) => ((*name).to_owned(), None),
        ([name, file], false) => ((*name).to_owned(), Some((*file).to_owned())),
        ([_, _], true) => {
            return Err(line.usage("Give a backup file or --latest, not both.".to_owned()));
        }
        ([_], false) => {
            return Err(line.usage(
                "Say which backup to restore: a file name of `pendevo db backups`, a \
                 path, or --latest."
                    .to_owned(),
            ));
        }
        ([], _) => {
            return Err(line.usage(
                "`pendevo db restore` needs a database name and a backup (or --latest).".to_owned(),
            ));
        }
        ([_, _, extra, ..], _) => {
            return Err(line.usage(format!(
                "`pendevo db restore` takes a database and a backup; \"{extra}\" is \
                     one too many."
            )));
        }
    };
    allowed.extend(["--yes", "--quick", "--latest", "--user"]);
    if !line.options.yes {
        let which = file.as_deref().unwrap_or("--latest");
        return Err(line.usage(format!(
            "`pendevo db restore {database} {which}` replaces everything in \
                 {database} (PenDevo backs it up first). Add --yes to do it: \
                 `pendevo db restore {database} {which} --yes`."
        )));
    }
    Ok(DbCommand::Restore {
        database,
        file,
        instance: line.options.instance.clone(),
        quick: line.options.quick,
        user: line.options.user.clone(),
    })
}

/// Reads `pendevo db export <name> <file>`.
///
/// * `line` - the command line, its options read.
fn read_export(line: &DbLine) -> Result<DbCommand, UsageError> {
    let words = line.names(2, "a database name and a file")?;
    Ok(DbCommand::Export {
        database: words[0].clone(),
        file: PathBuf::from(&words[1]),
        instance: line.options.instance.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::test_support::read;
    use crate::args::*;
    #[test]
    fn db_commands_read_their_names_files_and_options() {
        assert_eq!(
            read("db list").unwrap().command,
            Command::Db(DbCommand::List { instance: None })
        );
        assert_eq!(
            read("db ls mysql-8.4 --json").unwrap().command,
            Command::Db(DbCommand::List {
                instance: Some("mysql-8.4".to_owned())
            })
        );
        let invocation =
            read("db create shop --user shop --password=s3cret --instance mariadb-11 --timeout 30")
                .unwrap();
        assert_eq!(
            invocation.command,
            Command::Db(DbCommand::Create {
                database: "shop".to_owned(),
                instance: Some("mariadb-11".to_owned()),
                user: Some("shop".to_owned()),
                password: Some("s3cret".to_owned()),
                charset: None,
                collation: None,
                write_env: false,
                show_secrets: false,
                no_user: false,
            })
        );
        assert_eq!(invocation.timeout_secs, 30);
        assert_eq!(invocation.command.word(), "db create");
        assert_eq!(
            read("--json db create blog --charset latin1 --collation latin1_bin")
                .unwrap()
                .command,
            Command::Db(DbCommand::Create {
                database: "blog".to_owned(),
                instance: None,
                user: None,
                password: None,
                charset: Some("latin1".to_owned()),
                collation: Some("latin1_bin".to_owned()),
                write_env: false,
                show_secrets: false,
                no_user: false,
            })
        );
        let Command::Db(DbCommand::Create { write_env, .. }) =
            read("db create shop --write-env").unwrap().command
        else {
            panic!("not db create");
        };
        assert!(write_env);
        // A user by default, none with --no-user (roadmap 42.7).
        let Command::Db(DbCommand::Create { no_user, .. }) =
            read("db create cache --no-user").unwrap().command
        else {
            panic!("not db create");
        };
        assert!(no_user);
        let Command::Db(DbCommand::Create { password, .. }) =
            read("db create shop --password s3cret").unwrap().command
        else {
            panic!("not db create");
        };
        assert_eq!(password.as_deref(), Some("s3cret"));
        for line in [
            "db create shop --no-user --user shop",
            "db create shop --no-user --password x",
        ] {
            assert!(
                read(line)
                    .unwrap_err()
                    .message
                    .contains("--no-user does not go with --user or --password"),
                "{line}"
            );
        }
        assert!(
            read("db drop shop --yes --no-user")
                .unwrap_err()
                .message
                .contains("--no-user does not go with `pendevo db drop`")
        );
        // A drop makes no backup (roadmap 42.6a), so there is nothing to skip.
        let refused = read("db drop shop --yes --no-backup").unwrap_err().message;
        assert!(
            refused.contains("a drop makes no backup")
                && refused.contains("`pendevo db backup shop`"),
            "{refused}"
        );
        let Command::Db(DbCommand::Create { show_secrets, .. }) =
            read("db create shop --show-secrets").unwrap().command
        else {
            panic!("not db create");
        };
        assert!(show_secrets);
        assert!(
            read("db list --show-secrets")
                .unwrap_err()
                .message
                .contains("--show-secrets does not go with")
        );
        assert!(
            read("db drop shop --yes --write-env")
                .unwrap_err()
                .message
                .contains("--write-env does not go with")
        );
        assert_eq!(
            read("db drop shop --yes").unwrap().command,
            Command::Db(DbCommand::Drop {
                database: "shop".to_owned(),
                instance: None
            })
        );
        assert_eq!(
            read("db import shop dumps\\shop.sql.gz --drop-tables --yes --quick")
                .unwrap()
                .command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("dumps\\shop.sql.gz"),
                instance: None,
                backup_first: true,
                drop_tables: true,
                quick: true,
                user: None,
            })
        );
        assert_eq!(
            read("db import shop more.sql --append --no-backup")
                .unwrap()
                .command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("more.sql"),
                instance: None,
                backup_first: false,
                drop_tables: false,
                quick: false,
                user: None,
            })
        );
        assert_eq!(
            read("db import shop shop.sql --yes").unwrap().command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("shop.sql"),
                instance: None,
                backup_first: true,
                drop_tables: true,
                quick: false,
                user: None,
            })
        );
        assert_eq!(
            read("db import shop shop.sql --append").unwrap().command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("shop.sql"),
                instance: None,
                backup_first: true,
                drop_tables: false,
                quick: false,
                user: None,
            })
        );
        assert_eq!(
            read("db backups shop --instance mysql-8.4 --json")
                .unwrap()
                .command,
            Command::Db(DbCommand::Backups {
                database: Some("shop".to_owned()),
                instance: Some("mysql-8.4".to_owned()),
                delete: None,
            })
        );
        assert_eq!(
            read("db backups --delete shop-2026-12-05-0930-manual.sql.gz --yes")
                .unwrap()
                .command,
            Command::Db(DbCommand::Backups {
                database: None,
                instance: None,
                delete: Some("shop-2026-12-05-0930-manual.sql.gz".to_owned()),
            })
        );
        assert_eq!(
            read("db restore shop --latest --yes --quick")
                .unwrap()
                .command,
            Command::Db(DbCommand::Restore {
                database: "shop".to_owned(),
                file: None,
                instance: None,
                quick: true,
                user: None,
            })
        );
        let invocation = read("db restore shop D:\\dumps\\shop.sql.gz -y --timeout 600").unwrap();
        assert_eq!(
            invocation.command,
            Command::Db(DbCommand::Restore {
                database: "shop".to_owned(),
                file: Some("D:\\dumps\\shop.sql.gz".to_owned()),
                instance: None,
                quick: false,
                user: None,
            })
        );
        assert_eq!(invocation.timeout_secs, 600);
        // Import and restore run as a user of the database (roadmap 34.5).
        assert_eq!(
            read("db import shop shop.sql --append --user shop_user")
                .unwrap()
                .command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("shop.sql"),
                instance: None,
                backup_first: true,
                drop_tables: false,
                quick: false,
                user: Some("shop_user".to_owned()),
            })
        );
        assert_eq!(
            read("db restore shop --latest --yes --user=shop_reader")
                .unwrap()
                .command,
            Command::Db(DbCommand::Restore {
                database: "shop".to_owned(),
                file: None,
                instance: None,
                quick: false,
                user: Some("shop_reader".to_owned()),
            })
        );
        assert_eq!(
            read("db backup shop --user shop_user").unwrap_err().message,
            "--user does not go with `pendevo db backup`. Run `pendevo help db backup` to see \
             its options."
        );
        assert_eq!(
            read("db export shop D:\\shop.sql.gz -y --instance pg")
                .unwrap_err()
                .message,
            "--yes does not go with `pendevo db export`. Run `pendevo help db export` to see \
             its options."
        );
        assert_eq!(read("db backup shop").unwrap().command.word(), "db backup");
    }

    #[test]
    fn db_help_takes_the_db_command() {
        let topic = |word: &'static str| Command::Help { topic: Some(word) };
        assert_eq!(read("db").unwrap().command, topic("db"));
        assert_eq!(read("db --help").unwrap().command, topic("db"));
        assert_eq!(
            read("db create --help").unwrap().command,
            topic("db create")
        );
        assert_eq!(read("help db import").unwrap().command, topic("db import"));
        assert_eq!(read("help db").unwrap().command, topic("db"));
        assert!(
            read("help db dance")
                .unwrap_err()
                .message
                .contains("no command \"db dance\"")
        );
    }

    #[test]
    fn a_wrong_db_line_says_what_is_wrong() {
        let cases = [
            ("db dance", "There is no command \"db dance\""),
            ("db create", "needs a database name"),
            ("db create a b", "\"b\" is one too many"),
            ("db import shop", "needs a database name and a file"),
            (
                "db drop shop",
                "Add --yes to do it: `pendevo db drop shop --yes`",
            ),
            (
                "db restore shop --latest",
                "Add --yes to do it: `pendevo db restore shop --latest --yes`",
            ),
            ("db restore shop --yes", "Say which backup to restore"),
            ("db restore shop a.sql.gz --latest --yes", "not both"),
            // An import drops the tables by default, as in the app (roadmap 41.4).
            (
                "db import shop a.sql",
                "Add --yes to do it: `pendevo db import shop a.sql --yes`, or import on top \
                 of the tables with `pendevo db import shop a.sql --append`",
            ),
            (
                "db import shop a.sql --drop-tables",
                "Add --yes to do it: `pendevo db import shop a.sql --yes`",
            ),
            (
                "db import shop a.sql --append --quick",
                "--quick does not go with --append",
            ),
            (
                "db import shop a.sql --append --drop-tables",
                "--append and --drop-tables do not go together",
            ),
            // Without the backup a failed load after the drop has no way back (roadmap 42.2).
            (
                "db import shop a.sql --yes --no-backup",
                "--no-backup goes only with --append",
            ),
            (
                "db import shop a.sql --drop-tables --yes --no-backup",
                "`pendevo db import shop a.sql --append --no-backup`",
            ),
            (
                "db backups --delete a.sql.gz",
                "Add --yes to do it: `pendevo db backups --delete a.sql.gz --yes`",
            ),
            (
                "db backups shop --yes",
                "--yes does not go with `pendevo db backups`",
            ),
            ("db backups a b", "\"b\" is one too many"),
            (
                "db backup shop --user x",
                "--user does not go with `pendevo db backup`",
            ),
            (
                "db list --timeout 5",
                "--timeout does not go with `pendevo db list`",
            ),
            ("db list a --instance b", "Name the instance once"),
            ("db create shop --instance", "--instance needs a value"),
            ("db backup shop --force", "Unknown option --force for db"),
            ("db backup shop --timeout 0", "above 0"),
        ];
        for (line, expected) in cases {
            let error = read(line).unwrap_err();
            assert!(
                error.message.contains(expected),
                "{line}: {}",
                error.message
            );
            assert!(
                error.message.contains("pendevo help"),
                "{line}: {}",
                error.message
            );
        }
        assert!(read("db drop shop --json").unwrap_err().json);
    }
}
