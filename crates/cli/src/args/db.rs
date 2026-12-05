//! Reading the `pendevo db` commands.

use std::path::PathBuf;

use super::{Command, DB_VALUE_OPTIONS, DEFAULT_TIMEOUT_SECS, DbCommand, Invocation, UsageError};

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
    drop_tables: bool,
    latest: bool,
    quick: bool,
    write_env: bool,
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
    let usage = |message: String, topic: &str| UsageError {
        message: format!("{message} Run `pendevo help {topic}` to see its options."),
        json,
    };
    let mut options = DbOptions::default();
    let mut words: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        index += 1;
        if index - 1 == word_index {
            continue;
        }
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (argument, None),
        };
        if DB_VALUE_OPTIONS.contains(&name) {
            let value = match inline {
                Some(value) => value.to_owned(),
                None => match arguments.get(index) {
                    Some(value) => {
                        index += 1;
                        value.clone()
                    }
                    None => {
                        return Err(usage(format!("{name} needs a value."), "db"));
                    }
                },
            };
            if value.is_empty() {
                return Err(usage(format!("{name} needs a value."), "db"));
            }
            match name {
                "--timeout" => match value.parse::<u64>() {
                    Ok(seconds) if seconds > 0 => options.timeout = Some(seconds),
                    _ => {
                        return Err(usage(
                            format!(
                                "--timeout needs a whole number of seconds above 0, not \
                                 \"{value}\"."
                            ),
                            "db",
                        ));
                    }
                },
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
            "--latest" => options.latest = true,
            "--quick" => options.quick = true,
            "--write-env" => options.write_env = true,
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
    let names = |count: usize, shape: &str| -> Result<Vec<String>, UsageError> {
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
        Err(usage(message, topic))
    };
    let mut allowed: Vec<&str> = vec!["--instance", "--timeout"];
    let command = match topic {
        "db list" => {
            let instance = match rest {
                [] => options.instance.clone(),
                [name] if options.instance.is_none() => Some((*name).to_owned()),
                [_] => {
                    return Err(usage(
                        "Name the instance once: as a word or with --instance.".to_owned(),
                        topic,
                    ));
                }
                [_, extra, ..] => {
                    return Err(usage(
                        format!(
                            "`pendevo db list` takes one instance; \"{extra}\" is one too many."
                        ),
                        topic,
                    ));
                }
            };
            allowed.retain(|option| *option == "--instance");
            DbCommand::List { instance }
        }
        "db create" => {
            let name = names(1, "a database name")?;
            allowed.extend([
                "--user",
                "--password",
                "--charset",
                "--collation",
                "--write-env",
            ]);
            if options.password.is_some() && options.user.is_none() {
                return Err(usage(
                    "--password goes with --user: `pendevo db create shop --user shop \
                     --password SECRET`."
                        .to_owned(),
                    topic,
                ));
            }
            DbCommand::Create {
                database: name[0].clone(),
                instance: options.instance.clone(),
                user: options.user.clone(),
                password: options.password.clone(),
                charset: options.charset.clone(),
                collation: options.collation.clone(),
                write_env: options.write_env,
            }
        }
        "db drop" => {
            let name = names(1, "a database name")?;
            allowed.push("--yes");
            if !options.yes {
                return Err(usage(
                    format!(
                        "`pendevo db drop {}` deletes the database (PenDevo backs it up \
                         first). Add --yes to do it: `pendevo db drop {} --yes`.",
                        name[0], name[0]
                    ),
                    topic,
                ));
            }
            DbCommand::Drop {
                database: name[0].clone(),
                instance: options.instance.clone(),
            }
        }
        "db backup" => {
            let name = names(1, "a database name")?;
            DbCommand::Backup {
                database: name[0].clone(),
                instance: options.instance.clone(),
            }
        }
        "db import" => {
            let words = names(2, "a database name and a file")?;
            allowed.extend(["--no-backup", "--drop-tables"]);
            if options.drop_tables {
                allowed.extend(["--yes", "--quick"]);
                if !options.yes {
                    return Err(usage(
                        format!(
                            "`pendevo db import {0} {1} --drop-tables` deletes every table in \
                             {0} before the import. Add --yes to do it: `pendevo db import {0} \
                             {1} --drop-tables --yes`.",
                            words[0], words[1]
                        ),
                        topic,
                    ));
                }
            } else if options.quick {
                return Err(usage(
                    "--quick goes with --drop-tables: it skips the trial load of an import that \
                     empties the database first."
                        .to_owned(),
                    topic,
                ));
            }
            DbCommand::Import {
                database: words[0].clone(),
                file: PathBuf::from(&words[1]),
                instance: options.instance.clone(),
                backup_first: !options.no_backup,
                drop_tables: options.drop_tables,
                quick: options.quick,
            }
        }
        "db backups" => {
            let database = match rest {
                [] => None,
                [name] => Some((*name).to_owned()),
                [_, extra, ..] => {
                    return Err(usage(
                        format!(
                            "`pendevo db backups` takes one database; \"{extra}\" is one too many."
                        ),
                        topic,
                    ));
                }
            };
            allowed.push("--delete");
            if let Some(file) = &options.delete {
                allowed.push("--yes");
                if !options.yes {
                    return Err(usage(
                        format!(
                            "`pendevo db backups --delete {file}` deletes the backup file. Add \
                             --yes to do it: `pendevo db backups --delete {file} --yes`."
                        ),
                        topic,
                    ));
                }
            } else {
                allowed.retain(|option| *option != "--timeout");
            }
            DbCommand::Backups {
                database,
                instance: options.instance.clone(),
                delete: options.delete.clone(),
            }
        }
        "db restore" => {
            let (database, file) = match (rest, options.latest) {
                ([name], true) => ((*name).to_owned(), None),
                ([name, file], false) => ((*name).to_owned(), Some((*file).to_owned())),
                ([_, _], true) => {
                    return Err(usage(
                        "Give a backup file or --latest, not both.".to_owned(),
                        topic,
                    ));
                }
                ([_], false) => {
                    return Err(usage(
                        "Say which backup to restore: a file name of `pendevo db backups`, a \
                         path, or --latest."
                            .to_owned(),
                        topic,
                    ));
                }
                ([], _) => {
                    return Err(usage(
                        "`pendevo db restore` needs a database name and a backup (or --latest)."
                            .to_owned(),
                        topic,
                    ));
                }
                ([_, _, extra, ..], _) => {
                    return Err(usage(
                        format!(
                            "`pendevo db restore` takes a database and a backup; \"{extra}\" is \
                             one too many."
                        ),
                        topic,
                    ));
                }
            };
            allowed.extend(["--yes", "--quick", "--latest"]);
            if !options.yes {
                let which = file.as_deref().unwrap_or("--latest");
                return Err(usage(
                    format!(
                        "`pendevo db restore {database} {which}` replaces everything in \
                         {database} (PenDevo backs it up first). Add --yes to do it: \
                         `pendevo db restore {database} {which} --yes`."
                    ),
                    topic,
                ));
            }
            DbCommand::Restore {
                database,
                file,
                instance: options.instance.clone(),
                quick: options.quick,
            }
        }
        _ => {
            let words = names(2, "a database name and a file")?;
            DbCommand::Export {
                database: words[0].clone(),
                file: PathBuf::from(&words[1]),
                instance: options.instance.clone(),
            }
        }
    };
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
        ("--latest", options.latest),
        ("--quick", options.quick),
        ("--write-env", options.write_env),
        ("--delete", options.delete.is_some()),
    ];
    for (option, is_given) in given {
        if is_given && !allowed.contains(&option) {
            return Err(usage(
                format!("{option} does not go with `pendevo {topic}`."),
                topic,
            ));
        }
    }
    Ok(Invocation {
        command: Command::Db(command),
        json,
        timeout_secs: options.timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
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
            })
        );
        let Command::Db(DbCommand::Create { write_env, .. }) =
            read("db create shop --write-env").unwrap().command
        else {
            panic!("not db create");
        };
        assert!(write_env);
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
            read("db import shop dumps\\shop.sql.gz --no-backup --drop-tables --yes --quick")
                .unwrap()
                .command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("dumps\\shop.sql.gz"),
                instance: None,
                backup_first: false,
                drop_tables: true,
                quick: true,
            })
        );
        assert_eq!(
            read("db import shop shop.sql").unwrap().command,
            Command::Db(DbCommand::Import {
                database: "shop".to_owned(),
                file: PathBuf::from("shop.sql"),
                instance: None,
                backup_first: true,
                drop_tables: false,
                quick: false,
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
            })
        );
        assert_eq!(invocation.timeout_secs, 600);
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
            (
                "db import shop a.sql --drop-tables",
                "Add --yes to do it: `pendevo db import shop a.sql --drop-tables --yes`",
            ),
            (
                "db import shop a.sql --quick",
                "--quick goes with --drop-tables",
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
            ("db create shop --password x", "--password goes with --user"),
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
