//! What Create database (screen 2.3) and the `pendevo db create` command (roadmap 22.7) check
//! before they ask for a new database: the name, the character set and collation MySQL and
//! MariaDB offer, and the user that gets the database.

use crate::api::InstanceView;
use crate::databases::admin::{self, ADMIN_USER, DEFAULT_CHARSET, DEFAULT_COLLATION};
use crate::databases::instance::{Engine, Instance};
use crate::databases::{mongodb, postgres};

/// The character sets offered on MySQL and MariaDB, each with its collations; the first of
/// each is its default, and the first set is the default set.
pub const CHARSETS: [(&str, &[&str]); 2] = [
    (
        "utf8mb4",
        &[
            "utf8mb4_unicode_ci",
            "utf8mb4_general_ci",
            "utf8mb4_0900_ai_ci",
            "utf8mb4_bin",
        ],
    ),
    (
        "latin1",
        &["latin1_swedish_ci", "latin1_general_ci", "latin1_bin"],
    ),
];

/// The collation only MySQL 8 and later know; MariaDB and MySQL 5.7 refuse it (roadmap 41.8).
pub const MYSQL_8_COLLATION: &str = "utf8mb4_0900_ai_ci";

/// Returns whether an instance knows a collation: [`MYSQL_8_COLLATION`] only on MySQL 8 and
/// later, every other offered one everywhere.
///
/// * `engine` - the engine.
/// * `version` - the version the instance runs, such as `8.4.6`.
/// * `collation` - the collation.
pub fn knows_collation(engine: Engine, version: &str, collation: &str) -> bool {
    if !collation.eq_ignore_ascii_case(MYSQL_8_COLLATION) {
        return true;
    }
    let major = crate::databases::instance::major(version).parse::<u32>();
    engine == Engine::Mysql && major.is_ok_and(|major| major >= 8)
}

/// Returns the collations offered for a character set on an instance, the default first.
///
/// * `engine` - the engine.
/// * `version` - the version the instance runs.
/// * `charset` - the character set; an unknown one gives the default set's collations.
pub fn collations(engine: Engine, version: &str, charset: &str) -> Vec<&'static str> {
    let set = CHARSETS
        .iter()
        .find(|(name, _)| *name == charset)
        .map_or(CHARSETS[0].1, |(_, collations)| *collations);
    set.iter()
        .copied()
        .filter(|collation| knows_collation(engine, version, collation))
        .collect()
}

/// Returns whether a new database can get a user: not on MongoDB while its authentication is
/// off, where nobody signs in (design updates AI.3).
///
/// * `instance` - the instance.
pub fn offers_user(instance: &Instance) -> bool {
    instance.engine != Engine::Mongodb || instance.config.auth
}

/// Returns whether an engine takes a character set and collation: MySQL and MariaDB only.
///
/// * `engine` - the engine.
pub fn takes_charset(engine: Engine) -> bool {
    matches!(engine, Engine::Mysql | Engine::Mariadb)
}

/// Picks the character set and collation from what was asked: either may be left out, and
/// the other one, or the defaults, decide it.
///
/// * `engine` - the instance's engine.
/// * `version` - the version the instance runs, such as `8.4.6`.
/// * `charset` - the character set asked for, if any.
/// * `collation` - the collation asked for, if any.
///
/// Returns the character set and collation, or what is wrong, naming what is offered.
pub fn pick_charset(
    engine: Engine,
    version: &str,
    charset: Option<&str>,
    collation: Option<&str>,
) -> Result<(String, String), String> {
    let (name, picked) = pick_offered(charset, collation)?;
    if !knows_collation(engine, version, &picked) {
        return Err(format!(
            "{picked} is a collation of MySQL 8 and later; this instance runs {} {version}. \
             Pick one of {}.",
            engine.display_name(),
            collations(engine, version, &name).join(", ")
        ));
    }
    Ok((name, picked))
}

/// Picks the character set and collation as [`pick_charset`] does, from every one offered.
///
/// * `charset` - the character set asked for, if any.
/// * `collation` - the collation asked for, if any.
///
/// Returns the character set and collation, or what is wrong, naming what is offered.
fn pick_offered(
    charset: Option<&str>,
    collation: Option<&str>,
) -> Result<(String, String), String> {
    let offered_sets: Vec<&str> = CHARSETS.iter().map(|(name, _)| *name).collect();
    let set = match (charset, collation) {
        (Some(charset), _) => CHARSETS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(charset))
            .ok_or_else(|| {
                format!(
                    "The character set {charset} is not offered; pick {}.",
                    offered_sets.join(" or ")
                )
            })?,
        (None, Some(collation)) => CHARSETS
            .iter()
            .find(|(_, collations)| {
                collations
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(collation))
            })
            .ok_or_else(|| {
                format!(
                    "The collation {collation} is not offered; pick one of {}.",
                    all_collations().join(", ")
                )
            })?,
        (None, None) => {
            return Ok((DEFAULT_CHARSET.to_owned(), DEFAULT_COLLATION.to_owned()));
        }
    };
    let (name, collations) = set;
    let picked = match collation {
        Some(collation) => collations
            .iter()
            .find(|known| known.eq_ignore_ascii_case(collation))
            .ok_or_else(|| {
                format!(
                    "The collation {collation} does not go with {name}; pick one of {}.",
                    collations.join(", ")
                )
            })?,
        None => collations.first().copied().unwrap_or(DEFAULT_COLLATION),
    };
    Ok(((*name).to_owned(), (*picked).to_owned()))
}

/// Returns every collation offered, in the order of [`CHARSETS`].
fn all_collations() -> Vec<&'static str> {
    CHARSETS
        .iter()
        .flat_map(|(_, collations)| collations.iter().copied())
        .collect()
}

/// Checks a new database and the user that gets it, as Create database does: the names are
/// valid for the engine, the database does not exist and is not being created, and the user
/// is not taken. The password is checked by the caller.
///
/// * `view` - the instance, with its databases and users.
/// * `name` - the new database.
/// * `user` - the user that gets it, if any.
///
/// Returns what is wrong.
pub fn check_new_database(
    view: &InstanceView,
    name: &str,
    user: Option<&str>,
) -> Result<(), String> {
    let engine = view.instance.engine;
    let valid_name = match engine {
        Engine::Postgresql => postgres::validate_database_name(name),
        Engine::Mongodb => mongodb::validate_database_name(name),
        _ => admin::validate_database_name(name),
    };
    valid_name.map_err(|error| error.0)?;
    let creating = view.creating.iter().any(|database| database == name);
    if creating || view.databases.iter().any(|database| database.name == name) {
        return Err(format!("{name} already exists on this instance."));
    }
    let Some(user) = user else {
        return Ok(());
    };
    let valid_user = match engine {
        Engine::Postgresql => postgres::validate_user_name(user),
        Engine::Mongodb => mongodb::validate_user_name(user),
        _ => admin::validate_user_name(user),
    };
    valid_user.map_err(|error| error.0)?;
    let reserved = engine != Engine::Postgresql && (user == "root" || user == ADMIN_USER);
    let taken = reserved
        || view
            .instance
            .users
            .iter()
            .any(|existing| existing.name == user);
    if taken {
        return Err(format!("The user {user} already exists."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// utf8mb4_0900_ai_ci is offered and taken only on MySQL 8 and later (roadmap 41.8).
    #[test]
    fn the_mysql_8_collation_is_only_on_mysql_8() {
        assert!(collations(Engine::Mysql, "8.4.6", "utf8mb4").contains(&MYSQL_8_COLLATION));
        assert!(collations(Engine::Mysql, "9.1.0", "utf8mb4").contains(&MYSQL_8_COLLATION));
        assert!(!collations(Engine::Mysql, "5.7.44", "utf8mb4").contains(&MYSQL_8_COLLATION));
        assert!(!collations(Engine::Mariadb, "11.4.5", "utf8mb4").contains(&MYSQL_8_COLLATION));
        assert_eq!(
            collations(Engine::Mariadb, "11.4.5", "utf8mb4")[0],
            "utf8mb4_unicode_ci"
        );
        assert_eq!(collations(Engine::Mariadb, "11.4.5", "latin1").len(), 3);
        let refused =
            pick_charset(Engine::Mariadb, "11.4.5", None, Some(MYSQL_8_COLLATION)).unwrap_err();
        assert!(refused.contains("MariaDB 11.4.5"), "{refused}");
        assert!(!refused.contains("pick one of utf8mb4_0900"), "{refused}");
        assert_eq!(
            pick_charset(Engine::Mysql, "8.4.6", None, Some("UTF8MB4_0900_AI_CI")).unwrap(),
            ("utf8mb4".to_owned(), MYSQL_8_COLLATION.to_owned())
        );
    }

    #[test]
    fn a_charset_and_collation_are_picked_from_either_or_the_defaults() {
        let pick = |charset, collation| pick_charset(Engine::Mariadb, "11.4.5", charset, collation);
        assert_eq!(
            pick(None, None).unwrap(),
            ("utf8mb4".to_owned(), "utf8mb4_unicode_ci".to_owned())
        );
        assert_eq!(
            pick(Some("LATIN1"), None).unwrap(),
            ("latin1".to_owned(), "latin1_swedish_ci".to_owned())
        );
        assert_eq!(
            pick(None, Some("utf8mb4_bin")).unwrap(),
            ("utf8mb4".to_owned(), "utf8mb4_bin".to_owned())
        );
        assert_eq!(
            pick(Some("latin1"), Some("latin1_bin")).unwrap(),
            ("latin1".to_owned(), "latin1_bin".to_owned())
        );
        let wrong_pair = pick(Some("latin1"), Some("utf8mb4_bin")).unwrap_err();
        assert!(
            wrong_pair.contains("does not go with latin1"),
            "{wrong_pair}"
        );
        let unknown = pick(Some("utf16"), None).unwrap_err();
        assert!(unknown.contains("pick utf8mb4 or latin1"), "{unknown}");
        let unknown = pick(None, Some("klingon_ci")).unwrap_err();
        assert!(unknown.contains("utf8mb4_unicode_ci"), "{unknown}");
    }
}
