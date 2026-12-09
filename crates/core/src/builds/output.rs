//! Reading what a program prints when asked for its version (design updates F, way a).
//! Each parser takes stdout and stderr together, because some programs (Nginx) print to
//! stderr.

use std::sync::LazyLock;

use regex::Regex;

use crate::builds::manifest::Arch;
use crate::catalog::ComponentKind;

/// What a version command printed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunInfo {
    pub version: String,
    /// "nts" or "ts" (PHP only).
    pub build: Option<String>,
    /// "vs17", "vs16", "vc15" (PHP only).
    pub toolset: Option<String>,
    pub arch: Option<Arch>,
    /// Set when the program is a look-alike PenDevo does not run, such as MariaDB.
    pub unsupported: Option<String>,
}

/// Compiles one of the version patterns below.
///
/// * `text` - the regular expression.
///
/// Returns the pattern, or `None` if it does not compile (the version then reads as unknown).
fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static PHP_VERSION: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"PHP (\d+\.\d+\.\d+)"));
static PHP_BUILD: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"\(\s*(NTS|ZTS|TS)?\s*(?:DEBUG\s*)?(?:Visual C\+\+ (\d{4}))?\s*(x64|x86)?\s*\)")
});
static APACHE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"Apache/(\d+\.\d+\.\d+)(?:\s*\((Win64|Win32)\))?"));
static NGINX: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"nginx/(\d+\.\d+\.\d+)"));
static MYSQL: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"Ver (\d+\.\d+\.\d+)\S*(?:\s+for\s+(Win64|Win32))?"));
static REDIS_VERSION: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"v=(\d+\.\d+\.\d+)"));
static REDIS_BITS: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"bits=(64|32)"));
static POSTGRESQL: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"\(PostgreSQL\) (\d+\.\d+)"));
static MONGODB: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"db version v(\d+\.\d+\.\d+)"));
static MONGODB_TOOLS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"mongodump version: (\d+\.\d+\.\d+)"));
static PLAIN: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"v?(\d+\.\d+\.\d+)"));
/// "git version 2.56.1.windows.2"; a Git that is not Git for Windows prints no ".windows.".
static GIT: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"git version (\d+\.\d+\.\d+)(?:\.windows\.(\d+))?"));
static COMPOSER: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"Composer (?:version )?(\d+\.\d+\.\d+)"));

/// Maps the Visual C++ year PHP prints to the toolset in its download name.
fn toolset_of_year(year: &str) -> Option<&'static str> {
    match year {
        "2022" => Some("vs17"),
        "2019" => Some("vs16"),
        "2017" => Some("vc15"),
        "2015" => Some("vc14"),
        "2012" => Some("vc11"),
        "2008" => Some("vc9"),
        _ => None,
    }
}

/// Drops ANSI colour codes, which Composer prints even into a file on some setups.
fn without_colours(text: &str) -> String {
    let mut clean = String::new();
    let mut in_escape = false;
    for character in text.chars() {
        if in_escape {
            if character.is_ascii_alphabetic() {
                in_escape = false;
            }
            continue;
        }
        if character == '\u{1b}' {
            in_escape = true;
            continue;
        }
        clean.push(character);
    }
    clean
}

/// Reads `php -n -v`: "PHP 8.4.15 (cli) (built: Nov 20 2025 17:00:00) (NTS Visual C++ 2022 x64)".
///
/// * `text` - stdout and stderr.
pub fn parse_php(text: &str) -> Option<RunInfo> {
    let first_line = text
        .lines()
        .find(|line| line.trim_start().starts_with("PHP "))?;
    let version = PHP_VERSION
        .as_ref()?
        .captures(first_line)?
        .get(1)?
        .as_str()
        .to_owned();
    let mut info = RunInfo {
        version,
        ..RunInfo::default()
    };
    // The last bracket holds the build: "(NTS Visual C++ 2022 x64)". PHP 5 prints none.
    if let Some(regex) = PHP_BUILD.as_ref() {
        for captures in regex.captures_iter(first_line) {
            let thread = captures.get(1).map(|thread| thread.as_str());
            let year = captures.get(2).map(|year| year.as_str());
            let arch = captures.get(3).map(|arch| arch.as_str());
            if thread.is_none() && year.is_none() && arch.is_none() {
                continue;
            }
            info.build = match thread {
                Some("NTS") => Some("nts".to_owned()),
                Some(_) => Some("ts".to_owned()),
                None => info.build,
            };
            if let Some(year) = year {
                info.toolset = toolset_of_year(year).map(|toolset| toolset.to_owned());
            }
            info.arch = match arch {
                Some("x64") => Some(Arch::X64),
                Some("x86") => Some(Arch::X86),
                _ => info.arch,
            };
        }
    }
    Some(info)
}

/// Reads `httpd -v`: "Server version: Apache/2.4.65 (Win64)".
///
/// * `text` - stdout and stderr.
pub fn parse_apache(text: &str) -> Option<RunInfo> {
    let captures = APACHE.as_ref()?.captures(text)?;
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        arch: match captures.get(2).map(|arch| arch.as_str()) {
            Some("Win64") => Some(Arch::X64),
            Some("Win32") => Some(Arch::X86),
            _ => None,
        },
        ..RunInfo::default()
    })
}

/// Reads `nginx -v`, which prints to stderr: "nginx version: nginx/1.30.8".
///
/// * `text` - stdout and stderr.
pub fn parse_nginx(text: &str) -> Option<RunInfo> {
    let captures = NGINX.as_ref()?.captures(text)?;
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        ..RunInfo::default()
    })
}

/// Reads `mysqld --version`: "mysqld  Ver 8.4.7 for Win64 on x86_64 (MySQL Community Server - GPL)".
/// MariaDB prints a look-alike line; in the mysql folder it is marked as the wrong component.
///
/// * `text` - stdout and stderr.
pub fn parse_mysql(text: &str) -> Option<RunInfo> {
    let unsupported = if text.contains("MariaDB") {
        Some("This is MariaDB: put it in the mariadb folder".to_owned())
    } else {
        None
    };
    parse_server_version(text, unsupported)
}

/// Reads `mariadbd --version`: "mariadbd  Ver 11.4.14-MariaDB for Win64 on AMD64 (MariaDB Server)".
/// A MySQL build in the mariadb folder is marked as the wrong component.
///
/// * `text` - stdout and stderr.
pub fn parse_mariadb(text: &str) -> Option<RunInfo> {
    let unsupported = if text.contains("MariaDB") {
        None
    } else {
        Some("This is not MariaDB: MySQL goes in the mysql folder".to_owned())
    };
    parse_server_version(text, unsupported)
}

/// Reads the version and architecture that MySQL and MariaDB servers print.
///
/// * `text` - stdout and stderr.
/// * `unsupported` - why the build cannot be used, if it cannot.
fn parse_server_version(text: &str, unsupported: Option<String>) -> Option<RunInfo> {
    let captures = MYSQL.as_ref()?.captures(text)?;
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        arch: match captures.get(2).map(|arch| arch.as_str()) {
            Some("Win64") => Some(Arch::X64),
            Some("Win32") => Some(Arch::X86),
            _ => None,
        },
        unsupported,
        ..RunInfo::default()
    })
}

/// Reads `redis-server --version`: "Redis server v=7.4.1 sha=00000000:0 malloc=jemalloc bits=64 build=…".
///
/// * `text` - stdout and stderr.
pub fn parse_redis(text: &str) -> Option<RunInfo> {
    let version = REDIS_VERSION
        .as_ref()?
        .captures(text)?
        .get(1)?
        .as_str()
        .to_owned();
    let arch = match REDIS_BITS
        .as_ref()
        .and_then(|regex| regex.captures(text))
        .and_then(|captures| captures.get(1))
        .map(|bits| bits.as_str())
    {
        Some("64") => Some(Arch::X64),
        Some("32") => Some(Arch::X86),
        _ => None,
    };
    Some(RunInfo {
        version,
        arch,
        ..RunInfo::default()
    })
}

/// Reads a bare version: `node -v` ("v24.11.1"), `bun --version` ("1.3.2") or
/// `mailpit version` ("mailpit v1.27.10 compiled with go1.24.5 on windows/amd64") or
/// `cloudflared --version` ("cloudflared version 2026.11.2 (built 2026-11-23-1310 UTC)").
///
/// * `text` - stdout and stderr.
pub fn parse_plain(text: &str) -> Option<RunInfo> {
    let captures = PLAIN.as_ref()?.captures(text)?;
    let arch = if text.contains("windows/amd64") {
        Some(Arch::X64)
    } else if text.contains("windows/386") {
        Some(Arch::X86)
    } else {
        None
    };
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        arch,
        ..RunInfo::default()
    })
}

/// Reads `node -p process.arch`: "x64" or "ia32".
///
/// * `text` - stdout and stderr.
pub fn parse_node_arch(text: &str) -> Option<Arch> {
    match text.trim() {
        "x64" => Some(Arch::X64),
        "ia32" | "x86" => Some(Arch::X86),
        _ => None,
    }
}

/// Reads `php composer.phar --version`: "Composer version 2.8.4 2024-12-11 11:57:47".
///
/// * `text` - stdout and stderr.
pub fn parse_composer(text: &str) -> Option<RunInfo> {
    let clean = without_colours(text);
    let captures = COMPOSER.as_ref()?.captures(&clean)?;
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        ..RunInfo::default()
    })
}

/// Reads `postgres --version`: "postgres (PostgreSQL) 18.7". PostgreSQL versions have two
/// parts. The EDB builds are all x64.
///
/// * `text` - stdout and stderr.
pub fn parse_postgresql(text: &str) -> Option<RunInfo> {
    let captures = POSTGRESQL.as_ref()?.captures(text)?;
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        ..RunInfo::default()
    })
}

/// Reads `mongod --version`: "db version v8.0.38" followed by the build info. The Windows
/// builds are all x64.
///
/// * `text` - stdout and stderr.
pub fn parse_mongodb(text: &str) -> Option<RunInfo> {
    let captures = MONGODB.as_ref()?.captures(text)?;
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        ..RunInfo::default()
    })
}

/// Reads `mongodump --version`: "mongodump version: 100.20.1" followed by the Go build.
///
/// * `text` - stdout and stderr.
pub fn parse_mongodb_tools(text: &str) -> Option<RunInfo> {
    let captures = MONGODB_TOOLS.as_ref()?.captures(text)?;
    Some(RunInfo {
        version: captures.get(1)?.as_str().to_owned(),
        ..RunInfo::default()
    })
}

/// Reads `git --version`: "git version 2.56.1.windows.2". The version is written the way Git
/// for Windows names its downloads: "2.56.1.2" for the second Windows release of Git 2.56.1, and
/// "2.56.1" for the first.
///
/// * `text` - stdout and stderr.
pub fn parse_git(text: &str) -> Option<RunInfo> {
    let captures = GIT.as_ref()?.captures(text)?;
    let git = captures.get(1)?.as_str();
    let version = match captures.get(2).map(|release| release.as_str()) {
        Some("1") | None => git.to_owned(),
        Some(release) => format!("{git}.{release}"),
    };
    Some(RunInfo {
        version,
        ..RunInfo::default()
    })
}

/// Reads the version output of any component.
///
/// * `kind` - the component that printed it.
/// * `text` - stdout and stderr.
///
/// Returns what it says, or `None` when no version is in it.
pub fn parse(kind: ComponentKind, text: &str) -> Option<RunInfo> {
    match kind {
        ComponentKind::Php => parse_php(text),
        ComponentKind::Apache => parse_apache(text),
        ComponentKind::Nginx => parse_nginx(text),
        ComponentKind::Mysql => parse_mysql(text),
        ComponentKind::Mariadb => parse_mariadb(text),
        ComponentKind::Redis => parse_redis(text),
        ComponentKind::Postgresql => parse_postgresql(text),
        ComponentKind::Mongodb => parse_mongodb(text),
        ComponentKind::MongodbTools => parse_mongodb_tools(text),
        // mongosh prints the bare version: "2.14.3"; Meilisearch "meilisearch 1.59.0".
        ComponentKind::Node
        | ComponentKind::Bun
        | ComponentKind::Mailpit
        | ComponentKind::Cloudflared
        | ComponentKind::Meilisearch
        | ComponentKind::Mongosh => parse_plain(text),
        ComponentKind::Composer => parse_composer(text),
        ComponentKind::Git => parse_git(text),
        ComponentKind::CaBundle | ComponentKind::Adminer => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_prints_version_thread_safety_compiler_and_arch() {
        let text = "PHP 8.4.15 (cli) (built: Nov 20 2025 17:00:00) (NTS Visual C++ 2022 x64)\r\nCopyright (c) The PHP Group\r\nZend Engine v4.4.15";
        let info = parse_php(text).unwrap();
        assert_eq!(info.version, "8.4.15");
        assert_eq!(info.build.as_deref(), Some("nts"));
        assert_eq!(info.toolset.as_deref(), Some("vs17"));
        assert_eq!(info.arch, Some(Arch::X64));

        let thread_safe =
            parse_php("PHP 8.3.14 (cli) (built: Nov 19 2024 15:00:00) (ZTS Visual C++ 2019 x86)")
                .unwrap();
        assert_eq!(thread_safe.build.as_deref(), Some("ts"));
        assert_eq!(thread_safe.toolset.as_deref(), Some("vs16"));
        assert_eq!(thread_safe.arch, Some(Arch::X86));

        let php74 =
            parse_php("PHP 7.4.33 (cli) (built: Nov  2 2022 16:00:55) ( NTS Visual C++ 2017 x64 )")
                .unwrap();
        assert_eq!(
            (php74.version.as_str(), php74.toolset.as_deref()),
            ("7.4.33", Some("vc15"))
        );

        let php56 = parse_php(
            "PHP 5.6.40 (cli) (built: Jan  9 2019 14:31:59)\nCopyright (c) 1997-2016 The PHP Group",
        )
        .unwrap();
        assert_eq!(php56.version, "5.6.40");
        assert_eq!((php56.build, php56.arch), (None, None));

        let cgi = parse_php(
            "PHP 8.5.0 (cgi-fcgi) (built: Nov 18 2025 10:00:00) (NTS Visual C++ 2022 x64)",
        )
        .unwrap();
        assert_eq!(cgi.version, "8.5.0");
        assert_eq!(parse_php("php: command not found"), None);
    }

    #[test]
    fn web_servers_and_databases() {
        let apache = parse_apache(
            "Server version: Apache/2.4.65 (Win64)\nApache Lounge VS17 Server built:   Jul 24 2025",
        )
        .unwrap();
        assert_eq!(
            (apache.version.as_str(), apache.arch),
            ("2.4.65", Some(Arch::X64))
        );
        assert_eq!(
            parse_nginx("nginx version: nginx/1.30.8\n")
                .unwrap()
                .version,
            "1.30.8"
        );

        let mysql = parse_mysql("D:\\PenDevo\\data\\bin\\mysql\\mysql-8.4.7-winx64\\bin\\mysqld.exe  Ver 8.4.7 for Win64 on x86_64 (MySQL Community Server - GPL)").unwrap();
        assert_eq!(
            (mysql.version.as_str(), mysql.arch),
            ("8.4.7", Some(Arch::X64))
        );
        assert_eq!(mysql.unsupported, None);

        let mariadb = parse_mysql(
            "mysqld  Ver 10.11.6-MariaDB for Win64 on AMD64 (mariadb.org binary distribution)",
        )
        .unwrap();
        assert_eq!(mariadb.version, "10.11.6");
        assert_eq!(
            mariadb.unsupported.as_deref(),
            Some("This is MariaDB: put it in the mariadb folder")
        );

        let mariadb =
            parse_mariadb("mariadbd  Ver 11.4.14-MariaDB for Win64 on AMD64 (MariaDB Server)")
                .unwrap();
        assert_eq!(
            (mariadb.version.as_str(), mariadb.arch, mariadb.unsupported),
            ("11.4.14", Some(Arch::X64), None)
        );

        let redis = parse_redis(
            "Redis server v=7.4.1 sha=00000000:0 malloc=jemalloc-5.3.0 bits=64 build=a1b2",
        )
        .unwrap();
        assert_eq!(
            (redis.version.as_str(), redis.arch),
            ("7.4.1", Some(Arch::X64))
        );

        assert_eq!(
            parse(ComponentKind::Postgresql, "postgres (PostgreSQL) 18.7\r\n")
                .unwrap()
                .version,
            "18.7"
        );
        assert_eq!(parse_postgresql("postgres: command not found"), None);

        let mongod = "db version v8.0.38\r\nBuild Info: {\r\n    \"version\": \"8.0.38\",\r\n}";
        assert_eq!(
            parse(ComponentKind::Mongodb, mongod).unwrap().version,
            "8.0.38"
        );
        assert_eq!(
            parse(ComponentKind::Mongosh, "2.14.3\n").unwrap().version,
            "2.14.3"
        );
        let mongodump = "mongodump version: 100.20.1\ngit version: 99fd6bc\nGo version: go1.27.3\n";
        assert_eq!(
            parse(ComponentKind::MongodbTools, mongodump)
                .unwrap()
                .version,
            "100.20.1"
        );
        assert_eq!(parse_mongodb("mongod: not found"), None);
    }

    #[test]
    fn git_versions_follow_the_download_names() {
        assert_eq!(
            parse(ComponentKind::Git, "git version 2.56.1.windows.2\n")
                .unwrap()
                .version,
            "2.56.1.2"
        );
        assert_eq!(
            parse_git("git version 2.56.1.windows.1").unwrap().version,
            "2.56.1"
        );
        assert_eq!(
            parse_git("git version 2.18.0.windows.1").unwrap().version,
            "2.18.0"
        );
        assert_eq!(parse_git("git version 2.47.0").unwrap().version, "2.47.0");
        assert_eq!(parse_git("'git' is not recognized"), None);
    }

    #[test]
    fn javascript_tools_and_composer() {
        assert_eq!(
            parse(ComponentKind::Node, "v24.11.1\r\n").unwrap().version,
            "24.11.1"
        );
        assert_eq!(parse_node_arch("ia32\n"), Some(Arch::X86));
        assert_eq!(parse_node_arch("x64"), Some(Arch::X64));
        assert_eq!(
            parse(ComponentKind::Bun, "1.3.2\n").unwrap().version,
            "1.3.2"
        );
        let mailpit = parse(
            ComponentKind::Mailpit,
            "mailpit v1.27.10 compiled with go1.24.5 on windows/amd64",
        )
        .unwrap();
        assert_eq!(
            (mailpit.version.as_str(), mailpit.arch),
            ("1.27.10", Some(Arch::X64))
        );
        let cloudflared = parse(
            ComponentKind::Cloudflared,
            "cloudflared version 2026.11.2 (built 2026-11-23-1310 UTC)\r\n",
        )
        .unwrap();
        assert_eq!(cloudflared.version, "2026.11.2");
        let composer = parse_composer("\u{1b}[32mComposer\u{1b}[39m version \u{1b}[33m2.8.4\u{1b}[39m 2024-12-11 11:57:47\nPHP version 8.4.15").unwrap();
        assert_eq!(composer.version, "2.8.4");
        assert_eq!(parse(ComponentKind::Nginx, ""), None);
    }
}
