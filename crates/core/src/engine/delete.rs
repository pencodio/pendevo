//! Delete project (spec: 1.6; roadmap 39.6). A running project is stopped first; then its
//! settings, generated config, logs and proxy route go. Outside parked folders its code folder
//! is kept. In a parked folder the project is the folder, so keeping the folder would bring
//! the project back at the next look: its code folder goes to the Recycle Bin first, and the
//! project is removed only once the folder is gone. When the Recycle Bin refuses, nothing is
//! deleted and Delete can be asked again as a permanent delete. Databases are never dropped.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use super::{Core, Event};
use crate::api::{
    CodeFolderFate, CodeRemoval, DeleteOutcome, DeleteResult, NoticeLevel,
    delete_removes_code_folder,
};
use crate::project::{self, ProjectId};
use crate::recycle_bin::Recycled;

/// A Delete waiting for the project to stop, or for its code folder to be moved.
#[derive(Debug)]
pub(crate) struct PendingDelete {
    /// What happens to the code folder: kept, moved to the Recycle Bin, or deleted for good.
    pub code: CodeFolderFate,
    /// Whoever waits for the outcome (the command pipe).
    pub done: Vec<Sender<DeleteOutcome>>,
}

impl PendingDelete {
    /// Returns a Delete that keeps the code folder, with nobody waiting.
    pub(super) fn keep() -> PendingDelete {
        PendingDelete {
            code: CodeFolderFate::Kept,
            done: Vec::new(),
        }
    }
}

/// What the worker that moved or deleted a code folder found.
#[derive(Debug)]
pub(super) enum Removal {
    /// The folder is gone, as asked.
    Done(CodeFolderFate),
    /// The Recycle Bin would not take it; it is still there.
    Refused(String),
    /// The move or delete failed; the text says why.
    Failed(String),
}

impl Core {
    /// Deletes a project: stops it first when it runs, then, in a parked folder, moves its
    /// code folder to the Recycle Bin (or deletes it for good with `permanent`), and removes
    /// its settings, generated config, logs and proxy route. Databases stay.
    ///
    /// * `name` - the project.
    /// * `permanent` - delete a code folder in a parked folder for good instead of moving it
    ///   to the Recycle Bin; asked after the Recycle Bin refused.
    /// * `done` - gets the outcome, if someone waits for it.
    pub(super) fn delete_project(
        &mut self,
        name: &ProjectId,
        permanent: bool,
        done: Option<Sender<DeleteOutcome>>,
    ) {
        let Some(index) = self.project_index(name) else {
            if let Some(done) = done {
                let _ = done.send(DeleteOutcome {
                    project: name.to_string(),
                    folder: PathBuf::new(),
                    result: DeleteResult::Failed(format!("There is no project {name}.")),
                    linked: Vec::new(),
                    message: format!("There is no project {name}."),
                });
            }
            return;
        };
        let code = self.code_folder_fate(index, permanent);
        let entry = &mut self.projects[index];
        if let Some(pending) = entry.delete_after_stop.as_mut() {
            // A Delete runs already: this one waits for the same outcome.
            pending.done.extend(done);
            return;
        }
        entry.code_removal = None;
        entry.delete_after_stop = Some(PendingDelete {
            code,
            done: done.into_iter().collect(),
        });
        if entry.is_up() || entry.is_busy() {
            self.stop_project(name, false);
            return;
        }
        self.finish_delete(name);
    }

    /// Returns what a Delete does with a project's code folder: in a parked folder it goes to
    /// the Recycle Bin (or for good when asked), unless another project uses the same folder;
    /// elsewhere it is kept.
    ///
    /// * `index` - the project's place in the list.
    /// * `permanent` - a permanent delete was asked for.
    fn code_folder_fate(&self, index: usize, permanent: bool) -> CodeFolderFate {
        let folder = &self.projects[index].project.folder;
        let others = self
            .projects
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, entry)| entry.project.folder.as_path());
        if !delete_removes_code_folder(&self.parked_view(), folder, others) {
            return CodeFolderFate::Kept;
        }
        if permanent {
            CodeFolderFate::DeletedPermanently
        } else {
            CodeFolderFate::Recycled
        }
    }

    /// Carries out a Delete once the project is stopped: removes the project, or first moves
    /// or deletes its code folder on a worker thread.
    ///
    /// * `name` - the project.
    pub(super) fn finish_delete(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let entry = &mut self.projects[index];
        let code = entry
            .delete_after_stop
            .as_ref()
            .map_or(CodeFolderFate::Kept, |pending| pending.code);
        if code == CodeFolderFate::Kept {
            self.remove_project(name, CodeFolderFate::Kept);
            return;
        }
        entry.code_removal = Some(if code == CodeFolderFate::Recycled {
            CodeRemoval::MovingToRecycleBin
        } else {
            CodeRemoval::DeletingPermanently
        });
        let folder = entry.project.folder.clone();
        let bin = std::sync::Arc::clone(&self.recycle_bin);
        let events = self.events.clone();
        let id = name.clone();
        // The watch lets go of the folder before it moves: Windows refuses to move a folder
        // PenDevo holds open inside (roadmap 39.7). It comes back if the move is refused.
        self.sync_folder_watch();
        self.dirty = true;
        std::thread::spawn(move || {
            let removal = remove_code_folder(bin.as_ref(), &folder, code);
            let _ = events.send(Event::CodeFolderRemoved { name: id, removal });
        });
    }

    /// Ends a Delete whose code folder was moved or deleted, or reports why it was not.
    ///
    /// * `name` - the project.
    /// * `removal` - what the worker found.
    pub(super) fn on_code_folder_removed(&mut self, name: &ProjectId, removal: Removal) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        match removal {
            Removal::Done(fate) => self.remove_project(name, fate),
            Removal::Refused(reason) => {
                let entry = &mut self.projects[index];
                let pending = entry.delete_after_stop.take();
                entry.code_removal = Some(CodeRemoval::Refused(reason.clone()));
                let folder = entry.project.folder.clone();
                let message = format!(
                    "{name} was not deleted: its code folder {} cannot go to the Recycle Bin: \
                     {reason}. Nothing was deleted. The folder can now be deleted for good \
                     instead, which cannot be undone.",
                    folder.display()
                );
                self.notify(NoticeLevel::Warning, message.clone());
                self.send_outcome(
                    index,
                    pending,
                    DeleteResult::RecycleBinRefused(reason),
                    message,
                );
            }
            Removal::Failed(reason) => {
                let entry = &mut self.projects[index];
                let pending = entry.delete_after_stop.take();
                let permanent =
                    matches!(entry.code_removal, Some(CodeRemoval::DeletingPermanently));
                entry.code_removal = None;
                let folder = entry.project.folder.clone();
                // Neither message says who has the folder open: Windows does not tell, and
                // PenDevo's own watch was already let go.
                let message = if permanent {
                    format!(
                        "{name} was not deleted: its code folder {} could not be deleted: \
                         {reason}. Part of it may be gone. Close what still has the folder or \
                         a file in it open (a terminal or an editor in the folder) and delete \
                         it again.",
                        folder.display()
                    )
                } else {
                    format!(
                        "{name} was not deleted: its code folder {} could not be moved to the \
                         Recycle Bin: {reason} Close what still has the folder or a file in it \
                         open (a terminal or an editor in the folder) and delete it again.",
                        folder.display()
                    )
                };
                self.notify(NoticeLevel::Error, message.clone());
                self.send_outcome(index, pending, DeleteResult::Failed(reason), message);
            }
        }
        // A refused or failed move keeps the project: its folder is watched again.
        self.sync_folder_watch();
        self.dirty = true;
    }

    /// Removes a stopped project's files and its entry, and tells whoever waits.
    ///
    /// * `name` - the project.
    /// * `fate` - what happened to its code folder.
    fn remove_project(&mut self, name: &ProjectId, fate: CodeFolderFate) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let mut entry = self.projects.remove(index);
        entry.cancel_start();
        let pending = entry.delete_after_stop.take();
        let result = project::delete_files(&self.paths, name);
        self.sync_folder_watch();
        self.save_running();
        self.rescan_installed();
        let linked = entry.project.start_with.clone();
        let folder = entry.project.folder.clone();
        let code = match fate {
            CodeFolderFate::Kept => "Its code folder",
            CodeFolderFate::Recycled => {
                "Its code folder is in the Recycle Bin (restore it there to get the project back). \
                 Its"
            }
            CodeFolderFate::DeletedPermanently => "Its code folder was deleted for good. Its",
        };
        let kept = match (fate, linked.is_empty()) {
            (CodeFolderFate::Kept, true) => format!("{code} and databases were kept."),
            (CodeFolderFate::Kept, false) => format!(
                "{code} and databases were kept (linked: {}).",
                linked.join(", ")
            ),
            (_, true) => format!("{code} databases were kept."),
            (_, false) => format!(
                "{code} databases were kept (linked: {}).",
                linked.join(", ")
            ),
        };
        let (level, message) = match result {
            Ok(()) => (NoticeLevel::Success, format!("{name} deleted. {kept}")),
            Err(error) => (
                NoticeLevel::Warning,
                format!(
                    "{name} was removed, but some of its files could not be deleted: {error}. \
                     {kept}"
                ),
            ),
        };
        self.notify(level, message.clone());
        if let Some(pending) = pending {
            for done in pending.done {
                let _ = done.send(DeleteOutcome {
                    project: name.to_string(),
                    folder: folder.clone(),
                    result: DeleteResult::Deleted(fate),
                    linked: linked.clone(),
                    message: message.clone(),
                });
            }
        }
        self.reload_proxy(true);
    }

    /// Tells whoever waits that a Delete did not remove the project.
    ///
    /// * `index` - the project's place in the list.
    /// * `pending` - the Delete, with who waits.
    /// * `result` - why not.
    /// * `message` - the notice's text.
    fn send_outcome(
        &self,
        index: usize,
        pending: Option<PendingDelete>,
        result: DeleteResult,
        message: String,
    ) {
        let Some(pending) = pending else {
            return;
        };
        let project = &self.projects[index].project;
        for done in pending.done {
            let _ = done.send(DeleteOutcome {
                project: project.name.to_string(),
                folder: project.folder.clone(),
                result: result.clone(),
                linked: project.start_with.clone(),
                message: message.clone(),
            });
        }
    }
}

/// Moves a code folder to the Recycle Bin or deletes it for good, on a worker thread.
///
/// * `bin` - the Recycle Bin.
/// * `folder` - the code folder.
/// * `code` - what to do: [`CodeFolderFate::Recycled`] or [`CodeFolderFate::DeletedPermanently`].
fn remove_code_folder(
    bin: &dyn crate::recycle_bin::RecycleBin,
    folder: &Path,
    code: CodeFolderFate,
) -> Removal {
    if !folder.exists() {
        // Gone already (deleted by hand meanwhile): nothing is left to move.
        return Removal::Done(code);
    }
    match code {
        CodeFolderFate::DeletedPermanently => match bin.delete_permanently(folder) {
            Ok(()) => Removal::Done(code),
            Err(error) => Removal::Failed(error),
        },
        _ => match bin.recycle(folder) {
            Recycled::Moved => Removal::Done(CodeFolderFate::Recycled),
            Recycled::Refused(reason) => Removal::Refused(reason),
            Recycled::Failed(reason) => Removal::Failed(reason),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::api::Snapshot;
    use crate::catalog::ComponentKind;
    use crate::paths::Paths;
    use crate::ports::Port;
    use crate::project::{Template, WebServer};
    use crate::recycle_bin::RecycleBin;
    use crate::settings::{PortRanges, WebServerKind};
    use crate::templates::{NewProject, RuntimeChoice, build_project};

    /// A Recycle Bin for tests: it moves folders into a folder of its own, or refuses, or
    /// fails, and can hold a move until the test lets it end.
    struct FakeBin {
        /// Where moved folders go.
        bin: PathBuf,
        refuse: Mutex<bool>,
        fail: Mutex<bool>,
        /// The calls, `recycle` or `delete`.
        calls: Mutex<Vec<&'static str>>,
        /// When set, a move waits for a message after the folder is moved.
        hold: Mutex<Option<Receiver<()>>>,
    }

    impl RecycleBin for FakeBin {
        fn recycle(&self, folder: &Path) -> Recycled {
            self.calls.lock().unwrap().push("recycle");
            if *self.refuse.lock().unwrap() {
                return Recycled::Refused("it is too large for the Recycle Bin".to_owned());
            }
            if *self.fail.lock().unwrap() {
                return Recycled::Failed("a file in it is in use.".to_owned());
            }
            std::fs::create_dir_all(&self.bin).unwrap();
            std::fs::rename(folder, self.bin.join(folder.file_name().unwrap())).unwrap();
            let hold = self.hold.lock().unwrap().take();
            if let Some(hold) = hold {
                let _ = hold.recv_timeout(Duration::from_secs(10));
            }
            Recycled::Moved
        }

        fn delete_permanently(&self, folder: &Path) -> Result<(), String> {
            self.calls.lock().unwrap().push("delete");
            std::fs::remove_dir_all(folder).map_err(|error| error.to_string())
        }
    }

    /// Makes an empty folder for one test, with its projects folder.
    fn test_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("pendevo-delete-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("www")).unwrap();
        root
    }

    /// Writes a file, making its folder.
    fn write(folder: &Path, file: &str, text: &str) {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join(file), text).unwrap();
    }

    /// Saves a project made by the owner outside the parked folders, before the engine loads.
    fn owner_project(root: &Path, name: &str, folder: &Path) {
        write(folder, "index.php", "<?php echo 1;");
        let new = NewProject {
            name: name.to_owned(),
            folder: folder.to_path_buf(),
            domain: format!("{name}.localhost"),
            aliases: Vec::new(),
            template: Template::Existing,
            runtime: RuntimeChoice::Php {
                php: "8.4.15".to_owned(),
                web_server: WebServer {
                    kind: WebServerKind::Nginx,
                    version: "1.30.8".to_owned(),
                },
                node: None,
                workers: 1,
            },
        };
        let ranges = PortRanges {
            web: Port(18_400),
            fastcgi: Port(18_500),
            ..PortRanges::default()
        };
        let project = build_project(&new, &ranges, &[], &|_| true).unwrap();
        project::save(&root.join("data"), &project).unwrap();
    }

    /// Loads an engine on a test folder with PHP and Nginx installed and a fake Recycle Bin.
    fn test_core(root: &Path) -> (Core, Arc<FakeBin>) {
        let paths = Paths::at(root);
        paths.create_folders().unwrap();
        for (kind, version) in [
            (ComponentKind::Php, "8.4.15"),
            (ComponentKind::Nginx, "1.30.8"),
        ] {
            crate::builds::resolve::fake_build(&paths.bin(), kind, version, version);
        }
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(Snapshot::default())));
        let repaint: super::super::Repaint = Arc::new(|| {});
        let mut core = Core::load(paths, slot, repaint).0;
        let bin = Arc::new(FakeBin {
            bin: root.join("recycle-bin"),
            refuse: Mutex::new(false),
            fail: Mutex::new(false),
            calls: Mutex::new(Vec::new()),
            hold: Mutex::new(None),
        });
        core.recycle_bin = Arc::clone(&bin) as Arc<dyn RecycleBin>;
        (core, bin)
    }

    /// Hands the worker events to the engine until the code folder's move or delete ended.
    fn wait_for_removal(core: &mut Core) {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Ok(event) = core.events_in.recv_timeout(Duration::from_millis(100)) {
                let removed = matches!(event, Event::CodeFolderRemoved { .. });
                core.on_event(event);
                if removed {
                    return;
                }
            }
        }
        panic!("the code folder was never moved");
    }

    /// Returns whether the engine has a project.
    fn has(core: &Core, name: &str) -> bool {
        core.projects
            .iter()
            .any(|entry| entry.project.name.as_str() == name)
    }

    #[test]
    fn a_parked_project_goes_to_the_recycle_bin_and_comes_back_when_restored() {
        let root = test_root("moved");
        let www = root.join("www");
        write(&www.join("shop"), "index.php", "<?php echo 'shop';");
        let (mut core, bin) = test_core(&root);
        let shop = ProjectId::new("shop").unwrap();
        assert!(has(&core, "shop"), "registered from the parked folder");
        let index = core.project_index(&shop).unwrap();
        core.projects[index].project.start_with = vec!["mysql-8.4".to_owned()];

        let (hold, release) = channel();
        *bin.hold.lock().unwrap() = Some(release);
        let (done, outcome) = channel();
        core.delete_project(&shop, false, Some(done));
        // The folder is moved and the move has not ended: the project stays, busy, and the
        // look at the parked folder neither removes nor adds it.
        let started = Instant::now();
        while www.join("shop").exists() && started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!www.join("shop").exists());
        core.scan_parked();
        assert!(has(&core, "shop"));
        assert_eq!(core.projects.len(), 1);
        let index = core.project_index(&shop).unwrap();
        let view = core.project_view(index);
        assert!(view.busy);
        assert_eq!(view.code_removal, Some(CodeRemoval::MovingToRecycleBin));
        // The watch let go of the folder before the move (roadmap 39.7).
        let watched = core.folders_to_watch();
        assert!(
            !watched.iter().any(|folder| folder.ends_with("shop")),
            "{watched:?}"
        );
        core.start_project(&shop);
        assert!(!core.projects[index].is_up());

        hold.send(()).unwrap();
        wait_for_removal(&mut core);
        assert!(!has(&core, "shop"));
        assert!(!project::project_dir(core.paths.data(), &shop).exists());
        let outcome = outcome.try_recv().unwrap();
        assert_eq!(
            outcome.result,
            DeleteResult::Deleted(CodeFolderFate::Recycled)
        );
        assert_eq!(outcome.linked, ["mysql-8.4"]);
        assert!(
            outcome.message.contains("Recycle Bin"),
            "{}",
            outcome.message
        );
        assert!(
            outcome.message.contains("linked: mysql-8.4"),
            "{}",
            outcome.message
        );
        assert_eq!(*bin.calls.lock().unwrap(), ["recycle"]);

        // Restored from the Recycle Bin: the next look adds it again.
        core.scan_parked();
        assert!(!has(&core, "shop"));
        std::fs::rename(bin.bin.join("shop"), www.join("shop")).unwrap();
        core.scan_parked();
        assert!(has(&core, "shop"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_refused_folder_is_kept_until_a_permanent_delete() {
        let root = test_root("refused");
        let www = root.join("www");
        write(&www.join("big"), "index.php", "<?php");
        let (mut core, bin) = test_core(&root);
        let big = ProjectId::new("big").unwrap();
        *bin.refuse.lock().unwrap() = true;

        let (done, outcome) = channel();
        core.delete_project(&big, false, Some(done));
        wait_for_removal(&mut core);
        let outcome = outcome.try_recv().unwrap();
        assert_eq!(
            outcome.result,
            DeleteResult::RecycleBinRefused("it is too large for the Recycle Bin".to_owned())
        );
        assert!(
            outcome.message.contains("Nothing was deleted"),
            "{}",
            outcome.message
        );
        assert!(has(&core, "big"));
        assert!(www.join("big").join("index.php").is_file());
        assert!(project::project_dir(core.paths.data(), &big).exists());
        let index = core.project_index(&big).unwrap();
        let view = core.project_view(index);
        assert!(!view.busy);
        assert!(matches!(view.code_removal, Some(CodeRemoval::Refused(_))));
        // The kept folder is watched again (roadmap 39.7).
        assert!(core.folders_to_watch().contains(&www.join("big")));

        let (done, outcome) = channel();
        core.delete_project(&big, true, Some(done));
        wait_for_removal(&mut core);
        let outcome = outcome.try_recv().unwrap();
        assert_eq!(
            outcome.result,
            DeleteResult::Deleted(CodeFolderFate::DeletedPermanently)
        );
        assert!(
            outcome.message.contains("deleted for good"),
            "{}",
            outcome.message
        );
        assert!(!www.join("big").exists());
        assert!(!has(&core, "big"));
        assert_eq!(*bin.calls.lock().unwrap(), ["recycle", "delete"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn outside_parked_folders_the_code_is_kept_and_a_failed_move_keeps_the_project() {
        let root = test_root("kept");
        let elsewhere = root.join("elsewhere").join("site");
        owner_project(&root, "site", &elsewhere);
        write(&root.join("www").join("blog"), "index.php", "<?php");
        let (mut core, bin) = test_core(&root);

        let site = ProjectId::new("site").unwrap();
        let (done, outcome) = channel();
        core.delete_project(&site, true, Some(done));
        let outcome = outcome.try_recv().unwrap();
        assert_eq!(outcome.result, DeleteResult::Deleted(CodeFolderFate::Kept));
        assert!(
            outcome
                .message
                .contains("code folder and databases were kept"),
            "{}",
            outcome.message
        );
        assert!(elsewhere.join("index.php").is_file());
        assert!(!has(&core, "site"));

        *bin.fail.lock().unwrap() = true;
        let blog = ProjectId::new("blog").unwrap();
        let (done, outcome) = channel();
        core.delete_project(&blog, false, Some(done));
        wait_for_removal(&mut core);
        let outcome = outcome.try_recv().unwrap();
        assert!(matches!(outcome.result, DeleteResult::Failed(_)));
        assert!(outcome.message.contains("in use"), "{}", outcome.message);
        assert!(has(&core, "blog"));
        let index = core.project_index(&blog).unwrap();
        assert_eq!(core.project_view(index).code_removal, None);
        assert_eq!(*bin.calls.lock().unwrap(), ["recycle"]);

        // A folder another project uses too is kept, and so is one the look leaves out.
        let parked = crate::api::ParkedView {
            folders: vec![root.join("www")],
            skipped: Vec::new(),
        };
        let folder = root.join("www").join("blog");
        assert!(delete_removes_code_folder(
            &parked,
            &folder,
            std::iter::empty()
        ));
        assert!(!delete_removes_code_folder(
            &parked,
            &folder,
            std::iter::once(folder.as_path())
        ));
        assert!(!delete_removes_code_folder(
            &parked,
            &root.join("www").join("_old"),
            std::iter::empty()
        ));
        let _ = std::fs::remove_dir_all(&root);
    }
}
