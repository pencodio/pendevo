//! The domain suffix of projects (milestone 10): `.localhost` by default, or one the user picks,
//! such as `.test`, served by PenDevo's DNS server and a Windows NRPT rule. The suffix is kept
//! without its leading dot (`test`).

use crate::project::Project;

/// The suffix every browser resolves on its own, used when nothing else is set.
pub const DEFAULT_SUFFIX: &str = "localhost";

/// The suggested custom suffix (reserved for testing by RFC 2606, never a real domain).
pub const SUGGESTED_SUFFIX: &str = "test";

/// Suffixes on the browsers' HSTS preload list: a browser always opens them over HTTPS, so a
/// plain `http://` project would never load.
const HTTPS_ONLY: [&str; 30] = [
    "app",
    "bank",
    "boo",
    "channel",
    "chrome",
    "dad",
    "day",
    "dev",
    "eat",
    "esq",
    "fly",
    "foo",
    "gle",
    "gmail",
    "google",
    "hangout",
    "how",
    "ing",
    "insurance",
    "meme",
    "mov",
    "new",
    "nexus",
    "page",
    "phd",
    "prof",
    "rsvp",
    "search",
    "youtube",
    "zip",
];

/// Real top-level domains people use every day: taking one would hide real websites.
const REAL_DOMAINS: [&str; 40] = [
    "com", "net", "org", "edu", "gov", "mil", "int", "info", "biz", "io", "co", "ai", "me", "tv",
    "vn", "uk", "us", "de", "jp", "cn", "ru", "fr", "eu", "kr", "in", "br", "au", "ca", "nl", "it",
    "xyz", "online", "site", "shop", "store", "tech", "cloud", "blog", "art", "pro",
];

/// Suffixes with a special meaning on the network.
const SPECIAL: [(&str, &str); 4] = [
    (
        "local",
        ".local is used by mDNS (Bonjour) on the local network.",
    ),
    ("onion", ".onion is used by Tor."),
    ("invalid", ".invalid can never resolve (RFC 2606)."),
    ("arpa", ".arpa is used for reverse DNS."),
];

/// Checks and tidies a suffix typed by the user: `.Test`, `test` and ` .test ` all become
/// `test`.
///
/// * `typed` - what the user typed, with or without the leading dot.
///
/// Returns the suffix without its dot, or a message for the user.
pub fn normalize_suffix(typed: &str) -> Result<String, String> {
    let trimmed = typed.trim();
    let without_dot = trimmed.strip_prefix('.').unwrap_or(trimmed);
    let suffix = without_dot.to_ascii_lowercase();
    if suffix.is_empty() {
        return Err("Type a domain suffix, for example .test.".to_owned());
    }
    if suffix.contains('.') {
        return Err("Use one word as the suffix, for example .test (no dots inside).".to_owned());
    }
    let valid_characters = suffix.chars().all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
    });
    if !valid_characters || suffix.starts_with('-') || suffix.ends_with('-') {
        return Err("Use only letters a-z, digits and '-' in the suffix.".to_owned());
    }
    if suffix.len() < 2 || suffix.len() > 63 {
        return Err("The suffix needs 2 to 63 characters.".to_owned());
    }
    if suffix.chars().all(|character| character.is_ascii_digit()) {
        return Err("The suffix cannot be only digits.".to_owned());
    }
    if HTTPS_ONLY.contains(&suffix.as_str()) {
        return Err(format!(
            ".{suffix} opens only over HTTPS in every browser. Pick another suffix, such as .test."
        ));
    }
    if REAL_DOMAINS.contains(&suffix.as_str()) {
        return Err(format!(
            ".{suffix} is a real internet domain; using it would hide real websites. Pick another suffix, such as .test."
        ));
    }
    for (special, reason) in SPECIAL {
        if suffix == special {
            return Err(format!("{reason} Pick another suffix, such as .test."));
        }
    }
    Ok(suffix)
}

/// Returns the last label of a domain (`test` for `shop.test`).
///
/// * `domain` - the domain.
pub fn suffix_of(domain: &str) -> &str {
    match domain.rsplit_once('.') {
        Some((_, last)) => last,
        None => domain,
    }
}

/// Returns the same name under `.localhost` (`shop.test` → `shop.localhost`), which the proxy
/// also answers, so links made before a suffix change keep working.
///
/// * `domain` - a project domain or alias.
///
/// Returns `None` for a name that already ends in `.localhost` or has no suffix.
pub fn localhost_twin(domain: &str) -> Option<String> {
    let (host, last) = domain.rsplit_once('.')?;
    if last == DEFAULT_SUFFIX || host.is_empty() {
        return None;
    }
    Some(format!("{host}.{DEFAULT_SUFFIX}"))
}

/// Moves a domain from one suffix to another (`shop.localhost` → `shop.test`).
///
/// * `domain` - a project domain or alias.
/// * `old` - the suffix being replaced, without its dot.
/// * `new` - the new suffix, without its dot.
///
/// Returns the new name, or `None` when the domain does not end in the old suffix.
pub fn change_suffix(domain: &str, old: &str, new: &str) -> Option<String> {
    let host = domain.strip_suffix(old)?.strip_suffix('.')?;
    if host.is_empty() {
        return None;
    }
    Some(format!("{host}.{new}"))
}

/// The names a route answers: each given name and its `.localhost` twin, without repeats.
///
/// * `names` - the domain and aliases.
///
/// Returns the list in a stable order.
pub fn names_with_twins(names: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for name in names {
        if !all.contains(name) {
            all.push(name.clone());
        }
    }
    for name in names {
        if let Some(twin) = localhost_twin(name)
            && !all.contains(&twin)
        {
            all.push(twin);
        }
    }
    all
}

/// Returns the project with its domain and aliases moved to a new suffix, for the suffix change
/// in Settings. Names on other suffixes stay as they are.
///
/// * `project` - the project.
/// * `old` - the suffix being replaced, without its dot.
/// * `new` - the new suffix, without its dot.
///
/// Returns the changed project, or `None` when none of its names end in the old suffix.
pub fn project_with_suffix(project: &Project, old: &str, new: &str) -> Option<Project> {
    let mut changed = project.clone();
    let mut any = false;
    if let Some(domain) = change_suffix(&project.domain, old, new) {
        changed.domain = domain;
        any = true;
    }
    for alias in &mut changed.aliases {
        if let Some(moved) = change_suffix(alias, old, new) {
            *alias = moved;
            any = true;
        }
    }
    if any { Some(changed) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_suffixes_are_tidied() {
        assert_eq!(normalize_suffix(".test").unwrap(), "test");
        assert_eq!(normalize_suffix(" Test ").unwrap(), "test");
        assert_eq!(normalize_suffix("pendevo").unwrap(), "pendevo");
        assert_eq!(normalize_suffix("localhost").unwrap(), "localhost");
        assert_eq!(normalize_suffix("my-lab").unwrap(), "my-lab");
    }

    #[test]
    fn unsafe_suffixes_are_refused() {
        for bad in [
            "", ".", "dev", ".app", "page", "com", "vn", "local", "onion", "a", "123", "-x", "x-",
            "a.b", "te st", "tést",
        ] {
            assert!(normalize_suffix(bad).is_err(), "{bad:?} should be refused");
        }
        assert!(normalize_suffix("dev").unwrap_err().contains("HTTPS"));
        assert!(
            normalize_suffix("com")
                .unwrap_err()
                .contains("real internet domain")
        );
    }

    #[test]
    fn domains_move_between_suffixes() {
        assert_eq!(
            change_suffix("shop.localhost", "localhost", "test").as_deref(),
            Some("shop.test")
        );
        assert_eq!(
            change_suffix("api.shop.localhost", "localhost", "test").as_deref(),
            Some("api.shop.test")
        );
        assert_eq!(change_suffix("shop.other", "localhost", "test"), None);
        // "mylocalhost" does not end in ".localhost".
        assert_eq!(change_suffix("mylocalhost", "localhost", "test"), None);
        assert_eq!(suffix_of("api.shop.test"), "test");
    }

    #[test]
    fn routes_also_answer_the_localhost_names() {
        let names = vec!["shop.test".to_owned(), "www.shop.test".to_owned()];
        assert_eq!(
            names_with_twins(&names),
            vec![
                "shop.test".to_owned(),
                "www.shop.test".to_owned(),
                "shop.localhost".to_owned(),
                "www.shop.localhost".to_owned(),
            ]
        );
        let plain = vec!["shop.localhost".to_owned()];
        assert_eq!(names_with_twins(&plain), plain);
    }
}
