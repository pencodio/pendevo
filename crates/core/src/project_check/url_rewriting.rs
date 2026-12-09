//! URL rewriting on Nginx (roadmap 37.7): whether the project's Nginx sends a URL that is not
//! a file or folder to `index.php` (the front controller every PHP framework and CMS uses) or
//! serves files only. The Auto setting follows the folder; this module reads it. A pure
//! reading of the folder: no network, no process, no Windows API.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{FolderView, looks_like};
use crate::project::{Project, Template, UrlRewriting};

/// The largest `.htaccess` the reading looks at; a bigger file is read up to this size.
const HTACCESS_LIMIT: u64 = 256 * 1024;

/// What the project's Nginx does with a URL that is not a file or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RewriteMode {
    /// Sends it to `index.php`.
    FrontController,
    /// Answers 404.
    FilesOnly,
}

impl RewriteMode {
    /// Returns the mode as the project page names it: "Send to index.php" or "Files only".
    pub fn label(self) -> &'static str {
        match self {
            RewriteMode::FrontController => UrlRewriting::FrontController.label(),
            RewriteMode::FilesOnly => UrlRewriting::FilesOnly.label(),
        }
    }

    /// Returns the mode as `--json` writes it: `front-controller` or `files-only`.
    pub fn word(self) -> &'static str {
        match self {
            RewriteMode::FrontController => UrlRewriting::FrontController.word(),
            RewriteMode::FilesOnly => UrlRewriting::FilesOnly.word(),
        }
    }
}

/// The URL rewriting of a PHP project: its setting, the mode in effect and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlRewritingInEffect {
    /// The project's setting.
    pub setting: UrlRewriting,
    /// What Nginx does now.
    pub mode: RewriteMode,
    /// Why, in a few words: "Laravel detected", ".htaccess sends to index.php", "Laravel
    /// template", "no front controller found", or "set for this project" for a fixed setting.
    pub reason: String,
    /// What Auto picks for the folder now, whatever the setting; the project page uses it
    /// to explain the Auto choice before it is saved.
    pub auto_mode: RewriteMode,
}

/// Returns the URL rewriting in effect for a project: the fixed setting, or for Auto what
/// the folder reading finds.
///
/// * `project` - the project.
pub fn url_rewriting_in_effect(project: &Project) -> UrlRewritingInEffect {
    let (auto_mode, auto_reason) =
        read_url_rewriting(&project.folder, &project.web_root, project.template);
    let (mode, reason) = match project.url_rewriting {
        UrlRewriting::Auto => (auto_mode, auto_reason),
        UrlRewriting::FrontController => (
            RewriteMode::FrontController,
            "set for this project".to_owned(),
        ),
        UrlRewriting::FilesOnly => (RewriteMode::FilesOnly, "set for this project".to_owned()),
    };
    UrlRewritingInEffect {
        setting: project.url_rewriting,
        mode,
        reason,
        auto_mode,
    }
}

/// Reads what the Auto setting picks for a folder. Send to index.php when the folder looks
/// like Laravel, WordPress, Joomla, Drupal, Symfony or CodeIgniter, or when the web root's
/// `.htaccess` has a `RewriteRule` to `index.php`; when the folder shows neither, a project
/// made from the Laravel, WordPress or Joomla template still sends to index.php (as before
/// 37.7); Files only otherwise.
///
/// * `folder` - the project folder.
/// * `web_root` - the web root, relative to the folder ("" for the folder itself).
/// * `template` - the template the project was made from.
///
/// Returns the mode and why: "Laravel detected", ".htaccess sends to index.php", "Laravel
/// template" or "no front controller found".
pub fn read_url_rewriting(
    folder: &Path,
    web_root: &str,
    template: Template,
) -> (RewriteMode, String) {
    if folder.is_dir() {
        let view = FolderView::read(folder, web_root);
        if let Some(kind) = framework(&view) {
            return (RewriteMode::FrontController, format!("{kind} detected"));
        }
        if htaccess_sends_to_index(&view.web_root.join(".htaccess")) {
            return (
                RewriteMode::FrontController,
                ".htaccess sends to index.php".to_owned(),
            );
        }
    }
    if let Some(name) = front_controller_template(template) {
        return (RewriteMode::FrontController, format!("{name} template"));
    }
    (
        RewriteMode::FilesOnly,
        "no front controller found".to_owned(),
    )
}

/// Returns the name of a template whose projects send to `index.php`: Laravel, WordPress or
/// Joomla; `None` for the others.
///
/// * `template` - the template the project was made from.
fn front_controller_template(template: Template) -> Option<&'static str> {
    match template {
        Template::Laravel => Some("Laravel"),
        Template::WordPress => Some("WordPress"),
        Template::Joomla => Some("Joomla"),
        _ => None,
    }
}

/// Returns the PHP framework or CMS a folder looks like, by its marker files: the 37.1
/// reading for Laravel, WordPress and Joomla, and Drupal, Symfony and CodeIgniter here.
///
/// * `view` - the folder.
fn framework(view: &FolderView) -> Option<&'static str> {
    if let Some(name) = looks_like(view).and_then(|look| front_controller_template(look.kind)) {
        return Some(name);
    }
    let folder = view.folder;
    // Drupal and CodeIgniter 3 keep their code in the served folder, which may be a
    // subfolder (`web/` in a Composer-made Drupal).
    let mut places: Vec<PathBuf> = vec![folder.to_path_buf()];
    if view.web_root != folder {
        places.push(view.web_root.clone());
    }
    let has_file = |base: &Path, name: &str| base.join(name).is_file();
    let drupal = places.iter().any(|base| {
        has_file(base, "core/lib/Drupal.php")
            || (has_file(base, "includes/bootstrap.inc") && has_file(base, "misc/drupal.js"))
    }) || has_file(folder, "web/core/lib/Drupal.php");
    if drupal {
        return Some("Drupal");
    }
    if has_file(folder, "bin/console")
        && (has_file(folder, "symfony.lock") || has_file(folder, "config/bundles.php"))
    {
        return Some("Symfony");
    }
    let codeigniter = (has_file(folder, "spark") && has_file(folder, "app/Config/App.php"))
        || places
            .iter()
            .any(|base| has_file(base, "system/core/CodeIgniter.php"));
    if codeigniter {
        return Some("CodeIgniter");
    }
    None
}

/// Returns whether an `.htaccess` file has a `RewriteRule` whose target is `index.php`, such
/// as `RewriteRule ^ index.php [L]` or `RewriteRule . /index.php [L]`. Comments are skipped.
///
/// * `path` - the `.htaccess` file; a missing or unreadable file gives `false`.
fn htaccess_sends_to_index(path: &Path) -> bool {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(HTACCESS_LIMIT).read_to_end(&mut bytes).is_err() {
        return false;
    }
    let text = String::from_utf8_lossy(&bytes);
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        let is_rule = words
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case("RewriteRule"));
        if !is_rule {
            return false;
        }
        let _pattern = words.next();
        words.next().is_some_and(|target| {
            target
                .trim_matches('"')
                .to_ascii_lowercase()
                .contains("index.php")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes an empty folder for one test.
    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-rewrite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Writes files into a folder, making their parent folders.
    fn write(folder: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    fn read(folder: &Path, web_root: &str) -> (RewriteMode, String) {
        read_url_rewriting(folder, web_root, Template::Blank)
    }

    #[test]
    fn each_framework_is_read_by_its_marker_files() {
        // The kind, the web root and the files of each folder.
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);
        let cases: [Case; 9] = [
            (
                "Laravel",
                "public",
                &[("artisan", ""), ("public/index.php", "")],
            ),
            (
                "WordPress",
                "",
                &[("wp-includes/version.php", ""), ("wp-load.php", "")],
            ),
            (
                "Joomla",
                "",
                &[("administrator/index.php", ""), ("configuration.php", "")],
            ),
            ("Drupal", "", &[("core/lib/Drupal.php", "")]),
            ("Drupal", "web", &[("web/core/lib/Drupal.php", "")]),
            (
                "Drupal",
                "",
                &[("includes/bootstrap.inc", ""), ("misc/drupal.js", "")],
            ),
            (
                "Symfony",
                "public",
                &[("bin/console", ""), ("config/bundles.php", "")],
            ),
            (
                "CodeIgniter",
                "public",
                &[("spark", ""), ("app/Config/App.php", "")],
            ),
            (
                "CodeIgniter",
                "",
                &[("system/core/CodeIgniter.php", ""), ("index.php", "")],
            ),
        ];
        for (index, (kind, web_root, files)) in cases.iter().enumerate() {
            let place = folder(&format!("kind-{index}"));
            write(&place, files);
            assert_eq!(
                read(&place, web_root),
                (RewriteMode::FrontController, format!("{kind} detected")),
                "case {index}"
            );
            let _ = std::fs::remove_dir_all(&place);
        }
    }

    #[test]
    fn an_htaccess_rule_to_index_php_counts_and_other_rules_do_not() {
        let place = folder("htaccess");
        write(&place, &[("index.php", "<?php")]);
        assert_eq!(
            read(&place, ""),
            (
                RewriteMode::FilesOnly,
                "no front controller found".to_owned()
            )
        );
        // A rule to another file, a commented-out rule and `RewriteRule ^index\.php$ -`.
        write(
            &place,
            &[(
                ".htaccess",
                "RewriteEngine On\n# RewriteRule ^ index.php [L]\nRewriteRule ^index\\.php$ - [L]\nRewriteRule ^old$ new.html [R=301]\n",
            )],
        );
        assert_eq!(read(&place, "").0, RewriteMode::FilesOnly);
        for rule in [
            "RewriteRule ^ index.php [L]",
            "  rewriterule . /index.php [L]",
            "RewriteRule ^(.*)$ \"index.php/$1\" [L,QSA]",
            "RewriteRule ^ %{ENV:BASE}/index.php [L]",
        ] {
            write(
                &place,
                &[(".htaccess", &format!("RewriteEngine On\n{rule}\n"))],
            );
            assert_eq!(
                read(&place, ""),
                (
                    RewriteMode::FrontController,
                    ".htaccess sends to index.php".to_owned()
                ),
                "{rule}"
            );
        }
        // Only the web root's .htaccess is read.
        std::fs::create_dir_all(place.join("public")).unwrap();
        assert_eq!(read(&place, "public").0, RewriteMode::FilesOnly);
        let _ = std::fs::remove_dir_all(&place);
    }

    #[test]
    fn a_missing_folder_and_a_plain_folder_serve_files() {
        let place = folder("plain");
        write(&place, &[("index.html", ""), ("composer.json", "{}")]);
        assert_eq!(read(&place, "").0, RewriteMode::FilesOnly);
        let _ = std::fs::remove_dir_all(&place);
        assert_eq!(
            read(&place, ""),
            (
                RewriteMode::FilesOnly,
                "no front controller found".to_owned()
            )
        );
    }

    /// A Laravel, WordPress or Joomla template project sends to index.php even when its
    /// marker files are not there, as before 37.7; the folder reading comes first.
    #[test]
    fn a_framework_template_sends_to_index_when_the_folder_shows_nothing() {
        let place = folder("template");
        write(&place, &[("index.php", "<?php")]);
        for (template, name) in [
            (Template::Laravel, "Laravel"),
            (Template::WordPress, "WordPress"),
            (Template::Joomla, "Joomla"),
        ] {
            assert_eq!(
                read_url_rewriting(&place, "", template),
                (RewriteMode::FrontController, format!("{name} template"))
            );
        }
        for template in [Template::Blank, Template::Existing] {
            assert_eq!(
                read_url_rewriting(&place, "", template).0,
                RewriteMode::FilesOnly
            );
        }
        // What the folder shows wins over the template.
        write(&place, &[(".htaccess", "RewriteRule ^ index.php [L]\n")]);
        assert_eq!(
            read_url_rewriting(&place, "", Template::WordPress).1,
            ".htaccess sends to index.php"
        );
        // A missing folder of a template project still sends to index.php.
        let _ = std::fs::remove_dir_all(&place);
        assert_eq!(
            read_url_rewriting(&place, "public", Template::Laravel),
            (RewriteMode::FrontController, "Laravel template".to_owned())
        );
    }

    #[test]
    fn a_fixed_setting_wins_over_the_folder() {
        let place = folder("fixed");
        write(&place, &[("artisan", ""), ("public/index.php", "")]);
        let mut project = crate::project::tests::php_project("fixed", 8090, 9190);
        project.folder = place.clone();
        project.web_root = "public".to_owned();
        let auto = url_rewriting_in_effect(&project);
        assert_eq!(auto.setting, UrlRewriting::Auto);
        assert_eq!(auto.mode, RewriteMode::FrontController);
        assert_eq!(auto.reason, "Laravel detected");
        project.url_rewriting = UrlRewriting::FilesOnly;
        let fixed = url_rewriting_in_effect(&project);
        assert_eq!(fixed.mode, RewriteMode::FilesOnly);
        assert_eq!(fixed.reason, "set for this project");
        assert_eq!(fixed.auto_mode, RewriteMode::FrontController);
        let _ = std::fs::remove_dir_all(&place);
    }

    #[test]
    fn the_setting_is_read_from_its_words_and_old_files_load_as_auto() {
        assert_eq!(UrlRewriting::parse("AUTO"), Some(UrlRewriting::Auto));
        assert_eq!(
            UrlRewriting::parse("index-php"),
            Some(UrlRewriting::FrontController)
        );
        assert_eq!(
            UrlRewriting::parse("front-controller"),
            Some(UrlRewriting::FrontController)
        );
        assert_eq!(
            UrlRewriting::parse("files-only"),
            Some(UrlRewriting::FilesOnly)
        );
        assert_eq!(UrlRewriting::parse("rewrite"), None);
        let project = crate::project::tests::php_project("old", 8091, 9191);
        let mut value = serde_json::to_value(&project).unwrap();
        value.as_object_mut().unwrap().remove("url_rewriting");
        let loaded: Project = serde_json::from_value(value).unwrap();
        assert_eq!(loaded.url_rewriting, UrlRewriting::Auto);
    }
}
