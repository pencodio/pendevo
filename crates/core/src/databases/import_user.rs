//! The user an import or a restore runs as on MySQL, MariaDB and PostgreSQL (roadmap 34.5,
//! design updates BE). A dump from someone else must only reach its own database, so the
//! client signs in as a user of that database: never `root`, `postgres`, `pendevo_admin` or a
//! user with access to all databases.

use crate::databases::admin::{ADMIN_USER, Access};
use crate::databases::instance::Instance;
use crate::databases::postgres::{IMPORT_ROLE_PREFIX, SUPERUSER};

/// The user an import signs in as, with its password read from DPAPI.
#[derive(Clone, PartialEq, Eq)]
pub struct ImportUser {
    pub name: String,
    pub password: String,
}

impl std::fmt::Debug for ImportUser {
    /// Writes the user without its password, so a log line never shows it.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImportUser")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Returns whether a user name can never run an import, whatever its access: the built-in
/// administrators and the temporary roles of roadmap 34.4.
///
/// * `name` - the user name.
fn never_imports(name: &str) -> bool {
    name == "root"
        || name == SUPERUSER
        || name == ADMIN_USER
        || name.starts_with(IMPORT_ROLE_PREFIX)
}

/// Returns the users an import into a database may run as: the instance's users whose access
/// names that database, sorted by name. Users with access to all databases are left out.
///
/// * `instance` - the instance with its users.
/// * `database` - the target database.
pub fn import_users(instance: &Instance, database: &str) -> Vec<String> {
    let mut names = Vec::new();
    for user in &instance.users {
        if never_imports(&user.name) {
            continue;
        }
        if let Access::Databases(list) = &user.access
            && list.iter().any(|name| name == database)
        {
            names.push(user.name.clone());
        }
    }
    names.sort();
    names
}

/// Why no user could be chosen for an import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoImportUser {
    /// No user of the instance can open the database.
    Nobody,
    /// Several can, and none was named.
    Several(Vec<String>),
    /// The named user cannot run the import.
    NotAllowed {
        user: String,
        /// It has access to all databases.
        all_databases: bool,
        /// The users that can.
        eligible: Vec<String>,
    },
}

impl NoImportUser {
    /// Says why, in words for the user.
    ///
    /// * `database` - the target database.
    /// * `pick` - how to name a user, such as "Pick one with --user."
    ///
    /// Returns the message.
    pub fn message(&self, database: &str, pick: &str) -> String {
        let create = format!(
            "Create a user with access to {database} first (Databases › Users › Create user). Users with access to all databases cannot import."
        );
        match self {
            NoImportUser::Nobody => format!(
                "No user can open {database}, and a dump runs as a user of its database. {create}"
            ),
            NoImportUser::Several(names) => format!(
                "Several users can open {database}: {}. {pick}",
                names.join(", ")
            ),
            NoImportUser::NotAllowed {
                user,
                all_databases,
                eligible,
            } => {
                let reason = if *all_databases {
                    format!("{user} has access to all databases, so it cannot import.")
                } else {
                    format!("{user} cannot import into {database}: its access does not name it.")
                };
                if eligible.is_empty() {
                    format!("{reason} {create}")
                } else {
                    format!("{reason} Users that can: {}.", eligible.join(", "))
                }
            }
        }
    }
}

/// Chooses the user an import runs as: the named one when it may, otherwise the only user
/// that may.
///
/// * `instance` - the instance with its users.
/// * `database` - the target database.
/// * `requested` - the user named in the dialog or with `--user`, if any.
///
/// Returns the user's name, or why there is none.
pub fn choose_import_user(
    instance: &Instance,
    database: &str,
    requested: Option<&str>,
) -> Result<String, NoImportUser> {
    let eligible = import_users(instance, database);
    match requested {
        Some(name) => {
            if eligible.iter().any(|known| known == name) {
                return Ok(name.to_owned());
            }
            let all_databases = never_imports(name)
                || instance
                    .users
                    .iter()
                    .any(|user| user.name == name && user.access == Access::All);
            Err(NoImportUser::NotAllowed {
                user: name.to_owned(),
                all_databases,
                eligible,
            })
        }
        None => match eligible.as_slice() {
            [] => Err(NoImportUser::Nobody),
            [only] => Ok(only.clone()),
            _ => Err(NoImportUser::Several(eligible)),
        },
    }
}

/// Reads the stored password of the user an import runs as.
///
/// * `instance` - the instance with its users.
/// * `name` - a user chosen with [`choose_import_user`].
///
/// Returns the user with its password, or why it cannot be read.
pub fn import_user_with_password(instance: &Instance, name: &str) -> Result<ImportUser, String> {
    let Some(user) = instance.users.iter().find(|user| user.name == name) else {
        return Err(format!("{} has no user named {name}.", instance.name));
    };
    let password = user.password.reveal().map_err(|error| {
        format!(
            "Cannot read the stored password of {name} ({error}). It was saved by another Windows account; set it again with Reset password."
        )
    })?;
    Ok(ImportUser {
        name: name.to_owned(),
        password,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::databases::instance::{DbUser, Engine};
    use crate::databases::secret::Secret;
    use crate::ports::Port;

    fn user(name: &str, access: Access) -> DbUser {
        DbUser {
            name: name.to_owned(),
            password: Secret::protect("Pass-123").unwrap(),
            access,
        }
    }

    fn instance(users: Vec<DbUser>) -> Instance {
        Instance {
            name: "mysql-8.4".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.8".to_owned(),
            pinned_build: None,
            port: Port(3306),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users,
            config: Default::default(),
        }
    }

    fn only(database: &str) -> Access {
        Access::Databases(vec![database.to_owned()])
    }

    /// Only users whose access names the database are listed, by name; users with access to
    /// all databases and the built-in administrators never are.
    #[test]
    fn only_users_of_the_database_can_import() {
        let instance = instance(vec![
            user("shop_writer", only("shop")),
            user("admin_all", Access::All),
            user("blog_user", only("blog")),
            user("shop_reader", only("shop")),
            user("root", only("shop")),
            user("pendevo_admin", only("shop")),
            user("postgres", only("shop")),
            user("pendevo_import_x1", only("shop")),
        ]);
        assert_eq!(
            import_users(&instance, "shop"),
            ["shop_reader", "shop_writer"]
        );
        assert!(import_users(&instance, "other").is_empty());
    }

    #[test]
    fn the_only_user_is_chosen_and_several_need_a_name() {
        let one = instance(vec![user("shop_user", only("shop"))]);
        assert_eq!(
            choose_import_user(&one, "shop", None),
            Ok("shop_user".to_owned())
        );
        let two = instance(vec![
            user("shop_user", only("shop")),
            user("shop_reader", only("shop")),
        ]);
        let several = choose_import_user(&two, "shop", None).unwrap_err();
        assert_eq!(
            several.message("shop", "Pick one with --user."),
            "Several users can open shop: shop_reader, shop_user. Pick one with --user."
        );
        assert_eq!(
            choose_import_user(&two, "shop", Some("shop_reader")),
            Ok("shop_reader".to_owned())
        );
    }

    #[test]
    fn a_user_with_access_to_all_databases_is_refused() {
        let instance = instance(vec![
            user("admin_all", Access::All),
            user("blog_user", only("blog")),
        ]);
        let nobody = choose_import_user(&instance, "shop", None).unwrap_err();
        assert_eq!(nobody, NoImportUser::Nobody);
        assert!(
            nobody
                .message("shop", "")
                .contains("Create a user with access to shop first")
        );
        let refused = choose_import_user(&instance, "shop", Some("admin_all")).unwrap_err();
        assert!(
            refused
                .message("shop", "")
                .starts_with("admin_all has access to all databases, so it cannot import."),
            "{refused:?}"
        );
        for name in ["root", "postgres", "pendevo_admin"] {
            let refused = choose_import_user(&instance, "shop", Some(name)).unwrap_err();
            assert!(
                matches!(
                    refused,
                    NoImportUser::NotAllowed {
                        all_databases: true,
                        ..
                    }
                ),
                "{name}"
            );
        }
        let refused = choose_import_user(&instance, "shop", Some("blog_user")).unwrap_err();
        assert!(
            refused
                .message("shop", "")
                .starts_with("blog_user cannot import into shop")
        );
    }

    #[test]
    fn the_password_is_read_but_never_printed() {
        let instance = instance(vec![user("shop_user", only("shop"))]);
        let chosen = import_user_with_password(&instance, "shop_user").unwrap();
        assert_eq!(chosen.password, "Pass-123");
        assert!(!format!("{chosen:?}").contains("Pass-123"));
        assert!(import_user_with_password(&instance, "nobody").is_err());
    }
}
