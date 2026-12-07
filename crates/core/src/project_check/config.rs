//! The config files of PHP projects: Laravel's `.env`, WordPress's `wp-config.php` and
//! Joomla's `configuration.php`. A missing file is told; one that points at this computer is
//! compared with PenDevo's instances: the port must be one of PenDevo's instances of that
//! engine, and the database and the user are checked only while that instance runs.

use std::path::Path;

use regex::Regex;

use super::{InstanceFacts, Problem, ProblemCode};
use crate::databases::instance::Engine;
use crate::project::{Project, Template};
use crate::templates::repo::env_values;

/// The engines a config file can point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    /// MySQL or MariaDB, which serve the same clients.
    Mysql,
    Postgresql,
}

impl Family {
    /// Returns whether an instance's engine serves this family.
    ///
    /// * `engine` - the instance's engine.
    fn serves(self, engine: Engine) -> bool {
        match self {
            Family::Mysql => engine.is_mysql_family(),
            Family::Postgresql => engine == Engine::Postgresql,
        }
    }

    /// Returns the port a config file means when it names none.
    fn default_port(self) -> u16 {
        match self {
            Family::Mysql => 3306,
            Family::Postgresql => 5432,
        }
    }

    /// Returns the name shown to the user.
    fn label(self) -> &'static str {
        match self {
            Family::Mysql => "MySQL or MariaDB",
            Family::Postgresql => "PostgreSQL",
        }
    }
}

/// The connection a config file names.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Connection {
    /// The file, as the user reads it: `.env`.
    file: &'static str,
    family: Family,
    host: String,
    /// The port named, or `None` for the engine's default port.
    port: Option<u16>,
    /// How the host and port read in the file: "DB_HOST=127.0.0.1, DB_PORT=3306".
    host_found: String,
    database: Option<String>,
    /// The key of the database name: `DB_DATABASE`, `DB_NAME`, `$db`.
    database_key: &'static str,
    user: Option<String>,
    /// The key of the user: `DB_USERNAME`, `DB_USER`, `$user`.
    user_key: &'static str,
}

impl Connection {
    /// Returns the hint that sets the port to an instance's port.
    ///
    /// * `port` - the instance's port.
    /// * `instance` - the instance's name.
    fn port_hint(&self, port: u16, instance: &str) -> String {
        match self.file {
            ".env" => format!("Set DB_PORT={port} in .env ({instance})"),
            "wp-config.php" => {
                format!("Set DB_HOST to 127.0.0.1:{port} in wp-config.php ({instance})")
            }
            _ => format!("Set $host to 127.0.0.1:{port} in configuration.php ({instance})"),
        }
    }
}

/// Checks the config file of a Laravel, WordPress or Joomla folder.
///
/// * `project` - the project.
/// * `kind` - what the folder is: Laravel, WordPress or Joomla.
/// * `instances` - PenDevo's database instances.
/// * `problems` - where problems go.
pub(super) fn check(
    project: &Project,
    kind: Template,
    instances: &[InstanceFacts],
    problems: &mut Vec<Problem>,
) {
    let folder = project.folder.as_path();
    let connection = match kind {
        Template::Laravel => {
            let env = folder.join(".env");
            if !env.is_file() {
                let found = if folder.join(".env.example").is_file() {
                    ".env.example is there, .env is not"
                } else {
                    "no .env or .env.example"
                };
                problems.push(
                    Problem::new(ProblemCode::ConfigMissing, ".env is missing", found)
                        .with_hint("Copy .env.example to .env and set its DB_ lines"),
                );
                return;
            }
            read_env(&env)
        }
        Template::WordPress => {
            let web_root = folder.join(project.web_root.trim_matches(['/', '\\']));
            let path = crate::wordpress::config_file(&web_root)
                .or_else(|| crate::wordpress::config_file(folder));
            let Some(path) = path else {
                // A new WordPress has no wp-config.php until its installer runs.
                let found = if web_root.join("wp-config-sample.php").is_file() {
                    "wp-config-sample.php only"
                } else {
                    "no wp-config.php"
                };
                problems.push(
                    Problem::note(
                        ProblemCode::ConfigMissing,
                        "wp-config.php is missing: WordPress is not set up yet, or the file \
                         was removed",
                        found,
                    )
                    .with_hint("Open the site to run the WordPress installer"),
                );
                return;
            };
            read_wordpress(&path)
        }
        Template::Joomla => {
            let path = folder.join("configuration.php");
            if !path.is_file() {
                // A new Joomla has no configuration.php until its installer runs, and the
                // installer removes `installation/` when it is done.
                if !folder.join("installation").is_dir() {
                    problems.push(Problem::new(
                        ProblemCode::ConfigMissing,
                        "configuration.php is missing",
                        "no configuration.php and no installation/ folder",
                    ));
                }
                return;
            }
            read_joomla(&path)
        }
        _ => None,
    };
    if let Some(connection) = connection {
        compare(&connection, instances, problems);
    }
}

/// Compares a connection that points at this computer with PenDevo's instances.
///
/// * `connection` - what the config file names.
/// * `instances` - PenDevo's database instances.
/// * `problems` - where problems go.
fn compare(connection: &Connection, instances: &[InstanceFacts], problems: &mut Vec<Problem>) {
    if !is_this_computer(&connection.host) {
        return;
    }
    let port = connection
        .port
        .unwrap_or_else(|| connection.family.default_port());
    let candidates: Vec<&InstanceFacts> = instances
        .iter()
        .filter(|instance| connection.family.serves(instance.engine))
        .collect();
    let Some(instance) = candidates
        .iter()
        .find(|instance| instance.port.0 == port)
        .copied()
    else {
        let pendevo = if candidates.is_empty() {
            format!("PenDevo has no {} instance", connection.family.label())
        } else {
            let list: Vec<String> = candidates
                .iter()
                .map(|instance| format!("{} on {}", instance.name, instance.port))
                .collect();
            format!("PenDevo has {}", list.join(", "))
        };
        let mut problem = Problem::new(
            ProblemCode::ConfigPort,
            format!(
                "{} points at port {port}, where PenDevo has no {} instance",
                connection.file,
                connection.family.label()
            ),
            format!("{}; {pendevo}", connection.host_found),
        );
        problem = match candidates.as_slice() {
            [] => problem.with_hint(format!(
                "Add a {} instance in Databases",
                connection.family.label()
            )),
            [only] => problem.with_hint(connection.port_hint(only.port.0, &only.name)),
            _ => problem,
        };
        problems.push(problem);
        return;
    };
    let Some(lists) = &instance.lists else {
        return;
    };
    if let Some(database) = &connection.database
        && !contains(&lists.databases, database)
    {
        problems.push(
            Problem::new(
                ProblemCode::ConfigDatabase,
                format!("The database {database} is not on {}", instance.name),
                format!(
                    "{}={database}; {} has {}",
                    connection.database_key,
                    instance.name,
                    names_or_none(&lists.databases, "no databases")
                ),
            )
            .with_hint(format!(
                "Run pendevo db create {database} --instance {}",
                instance.name
            )),
        );
    }
    if let Some(user) = &connection.user
        && let Some(users) = &lists.users
        && !contains(users, user)
    {
        problems.push(Problem::new(
            ProblemCode::ConfigUser,
            format!("The user {user} is not on {}", instance.name),
            format!(
                "{}={user}; {} has {}",
                connection.user_key,
                instance.name,
                names_or_none(users, "no users")
            ),
        ));
    }
}

/// Returns whether a list holds a name, ignoring case (MySQL on Windows keeps database names
/// in lowercase).
///
/// * `list` - the names.
/// * `name` - the name.
fn contains(list: &[String], name: &str) -> bool {
    list.iter().any(|found| found.eq_ignore_ascii_case(name))
}

/// Returns a short list of names, or `none` for an empty list.
///
/// * `names` - the names.
/// * `none` - the text for no names.
fn names_or_none(names: &[String], none: &str) -> String {
    if names.is_empty() {
        none.to_owned()
    } else {
        super::short_list(names, 6)
    }
}

/// Returns whether a host is this computer: `127.0.0.1`, `localhost` or `::1`.
///
/// * `host` - the host.
fn is_this_computer(host: &str) -> bool {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// Splits a host that may carry a port, as WordPress and Joomla write it: `127.0.0.1:3307`,
/// `[::1]:3307`, `::1`, or `localhost:/tmp/mysql.sock` (a socket, so no port).
///
/// * `text` - the host as written.
///
/// Returns the host and the port, if one is named.
fn split_host(text: &str) -> (String, Option<u16>) {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest.split_once(']').unwrap_or((rest, ""));
        let port = after.strip_prefix(':').and_then(|port| port.parse().ok());
        return (host.to_owned(), port);
    }
    if text.matches(':').count() > 1 {
        return (text.to_owned(), None);
    }
    match text.split_once(':') {
        Some((host, port)) => (host.to_owned(), port.trim().parse().ok()),
        None => (text.to_owned(), None),
    }
}

/// Reads the connection of a Laravel `.env`: `DB_CONNECTION`, `DB_HOST`, `DB_PORT`,
/// `DB_DATABASE`, `DB_USERNAME`. A connection other than MySQL, MariaDB or PostgreSQL
/// (SQLite, SQL Server) or none at all gives `None`.
///
/// * `path` - the `.env` file.
fn read_env(path: &Path) -> Option<Connection> {
    let text = std::fs::read_to_string(path).ok()?;
    let values = env_values(&text);
    let value = |key: &str| -> Option<String> {
        values
            .iter()
            .rev()
            .find(|(found, _)| found == key)
            .map(|(_, value)| value.clone())
    };
    let family = match value("DB_CONNECTION")?.to_lowercase().as_str() {
        "mysql" | "mariadb" => Family::Mysql,
        "pgsql" | "postgres" | "postgresql" => Family::Postgresql,
        _ => return None,
    };
    let host = value("DB_HOST").unwrap_or_else(|| "127.0.0.1".to_owned());
    let port_text = value("DB_PORT");
    let port = match &port_text {
        Some(text) if !text.is_empty() => Some(text.parse().ok()?),
        _ => None,
    };
    let host_found = match &port_text {
        Some(port) => format!("DB_HOST={host}, DB_PORT={port}"),
        None => format!("DB_HOST={host}, no DB_PORT"),
    };
    Some(Connection {
        file: ".env",
        family,
        host,
        port,
        host_found,
        database: value("DB_DATABASE").filter(|name| !name.is_empty()),
        database_key: "DB_DATABASE",
        user: value("DB_USERNAME").filter(|name| !name.is_empty()),
        user_key: "DB_USERNAME",
    })
}

/// Reads the connection of `wp-config.php`: `DB_HOST`, `DB_NAME`, `DB_USER`. A value that is
/// not a plain string (`getenv(...)`) gives `None` for it; no `DB_HOST` gives `None`.
///
/// * `path` - the `wp-config.php` file.
fn read_wordpress(path: &Path) -> Option<Connection> {
    let text = std::fs::read_to_string(path).ok()?;
    let define = |key: &str| -> Option<String> {
        let pattern = format!(r#"define\s*\(\s*['"]{key}['"]\s*,\s*['"]([^'"]*)['"]\s*\)"#);
        first_match(&text, &pattern)
    };
    let host_text = define("DB_HOST")?;
    let (host, port) = split_host(&host_text);
    Some(Connection {
        file: "wp-config.php",
        family: Family::Mysql,
        host,
        port,
        host_found: format!("DB_HOST={host_text}"),
        database: define("DB_NAME").filter(|name| !name.is_empty()),
        database_key: "DB_NAME",
        user: define("DB_USER").filter(|name| !name.is_empty()),
        user_key: "DB_USER",
    })
}

/// Reads the connection of Joomla's `configuration.php`: `$dbtype`, `$host`, `$db`, `$user`.
/// A database type other than MySQL or PostgreSQL gives `None`.
///
/// * `path` - the `configuration.php` file.
fn read_joomla(path: &Path) -> Option<Connection> {
    let text = std::fs::read_to_string(path).ok()?;
    let field = |name: &str| -> Option<String> {
        let pattern = format!(r#"(?:public|var)\s+\${name}\s*=\s*['"]([^'"]*)['"]"#);
        first_match(&text, &pattern)
    };
    let family = match field("dbtype").map(|kind| kind.to_lowercase()).as_deref() {
        None | Some("mysqli" | "mysql" | "pdomysql") => Family::Mysql,
        Some("pgsql" | "postgresql") => Family::Postgresql,
        Some(_) => return None,
    };
    let host_text = field("host")?;
    let (host, port) = split_host(&host_text);
    Some(Connection {
        file: "configuration.php",
        family,
        host,
        port,
        host_found: format!("$host={host_text}"),
        database: field("db").filter(|name| !name.is_empty()),
        database_key: "$db",
        user: field("user").filter(|name| !name.is_empty()),
        user_key: "$user",
    })
}

/// Returns the first capture of a pattern on a line that is not a comment.
///
/// * `text` - the PHP file.
/// * `pattern` - the pattern, with one capture group.
fn first_match(text: &str, pattern: &str) -> Option<String> {
    let regex = Regex::new(pattern).ok()?;
    text.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !(trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with('*'))
        })
        .find_map(|line| regex.captures(line).map(|captures| captures[1].to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_split_into_host_and_port() {
        assert_eq!(split_host("localhost"), ("localhost".to_owned(), None));
        assert_eq!(
            split_host("127.0.0.1:3307"),
            ("127.0.0.1".to_owned(), Some(3307))
        );
        assert_eq!(split_host("[::1]:3308"), ("::1".to_owned(), Some(3308)));
        assert_eq!(split_host("::1"), ("::1".to_owned(), None));
        assert_eq!(
            split_host("localhost:/tmp/mysql.sock"),
            ("localhost".to_owned(), None)
        );
        assert!(is_this_computer("LOCALHOST"));
        assert!(is_this_computer("::1"));
        assert!(!is_this_computer("db.example.com"));
        assert!(!is_this_computer("192.168.1.5"));
    }

    #[test]
    fn commented_lines_are_not_read() {
        let text =
            "// define('DB_HOST', 'db.example.com');\ndefine( 'DB_HOST', 'localhost:3310' );";
        let pattern = r#"define\s*\(\s*['"]DB_HOST['"]\s*,\s*['"]([^'"]*)['"]\s*\)"#;
        assert_eq!(
            first_match(text, pattern),
            Some("localhost:3310".to_owned())
        );
    }
}
