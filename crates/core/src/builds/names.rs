//! Guessing a version from a folder or file name (design updates F, way c). A guess is only
//! used when running the program and reading its version resource both found nothing.

use std::sync::LazyLock;

use regex::Regex;

use crate::builds::manifest::Arch;
use crate::catalog::ComponentKind;

/// What a folder name says about a build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameGuess {
    pub version: String,
    /// "nts" or "ts" (PHP only).
    pub build: Option<String>,
    /// "vs17", "vc15", "VC11" (PHP only), as written in the name.
    pub toolset: Option<String>,
    pub arch: Option<Arch>,
}

/// Compiles one pattern. The patterns are fixed, so a failure is a programming error that
/// only turns guessing off for that component.
fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static PHP: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^php-(\d+\.\d+\.\d+)-(nts|ts)?-?Win32-(vc\d+|vs\d+)-(x64|x86)"));
static NODE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^node-v(\d+\.\d+\.\d+)-win-(x64|x86)"));
static MYSQL: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^mysql-(\d+\.\d+\.\d+)-win(x64|32)"));
static MARIADB: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^mariadb-(\d+\.\d+\.\d+)-win(x64|32)"));
static NGINX: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"(?i)^nginx-(\d+\.\d+\.\d+)"));
static APACHE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^httpd-(\d+\.\d+\.\d+)(?:.*-(win64|win32))?"));
static REDIS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^redis-(\d+\.\d+\.\d+)(?:.*-(x64|x86))?"));
/// The EDB zip name: "postgresql-18.7-1-windows-x64-binaries". PostgreSQL versions have two parts.
static POSTGRESQL: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^postgresql-(\d+\.\d+)(?:-\d+)?-windows-(x64)"));
/// A short name for a copied PostgreSQL folder: "postgresql-17.12", "pgsql 16.16".
static POSTGRESQL_SHORT: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^(?:postgresql|postgres|pgsql)[-_ ]?v?(\d+\.\d+)(?:$|[-_ ])"));
/// The MongoDB zip and its top folder: "mongodb-windows-x86_64-8.0.38",
/// "mongodb-win32-x86_64-windows-8.0.38".
static MONGODB: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"(?i)^mongodb-(?:windows|win32)-x86_64-(?:windows-)?(\d+\.\d+\.\d+)")
});
static MONGOSH: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^mongosh-(\d+\.\d+\.\d+)(?:-win32-(x64))?"));
static MONGODB_TOOLS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^mongodb-database-tools-windows-x86_64-(\d+\.\d+\.\d+)"));
/// The Git for Windows downloads: "Git-2.56.1.2-64-bit" (the full build), "PortableGit-2.56.1-64-bit",
/// "MinGit-2.56.1-64-bit". The fourth number is the Git for Windows release of that Git.
static GIT: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^(?:Portable|Min)?Git-(\d+\.\d+\.\d+(?:\.\d+)?)-(64|32)-bit"));
static TOOL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"(?i)^(?:bun|mailpit|composer|adminer|meilisearch)-v?(\d+\.\d+\.\d+)")
});
static CA_BUNDLE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^cacert-(\d{4}-\d{2}-\d{2})"));
/// A short name a person gives a copied folder: "php-8.4.14", "PHP 8.4.14", "node22.11.0",
/// "apache-2.4.62". The first word must be the component's own name.
static SHORT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)^(php|node|mysql|mariadb|mongodb|apache|httpd|nginx|redis|bun|mailpit|composer|adminer|git|meilisearch)[-_ ]?v?(\d+\.\d+\.\d+)(?:$|[-_ .])",
    )
});
/// A folder named after the bare version, as PenDevo installed before folder names were kept.
static BARE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"^(\d+\.\d+\.\d+|\d{4}-\d{2}-\d{2})$"));
static XDEBUG: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^php_xdebug-(\d+\.\d+\.\d+)-(\d+\.\d+)-"));
static COMPOSER_CONSTANT: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"const VERSION\s*=\s*'(\d+\.\d+\.\d+)'"));

/// Reads an architecture word from a name ("x64", "win64", "amd64", "x86", "win32").
fn arch_word(word: &str) -> Option<Arch> {
    match word.to_ascii_lowercase().as_str() {
        "x64" | "win64" | "amd64" => Some(Arch::X64),
        "x86" | "win32" | "32" => Some(Arch::X86),
        _ => None,
    }
}

/// Guesses what a build folder holds from its name.
///
/// * `kind` - the component, from the `bin` subfolder the folder is in.
/// * `name` - the folder name, such as "php-8.4.15-nts-Win32-vs17-x64".
///
/// Returns the guess, or `None` when the name says nothing usable.
pub fn guess_from_folder_name(kind: ComponentKind, name: &str) -> Option<NameGuess> {
    if let Some(bare) = BARE.as_ref()
        && bare.is_match(name)
    {
        return Some(NameGuess {
            version: name.to_owned(),
            build: None,
            toolset: None,
            arch: None,
        });
    }
    let regex = match kind {
        ComponentKind::Php => PHP.as_ref()?,
        ComponentKind::Node => NODE.as_ref()?,
        ComponentKind::Mysql => MYSQL.as_ref()?,
        ComponentKind::Mariadb => MARIADB.as_ref()?,
        ComponentKind::Nginx => NGINX.as_ref()?,
        ComponentKind::Apache => APACHE.as_ref()?,
        ComponentKind::Redis => REDIS.as_ref()?,
        ComponentKind::Postgresql => POSTGRESQL.as_ref()?,
        ComponentKind::Mongodb => MONGODB.as_ref()?,
        ComponentKind::Mongosh => MONGOSH.as_ref()?,
        ComponentKind::MongodbTools => MONGODB_TOOLS.as_ref()?,
        ComponentKind::Git => GIT.as_ref()?,
        ComponentKind::Bun
        | ComponentKind::Mailpit
        | ComponentKind::Composer
        | ComponentKind::Adminer
        | ComponentKind::Cloudflared
        | ComponentKind::Meilisearch => TOOL.as_ref()?,
        ComponentKind::CaBundle => CA_BUNDLE.as_ref()?,
    };
    let Some(captures) = regex.captures(name) else {
        return guess_from_short_name(kind, name);
    };
    let version = captures.get(1)?.as_str().to_owned();
    if kind == ComponentKind::Php {
        // A thread-safe build has no "ts" in its name: "php-8.4.15-Win32-vs17-x64".
        let build = match captures.get(2) {
            Some(build) => build.as_str().to_ascii_lowercase(),
            None => "ts".to_owned(),
        };
        return Some(NameGuess {
            version,
            build: Some(build),
            toolset: captures.get(3).map(|toolset| toolset.as_str().to_owned()),
            arch: captures.get(4).and_then(|arch| arch_word(arch.as_str())),
        });
    }
    let arch = match kind {
        ComponentKind::Mysql | ComponentKind::Mariadb => {
            match captures.get(2).map(|word| word.as_str()) {
                Some("x64") => Some(Arch::X64),
                Some("32") => Some(Arch::X86),
                _ => None,
            }
        }
        ComponentKind::Git => match captures.get(2).map(|word| word.as_str()) {
            Some("64") => Some(Arch::X64),
            Some("32") => Some(Arch::X86),
            _ => None,
        },
        _ => captures.get(2).and_then(|word| arch_word(word.as_str())),
    };
    Some(NameGuess {
        version,
        build: None,
        toolset: None,
        arch,
    })
}

/// Guesses the version from a short name such as "php-8.4.14", used when the name is not
/// the one the download had.
///
/// * `kind` - the component, from the `bin` subfolder.
/// * `name` - the folder name.
///
/// Returns the version alone, or `None` when the name does not start with the component's
/// name followed by a version.
fn guess_from_short_name(kind: ComponentKind, name: &str) -> Option<NameGuess> {
    if kind == ComponentKind::Postgresql {
        let captures = POSTGRESQL_SHORT.as_ref()?.captures(name)?;
        return Some(NameGuess {
            version: captures.get(1)?.as_str().to_owned(),
            build: None,
            toolset: None,
            arch: None,
        });
    }
    let captures = SHORT.as_ref()?.captures(name)?;
    let word = captures.get(1)?.as_str().to_ascii_lowercase();
    let belongs = match kind {
        ComponentKind::Php => word == "php",
        ComponentKind::Node => word == "node",
        ComponentKind::Mysql => word == "mysql",
        ComponentKind::Mariadb => word == "mariadb",
        ComponentKind::Apache => word == "apache" || word == "httpd",
        ComponentKind::Nginx => word == "nginx",
        ComponentKind::Redis => word == "redis",
        ComponentKind::Postgresql => false,
        ComponentKind::Mongodb => word == "mongodb",
        // "mongosh-2.14.3" already matches the download name.
        ComponentKind::Mongosh | ComponentKind::MongodbTools => false,
        ComponentKind::Bun => word == "bun",
        ComponentKind::Mailpit => word == "mailpit",
        ComponentKind::Composer => word == "composer",
        ComponentKind::Adminer => word == "adminer",
        ComponentKind::Cloudflared => word == "cloudflared",
        ComponentKind::Git => word == "git",
        ComponentKind::Meilisearch => word == "meilisearch",
        ComponentKind::CaBundle => false,
    };
    if !belongs {
        return None;
    }
    Some(NameGuess {
        version: captures.get(2)?.as_str().to_owned(),
        build: None,
        toolset: None,
        arch: None,
    })
}

/// Reads an Xdebug DLL name.
///
/// * `file_name` - such as "php_xdebug-3.4.7-8.4-nts-vs17-x86_64.dll".
///
/// Returns the Xdebug version and the PHP series it is built for: ("3.4.7", "8.4").
pub fn xdebug_from_file_name(file_name: &str) -> Option<(String, String)> {
    let captures = XDEBUG.as_ref()?.captures(file_name)?;
    Some((
        captures.get(1)?.as_str().to_owned(),
        captures.get(2)?.as_str().to_owned(),
    ))
}

/// Finds Composer's version in `composer.phar` without running it: the phar keeps
/// `const VERSION = '2.8.4';` as plain text.
///
/// * `phar` - the bytes of `composer.phar`.
///
/// Returns the version, if found.
pub fn composer_version_from_phar(phar: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(phar);
    let captures = COMPOSER_CONSTANT.as_ref()?.captures(&text)?;
    Some(captures.get(1)?.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guess(kind: ComponentKind, name: &str) -> Option<NameGuess> {
        guess_from_folder_name(kind, name)
    }

    #[test]
    fn php_names_give_version_build_toolset_and_arch() {
        let nts = guess(ComponentKind::Php, "php-8.5.12-nts-Win32-vs17-x64").unwrap();
        assert_eq!(nts.version, "8.5.12");
        assert_eq!(nts.build.as_deref(), Some("nts"));
        assert_eq!(nts.toolset.as_deref(), Some("vs17"));
        assert_eq!(nts.arch, Some(Arch::X64));

        let old = guess(ComponentKind::Php, "php-5.6.40-nts-Win32-VC11-x86").unwrap();
        assert_eq!(old.version, "5.6.40");
        assert_eq!(old.toolset.as_deref(), Some("VC11"));
        assert_eq!(old.arch, Some(Arch::X86));

        let thread_safe = guess(ComponentKind::Php, "php-8.4.15-Win32-vs17-x64").unwrap();
        assert_eq!(thread_safe.build.as_deref(), Some("ts"));

        assert_eq!(guess(ComponentKind::Php, "php84-custom-pecl"), None);
        assert_eq!(guess(ComponentKind::Php, "xampp"), None);
    }

    #[test]
    fn git_names_give_the_git_for_windows_release() {
        let full = guess(ComponentKind::Git, "Git-2.56.1.2-64-bit").unwrap();
        assert_eq!(
            (full.version.as_str(), full.arch),
            ("2.56.1.2", Some(Arch::X64))
        );
        let portable = guess(ComponentKind::Git, "PortableGit-2.55.0-64-bit").unwrap();
        assert_eq!(portable.version, "2.55.0");
        assert_eq!(
            guess(ComponentKind::Git, "git-2.54.0").unwrap().version,
            "2.54.0"
        );
        assert_eq!(guess(ComponentKind::Git, "git"), None);
    }

    #[test]
    fn other_components_follow_their_download_names() {
        let node = guess(ComponentKind::Node, "node-v24.11.1-win-x64").unwrap();
        assert_eq!(
            (node.version.as_str(), node.arch),
            ("24.11.1", Some(Arch::X64))
        );
        let node_x86 = guess(ComponentKind::Node, "node-v10.24.1-win-x86").unwrap();
        assert_eq!(node_x86.arch, Some(Arch::X86));

        let mysql = guess(ComponentKind::Mysql, "mysql-8.4.7-winx64").unwrap();
        assert_eq!(
            (mysql.version.as_str(), mysql.arch),
            ("8.4.7", Some(Arch::X64))
        );

        assert_eq!(
            guess(ComponentKind::Nginx, "nginx-1.30.8").unwrap().version,
            "1.30.8"
        );
        let apache = guess(ComponentKind::Apache, "httpd-2.4.65-250724-Win64-VS17").unwrap();
        assert_eq!(
            (apache.version.as_str(), apache.arch),
            ("2.4.65", Some(Arch::X64))
        );
        assert_eq!(
            guess(ComponentKind::Bun, "bun-v1.3.2").unwrap().version,
            "1.3.2"
        );
        assert_eq!(
            guess(ComponentKind::CaBundle, "cacert-2026-11-04")
                .unwrap()
                .version,
            "2026-11-04"
        );
        assert_eq!(guess(ComponentKind::Node, "my-node"), None);

        let postgresql = guess(
            ComponentKind::Postgresql,
            "postgresql-18.7-1-windows-x64-binaries",
        )
        .unwrap();
        assert_eq!(
            (postgresql.version.as_str(), postgresql.arch),
            ("18.7", Some(Arch::X64))
        );
        assert_eq!(
            guess(ComponentKind::Postgresql, "pgsql 16.16")
                .unwrap()
                .version,
            "16.16"
        );
        assert_eq!(guess(ComponentKind::Postgresql, "mysql-8.4.7-winx64"), None);

        for name in [
            "mongodb-windows-x86_64-8.0.38",
            "mongodb-win32-x86_64-windows-8.0.38",
            "mongodb-8.0.38",
        ] {
            assert_eq!(
                guess(ComponentKind::Mongodb, name).unwrap().version,
                "8.0.38",
                "{name}"
            );
        }
        let mongosh = guess(ComponentKind::Mongosh, "mongosh-2.14.3-win32-x64").unwrap();
        assert_eq!(
            (mongosh.version.as_str(), mongosh.arch),
            ("2.14.3", Some(Arch::X64))
        );
        assert_eq!(
            guess(
                ComponentKind::MongodbTools,
                "mongodb-database-tools-windows-x86_64-100.20.1"
            )
            .unwrap()
            .version,
            "100.20.1"
        );
        assert_eq!(
            guess(ComponentKind::MongodbTools, "mongodb-windows-x86_64-8.0.38"),
            None
        );
    }

    #[test]
    fn a_short_name_given_by_hand_still_says_the_version() {
        for (kind, name, version) in [
            (ComponentKind::Php, "php-8.4.14", "8.4.14"),
            (ComponentKind::Php, "PHP 8.5.1", "8.5.1"),
            (ComponentKind::Php, "php8.3.10-custom", "8.3.10"),
            (ComponentKind::Node, "node22.11.0", "22.11.0"),
            (ComponentKind::Node, "node-v24.1.0", "24.1.0"),
            (ComponentKind::Apache, "apache-2.4.62", "2.4.62"),
            (ComponentKind::Mysql, "mysql_8.0.40", "8.0.40"),
        ] {
            let guess = guess_from_folder_name(kind, name);
            assert_eq!(
                guess.map(|guess| guess.version).as_deref(),
                Some(version),
                "{name}"
            );
        }
        assert_eq!(
            guess_from_folder_name(ComponentKind::Php, "php84-custom-pecl"),
            None
        );
        assert_eq!(
            guess_from_folder_name(ComponentKind::Node, "php-8.4.14"),
            None
        );
        let full = guess_from_folder_name(ComponentKind::Php, "php-8.4.14-nts-Win32-vs17-x64");
        assert_eq!(
            full.and_then(|guess| guess.toolset).as_deref(),
            Some("vs17")
        );
    }

    #[test]
    fn a_bare_version_folder_from_older_pendevo_is_understood() {
        assert_eq!(
            guess(ComponentKind::Php, "8.4.15").unwrap().version,
            "8.4.15"
        );
        assert_eq!(guess(ComponentKind::Node, "24.11.1").unwrap().arch, None);
    }

    #[test]
    fn xdebug_file_names_give_the_php_series() {
        assert_eq!(
            xdebug_from_file_name("php_xdebug-3.4.7-8.4-nts-vs17-x86_64.dll"),
            Some(("3.4.7".to_owned(), "8.4".to_owned()))
        );
        assert_eq!(xdebug_from_file_name("php_opcache.dll"), None);
    }

    #[test]
    fn composer_keeps_its_version_as_text() {
        let phar =
            b"<?php class Composer { const VERSION = '2.8.4'; const BRANCH_ALIAS_VERSION = ''; }";
        assert_eq!(composer_version_from_phar(phar).as_deref(), Some("2.8.4"));
        assert_eq!(composer_version_from_phar(b"nothing here"), None);
    }
}
