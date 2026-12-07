//! Meilisearch's own commands (roadmap milestone 18, design updates AO): Backup makes a dump
//! of the whole instance, Restore replaces all its data with a dump (with Back up first), and
//! the indexes are read again when the page or the window asks; the Copy key menu gets the
//! master key and Meilisearch's default search key (design updates BG).

use std::path::Path;

use super::instances::SqlServer;
use super::{Core, Event};
use crate::api::{
    BackupReason, DUMPING_STEP, MeilisearchKey, NoticeAction, NoticeLevel, SearchKeyState,
    TaskKind, TaskState,
};
use crate::databases::backup::{
    MEILISEARCH_BACKUP_SUFFIX, MEILISEARCH_DUMP_NAME, MEILISEARCH_DUMP_SUBJECT, new_backup_path,
};
use crate::databases::instance::{Engine, Instance};
use crate::platform::windows::local_time_now;
use crate::runtime::meilisearch::{
    NO_SEARCH_KEY, is_meilisearch_dump, make_dump, master_key, not_a_dump_message, read_search_key,
};
use crate::sync::lock;

/// What a worker reports once a Restore has ended.
#[derive(Debug)]
pub(super) struct RestoreOutcome {
    pub instance: String,
    /// The dump's file name, for the message.
    pub dump: String,
    /// The success, or why the data was not replaced.
    pub result: Result<(), String>,
    /// The instance after the restore, which may have initialized it.
    pub updated: Box<Instance>,
}

impl Core {
    /// Finds a Meilisearch instance by name.
    ///
    /// * `name` - the instance.
    ///
    /// Returns its place in the list, or `None` (with an error toast) when there is no
    /// Meilisearch instance of that name.
    fn meilisearch_index(&mut self, name: &str) -> Option<usize> {
        let index = self
            .instance_index(name)
            .filter(|index| self.instances[*index].instance.engine == Engine::Meilisearch);
        if index.is_none() {
            self.notify(
                NoticeLevel::Error,
                format!("There is no Meilisearch instance named {name}."),
            );
        }
        index
    }

    /// Backup on a Meilisearch instance (design updates AO.6): a dump of the whole instance
    /// into `backups\<instance>\dump-<date>-manual.dump`, as a task the Backups card shows as
    /// "Backing up…". A dump cannot be cancelled.
    ///
    /// * `name` - the instance; it must be running.
    pub(super) fn backup_instance(&mut self, name: &str) {
        if self.refuses_start_while_closing("A backup") {
            return;
        }
        let Some(index) = self.meilisearch_index(name) else {
            return;
        };
        if self.running_database_task(name, None).is_some() {
            self.notify(
                NoticeLevel::Info,
                format!("{name} is being backed up already."),
            );
            return;
        }
        let entry = &self.instances[index];
        if !entry.is_running() {
            self.notify(
                NoticeLevel::Warning,
                format!("Start {name} first, then Backup."),
            );
            return;
        }
        let instance = entry.instance.clone();
        let kind = TaskKind::Backup {
            instance: name.to_owned(),
            database: MEILISEARCH_DUMP_SUBJECT.to_owned(),
        };
        let (id, _cancel) = self.add_task(kind, DUMPING_STEP);
        let events = self.events.clone();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let target = new_backup_path(
                &paths.instance_backups(&instance.name),
                MEILISEARCH_DUMP_NAME,
                &local_time_now(),
                BackupReason::Manual,
                MEILISEARCH_BACKUP_SUFFIX,
            );
            match make_dump(&paths, &instance, &target) {
                Ok(()) => {
                    let _ = events.send(Event::TaskFinished {
                        id,
                        state: TaskState::Done,
                    });
                    let _ = events.send(Event::NoticeWithAction {
                        level: NoticeLevel::Success,
                        text: format!("Backed up {} to {}.", instance.name, file_name(&target)),
                        action: NoticeAction::ShowInFolder(target),
                    });
                }
                Err(error) => {
                    let _ = events.send(Event::TaskFinished {
                        id,
                        state: TaskState::Failed {
                            message: error.to_string(),
                        },
                    });
                }
            }
        });
    }

    /// Restore on a Meilisearch instance (design updates AO.7): replaces all its data with a
    /// dump. The instance shows "Restoring" while Meilisearch restarts and imports it; a
    /// stopped instance is left running. When the import fails, the data as it was is put
    /// back and the toast says why.
    ///
    /// * `name` - the instance.
    /// * `dump` - the `.dump` file: one of its backups, or a file picked with Restore from
    ///   file….
    /// * `backup_first` - make a dump of the data as it is now first (reason "before
    ///   restore"); nothing is replaced when that fails.
    pub(super) fn restore_instance(&mut self, name: &str, dump: &Path, backup_first: bool) {
        if self.refuses_start_while_closing(name) {
            return;
        }
        let Some(index) = self.meilisearch_index(name) else {
            return;
        };
        if self.refuses_while_database_task(name, "cannot be restored") {
            return;
        }
        if self.instances[index].busy().is_some() {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} is busy. Restore again once it has started or stopped."),
            );
            return;
        }
        if !dump.is_file() {
            self.notify(
                NoticeLevel::Error,
                format!("{} is not a file.", dump.display()),
            );
            return;
        }
        // Another file stops here, before the instance is stopped or a dump is made.
        if !is_meilisearch_dump(dump) {
            self.notify(NoticeLevel::Error, not_a_dump_message(dump));
            return;
        }
        let Some(server) = self.instances[index].sql_server() else {
            return;
        };
        let back_up_to = backup_first.then(|| {
            new_backup_path(
                &self.paths.instance_backups(name),
                MEILISEARCH_DUMP_NAME,
                &local_time_now(),
                BackupReason::BeforeRestore,
                MEILISEARCH_BACKUP_SUFFIX,
            )
        });
        let mut instance = self.instances[index].instance.clone();
        let entry = &mut self.instances[index];
        entry.set_busy("Restoring");
        entry.mark_started();
        let events = self.events.clone();
        let dump = dump.to_path_buf();
        std::thread::spawn(move || {
            let result = match &mut *lock(&server) {
                SqlServer::Meilisearch(server) => server
                    .restore(&mut instance, &dump, back_up_to.as_deref())
                    .map(|_| ())
                    .map_err(|error| error.to_string()),
                _ => Err("Only a Meilisearch instance restores a dump.".to_owned()),
            };
            let _ = events.send(Event::RestoreDone(RestoreOutcome {
                instance: instance.name.clone(),
                dump: file_name(&dump),
                result,
                updated: Box::new(instance),
            }));
        });
    }

    /// Says that a file picked for a Restore is not a Meilisearch dump; the page checked it
    /// and asks nothing (design updates AP.7). The toast and the Log get the same line.
    ///
    /// * `dump` - the file.
    pub(super) fn refuse_dump(&mut self, dump: &Path) {
        self.notify(NoticeLevel::Error, not_a_dump_message(dump));
    }

    /// Applies the end of a Restore: the instance is no longer busy, the toast says how it
    /// went, and the indexes and backups are read again.
    ///
    /// * `outcome` - what the worker reported.
    pub(super) fn on_restore_done(&mut self, outcome: RestoreOutcome) {
        let name = outcome.instance.as_str();
        let Some(index) = self.instance_index(name) else {
            return;
        };
        self.instances[index].end_busy();
        self.count_instance_size(index);
        let entry = &mut self.instances[index];
        if outcome.updated.initialized != entry.instance.initialized {
            entry.instance.initialized = outcome.updated.initialized;
            self.save_instances();
        }
        match outcome.result {
            Ok(()) => self.notify(
                NoticeLevel::Success,
                format!("Restored {name} from {}.", outcome.dump),
            ),
            Err(message) => self.notify(
                NoticeLevel::Error,
                format!("{name} was not restored. {message}"),
            ),
        }
        if self.instances[index].is_running() {
            self.read_indexes(name);
        } else {
            self.instances[index].indexes.clear();
        }
        self.refresh_backups(name);
    }

    /// Checks on a worker whether a Meilisearch instance has its default search key, for the
    /// Copy key menu that just opened (design updates BG.4). A stopped instance is answered
    /// at once.
    ///
    /// * `name` - the instance.
    pub(super) fn read_search_key(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &mut self.instances[index];
        if entry.instance.engine != Engine::Meilisearch {
            return;
        }
        if !entry.is_running() {
            entry.search_key = Some(SearchKeyState::NotRunning);
            return;
        }
        entry.search_key = Some(SearchKeyState::Reading);
        let instance = entry.instance.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let state = match read_search_key(&instance) {
                Ok(Some(_)) => SearchKeyState::Found,
                Ok(None) => SearchKeyState::Missing,
                Err(error) => SearchKeyState::Failed(error.to_string()),
            };
            let _ = events.send(Event::SearchKeyRead {
                instance: instance.name.clone(),
                state,
            });
        });
    }

    /// Keeps what a search key check found.
    ///
    /// * `name` - the instance.
    /// * `state` - what the check found.
    pub(super) fn on_search_key_read(&mut self, name: &str, state: SearchKeyState) {
        if let Some(index) = self.instance_index(name) {
            self.instances[index].search_key = Some(state);
        }
    }

    /// Copy key › Master key or Search key (design updates BG.3): hands the key to the UI for
    /// the clipboard with a "copied" toast. The master key is PenDevo's own; the search key
    /// is read from the running instance on a worker.
    ///
    /// * `name` - the instance.
    /// * `key` - which key.
    pub(super) fn copy_meilisearch_key(&mut self, name: &str, key: MeilisearchKey) {
        let Some(index) = self.meilisearch_index(name) else {
            return;
        };
        let instance = self.instances[index].instance.clone();
        match key {
            MeilisearchKey::Master => match master_key(&instance) {
                Ok(Some(plain)) => {
                    self.put_on_clipboard(plain);
                    self.notify(NoticeLevel::Success, "Master key copied.".to_owned());
                }
                Ok(None) => self.notify(
                    NoticeLevel::Error,
                    format!("The master key of {name} is off. Turn it on in Config."),
                ),
                Err(error) => self.notify(NoticeLevel::Error, error.to_string()),
            },
            MeilisearchKey::Search => {
                if !self.instances[index].is_running() {
                    self.instances[index].search_key = Some(SearchKeyState::NotRunning);
                    self.notify(
                        NoticeLevel::Error,
                        format!("{name} is not running. Start the instance first."),
                    );
                    return;
                }
                let events = self.events.clone();
                std::thread::spawn(move || {
                    let result = read_search_key(&instance).map_err(|error| error.to_string());
                    let _ = events.send(Event::SearchKeyForClipboard {
                        instance: instance.name.clone(),
                        result,
                    });
                });
            }
        }
    }

    /// Hands a search key read for Copy key › Search key to the UI, or says why there is none.
    ///
    /// * `name` - the instance.
    /// * `result` - the key, `None` when Meilisearch has none, or why it could not be read.
    pub(super) fn on_search_key_for_clipboard(
        &mut self,
        name: &str,
        result: Result<Option<String>, String>,
    ) {
        let state = match result {
            Ok(Some(key)) => {
                self.put_on_clipboard(key);
                self.notify(NoticeLevel::Success, "Search key copied.".to_owned());
                SearchKeyState::Found
            }
            Ok(None) => {
                self.notify(NoticeLevel::Warning, NO_SEARCH_KEY.to_owned());
                SearchKeyState::Missing
            }
            Err(message) => {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot read the search key of {name}. {message}"),
                );
                SearchKeyState::Failed(message)
            }
        };
        if let Some(index) = self.instance_index(name) {
            self.instances[index].search_key = Some(state);
        }
    }

    /// Reads the indexes of every running Meilisearch instance again, such as when the window
    /// gets the focus back after Laravel Scout imported documents.
    pub(super) fn read_all_indexes(&mut self) {
        let names: Vec<String> = self
            .instances
            .iter()
            .filter(|entry| entry.instance.engine == Engine::Meilisearch && entry.is_running())
            .map(|entry| entry.instance.name.clone())
            .collect();
        for name in names {
            self.read_indexes(&name);
        }
    }
}

/// Returns a path's file name, for messages.
///
/// * `path` - the path.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::api::InstanceStatus;
    use crate::databases::config::InstanceConfig;
    use crate::databases::instance::save_instances;
    use crate::paths::Paths;
    use crate::ports::Port;

    /// Returns a stopped Meilisearch 1.59 instance that has run before.
    fn meilisearch() -> Instance {
        Instance {
            pinned_build: None,
            name: "meilisearch-1.59".to_owned(),
            engine: Engine::Meilisearch,
            version: "1.59.0".to_owned(),
            port: Port(7701),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: InstanceConfig::default(),
        }
    }

    /// Loads an engine on a test folder that holds the Meilisearch instance and no builds.
    fn test_core(name: &str) -> (PathBuf, Core) {
        let root =
            std::env::temp_dir().join(format!("pendevo-meilisearch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        save_instances(paths.data(), &[meilisearch()]).unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let repaint: super::super::Repaint = Arc::new(|| {});
        (root, Core::load(paths, slot, repaint).0)
    }

    /// Returns the text of the newest toast.
    fn last_notice(core: &Core) -> String {
        core.notices
            .last()
            .map(|notice| notice.text.clone())
            .unwrap_or_default()
    }

    /// Backup needs a running instance and a Meilisearch one; neither refusal starts a task.
    #[test]
    fn a_backup_needs_a_running_meilisearch_instance() {
        let (root, mut core) = test_core("backup");
        core.backup_instance("meilisearch-1.59");
        assert!(
            last_notice(&core).contains("Start meilisearch-1.59 first"),
            "{}",
            last_notice(&core)
        );
        core.backup_instance("mysql-8.4");
        assert!(last_notice(&core).contains("no Meilisearch instance named mysql-8.4"));
        assert!(core.tasks.is_empty());
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An instance saved with the key off before the update gets the key at its next start,
    /// once, with the Copy .env toast; turned off again later, it is left alone (design
    /// updates BG.2).
    #[cfg(windows)]
    #[test]
    fn an_old_instance_gets_its_key_once_with_a_notice() {
        let (root, mut core) = test_core("key-on");
        let config = &mut core.instances[0].instance.config;
        config.master_key = false;
        config.master_key_update_done = false;
        core.prepare_master_key(0).unwrap();
        let config = &core.instances[0].instance.config;
        assert!(config.master_key && config.master_key_update_done);
        let key = config.master_key_secret.clone().expect("a key was made");
        let notice = core.notices.last().unwrap();
        assert_eq!(notice.level, NoticeLevel::Warning);
        assert_eq!(
            notice.text,
            "Meilisearch 1.59 now needs a key. Copy .env again for the projects that use it."
        );
        assert_eq!(
            notice.action,
            Some(NoticeAction::CopyMeilisearchEnv(
                "meilisearch-1.59".to_owned()
            ))
        );
        let saved = crate::databases::instance::load_instances(core.paths.data()).unwrap();
        assert!(saved[0].config.master_key && saved[0].config.master_key_update_done);

        // The owner turns it off again: the next start keeps it off and says nothing.
        core.instances[0].instance.config.master_key = false;
        let count = core.notices.len();
        core.prepare_master_key(0).unwrap();
        let config = &core.instances[0].instance.config;
        assert!(!config.master_key);
        assert_eq!(config.master_key_secret.as_ref(), Some(&key), "kept");
        assert_eq!(core.notices.len(), count);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A dump cannot be cancelled, so its task offers no Cancel.
    #[test]
    fn a_dump_task_offers_no_cancel() {
        let task = crate::api::Task {
            id: 1,
            kind: TaskKind::Backup {
                instance: "meilisearch-1.59".to_owned(),
                database: MEILISEARCH_DUMP_SUBJECT.to_owned(),
            },
            step: DUMPING_STEP.to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        };
        assert!(!task.can_cancel());
    }

    /// Restore shows "Restoring" at once. A dump that cannot be imported (here: no build is
    /// installed) leaves the data as it was, ends the busy state and says why in the toast.
    #[test]
    fn a_failed_restore_puts_the_data_back_and_says_why() {
        let (root, mut core) = test_core("restore");
        core.restore_instance("meilisearch-1.59", &root.join("missing.dump"), false);
        assert!(last_notice(&core).contains("is not a file"));

        let index = core.instance_index("meilisearch-1.59").unwrap();
        let data = core.instances[index]
            .instance
            .data_folder(core.paths.data());
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("VERSION"), "1.59.0").unwrap();
        // A file that is not a dump stops before anything changes (design updates AP.7).
        let text = root.join("notes.dump");
        std::fs::write(&text, b"not a dump").unwrap();
        core.restore_instance("meilisearch-1.59", &text, true);
        assert_eq!(
            last_notice(&core),
            "notes.dump is not a Meilisearch dump. Nothing was restored; pick a .dump file made by Backup or by Meilisearch."
        );
        assert_eq!(core.instance_view(index).status, InstanceStatus::Stopped);
        assert!(core.instances[index].busy().is_none());
        assert!(core.tasks.is_empty(), "no dump before the restore");

        let dump = root.join("old.dump");
        crate::runtime::meilisearch::tests::write_tar_gz(&dump);
        core.restore_instance("meilisearch-1.59", &dump, false);
        assert_eq!(core.instance_view(index).status, InstanceStatus::Restoring);
        core.backup_instance("meilisearch-1.59");
        assert!(core.tasks.is_empty(), "no backup while it restores");

        let started = Instant::now();
        while core.instances[index].busy().is_some() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the restore ended"
            );
            if let Ok(event) = core.events_in.recv_timeout(Duration::from_millis(100)) {
                core.on_event(event);
            }
        }
        let notice = last_notice(&core);
        assert!(
            notice.contains("meilisearch-1.59 was not restored."),
            "{notice}"
        );
        assert_eq!(
            std::fs::read_to_string(data.join("VERSION")).unwrap(),
            "1.59.0",
            "the data as it was is back"
        );
        assert_eq!(core.instance_view(index).status, InstanceStatus::Stopped);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }
}
