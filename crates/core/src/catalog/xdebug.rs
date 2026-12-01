//! Xdebug per project (spec: "Xdebug per project"): finds the DLL that matches a PHP build
//! (version, NTS, x64, compiler) on xdebug.org, downloads it once per PHP version into
//! `bin\php\<version>\ext\`, and checks its SHA-256.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::catalog::compare_versions;
use crate::catalog::download::{DownloadError, Downloader};
use crate::catalog::verify::sha256_file;

/// The page that lists every Xdebug DLL with its SHA-256.
pub const DOWNLOAD_PAGE: &str = "https://xdebug.org/download";
/// Where the files on that page live.
const FILES: &str = "https://xdebug.org/files/";
/// Used when the page cannot be read: Xdebug 3.5.3, NTS x86_64, checked on 2026-12-01.
const BUILT_IN_VERSION: &str = "3.5.3";
const BUILT_IN: [(&str, &str, &str); 5] = [
    (
        "8.1",
        "vs16",
        "15bb3abcd0755af8378550793bcf7603636add31dc4a04d24bfd2a1f764399b4",
    ),
    (
        "8.2",
        "vs16",
        "b449eda7eeefc80c651fac334582c5f0877cd72cfe55fc1c5f0f98bf6a4edb94",
    ),
    (
        "8.3",
        "vs16",
        "4c80487592484c36d21a7006a53738dfc07884fc6867720ddc5c11559371cdce",
    ),
    (
        "8.4",
        "vs17",
        "a94d4fcfe4086a300b2decaf7c04e59f4981aa5e56992d48b55c5e49dfd9b9ee",
    ),
    (
        "8.5",
        "vs17",
        "0a0d52bf276dad7e5f90ac30a5110b3119d291b20c118be0cb7f5752064f1811",
    ),
];

/// One Xdebug DLL for one PHP series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdebugBuild {
    /// The Xdebug version, such as "3.5.3".
    pub version: String,
    /// Such as `php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll`.
    pub file_name: String,
    pub url: String,
    /// Lower-case hex.
    pub sha256: String,
}

/// Errors of the Xdebug download.
#[derive(Debug, thiserror::Error)]
pub enum XdebugError {
    #[error("There is no Xdebug build for PHP {php} on xdebug.org.")]
    NoBuild { php: String },
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error("The Xdebug download does not match its SHA-256 (expected {expected}, got {actual}).")]
    Checksum { expected: String, actual: String },
    #[error("Cannot {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Returns the PHP series of a version, "8.4" for "8.4.15".
///
/// * `php` - the PHP version.
pub fn php_series(php: &str) -> String {
    let parts: Vec<&str> = php.split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[0], parts[1])
    } else {
        php.to_owned()
    }
}

/// Finds the newest stable NTS x64 DLL for a PHP series on the download page. Each link
/// carries the SHA-256 in its title.
///
/// * `html` - the download page.
/// * `series` - the PHP series, such as "8.4".
///
/// Returns the build, or `None` when the page lists none.
pub fn parse_download_page(html: &str, series: &str) -> Option<XdebugBuild> {
    let mut best: Option<XdebugBuild> = None;
    for piece in html.split("<a ").skip(1) {
        let Some(tag_end) = piece.find('>') else {
            continue;
        };
        let tag = &piece[..tag_end];
        let Some(file_name) = attribute(tag, "href")
            .and_then(|href| href.strip_prefix("/files/").map(|name| name.to_owned()))
        else {
            continue;
        };
        let Some(rest) = file_name.strip_prefix("php_xdebug-") else {
            continue;
        };
        let marker = format!("-{series}-nts-");
        let Some(position) = rest.find(&marker) else {
            continue;
        };
        if !file_name.ends_with("-x86_64.dll") {
            continue;
        }
        let version = &rest[..position];
        // Only releases: no alpha, beta or RC.
        let is_release = version
            .chars()
            .all(|character| character.is_ascii_digit() || character == '.');
        if !is_release {
            continue;
        }
        let Some(title) = attribute(tag, "title") else {
            continue;
        };
        let hash: String = title
            .chars()
            .filter(|character| character.is_ascii_hexdigit())
            .collect::<String>()
            .to_lowercase();
        // The title is "SHA256:&nbsp;<hex>": the hash is the last 64 hex digits.
        if hash.len() < 64 {
            continue;
        }
        let sha256 = hash[hash.len() - 64..].to_owned();
        let newer = match &best {
            Some(found) => compare_versions(version, &found.version) == std::cmp::Ordering::Greater,
            None => true,
        };
        if newer {
            best = Some(XdebugBuild {
                version: version.to_owned(),
                url: format!("{FILES}{file_name}"),
                file_name,
                sha256,
            });
        }
    }
    best
}

/// Reads one attribute of an HTML tag, quoted with " or '.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let start = tag.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[start..];
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let value = &rest[1..];
    let end = value.find(quote)?;
    Some(value[..end].to_owned())
}

/// Returns the built-in build for a PHP series, used when the page cannot be read.
///
/// * `series` - the PHP series.
pub fn built_in(series: &str) -> Option<XdebugBuild> {
    for (php, compiler, sha256) in BUILT_IN {
        if php == series {
            let file_name =
                format!("php_xdebug-{BUILT_IN_VERSION}-{php}-nts-{compiler}-x86_64.dll");
            return Some(XdebugBuild {
                version: BUILT_IN_VERSION.to_owned(),
                url: format!("{FILES}{file_name}"),
                file_name,
                sha256: sha256.to_owned(),
            });
        }
    }
    None
}

/// Returns the Xdebug DLL already downloaded for a PHP version, the newest when there are
/// several.
///
/// * `php_dir` - `bin\php\<version>`.
pub fn installed_dll(php_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(php_dir.join("ext")).ok()?;
    let mut best: Option<(String, PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let Some(rest) = name.strip_prefix("php_xdebug-") else {
            continue;
        };
        if !name.ends_with(".dll") {
            continue;
        }
        let version = rest.split('-').next().unwrap_or_default().to_owned();
        let newer = match &best {
            Some((found, _)) => compare_versions(&version, found) == std::cmp::Ordering::Greater,
            None => true,
        };
        if newer {
            best = Some((version, entry.path()));
        }
    }
    best.map(|(_, path)| path)
}

/// Downloads the Xdebug DLL for a PHP version, checks it and puts it into its `ext` folder.
///
/// * `downloader` - the HTTPS client.
/// * `php` - the PHP version.
/// * `php_dir` - `bin\php\<version>`.
/// * `downloads` - where the unchecked file waits.
/// * `progress` - called with the bytes done and the total.
/// * `cancel` - set to `true` to stop.
///
/// Returns the DLL's path.
pub fn download(
    downloader: &Downloader,
    php: &str,
    php_dir: &Path,
    downloads: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
    cancel: &AtomicBool,
) -> Result<PathBuf, XdebugError> {
    let series = php_series(php);
    let from_page = match downloader.get_text(DOWNLOAD_PAGE) {
        Ok(html) => parse_download_page(&html, &series),
        Err(_) => None,
    };
    let Some(build) = from_page.or_else(|| built_in(&series)) else {
        return Err(XdebugError::NoBuild { php: series });
    };
    let io_error = |action: &'static str, path: &Path| {
        let path = path.to_path_buf();
        move |source: std::io::Error| XdebugError::Io {
            action,
            path,
            source,
        }
    };
    std::fs::create_dir_all(downloads).map_err(io_error("create", downloads))?;
    let partial = downloads.join(format!("{}.part", build.file_name));
    downloader.download(std::slice::from_ref(&build.url), &partial, progress, cancel)?;
    let actual = sha256_file(&partial).map_err(io_error("read", &partial))?;
    if !actual.eq_ignore_ascii_case(&build.sha256) {
        let _ = std::fs::remove_file(&partial);
        return Err(XdebugError::Checksum {
            expected: build.sha256,
            actual,
        });
    }
    let ext = php_dir.join("ext");
    std::fs::create_dir_all(&ext).map_err(io_error("create", &ext))?;
    let target = ext.join(&build.file_name);
    std::fs::rename(&partial, &target).map_err(io_error("move", &target))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<h2>Latest Release</h2>
<a title="SHA256:&nbsp;a94d4fcfe4086a300b2decaf7c04e59f4981aa5e56992d48b55c5e49dfd9b9ee" href='/files/php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll'>PHP 8.4 VS17 (64 bit)</a>
<a title="SHA256:&nbsp;1111111111111111111111111111111111111111111111111111111111111111" href='/files/php_xdebug-3.5.3-8.4-vs17-x86_64.dll'>PHP 8.4 VS17 TS (64 bit)</a>
<a title="SHA256:&nbsp;2222222222222222222222222222222222222222222222222222222222222222" href='/files/php_xdebug-3.6.0alpha1-8.4-nts-vs17-x86_64.dll'>PHP 8.4</a>
<a title="SHA256:&nbsp;3333333333333333333333333333333333333333333333333333333333333333" href='/files/php_xdebug-3.4.7-8.4-nts-vs17-x86_64.dll'>PHP 8.4</a>
<a href='/download/historical'>Historical</a>"#;

    #[test]
    fn the_newest_stable_nts_build_of_the_series_is_picked() {
        let build = parse_download_page(PAGE, "8.4").unwrap();
        assert_eq!(build.version, "3.5.3");
        assert_eq!(build.file_name, "php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll");
        assert_eq!(
            build.url,
            "https://xdebug.org/files/php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll"
        );
        assert_eq!(
            build.sha256,
            "a94d4fcfe4086a300b2decaf7c04e59f4981aa5e56992d48b55c5e49dfd9b9ee"
        );
        assert!(parse_download_page(PAGE, "8.3").is_none());
        assert_eq!(built_in("8.4").unwrap(), build);
        assert!(built_in("7.4").is_none());
        assert_eq!(php_series("8.4.15"), "8.4");
    }

    #[test]
    #[ignore = "downloads from xdebug.org"]
    fn the_real_download_is_checked_and_lands_in_ext() {
        let root = std::env::temp_dir().join(format!("pendevo-xdebug-real-{}", std::process::id()));
        let php_dir = root.join("php").join("8.4.15");
        let cancel = AtomicBool::new(false);
        let path = download(
            &Downloader::new(),
            "8.4.15",
            &php_dir,
            &root.join("downloads"),
            &mut |_, _| {},
            &cancel,
        )
        .unwrap();
        assert_eq!(installed_dll(&php_dir), Some(path));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_newest_downloaded_dll_is_found() {
        let php_dir = std::env::temp_dir().join(format!("pendevo-xdebug-{}", std::process::id()));
        let ext = php_dir.join("ext");
        std::fs::create_dir_all(&ext).unwrap();
        assert!(installed_dll(&php_dir).is_none());
        std::fs::write(ext.join("php_xdebug-3.4.7-8.4-nts-vs17-x86_64.dll"), "a").unwrap();
        std::fs::write(ext.join("php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll"), "b").unwrap();
        std::fs::write(ext.join("php_curl.dll"), "c").unwrap();
        let found = installed_dll(&php_dir).unwrap();
        assert!(found.ends_with("php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll"));
        let _ = std::fs::remove_dir_all(&php_dir);
    }
}
