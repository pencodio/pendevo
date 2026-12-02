//! Joomla and WordPress downloads: finding the latest release, downloading it over HTTPS,
//! checking it and unpacking it into the project folder.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde_json::Value;

use crate::catalog::download::Downloader;
use crate::catalog::install::{Step, unpack_zip};
use crate::catalog::verify::sha256_file;
use crate::paths::Paths;
use crate::platform::windows::sha1_file;
use crate::templates::TemplateError;

/// Where Joomla publishes its releases (GitHub, with a SHA-256 digest per asset).
pub const JOOMLA_RELEASES: &str = "https://api.github.com/repos/joomla/joomla-cms/releases/latest";
/// WordPress's own version check, which names the latest release and its zip.
pub const WORDPRESS_VERSION_CHECK: &str = "https://api.wordpress.org/core/version-check/1.7/";

/// A checksum published by the CMS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checksum {
    Sha256(String),
    /// WordPress publishes only SHA-1 (`<zip>.sha1`).
    Sha1(String),
}

/// One CMS release to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmsRelease {
    pub version: String,
    pub url: String,
    /// `None` until it is fetched (WordPress's SHA-1 is a separate file).
    pub checksum: Option<Checksum>,
}

/// Reads GitHub's "latest release" answer for Joomla and picks the full package zip.
///
/// * `json` - the answer of [`JOOMLA_RELEASES`].
///
/// Returns the release, or a message saying what is missing.
pub fn parse_joomla(json: &str) -> Result<CmsRelease, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let version = value
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or("no tag_name")?
        .trim_start_matches('v')
        .to_owned();
    let wanted = format!("Joomla_{version}-Stable-Full_Package.zip");
    let assets = value
        .get("assets")
        .and_then(Value::as_array)
        .ok_or("no assets")?;
    for asset in assets {
        if asset.get("name").and_then(Value::as_str) != Some(wanted.as_str()) {
            continue;
        }
        let url = asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .ok_or("no download address")?;
        let digest = asset
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .ok_or("no SHA-256 digest")?;
        return Ok(CmsRelease {
            version,
            url: url.to_owned(),
            checksum: Some(Checksum::Sha256(digest.to_ascii_lowercase())),
        });
    }
    Err(format!("no asset named {wanted}"))
}

/// Reads WordPress's version check and picks the full zip of the newest release.
///
/// * `json` - the answer of [`WORDPRESS_VERSION_CHECK`].
///
/// Returns the release without its checksum; see [`wordpress_sha1_url`].
pub fn parse_wordpress(json: &str) -> Result<CmsRelease, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let offer = value
        .get("offers")
        .and_then(Value::as_array)
        .and_then(|offers| offers.first())
        .ok_or("no offers")?;
    let version = offer
        .get("current")
        .and_then(Value::as_str)
        .ok_or("no current version")?;
    let url = offer
        .pointer("/packages/full")
        .and_then(Value::as_str)
        .ok_or("no full package")?;
    Ok(CmsRelease {
        version: version.to_owned(),
        url: url.to_owned(),
        checksum: None,
    })
}

/// Returns where WordPress publishes the SHA-1 of a release zip.
///
/// * `zip_url` - the release zip.
pub fn wordpress_sha1_url(zip_url: &str) -> String {
    format!("{zip_url}.sha1")
}

/// Finds the latest Joomla release.
///
/// * `downloader` - the HTTPS client.
pub fn latest_joomla(downloader: &Downloader) -> Result<CmsRelease, TemplateError> {
    let json = downloader.get_text(JOOMLA_RELEASES)?;
    parse_joomla(&json).map_err(|message| TemplateError::Release {
        cms: "Joomla",
        message,
    })
}

/// Finds the latest WordPress release and its SHA-1.
///
/// * `downloader` - the HTTPS client.
pub fn latest_wordpress(downloader: &Downloader) -> Result<CmsRelease, TemplateError> {
    let json = downloader.get_text(WORDPRESS_VERSION_CHECK)?;
    let mut release = parse_wordpress(&json).map_err(|message| TemplateError::Release {
        cms: "WordPress",
        message,
    })?;
    let text = downloader.get_text(&wordpress_sha1_url(&release.url))?;
    let sha1 = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if sha1.len() != 40 || !sha1.chars().all(|character| character.is_ascii_hexdigit()) {
        return Err(TemplateError::Release {
            cms: "WordPress",
            message: format!("the SHA-1 file of {} is not a SHA-1", release.url),
        });
    }
    release.checksum = Some(Checksum::Sha1(sha1));
    Ok(release)
}

/// Downloads a release into `<data>\run`, checks it, unpacks it into the project folder and
/// deletes the zip.
///
/// * `paths` - PenDevo's folders.
/// * `downloader` - the HTTPS client.
/// * `release` - from [`latest_joomla`] or [`latest_wordpress`]; it must have a checksum.
/// * `folder` - the project folder; it exists and is empty.
/// * `progress` - told about the download and unpack.
/// * `cancel` - set to `true` to stop.
///
/// Returns nothing on success.
pub fn install_release(
    paths: &Paths,
    downloader: &Downloader,
    release: &CmsRelease,
    folder: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(), TemplateError> {
    let Some(checksum) = &release.checksum else {
        return Err(TemplateError::Release {
            cms: "CMS",
            message: format!("no checksum for {}", release.url),
        });
    };
    let downloads = paths.downloads();
    std::fs::create_dir_all(&downloads).map_err(|source| TemplateError::Io {
        action: "create",
        path: downloads.clone(),
        source,
    })?;
    let file_name = release.url.rsplit('/').next().unwrap_or("cms.zip");
    let archive = downloads.join(format!("template-{file_name}"));
    let result = download_check_unpack(
        downloader, release, checksum, &archive, folder, progress, cancel,
    );
    let _ = std::fs::remove_file(&archive);
    result
}

/// The body of [`install_release`]; the caller deletes the zip on every outcome.
fn download_check_unpack(
    downloader: &Downloader,
    release: &CmsRelease,
    checksum: &Checksum,
    archive: &Path,
    folder: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(), TemplateError> {
    downloader.download(
        std::slice::from_ref(&release.url),
        archive,
        &mut |done, total| progress(Step::Downloading { done, total }),
        cancel,
    )?;
    progress(Step::Verifying);
    let io_error = |source| TemplateError::Io {
        action: "read",
        path: archive.to_path_buf(),
        source,
    };
    let (expected, actual) = match checksum {
        Checksum::Sha256(expected) => (expected, sha256_file(archive).map_err(io_error)?),
        Checksum::Sha1(expected) => (expected, sha1_file(archive).map_err(io_error)?),
    };
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(TemplateError::Checksum {
            url: release.url.clone(),
            expected: expected.clone(),
            actual,
        });
    }
    unpack_zip(archive, None, folder, progress, cancel)?;
    Ok(())
}

/// The line of `wp-config-sample.php` after which custom settings go.
const WORDPRESS_CUSTOM_LINE: &str =
    "/* Add any custom values between this line and the \"stop editing\" line. */";

/// The settings PenDevo adds to a new WordPress project: the site address follows the address
/// the browser opened, so a new domain suffix, HTTPS or a shared URL never redirects back to
/// the old address.
pub const WORDPRESS_SITE_ADDRESS: &str = "
// Added by PenDevo: the site address is the address the browser opened (any domain suffix,
// http or https), so changing the project's domain never redirects to the old one.
if ( ! empty( $_SERVER['HTTP_HOST'] ) ) {
\t$pendevo_scheme = ( ( $_SERVER['HTTPS'] ?? '' ) === 'on' ) ? 'https' : 'http';
\tdefine( 'WP_HOME', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
\tdefine( 'WP_SITEURL', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
}
";

/// Adds [`WORDPRESS_SITE_ADDRESS`] to the custom settings of a WordPress config file.
///
/// * `config` - the content of `wp-config-sample.php` or `wp-config.php`.
///
/// Returns the new content, or `None` when the settings are already there or the file has no
/// custom settings line.
pub fn with_wordpress_site_address(config: &str) -> Option<String> {
    if config.contains("WP_HOME") {
        return None;
    }
    let start = config.find(WORDPRESS_CUSTOM_LINE)?;
    let end = start + WORDPRESS_CUSTOM_LINE.len();
    let mut content = String::with_capacity(config.len() + WORDPRESS_SITE_ADDRESS.len());
    content.push_str(&config[..end]);
    content.push('\n');
    content.push_str(WORDPRESS_SITE_ADDRESS);
    content.push_str(&config[end..]);
    Some(content)
}

/// Adds the site address settings to `wp-config-sample.php` of a new WordPress project.
/// WordPress's installer copies that file to `wp-config.php`, so the settings end up there.
/// A sample without the custom settings line is left as it is.
///
/// * `folder` - the project folder.
pub fn add_wordpress_site_address(folder: &Path) -> Result<(), TemplateError> {
    let sample = folder.join("wp-config-sample.php");
    let config = std::fs::read_to_string(&sample).map_err(|source| TemplateError::Io {
        action: "read",
        path: sample.clone(),
        source,
    })?;
    let Some(content) = with_wordpress_site_address(&config) else {
        return Ok(());
    };
    std::fs::write(&sample, content).map_err(|source| TemplateError::Io {
        action: "write",
        path: sample.clone(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wordpress_site_address_goes_into_the_custom_settings_once() {
        let sample = "define( 'WP_DEBUG', false );\n\n/* Add any custom values between this line and the \"stop editing\" line. */\n\n\n\n/* That's all, stop editing! Happy publishing. */\n";
        let content = with_wordpress_site_address(sample).unwrap();
        let custom = content.find("Add any custom values").unwrap();
        let home = content.find("define( 'WP_HOME'").unwrap();
        let stop = content.find("That's all, stop editing").unwrap();
        assert!(custom < home && home < stop);
        assert!(
            content.contains(
                "define( 'WP_SITEURL', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );"
            )
        );
        assert_eq!(with_wordpress_site_address(&content), None);
        assert_eq!(with_wordpress_site_address("<?php\n"), None);

        let folder = std::env::temp_dir().join(format!("pendevo-wp-sample-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("wp-config-sample.php"), sample).unwrap();
        add_wordpress_site_address(&folder).unwrap();
        let written = std::fs::read_to_string(folder.join("wp-config-sample.php")).unwrap();
        assert_eq!(written, content);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn joomla_picks_the_full_package_zip_and_its_digest() {
        let json = r#"{"tag_name": "6.2.1", "prerelease": false, "assets": [
            {"name": "Joomla_6.2.1-Stable-Full_Package.tar.gz", "browser_download_url": "https://github.com/joomla/joomla-cms/releases/download/6.2.1/Joomla_6.2.1-Stable-Full_Package.tar.gz", "digest": "sha256:b8f0c920cfe5013a46f8b386720301290eb36f531d462d75bac99d75e4948d07"},
            {"name": "Joomla_6.2.1-Stable-Full_Package.zip", "browser_download_url": "https://github.com/joomla/joomla-cms/releases/download/6.2.1/Joomla_6.2.1-Stable-Full_Package.zip", "digest": "sha256:1587C4EC74131ac4cbcf44bce20af22f364486c4169d5c569fb53cf8029c169c"},
            {"name": "Joomla_6.2.1-Stable-Update_Package.zip", "browser_download_url": "https://github.com/x.zip", "digest": "sha256:f7"}]}"#;
        let release = parse_joomla(json).unwrap();
        assert_eq!(release.version, "6.2.1");
        assert_eq!(
            release.url,
            "https://github.com/joomla/joomla-cms/releases/download/6.2.1/Joomla_6.2.1-Stable-Full_Package.zip"
        );
        assert_eq!(
            release.checksum,
            Some(Checksum::Sha256(
                "1587c4ec74131ac4cbcf44bce20af22f364486c4169d5c569fb53cf8029c169c".to_owned()
            ))
        );
        assert!(parse_joomla(r#"{"tag_name": "6.2.1", "assets": []}"#).is_err());
    }

    #[test]
    fn wordpress_picks_the_first_offer() {
        let json = r#"{"offers":[{"response":"upgrade","download":"https:\/\/downloads.wordpress.org\/release\/wordpress-7.1.5.zip","packages":{"full":"https:\/\/downloads.wordpress.org\/release\/wordpress-7.1.5.zip","no_content":"https:\/\/downloads.wordpress.org\/release\/wordpress-7.1.5-no-content.zip"},"current":"7.1.5","version":"7.1.5","php_version":"7.4"},
            {"response":"autoupdate","packages":{"full":"https:\/\/downloads.w.org\/release\/wordpress-7.0.9.zip"},"current":"7.0.9"}],"translations":[]}"#;
        let release = parse_wordpress(json).unwrap();
        assert_eq!(release.version, "7.1.5");
        assert_eq!(
            release.url,
            "https://downloads.wordpress.org/release/wordpress-7.1.5.zip"
        );
        assert_eq!(
            wordpress_sha1_url(&release.url),
            "https://downloads.wordpress.org/release/wordpress-7.1.5.zip.sha1"
        );
        assert!(parse_wordpress(r#"{"offers":[]}"#).is_err());
    }
}
