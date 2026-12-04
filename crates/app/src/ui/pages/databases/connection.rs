// 2.1, 2.1s: the connection details behind Copy URL, Copy .env and the connection box.

//! Connection details of a database: which user connects, and the URL and \`.env\` lines a
//! project puts in its config. PenDevo always connects over 127.0.0.1 (spec: "Databases").

use pendevo_core::databases::admin::ADMIN_USER;
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::databases::mongodb::{laravel_env_lines, mongodb_url};

/// What a password looks like on screen until it is copied.
const MASK: &str = "••••••";

/// Who connects to a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub user: String,
    /// The password; empty when the user has none.
    pub password: String,
}

/// Returns whether an access rule covers a database.
///
/// * `access` - the rule.
/// * `database` - the database.
pub fn covers(access: &Access, database: &str) -> bool {
    match access {
        Access::All => true,
        Access::Databases(names) => names.iter().any(|name| name == database),
    }
}

/// Returns the user a project should connect as: the first PenDevo user that can use the
/// database, else root (`postgres` on PostgreSQL, `pendevo_admin` on MongoDB). MongoDB with
/// authentication off has no user and no password. The password is read only when `reveal`
/// is true, so drawing never decrypts anything.
///
/// * `instance` - the instance.
/// * `database` - the database, or `None` for any.
/// * `reveal` - decrypt the password (for copying).
pub fn login_for(instance: &Instance, database: Option<&str>, reveal: bool) -> Login {
    if instance.engine == Engine::Redis {
        // Redis has one password and no user name.
        let password = match &instance.config.password {
            Some(secret) if reveal => secret.reveal().unwrap_or_default(),
            Some(_) => MASK.to_owned(),
            None => String::new(),
        };
        return Login {
            user: String::new(),
            password,
        };
    }
    if instance.engine == Engine::Mongodb && !instance.config.auth {
        return Login {
            user: String::new(),
            password: String::new(),
        };
    }
    let user = instance.users.iter().find(|user| match database {
        Some(database) => covers(&user.access, database),
        None => true,
    });
    let (name, secret) = match user {
        Some(user) => (user.name.clone(), Some(&user.password)),
        None if instance.engine == Engine::Postgresql => ("postgres".to_owned(), None),
        None if instance.engine == Engine::Mongodb => {
            (ADMIN_USER.to_owned(), instance.admin_password.as_ref())
        }
        None => ("root".to_owned(), instance.root_password.as_ref()),
    };
    let password = match secret {
        Some(secret) if reveal => secret.reveal().unwrap_or_default(),
        Some(_) => MASK.to_owned(),
        None => String::new(),
    };
    Login {
        user: name,
        password,
    }
}

/// Returns the password as it goes in a URL; the mask shown on screen is kept as it is.
///
/// * `password` - the plain password or the mask.
fn password_part(password: &str) -> String {
    if password == MASK {
        password.to_owned()
    } else {
        encode(password)
    }
}

/// Returns the connection URL, for example `mysql://shop:secret@127.0.0.1:3307/shop`,
/// `postgresql://shop:secret@127.0.0.1:5433/shop`, `redis://:secret@127.0.0.1:6380` or
/// `mongodb://127.0.0.1:27018/shop` (with the user and `?authSource=admin` when MongoDB's
/// authentication is on).
///
/// * `instance` - the instance.
/// * `login` - who connects.
/// * `database` - the database, or `None`.
pub fn url(instance: &Instance, login: &Login, database: Option<&str>) -> String {
    let port = instance.port.0;
    match instance.engine {
        Engine::Redis => {
            if login.password.is_empty() {
                format!("redis://127.0.0.1:{port}")
            } else {
                format!(
                    "redis://:{}@127.0.0.1:{port}",
                    password_part(&login.password)
                )
            }
        }
        Engine::Meilisearch => format!("http://127.0.0.1:{port}"),
        Engine::Mongodb => {
            let password = password_part(&login.password);
            let credentials = if login.user.is_empty() {
                None
            } else {
                Some((login.user.as_str(), password.as_str()))
            };
            mongodb_url(instance.port, database, credentials)
        }
        // MariaDB speaks the MySQL protocol, and its drivers read mysql:// URLs too.
        Engine::Mysql | Engine::Mariadb | Engine::Postgresql => {
            let credentials = if login.password.is_empty() {
                encode(&login.user)
            } else {
                format!("{}:{}", encode(&login.user), password_part(&login.password))
            };
            let path = database.map(encode).unwrap_or_default();
            let scheme = if instance.engine == Engine::Postgresql {
                "postgresql"
            } else {
                "mysql"
            };
            format!("{scheme}://{credentials}@127.0.0.1:{port}/{path}")
        }
    }
}

/// Returns the `.env` lines of a database: `DB_HOST`, `DB_PORT`, `DB_USER`,
/// `DB_PASSWORD`, `DB_NAME` and `DATABASE_URL`. PostgreSQL adds `DB_CONNECTION=pgsql` first,
/// as Laravel needs it. MongoDB gets the lines of mongodb/laravel-mongodb instead:
/// `DB_CONNECTION=mongodb`, `DB_URI` and `DB_DATABASE`.
///
/// * `instance` - the instance.
/// * `login` - who connects.
/// * `database` - the database.
pub fn env_lines(instance: &Instance, login: &Login, database: &str) -> String {
    if instance.engine == Engine::Mongodb {
        return laravel_env_lines(&url(instance, login, Some(database)), database);
    }
    let connection = if instance.engine == Engine::Postgresql {
        "DB_CONNECTION=pgsql\n"
    } else {
        ""
    };
    format!(
        "{connection}DB_HOST=127.0.0.1\nDB_PORT={}\nDB_USER={}\nDB_PASSWORD={}\nDB_NAME={}\nDATABASE_URL={}\n",
        instance.port.0,
        login.user,
        login.password,
        database,
        url(instance, login, Some(database))
    )
}

/// Returns the Laravel Scout lines of a Meilisearch instance (design updates AO.5):
/// `SCOUT_DRIVER`, `MEILISEARCH_HOST` and `MEILISEARCH_KEY`, the key empty while the master
/// key is off. The key is read only when `reveal` is true, so drawing never decrypts it.
///
/// * `instance` - a Meilisearch instance.
/// * `reveal` - decrypt the key (for copying); otherwise it is masked.
pub fn meilisearch_env_lines(instance: &Instance, reveal: bool) -> String {
    let key = match instance.default_password() {
        Some(secret) if reveal => secret.reveal().unwrap_or_default(),
        Some(_) => MASK.to_owned(),
        None => String::new(),
    };
    let host = url(instance, &login_for(instance, None, false), None);
    format!("SCOUT_DRIVER=meilisearch\nMEILISEARCH_HOST={host}\nMEILISEARCH_KEY={key}\n")
}

/// Percent-encodes everything but letters, digits and `-._~`, for a URL part.
///
/// * `text` - the text.
fn encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use pendevo_core::ports::Port;

    /// Returns an initialized MySQL 8.4 instance on :3307 with no users.
    fn mysql() -> Instance {
        Instance {
            pinned_build: None,
            name: "mysql-8.4".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.7".to_owned(),
            port: Port(3307),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        }
    }

    #[test]
    fn root_without_password_connects_without_one() {
        let instance = mysql();
        let login = login_for(&instance, Some("shop"), true);
        assert_eq!(login.user, "root");
        assert_eq!(
            url(&instance, &login, Some("shop")),
            "mysql://root@127.0.0.1:3307/shop"
        );
    }

    #[test]
    fn redis_urls_carry_the_password_when_there_is_one() {
        let mut redis = mysql();
        redis.engine = Engine::Redis;
        redis.port = Port(6380);
        let none = login_for(&redis, None, true);
        assert_eq!(url(&redis, &none, None), "redis://127.0.0.1:6380");
        let login = Login {
            user: String::new(),
            password: "a@b".to_owned(),
        };
        assert_eq!(url(&redis, &login, None), "redis://:a%40b@127.0.0.1:6380");
        let masked = Login {
            user: String::new(),
            password: MASK.to_owned(),
        };
        assert_eq!(
            url(&redis, &masked, None),
            format!("redis://:{MASK}@127.0.0.1:6380")
        );
    }

    #[test]
    fn postgresql_connects_as_postgres_without_a_password() {
        let mut postgres = mysql();
        postgres.engine = Engine::Postgresql;
        postgres.port = Port(5433);
        let login = login_for(&postgres, Some("shop"), true);
        assert_eq!(login.user, "postgres");
        assert_eq!(
            url(&postgres, &login, Some("shop")),
            "postgresql://postgres@127.0.0.1:5433/shop"
        );
        assert!(env_lines(&postgres, &login, "shop").starts_with("DB_CONNECTION=pgsql\nDB_HOST="));
    }

    #[test]
    fn mongodb_urls_name_a_user_only_with_authentication() {
        let mut mongo = mysql();
        mongo.engine = Engine::Mongodb;
        mongo.port = Port(27018);
        let open = login_for(&mongo, Some("shop"), false);
        assert_eq!(open.user, "");
        assert_eq!(
            url(&mongo, &open, Some("shop")),
            "mongodb://127.0.0.1:27018/shop"
        );
        assert_eq!(
            env_lines(&mongo, &open, "shop"),
            "DB_CONNECTION=mongodb\nDB_URI=mongodb://127.0.0.1:27018/shop\nDB_DATABASE=shop\n"
        );
        mongo.config.auth = true;
        mongo.admin_password =
            Some(pendevo_core::databases::secret::Secret::protect("secret").unwrap());
        let admin = login_for(&mongo, Some("shop"), false);
        assert_eq!(admin.user, "pendevo_admin");
        assert_eq!(
            url(&mongo, &admin, Some("shop")),
            format!("mongodb://pendevo_admin:{MASK}@127.0.0.1:27018/shop?authSource=admin")
        );
        let user = Login {
            user: "shop".to_owned(),
            password: "a@b".to_owned(),
        };
        assert_eq!(
            url(&mongo, &user, Some("shop")),
            "mongodb://shop:a%40b@127.0.0.1:27018/shop?authSource=admin"
        );
    }

    #[test]
    fn meilisearch_env_lines_carry_the_key_only_while_it_is_on() {
        let mut search = mysql();
        search.engine = Engine::Meilisearch;
        search.port = Port(7701);
        assert_eq!(
            meilisearch_env_lines(&search, true),
            "SCOUT_DRIVER=meilisearch\nMEILISEARCH_HOST=http://127.0.0.1:7701\nMEILISEARCH_KEY=\n"
        );
        search.config.master_key_secret =
            Some(pendevo_core::databases::secret::Secret::protect("key-0123456789abcdef").unwrap());
        assert!(meilisearch_env_lines(&search, true).ends_with("MEILISEARCH_KEY=\n"));
        search.config.master_key = true;
        assert!(
            meilisearch_env_lines(&search, true)
                .ends_with("MEILISEARCH_KEY=key-0123456789abcdef\n")
        );
        assert!(
            meilisearch_env_lines(&search, false).ends_with(&format!("MEILISEARCH_KEY={MASK}\n"))
        );
    }

    #[test]
    fn passwords_are_encoded_in_urls() {
        let login = Login {
            user: "shop".to_owned(),
            password: "a@b:c/d".to_owned(),
        };
        assert_eq!(
            url(&mysql(), &login, Some("shop")),
            "mysql://shop:a%40b%3Ac%2Fd@127.0.0.1:3307/shop"
        );
        assert!(env_lines(&mysql(), &login, "shop").contains("DB_PASSWORD=a@b:c/d\n"));
    }
}
