//! The hints that stop "I edited it but nothing changed" (roadmap 43.5, design updates BX 6):
//! cache and minify plugins found in a project's folder, and Joomla's page cache.
//!
//! The engine reads them with the rest of the folder ([`crate::engine`] `read_folder`) and the
//! Behaviour tab (1.3vb) and `pendevo describe` show them while live reload is on.

use std::path::Path;

use crate::api::{HintPiece, LiveHint};

/// A plugin that sends its own copies of CSS and JS: where its folder is, and its name.
struct CachePlugin {
    /// The folder, from the web root.
    folder: &'static str,
    /// The name the hint shows.
    name: &'static str,
}

/// The plugins of BX 6, in the order their hints show.
const CACHE_PLUGINS: [CachePlugin; 4] = [
    CachePlugin {
        folder: "wp-content/plugins/autoptimize",
        name: "Autoptimize",
    },
    CachePlugin {
        folder: "wp-content/plugins/wp-rocket",
        name: "WP Rocket",
    },
    CachePlugin {
        folder: "wp-content/plugins/litespeed-cache",
        name: "LiteSpeed Cache",
    },
    CachePlugin {
        folder: "plugins/system/jchoptimize",
        name: "JCH Optimize",
    },
];

/// How deep the page cache folder is searched for a file.
const PAGE_CACHE_DEPTH: usize = 3;

/// Reads a project's web root for the hints of design updates BX 6.
///
/// * `web_root` - the folder the project serves.
///
/// Returns one hint per find: each plugin folder, then the Joomla page cache.
pub fn folder_hints(web_root: &Path) -> Vec<LiveHint> {
    let mut hints = Vec::new();
    for plugin in &CACHE_PLUGINS {
        if web_root.join(plugin.folder).is_dir() {
            hints.push(plugin_hint(plugin.name));
        }
    }
    if has_files(&web_root.join("cache").join("page"), PAGE_CACHE_DEPTH) {
        hints.push(page_cache_hint());
    }
    hints
}

/// Returns the hint of a cache or minify plugin.
///
/// * `name` - the plugin's name.
fn plugin_hint(name: &str) -> LiveHint {
    LiveHint {
        title: format!("{name} is installed."),
        text: vec![HintPiece::plain(
            "When it is active it sends its own copies of CSS and JS, and a change may not \
             show. Turn it off while you work.",
        )],
    }
}

/// Returns the hint of Joomla's page cache.
fn page_cache_hint() -> LiveHint {
    LiveHint {
        title: "Page cache found.".to_owned(),
        text: vec![
            HintPiece::plain("The folder "),
            HintPiece::code("cache\\page"),
            HintPiece::plain(
                " holds cached pages. While System - Page Cache is on, Joomla sends those \
                 copies and a change may not show. Turn it off while you work.",
            ),
        ],
    }
}

/// Returns whether a folder holds a file, looking into its folders down to a depth.
///
/// * `folder` - the folder.
/// * `depth` - how many levels of folders below it are searched.
fn has_files(folder: &Path, depth: usize) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() {
            return true;
        }
        if kind.is_dir() && depth > 0 && has_files(&entry.path(), depth - 1) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes an empty folder for one test.
    fn empty_folder(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-live-hints-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_folder_without_plugins_has_no_hints() {
        let folder = empty_folder("none");
        std::fs::create_dir_all(folder.join("wp-content/plugins/akismet")).unwrap();
        assert!(folder_hints(&folder).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn each_cache_plugin_gets_its_own_hint_with_its_name() {
        let folder = empty_folder("plugins");
        for plugin in [
            "wp-content/plugins/litespeed-cache",
            "wp-content/plugins/autoptimize",
            "wp-content/plugins/wp-rocket",
            "plugins/system/jchoptimize",
        ] {
            std::fs::create_dir_all(folder.join(plugin)).unwrap();
        }
        let titles: Vec<String> = folder_hints(&folder)
            .into_iter()
            .map(|hint| hint.title)
            .collect();
        assert_eq!(
            titles,
            [
                "Autoptimize is installed.",
                "WP Rocket is installed.",
                "LiteSpeed Cache is installed.",
                "JCH Optimize is installed.",
            ]
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_plugin_hint_reads_as_the_design_says() {
        let folder = empty_folder("text");
        std::fs::create_dir_all(folder.join("wp-content/plugins/autoptimize")).unwrap();
        let hints = folder_hints(&folder);
        assert_eq!(
            hints[0].sentence(),
            "Autoptimize is installed. When it is active it sends its own copies of CSS and JS, \
             and a change may not show. Turn it off while you work."
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_plugin_file_is_not_a_plugin_folder() {
        let folder = empty_folder("file");
        std::fs::create_dir_all(folder.join("wp-content/plugins")).unwrap();
        std::fs::write(folder.join("wp-content/plugins/autoptimize"), "").unwrap();
        assert!(folder_hints(&folder).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_page_cache_hint_needs_a_file_in_cache_page_and_marks_the_folder_as_code() {
        let folder = empty_folder("page-cache");
        std::fs::create_dir_all(folder.join("cache/page/sub")).unwrap();
        assert!(
            folder_hints(&folder).is_empty(),
            "an empty cache\\page is no hint"
        );
        std::fs::write(folder.join("cache/page/sub/abc.php"), "").unwrap();
        let hints = folder_hints(&folder);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].title, "Page cache found.");
        assert_eq!(
            hints[0].text_line(),
            "The folder cache\\page holds cached pages. While System - Page Cache is on, Joomla \
             sends those copies and a change may not show. Turn it off while you work."
        );
        let code: Vec<&str> = hints[0]
            .text
            .iter()
            .filter(|piece| piece.code)
            .map(|piece| piece.text.as_str())
            .collect();
        assert_eq!(code, ["cache\\page"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
