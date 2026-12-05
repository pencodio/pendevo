//! Writing a project's `.env` (roadmap 22.9): `pendevo create --write-env` and
//! `pendevo db create --write-env` copy `.env.example` to `.env` when there is none, then
//! set the connection lines of the databases and services PenDevo runs. Every other line and
//! comment stays as it is, and a `.env` that is changed is first copied to `.env.bak`.

use std::path::{Path, PathBuf};

use crate::databases::connection::Login;
use crate::databases::instance::{Engine, Instance};
use crate::ports::Port;
use crate::templates::repo::env_values;

/// What a write of `.env` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvWritten {
    /// The `.env` file.
    pub file: PathBuf,
    /// It was made from `.env.example`.
    pub from_example: bool,
    /// The copy of the old `.env`, when one was changed.
    pub backup: Option<PathBuf>,
    /// The keys set, in order.
    pub keys: Vec<String>,
}

/// Returns the value of a key in a project's `.env`, or in its `.env.example` when there is
/// no `.env` yet.
///
/// * `folder` - the project folder.
/// * `key` - the key.
pub fn current_value(folder: &Path, key: &str) -> Option<String> {
    let env = folder.join(".env");
    let path = if env.is_file() {
        env
    } else {
        folder.join(".env.example")
    };
    let text = std::fs::read_to_string(path).ok()?;
    env_values(&text)
        .into_iter()
        .find(|(found, _)| found == key)
        .map(|(_, value)| value)
}

/// Returns a value as it goes in a `.env` line: as it is when it is plain, else in double
/// quotes.
///
/// * `value` - the value.
fn quoted(value: &str) -> String {
    let plain = value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "-_.:/@%+,".contains(character));
    if plain {
        return value.to_owned();
    }
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Returns the key a `.env` line sets, and whether the line is commented out.
///
/// * `line` - the line.
fn line_key(line: &str) -> Option<(&str, bool)> {
    let trimmed = line.trim_start();
    let (text, commented) = match trimmed.strip_prefix('#') {
        Some(rest) => (rest.trim_start(), true),
        None => (trimmed, false),
    };
    let text = text.strip_prefix("export ").unwrap_or(text);
    let (key, _) = text.split_once('=')?;
    let key = key.trim();
    let is_key = !key.is_empty()
        && key
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');
    is_key.then_some((key, commented))
}

/// Sets keys in the text of a `.env` file: a line that sets the key gets the new value, a
/// commented-out line of the key (`# DB_HOST=127.0.0.1`) is turned back on when no line sets
/// it, and a key found nowhere is added at the end. Comments and other lines stay as they
/// are, and so do the line endings.
///
/// * `text` - the file's text.
/// * `values` - the keys and their values, in order.
///
/// Returns the new text.
pub fn set_values(text: &str, values: &[(String, String)]) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut added: Vec<String> = Vec::new();
    for (key, value) in values {
        let line = format!("{key}={}", quoted(value));
        let active: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, found)| line_key(found) == Some((key.as_str(), false)))
            .map(|(index, _)| index)
            .collect();
        if !active.is_empty() {
            for index in active {
                let export = lines[index].trim_start().starts_with("export ");
                lines[index] = if export {
                    format!("export {line}")
                } else {
                    line.clone()
                };
            }
            continue;
        }
        if let Some(index) = lines
            .iter()
            .position(|found| line_key(found) == Some((key.as_str(), true)))
        {
            lines[index] = line;
            continue;
        }
        added.push(line);
    }
    if !added.is_empty() {
        if lines.last().is_some_and(|last| !last.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.extend(added);
    }
    let mut result = lines.join(newline);
    result.push_str(newline);
    result
}

/// Sets keys in a project's `.env`: made from `.env.example` (or empty) when there is
/// none, copied to `.env.bak` first when it is changed.
///
/// * `folder` - the project folder.
/// * `values` - the keys and their values, in order.
///
/// Returns what was written, or why the file could not be written.
pub fn write_env(folder: &Path, values: &[(String, String)]) -> Result<EnvWritten, String> {
    let file = folder.join(".env");
    let example = folder.join(".env.example");
    let existing = file.is_file();
    let (text, from_example) = if existing {
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("Cannot read {}: {error}", file.display()))?;
        (text, false)
    } else if example.is_file() {
        let text = std::fs::read_to_string(&example)
            .map_err(|error| format!("Cannot read {}: {error}", example.display()))?;
        (text, true)
    } else {
        (String::new(), false)
    };
    let new_text = set_values(&text, values);
    let keys = values.iter().map(|(key, _)| key.clone()).collect();
    let mut backup = None;
    if existing {
        if new_text == text {
            return Ok(EnvWritten {
                file,
                from_example,
                backup,
                keys,
            });
        }
        let copy = folder.join(".env.bak");
        std::fs::copy(&file, &copy).map_err(|error| {
            format!(
                "Cannot copy {} to {}: {error}. Nothing was changed.",
                file.display(),
                copy.display()
            )
        })?;
        backup = Some(copy);
    }
    std::fs::write(&file, new_text)
        .map_err(|error| format!("Cannot write {}: {error}", file.display()))?;
    Ok(EnvWritten {
        file,
        from_example,
        backup,
        keys,
    })
}

/// Returns a pair of strings.
///
/// * `key`, `value` - the pair.
fn pair(key: &str, value: impl Into<String>) -> (String, String) {
    (key.to_owned(), value.into())
}

/// Returns the Laravel lines of a database: `DB_CONNECTION`, `DB_HOST`, `DB_PORT`,
/// `DB_DATABASE`, `DB_USERNAME` and `DB_PASSWORD`; MongoDB gets `DB_CONNECTION=mongodb`,
/// `DB_URI` and `DB_DATABASE`. On MySQL and MariaDB a `DB_CONNECTION` of `mysql` or
/// `mariadb` is kept, so a Laravel without the mariadb driver still works.
///
/// * `instance` - the instance.
/// * `login` - who connects, with the plain password.
/// * `database` - the database.
/// * `connection` - the `DB_CONNECTION` the project has now, if any.
pub fn database_values(
    instance: &Instance,
    login: &Login,
    database: &str,
    connection: Option<&str>,
) -> Vec<(String, String)> {
    if instance.engine == Engine::Mongodb {
        let url = crate::databases::connection::url(instance, login, Some(database));
        return vec![
            pair("DB_CONNECTION", "mongodb"),
            pair("DB_URI", url),
            pair("DB_DATABASE", database),
        ];
    }
    let connection = match instance.engine {
        Engine::Postgresql => "pgsql".to_owned(),
        _ => match connection.map(str::to_lowercase).as_deref() {
            Some(kept @ ("mysql" | "mariadb")) => kept.to_owned(),
            _ => "mysql".to_owned(),
        },
    };
    vec![
        pair("DB_CONNECTION", connection),
        pair("DB_HOST", "127.0.0.1"),
        pair("DB_PORT", instance.port.0.to_string()),
        pair("DB_DATABASE", database),
        pair("DB_USERNAME", login.user.clone()),
        pair("DB_PASSWORD", login.password.clone()),
    ]
}

/// Returns the Laravel lines of a Redis instance: `REDIS_HOST`, `REDIS_PORT` and
/// `REDIS_PASSWORD` (`null` without one).
///
/// * `port` - the instance's port.
/// * `password` - its plain password; empty when it has none.
pub fn redis_values(port: Port, password: &str) -> Vec<(String, String)> {
    let password = if password.is_empty() {
        "null"
    } else {
        password
    };
    vec![
        pair("REDIS_HOST", "127.0.0.1"),
        pair("REDIS_PORT", port.0.to_string()),
        pair("REDIS_PASSWORD", password),
    ]
}

/// Returns the Laravel Scout lines of a Meilisearch instance: `MEILISEARCH_HOST` and
/// `MEILISEARCH_KEY`.
///
/// * `port` - the instance's port.
/// * `key` - its plain master key; empty when it has none.
pub fn meilisearch_values(port: Port, key: &str) -> Vec<(String, String)> {
    vec![
        pair("MEILISEARCH_HOST", format!("http://127.0.0.1:{}", port.0)),
        pair("MEILISEARCH_KEY", key),
    ]
}

/// Returns the mail lines that send every mail to Mailpit: `MAIL_MAILER=smtp`,
/// `MAIL_HOST`, `MAIL_PORT` and no user or password.
///
/// * `smtp` - Mailpit's SMTP port.
pub fn mailpit_values(smtp: Port) -> Vec<(String, String)> {
    vec![
        pair("MAIL_MAILER", "smtp"),
        pair("MAIL_HOST", "127.0.0.1"),
        pair("MAIL_PORT", smtp.0.to_string()),
        pair("MAIL_USERNAME", "null"),
        pair("MAIL_PASSWORD", "null"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn set_values_keeps_comments_and_other_lines() {
        let text = "APP_NAME=Shop\n\n# Database\nDB_CONNECTION=sqlite\n# DB_HOST=127.0.0.1\n# DB_PORT=3306\nexport DB_DATABASE=old # note\n\nMAIL_MAILER=log\n";
        let result = set_values(
            text,
            &values(&[
                ("DB_CONNECTION", "mysql"),
                ("DB_HOST", "127.0.0.1"),
                ("DB_PORT", "3307"),
                ("DB_DATABASE", "shop"),
                ("DB_PASSWORD", "a b#c"),
                ("MAIL_MAILER", "smtp"),
            ]),
        );
        assert_eq!(
            result,
            "APP_NAME=Shop\n\n# Database\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3307\nexport DB_DATABASE=shop\n\nMAIL_MAILER=smtp\n\nDB_PASSWORD=\"a b#c\"\n"
        );
        let windows = set_values("A=1\r\n# B=2\r\n", &values(&[("B", "3")]));
        assert_eq!(windows, "A=1\r\nB=3\r\n");
        assert_eq!(set_values("", &values(&[("A", "")])), "A=\n");
        // A comment that only mentions a key is not a line of it.
        let kept = set_values("# Set DB_HOST below\n", &values(&[("DB_HOST", "x")]));
        assert_eq!(kept, "# Set DB_HOST below\n\nDB_HOST=x\n");
    }

    #[test]
    fn write_env_copies_the_example_and_keeps_a_backup() {
        let folder = std::env::temp_dir().join(format!("pendevo-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".env.example"), "APP_KEY=\nDB_HOST=localhost\n").unwrap();
        let written = write_env(&folder, &values(&[("DB_HOST", "127.0.0.1")])).unwrap();
        assert!(written.from_example);
        assert_eq!(written.backup, None);
        assert_eq!(
            std::fs::read_to_string(folder.join(".env")).unwrap(),
            "APP_KEY=\nDB_HOST=127.0.0.1\n"
        );
        assert_eq!(
            std::fs::read_to_string(folder.join(".env.example")).unwrap(),
            "APP_KEY=\nDB_HOST=localhost\n"
        );
        assert_eq!(
            current_value(&folder, "DB_HOST").as_deref(),
            Some("127.0.0.1")
        );

        let written = write_env(&folder, &values(&[("DB_PORT", "3307")])).unwrap();
        assert!(!written.from_example);
        assert_eq!(written.backup, Some(folder.join(".env.bak")));
        assert_eq!(
            std::fs::read_to_string(folder.join(".env.bak")).unwrap(),
            "APP_KEY=\nDB_HOST=127.0.0.1\n"
        );
        // Nothing to change: no new backup, the file stays.
        std::fs::remove_file(folder.join(".env.bak")).unwrap();
        let written = write_env(&folder, &values(&[("DB_PORT", "3307")])).unwrap();
        assert_eq!(written.backup, None);
        assert!(!folder.join(".env.bak").exists());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_service_lines_follow_laravel() {
        assert_eq!(
            redis_values(Port(6380), ""),
            values(&[
                ("REDIS_HOST", "127.0.0.1"),
                ("REDIS_PORT", "6380"),
                ("REDIS_PASSWORD", "null")
            ])
        );
        assert_eq!(
            mailpit_values(Port(1025))[2],
            ("MAIL_PORT".to_owned(), "1025".to_owned())
        );
        assert_eq!(
            meilisearch_values(Port(7701), "key")[0].1,
            "http://127.0.0.1:7701"
        );
    }
}
