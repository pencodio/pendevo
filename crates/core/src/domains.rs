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

/// The suffixes kept for local use (RFC 2606, RFC 6761, RFC 6762, RFC 8375 and ICANN's
/// `.internal`): the only ones a new suffix may be (design updates BH.5).
pub const RESERVED_SUFFIXES: [&str; 7] = [
    "test",
    "localhost",
    "example",
    "invalid",
    "internal",
    "local",
    "home.arpa",
];

/// The one reserved suffix with a dot inside.
const HOME_ARPA: &str = "home.arpa";

/// Top-level domains that are on the internet, so the refusal of a new suffix can say so: the
/// country codes, the old generic ones and many common new ones. A real one missing here is
/// still refused, only with the "not kept for local use" words.
#[rustfmt::skip]
const REAL_TLDS: &[&str] = &[
    // Country codes.
    "ac", "ad", "ae", "af", "ag", "ai", "al", "am", "ao", "aq", "ar", "as", "at", "au", "aw", "ax",
    "az", "ba", "bb", "bd", "be", "bf", "bg", "bh", "bi", "bj", "bm", "bn", "bo", "br", "bs", "bt",
    "bw", "by", "bz", "ca", "cc", "cd", "cf", "cg", "ch", "ci", "ck", "cl", "cm", "cn", "co", "cr",
    "cu", "cv", "cw", "cx", "cy", "cz", "de", "dj", "dk", "dm", "do", "dz", "ec", "ee", "eg", "er",
    "es", "et", "eu", "fi", "fj", "fk", "fm", "fo", "fr", "ga", "gd", "ge", "gf", "gg", "gh", "gi",
    "gl", "gm", "gn", "gp", "gq", "gr", "gs", "gt", "gu", "gw", "gy", "hk", "hm", "hn", "hr", "ht",
    "hu", "id", "ie", "il", "im", "in", "io", "iq", "ir", "is", "it", "je", "jm", "jo", "jp", "ke",
    "kg", "kh", "ki", "km", "kn", "kp", "kr", "kw", "ky", "kz", "la", "lb", "lc", "li", "lk", "lr",
    "ls", "lt", "lu", "lv", "ly", "ma", "mc", "md", "me", "mg", "mh", "mk", "ml", "mm", "mn", "mo",
    "mp", "mq", "mr", "ms", "mt", "mu", "mv", "mw", "mx", "my", "mz", "na", "nc", "ne", "nf", "ng",
    "ni", "nl", "no", "np", "nr", "nu", "nz", "om", "pa", "pe", "pf", "pg", "ph", "pk", "pl", "pm",
    "pn", "pr", "ps", "pt", "pw", "py", "qa", "re", "ro", "rs", "ru", "rw", "sa", "sb", "sc", "sd",
    "se", "sg", "sh", "si", "sk", "sl", "sm", "sn", "so", "sr", "ss", "st", "su", "sv", "sx", "sy",
    "sz", "tc", "td", "tf", "tg", "th", "tj", "tk", "tl", "tm", "tn", "to", "tr", "tt", "tv", "tw",
    "tz", "ua", "ug", "uk", "us", "uy", "uz", "va", "vc", "ve", "vg", "vi", "vn", "vu", "wf", "ws",
    "ye", "yt", "za", "zm", "zw",
    // Generic ones.
    "com", "net", "org", "edu", "gov", "mil", "int", "arpa", "info", "biz", "name", "pro", "aero",
    "asia", "cat", "coop", "jobs", "mobi", "museum", "post", "tel", "travel", "xxx",
    // Common new ones.
    "academy", "adult", "agency", "amazon", "apple", "app", "art", "auto", "autos", "baby", "bank",
    "bar", "beer", "bet", "bike", "bing", "bingo", "black", "blog", "blue", "boo", "car", "care",
    "cars", "casino", "cafe", "channel", "chat", "chrome", "city", "click", "clinic", "cloud",
    "club", "coffee", "college", "company", "computer", "cooking", "courses", "credit", "cruises",
    "dad", "dating", "day", "dental", "design", "dev", "digital", "doctor", "dog", "domains",
    "eat", "education", "email", "esq", "estate", "events", "expert", "family", "farm", "fashion",
    "film", "finance", "fish", "fit", "fitness", "flights", "flowers", "fly", "foo", "food",
    "football", "fun", "games", "garden", "gay", "gle", "global", "gmail", "gold", "golf",
    "google", "green", "group", "guru", "hangout", "health", "hockey", "holiday", "homes", "host",
    "hosting", "hospital", "hotel", "house", "how", "icu", "ing", "insurance", "kids", "kim",
    "land", "law", "lawyer", "legal", "life", "link", "live", "loans", "lotto", "love", "media",
    "meme", "men", "microsoft", "mov", "money", "music", "network", "new", "news", "nexus", "one",
    "online", "page", "party", "pet", "phd", "photography", "pink", "pizza", "poker", "porn",
    "prof", "realty", "recipes", "red", "restaurant", "rsvp", "rugby", "school", "science",
    "search", "sex", "sexy", "shop", "site", "ski", "soccer", "social", "software", "solutions",
    "space", "store", "studio", "surf", "systems", "taxi", "tech", "technology", "tennis",
    "tickets", "tips", "today", "top", "tours", "training", "university", "vacations", "vet",
    "video", "vip", "vodka", "website", "wedding", "win", "wine", "work", "world", "xyz", "yoga",
    "youtube", "zip", "zone",
];

/// Returns whether a suffix is one of [`RESERVED_SUFFIXES`].
///
/// * `suffix` - the suffix without its dot.
pub fn is_reserved_suffix(suffix: &str) -> bool {
    RESERVED_SUFFIXES.contains(&suffix)
}

/// Returns the words of a suffix outside [`RESERVED_SUFFIXES`]: red under the field when it is
/// typed (and from the `pendevo` command), amber when it was saved before the list existed
/// (design updates BH.5, BH.6).
///
/// * `suffix` - the suffix without its dot.
pub fn suffix_refusal(suffix: &str) -> String {
    let what = if REAL_TLDS.contains(&suffix) {
        "is a real top-level domain: browsers would go to the internet for it."
    } else {
        "is not kept for local use."
    };
    format!(
        ".{suffix} {what} Use .test, .localhost, .example, .invalid, .internal, .local or .home.arpa."
    )
}

/// Returns the amber line of a saved suffix outside [`RESERVED_SUFFIXES`], which keeps working
/// (design updates BH.6).
///
/// * `suffix` - the saved suffix without its dot.
///
/// Returns the line, or `None` for a reserved suffix.
pub fn suffix_warning(suffix: &str) -> Option<String> {
    if is_reserved_suffix(suffix) {
        None
    } else {
        Some(suffix_refusal(suffix))
    }
}

/// Checks and tidies a new suffix: `.Test`, `test` and ` .test ` all become `test`. Only a
/// reserved suffix is taken, or the suffix saved now (one saved before the list existed keeps
/// working).
///
/// * `typed` - what the user typed, with or without the leading dot.
/// * `saved` - the suffix saved now, without its dot.
///
/// Returns the suffix without its dot, or a message for the user.
pub fn check_suffix(typed: &str, saved: &str) -> Result<String, String> {
    let suffix = tidy_suffix(typed)?;
    if is_reserved_suffix(&suffix) || suffix == saved {
        Ok(suffix)
    } else {
        Err(suffix_refusal(&suffix))
    }
}

/// Checks a saved suffix (settings.json, project domains): a reserved one, or one the rules
/// before the reserved list allowed (design updates BH.6).
///
/// * `suffix` - the suffix, without its dot.
///
/// Returns the suffix tidied, or a message.
pub fn check_saved_suffix(suffix: &str) -> Result<String, String> {
    let tidy = tidy_suffix(suffix)?;
    if is_reserved_suffix(&tidy) {
        return Ok(tidy);
    }
    older_rules(&tidy)?;
    Ok(tidy)
}

/// Tidies a typed suffix and checks its form: letters, digits and `-`, one word (or
/// `home.arpa`).
///
/// * `typed` - what the user typed, with or without the leading dot.
///
/// Returns the suffix without its dot, or a message for the user.
fn tidy_suffix(typed: &str) -> Result<String, String> {
    let trimmed = typed.trim();
    let without_dot = trimmed.strip_prefix('.').unwrap_or(trimmed);
    let suffix = without_dot.to_ascii_lowercase();
    if suffix.is_empty() {
        return Err("Type a domain suffix, for example .test.".to_owned());
    }
    if suffix == HOME_ARPA {
        return Ok(suffix);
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
    Ok(suffix)
}

/// The rules a suffix met before the reserved list (roadmap 34.9): no suffix a browser opens
/// only over HTTPS, no common real domain, none with a special meaning. A saved suffix that
/// met them keeps working.
///
/// * `suffix` - the tidied suffix.
///
/// Returns a message when the suffix breaks one.
fn older_rules(suffix: &str) -> Result<(), String> {
    if HTTPS_ONLY.contains(&suffix) {
        return Err(format!(
            ".{suffix} opens only over HTTPS in every browser. Pick another suffix, such as .test."
        ));
    }
    if REAL_DOMAINS.contains(&suffix) {
        return Err(format!(
            ".{suffix} is a real internet domain; using it would hide real websites. Pick another suffix, such as .test."
        ));
    }
    for (special, reason) in SPECIAL {
        if suffix == special {
            return Err(format!("{reason} Pick another suffix, such as .test."));
        }
    }
    Ok(())
}

/// Splits a domain into its host part and its suffix: `shop.test` gives `shop` and `test`,
/// `shop.home.arpa` gives `shop` and `home.arpa`.
///
/// * `domain` - the domain.
///
/// Returns `None` when the domain has no dot.
pub fn split_suffix(domain: &str) -> Option<(&str, &str)> {
    if let Some(host) = domain.strip_suffix(HOME_ARPA)
        && let Some(host) = host.strip_suffix('.')
    {
        return Some((host, &domain[domain.len() - HOME_ARPA.len()..]));
    }
    domain.rsplit_once('.')
}

/// Returns the full name for a typed domain or alias: trimmed and lowercased, with the suffix
/// set in Settings added unless the name already ends in it or in `.localhost` (the proxy
/// answers both). The name is not checked here; see [`crate::project::validate_domain`].
///
/// * `typed` - the typed name, such as `shop`, `shop.test` or `shop.localhost`.
/// * `suffix` - the suffix set in Settings, without its dot.
///
/// Returns the name with its suffix, such as `shop.test`.
pub fn with_suffix(typed: &str, suffix: &str) -> String {
    let name = typed.trim().to_lowercase();
    let own_ending = format!(".{suffix}");
    let localhost_ending = format!(".{DEFAULT_SUFFIX}");
    if name.ends_with(&own_ending) || name.ends_with(&localhost_ending) {
        name
    } else {
        format!("{name}{own_ending}")
    }
}

/// Reads the aliases typed on the project page: separated by commas or spaces, each by the
/// rule of [`with_suffix`], as New project reads them. An alias the project already has is
/// kept as saved, so an older one on another suffix is not changed by editing the field.
///
/// * `typed` - the text of the Aliases field.
/// * `suffix` - the suffix set in Settings, without its dot.
/// * `saved` - the aliases the project has now.
///
/// Returns the aliases. They are not checked; see [`crate::project::validate_domain`].
pub fn typed_aliases(typed: &str, suffix: &str, saved: &[String]) -> Vec<String> {
    let mut aliases = Vec::new();
    for alias in typed.split([',', ' ']).map(str::trim) {
        if alias.is_empty() {
            continue;
        }
        if saved.iter().any(|kept| kept == alias) {
            aliases.push(alias.to_owned());
        } else {
            aliases.push(with_suffix(alias, suffix));
        }
    }
    aliases
}

/// Returns the suffix of a domain (`test` for `shop.test`, `home.arpa` for `shop.home.arpa`).
///
/// * `domain` - the domain.
pub fn suffix_of(domain: &str) -> &str {
    match split_suffix(domain) {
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
    let (host, last) = split_suffix(domain)?;
    if last == DEFAULT_SUFFIX || host.is_empty() {
        return None;
    }
    Some(format!("{host}.{DEFAULT_SUFFIX}"))
}

/// Returns the name two domains or aliases both answer on, when they clash: the same name, or
/// one is the other's `.localhost` twin, or both have the same twin (`shop.test` and
/// `shop.localhost` both answer on `shop.localhost`).
///
/// * `first` - a domain or alias.
/// * `second` - another domain or alias.
///
/// Returns the shared name, or `None` when the two do not clash.
pub fn shared_name(first: &str, second: &str) -> Option<String> {
    if first == second {
        return Some(first.to_owned());
    }
    let answered = |name: &str| {
        let mut names = vec![name.to_owned()];
        names.extend(localhost_twin(name));
        names
    };
    let theirs = answered(second);
    answered(first)
        .into_iter()
        .find(|name| theirs.contains(name))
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
    fn typed_names_get_the_suffix_once() {
        assert_eq!(with_suffix("Shop", "test"), "shop.test");
        assert_eq!(with_suffix(" shop.test ", "test"), "shop.test");
        assert_eq!(with_suffix("x.localhost", "test"), "x.localhost");
        assert_eq!(with_suffix("www.shop", "test"), "www.shop.test");
        assert_eq!(with_suffix("shop", "localhost"), "shop.localhost");
    }

    #[test]
    fn twins_clash() {
        assert_eq!(
            shared_name("shop.test", "shop.localhost").as_deref(),
            Some("shop.localhost")
        );
        assert_eq!(
            shared_name("shop.localhost", "shop.test").as_deref(),
            Some("shop.localhost")
        );
        assert_eq!(
            shared_name("shop.test", "shop.example").as_deref(),
            Some("shop.localhost")
        );
        assert_eq!(
            shared_name("shop.test", "shop.test").as_deref(),
            Some("shop.test")
        );
        assert_eq!(shared_name("shop.test", "blog.localhost"), None);
        assert_eq!(shared_name("www.shop.test", "shop.localhost"), None);
    }

    #[test]
    fn typed_aliases_get_the_suffix_and_saved_ones_stay() {
        let saved = vec!["old.example".to_owned()];
        assert_eq!(
            typed_aliases(
                "WWW, api.shop.test  x.localhost,old.example",
                "test",
                &saved
            ),
            ["www.test", "api.shop.test", "x.localhost", "old.example"]
        );
        assert!(typed_aliases(" , ", "test", &[]).is_empty());
    }

    #[test]
    fn typed_suffixes_are_tidied() {
        assert_eq!(check_suffix(".test", "localhost").unwrap(), "test");
        assert_eq!(check_suffix(" Test ", "localhost").unwrap(), "test");
        assert_eq!(check_suffix("localhost", "test").unwrap(), "localhost");
        assert_eq!(
            check_suffix(".Home.Arpa", "localhost").unwrap(),
            "home.arpa"
        );
        for reserved in RESERVED_SUFFIXES {
            assert_eq!(check_suffix(reserved, "localhost").unwrap(), reserved);
        }
    }

    #[test]
    fn only_reserved_suffixes_are_taken() {
        let real = check_suffix(".dev", "localhost").unwrap_err();
        assert_eq!(
            real,
            ".dev is a real top-level domain: browsers would go to the internet for it. Use .test, .localhost, .example, .invalid, .internal, .local or .home.arpa."
        );
        for country in ["be", "ly", "ch", "vn", "com", "arpa"] {
            let message = check_suffix(country, "localhost").unwrap_err();
            assert!(message.contains("real top-level domain"), "{message}");
        }
        let made_up = check_suffix("pendevo", "localhost").unwrap_err();
        assert_eq!(
            made_up,
            ".pendevo is not kept for local use. Use .test, .localhost, .example, .invalid, .internal, .local or .home.arpa."
        );
        for bad in [
            "", ".", "a", "123", "-x", "x-", "a.b", "te st", "tést", "my-lab", "onion",
        ] {
            assert!(
                check_suffix(bad, "localhost").is_err(),
                "{bad:?} should be refused"
            );
        }
        assert!(
            check_suffix("a.b", "localhost")
                .unwrap_err()
                .contains("no dots")
        );
    }

    #[test]
    fn a_suffix_saved_before_the_list_keeps_working_with_a_warning() {
        // Saved by an older PenDevo: kept when Settings are saved again, with the amber line.
        assert_eq!(check_suffix("pendevo", "pendevo").unwrap(), "pendevo");
        assert_eq!(check_saved_suffix("pendevo").unwrap(), "pendevo");
        assert!(
            suffix_warning("pendevo")
                .unwrap()
                .contains("not kept for local use")
        );
        assert_eq!(suffix_warning("test"), None);
        assert_eq!(suffix_warning("home.arpa"), None);
        // One the older rules refused (edited by hand) is still refused.
        for bad in ["dev", "com", "onion", "a.b"] {
            assert!(check_saved_suffix(bad).is_err(), "{bad:?}");
        }
        // Reserved names the older rules refused are fine now.
        assert_eq!(check_saved_suffix("local").unwrap(), "local");
        assert_eq!(check_saved_suffix("invalid").unwrap(), "invalid");
    }

    #[test]
    fn home_arpa_names_split_on_the_whole_suffix() {
        assert_eq!(split_suffix("shop.home.arpa"), Some(("shop", "home.arpa")));
        assert_eq!(suffix_of("api.shop.home.arpa"), "home.arpa");
        assert_eq!(
            localhost_twin("shop.home.arpa").as_deref(),
            Some("shop.localhost")
        );
        assert_eq!(split_suffix("home.arpa"), Some(("home", "arpa")));
        assert_eq!(
            change_suffix("shop.home.arpa", "home.arpa", "test").as_deref(),
            Some("shop.test")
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
