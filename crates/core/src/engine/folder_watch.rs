//! The project folder watch (spec: "Suggested start command"): when `package.json`, a
//! lockfile or `composer.json` appears or changes in a project folder, the folder is read
//! again, so the suggestion bar and the On start commands dialog follow without a restart.
//! The window getting focus reads every folder too, for folders the watch cannot see. The
//! files the project check reads (`.env`, `wp-config.php`, …) and the folder going away make
//! the project be checked again (roadmap 37.2). A change of the URL rewriting in effect
//! reloads a running project's Nginx (roadmap 37.7). The parked folders and their subfolders
//! that wait for files are watched too: an entry made, deleted or renamed in them makes the
//! engine look at them again (roadmap 39).
//!
//! Only the project folder itself is watched, never a folder inside it: Windows refuses to
//! rename or move a folder while a folder inside it is open, so a watched web root
//! (`public/`) kept a Laravel project from being renamed or moved to the Recycle Bin (roadmap
//! 39.7). The web root's `.htaccess` is read again on window focus, when the project page
//! opens, on Start and when a watched file of the project folder changes. The code folder of
//! a project being deleted is not watched while it is moved or deleted.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use super::{Core, Event};

/// Files whose change makes a project folder be read and checked again: the manifests and
/// lockfiles the start command comes from, and the files the project check reads (roadmap
/// 37.2).
const WATCHED_FILES: [&str; 13] = [
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "composer.json",
    ".htaccess",
    ".env",
    "wp-config.php",
    "configuration.php",
    ".nvmrc",
    "artisan",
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
        let handler = move |result| report_change(result, &events);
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

fn report_change(result: notify::Result<notify::Event>, events: &Sender<Event>) {
    let event = match result {
        Ok(event) => event,
        Err(error) => {
            // notify reports a folder deleted between two reads as an error, not as removed.
            for folder in error.paths {
                let _ = events.send(Event::FolderChanged { folder });
            }
            return;
        }
    };
    // A watched folder that is deleted reports itself as removed; the project whose
    // folder it is gets checked (other removed paths match no project).
    let removed_folder = matches!(
        event.kind,
        notify::EventKind::Remove(notify::event::RemoveKind::Folder)
    );
    // An entry made, deleted or renamed: the folder it is in may be a parked folder
    // or a folder that waits for files (roadmap 39); the engine decides.
    let entries_changed = matches!(
        event.kind,
        notify::EventKind::Create(_)
            | notify::EventKind::Remove(_)
            | notify::EventKind::Modify(notify::event::ModifyKind::Name(_))
    );
    for path in event.paths {
        if entries_changed && let Some(folder) = path.parent() {
            let _ = events.send(Event::FolderEntriesChanged {
                folder: folder.to_path_buf(),
            });
        }
        if removed_folder {
            let _ = events.send(Event::FolderChanged {
                folder: path.clone(),
            });
        }
        if is_watched_file(&path)
            && let Some(folder) = path.parent()
        {
            let _ = events.send(Event::FolderChanged {
                folder: folder.to_path_buf(),
            });
        }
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
    /// Watches the folders of the current projects and the parked folders, and brings the
    /// live reload watches in line too, so neither holds a code folder that is moved or
    /// deleted next.
    pub(super) fn sync_folder_watch(&mut self) {
        let folders = self.folders_to_watch();
        self.folder_watch.sync(&folders);
        self.sync_live_reload();
    }

    /// Returns the folders the watch holds: each project folder (never its web root or
    /// another folder inside it), the parked folders and their subfolders that wait for
    /// files. The code folder of a project being deleted is left out while it is moved or
    /// deleted, so nothing PenDevo holds can stop the move (roadmap 39.7).
    pub(super) fn folders_to_watch(&self) -> Vec<PathBuf> {
        let removing: Vec<&Path> = self
            .projects
            .iter()
            .filter(|entry| entry.is_removing_code())
            .map(|entry| entry.project.folder.as_path())
            .collect();
        let project_folders = self
            .projects
            .iter()
            .map(|entry| entry.project.folder.clone());
        // The parked folders, for subfolders made, deleted or renamed, and the subfolders
        // that wait for files (roadmap 39).
        let parked_folders = self
            .parked_folders()
            .into_iter()
            .chain(self.parked.waiting());
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in project_folders.chain(parked_folders) {
            let removed = removing.iter().any(|removed| same_folder(removed, &folder));
            if removed || folders.contains(&folder) {
                continue;
            }
            folders.push(folder);
        }
        folders
    }

    /// Reads a changed project folder again, with its web root's `.htaccess`.
    ///
    /// * `folder` - the project folder where a watched file changed, or that went away.
    pub(super) fn on_folder_changed(&mut self, folder: &Path) {
        let mut gone = false;
        for index in 0..self.projects.len() {
            let project = &self.projects[index].project;
            if same_folder(&project.folder, folder) {
                self.reread_folder(index);
                self.check_project_at(index);
                gone |= !folder.is_dir();
                self.dirty = true;
            }
        }
        if gone {
            // The watch of a folder that went away ends; it starts again once it is back.
            self.sync_folder_watch();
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
    fn a_folder_whose_watch_ends_with_an_error_is_checked_again() {
        let folder = PathBuf::from("D:\\www\\site");
        let (sender, receiver) = std::sync::mpsc::channel();
        let error = notify::Error::generic("access denied").add_path(folder.clone());
        report_change(Err(error), &sender);
        match receiver.try_recv() {
            Ok(Event::FolderChanged { folder: changed }) => assert_eq!(changed, folder),
            other => unreachable!("unexpected event {other:?}"),
        }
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
        loop {
            let event = receiver
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("no change was reported");
            match event {
                Event::FolderChanged { folder: changed } => {
                    assert!(same_folder(&changed, &folder));
                    break;
                }
                // New entries are reported for the parked folders too (roadmap 39).
                Event::FolderEntriesChanged { folder: changed } => {
                    assert!(same_folder(&changed, &folder));
                }
                other => unreachable!("unexpected event {other:?}"),
            }
        }
        watch.sync(&[]);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
