//! The SQL PenDevo runs on a PostgreSQL instance as the superuser `postgres` (milestone 13).
//! Every statement is built here from checked names, so no user text reaches the server
//! unquoted. The statements run through `psql`, so a list may hold `\connect` lines: the
//! statements after one run in that database.
//!
//! Access works like on MySQL, mapped to PostgreSQL:
//! - "All databases" makes the user a superuser, the only role that can create tables in
//!   every database, including ones created later.
//! - "These databases" gives `ALL` on each database, on its `public` schema and on the
//!   tables and sequences already in it. Tables a user creates belong to that user.

use crate::databases::admin::{
    Access, InvalidInput, check_simple_name, string_literal, validate_password,
};

/// The superuser PenDevo signs in as. It needs no password from 127.0.0.1 and ::1.
pub const SUPERUSER: &str = "postgres";

/// The database `psql` connects to first.
pub const MAINTENANCE_DATABASE: &str = "postgres";

/// Checks a database name: lowercase letters, digits and underscores, at most 63.
///
/// * `name` - the database name.
pub fn validate_database_name(name: &str) -> Result<(), InvalidInput> {
    check_simple_name(name, 63, "database")?;
    if matches!(name, "postgres" | "template0" | "template1") {
        return Err(InvalidInput(format!(
            "{name} is a system database of PostgreSQL."
        )));
    }
    Ok(())
}

/// Checks a user name: lowercase letters, digits and underscores, at most 63. The names
/// PostgreSQL keeps for itself (`postgres`, `pg_…`, `public`) are refused.
///
/// * `name` - the user name.
pub fn validate_user_name(name: &str) -> Result<(), InvalidInput> {
    check_simple_name(name, 63, "user")?;
    if name == SUPERUSER
        || name == "public"
        || name.starts_with("pg_")
        || name.starts_with(IMPORT_ROLE_PREFIX)
    {
        return Err(InvalidInput(format!(
            "{name} is reserved; pick another user name."
        )));
    }
    Ok(())
}

/// Quotes a checked name as a SQL identifier.
fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// How long a statement that needs a lock waits for a running project to let go of it, like
/// the MySQL drop.
pub const LOCK_WAIT_SECONDS: u32 = 30;

/// The part of PostgreSQL's error when a statement gave up waiting for a lock.
pub const LOCK_TIMEOUT_ERROR: &str = "canceling statement due to lock timeout";

/// Limits how long the statements of this connection wait for locks to
/// [`LOCK_WAIT_SECONDS`]; it lasts until the next `\connect`.
fn limit_lock_wait() -> String {
    format!("SET lock_timeout = '{LOCK_WAIT_SECONDS}s';")
}

/// The `psql` line that switches to another database.
fn connect(database: &str) -> String {
    format!("\\connect {}", identifier(database))
}

/// Builds CREATE DATABASE. The database uses the instance's UTF8 encoding and C locale.
///
/// * `name` - the database name.
///
/// Returns the statement.
pub fn create_database(name: &str) -> Result<String, InvalidInput> {
    validate_database_name(name)?;
    Ok(format!("CREATE DATABASE {};", identifier(name)))
}

/// Builds DROP DATABASE. Open connections to it are closed first. The caller makes the
/// backup first.
///
/// * `name` - the database name.
pub fn drop_database(name: &str) -> Result<String, InvalidInput> {
    validate_database_name(name)?;
    Ok(format!(
        "DROP DATABASE IF EXISTS {} WITH (FORCE);",
        identifier(name)
    ))
}

/// Builds the statements that empty a database before an import: the database is dropped
/// and created again. PostgreSQL keeps grants with the database itself, so the users that
/// had access to it get it back.
///
/// * `name` - the database name.
/// * `users` - the users whose access lists this database by name.
///
/// Returns the statements in order.
pub fn recreate_database(name: &str, users: &[&str]) -> Result<Vec<String>, InvalidInput> {
    let mut statements = vec![drop_database(name)?, create_database(name)?];
    for user in users {
        statements.extend(grant_database(user, name)?);
    }
    if !users.is_empty() {
        statements.push(connect(MAINTENANCE_DATABASE));
    }
    Ok(statements)
}

/// Builds the statements that create a user and give its access.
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
    let mut statements = vec![format!(
        "CREATE ROLE {} LOGIN PASSWORD {};",
        identifier(user),
        string_literal(password)
    )];
    statements.extend(change_access(user, &Access::Databases(Vec::new()), access)?);
    Ok(statements)
}

/// The statements that give a user everything in one database.
fn grant_database(user: &str, database: &str) -> Result<Vec<String>, InvalidInput> {
    validate_database_name(database)?;
    let role = identifier(user);
    Ok(vec![
        format!("GRANT ALL ON DATABASE {} TO {role};", identifier(database)),
        connect(database),
        format!("GRANT ALL ON SCHEMA public TO {role};"),
        format!("GRANT ALL ON ALL TABLES IN SCHEMA public TO {role};"),
        format!("GRANT ALL ON ALL SEQUENCES IN SCHEMA public TO {role};"),
    ])
}

/// The statements that take back what [`grant_database`] gave.
fn revoke_database(user: &str, database: &str) -> Result<Vec<String>, InvalidInput> {
    validate_database_name(database)?;
    let role = identifier(user);
    Ok(vec![
        format!(
            "REVOKE ALL ON DATABASE {} FROM {role};",
            identifier(database)
        ),
        connect(database),
        format!("REVOKE ALL ON ALL SEQUENCES IN SCHEMA public FROM {role};"),
        format!("REVOKE ALL ON ALL TABLES IN SCHEMA public FROM {role};"),
        format!("REVOKE ALL ON SCHEMA public FROM {role};"),
    ])
}

/// Builds the statements that change a user's access from `old` to `new` (screen 2.5,
/// "On save"). Open connections keep their old rights until they reconnect.
///
/// * `user` - the user name.
/// * `old` - the current access.
/// * `new` - the wanted access.
///
/// Returns the statements; empty when nothing changes.
pub fn change_access(user: &str, old: &Access, new: &Access) -> Result<Vec<String>, InvalidInput> {
    validate_user_name(user)?;
    let role = identifier(user);
    let mut statements = Vec::new();
    match (old, new) {
        (Access::All, Access::All) => {}
        (Access::All, Access::Databases(names)) => {
            statements.push(format!("ALTER ROLE {role} NOSUPERUSER;"));
            for name in names {
                statements.extend(grant_database(user, name)?);
            }
        }
        (Access::Databases(names), Access::All) => {
            for name in names {
                statements.extend(revoke_database(user, name)?);
            }
            statements.push(format!("ALTER ROLE {role} SUPERUSER;"));
        }
        (Access::Databases(old_names), Access::Databases(new_names)) => {
            for name in old_names {
                if !new_names.contains(name) {
                    statements.extend(revoke_database(user, name)?);
                }
            }
            for name in new_names {
                if !old_names.contains(name) {
                    statements.extend(grant_database(user, name)?);
                }
            }
        }
    }
    let switches_database = statements
        .iter()
        .any(|statement| statement.starts_with('\\'));
    if switches_database {
        statements.push(connect(MAINTENANCE_DATABASE));
    }
    Ok(statements)
}

/// Builds the statement that sets a user's password. The server stores it as
/// `scram-sha-256`.
///
/// * `user` - the user name.
/// * `password` - the new password.
pub fn reset_password(user: &str, password: &str) -> Result<Vec<String>, InvalidInput> {
    validate_user_name(user)?;
    validate_password(password)?;
    if password.is_empty() {
        return Err(InvalidInput("A user needs a password.".to_owned()));
    }
    Ok(vec![format!(
        "ALTER ROLE {} PASSWORD {};",
        identifier(user),
        string_literal(password)
    )])
}

/// Builds the steps that delete a user. What it owns in each database is handed to
/// `postgres` first and its grants are removed, because PostgreSQL refuses to drop a role
/// that still owns or may use something. Each step is one `psql` run in one transaction, so a
/// step that fails changes nothing in its database. A running project that holds a lock on
/// one of its tables would make REASSIGN OWNED wait, so each step waits at most
/// [`LOCK_WAIT_SECONDS`] for locks.
///
/// * `user` - the user name.
/// * `databases` - every database of the instance.
///
/// Returns one step per database, in the order given, then the last step, which drops the
/// role.
pub fn delete_user(user: &str, databases: &[String]) -> Result<Vec<Vec<String>>, InvalidInput> {
    validate_user_name(user)?;
    let role = identifier(user);
    let hand_over = |database: &str| {
        vec![
            connect(database),
            limit_lock_wait(),
            "BEGIN;".to_owned(),
            format!("REASSIGN OWNED BY {role} TO {};", identifier(SUPERUSER)),
            format!("DROP OWNED BY {role};"),
        ]
    };
    let mut steps = Vec::new();
    for database in databases {
        validate_database_name(database)?;
        let mut step = hand_over(database);
        step.push("COMMIT;".to_owned());
        steps.push(step);
    }
    let mut last = hand_over(MAINTENANCE_DATABASE);
    last.push(format!("DROP ROLE IF EXISTS {role};"));
    last.push("COMMIT;".to_owned());
    steps.push(last);
    Ok(steps)
}

/// Names of the temporary roles an import signs in as start with this. A user cannot take
/// such a name; leftovers are dropped at the next start of the instance.
pub const IMPORT_ROLE_PREFIX: &str = "pendevo_import_";

/// Checks the name of an import's temporary role.
///
/// * `role` - the role name.
fn check_import_role(role: &str) -> Result<(), InvalidInput> {
    check_simple_name(role, 63, "user")?;
    if !role.starts_with(IMPORT_ROLE_PREFIX) {
        return Err(InvalidInput(format!(
            "{role} is not a temporary import role."
        )));
    }
    Ok(())
}

/// Returns whether a `psql` can lock its own backslash commands with `\restrict`, which an
/// import needs (added in 13.22, 14.19, 15.14, 16.10, 17.6 and 18).
///
/// * `version` - the build's version, such as "17.12".
pub fn psql_can_restrict(version: &str) -> bool {
    let mut parts = version.split(['.', '-']);
    let number = |part: Option<&str>| part.and_then(|text| text.trim().parse::<u32>().ok());
    let Some(major) = number(parts.next()) else {
        return false;
    };
    let minor = number(parts.next()).unwrap_or(0);
    match major {
        18.. => true,
        17 => minor >= 6,
        16 => minor >= 10,
        15 => minor >= 14,
        14 => minor >= 19,
        13 => minor >= 22,
        _ => false,
    }
}

/// Builds the statements that make the temporary role an import signs in as: no superuser,
/// rights on the target database only. When the database has its own user, the role is
/// made a member of that user, and the import runs `SET ROLE` to it so the user owns the
/// tables; otherwise the role gets every right on the database, its schemas and what is in
/// them.
///
/// * `role` - the role's name, starting with [`IMPORT_ROLE_PREFIX`].
/// * `password` - its random password.
/// * `database` - the target database.
/// * `owner` - the database's own user, or `None` for `postgres`.
///
/// Returns the statements in order; they may `\connect` to the database.
pub fn create_import_role(
    role: &str,
    password: &str,
    database: &str,
    owner: Option<&str>,
) -> Result<Vec<String>, InvalidInput> {
    check_import_role(role)?;
    validate_password(password)?;
    validate_database_name(database)?;
    let quoted = identifier(role);
    let mut statements = vec![format!(
        "CREATE ROLE {quoted} LOGIN PASSWORD {} NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;",
        string_literal(password)
    )];
    match owner {
        Some(owner) => {
            validate_user_name(owner)?;
            statements.push(format!("GRANT {} TO {quoted};", identifier(owner)));
        }
        None => {
            statements.push(format!(
                "GRANT ALL ON DATABASE {} TO {quoted};",
                identifier(database)
            ));
            statements.push(connect(database));
            statements.push(format!(
                "DO $pendevo$ DECLARE schema_name text; BEGIN \
                 FOR schema_name IN SELECT nspname FROM pg_namespace \
                 WHERE nspname NOT LIKE 'pg\\_%' AND nspname <> 'information_schema' LOOP \
                 EXECUTE format('GRANT ALL ON SCHEMA %I TO %I', schema_name, {role_text}); \
                 EXECUTE format('GRANT ALL ON ALL TABLES IN SCHEMA %I TO %I', schema_name, {role_text}); \
                 EXECUTE format('GRANT ALL ON ALL SEQUENCES IN SCHEMA %I TO %I', schema_name, {role_text}); \
                 END LOOP; END $pendevo$;",
                role_text = string_literal(role)
            ));
        }
    }
    Ok(statements)
}

/// Builds the statements that drop an import's temporary role: what it made in the target
/// database goes to `new_owner` and its grants are removed first, because PostgreSQL refuses
/// to drop a role that still owns or may use something.
///
/// * `role` - the temporary role.
/// * `database` - the target database.
/// * `new_owner` - the database's own user, or `None` for `postgres`.
///
/// Returns the statements in order.
pub fn drop_import_role(
    role: &str,
    database: &str,
    new_owner: Option<&str>,
) -> Result<Vec<String>, InvalidInput> {
    check_import_role(role)?;
    validate_database_name(database)?;
    let new_owner = match new_owner {
        Some(owner) => {
            validate_user_name(owner)?;
            identifier(owner)
        }
        None => identifier(SUPERUSER),
    };
    let quoted = identifier(role);
    Ok(vec![
        connect(database),
        limit_lock_wait(),
        format!("REASSIGN OWNED BY {quoted} TO {new_owner};"),
        format!("DROP OWNED BY {quoted};"),
        connect(MAINTENANCE_DATABASE),
        format!("DROP ROLE IF EXISTS {quoted};"),
    ])
}

/// The query that lists the temporary import roles left on an instance.
pub const LEFTOVER_IMPORT_ROLES_SQL: &str =
    "SELECT rolname FROM pg_roles WHERE rolname LIKE 'pendevo\\_import\\_%' ORDER BY rolname;";

/// Builds the statements that drop temporary import roles left by an import that never
/// ended (PenDevo was closed or the computer stopped). What they own in each database goes
/// to `postgres`.
///
/// * `roles` - the leftover roles.
/// * `databases` - every database of the instance except `postgres`.
///
/// Returns the statements in order; empty when there is no role.
pub fn drop_leftover_import_roles(
    roles: &[String],
    databases: &[String],
) -> Result<Vec<String>, InvalidInput> {
    if roles.is_empty() {
        return Ok(Vec::new());
    }
    let mut quoted = Vec::new();
    for role in roles {
        check_import_role(role)?;
        quoted.push(identifier(role));
    }
    let mut every_database = Vec::new();
    for database in databases {
        validate_database_name(database)?;
        every_database.push(database.as_str());
    }
    every_database.push(MAINTENANCE_DATABASE);
    let mut statements = Vec::new();
    for database in every_database {
        statements.push(connect(database));
        statements.push(limit_lock_wait());
        for role in &quoted {
            statements.push(format!(
                "REASSIGN OWNED BY {role} TO {};",
                identifier(SUPERUSER)
            ));
            statements.push(format!("DROP OWNED BY {role};"));
        }
    }
    for role in &quoted {
        statements.push(format!("DROP ROLE IF EXISTS {role};"));
    }
    Ok(statements)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deleting a user runs one step per database and one for the role, each in its own
    /// transaction and waiting at most 30 s for locks.
    #[test]
    fn deleting_a_user_runs_one_transaction_per_database() {
        let steps = delete_user("shop", &["shop_db".to_owned(), "blog_db".to_owned()]).unwrap();
        assert_eq!(steps.len(), 3, "{steps:?}");
        assert_eq!(steps[0][0], "\\connect \"shop_db\"");
        assert_eq!(steps[1][0], "\\connect \"blog_db\"");
        assert_eq!(steps[2][0], "\\connect \"postgres\"");
        for step in &steps {
            assert_eq!(step[1], "SET lock_timeout = '30s';");
            assert_eq!(step[2], "BEGIN;");
            assert_eq!(step.last().map(String::as_str), Some("COMMIT;"));
        }
        assert!(steps[2].contains(&"DROP ROLE IF EXISTS \"shop\";".to_owned()));
        assert!(
            steps[..2]
                .iter()
                .flatten()
                .all(|line| !line.starts_with("DROP ROLE"))
        );
    }

    #[test]
    fn names_are_checked() {
        assert!(validate_database_name("shop_db").is_ok());
        for bad in [
            "",
            "Shop",
            "shop-db",
            "postgres",
            "template1",
            "a\"b",
            &"d".repeat(64),
        ] {
            assert!(validate_database_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_user_name("shop").is_ok());
        for bad in ["postgres", "pg_monitor", "public", "Shop", "a b"] {
            assert!(validate_user_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn databases_are_created_and_dropped_with_quoted_names() {
        assert_eq!(
            create_database("shop").unwrap(),
            "CREATE DATABASE \"shop\";"
        );
        assert_eq!(
            drop_database("shop").unwrap(),
            "DROP DATABASE IF EXISTS \"shop\" WITH (FORCE);"
        );
        assert!(create_database("shop; DROP").is_err());
    }

    #[test]
    fn a_user_for_one_database_gets_the_database_and_its_public_schema() {
        let statements = create_user(
            "shop",
            "it's",
            &Access::Databases(vec!["shop_db".to_owned()]),
        )
        .unwrap();
        assert_eq!(
            statements,
            vec![
                "CREATE ROLE \"shop\" LOGIN PASSWORD 'it''s';",
                "GRANT ALL ON DATABASE \"shop_db\" TO \"shop\";",
                "\\connect \"shop_db\"",
                "GRANT ALL ON SCHEMA public TO \"shop\";",
                "GRANT ALL ON ALL TABLES IN SCHEMA public TO \"shop\";",
                "GRANT ALL ON ALL SEQUENCES IN SCHEMA public TO \"shop\";",
                "\\connect \"postgres\"",
            ]
        );
        assert!(create_user("shop", "", &Access::All).is_err());
        assert!(create_user("shop", "back\\slash", &Access::All).is_err());
    }

    #[test]
    fn a_user_for_all_databases_is_a_superuser() {
        assert_eq!(
            create_user("dev", "pw", &Access::All).unwrap(),
            vec![
                "CREATE ROLE \"dev\" LOGIN PASSWORD 'pw';",
                "ALTER ROLE \"dev\" SUPERUSER;",
            ]
        );
        let back = change_access(
            "dev",
            &Access::All,
            &Access::Databases(vec!["a".to_owned()]),
        )
        .unwrap();
        assert_eq!(back[0], "ALTER ROLE \"dev\" NOSUPERUSER;");
        assert_eq!(back[1], "GRANT ALL ON DATABASE \"a\" TO \"dev\";");
        assert!(
            change_access("dev", &Access::All, &Access::All)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn change_access_revokes_and_grants_only_the_difference() {
        let old = Access::Databases(vec!["a".to_owned(), "b".to_owned()]);
        let new = Access::Databases(vec!["b".to_owned(), "c".to_owned()]);
        let statements = change_access("dev", &old, &new).unwrap();
        assert_eq!(statements[0], "REVOKE ALL ON DATABASE \"a\" FROM \"dev\";");
        assert_eq!(statements[1], "\\connect \"a\"");
        assert_eq!(statements[5], "GRANT ALL ON DATABASE \"c\" TO \"dev\";");
        assert_eq!(statements.last().unwrap(), "\\connect \"postgres\"");
        assert!(
            statements
                .iter()
                .all(|statement| !statement.contains("\"b\""))
        );
        assert!(change_access("dev", &new, &new).unwrap().is_empty());
    }

    #[test]
    fn recreating_a_database_gives_its_users_their_access_back() {
        let statements = recreate_database("shop", &["shop_user"]).unwrap();
        assert_eq!(
            statements[0],
            "DROP DATABASE IF EXISTS \"shop\" WITH (FORCE);"
        );
        assert_eq!(statements[1], "CREATE DATABASE \"shop\";");
        assert_eq!(
            statements[2],
            "GRANT ALL ON DATABASE \"shop\" TO \"shop_user\";"
        );
        assert_eq!(statements.last().unwrap(), "\\connect \"postgres\"");
        assert_eq!(recreate_database("shop", &[]).unwrap().len(), 2);
    }

    #[test]
    fn only_a_psql_with_restrict_can_import() {
        for version in [
            "13.22", "14.19", "14.25", "15.14", "16.10", "17.6", "18.0", "19.0",
        ] {
            assert!(psql_can_restrict(version), "{version}");
        }
        for version in ["12.22", "13.21", "14.18", "15.13", "16.9", "17.5", "", "x"] {
            assert!(!psql_can_restrict(version), "{version}");
        }
    }

    #[test]
    fn import_role_names_are_reserved() {
        assert!(validate_user_name("pendevo_import_abc").is_err());
        assert!(create_import_role("shop_user", "pw", "shop", None).is_err());
        assert!(drop_import_role("postgres", "shop", None).is_err());
    }

    /// The temporary role of an import into a database with its own user is a member of that
    /// user and nothing more; into one owned by `postgres` it gets the database only.
    #[test]
    fn an_import_role_gets_the_target_database_only() {
        let as_owner =
            create_import_role("pendevo_import_ab12", "pw", "shop", Some("shop_user")).unwrap();
        assert_eq!(
            as_owner,
            vec![
                "CREATE ROLE \"pendevo_import_ab12\" LOGIN PASSWORD 'pw' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;",
                "GRANT \"shop_user\" TO \"pendevo_import_ab12\";",
            ]
        );
        let alone = create_import_role("pendevo_import_ab12", "pw", "shop", None).unwrap();
        assert_eq!(
            alone[1],
            "GRANT ALL ON DATABASE \"shop\" TO \"pendevo_import_ab12\";"
        );
        assert_eq!(alone[2], "\\connect \"shop\"");
        assert!(alone[3].starts_with("DO $pendevo$"));
        assert!(alone[3].contains("'pendevo_import_ab12'"));
        assert_eq!(
            drop_import_role("pendevo_import_ab12", "shop", Some("shop_user")).unwrap(),
            vec![
                "\\connect \"shop\"",
                "SET lock_timeout = '30s';",
                "REASSIGN OWNED BY \"pendevo_import_ab12\" TO \"shop_user\";",
                "DROP OWNED BY \"pendevo_import_ab12\";",
                "\\connect \"postgres\"",
                "DROP ROLE IF EXISTS \"pendevo_import_ab12\";",
            ]
        );
        assert!(
            drop_import_role("pendevo_import_ab12", "shop", None).unwrap()[2]
                .ends_with("TO \"postgres\";")
        );
    }

    #[test]
    fn leftover_import_roles_are_dropped_from_every_database() {
        assert!(
            drop_leftover_import_roles(&[], &["shop".to_owned()])
                .unwrap()
                .is_empty()
        );
        let statements =
            drop_leftover_import_roles(&["pendevo_import_x1".to_owned()], &["shop".to_owned()])
                .unwrap();
        assert_eq!(statements[0], "\\connect \"shop\"");
        assert_eq!(statements[4], "\\connect \"postgres\"");
        assert_eq!(
            statements.last().unwrap(),
            "DROP ROLE IF EXISTS \"pendevo_import_x1\";"
        );
        assert!(drop_leftover_import_roles(&["shop_user".to_owned()], &[]).is_err());
    }

    #[test]
    fn passwords_and_deleting_users() {
        assert_eq!(
            reset_password("dev", "x").unwrap(),
            vec!["ALTER ROLE \"dev\" PASSWORD 'x';"]
        );
        let steps = delete_user("dev", &["shop".to_owned()]).unwrap();
        assert_eq!(
            steps,
            vec![
                vec![
                    "\\connect \"shop\"",
                    "SET lock_timeout = '30s';",
                    "BEGIN;",
                    "REASSIGN OWNED BY \"dev\" TO \"postgres\";",
                    "DROP OWNED BY \"dev\";",
                    "COMMIT;",
                ],
                vec![
                    "\\connect \"postgres\"",
                    "SET lock_timeout = '30s';",
                    "BEGIN;",
                    "REASSIGN OWNED BY \"dev\" TO \"postgres\";",
                    "DROP OWNED BY \"dev\";",
                    "DROP ROLE IF EXISTS \"dev\";",
                    "COMMIT;",
                ],
            ]
        );
    }
}
