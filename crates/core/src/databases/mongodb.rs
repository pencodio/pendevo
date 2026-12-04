//! MongoDB connection details (roadmap milestone 17, screens 2.1m and 2.1mb): the URL Copy URL
//! puts on the clipboard and the `.env` lines Copy .env gives for Laravel with
//! mongodb/laravel-mongodb. PenDevo always connects over 127.0.0.1.
//!
//! Also the `mongosh` scripts PenDevo runs for databases and users (milestone 17), built from
//! checked names. Passwords never go into a script: it reads them from environment variables
//! that only the `mongosh` process gets.

use crate::databases::admin::{ADMIN_USER, Access, InvalidInput};
use crate::ports::Port;

/// The database MongoDB checks users against: PenDevo makes every user there.
pub const AUTH_SOURCE: &str = "admin";

/// Percent-encodes everything but letters, digits and `-._~`, for a part of a URL such as a
/// user name or a password (MongoDB asks for `: / ? # [ ] @` to be encoded).
///
/// * `text` - the text.
pub fn encode_url_part(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Returns the URL of a MongoDB database: `mongodb://127.0.0.1:<port>/<db>` with
/// authentication off, `mongodb://<user>:<password>@127.0.0.1:<port>/<db>?authSource=admin`
/// with it on.
///
/// * `port` - the instance's port.
/// * `database` - the database, or `None` for the URL of the instance.
/// * `credentials` - `None` with authentication off; else the user (plain, encoded here)
///   and the password as it goes in the URL: encoded with [`encode_url_part`], or a mask
///   for the screen.
pub fn mongodb_url(
    port: Port,
    database: Option<&str>,
    credentials: Option<(&str, &str)>,
) -> String {
    let path = database.map(encode_url_part).unwrap_or_default();
    match credentials {
        None => format!("mongodb://127.0.0.1:{}/{path}", port.0),
        Some((user, password)) => format!(
            "mongodb://{}:{password}@127.0.0.1:{}/{path}?authSource={AUTH_SOURCE}",
            encode_url_part(user),
            port.0
        ),
    }
}

/// Returns the `.env` lines of a MongoDB database for Laravel with mongodb/laravel-mongodb:
/// `DB_CONNECTION=mongodb`, `DB_URI` and `DB_DATABASE`.
///
/// * `url` - the database's URL, from [`mongodb_url`].
/// * `database` - the database.
pub fn laravel_env_lines(url: &str, database: &str) -> String {
    format!("DB_CONNECTION=mongodb\nDB_URI={url}\nDB_DATABASE={database}\n")
}

/// The empty collection that makes a new database exist. MongoDB creates a database only
/// when something is stored in it, so Create database (2.3) makes this collection; it stays
/// until the user drops it, which is safe once the database has collections of its own.
pub const MARKER_COLLECTION: &str = "_pendevo";

/// MongoDB's own databases: never listed, created, dropped or imported into.
pub const SYSTEM_DATABASES: [&str; 3] = ["admin", "config", "local"];

/// The variable that hands PenDevo's admin user name to `mongosh`, so it never shows on a
/// command line.
pub const USER_VARIABLE: &str = "PENDEVO_MONGODB_USER";

/// The variable that hands PenDevo's admin password to `mongosh`.
pub const PASSWORD_VARIABLE: &str = "PENDEVO_MONGODB_PASSWORD";

/// The variable that hands a new password (Create user, Reset password, PenDevo's own admin
/// user) to `mongosh`.
pub const NEW_PASSWORD_VARIABLE: &str = "PENDEVO_MONGODB_NEW_PASSWORD";

/// Checks a MongoDB database name: lowercase letters, digits and underscores, at most 63,
/// and not one of MongoDB's own databases.
///
/// * `name` - the database name.
pub fn validate_database_name(name: &str) -> Result<(), InvalidInput> {
    check_simple_name(name, 63, "database")?;
    if SYSTEM_DATABASES.contains(&name) {
        return Err(InvalidInput(format!(
            "{name} is a system database of MongoDB."
        )));
    }
    Ok(())
}

/// Checks a MongoDB user name: lowercase letters, digits and underscores, at most 32, and
/// not PenDevo's own admin user.
///
/// * `name` - the user name.
pub fn validate_user_name(name: &str) -> Result<(), InvalidInput> {
    check_simple_name(name, 32, "user")?;
    if name == ADMIN_USER {
        return Err(InvalidInput(format!(
            "{name} is reserved; pick another user name."
        )));
    }
    Ok(())
}

/// Checks a name made of lowercase letters, digits and underscores.
///
/// * `name` - the name.
/// * `max_length` - the longest name allowed.
/// * `what` - "database" or "user", for the message.
fn check_simple_name(name: &str, max_length: usize, what: &str) -> Result<(), InvalidInput> {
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

/// Returns text as a JavaScript string literal for a `mongosh` script.
///
/// * `text` - the text.
fn js_string(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// Returns the roles of a user with the given access, as a JavaScript array: `readWrite` on
/// each chosen database, or `readWriteAnyDatabase` for all databases.
///
/// * `access` - the databases the user may use.
pub fn roles(access: &Access) -> Result<String, InvalidInput> {
    let mut list = Vec::new();
    match access {
        Access::All => list.push(format!(
            "{{ role: 'readWriteAnyDatabase', db: {} }}",
            js_string(AUTH_SOURCE)
        )),
        Access::Databases(databases) => {
            for database in databases {
                validate_database_name(database)?;
                list.push(format!(
                    "{{ role: 'readWrite', db: {} }}",
                    js_string(database)
                ));
            }
        }
    }
    Ok(format!("[{}]", list.join(", ")))
}

/// The script that lists the databases (without MongoDB's own) with their size on disk:
/// one line per database, its name and the bytes of its collections and indexes, separated
/// by a tab.
pub const LIST_DATABASES_SCRIPT: &str = "\
const pendevoSystem = ['admin', 'config', 'local'];
const pendevoNames = db.adminCommand({ listDatabases: 1, nameOnly: true }).databases
    .map(function (entry) { return entry.name; })
    .filter(function (name) { return pendevoSystem.indexOf(name) < 0; })
    .sort();
for (const pendevoName of pendevoNames) {
    const pendevoStats = db.getSiblingDB(pendevoName).stats();
    const pendevoBytes = Number(pendevoStats.storageSize || 0) + Number(pendevoStats.indexSize || 0);
    print(pendevoName + '\\t' + pendevoBytes);
}
";

/// Returns the script that creates a database: its marker collection
/// ([`MARKER_COLLECTION`]).
///
/// * `name` - the database name.
pub fn create_database_script(name: &str) -> Result<String, InvalidInput> {
    validate_database_name(name)?;
    Ok(format!(
        "db.getSiblingDB({}).createCollection({});\n",
        js_string(name),
        js_string(MARKER_COLLECTION)
    ))
}

/// Returns the script that drops a database with everything in it.
///
/// * `name` - the database name.
pub fn drop_database_script(name: &str) -> Result<String, InvalidInput> {
    validate_database_name(name)?;
    Ok(format!(
        "db.getSiblingDB({}).dropDatabase();\n",
        js_string(name)
    ))
}

/// Returns the script that empties a database before an import that drops all collections
/// first: the database is dropped and made again with its marker collection.
///
/// * `name` - the database name.
pub fn clear_database_script(name: &str) -> Result<String, InvalidInput> {
    validate_database_name(name)?;
    let database = js_string(name);
    Ok(format!(
        "db.getSiblingDB({database}).dropDatabase();\n\
         db.getSiblingDB({database}).createCollection({});\n",
        js_string(MARKER_COLLECTION)
    ))
}

/// Returns the script that creates a user in `admin`. The password comes from
/// [`NEW_PASSWORD_VARIABLE`].
///
/// * `user` - the user name.
/// * `access` - the databases it may use.
pub fn create_user_script(user: &str, access: &Access) -> Result<String, InvalidInput> {
    validate_user_name(user)?;
    Ok(format!(
        "db.getSiblingDB({}).createUser({{ user: {}, pwd: process.env.{NEW_PASSWORD_VARIABLE}, roles: {} }});\n",
        js_string(AUTH_SOURCE),
        js_string(user),
        roles(access)?
    ))
}

/// Returns the script that gives a user other databases (Edit access, 2.5).
///
/// * `user` - the user name.
/// * `access` - the databases it may use from now on.
pub fn change_access_script(user: &str, access: &Access) -> Result<String, InvalidInput> {
    validate_user_name(user)?;
    Ok(format!(
        "db.getSiblingDB({}).updateUser({}, {{ roles: {} }});\n",
        js_string(AUTH_SOURCE),
        js_string(user),
        roles(access)?
    ))
}

/// Returns the script that sets a user's password (Reset password, 2.6). The password comes
/// from [`NEW_PASSWORD_VARIABLE`].
///
/// * `user` - the user name.
pub fn reset_password_script(user: &str) -> Result<String, InvalidInput> {
    validate_user_name(user)?;
    Ok(format!(
        "db.getSiblingDB({}).updateUser({}, {{ pwd: process.env.{NEW_PASSWORD_VARIABLE} }});\n",
        js_string(AUTH_SOURCE),
        js_string(user)
    ))
}

/// Returns the script that deletes a user.
///
/// * `user` - the user name.
pub fn delete_user_script(user: &str) -> Result<String, InvalidInput> {
    validate_user_name(user)?;
    Ok(format!(
        "db.getSiblingDB({}).dropUser({});\n",
        js_string(AUTH_SOURCE),
        js_string(user)
    ))
}

/// Returns the script that makes PenDevo's own admin user (`pendevo_admin`, role `root`) or,
/// when it is there already, gives it the password from [`NEW_PASSWORD_VARIABLE`] again.
pub fn admin_user_script() -> String {
    format!(
        "const pendevoAdminDatabase = db.getSiblingDB({source});\n\
         const pendevoRoles = [{{ role: 'root', db: {source} }}];\n\
         if (pendevoAdminDatabase.getUser({user})) {{\n\
         \x20   pendevoAdminDatabase.updateUser({user}, {{ pwd: process.env.{NEW_PASSWORD_VARIABLE}, roles: pendevoRoles }});\n\
         }} else {{\n\
         \x20   pendevoAdminDatabase.createUser({{ user: {user}, pwd: process.env.{NEW_PASSWORD_VARIABLE}, roles: pendevoRoles }});\n\
         }}\n",
        source = js_string(AUTH_SOURCE),
        user = js_string(ADMIN_USER),
    )
}

/// The start of every script PenDevo runs through `mongosh`: with authentication on it signs
/// in as PenDevo's admin user, whose name and password come from [`USER_VARIABLE`] and
/// [`PASSWORD_VARIABLE`].
pub const SCRIPT_PRELUDE: &str = "\
if (process.env.PENDEVO_MONGODB_USER) {
    db.getSiblingDB('admin').auth(process.env.PENDEVO_MONGODB_USER, process.env.PENDEVO_MONGODB_PASSWORD);
}
";

/// The graceful stop: `db.adminCommand({ shutdown: 1 })`, signed in first when
/// authentication is on. The server closes the connection as it goes, which is the one error
/// the script expects.
pub const SHUTDOWN_SCRIPT: &str = "const pendevoAdmin = db.getSiblingDB('admin'); \
if (process.env.PENDEVO_MONGODB_USER) { pendevoAdmin.auth(process.env.PENDEVO_MONGODB_USER, process.env.PENDEVO_MONGODB_PASSWORD); } \
try { pendevoAdmin.runCommand({ shutdown: 1 }); } \
catch (error) { if (error.name === 'MongoServerError') { throw error; } }";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_authentication_the_url_has_no_user() {
        assert_eq!(
            mongodb_url(Port(27018), Some("shop"), None),
            "mongodb://127.0.0.1:27018/shop"
        );
        assert_eq!(
            mongodb_url(Port(27018), None, None),
            "mongodb://127.0.0.1:27018/"
        );
    }

    #[test]
    fn with_authentication_the_url_names_the_user_and_admin() {
        let password = encode_url_part("p@ss:w/rd");
        assert_eq!(password, "p%40ss%3Aw%2Frd");
        assert_eq!(
            mongodb_url(Port(27019), Some("shop"), Some(("shop user", &password))),
            "mongodb://shop%20user:p%40ss%3Aw%2Frd@127.0.0.1:27019/shop?authSource=admin"
        );
        assert_eq!(
            mongodb_url(Port(27019), Some("shop"), Some(("shop", "••••••"))),
            "mongodb://shop:••••••@127.0.0.1:27019/shop?authSource=admin"
        );
    }

    #[test]
    fn laravel_gets_the_connection_the_uri_and_the_database() {
        let url = mongodb_url(Port(27018), Some("shop"), None);
        assert_eq!(
            laravel_env_lines(&url, "shop"),
            "DB_CONNECTION=mongodb\nDB_URI=mongodb://127.0.0.1:27018/shop\nDB_DATABASE=shop\n"
        );
    }

    #[test]
    fn names_are_checked_and_system_databases_refused() {
        assert!(validate_database_name("shop_2").is_ok());
        for bad in ["", "Shop", "a.b", "a b", "admin", "local", "config", "x$"] {
            assert!(validate_database_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_database_name(&"a".repeat(64)).is_err());
        assert!(validate_user_name("shop").is_ok());
        assert!(validate_user_name("mysql_app").is_ok());
        assert!(validate_user_name("pendevo_admin").is_err());
        assert!(validate_user_name("a\"b").is_err());
    }

    #[test]
    fn access_becomes_read_write_roles() {
        assert_eq!(
            roles(&Access::All).unwrap(),
            "[{ role: 'readWriteAnyDatabase', db: \"admin\" }]"
        );
        assert_eq!(
            roles(&Access::Databases(vec![
                "shop".to_owned(),
                "blog".to_owned()
            ]))
            .unwrap(),
            "[{ role: 'readWrite', db: \"shop\" }, { role: 'readWrite', db: \"blog\" }]"
        );
        assert!(roles(&Access::Databases(vec!["admin".to_owned()])).is_err());
    }

    #[test]
    fn scripts_name_checked_things_and_read_passwords_from_the_environment() {
        assert_eq!(
            create_database_script("shop").unwrap(),
            "db.getSiblingDB(\"shop\").createCollection(\"_pendevo\");\n"
        );
        assert!(create_database_script("sh'op").is_err());
        assert_eq!(
            drop_database_script("shop").unwrap(),
            "db.getSiblingDB(\"shop\").dropDatabase();\n"
        );
        assert!(
            clear_database_script("shop")
                .unwrap()
                .contains("createCollection(\"_pendevo\")")
        );
        let create =
            create_user_script("shop", &Access::Databases(vec!["shop".to_owned()])).unwrap();
        assert_eq!(
            create,
            "db.getSiblingDB(\"admin\").createUser({ user: \"shop\", pwd: process.env.PENDEVO_MONGODB_NEW_PASSWORD, roles: [{ role: 'readWrite', db: \"shop\" }] });\n"
        );
        assert_eq!(
            change_access_script("shop", &Access::All).unwrap(),
            "db.getSiblingDB(\"admin\").updateUser(\"shop\", { roles: [{ role: 'readWriteAnyDatabase', db: \"admin\" }] });\n"
        );
        assert!(
            reset_password_script("shop")
                .unwrap()
                .contains("pwd: process.env.PENDEVO_MONGODB_NEW_PASSWORD")
        );
        assert_eq!(
            delete_user_script("shop").unwrap(),
            "db.getSiblingDB(\"admin\").dropUser(\"shop\");\n"
        );
        assert!(delete_user_script("pendevo_admin").is_err());
        let admin = admin_user_script();
        assert!(admin.contains("getUser(\"pendevo_admin\")"), "{admin}");
        assert!(admin.contains("role: 'root'"), "{admin}");
        for script in [SCRIPT_PRELUDE, SHUTDOWN_SCRIPT, LIST_DATABASES_SCRIPT] {
            assert!(
                !script.contains('"'),
                "no double quotes on a command line: {script}"
            );
        }
        assert!(
            SCRIPT_PRELUDE.contains(USER_VARIABLE) && SCRIPT_PRELUDE.contains(PASSWORD_VARIABLE)
        );
        assert!(
            SHUTDOWN_SCRIPT.contains(USER_VARIABLE) && SHUTDOWN_SCRIPT.contains(PASSWORD_VARIABLE)
        );
    }
}
