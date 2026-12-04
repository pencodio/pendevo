//! The stale `public/hot` warning (design updates AG.5): a running PHP project whose
//! `public/hot` names a Vite dev server that does not answer, and Remove public/hot.

use std::time::{Duration, Instant, SystemTime};

use super::{Core, Event};
use crate::api::NoticeLevel;
use crate::project::{ProjectId, Runtime};
use crate::runtime::vite_hot::{CONNECT_TIMEOUT, hot_file, is_stale, remove_hot_file};

/// How often the `public/hot` files of running PHP projects are looked at (a file read of
/// its metadata only).
pub(super) const HOT_SCAN: Duration = Duration::from_secs(2);

/// How often an unchanged `public/hot` is checked again by connecting to its address.
const HOT_RECHECK: Duration = Duration::from_secs(10);

/// What the engine knows about a project's `public/hot` file.
#[derive(Debug, Clone, Default)]
pub(super) struct HotCheck {
    /// The file exists and its address did not answer at the last check.
    pub stale: bool,
    /// A check runs on a worker thread.
    checking: bool,
    /// When the last check ended.
    last_check: Option<Instant>,
    /// The file's modified time at the last check, so a rewritten file is checked at once.
    modified: Option<SystemTime>,
}

impl Core {
    /// Looks at the `public/hot` file of each running PHP project and checks its address on a
    /// worker thread when the file is new or changed, or every [`HOT_RECHECK`]. The answer
    /// arrives as [`Event::HotChecked`].
    pub(super) fn scan_hot_files(&mut self) {
        let mut changed = false;
        for entry in &mut self.projects {
            let running = matches!(entry.project.runtime, Runtime::Php(_)) && entry.is_up();
            let modified = if running {
                std::fs::metadata(hot_file(&entry.project.folder))
                    .ok()
                    .filter(|metadata| metadata.is_file())
                    .map(|metadata| metadata.modified().ok())
            } else {
                None
            };
            let Some(modified) = modified else {
                if entry.hot.stale {
                    changed = true;
                }
                let checking = entry.hot.checking;
                entry.hot = HotCheck {
                    checking,
                    ..HotCheck::default()
                };
                continue;
            };
            let due = match entry.hot.last_check {
                None => true,
                Some(at) => entry.hot.modified != modified || at.elapsed() >= HOT_RECHECK,
            };
            if !due || entry.hot.checking {
                continue;
            }
            entry.hot.checking = true;
            entry.hot.modified = modified;
            let name = entry.project.name.clone();
            let folder = entry.project.folder.clone();
            let events = self.events.clone();
            std::thread::spawn(move || {
                let stale = is_stale(&folder, CONNECT_TIMEOUT);
                let _ = events.send(Event::HotChecked { name, stale });
            });
        }
        if changed {
            self.dirty = true;
        }
    }

    /// Keeps the result of a `public/hot` check. A project that stopped meanwhile gets no
    /// warning. A new warning also becomes a notice, so the footer names it.
    ///
    /// * `name` - the project.
    /// * `stale` - the file's address did not answer.
    pub(super) fn on_hot_checked(&mut self, name: &ProjectId, stale: bool) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &mut self.projects[index];
        entry.hot.checking = false;
        entry.hot.last_check = Some(Instant::now());
        let stale = stale && entry.is_up();
        if entry.hot.stale != stale {
            entry.hot.stale = stale;
            self.dirty = true;
            if stale {
                // The footer names the warning (design updates AG.5).
                self.notify(
                    NoticeLevel::Warning,
                    format!("{name} has a stale public/hot"),
                );
            }
        }
    }

    /// Deletes a project's `public/hot` file (Remove public/hot); the warning goes away.
    ///
    /// * `name` - the project.
    pub(super) fn remove_vite_hot(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let folder = self.projects[index].project.folder.clone();
        match remove_hot_file(&folder) {
            Ok(()) => {
                let checking = self.projects[index].hot.checking;
                self.projects[index].hot = HotCheck {
                    checking,
                    ..HotCheck::default()
                };
                self.dirty = true;
            }
            Err(message) => self.notify(NoticeLevel::Error, message),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::projects::ProjectEntry;
    use super::*;

    /// A stale `public/hot` becomes a warning notice once, so the footer names it.
    #[test]
    fn a_stale_hot_file_becomes_a_footer_notice_once() {
        let root = std::env::temp_dir().join(format!("pendevo-hot-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = crate::paths::Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let project = crate::project::tests::php_project("shop-api", 8081, 8181);
        let name = project.name.clone();
        let mut entry = ProjectEntry::new(project);
        entry.set_busy_for_test(true);
        core.projects.push(entry);

        let notices = core.notices.len();
        core.on_hot_checked(&name, true);
        assert_eq!(core.notices.len(), notices + 1);
        let notice = core.notices.last().unwrap();
        assert_eq!(notice.level, NoticeLevel::Warning);
        assert_eq!(notice.text, "shop-api has a stale public/hot");

        // The same answer again adds nothing; a fresh file and a new stale one add one more.
        core.on_hot_checked(&name, true);
        assert_eq!(core.notices.len(), notices + 1);
        core.on_hot_checked(&name, false);
        assert_eq!(core.notices.len(), notices + 1);
        core.on_hot_checked(&name, true);
        assert_eq!(core.notices.len(), notices + 2);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }
}
