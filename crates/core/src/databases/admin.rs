//! The SQL PenDevo runs as `pendevo_admin` (spec: screens 2.3 to 2.6, "Root password",
//! "`pendevo_admin`"). Every statement is built here from checked names, so no user text
//! reaches the server unquoted. The statements are also shown to the user before they run
//! (the "On save" box in 2.5).

use crate::databases::instance::Engine;
use crate::ports::Port;

/// The internal account PenDevo uses for its own work. Created when an instance is
/// initialized; never shown as editable.
pub const ADMIN_USER: &str = "pendevo_admin";

/// Every user is created for both hosts, so the client works whether it connects as
/// 127.0.0.1 or as localhost.
pub const USER_HOSTS: [&str; 2] = ["127.0.0.1", "localhost"];

/// Default character set and collation for new databases (screen 2.3).
pub const DEFAULT_CHARSET: &str = "utf8mb4";
pub const DEFAULT_COLLATION: &str = "utf8mb4_unicode_ci";

/// A name or password that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidInput(pub String);

/// Which databases a user can use.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Every database, including ones created later.
    All,
    /// Only these databases.
    Databases(Vec<String>),
}

/// Checks a database name: lowercase letters, digits and underscores, at most 64.
///
/// * `name` - the database name.
pub fn validate_database_name(name: &str) -> Result<(), InvalidInput> {
    check_simple_name(name, 64, "database")?;
    if matches!(
        name,
        "mysql" | "sys" | "information_schema" | "performance_schema"
    ) {
        return Err(InvalidInput(format!(
            "{name} is a system database of MySQL."
        )));
    }
    Ok(())
}

/// Checks a user name: lowercase letters, digits and underscores, at most 32.
///
/// * `name` - the user name.
pub fn validate_user_name(name: &str) -> Result<(), InvalidInput> {
    check_simple_name(name, 32, "user")?;
    if name == "root" || name == ADMIN_USER || name.starts_with("mysql") {
        return Err(InvalidInput(format!(
            "{name} is reserved; pick another user name."
        )));
    }
    Ok(())
}

/// Checks a name made of lowercase letters, digits and underscores, as MySQL, PostgreSQL and
/// MongoDB names in PenDevo are.
///
/// * `name` - the name.
/// * `max_length` - the longest name allowed.
/// * `what` - "database" or "user", for the message.
///
/// Returns the reason the name is refused, if it is.
pub(crate) fn check_simple_name(
    name: &str,
    max_length: usize,
    what: &str,
) -> Result<(), InvalidInput> {
    if name.is_empty() || name.len() > max_length {
        return Err(InvalidInput(format!(
            "A {what} name needs 1 to {max_length} characters."
        )));
    }
    let allowed = name.chars().all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
    });
    if !allowed {
        return Err(InvalidInput(format!(
            "Use only lowercase letters, digits and underscores in the {what} name."
        )));
    }
    Ok(())
}

/// Checks a typed password. Backslashes are refused because their meaning in a SQL string
/// depends on the server's `sql_mode`.
///
/// * `password` - the password (may be empty only for root).
pub fn validate_password(password: &str) -> Result<(), InvalidInput> {
    if password.contains('\\') {
        return Err(InvalidInput(
            "The password cannot contain a backslash (\\).".to_owned(),
        ));
    }
    if password.chars().any(char::is_control) {
        return Err(InvalidInput(
            "The password cannot contain control characters.".to_owned(),
        ));
    }
    if password.len() > 128 {
        return Err(InvalidInput(
            "The password is longer than 128 characters.".to_owned(),
        ));
    }
    Ok(())
}

/// Quotes a checked name as a SQL identifier.
fn identifier(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// Quotes text as a SQL string. Callers check passwords with [`validate_password`] first.
pub(crate) fn string_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The database part of a grant. In GRANT, `_` and `%` are wildcards, so `_` in a real
/// name is escaped to match only that database.
fn grant_target(access_database: Option<&str>) -> String {
    match access_database {
        Some(name) => format!("`{}`.*", name.replace('_', "\\_")),
        None => "`%`.*".to_owned(),
    }
}

/// Returns a MySQL account as SQL: `'user'@'host'`.
///
/// * `user` - the user name.
/// * `host` - the host part.
fn account(user: &str, host: &str) -> String {
    format!("{}@{}", string_literal(user), string_literal(host))
}

/// Builds CREATE DATABASE (screen 2.3).
///
/// * `name` - the database name.
/// * `charset` - the character set, such as utf8mb4.
/// * `collation` - the collation, such as utf8mb4_unicode_ci.
///
/// Returns the statement.
pub fn create_database(name: &str, charset: &str, collation: &str) -> Result<String, InvalidInput> {
    validate_database_name(name)?;
    check_simple_name(charset, 32, "character set")?;
    check_simple_name(collation, 64, "collation")?;
    Ok(format!(
        "CREATE DATABASE {} CHARACTER SET {charset} COLLATE {collation};",
        identifier(name)
    ))
}

/// Builds DROP DATABASE. The caller makes the backup first.
///
/// * `name` - the database name.
pub fn drop_database(name: &str) -> Result<String, InvalidInput> {
    validate_database_name(name)?;
    Ok(format!("DROP DATABASE {};", identifier(name)))
}

/// Builds the statement that limits how long the next statements of the session wait for a
/// table lock. A DROP DATABASE then fails with "Lock wait timeout exceeded" while a client
/// (a running project) holds a lock on one of its tables, instead of waiting for it.
///
/// * `seconds` - the longest wait.
///
/// Returns the statement.
pub fn limit_lock_wait(seconds: u32) -> String {
    format!("SET SESSION lock_wait_timeout = {seconds};")
}

/// Builds the statements that empty a database before an import ("drop all its tables"):
/// the database is dropped and created again with the same defaults, which also removes its
/// views, routines and events. Grants on it are kept, as MySQL stores them by name.
///
/// * `name` - the database name.
/// * `charset` - its character set.
/// * `collation` - its collation.
///
/// Returns the statements in order.
pub fn recreate_database(
    name: &str,
    charset: &str,
    collation: &str,
) -> Result<Vec<String>, InvalidInput> {
    Ok(vec![
        drop_database(name)?,
        create_database(name, charset, collation)?,
    ])
}

/// Builds the statements that create a user and grant its access (screen 2.4).
///
/// * `user` - the user name.
/// * `password` - its password.
/// * `access` - the databases it may use.
///
/// Returns the statements in order.
pub fn create_user(
    user: &str,
    password: &str,
    access: &Access,
) -> Result<Vec<String>, InvalidInput> {
    validate_user_name(user)?;
    validate_password(password)?;
    if password.is_empty() {
        return Err(InvalidInput("A user needs a password.".to_owned()));
    }
    let mut statements = Vec::new();
    for host in USER_HOSTS {
        statements.push(format!(
            "CREATE USER {} IDENTIFIED BY {};",
            account(user, host),
            string_literal(password)
        ));
    }
    statements.extend(grant(user, access)?);
    Ok(statements)
}

/// Builds GRANT ALL PRIVILEGES for each database in the access list.
fn grant(user: &str, access: &Access) -> Result<Vec<String>, InvalidInput> {
    let mut statements = Vec::new();
    let targets = targets_of(access)?;
    for target in targets {
        for host in USER_HOSTS {
            statements.push(format!(
                "GRANT ALL PRIVILEGES ON {target} TO {};",
                account(user, host)
            ));
        }
    }
    Ok(statements)
}

/// Returns the GRANT targets of an access: `*.*` for all databases, or one per database.
///
/// * `access` - the access.
///
/// Returns the targets, or why a database name is refused.
fn targets_of(access: &Access) -> Result<Vec<String>, InvalidInput> {
    match access {
        Access::All => Ok(vec![grant_target(None)]),
        Access::Databases(names) => {
            let mut targets = Vec::new();
            for name in names {
                validate_database_name(name)?;
                targets.push(grant_target(Some(name)));
            }
            Ok(targets)
        }
    }
}

/// Builds the GRANT and REVOKE statements that change a user's access from `old` to `new`
/// (screen 2.5, "On save"). Open connections keep their old rights until they reconnect.
///
/// * `user` - the user name.
/// * `old` - the current access.
/// * `new` - the wanted access.
///
/// Returns the statements; empty when nothing changes.
pub fn change_access(user: &str, old: &Access, new: &Access) -> Result<Vec<String>, InvalidInput> {
    validate_user_name(user)?;
    let old_targets = targets_of(old)?;
    let new_targets = targets_of(new)?;
    let mut statements = Vec::new();
    for target in &old_targets {
        if !new_targets.contains(target) {
            for host in USER_HOSTS {
                statements.push(format!(
                    "REVOKE ALL PRIVILEGES ON {target} FROM {};",
                    account(user, host)
                ));
            }
        }
    }
    for target in &new_targets {
        if !old_targets.contains(target) {
            for host in USER_HOSTS {
                statements.push(format!(
                    "GRANT ALL PRIVILEGES ON {target} TO {};",
                    account(user, host)
                ));
            }
        }
    }
    Ok(statements)
}

/// Builds the statements that set a user's password (screen 2.6).
///
/// * `user` - the user name.
/// * `password` - the new password.
pub fn reset_password(user: &str, password: &str) -> Result<Vec<String>, InvalidInput> {
    validate_user_name(user)?;
    validate_password(password)?;
    if password.is_empty() {
        return Err(InvalidInput("A user needs a password.".to_owned()));
    }
    let mut statements = Vec::new();
    for host in USER_HOSTS {
        statements.push(format!(
            "ALTER USER {} IDENTIFIED BY {};",
            account(user, host),
            string_literal(password)
        ));
    }
    Ok(statements)
}

/// Builds DROP USER for both hosts.
///
/// * `user` - the user name.
pub fn delete_user(user: &str) -> Result<String, InvalidInput> {
    validate_user_name(user)?;
    let mut accounts = Vec::new();
    for host in USER_HOSTS {
        accounts.push(account(user, host));
    }
    Ok(format!("DROP USER IF EXISTS {};", accounts.join(", ")))
}

/// Builds the statement that sets root's password. An empty password is allowed for root,
/// as after `--initialize-insecure`.
///
/// * `password` - the new root password.
pub fn set_root_password(password: &str) -> Result<String, InvalidInput> {
    validate_password(password)?;
    Ok(format!(
        "ALTER USER 'root'@'localhost' IDENTIFIED BY {};",
        string_literal(password)
    ))
}

/// The statements that make sure `pendevo_admin` exists with the stored password and every
/// privilege. Used in the `--init-file` of the first start and of a root recovery.
fn admin_statements(admin_password: &str) -> Result<Vec<String>, InvalidInput> {
    validate_password(admin_password)?;
    if admin_password.is_empty() {
        return Err(InvalidInput("pendevo_admin needs a password.".to_owned()));
    }
    let mut statements = Vec::new();
    for host in USER_HOSTS {
        let user = account(ADMIN_USER, host);
        let password = string_literal(admin_password);
        statements.push(format!(
            "CREATE USER IF NOT EXISTS {user} IDENTIFIED BY {password};"
        ));
        statements.push(format!("ALTER USER {user} IDENTIFIED BY {password};"));
        statements.push(format!(
            "GRANT ALL PRIVILEGES ON *.* TO {user} WITH GRANT OPTION;"
        ));
    }
    Ok(statements)
}

/// Statements that bring a new MariaDB data folder to the state of a new MySQL one.
/// `mariadb-install-db` also creates passwordless root accounts for 127.0.0.1, ::1 and the
/// computer's name, and a `test` database; only `root@localhost` is kept, so that root's
/// password in PenDevo covers every way root can sign in.
const MARIADB_FIRST_START: &str = "DROP USER IF EXISTS 'root'@'127.0.0.1', 'root'@'::1';
SET @pendevo_drop_root = CONCAT('DROP USER IF EXISTS ''root''@''', REPLACE(@@hostname, '''', ''), '''');
PREPARE pendevo_drop_root FROM @pendevo_drop_root;
EXECUTE pendevo_drop_root;
DEALLOCATE PREPARE pendevo_drop_root;
DROP DATABASE IF EXISTS test;
";

/// The `--init-file` for the first start after the data folder was created: creates
/// `pendevo_admin`, and on MariaDB removes the extra root accounts and the `test` database.
///
/// * `admin_password` - the generated password of `pendevo_admin`.
/// * `engine` - MySQL or MariaDB.
///
/// Returns the file content.
pub fn first_start_init_file(admin_password: &str, engine: Engine) -> Result<String, InvalidInput> {
    let mut text = String::from("-- Written by PenDevo for one start, then deleted.\n");
    for statement in admin_statements(admin_password)? {
        text.push_str(&statement);
        text.push('\n');
    }
    if engine == Engine::Mariadb {
        text.push_str(MARIADB_FIRST_START);
    }
    Ok(text)
}

/// The one-time `--init-file` that resets a forgotten root password to empty (spec: "Root
/// password"). It also restores `pendevo_admin`, in case it was changed by hand.
///
/// * `admin_password` - the stored password of `pendevo_admin`.
///
/// Returns the file content.
pub fn root_recovery_init_file(admin_password: &str) -> Result<String, InvalidInput> {
    let mut text = String::from("-- Written by PenDevo for one start, then deleted.\n");
    for statement in admin_statements(admin_password)? {
        text.push_str(&statement);
        text.push('\n');
    }
    text.push_str(&set_root_password("")?);
    text.push('\n');
    Ok(text)
}

/// Connection details for one database, for Copy URL and Copy .env (screen 2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection<'a> {
    pub port: Port,
    pub user: &'a str,
    pub password: &'a str,
    pub database: &'a str,
}

impl Connection<'_> {
    /// Returns `mysql://user:password@127.0.0.1:port/database`, with the password and user
    /// percent-encoded.
    pub fn url(&self) -> String {
        format!(
            "mysql://{}:{}@127.0.0.1:{}/{}",
            percent_encode(self.user),
            percent_encode(self.password),
            self.port,
            self.database
        )
    }

    /// Returns the `.env` lines: DB_HOST, DB_PORT, DB_USER, DB_PASSWORD, DB_NAME and
    /// DATABASE_URL.
    pub fn env_lines(&self) -> String {
        format!(
            "DB_HOST=127.0.0.1\nDB_PORT={}\nDB_USER={}\nDB_PASSWORD={}\nDB_NAME={}\nDATABASE_URL={}\n",
            self.port,
            self.user,
            env_value(self.password),
            self.database,
            self.url()
        )
    }
}

/// Quotes a `.env` value when it has characters that dotenv parsers treat specially.
fn env_value(value: &str) -> String {
    let plain = value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'));
    if plain {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "\\'"))
    }
}

/// Percent-encodes everything except unreserved URL characters.
fn percent_encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        assert!(validate_database_name("shop_db").is_ok());
        for bad in ["", "Shop", "shop-db", "a;drop", "mysql", "x`y"] {
            assert!(validate_database_name(bad).is_err(), "{bad:?}");
        }
        for bad in ["root", "pendevo_admin", "mysql.sys", "a b", &"u".repeat(33)] {
            assert!(validate_user_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_password("it's fine").is_ok());
        assert!(validate_password("back\\slash").is_err());
    }

    #[test]
    fn create_database_statement() {
        assert_eq!(
            create_database("shop", DEFAULT_CHARSET, DEFAULT_COLLATION).unwrap(),
            "CREATE DATABASE `shop` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;"
        );
        assert!(create_database("shop", "utf8mb4; DROP", DEFAULT_COLLATION).is_err());
        assert_eq!(drop_database("shop").unwrap(), "DROP DATABASE `shop`;");
    }

    #[test]
    fn create_user_grants_both_hosts_and_escapes_underscores() {
        let statements = create_user(
            "shop",
            "it's",
            &Access::Databases(vec!["shop_db".to_owned()]),
        )
        .unwrap();
        assert_eq!(
            statements,
            vec![
                "CREATE USER 'shop'@'127.0.0.1' IDENTIFIED BY 'it''s';",
                "CREATE USER 'shop'@'localhost' IDENTIFIED BY 'it''s';",
                "GRANT ALL PRIVILEGES ON `shop\\_db`.* TO 'shop'@'127.0.0.1';",
                "GRANT ALL PRIVILEGES ON `shop\\_db`.* TO 'shop'@'localhost';",
            ]
        );
        let all = create_user("dev", "pw", &Access::All).unwrap();
        assert_eq!(
            all[2],
            "GRANT ALL PRIVILEGES ON `%`.* TO 'dev'@'127.0.0.1';"
        );
        assert!(create_user("dev", "", &Access::All).is_err());
    }

    #[test]
    fn change_access_revokes_and_grants_only_the_difference() {
        let old = Access::Databases(vec!["a".to_owned(), "b".to_owned()]);
        let new = Access::Databases(vec!["b".to_owned(), "c".to_owned()]);
        let statements = change_access("dev", &old, &new).unwrap();
        assert_eq!(
            statements,
            vec![
                "REVOKE ALL PRIVILEGES ON `a`.* FROM 'dev'@'127.0.0.1';",
                "REVOKE ALL PRIVILEGES ON `a`.* FROM 'dev'@'localhost';",
                "GRANT ALL PRIVILEGES ON `c`.* TO 'dev'@'127.0.0.1';",
                "GRANT ALL PRIVILEGES ON `c`.* TO 'dev'@'localhost';",
            ]
        );
        assert!(change_access("dev", &new, &new).unwrap().is_empty());
        let to_all = change_access("dev", &new, &Access::All).unwrap();
        assert_eq!(to_all.len(), 6);
        assert!(to_all[4].contains("`%`.*"));
    }

    #[test]
    fn passwords_and_users() {
        assert_eq!(
            reset_password("dev", "x").unwrap()[1],
            "ALTER USER 'dev'@'localhost' IDENTIFIED BY 'x';"
        );
        assert_eq!(
            delete_user("dev").unwrap(),
            "DROP USER IF EXISTS 'dev'@'127.0.0.1', 'dev'@'localhost';"
        );
        assert_eq!(
            set_root_password("").unwrap(),
            "ALTER USER 'root'@'localhost' IDENTIFIED BY '';"
        );
    }

    #[test]
    fn init_files_create_the_admin_and_recover_root() {
        let first = first_start_init_file("Abc123", Engine::Mysql).unwrap();
        assert!(first.contains(
            "CREATE USER IF NOT EXISTS 'pendevo_admin'@'127.0.0.1' IDENTIFIED BY 'Abc123';"
        ));
        assert!(first.contains(
            "GRANT ALL PRIVILEGES ON *.* TO 'pendevo_admin'@'localhost' WITH GRANT OPTION;"
        ));
        assert!(!first.contains("root"));
        let recovery = root_recovery_init_file("Abc123").unwrap();
        assert!(recovery.ends_with("ALTER USER 'root'@'localhost' IDENTIFIED BY '';\n"));
        assert!(!recovery.contains("DROP DATABASE"));
        assert!(first_start_init_file("", Engine::Mysql).is_err());
    }

    #[test]
    fn mariadb_keeps_only_root_at_localhost_on_its_first_start() {
        let first = first_start_init_file("Abc123", Engine::Mariadb).unwrap();
        assert!(first.contains("'pendevo_admin'@'localhost'"));
        assert!(first.contains("DROP USER IF EXISTS 'root'@'127.0.0.1', 'root'@'::1';"));
        assert!(first.contains("@@hostname"));
        assert!(first.ends_with("DROP DATABASE IF EXISTS test;\n"));
        assert!(!first.contains("'root'@'localhost'"));
    }

    #[test]
    fn copy_url_and_env() {
        let connection = Connection {
            port: Port(3307),
            user: "shop",
            password: "p@ss word",
            database: "shop_db",
        };
        assert_eq!(
            connection.url(),
            "mysql://shop:p%40ss%20word@127.0.0.1:3307/shop_db"
        );
        assert_eq!(
            connection.env_lines(),
            "DB_HOST=127.0.0.1\nDB_PORT=3307\nDB_USER=shop\nDB_PASSWORD='p@ss word'\nDB_NAME=shop_db\nDATABASE_URL=mysql://shop:p%40ss%20word@127.0.0.1:3307/shop_db\n"
        );
    }
}
