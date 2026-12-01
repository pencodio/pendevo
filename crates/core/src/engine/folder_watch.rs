//! The project folder watch (spec: "Suggested start command"): when `package.json`, a
//! lockfile or `composer.json` appears or changes in a project folder, the folder is read
//! again, so the suggestion bar and the On start commands dialog follow without a restart.
//! The window getting focus reads every folder too, for folders the watch cannot see.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use super::{Core, Event};

/// Files whose change makes a project folder be read again.
const WATCHED_FILES: [&str; 8] = [
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "composer.json",
    ".htaccess",
];

/// Watches the code folders of all projects, without subfolders.
pub(super) struct FolderWatch {
    watcher: Option<RecommendedWatcher>,
    /// Folders being watched now.
    watched: Vec<PathBuf>,
}

impl FolderWatch {
    /// Starts the watcher. When Windows refuses, nothing is watched and the focus re-check
    /// still works.
    ///
    /// * `events` - the engine's channel.
    pub fn new(events: Sender<Event>) -> FolderWatch {
        let handler = move |result: notify::Result<notify::Event>| {
            let Ok(event) = result else {
                return;
            };
            for path in event.paths {
                if is_watched_file(&path)
                    && let Some(folder) = path.parent()
                {
                    let _ = events.send(Event::FolderChanged {
                        folder: folder.to_path_buf(),
                    });
                }
            }
        };
        FolderWatch {
            watcher: notify::recommended_watcher(handler).ok(),
            watched: Vec::new(),
        }
    }

    /// Watches exactly these folders: new ones are added, gone ones removed. A folder that
    /// does not exist yet is tried again on the next call.
    ///
    /// * `folders` - the project folders.
    pub fn sync(&mut self, folders: &[PathBuf]) {
        let Some(watcher) = self.watcher.as_mut() else {
            return;
        };
        let mut still = Vec::new();
        for folder in &self.watched {
            if folders.contains(folder) && folder.is_dir() {
                still.push(folder.clone());
            } else {
                let _ = watcher.unwatch(folder);
            }
        }
        for folder in folders {
            if still.contains(folder) || !folder.is_dir() {
                continue;
            }
            if watcher.watch(folder, RecursiveMode::NonRecursive).is_ok() {
                still.push(folder.clone());
            }
        }
        self.watched = still;
    }
}

/// Returns whether a changed file is one that changes what a folder suggests.
///
/// * `path` - the changed file.
fn is_watched_file(path: &Path) -> bool {
    match path.file_name() {
        Some(name) => {
            let name = name.to_string_lossy().to_lowercase();
            WATCHED_FILES.contains(&name.as_str())
        }
        None => false,
    }
}

/// Returns whether two folders are the same, ignoring case and a trailing separator.
///
/// * `first` - one folder.
/// * `second` - the other.
fn same_folder(first: &Path, second: &Path) -> bool {
    let clean = |path: &Path| {
        path.to_string_lossy()
            .to_lowercase()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_owned()
    };
    clean(first) == clean(second)
}

impl Core {
    /// Watches the folders of the current projects.
    pub(super) fn sync_folder_watch(&mut self) {
        let mut folders = Vec::new();
        for entry in &self.projects {
            if !folders.contains(&entry.project.folder) {
                folders.push(entry.project.folder.clone());
            }
        }
        self.folder_watch.sync(&folders);
    }

    /// Reads a changed project folder again.
    ///
    /// * `folder` - the folder where a watched file changed.
    pub(super) fn on_folder_changed(&mut self, folder: &Path) {
        for entry in &mut self.projects {
            if same_folder(&entry.project.folder, folder) {
                entry.read_folder();
                self.dirty = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_manifest_and_lock_files_count() {
        assert!(is_watched_file(Path::new("D:\\www\\site\\package.json")));
        assert!(is_watched_file(Path::new("D:\\www\\site\\Composer.json")));
        assert!(!is_watched_file(Path::new("D:\\www\\site\\index.ts")));
        assert!(same_folder(
            Path::new("D:\\WWW\\Site\\"),
            Path::new("d:/www/site")
        ));
    }

    #[test]
    fn a_new_package_json_is_reported() {
        let folder = std::env::temp_dir().join(format!("pendevo-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut watch = FolderWatch::new(sender);
        watch.sync(std::slice::from_ref(&folder));
        std::fs::write(folder.join("readme.md"), "x").unwrap();
        std::fs::write(folder.join("package.json"), "{}").unwrap();
        let event = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("no change was reported");
        match event {
            Event::FolderChanged { folder: changed } => assert!(same_folder(&changed, &folder)),
            other => unreachable!("unexpected event {other:?}"),
        }
        watch.sync(&[]);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
