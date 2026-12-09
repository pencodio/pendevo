//! Hides passwords and keys in what `pendevo describe` and `pendevo db create` print (security
//! review L10), so they do not land in an AI tool's transcript or a shared terminal log.
//! `--show-secrets` prints them. PenDevo's own Copy .env and Copy key buttons are not affected,
//! and `db create --write-env` still writes the real password into the project's `.env`.
//!
//! With `--json` the fields keep their names: a hidden password is the mask text (a password
//! that does not exist stays `null`), URLs and `.env` lines carry the mask where the password
//! was, and the result gets `"secrets_hidden": true` (`false` with `--show-secrets`).

use pendevo_core::command_pipe::protocol::{NewDatabase, ProjectDetails};
use serde_json::Value;

/// What a hidden password or key looks like, as PenDevo shows it before Copy.
pub const MASK: &str = pendevo_core::databases::connection::MASK;

/// The line the text output ends with while secrets are hidden, after an empty line.
pub const HIDDEN_NOTE: &str = "\nPasswords are hidden. Add --show-secrets to print them.\n";

/// The field `--json` results get that says whether secrets are hidden.
pub const HIDDEN_FIELD: &str = "secrets_hidden";

/// Hides the passwords of a project's linked databases: the password and the one in the URL.
///
/// * `details` - the project's details, changed in place.
pub fn hide_in_details(details: &mut ProjectDetails) {
    for database in &mut details.databases {
        database.password = database.password.as_deref().map(hide_value);
        database.url = database.url.as_deref().map(hide_url_password);
        for login in &mut database.logins {
            login.password = login.password.as_deref().map(hide_value);
            login.url = hide_url_password(&login.url);
        }
    }
}

/// Hides the password of a new database: the password, the one in the URL and the secret
/// values of the `.env` lines.
///
/// * `created` - the new database, changed in place.
pub fn hide_in_new_database(created: &mut NewDatabase) {
    created.password = created.password.as_deref().map(hide_value);
    created.url = hide_url_password(&created.url);
    created.env_lines = hide_env_lines(&created.env_lines);
}

/// Adds `secrets_hidden` to a `--json` result object.
///
/// * `result` - the result; anything but an object is left as it is.
/// * `hidden` - whether the secrets in it are hidden.
pub fn mark_result(result: &mut Value, hidden: bool) {
    if let Value::Object(fields) = result {
        fields.insert(HIDDEN_FIELD.to_owned(), Value::Bool(hidden));
    }
}

/// Returns the mask for a secret, or an empty value unchanged (nothing to hide).
///
/// * `value` - the secret.
fn hide_value(value: &str) -> String {
    if value.is_empty() {
        String::new()
    } else {
        MASK.to_owned()
    }
}

/// Returns a URL with the password of its user part replaced by the mask:
/// `mysql://shop:••••••@127.0.0.1:3307/shop`, `redis://:••••••@127.0.0.1:6380`. A URL without
/// a password comes back unchanged.
///
/// * `url` - the URL.
pub fn hide_url_password(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_owned();
    };
    let authority_start = scheme_end + 3;
    let rest = &url[authority_start..];
    let authority_length = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_length];
    let Some(at) = authority.rfind('@') else {
        return url.to_owned();
    };
    let user_part = &authority[..at];
    let Some(colon) = user_part.find(':') else {
        return url.to_owned();
    };
    if colon + 1 == user_part.len() {
        return url.to_owned();
    }
    format!(
        "{}{}:{MASK}{}",
        &url[..authority_start],
        &user_part[..colon],
        &url[authority_start + at..]
    )
}

/// Returns `.env` lines with their secrets hidden: the value of a key that ends in
/// `PASSWORD`, `KEY`, `SECRET` or `TOKEN` (unless it is empty or `null`), and the password
/// inside any URL value (`DATABASE_URL`, `DB_URI`).
///
/// * `lines` - the lines, one `KEY=value` per line.
pub fn hide_env_lines(lines: &str) -> String {
    let mut hidden = String::with_capacity(lines.len());
    for line in lines.split_inclusive('\n') {
        let (content, ending) = match line.strip_suffix('\n') {
            Some(content) => (content, "\n"),
            None => (line, ""),
        };
        let Some((key, value)) = content.split_once('=') else {
            hidden.push_str(line);
            continue;
        };
        let name = key.trim().to_ascii_uppercase();
        let is_secret = ["PASSWORD", "KEY", "SECRET", "TOKEN"]
            .iter()
            .any(|word| name.ends_with(word));
        let new_value = if is_secret && !value.is_empty() && value != "null" {
            MASK.to_owned()
        } else if value.contains("://") {
            hide_url_password(value)
        } else {
            value.to_owned()
        };
        hidden.push_str(key);
        hidden.push('=');
        hidden.push_str(&new_value);
        hidden.push_str(ending);
    }
    hidden
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_passwords_are_hidden_and_the_rest_is_kept() {
        assert_eq!(
            hide_url_password("mysql://shop:Pa%40ss@127.0.0.1:3307/shop"),
            format!("mysql://shop:{MASK}@127.0.0.1:3307/shop")
        );
        assert_eq!(
            hide_url_password("redis://:s3cret@127.0.0.1:6380"),
            format!("redis://:{MASK}@127.0.0.1:6380")
        );
        assert_eq!(
            hide_url_password("mongodb://app:x@127.0.0.1:27018/shop?authSource=admin"),
            format!("mongodb://app:{MASK}@127.0.0.1:27018/shop?authSource=admin")
        );
        for unchanged in [
            "mysql://root@127.0.0.1:3307/",
            "http://127.0.0.1:7700",
            "redis://127.0.0.1:6380",
            "not a url",
            "mysql://shop:@127.0.0.1:3307/",
        ] {
            assert_eq!(hide_url_password(unchanged), unchanged);
        }
    }

    #[test]
    fn env_lines_hide_passwords_keys_and_url_passwords() {
        let lines = "DB_HOST=127.0.0.1\nDB_USER=shop\nDB_PASSWORD=Xy12\n\
                     DATABASE_URL=mysql://shop:Xy12@127.0.0.1:3307/shop\n\
                     REDIS_PASSWORD=null\nMEILISEARCH_KEY=abc\nMAIL_PASSWORD=\n";
        assert_eq!(
            hide_env_lines(lines),
            format!(
                "DB_HOST=127.0.0.1\nDB_USER=shop\nDB_PASSWORD={MASK}\n\
                 DATABASE_URL=mysql://shop:{MASK}@127.0.0.1:3307/shop\n\
                 REDIS_PASSWORD=null\nMEILISEARCH_KEY={MASK}\nMAIL_PASSWORD=\n"
            )
        );
        assert_eq!(
            hide_env_lines("DB_PASSWORD=x"),
            format!("DB_PASSWORD={MASK}")
        );
    }

    #[test]
    fn the_result_says_whether_secrets_are_hidden() {
        let mut result = serde_json::json!({"password": MASK});
        mark_result(&mut result, true);
        assert_eq!(result[HIDDEN_FIELD], true);
        mark_result(&mut result, false);
        assert_eq!(result[HIDDEN_FIELD], false);
    }
}
