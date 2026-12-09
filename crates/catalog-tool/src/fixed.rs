//! The five components PenDevo does not refresh in the app (Apache, Nginx, MySQL, PostgreSQL
//! and the CA bundle): the newest build of each line the catalog offers, read from the download
//! pages, downloaded and pinned. Where the source publishes a SHA-256 (Apache Lounge, EDB,
//! curl.se) the download must match it; Nginx and MySQL publish none, so PenDevo computes it.
//!
//! MySQL's download pages answer programs with HTTP 403, so its versions are found on the CDN
//! itself: the next patch numbers of each line are asked for there.

use std::sync::LazyLock;

use pendevo_core::catalog::{ComponentKind, Release, compare_versions};
use regex::Regex;

use crate::catalog_doc::{CatalogDoc, describe};
use crate::net::{LinkState, Net};
use crate::patterns::pattern;
use crate::pin::pin;
use crate::report::Report;

/// Apache Lounge's download page.
pub const APACHE_PAGE: &str = "https://www.apachelounge.com/download/";
/// nginx.org's download page.
pub const NGINX_PAGE: &str = "https://nginx.org/en/download.html";
/// EDB's page of PostgreSQL binaries.
pub const EDB_PAGE: &str = "https://www.enterprisedb.com/download-postgresql-binaries";
/// curl.se's page of CA bundles.
pub const CA_PAGE: &str = "https://curl.se/docs/caextract.html";

/// How many patch numbers after the pinned one are asked for on the MySQL CDN.
const MYSQL_LOOKAHEAD: u32 = 6;

/// The newest Win64 build on Apache Lounge's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApacheBuild {
    /// "2.4.71".
    pub version: String,
    /// Apache Lounge's build day, "261112".
    pub build_day: String,
    /// "VS18".
    pub toolset: String,
    pub url: String,
}

static APACHE_ZIP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"href="(/download/(VS\d+)/binaries/httpd-(\d+\.\d+\.\d+)-(\d{6})-Win64-VS\d+\.zip)""#)
});

/// Reads Apache Lounge's download page: the first Win64 build listed.
///
/// * `html` - the page.
pub fn parse_apache_page(html: &str) -> Result<ApacheBuild, String> {
    let captures = APACHE_ZIP
        .captures(html)
        .ok_or("Apache Lounge's download page has no httpd Win64 zip any more")?;
    Ok(ApacheBuild {
        version: captures[3].to_owned(),
        build_day: captures[4].to_owned(),
        toolset: captures[2].to_owned(),
        url: format!("https://www.apachelounge.com{}", &captures[1]),
    })
}

/// Reads the SHA-256 from Apache Lounge's checksum file ("SHA256-Checksum for: <file>:" and
/// the hash on the next line).
///
/// * `text` - the checksum file.
pub fn parse_apache_checksums(text: &str) -> Result<String, String> {
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim_start().starts_with("SHA256-Checksum") {
            for next in lines.by_ref() {
                let hash = next.trim();
                if hash.is_empty() {
                    continue;
                }
                if is_sha256(hash) {
                    return Ok(hash.to_ascii_lowercase());
                }
                break;
            }
        }
    }
    Err("Apache Lounge's checksum file has no SHA-256".to_owned())
}

/// Returns whether a text is 64 hex characters.
fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|character| character.is_ascii_hexdigit())
}

/// Reads a `.sha256` file ("hash  file" or the hash alone): the first 64-hex word.
///
/// * `text` - the file.
pub fn parse_sha256_file(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|word| is_sha256(word))
        .map(str::to_ascii_lowercase)
}

static NGINX_ZIP: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"href="/download/nginx-(\d+\.\d+\.\d+)\.zip""#));

/// Reads nginx.org's download page: the Windows zip of the mainline, the stable and the newest
/// legacy version, labelled as the catalog labels them.
///
/// * `html` - the page.
///
/// Returns ("mainline" | "stable" | "legacy", version) in that order.
pub fn parse_nginx_page(html: &str) -> Result<Vec<(String, String)>, String> {
    let headings = [
        ("mainline", "Mainline version"),
        ("stable", "Stable version"),
        ("legacy", "Legacy versions"),
    ];
    let mut starts = Vec::new();
    for (label, heading) in headings {
        let start = html
            .find(heading)
            .ok_or_else(|| format!("nginx.org's download page has no \"{heading}\" section"))?;
        starts.push((label, start));
    }
    let mut found = Vec::new();
    for (position, (label, start)) in starts.iter().enumerate() {
        let end = starts
            .get(position + 1)
            .map(|(_, next)| *next)
            .unwrap_or(html.len());
        let section = html.get(*start..end.max(*start)).unwrap_or_default();
        let version = NGINX_ZIP
            .captures(section)
            .map(|captures| captures[1].to_owned())
            .ok_or_else(|| {
                format!("nginx.org's download page lists no Windows zip under {label}")
            })?;
        found.push(((*label).to_owned(), version));
    }
    Ok(found)
}

/// One Windows x64 binaries zip on EDB's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdbBuild {
    /// "19.0".
    pub version: String,
    /// EDB's build number of that version (the 3 of "19.0-3").
    pub build: u32,
    pub zip_url: String,
    pub sha256_url: String,
}

static EDB_SHA256: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(https://get\.enterprisedb\.com/postgresql/postgresql-(\d+\.\d+)-(\d+)-windows-x64-binaries\.zip)\.sha256"#,
    )
});

/// Reads EDB's binaries page: every Windows x64 zip with a checksum link.
///
/// * `html` - the page.
pub fn parse_edb_page(html: &str) -> Result<Vec<EdbBuild>, String> {
    let mut builds: Vec<EdbBuild> = Vec::new();
    for captures in EDB_SHA256.captures_iter(html) {
        let build = EdbBuild {
            version: captures[2].to_owned(),
            build: captures[3].parse().unwrap_or(0),
            zip_url: captures[1].to_owned(),
            sha256_url: format!("{}.sha256", &captures[1]),
        };
        if !builds.contains(&build) {
            builds.push(build);
        }
    }
    if builds.is_empty() {
        return Err(
            "EDB's binaries page lists no Windows x64 zip with a checksum any more".to_owned(),
        );
    }
    Ok(builds)
}

/// Returns the newest EDB build of one major version.
///
/// * `builds` - the page's builds.
/// * `major` - "18".
pub fn newest_edb(builds: &[EdbBuild], major: &str) -> Option<EdbBuild> {
    builds
        .iter()
        .filter(|build| build.version.split('.').next() == Some(major))
        .max_by(|first, second| {
            compare_versions(&first.version, &second.version).then(first.build.cmp(&second.build))
        })
        .cloned()
}

static CA_FILE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"/ca/cacert-(\d{4}-\d{2}-\d{2})\.pem""#));

/// Reads curl.se's CA page: the day of the newest dated bundle.
///
/// * `html` - the page.
pub fn parse_ca_page(html: &str) -> Result<String, String> {
    CA_FILE
        .captures_iter(html)
        .map(|captures| captures[1].to_owned())
        .max()
        .ok_or_else(|| "curl.se's CA page lists no dated cacert-YYYY-MM-DD.pem any more".to_owned())
}

/// Returns the CDN addresses of a MySQL zip: the current downloads, then the archive.
///
/// * `version` - "8.4.14".
pub fn mysql_urls(version: &str) -> Vec<String> {
    let series = pendevo_core::builds::series(version);
    vec![
        format!("https://cdn.mysql.com/Downloads/MySQL-{series}/mysql-{version}-winx64.zip"),
        format!("https://cdn.mysql.com/archives/mysql-{series}/mysql-{version}-winx64.zip"),
    ]
}

/// Returns the next patch versions of a version: "8.4.14" .. "8.4.19" for "8.4.13".
///
/// * `version` - the pinned version.
/// * `count` - how many.
pub fn next_patches(version: &str, count: u32) -> Vec<String> {
    let parts: Vec<&str> = version.split('.').collect();
    let Some(patch) = parts.get(2).and_then(|part| part.parse::<u32>().ok()) else {
        return Vec::new();
    };
    (1..=count)
        .map(|step| format!("{}.{}.{}", parts[0], parts[1], patch + step))
        .collect()
}

/// Updates the five fixed components; a page that cannot be read is an error in the report.
///
/// * `net` - the network.
/// * `document` - the catalog.
/// * `report` - where changes and errors go.
pub fn update(net: &Net, document: &mut CatalogDoc, report: &mut Report) {
    let known = document.clone();
    let names = ["Apache", "Nginx", "MySQL", "PostgreSQL", "CA bundle"];
    for name in names {
        eprintln!("checking {name}");
        let result = match name {
            "Apache" => update_apache(net, &known, document, report),
            "Nginx" => update_nginx(net, &known, document, report),
            "MySQL" => update_mysql(net, &known, document, report),
            "PostgreSQL" => update_postgresql(net, &known, document, report),
            _ => update_ca_bundle(net, &known, document, report),
        };
        if let Err(message) = result {
            report.error(format!("{name}: {message}"));
        }
    }
}

/// Returns the entries of a component as (place, release), newest first.
fn entries(document: &CatalogDoc, kind: ComponentKind) -> Vec<(usize, Release)> {
    let mut list: Vec<(usize, Release)> = Vec::new();
    for index in document.indexes_of(kind) {
        if let Ok(release) = document.release_at(index) {
            list.push((index, release));
        }
    }
    list.sort_by(|first, second| compare_versions(&second.1.version, &first.1.version));
    list
}

fn update_apache(
    net: &Net,
    known: &CatalogDoc,
    document: &mut CatalogDoc,
    report: &mut Report,
) -> Result<(), String> {
    let build = parse_apache_page(&net.text(APACHE_PAGE)?)?;
    let Some((index, template)) = entries(document, ComponentKind::Apache).into_iter().next()
    else {
        return Err("the catalog has no Apache entry to follow".to_owned());
    };
    if template.urls.first() == Some(&build.url) {
        return Ok(());
    }
    let official = parse_apache_checksums(&net.text(&format!("{}.txt", build.url))?)?;
    let mut release = template;
    release.version = build.version.clone();
    release.build = format!(
        "Win64 {} (Apache Lounge {})",
        build.toolset, build.build_day
    );
    release.urls = vec![build.url];
    pin(net, known, &mut release, Some(&official))?;
    document.replace(index, &release, report);
    Ok(())
}

fn update_nginx(
    net: &Net,
    known: &CatalogDoc,
    document: &mut CatalogDoc,
    report: &mut Report,
) -> Result<(), String> {
    let lines = parse_nginx_page(&net.text(NGINX_PAGE)?)?;
    for (label, version) in lines {
        let current = entries(document, ComponentKind::Nginx)
            .into_iter()
            .find(|(_, release)| release.build == label);
        if current
            .as_ref()
            .is_some_and(|(_, release)| release.version == version)
        {
            continue;
        }
        let template = match &current {
            Some((_, release)) => release.clone(),
            None => match entries(document, ComponentKind::Nginx).into_iter().next() {
                Some((_, release)) => release,
                None => return Err("the catalog has no Nginx entry to follow".to_owned()),
            },
        };
        let mut release = template;
        release.version = version.clone();
        release.build = label;
        release.urls = vec![format!("https://nginx.org/download/nginx-{version}.zip")];
        pin(net, known, &mut release, None)?;
        match current {
            Some((index, _)) => document.replace(index, &release, report),
            None => document.put(&release, report),
        }
    }
    Ok(())
}

fn update_mysql(
    net: &Net,
    known: &CatalogDoc,
    document: &mut CatalogDoc,
    report: &mut Report,
) -> Result<(), String> {
    for (_, template) in entries(document, ComponentKind::Mysql) {
        let mut newest: Option<String> = None;
        let mut answered = false;
        for version in next_patches(&template.version, MYSQL_LOOKAHEAD) {
            for url in mysql_urls(&version) {
                match net.link_state(&url) {
                    LinkState::Alive => {
                        answered = true;
                        newest = Some(version.clone());
                        break;
                    }
                    LinkState::Dead(_) => answered = true,
                    LinkState::Unknown(_) => {}
                }
            }
        }
        if !answered {
            return Err(format!(
                "cdn.mysql.com did not answer for the versions after {}",
                template.version
            ));
        }
        let Some(version) = newest else {
            continue;
        };
        let mut release = template.clone();
        release.version = version.clone();
        release.urls = mysql_urls(&version);
        pin(net, known, &mut release, None)?;
        if let Some(index) = document.find(ComponentKind::Mysql, &template.version, template.arch) {
            document.replace(index, &release, report);
        }
    }
    Ok(())
}

fn update_postgresql(
    net: &Net,
    known: &CatalogDoc,
    document: &mut CatalogDoc,
    report: &mut Report,
) -> Result<(), String> {
    let builds = parse_edb_page(&net.text(EDB_PAGE)?)?;
    let current = entries(document, ComponentKind::Postgresql);
    let mut majors: Vec<u32> = Vec::new();
    for (_, template) in current {
        let major = template
            .version
            .split('.')
            .next()
            .unwrap_or_default()
            .to_owned();
        majors.push(major.parse().unwrap_or(0));
        let Some(build) = newest_edb(&builds, &major) else {
            report.gone_lines.push(format!(
                "{}: EDB's page no longer lists PostgreSQL {major}",
                describe(&template)
            ));
            continue;
        };
        if template.urls.first() == Some(&build.zip_url) {
            continue;
        }
        let official = parse_sha256_file(&net.text(&build.sha256_url)?)
            .ok_or_else(|| format!("{} holds no SHA-256", build.sha256_url))?;
        let mut release = template.clone();
        release.version = build.version.clone();
        release.urls = vec![build.zip_url];
        pin(net, known, &mut release, Some(&official))?;
        if let Some(index) =
            document.find(ComponentKind::Postgresql, &template.version, template.arch)
        {
            document.replace(index, &release, report);
        }
    }
    let newest_offered = majors.iter().copied().max().unwrap_or(0);
    let mut seen: Vec<String> = Vec::new();
    for build in &builds {
        let major: u32 = build
            .version
            .split('.')
            .next()
            .unwrap_or_default()
            .parse()
            .unwrap_or(0);
        let line = format!("PostgreSQL {major} (EDB offers {})", build.version);
        if major > newest_offered && !seen.contains(&line) {
            seen.push(line);
        }
    }
    report.new_lines.extend(seen);
    Ok(())
}

fn update_ca_bundle(
    net: &Net,
    known: &CatalogDoc,
    document: &mut CatalogDoc,
    report: &mut Report,
) -> Result<(), String> {
    let day = parse_ca_page(&net.text(CA_PAGE)?)?;
    let Some((index, template)) = entries(document, ComponentKind::CaBundle)
        .into_iter()
        .next()
    else {
        return Err("the catalog has no CA bundle entry to follow".to_owned());
    };
    if template.version == day {
        return Ok(());
    }
    let url = format!("https://curl.se/ca/cacert-{day}.pem");
    let official = parse_sha256_file(&net.text(&format!("{url}.sha256"))?)
        .ok_or_else(|| format!("{url}.sha256 holds no SHA-256"))?;
    let mut release = template;
    release.version = day;
    release.urls = vec![url];
    pin(net, known, &mut release, Some(&official))?;
    document.replace(index, &release, report);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const APACHE: &str = include_str!("../samples/apachelounge-download.html");
    const APACHE_SUMS: &str = include_str!("../samples/apachelounge-checksums.txt");
    const NGINX: &str = include_str!("../samples/nginx-download.html");
    const EDB: &str = include_str!("../samples/edb-binaries.html");
    const CA: &str = include_str!("../samples/curl-caextract.html");

    #[test]
    fn apache_lounge_gives_the_newest_win64_build_and_its_sha256() {
        let build = parse_apache_page(APACHE).unwrap();
        assert_eq!(build.version, "2.4.71");
        assert_eq!(build.build_day, "261112");
        assert_eq!(build.toolset, "VS18");
        assert_eq!(
            build.url,
            "https://www.apachelounge.com/download/VS18/binaries/httpd-2.4.71-261112-Win64-VS18.zip"
        );
        assert_eq!(
            parse_apache_checksums(APACHE_SUMS).unwrap(),
            "44961a929dff16b767b3adbcea55760a942a00239b2891dc55806be34029e1fc"
        );
        assert!(parse_apache_page("<html>moved</html>").is_err());
        assert!(parse_apache_checksums("SHA1-Checksum for: x:\nABCD\n").is_err());
    }

    #[test]
    fn nginx_gives_mainline_stable_and_the_newest_legacy() {
        let lines = parse_nginx_page(NGINX).unwrap();
        assert_eq!(
            lines,
            vec![
                ("mainline".to_owned(), "1.31.10".to_owned()),
                ("stable".to_owned(), "1.30.8".to_owned()),
                ("legacy".to_owned(), "1.28.3".to_owned()),
            ]
        );
        let error = parse_nginx_page("<h4>Mainline version</h4>").unwrap_err();
        assert!(error.contains("Stable version"), "{error}");
    }

    #[test]
    fn edb_gives_each_build_with_its_checksum_link() {
        let builds = parse_edb_page(EDB).unwrap();
        let newest_19 = newest_edb(&builds, "19").unwrap();
        assert_eq!(newest_19.version, "19.0");
        assert_eq!(newest_19.build, 3);
        assert_eq!(
            newest_19.zip_url,
            "https://get.enterprisedb.com/postgresql/postgresql-19.0-3-windows-x64-binaries.zip"
        );
        assert!(newest_19.sha256_url.ends_with(".zip.sha256"));
        assert_eq!(newest_edb(&builds, "14").unwrap().build, 2);
        assert!(newest_edb(&builds, "9").is_none());
        assert_eq!(
            parse_sha256_file("07ACCCB9605C7A2DEBB32B3E4067334A8B5D34247F1E0028DA29C20CB3C0FA42  postgresql-19.0-3-windows-x64-binaries.zip\n").as_deref(),
            Some("07acccb9605c7a2debb32b3e4067334a8b5d34247f1e0028da29c20cb3c0fa42")
        );
        assert!(parse_edb_page("<html></html>").is_err());
    }

    #[test]
    fn curl_gives_the_newest_dated_bundle() {
        assert_eq!(parse_ca_page(CA).unwrap(), "2026-12-03");
        assert!(parse_ca_page("<a href=\"/ca/cacert.pem\">").is_err());
    }

    #[test]
    fn mysql_is_asked_for_on_the_cdn_by_patch_number() {
        assert_eq!(
            mysql_urls("8.4.14"),
            vec![
                "https://cdn.mysql.com/Downloads/MySQL-8.4/mysql-8.4.14-winx64.zip",
                "https://cdn.mysql.com/archives/mysql-8.4/mysql-8.4.14-winx64.zip",
            ]
        );
        assert_eq!(next_patches("5.7.44", 2), vec!["5.7.45", "5.7.46"]);
        assert!(next_patches("8.4", 2).is_empty());
    }
}
