//! WordPress projects: making the site address follow the address the browser opened, so a
//! new domain suffix, HTTPS or a shared URL never redirects back to the old address.
//!
//! WordPress keeps its address (`home`, `siteurl`) in the database. The `WP_HOME` and
//! `WP_SITEURL` settings in `wp-config.php` override it.

use std::path::{Path, PathBuf};

use crate::paths::Paths;

/// The settings PenDevo adds to `wp-config.php`.
pub const SITE_ADDRESS: &str = "
// Added by PenDevo: the site address is the address the browser opened (any domain suffix,
// http or https), so changing the project's domain never redirects to the old one.
if ( ! empty( $_SERVER['HTTP_HOST'] ) ) {
\t$pendevo_scheme = ( ( $_SERVER['HTTPS'] ?? '' ) === 'on' ) ? 'https' : 'http';
\tdefine( 'WP_HOME', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
\tdefine( 'WP_SITEURL', $pendevo_scheme . '://' . $_SERVER['HTTP_HOST'] );
}
";

/// The line of newer WordPress configs after which custom settings go.
const CUSTOM_LINE: &str =
    "/* Add any custom values between this line and the \"stop editing\" line. */";

/// How a WordPress project finds its address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteAddress {
    /// `wp-config.php` sets `WP_HOME`: the address does not depend on the database.
    Follows,
    /// The address comes from the database and stays on the old domain after a rename.
    Fixed {
        /// `wp-config.php` has the Windows read-only attribute.
        read_only: bool,
    },
}

/// What went wrong while adding the settings.
#[derive(Debug, thiserror::Error)]
pub enum SiteAddressError {
    #[error("{project} has no wp-config.php.")]
    NoConfig { project: String },
    #[error("{path} has no \"stop editing\" line to add the settings before.")]
    NoPlace { path: PathBuf },
    #[error("Cannot {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("Cannot change {path}: {source}. The file is unchanged; a copy is kept at {backup}.")]
    Write {
        path: PathBuf,
        backup: PathBuf,
        source: std::io::Error,
    },
}

/// Finds the `wp-config.php` WordPress loads: in the web root, or one folder up (WordPress
/// looks there too).
///
/// * `web_root` - the project's web root.
///
/// Returns the file, or `None` when this is not a WordPress project.
pub fn config_file(web_root: &Path) -> Option<PathBuf> {
    let inside = web_root.join("wp-config.php");
    if inside.is_file() {
        return Some(inside);
    }
    let parent = web_root.parent()?.join("wp-config.php");
    if parent.is_file() && !web_root.parent()?.join("wp-settings.php").is_file() {
        return Some(parent);
    }
    None
}

/// Tells how a WordPress project finds its address.
///
/// * `web_root` - the project's web root.
///
/// Returns `None` when the project is not WordPress (no `wp-config.php`) or the file cannot
/// be read.
pub fn site_address(web_root: &Path) -> Option<SiteAddress> {
    let path = config_file(web_root)?;
    let config = std::fs::read_to_string(&path).ok()?;
    if config.contains("WP_HOME") {
        return Some(SiteAddress::Follows);
    }
    let read_only = std::fs::metadata(&path)
        .map(|metadata| metadata.permissions().readonly())
        .unwrap_or(false);
    Some(SiteAddress::Fixed { read_only })
}

/// Adds [`SITE_ADDRESS`] to a WordPress config: after the custom settings line, or else before
/// the "stop editing" line, or else before the line that loads `wp-settings.php`.
///
/// * `config` - the content of `wp-config.php` or `wp-config-sample.php`.
///
/// Returns the new content, or `None` when `WP_HOME` is already set or there is no place for it.
pub fn with_site_address(config: &str) -> Option<String> {
    if config.contains("WP_HOME") {
        return None;
    }
    let at = if let Some(start) = config.find(CUSTOM_LINE) {
        start + CUSTOM_LINE.len() + 1
    } else {
        let marker = config
            .find("That's all, stop editing")
            .or_else(|| config.find("wp-settings.php"))?;
        config[..marker].rfind('\n').map(|end| end + 1).unwrap_or(0)
    };
    let at = at.min(config.len());
    let mut content = String::with_capacity(config.len() + SITE_ADDRESS.len() + 1);
    content.push_str(&config[..at]);
    if !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(SITE_ADDRESS);
    content.push('\n');
    content.push_str(&config[at..]);
    Some(content)
}

/// Adds the site address settings to a project's `wp-config.php`.
///
/// The file is copied to `<data>\\backups\\wordpress\\<project>\\` first (never next to the file,
/// where the web server would hand it out as text). A read-only file is made writable for the
/// change and read-only again after. The copy is deleted once the change is written and read
/// back; when the change fails, the original is put back and the copy is kept.
///
/// * `paths` - PenDevo's folders.
/// * `project` - the project name, for the backup folder and messages.
/// * `web_root` - the project's web root.
/// * `stamp` - a time stamp for the backup name, such as `20261202-051500`.
///
/// Returns `Ok(false)` when the settings were already there.
pub fn add_site_address(
    paths: &Paths,
    project: &str,
    web_root: &Path,
    stamp: &str,
) -> Result<bool, SiteAddressError> {
    let Some(path) = config_file(web_root) else {
        return Err(SiteAddressError::NoConfig {
            project: project.to_owned(),
        });
    };
    let config = std::fs::read_to_string(&path).map_err(|source| SiteAddressError::Io {
        action: "read",
        path: path.clone(),
        source,
    })?;
    if config.contains("WP_HOME") {
        return Ok(false);
    }
    let Some(content) = with_site_address(&config) else {
        return Err(SiteAddressError::NoPlace { path });
    };
    let backup_folder = paths.backups().join("wordpress").join(project);
    std::fs::create_dir_all(&backup_folder).map_err(|source| SiteAddressError::Io {
        action: "create",
        path: backup_folder.clone(),
        source,
    })?;
    let backup = backup_folder.join(format!("wp-config-{stamp}.php"));
    std::fs::copy(&path, &backup).map_err(|source| SiteAddressError::Io {
        action: "back up",
        path: path.clone(),
        source,
    })?;
    let mut permissions = std::fs::metadata(&path)
        .map_err(|source| SiteAddressError::Io {
            action: "read",
            path: path.clone(),
            source,
        })?
        .permissions();
    let read_only = permissions.readonly();
    let written = write_config(&path, &content, read_only);
    let checked = written.and_then(|()| {
        let back = std::fs::read_to_string(&path)?;
        if back == content {
            Ok(())
        } else {
            Err(std::io::Error::other("the file did not keep the change"))
        }
    });
    if read_only {
        permissions.set_readonly(true);
        let _ = std::fs::set_permissions(&path, permissions);
    }
    match checked {
        Ok(()) => {
            let _ = std::fs::remove_file(&backup);
            let _ = std::fs::remove_dir(&backup_folder);
            let _ = std::fs::remove_dir(paths.backups().join("wordpress"));
            Ok(true)
        }
        Err(source) => {
            restore(&backup, &path, read_only);
            Err(SiteAddressError::Write {
                path,
                backup,
                source,
            })
        }
    }
}

/// Writes the new config, clearing the read-only attribute first when it is set.
///
/// * `path` - `wp-config.php`.
/// * `content` - the new content.
/// * `read_only` - whether the file is read-only now.
fn write_config(path: &Path, content: &str, read_only: bool) -> std::io::Result<()> {
    if read_only {
        let mut permissions = std::fs::metadata(path)?.permissions();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "the file is made read-only again right after the write"
        )]
        permissions.set_readonly(false);
        std::fs::set_permissions(path, permissions)?;
    }
    std::fs::write(path, content)
}

/// Puts the original config back after a failed change (best effort).
///
/// * `backup` - the copy.
/// * `path` - `wp-config.php`.
/// * `read_only` - whether the file was read-only.
fn restore(backup: &Path, path: &Path, read_only: bool) {
    let Ok(original) = std::fs::read(backup) else {
        return;
    };
    if std::fs::read(path).ok().as_deref() == Some(original.as_slice()) {
        return;
    }
    if let Ok(metadata) = std::fs::metadata(path) {
        let mut permissions = metadata.permissions();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "the file is made read-only again right after the write"
        )]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(path, permissions.clone());
        let _ = std::fs::write(path, &original);
        if read_only {
            permissions.set_readonly(true);
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "<?php\ndefine( 'WP_DEBUG', false );\n\n/* Add any custom values between this line and the \"stop editing\" line. */\n\n\n\n/* That's all, stop editing! Happy publishing. */\n\nrequire_once ABSPATH . 'wp-settings.php';\n";

    fn test_paths(name: &str) -> (Paths, PathBuf) {
        let root = std::env::temp_dir().join(format!("pendevo-wp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let web = root.join("www");
        std::fs::create_dir_all(&web).unwrap();
        (Paths::at(&root), web)
    }

    #[test]
    fn the_settings_go_after_the_custom_line_or_before_stop_editing() {
        let content = with_site_address(SAMPLE).unwrap();
        let custom = content.find("Add any custom values").unwrap();
        let home = content.find("define( 'WP_HOME'").unwrap();
        let stop = content.find("That's all, stop editing").unwrap();
        assert!(custom < home && home < stop);
        assert_eq!(with_site_address(&content), None);

        let old = "<?php\n/* That's all, stop editing! Happy blogging. */\nrequire_once(ABSPATH . 'wp-settings.php');\n";
        let content = with_site_address(old).unwrap();
        assert!(content.find("WP_HOME").unwrap() < content.find("That's all").unwrap());
        assert!(content.starts_with("<?php\n"));

        let bare = "<?php\nrequire_once ABSPATH . 'wp-settings.php';\n";
        let content = with_site_address(bare).unwrap();
        assert!(content.find("WP_HOME").unwrap() < content.find("require_once").unwrap());
        assert_eq!(with_site_address("<?php\n"), None);
    }

    #[test]
    fn a_read_only_config_is_changed_kept_read_only_and_the_backup_removed() {
        let (paths, web) = test_paths("read-only");
        let config = web.join("wp-config.php");
        std::fs::write(&config, SAMPLE).unwrap();
        let mut permissions = std::fs::metadata(&config).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&config, permissions).unwrap();
        assert_eq!(
            site_address(&web),
            Some(SiteAddress::Fixed { read_only: true })
        );

        assert!(add_site_address(&paths, "blog", &web, "20261202-051500").unwrap());
        assert!(
            std::fs::read_to_string(&config)
                .unwrap()
                .contains("WP_HOME")
        );
        assert!(std::fs::metadata(&config).unwrap().permissions().readonly());
        assert!(!paths.backups().join("wordpress").exists());
        assert_eq!(site_address(&web), Some(SiteAddress::Follows));
        assert!(!add_site_address(&paths, "blog", &web, "20261202-051501").unwrap());

        let mut permissions = std::fs::metadata(&config).unwrap().permissions();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "the file is made read-only again right after the write"
        )]
        permissions.set_readonly(false);
        std::fs::set_permissions(&config, permissions).unwrap();
        std::fs::remove_dir_all(web.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_config_one_folder_up_is_found_and_other_projects_are_not_wordpress() {
        let (_, web) = test_paths("parent");
        let public = web.join("public");
        std::fs::create_dir_all(&public).unwrap();
        assert_eq!(site_address(&public), None);
        std::fs::write(web.join("wp-config.php"), SAMPLE).unwrap();
        assert_eq!(config_file(&public), Some(web.join("wp-config.php")));
        assert_eq!(
            site_address(&public),
            Some(SiteAddress::Fixed { read_only: false })
        );
        std::fs::remove_dir_all(web.parent().unwrap()).unwrap();
    }
}
