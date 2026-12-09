//! Shared fixtures for the unit tests of the database jobs.

use crate::databases::admin::Access;
use crate::databases::instance::{DbUser, Engine, Instance};
use crate::databases::secret::Secret;
use crate::ports::Port;

/// Returns a saved user with the password "secret" and the given access.
pub(super) fn user(name: &str, access: Access) -> DbUser {
    DbUser {
        name: name.to_owned(),
        password: Secret::protect("secret").unwrap(),
        access,
    }
}

/// Returns a running-ready MySQL 8.4 instance with two users: shop (shop, blog) and admin
/// (all databases).
pub(super) fn instance() -> Instance {
    Instance {
        pinned_build: None,
        name: "mysql-84".to_owned(),
        engine: Engine::Mysql,
        version: "8.4.3".to_owned(),
        port: Port(3307),
        start_on_open: false,
        initialized: true,
        admin_password: None,
        root_password: None,
        config: Default::default(),
        users: vec![
            user(
                "shop",
                Access::Databases(vec!["shop".to_owned(), "blog".to_owned()]),
            ),
            user("admin", Access::All),
        ],
    }
}
