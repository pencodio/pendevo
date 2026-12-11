//! Which changed files of a project count for live reload, and their URL paths (roadmap 43.3,
//! design updates BX 1, 8 and 10).
//!
//! A `.css` file swaps in without a reload; a `.js`, `.php`, `.twig`, `.html`, `.ini`,
//! `theme.json` or `joomla.asset.json` file reloads the page; anything else does nothing.
//! Files in the fixed left-out folders never count. Only names are looked at: nothing here
//! reads the disk.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// The extensions of files whose change reloads the page (BX 1); `.ini` is for Joomla's
/// language files.
const RELOAD_EXTENSIONS: [&str; 5] = ["js", "php", "twig", "html", "ini"];

/// The file names whose change reloads the page although their extension does not (BX 1).
const RELOAD_FILES: [&str; 2] = ["theme.json", "joomla.asset.json"];

/// Folders left out at any depth (BX 10).
const LEFT_OUT_ANYWHERE: [&str; 8] = [
    "node_modules",
    ".git",
    "vendor",
    ".idea",
    ".vscode",
    "cache",
    "tmp",
    "logs",
];

/// Folders left out when they start at the project folder or at the web root (BX 10 and
/// the owner's decision 6 of roadmap 43).
const LEFT_OUT_FROM_ROOT: [&[&str]; 7] = [
    &["wp-content", "uploads"],
    &["wp-content", "cache"],
    &["administrator", "cache"],
    &["storage"],
    &["bootstrap", "cache"],
    &["var"],
    &["wp-content", "upgrade"],
];

/// What a changed file does to the open pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// A stylesheet: the page swaps it without a reload.
    Css,
    /// The page reloads.
    Reload,
}

/// The project a watch is for: its name, its folder and its web root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedProject {
    /// The project's name, for the hub and the notices.
    pub name: String,
    /// The project folder, which the watch holds.
    pub folder: PathBuf,
    /// The web root: the project folder or a folder inside it, such as `public`.
    pub web_root: PathBuf,
}

impl WatchedProject {
    /// Returns what a changed file does, or `None` when it does nothing: a file of another
    /// kind, a file in a left-out folder, or a path outside the project folder.
    ///
    /// * `path` - the changed file.
    pub fn classify(&self, path: &Path) -> Option<ChangeKind> {
        let parts = relative_parts(path, &self.folder)?;
        if parts.is_empty() || self.is_left_out(&parts, path) {
            return None;
        }
        kind_of(path)
    }

    /// Returns whether a file is in a left-out folder.
    ///
    /// * `parts` - the file's path from the project folder, its name last.
    /// * `path` - the file.
    fn is_left_out(&self, parts: &[String], path: &Path) -> bool {
        let folders = folder_parts(parts);
        let anywhere = folders
            .iter()
            .any(|folder| LEFT_OUT_ANYWHERE.contains(&folder.as_str()));
        if anywhere || starts_with_left_out(&folders) {
            return true;
        }
        match relative_parts(path, &self.web_root) {
            Some(from_web_root) => starts_with_left_out(&folder_parts(&from_web_root)),
            None => false,
        }
    }

    /// Returns a file's URL path: its path from the web root with `/` between the parts, such
    /// as `/wp-content/themes/x/style.css`. A file outside the web root (Laravel's
    /// `resources/css`) has none.
    ///
    /// * `path` - the file.
    pub fn url_path(&self, path: &Path) -> Option<String> {
        let parts = relative_parts(path, &self.web_root)?;
        if parts.is_empty() {
            return None;
        }
        Some(format!("/{}", parts.join("/")))
    }

    /// Returns a file's path from the project folder with `/` between the parts, for notices
    /// ("wp-content/wflogs/config.php"); the whole path when it is outside the folder.
    ///
    /// * `path` - the file.
    pub fn shown_path(&self, path: &Path) -> String {
        match relative_parts(path, &self.folder) {
            Some(parts) if !parts.is_empty() => parts.join("/"),
            _ => path.display().to_string(),
        }
    }
}

/// Returns what a file does by its name alone, or `None` when it does nothing.
///
/// * `path` - the file.
pub fn kind_of(path: &Path) -> Option<ChangeKind> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if RELOAD_FILES.contains(&name.as_str()) {
        return Some(ChangeKind::Reload);
    }
    let extension = Path::new(&name).extension()?.to_string_lossy().into_owned();
    if extension == "css" {
        return Some(ChangeKind::Css);
    }
    if RELOAD_EXTENSIONS.contains(&extension.as_str()) {
        return Some(ChangeKind::Reload);
    }
    None
}

/// Returns the parts of a path below a folder, compared without case as Windows does; the
/// parts keep their own case.
///
/// * `path` - the path.
/// * `base` - the folder.
///
/// Returns the parts, empty when the path is the folder itself, or `None` when the path is
/// not in the folder.
pub fn relative_parts(path: &Path, base: &Path) -> Option<Vec<String>> {
    let mut rest = path
        .components()
        .filter(|component| *component != Component::CurDir);
    for base_part in base.components() {
        if base_part == Component::CurDir {
            continue;
        }
        let path_part = rest.next()?;
        if !same_part(base_part.as_os_str(), path_part.as_os_str()) {
            return None;
        }
    }
    let mut parts = Vec::new();
    for component in rest {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }
    Some(parts)
}

/// Returns whether two parts of a path are the same, ignoring case and the kind of slash.
///
/// * `first` - one part.
/// * `second` - the other.
fn same_part(first: &OsStr, second: &OsStr) -> bool {
    let clean = |part: &OsStr| part.to_string_lossy().to_lowercase().replace('/', "\\");
    clean(first) == clean(second)
}

/// Returns the folder parts of a relative path (all but the file name), in lower case.
///
/// * `parts` - the relative path, its file name last.
fn folder_parts(parts: &[String]) -> Vec<String> {
    let folders = parts.len().saturating_sub(1);
    parts
        .iter()
        .take(folders)
        .map(|part| part.to_lowercase())
        .collect()
}

/// Returns whether relative folder parts start with one of the folders left out from the
/// project folder or the web root.
///
/// * `folders` - the folder parts, in lower case.
fn starts_with_left_out(folders: &[String]) -> bool {
    LEFT_OUT_FROM_ROOT.iter().any(|left_out| {
        folders.len() >= left_out.len()
            && left_out
                .iter()
                .zip(folders)
                .all(|(wanted, found)| *wanted == found.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WordPress project at `D:\www\blog-wp`, its web root the project folder.
    fn wordpress() -> WatchedProject {
        WatchedProject {
            name: "blog-wp".to_owned(),
            folder: PathBuf::from("D:\\www\\blog-wp"),
            web_root: PathBuf::from("D:\\www\\blog-wp"),
        }
    }

    /// A Laravel project at `D:\www\shop`, its web root `public`.
    fn laravel() -> WatchedProject {
        WatchedProject {
            name: "shop".to_owned(),
            folder: PathBuf::from("D:\\www\\shop"),
            web_root: PathBuf::from("D:\\www\\shop\\public"),
        }
    }

    #[test]
    fn only_css_and_the_reload_kinds_count() {
        let project = wordpress();
        let theme = "D:\\www\\blog-wp\\wp-content\\themes\\x";
        let kind = |name: &str| project.classify(&PathBuf::from(format!("{theme}\\{name}")));
        assert_eq!(kind("style.css"), Some(ChangeKind::Css));
        assert_eq!(kind("STYLE.CSS"), Some(ChangeKind::Css));
        assert_eq!(kind("style.min.css"), Some(ChangeKind::Css));
        for name in [
            "index.php",
            "app.js",
            "single.twig",
            "part.html",
            "en-GB.tpl_x.ini",
            "theme.json",
            "joomla.asset.json",
        ] {
            assert_eq!(kind(name), Some(ChangeKind::Reload), "{name}");
        }
        for name in [
            "style.scss",
            "style.css.map",
            "logo.png",
            "package.json",
            "README",
        ] {
            assert_eq!(kind(name), None, "{name}");
        }
    }

    #[test]
    fn left_out_folders_never_count() {
        let project = wordpress();
        let counts = |relative: &str| {
            project
                .classify(&PathBuf::from(format!("D:\\www\\blog-wp\\{relative}")))
                .is_some()
        };
        // At any depth.
        for relative in [
            "node_modules\\x\\index.js",
            "wp-content\\themes\\x\\node_modules\\y\\a.js",
            ".git\\hooks\\pre-commit.php",
            "wp-content\\plugins\\p\\vendor\\autoload.php",
            ".idea\\a.php",
            ".vscode\\a.js",
            "wp-content\\plugins\\p\\cache\\page.html",
            "tmp\\a.php",
            "wp-content\\themes\\x\\logs\\a.php",
            "Node_Modules\\x\\index.js",
        ] {
            assert!(!counts(relative), "{relative}");
        }
        // From the project folder.
        for relative in [
            "wp-content\\uploads\\2026\\a.css",
            "wp-content\\upgrade\\x\\a.php",
            "administrator\\cache\\a.php",
            "storage\\framework\\views\\a.php",
            "bootstrap\\cache\\config.php",
            "var\\cache\\a.php",
            "WP-Content\\Uploads\\a.css",
        ] {
            assert!(!counts(relative), "{relative}");
        }
        // The same names deeper are not left out, nor is a file named like a folder.
        assert!(counts("wp-content\\themes\\x\\storage\\a.php"));
        assert!(counts("wp-content\\themes\\x\\var\\a.php"));
        assert!(counts("wp-content\\themes\\x\\style.css"));
        assert!(counts("index.php"));
        // Outside the project folder, or the folder itself.
        assert!(
            project
                .classify(Path::new("D:\\www\\other\\index.php"))
                .is_none()
        );
        assert!(project.classify(Path::new("D:\\www\\blog-wp")).is_none());
    }

    #[test]
    fn left_out_folders_also_count_from_the_web_root() {
        let project = WatchedProject {
            name: "site".to_owned(),
            folder: PathBuf::from("D:\\www\\site"),
            web_root: PathBuf::from("D:\\www\\site\\web"),
        };
        assert!(
            project
                .classify(Path::new("D:\\www\\site\\web\\wp-content\\uploads\\a.css"))
                .is_none()
        );
        assert!(
            project
                .classify(Path::new("D:\\www\\site\\web\\wp-content\\themes\\a.css"))
                .is_some()
        );
    }

    #[test]
    fn a_file_maps_to_its_url_path_by_the_web_root() {
        let blog = wordpress();
        assert_eq!(
            blog.url_path(Path::new(
                "D:\\www\\blog-wp\\wp-content\\themes\\x\\style.css"
            ))
            .as_deref(),
            Some("/wp-content/themes/x/style.css")
        );
        // Another case or slash in the reported path still maps.
        assert_eq!(
            blog.url_path(Path::new("d:/WWW/blog-wp/style.css"))
                .as_deref(),
            Some("/style.css")
        );
        let shop = laravel();
        assert_eq!(
            shop.url_path(Path::new("D:\\www\\shop\\public\\css\\app.css"))
                .as_deref(),
            Some("/css/app.css")
        );
        // Outside the web root: no URL.
        assert_eq!(
            shop.url_path(Path::new("D:\\www\\shop\\resources\\css\\app.css")),
            None
        );
        assert_eq!(shop.url_path(Path::new("D:\\www\\shop\\public")), None);
        assert_eq!(
            blog.shown_path(Path::new(
                "D:\\www\\blog-wp\\wp-content\\wflogs\\config.php"
            )),
            "wp-content/wflogs/config.php"
        );
    }
}
