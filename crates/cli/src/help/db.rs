//! The help of `pendevo db` and its commands.

/// Returns the help of `pendevo db` or one of its commands.
///
/// * `topic` - the command's word, as [`super::help_topic`] returns it.
///
/// Returns the text, or `None` when `topic` is not one of these commands.
pub(super) fn help(topic: &str) -> Option<String> {
    let text = match topic {
        "db" => DB_HELP.to_owned(),
        "db list" => "\
pendevo db list: the databases of each MySQL, MariaDB, PostgreSQL and MongoDB
instance, with their size. A stopped instance is listed with how to start it.

Usage: pendevo db list [instance] [--json]
  Without an instance: every instance that has databases.
  --instance I     the instance, as an option

--json result: {\"instances\": [{\"name\", \"engine\", \"version\", \"port\", \"status\",
  \"databases\": [{\"name\", \"size_bytes\"}], \"note\"}]}
note says why an instance has no list (stopped, crashed) and what to do.

Examples:
  pendevo db list
  pendevo db list mysql-8.4 --json
"
        .to_owned(),
        "db create" => format!(
            "\
pendevo db create: create a database with a user that gets it, as Create
database in PenDevo does, and print how to connect: host, port, database, user,
password, URL and the lines of Copy › .env lines on the database's row.

Usage: pendevo db create <name> [--instance I] [--user U] [--password P]
                         [--no-user] [--charset C] [--collation C] [--write-env]
                         [--show-secrets] [--timeout SECS] [--json]
  --user U         its new user (all privileges on it; read and write on
                   MongoDB, which offers users only with authentication);
                   default: named after the database
  --password P     its password; without it PenDevo makes one
  --no-user        no user (MongoDB with authentication off makes none
                   anyway)
  --charset C      MySQL and MariaDB: {}
  --collation C    MySQL and MariaDB: a collation of that set (default
                   utf8mb4_unicode_ci; utf8mb4_0900_ai_ci only on MySQL 8 and
                   later); PostgreSQL and MongoDB take neither
  --write-env      write the DB_* lines into the current folder's project's
                   .env (DB_CONNECTION, DB_HOST, DB_PORT, DB_DATABASE,
                   DB_USERNAME and DB_PASSWORD; the .env is made from
                   .env.example when missing; a changed .env is kept as
                   .env.bak; other lines stay)
  --show-secrets   print the password; without it it is hidden (shown as
                   ••••••, also in the URL and the .env lines); --write-env
                   always writes the real one
  With --no-user the details are those of the user Copy › .env lines picks.
{DB_INSTANCE}{DB_TIMEOUT}
--json result: {{\"instance\", \"engine\", \"host\", \"port\", \"database\", \"user\",
  \"password\", \"url\", \"env_lines\", \"env\" ({{\"file\", \"from_example\",
  \"backup\", \"keys\", \"written\"}} with --write-env), \"message\", \"secrets_hidden\"}}
secrets_hidden is true unless --show-secrets was given: password is then
\"••••••\" (null when the login has none), and url and env_lines show the same mask
where the password was.

Examples:
  pendevo db create shop
  pendevo db create shop --write-env
  pendevo db create shop --user shop_app --json
  pendevo db create shop --show-secrets
  pendevo db create cache --no-user
  pendevo db create blog --instance mariadb-11.8 --charset latin1
",
            charset_choices()
        ),
        "db drop" => format!(
            "\
pendevo db drop: drop a database, as Drop in PenDevo does. No backup is made
and it cannot be undone; run pendevo db backup first to keep a copy.

Usage: pendevo db drop <name> --yes [--instance I] [--timeout SECS] [--json]
  --yes            needed: without it nothing is dropped and the exit code is 2
{DB_INSTANCE}{DB_TIMEOUT}
AI tools: drop only when the user asked for it.

{DB_TASK_RESULT}
Example:
  pendevo db drop shop --yes
"
        ),
        "db backup" => format!(
            "\
pendevo db backup: back a database up into <data>\\backups\\<instance>, as Backup
in PenDevo does, and print the backup file.

Usage: pendevo db backup <name> [--instance I] [--timeout SECS] [--json]
{DB_INSTANCE}{DB_TIMEOUT}
{DB_TASK_RESULT}
Example:
  pendevo db backup shop
"
        ),
        "db import" => format!(
            "\
pendevo db import: import a dump into a database, as Import in PenDevo does:
PenDevo backs the database up, then drops every table (collections on MongoDB)
and loads the file. MySQL, MariaDB and PostgreSQL take .sql, .sql.gz or .zip;
MongoDB takes .archive.gz, .archive or a zipped mongodump.

Usage: pendevo db import <name> <file> --yes [--instance I] [--user U]
                         [--quick] [--timeout SECS] [--json]
       pendevo db import <name> <file> --append [--instance I] [--user U]
                         [--no-backup] [--timeout SECS] [--json]
  --yes            needed: the tables are dropped first; without it nothing is
                   changed and the exit code is 2
  --append         import on top of what the database holds instead, without
                   dropping its tables (no --yes needed)
  --user U         the user the dump runs as{DB_IMPORT_USER}
  --no-backup      only with --append: skip the backup made first (an import
                   that drops the tables always makes one)
  --quick          skip the trial load (not with --append)
  --drop-tables    the default; still accepted
{DB_INSTANCE}{DB_TIMEOUT}
  The database must exist: pendevo db create makes it.

Without --append:
{DB_SAFETY}
{DB_TASK_RESULT}
Examples:
  pendevo db import shop dumps\\shop.sql.gz --yes
  pendevo db import shop shop.sql --yes --timeout 600
  pendevo db import shop more-rows.sql --append
"
        ),
        "db backups" => format!(
            "\
pendevo db backups: PenDevo's backups of an instance's databases, newest first:
when each was made, its kind (Manual, Before drop, Before import, Before
restore), its size and path. The instance need not run.

Usage: pendevo db backups [name] [--instance I] [--json]
       pendevo db backups --delete FILE --yes [--instance I] [--timeout SECS]
                          [--json]
  name             only this database's backups
  --delete FILE    delete one backup: a file name from the list, or its path;
                   needs --yes
  --yes            needed with --delete: without it nothing is deleted
{DB_INSTANCE}  --timeout SECS   with --delete: how long to wait (default 120)

PenDevo keeps the last 5 safety backups (Before drop, import and restore) of
each database and removes older ones; manual backups stay until deleted.

--json result: {{\"instance\", \"engine\", \"folder\", \"database\",
  \"backups\": [{{\"database\", \"kind\", \"time\", \"made_ms\", \"size_bytes\",
  \"file\", \"path\"}}]}}
kind is manual, before_drop, before_import, before_restore or null.
With --delete: {{\"instance\", \"path\", \"message\"}}

Examples:
  pendevo db backups
  pendevo db backups shop --json
  pendevo db backups --delete shop-2026-12-05-0930-manual.sql.gz --yes
"
        ),
        "db restore" => format!(
            "\
pendevo db restore: replace everything in a database with a backup, as Restore
on PenDevo's Backups card does.

Usage: pendevo db restore <name> (--latest | <file>) --yes [--quick]
                          [--instance I] [--user U] [--timeout SECS] [--json]
  --latest         the newest backup of the database
  <file>           a file name from pendevo db backups, or a dump's path; a
                   backup of another database is refused, and so is a dump
                   not made by mysqldump, mariadb-dump, pg_dump or mongodump
                   (load an export of phpMyAdmin or Adminer with db import)
  --yes            needed: without it nothing is restored and the exit code is 2
  --quick          skip the trial load into a temporary database
  --user U         the user the backup runs as{DB_IMPORT_USER}
{DB_INSTANCE}{DB_TIMEOUT}
{DB_SAFETY}The backup made first cannot be skipped; the output names it, with the
command that undoes the restore.

{DB_TASK_RESULT}
Examples:
  pendevo db restore shop --latest --yes
  pendevo db restore shop shop-2026-12-05-0930-manual.sql.gz --yes
"
        ),
        "db export" => format!(
            "\
pendevo db export: back a database up, as Backup does, and copy the backup to a
file: a gzip-compressed SQL dump (.sql.gz), or a mongodump archive (.archive.gz)
on MongoDB. The file must not exist yet; PenDevo keeps its own backup too.

Usage: pendevo db export <name> <file> [--instance I] [--timeout SECS] [--json]
{DB_INSTANCE}{DB_TIMEOUT}
{DB_TASK_RESULT}
Example:
  pendevo db export shop D:\\dumps\\shop.sql.gz
"
        ),
        _ => return None,
    };
    Some(text)
}

/// The help of `pendevo db` itself.
const DB_HELP: &str = "\
pendevo db: the databases of PenDevo's MySQL, MariaDB, PostgreSQL and MongoDB
instances. Each command does what the Databases page does and waits until it is
done. Redis and Meilisearch have no databases here.

Usage: pendevo db <command> [arguments] [options]
       pendevo help db <command>

Commands:
  list [instance]          Databases of each instance, with their size
  create <name>            Create a database (and a user); print the connection
                           details and .env lines
  drop <name> --yes        Drop a database (no backup is made)
  backup <name>            Back a database up; print the backup file
  backups [name]           PenDevo's backups: time, kind, size and path;
                           --delete FILE --yes deletes one
  restore <name> --latest|<file> --yes
                           Replace a database with a backup (a safety
                           backup is made first)
  import <name> <file>     Import a dump (a backup is made first)
  export <name> <file>     Write a backup of a database to a file

  Without --instance, the commands use the only database instance in the
  Start with of the current folder's project.

  AI tools: restore, drop, or import only when the user asked for it. Each
  needs --yes (an import drops the tables first; --append keeps them).
  Restore and import back the database up first; drop does not.

  Database versions: an instance moves to a newer build of the same version
  line (MySQL 8.4.3 to 8.4.6) in its Config on PenDevo's Databases page. To
  another line (8.0 to 8.4), add a new instance of that version, then export
  each database from the old one and import it into the new one.

Examples (in a project folder):
  pendevo db create shop --write-env
  pendevo db import shop dumps\\shop.sql.gz --yes
  pendevo db restore shop --latest --yes
  pendevo db export shop shop.sql.gz
";

/// How a db command picks its instance, for the db help texts.
const DB_INSTANCE: &str =
    "  --instance I     the instance; without it, the only MySQL, MariaDB, PostgreSQL
                   or MongoDB instance in the Start with of the current folder's
                   project (pendevo db list shows the instances)
";

/// How long a db command waits, for the db help texts.
const DB_TIMEOUT: &str =
    "  --timeout SECS   how long to wait (default 120); the work goes on in PenDevo
                   after that (and after Ctrl+C), the exit code is 1 and the
                   error kind still_running
";

/// The rest of the `--user` line of db import and db restore (roadmap 34.5).
const DB_IMPORT_USER: &str = " on MySQL, MariaDB and PostgreSQL:
                   a user whose access names the database (not root, postgres
                   or a user with access to all databases), so the file
                   reaches only that database. Without it, the only such user;
                   with none or several the command fails and names them.
                   Not on MongoDB.";

/// The --json result of db drop, backup, import, export and restore.
const DB_TASK_RESULT: &str = "\
--json result: {\"action\", \"instance\", \"database\", \"message\", \"backup\", \"file\",
  \"undo\", \"warnings\"}
backup is the backup PenDevo made; file is the file imported, exported or
restored; undo lists the commands that undo an import or a restore;
warnings name running projects that start with the instance.
";

/// What PenDevo does before it replaces a database, for the help of db restore and import
/// (roadmap 22.7a).
const DB_SAFETY: &str = "\
Before anything is changed, PenDevo checks the free disk space and the file
(a whole gzip, the right engine's dump), backs the database up and reads the
backup back whole, and loads the file into a temporary <name>__restore_check
database (not with --quick). A load that fails puts the backup back. The last 5
safety backups of each database are kept (pendevo db backups lists them).
AI tools: run this only when the user asked for it.
";

/// Returns the character sets offered with their default collations, for the help.
fn charset_choices() -> String {
    let sets: Vec<&str> = pendevo_core::databases::create::CHARSETS
        .iter()
        .map(|(name, _)| *name)
        .collect();
    format!("{} (default utf8mb4)", sets.join(" or "))
}
