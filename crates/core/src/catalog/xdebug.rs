//! Xdebug per project (spec: "Xdebug per project"): finds the DLL that matches a PHP build
//! (version, NTS, x64 or x86, compiler) on xdebug.org, downloads it once per PHP version into
//! `bin\php\<version>\ext\`, and checks its SHA-256.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::builds::manifest::{Arch, read_manifest};
use crate::catalog::download::{DownloadError, Downloader, partial_path};
use crate::catalog::verify::sha256_file;
use crate::catalog::{compare_versions, is_safe_name};

/// The page that lists every Xdebug DLL with its SHA-256.
pub const DOWNLOAD_PAGE: &str = "https://xdebug.org/download";
/// The page with the older releases, the only one that lists DLLs for PHP 7.x and 8.0.
pub const HISTORICAL_PAGE: &str = "https://xdebug.org/download/historical";
/// Where the files on that page live.
const FILES: &str = "https://xdebug.org/files/";
/// The largest Xdebug DLL accepted (security review L19); the real ones are under 1 MB.
const DLL_LIMIT: u64 = 64 * 1024 * 1024;
/// Used when the pages cannot be read: the newest NTS x86_64 DLL of each PHP series, checked
/// on 2026-12-01. PHP 7.1 has only Xdebug 2; Xdebug 3 starts at PHP 7.2.
const BUILT_IN: [(&str, &str, &str); 10] = [
    (
        "7.1",
        "php_xdebug-2.9.8-7.1-vc14-nts-x86_64.dll",
        "3bf7895bdadb5d938be4e464bcc29b110e7f8f00bc6349731e4f1a01aeda850c",
    ),
    (
        "7.2",
        "php_xdebug-3.1.6-7.2-vc15-nts-x86_64.dll",
        "83c0082be8b056ff9170622b3365e5a876e4819d558056c487e26726f95afc71",
    ),
    (
        "7.3",
        "php_xdebug-3.1.6-7.3-vc15-nts-x86_64.dll",
        "daff084a9822c63e9837fe062f23ff00119cedf01fb5aed149742dd039f067bd",
    ),
    (
        "7.4",
        "php_xdebug-3.1.6-7.4-vc15-nts-x86_64.dll",
        "704a27985094e71803ab5dd2e75099d860d9fdb1de623013f567219c3d780721",
    ),
    (
        "8.0",
        "php_xdebug-3.5.3-8.0-nts-vs16-x86_64.dll",
        "a3ffd4d5b1f9ca0766b1f3ed321246808a51ce4ba49dc32ae195bfafc4d4d9a2",
    ),
    (
        "8.1",
        "php_xdebug-3.5.3-8.1-nts-vs16-x86_64.dll",
        "15bb3abcd0755af8378550793bcf7603636add31dc4a04d24bfd2a1f764399b4",
    ),
    (
        "8.2",
        "php_xdebug-3.5.3-8.2-nts-vs16-x86_64.dll",
        "b449eda7eeefc80c651fac334582c5f0877cd72cfe55fc1c5f0f98bf6a4edb94",
    ),
    (
        "8.3",
        "php_xdebug-3.5.3-8.3-nts-vs16-x86_64.dll",
        "4c80487592484c36d21a7006a53738dfc07884fc6867720ddc5c11559371cdce",
    ),
    (
        "8.4",
        "php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll",
        "a94d4fcfe4086a300b2decaf7c04e59f4981aa5e56992d48b55c5e49dfd9b9ee",
    ),
    (
        "8.5",
        "php_xdebug-3.5.3-8.5-nts-vs17-x86_64.dll",
        "0a0d52bf276dad7e5f90ac30a5110b3119d291b20c118be0cb7f5752064f1811",
    ),
];
/// The same for x86 (32-bit) PHP builds, checked on 2026-12-16. xdebug.org stopped making
/// 32-bit DLLs after Xdebug 3.1, so PHP 8.2 and newer have none.
const BUILT_IN_X86: [(&str, &str, &str); 6] = [
    (
        "7.1",
        "php_xdebug-2.9.8-7.1-vc14-nts.dll",
        "a3a101394b71917fad9924823521370583622619aee6efaf28f191e9f42418e7",
    ),
    (
        "7.2",
        "php_xdebug-3.1.6-7.2-vc15-nts.dll",
        "794e8ec466b7631210fb23dc9f16e0acc5c652aeb5d8d87b559835b652b8979d",
    ),
    (
        "7.3",
        "php_xdebug-3.1.6-7.3-vc15-nts.dll",
        "28ef665243098c33af1b23b234f6776d248de859dd9dc1c843ca607d953c07d1",
    ),
    (
        "7.4",
        "php_xdebug-3.1.6-7.4-vc15-nts.dll",
        "9a9a0d141366c73ab2c548b1159b13cb0e4bc0694d4633e5adae5f0ee4ed06c5",
    ),
    (
        "8.0",
        "php_xdebug-3.1.6-8.0-vs16-nts.dll",
        "fe9c221facc918cb2dcfc5fb1d55217e3e93c76fa1577dfa91205e8b8b2036ec",
    ),
    (
        "8.1",
        "php_xdebug-3.1.6-8.1-vs16-nts.dll",
        "cdfb450cac0b4df6ebdbc69d680bd2fab1da0b06d6b0711cefc6c46ad620422e",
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
    #[error("There is no Xdebug build for PHP {php} {arch} on xdebug.org.")]
    NoBuild { php: String, arch: &'static str },
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error(
        "xdebug.org gave \"{name}\" as the Xdebug file name, which is not a plain file name, so nothing was downloaded. Try again later."
    )]
    UnsafeName { name: String },
    #[error("The Xdebug download does not match its SHA-256 (expected {expected}, got {actual}).")]
    Checksum { expected: String, actual: String },
    #[error("Cannot {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
}

impl XdebugError {
    /// Returns whether this is how a cancelled download stops, rather than a failure.
    pub fn is_cancelled(&self) -> bool {
        matches!(self, XdebugError::Download(DownloadError::Cancelled))
    }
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

/// Returns the processor an Xdebug DLL is made for: x64 names end in "-x86_64.dll", x86 names
/// have no such ending ("php_xdebug-3.1.6-7.4-vc15-nts.dll").
///
/// * `file_name` - the DLL's file name.
fn dll_arch(file_name: &str) -> Arch {
    if file_name.to_lowercase().ends_with("-x86_64.dll") {
        Arch::X64
    } else {
        Arch::X86
    }
}

/// Returns the processor of the PHP build in a folder, from its `pendevo.json`; x64 when the
/// file is missing.
///
/// * `php_dir` - `bin\php\<version>`.
pub fn php_arch(php_dir: &Path) -> Arch {
    read_manifest(php_dir)
        .map(|manifest| manifest.arch)
        .unwrap_or(Arch::X64)
}

/// Finds the newest stable NTS DLL for a PHP series and processor on the download page. Each
/// link carries the SHA-256 in its title.
///
/// * `html` - the download page.
/// * `series` - the PHP series, such as "8.4".
/// * `arch` - the PHP build's processor.
///
/// Returns the build, or `None` when the page lists none.
pub fn parse_download_page(html: &str, series: &str, arch: Arch) -> Option<XdebugBuild> {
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
        // A name that could leave the ext folder ("../", "\\") is never used (L19).
        if !is_safe_name(&file_name) {
            continue;
        }
        let Some(rest) = file_name.strip_prefix("php_xdebug-") else {
            continue;
        };
        let Some(position) = nts_build_position(rest, series) else {
            continue;
        };
        if !file_name.ends_with(".dll") || dll_arch(&file_name) != arch {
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

/// Finds where the PHP series starts in an Xdebug file name (after "php_xdebug-"), for an
/// NTS build only. Newer names read "3.5.3-8.4-nts-vs17-x86_64.dll"; older ones put the
/// compiler first, "3.1.6-7.4-vc15-nts-x86_64.dll", and x86 ones end there,
/// "3.1.6-7.4-vc15-nts.dll".
///
/// * `rest` - the file name without "php_xdebug-".
/// * `series` - the PHP series, such as "7.4".
///
/// Returns the position of "-<series>-", or `None` when the name is not an NTS build of it.
fn nts_build_position(rest: &str, series: &str) -> Option<usize> {
    let marker = format!("-{series}-");
    let position = rest.find(&marker)?;
    let after = &rest[position + marker.len()..];
    if after.starts_with("nts-") {
        return Some(position);
    }
    let compiler_end = after.find('-')?;
    let compiler = &after[..compiler_end];
    let is_compiler = (compiler.starts_with("vc") || compiler.starts_with("vs"))
        && compiler.len() > 2
        && compiler[2..]
            .chars()
            .all(|character| character.is_ascii_digit());
    let after_compiler = &after[compiler_end + 1..];
    if is_compiler && (after_compiler.starts_with("nts-") || after_compiler == "nts.dll") {
        return Some(position);
    }
    None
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

/// Returns the built-in build for a PHP series and processor, used when the page cannot be
/// read.
///
/// * `series` - the PHP series.
/// * `arch` - the PHP build's processor.
pub fn built_in(series: &str, arch: Arch) -> Option<XdebugBuild> {
    let list: &[(&str, &str, &str)] = match arch {
        Arch::X64 => &BUILT_IN,
        Arch::X86 => &BUILT_IN_X86,
    };
    for &(php, file_name, sha256) in list {
        if php == series {
            let version = file_name
                .strip_prefix("php_xdebug-")
                .and_then(|rest| rest.split('-').next())
                .unwrap_or_default();
            return Some(XdebugBuild {
                version: version.to_owned(),
                url: format!("{FILES}{file_name}"),
                file_name: file_name.to_owned(),
                sha256: sha256.to_owned(),
            });
        }
    }
    None
}

/// Returns the Xdebug DLL already downloaded for a PHP version, the newest when there are
/// several. A DLL made for the other processor is skipped, since PHP cannot load it.
///
/// * `php_dir` - `bin\php\<version>`.
pub fn installed_dll(php_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(php_dir.join("ext")).ok()?;
    let arch = php_arch(php_dir);
    let mut best: Option<(String, PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let Some(rest) = name.strip_prefix("php_xdebug-") else {
            continue;
        };
        if !name.ends_with(".dll") || dll_arch(&name) != arch {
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

/// Finds the Xdebug build for a PHP series: on the download page, then on the page of older
/// releases, then in the built-in list. A page that cannot be read is skipped, but a Cancel
/// during either page stops the search.
///
/// * `series` - the PHP series, for example `8.4`.
/// * `arch` - the PHP build's processor.
/// * `cancel` - set to `true` to stop.
/// * `fetch` - reads one page's text.
///
/// Returns the build, Cancelled, or NoBuild when no source lists one.
fn find_build(
    series: &str,
    arch: Arch,
    cancel: &AtomicBool,
    fetch: &mut dyn FnMut(&str) -> Result<String, DownloadError>,
) -> Result<XdebugBuild, XdebugError> {
    for page in [DOWNLOAD_PAGE, HISTORICAL_PAGE] {
        if cancel.load(Ordering::SeqCst) {
            return Err(XdebugError::Download(DownloadError::Cancelled));
        }
        match fetch(page) {
            Ok(html) => {
                if let Some(build) = parse_download_page(&html, series, arch) {
                    return Ok(build);
                }
            }
            Err(DownloadError::Cancelled) => {
                return Err(XdebugError::Download(DownloadError::Cancelled));
            }
            Err(_) => {}
        }
    }
    built_in(series, arch).ok_or_else(|| XdebugError::NoBuild {
        php: series.to_owned(),
        arch: arch.label(),
    })
}

/// Checks that an Xdebug file name is a plain file name (letters, digits, dots, dashes and
/// underscores) before it is joined into a path (security review L19).
///
/// * `name` - the file name, such as `php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll`.
///
/// Returns nothing for a plain name, or UnsafeName.
fn check_file_name(name: &str) -> Result<(), XdebugError> {
    if is_safe_name(name) {
        Ok(())
    } else {
        Err(XdebugError::UnsafeName {
            name: name.to_owned(),
        })
    }
}

/// Downloads the Xdebug DLL for a PHP version, checks it and puts it into its `ext` folder.
///
/// * `downloader` - the HTTPS client.
/// * `php` - the PHP version.
/// * `php_dir` - `bin\php\<version>`.
/// * `downloads` - where the unchecked file waits.
/// * `task_id` - the task's id, which makes the name of the unchecked file its own, so two
///   downloads of the same DLL for two PHP builds never share it.
/// * `progress` - called with the bytes done and the total.
/// * `cancel` - set to `true` to stop.
///
/// Returns the DLL's path.
pub fn download(
    downloader: &Downloader,
    php: &str,
    php_dir: &Path,
    downloads: &Path,
    task_id: u64,
    progress: &mut dyn FnMut(u64, Option<u64>),
    cancel: &AtomicBool,
) -> Result<PathBuf, XdebugError> {
    let series = php_series(php);
    let build = find_build(&series, php_arch(php_dir), cancel, &mut |page| {
        downloader.get_text_unless_cancelled(page, cancel)
    })?;
    // The name is joined into the downloads and ext folders below: it must be a plain name.
    check_file_name(&build.file_name)?;
    let io_error = |action: &'static str, path: &Path| {
        let path = path.to_path_buf();
        move |source: std::io::Error| XdebugError::Io {
            action,
            path,
            source,
        }
    };
    std::fs::create_dir_all(downloads).map_err(io_error("create", downloads))?;
    let partial = partial_path(downloads, &build.file_name, task_id);
    downloader.download_at_most(
        std::slice::from_ref(&build.url),
        &partial,
        DLL_LIMIT,
        progress,
        cancel,
    )?;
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
    // A Cancel pressed while the file was checked still leaves nothing behind. This is the
    // last check: once the DLL is moved in, the download is done.
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&partial);
        return Err(XdebugError::Download(DownloadError::Cancelled));
    }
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
        let build = parse_download_page(PAGE, "8.4", Arch::X64).unwrap();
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
        assert!(parse_download_page(PAGE, "8.3", Arch::X64).is_none());
        assert_eq!(built_in("8.4", Arch::X64).unwrap(), build);
        assert!(built_in("7.0", Arch::X64).is_none());
        assert_eq!(php_series("8.4.15"), "8.4");
    }

    #[test]
    fn a_file_name_that_could_leave_the_ext_folder_is_never_used() {
        let page = r#"<a title="SHA256:&nbsp;6666666666666666666666666666666666666666666666666666666666666666" href='/files/php_xdebug-9.9.9-8.4-nts-vs17-x86_64.dll/../../../php_xdebug-9.9.9-8.4-nts-vs17-x86_64.dll'>PHP 8.4</a>
<a title="SHA256:&nbsp;7777777777777777777777777777777777777777777777777777777777777777" href='/files/..\php_xdebug-9.9.8-8.4-nts-vs17-x86_64.dll'>PHP 8.4</a>
<a title="SHA256:&nbsp;a94d4fcfe4086a300b2decaf7c04e59f4981aa5e56992d48b55c5e49dfd9b9ee" href='/files/php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll'>PHP 8.4 VS17 (64 bit)</a>"#;
        let build = parse_download_page(page, "8.4", Arch::X64).unwrap();
        assert_eq!(build.file_name, "php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll");

        assert!(check_file_name("php_xdebug-3.5.3-8.4-nts-vs17-x86_64.dll").is_ok());
        for bad in [
            "../php_xdebug.dll",
            "..\\php_xdebug.dll",
            "C:php.dll",
            "a/b.dll",
            "..",
        ] {
            let error = check_file_name(bad).unwrap_err();
            assert!(matches!(error, XdebugError::UnsafeName { .. }), "{bad}");
            assert!(
                error.to_string().contains("not a plain file name"),
                "{error}"
            );
        }
    }

    #[test]
    fn older_names_put_the_compiler_before_nts() {
        let page = r#"<a title="SHA256:&nbsp;704a27985094e71803ab5dd2e75099d860d9fdb1de623013f567219c3d780721" href='/files/php_xdebug-3.1.6-7.4-vc15-nts-x86_64.dll'>PHP 7.4</a>
<a title="SHA256:&nbsp;4444444444444444444444444444444444444444444444444444444444444444" href='/files/php_xdebug-3.1.6-7.4-vc15-x86_64.dll'>PHP 7.4 TS</a>
<a title="SHA256:&nbsp;5555555555555555555555555555555555555555555555555555555555555555" href='/files/php_xdebug-2.9.8-7.1-vc14-x86_64.dll'>PHP 7.1 TS</a>"#;
        let build = parse_download_page(page, "7.4", Arch::X64).unwrap();
        assert_eq!(build.version, "3.1.6");
        assert_eq!(built_in("7.4", Arch::X64).unwrap(), build);
        assert!(parse_download_page(page, "7.1", Arch::X64).is_none());
        assert_eq!(built_in("7.1", Arch::X64).unwrap().version, "2.9.8");
        assert_eq!(php_series("8.4.15"), "8.4");
    }

    #[test]
    fn a_cancel_during_the_second_page_is_a_cancel_not_no_build() {
        let cancel = AtomicBool::new(false);
        let mut pages = Vec::new();
        let error = find_build("7.1", Arch::X64, &cancel, &mut |page| {
            pages.push(page.to_owned());
            if page == HISTORICAL_PAGE {
                Err(DownloadError::Cancelled)
            } else {
                Ok("<html></html>".to_owned())
            }
        })
        .unwrap_err();
        assert!(error.is_cancelled(), "{error}");
        assert_eq!(pages, [DOWNLOAD_PAGE, HISTORICAL_PAGE]);
        // Pages that only fail fall back to the built-in list.
        let build = find_build("7.1", Arch::X64, &cancel, &mut |_| Ok(String::new())).unwrap();
        assert_eq!(build.version, "2.9.8");
    }

    #[test]
    fn a_cancelled_download_reads_nothing_and_leaves_nothing() {
        let root =
            std::env::temp_dir().join(format!("pendevo-xdebug-cancel-{}", std::process::id()));
        let php_dir = root.join("php").join("8.4.15");
        let cancel = AtomicBool::new(true);
        let started = std::time::Instant::now();
        let error = download(
            &Downloader::new(),
            "8.4.15",
            &php_dir,
            &root.join("downloads"),
            1,
            &mut |_, _| {},
            &cancel,
        )
        .unwrap_err();
        assert!(
            matches!(error, XdebugError::Download(DownloadError::Cancelled)),
            "{error}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert!(installed_dll(&php_dir).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "downloads from xdebug.org"]
    fn the_real_download_is_checked_and_lands_in_ext() {
        let root = std::env::temp_dir().join(format!("pendevo-xdebug-real-{}", std::process::id()));
        let cancel = AtomicBool::new(false);
        for php in ["7.1.33", "7.4.33", "8.0.30", "8.4.15"] {
            let php_dir = root.join("php").join(php);
            let path = download(
                &Downloader::new(),
                php,
                &php_dir,
                &root.join("downloads"),
                1,
                &mut |_, _| {},
                &cancel,
            )
            .unwrap();
            println!("PHP {php}: {}", path.display());
            assert_eq!(installed_dll(&php_dir), Some(path));
        }
        for php in ["7.1.33", "7.4.33", "8.1.31"] {
            let php_dir = root.join("php-x86").join(php);
            write_x86_manifest(&php_dir);
            let path = download(
                &Downloader::new(),
                php,
                &php_dir,
                &root.join("downloads"),
                1,
                &mut |_, _| {},
                &cancel,
            )
            .unwrap();
            println!("PHP {php} x86: {}", path.display());
            assert_eq!(
                dll_arch(&path.file_name().unwrap().to_string_lossy()),
                Arch::X86
            );
            assert_eq!(installed_dll(&php_dir), Some(path));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Marks a folder as an x86 PHP build, the way Rescan does.
    fn write_x86_manifest(php_dir: &Path) {
        std::fs::create_dir_all(php_dir).unwrap();
        crate::builds::manifest::write_manifest(
            php_dir,
            &crate::builds::manifest::Manifest {
                id: "php-0a1b2c3d".to_owned(),
                component: crate::catalog::ComponentKind::Php,
                version: "7.4.33".to_owned(),
                build: Some("nts".to_owned()),
                arch: Arch::X86,
                toolset: Some("vc15".to_owned()),
                source: crate::builds::manifest::Source::Hand,
                version_source: crate::builds::manifest::VersionSource::Run,
                checksum: None,
                added_at: 1_800_000_000,
            },
        )
        .unwrap();
    }

    #[test]
    fn x86_php_gets_the_32_bit_dll() {
        // Lines as xdebug.org/download/historical lists them.
        let page = r#"<a title="SHA256:&nbsp;704a27985094e71803ab5dd2e75099d860d9fdb1de623013f567219c3d780721" href='/files/php_xdebug-3.1.6-7.4-vc15-nts-x86_64.dll'>PHP 7.4 VC15 (64 bit)</a>
<a title="SHA256:&nbsp;9a9a0d141366c73ab2c548b1159b13cb0e4bc0694d4633e5adae5f0ee4ed06c5" href='/files/php_xdebug-3.1.6-7.4-vc15-nts.dll'>PHP 7.4 VC15 (32 bit)</a>
<a title="SHA256:&nbsp;4444444444444444444444444444444444444444444444444444444444444444" href='/files/php_xdebug-3.1.6-7.4-vc15.dll'>PHP 7.4 VC15 TS (32 bit)</a>
<a title="SHA256:&nbsp;744d5f6c230e6a7466fd0200b94b3c9c3f392b05bc317b4cbca33b1b928ca096" href='/files/php_xdebug-3.2.0RC1-8.0-vs16-nts.dll'>PHP 8.0 VS16 (32 bit)</a>
<a title="SHA256:&nbsp;fe9c221facc918cb2dcfc5fb1d55217e3e93c76fa1577dfa91205e8b8b2036ec" href='/files/php_xdebug-3.1.6-8.0-vs16-nts.dll'>PHP 8.0 VS16 (32 bit)</a>"#;
        let build = parse_download_page(page, "7.4", Arch::X86).unwrap();
        assert_eq!(build.file_name, "php_xdebug-3.1.6-7.4-vc15-nts.dll");
        assert_eq!(built_in("7.4", Arch::X86).unwrap(), build);
        assert_eq!(
            parse_download_page(page, "7.4", Arch::X64)
                .unwrap()
                .file_name,
            "php_xdebug-3.1.6-7.4-vc15-nts-x86_64.dll"
        );
        // No release candidates.
        let build = parse_download_page(page, "8.0", Arch::X86).unwrap();
        assert_eq!(build.version, "3.1.6");
        assert_eq!(built_in("8.0", Arch::X86).unwrap(), build);
        // xdebug.org has no 32-bit DLL for PHP 8.2 and newer.
        assert!(built_in("8.2", Arch::X86).is_none());
        let error = find_build("8.4", Arch::X86, &AtomicBool::new(false), &mut |_| {
            Ok(String::new())
        })
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "There is no Xdebug build for PHP 8.4 x86 on xdebug.org."
        );
    }

    #[test]
    fn a_dll_for_the_other_processor_is_not_used() {
        let php_dir =
            std::env::temp_dir().join(format!("pendevo-xdebug-x86-{}", std::process::id()));
        let ext = php_dir.join("ext");
        std::fs::create_dir_all(&ext).unwrap();
        write_x86_manifest(&php_dir);
        std::fs::write(ext.join("php_xdebug-3.1.6-7.4-vc15-nts-x86_64.dll"), "a").unwrap();
        assert!(installed_dll(&php_dir).is_none());
        std::fs::write(ext.join("php_xdebug-3.1.6-7.4-vc15-nts.dll"), "b").unwrap();
        let found = installed_dll(&php_dir).unwrap();
        assert!(found.ends_with("php_xdebug-3.1.6-7.4-vc15-nts.dll"));
        let _ = std::fs::remove_dir_all(&php_dir);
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
