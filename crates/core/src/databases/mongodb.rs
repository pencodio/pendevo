//! MongoDB connection details (roadmap milestone 17, screens 2.1m and 2.1mb): the URL Copy URL
//! puts on the clipboard and the `.env` lines Copy .env gives for Laravel with
//! mongodb/laravel-mongodb. PenDevo always connects over 127.0.0.1.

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
}
