//! Parked folders (roadmap 39): every direct subfolder of a parked folder is a project, so a
//! folder made by hand or by `git clone` shows up without Existing folder.
//!
//! A new subfolder is registered as `pendevo create` in that folder would make it (the same
//! defaults and folder reading), but nothing is downloaded, started or created besides the
//! project's own files. An empty subfolder, or one that a Git clone still writes, waits and is
//! watched until it has files. The parked folders are looked at when PenDevo opens, when the
//! window gets focus and shortly after their entries change; only their direct subfolders are
//! read. A parked project the owner never changed goes away when its folder is deleted.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::Core;
use super::projects::ProjectEntry;
use crate::api::{NoticeLevel, ParkedView, SkippedFolder, Snapshot};
use crate::project::{self, NameTaken, ParkedOrigin, ProjectId};
use crate::single_instance::same_folder;
use crate::templates::choices::{FolderKind, examine_folder, full_domain, name_from};

/// The highest number a taken name gets (`api-99`) before the folder is skipped.
const MAX_NAME_NUMBER: u32 = 99;

/// How long the entries of a parked folder stay still before it is looked at again, so a
/// copy or a clone is read once it has settled.
const SETTLE: Duration = Duration::from_secs(2);

/// A Git lock younger than this means a clone or a checkout still writes the folder; an
/// older one is a leftover of a Git that stopped.
const GIT_LOCK_FRESH: Duration = Duration::from_secs(10 * 60);

/// The Windows attributes of folders that are never projects: hidden and system.
const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;

/// What the last look at the parked folders found.
#[derive(Default)]
pub(super) struct ParkedState {
    /// Subfolders with nothing to register yet; watched until they have files.
    waiting: Vec<PathBuf>,
    /// The subfolders PenDevo cannot run, by folder, with the time their entries last
    /// changed, so an unchanged one is not read again at every look.
    looked: HashMap<PathBuf, Looked>,
    /// The subfolders that did not become a project, and why.
    skipped: Vec<SkippedFolder>,
    /// When the next look is due after a change of a parked folder's entries.
    due: Option<Instant>,
}

impl ParkedState {
    /// Returns the subfolders that wait for files, to watch them.
    pub(super) fn waiting(&self) -> Vec<PathBuf> {
        self.waiting.clone()
    }
}

/// A subfolder that was read and could not be registered, kept until its entries change.
#[derive(Clone)]
struct Looked {
    modified: Option<SystemTime>,
    contents: Contents,
}

/// What a subfolder holds, as far as registering it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Contents {
    /// Nothing to register yet; looked at again when its entries change. The note says why
    /// a folder with files waits.
    Waiting { note: Option<String> },
    /// PenDevo cannot run it; the reason is shown in Settings.
    Unusable(String),
    /// Ready to be registered.
    Ready,
}

/// What the look at one subfolder came to.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    /// Not a project candidate (a project's folder, a parked folder): nothing to say.
    Ignored,
    /// Waits for files; watched.
    Waiting {
        note: Option<String>,
        git_busy: bool,
    },
    /// Not registered, for the reason given.
    Skipped(String),
    /// Registered as a new project.
    Registered,
}

impl Core {
    /// Returns the projects folder in use: the one Settings names, or `<root>\www`.
    pub(super) fn projects_folder(&self) -> PathBuf {
        self.settings
            .projects_folder
            .clone()
            .unwrap_or_else(|| self.paths.www().to_path_buf())
    }

    /// Returns every parked folder.
    pub(super) fn parked_folders(&self) -> Vec<PathBuf> {
        self.settings.parked_folders(&self.projects_folder())
    }

    /// Returns the parked folders and the skipped subfolders, for the snapshot.
    pub(super) fn parked_view(&self) -> ParkedView {
        ParkedView {
            folders: self.parked_folders(),
            skipped: self.parked.skipped.clone(),
        }
    }

    /// Notes a change in a watched folder's entries: a parked folder or a subfolder that waits
    /// for files is looked at again once its entries have settled.
    ///
    /// * `folder` - the folder whose entry was made, deleted or renamed.
    pub(super) fn on_folder_entries_changed(&mut self, folder: &Path) {
        let parked = self
            .parked_folders()
            .iter()
            .any(|parked| same_folder(parked, folder));
        let waiting = self
            .parked
            .waiting
            .iter()
            .any(|waiting| same_folder(waiting, folder));
        if parked || waiting {
            self.parked.due = Some(Instant::now() + SETTLE);
        }
    }

    /// Looks at the parked folders when a change of their entries has settled.
    pub(super) fn scan_parked_when_due(&mut self) {
        if self.parked.due.is_some_and(|due| Instant::now() >= due) {
            self.scan_parked();
        }
    }

    /// Looks at the direct subfolders of every parked folder: registers the new ones,
    /// removes the unchanged projects whose folder was deleted, and watches the parked
    /// folders and the subfolders that wait for files.
    pub(super) fn scan_parked(&mut self) {
        self.parked.due = None;
        let removed = self.remove_gone_parked_projects();
        let mut waiting = Vec::new();
        let mut skipped = Vec::new();
        let mut registered = 0;
        let mut git_busy = false;
        let mut snapshot: Option<Snapshot> = None;
        for parked in self.parked_folders() {
            for (folder, folder_name) in subfolders(&parked) {
                let found = self.look_at_subfolder(&parked, &folder, &folder_name, &mut snapshot);
                match found {
                    Found::Ignored => {}
                    Found::Waiting {
                        note,
                        git_busy: busy,
                    } => {
                        git_busy |= busy;
                        if let Some(reason) = note {
                            skipped.push(SkippedFolder {
                                folder: folder.clone(),
                                reason,
                            });
                        }
                        waiting.push(folder);
                    }
                    Found::Skipped(reason) => skipped.push(SkippedFolder { folder, reason }),
                    Found::Registered => registered += 1,
                }
            }
        }
        // Folders that are gone or registered are not kept.
        self.parked.looked.retain(|folder, _| folder.is_dir());
        self.parked.waiting = waiting;
        self.parked.skipped = skipped;
        if git_busy {
            // A clone or a checkout writes inside `.git`, which the watch does not see.
            self.parked.due = Some(Instant::now() + SETTLE);
        }
        self.sync_folder_watch();
        if registered > 0 || removed {
            self.save_running();
            self.rescan_installed();
            self.reload_proxy(true);
        }
        self.dirty = true;
    }

    /// Looks at one subfolder of a parked folder and registers it when it is a new project.
    ///
    /// * `parked` - the parked folder.
    /// * `folder` - its subfolder.
    /// * `folder_name` - the subfolder's name.
    /// * `snapshot` - the state the plan reads, built at the first registration of the look.
    ///
    /// Returns what the look came to.
    fn look_at_subfolder(
        &mut self,
        parked: &Path,
        folder: &Path,
        folder_name: &str,
        snapshot: &mut Option<Snapshot>,
    ) -> Found {
        let is_parked = self
            .parked_folders()
            .iter()
            .any(|other| same_folder(other, folder));
        let is_project = self
            .projects
            .iter()
            .map(|entry| &entry.project)
            .chain(self.creating.iter())
            .any(|project| same_folder(&project.folder, folder));
        if is_parked || is_project {
            return Found::Ignored;
        }
        let id = match ProjectId::new(&name_from(folder_name)) {
            Ok(id) => id,
            Err(message) => {
                return Found::Skipped(format!(
                    "\"{folder_name}\" cannot be a project name: {message} Rename the folder \
                     to add it."
                ));
            }
        };
        let (id, named) = match self.free_name(&id) {
            Ok(free) => free,
            Err(reason) => return Found::Skipped(reason),
        };
        match self.contents_of(folder) {
            Contents::Waiting { note } => {
                return Found::Waiting {
                    git_busy: git_is_writing(folder),
                    note,
                };
            }
            Contents::Unusable(reason) => return Found::Skipped(reason),
            Contents::Ready => {}
        }
        match self.register_parked(parked, folder, &id, named, snapshot) {
            Ok(()) => Found::Registered,
            Err(reason) => Found::Skipped(reason),
        }
    }

    /// Returns the name a new project from a parked folder gets: the folder's name when it
    /// and its domain are free, else the first free `<name>-2`, `<name>-3`, … (roadmap 39).
    /// Names are compared in any case; a domain is taken when another project has it, or a
    /// name with the same `.localhost` twin, as its domain or as an alias (roadmap 41.6).
    ///
    /// * `id` - the name made from the folder's name.
    ///
    /// Returns the name and, when it got a number, what was taken; or why no name fits.
    fn free_name(&self, id: &ProjectId) -> Result<(ProjectId, Option<NameTaken>), String> {
        let mut named = None;
        for number in 1..=MAX_NAME_NUMBER {
            let candidate = if number == 1 {
                id.clone()
            } else {
                ProjectId::new(&format!("{id}-{number}")).map_err(|message| {
                    format!(
                        "The name {id} is used by another project and {id}-{number} cannot be \
                         a project name: {message} Rename the folder to add it."
                    )
                })?
            };
            match self.taken_by(&candidate)? {
                None => return Ok((candidate, named)),
                Some(taken) => {
                    if named.is_none() {
                        named = Some(taken);
                    }
                }
            }
        }
        Err(format!(
            "The names {id} to {id}-{MAX_NAME_NUMBER} are all used by other projects. Rename \
             the folder to add it."
        ))
    }

    /// Returns what another project takes of this name: the name itself or the domain it
    /// would get.
    ///
    /// * `id` - the name.
    ///
    /// Returns what is taken and by whom, `None` when the name and its
    /// domain are free, or an error when the name makes no domain.
    fn taken_by(&self, id: &ProjectId) -> Result<Option<NameTaken>, String> {
        let projects = || {
            self.projects
                .iter()
                .map(|entry| &entry.project)
                .chain(self.creating.iter())
        };
        if let Some(other) =
            projects().find(|project| project.name.as_str().eq_ignore_ascii_case(id.as_str()))
        {
            return Ok(Some(NameTaken {
                taken: id.to_string(),
                by: other.folder.display().to_string(),
            }));
        }
        let domain = full_domain(id.as_str(), &self.settings.proxy.domain_suffix)?;
        for project in projects() {
            if let Some(shared) =
                crate::domains::shared_name(&domain, &project.domain.to_lowercase())
            {
                return Ok(Some(NameTaken {
                    taken: shared,
                    by: project.name.to_string(),
                }));
            }
            let alias = project
                .aliases
                .iter()
                .find_map(|alias| crate::domains::shared_name(&domain, &alias.to_lowercase()));
            if let Some(shared) = alias {
                return Ok(Some(NameTaken {
                    taken: shared,
                    by: format!("{} (alias)", project.name),
                }));
            }
        }
        Ok(None)
    }

    /// Returns what a subfolder holds. A folder PenDevo cannot run is read again only once
    /// its entries change.
    ///
    /// * `folder` - the subfolder.
    fn contents_of(&mut self, folder: &Path) -> Contents {
        let modified = std::fs::metadata(folder)
            .and_then(|metadata| metadata.modified())
            .ok();
        if let Some(looked) = self.parked.looked.get(folder)
            && looked.modified.is_some()
            && looked.modified == modified
        {
            return looked.contents.clone();
        }
        let contents = read_contents(folder);
        // A folder that waits only because it is empty is cheap to read again.
        let keep = match &contents {
            Contents::Unusable(_) => true,
            Contents::Waiting { note } => note.is_some(),
            Contents::Ready => false,
        };
        if keep {
            self.parked.looked.insert(
                folder.to_path_buf(),
                Looked {
                    modified,
                    contents: contents.clone(),
                },
            );
        } else {
            self.parked.looked.remove(folder);
        }
        contents
    }

    /// Registers a subfolder as a new project, as `pendevo create` in that folder makes it,
    /// with nothing downloaded, started or created besides the project's own files.
    ///
    /// * `parked` - the parked folder.
    /// * `folder` - the subfolder.
    /// * `id` - the project name.
    /// * `named` - what was taken when the name got a number.
    /// * `snapshot` - the state the plan reads; built here at the first registration and
    ///   kept up to date with each project registered.
    ///
    /// Returns nothing once the project is saved, or why it was not registered.
    fn register_parked(
        &mut self,
        parked: &Path,
        folder: &Path,
        id: &ProjectId,
        named: Option<NameTaken>,
        snapshot: &mut Option<Snapshot>,
    ) -> Result<(), String> {
        if snapshot.is_none() {
            *snapshot = Some(self.plan_snapshot());
        }
        let Some(state) = snapshot.as_mut() else {
            return Err("PenDevo could not read its own state.".to_owned());
        };
        let create = crate::command_pipe::projects::plan_parked(state, folder, id.as_str())?;
        let mut project = self.project_from_request(&create)?;
        project.parked = Some(ParkedOrigin {
            folder: parked.to_path_buf(),
            changed: false,
            opened: false,
            named,
        });
        project::save(self.paths.data(), &project).map_err(|error| error.to_string())?;
        tracing::info!(
            "registered {} from the parked folder {}",
            project.name,
            parked.display()
        );
        let mut entry = ProjectEntry::new(project);
        entry.read_folder();
        self.projects.push(entry);
        let index = self.projects.len() - 1;
        self.check_project_at(index);
        let view = self.project_view(index);
        state.projects.push(view);
        Ok(())
    }

    /// Builds the state a create plan reads: settings, projects, instances and builds.
    fn plan_snapshot(&mut self) -> Snapshot {
        let mut projects = Vec::new();
        for index in 0..self.projects.len() {
            projects.push(self.project_view(index));
        }
        let mut instances = Vec::new();
        for index in 0..self.instances.len() {
            instances.push(self.instance_view(index));
        }
        let mut snapshot = Snapshot {
            settings: self.settings.clone(),
            projects,
            instances,
            components: self.components_view(),
            ..Snapshot::default()
        };
        snapshot.folders.root = self.paths.root().to_path_buf();
        snapshot.folders.data = self.paths.data().to_path_buf();
        snapshot.folders.projects = self.projects_folder();
        snapshot
    }

    /// Removes the parked projects the owner never changed whose folder was deleted or
    /// renamed. A changed one stays, with its folder-gone problem. Nothing is removed while
    /// the parked folder itself cannot be reached (a drive that is not plugged in).
    ///
    /// Returns whether a project was removed.
    fn remove_gone_parked_projects(&mut self) -> bool {
        let mut gone: Vec<(ProjectId, PathBuf)> = Vec::new();
        for entry in &self.projects {
            let project = &entry.project;
            let Some(origin) = &project.parked else {
                continue;
            };
            if !origin.changed && origin.folder.is_dir() && !project.folder.exists() {
                gone.push((project.name.clone(), project.folder.clone()));
            }
        }
        let mut removed = false;
        for (name, folder) in gone {
            let Some(index) = self.project_index(&name) else {
                continue;
            };
            let entry = &mut self.projects[index];
            // A Delete runs already, or moves the folder away now (roadmap 39.6).
            if entry.delete_after_stop.is_some() || entry.is_removing_code() {
                continue;
            }
            if entry.is_up() || entry.is_busy() {
                entry.delete_after_stop = Some(super::delete::PendingDelete::keep());
                self.stop_project(&name, false);
                continue;
            }
            let entry = self.projects.remove(index);
            entry.cancel_start();
            removed = true;
            match project::delete_files(&self.paths, &name) {
                Ok(()) => self.notify(
                    NoticeLevel::Info,
                    format!(
                        "{name} was removed: its folder {} is gone.",
                        folder.display()
                    ),
                ),
                Err(error) => self.notify(
                    NoticeLevel::Warning,
                    format!(
                        "{name} was removed because its folder is gone, but some of its files \
                         could not be deleted: {error}"
                    ),
                ),
            }
        }
        removed
    }

    /// Marks a parked project's page as opened, so its row no longer shows New.
    ///
    /// * `name` - the project.
    pub(super) fn mark_opened(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        if !self.projects[index].project.is_new() {
            return;
        }
        let mut project = self.projects[index].project.clone();
        if let Some(origin) = project.parked.as_mut() {
            origin.opened = true;
        }
        if let Err(error) = project::save(self.paths.data(), &project) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.projects[index].project = project;
        self.dirty = true;
    }
}

/// Returns the direct subfolders of a parked folder that may be projects, sorted by name:
/// not those whose name starts with `.` or `_`, nor hidden or system folders.
///
/// * `parked` - the parked folder.
fn subfolders(parked: &Path) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(parked) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.starts_with('_') {
            continue;
        }
        let path = entry.path();
        // Follows a junction or link to a folder.
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_dir() || is_hidden_or_system(&metadata) {
            continue;
        }
        found.push((path, name));
    }
    found.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

/// Returns whether a folder is hidden or a system folder.
///
/// * `metadata` - the folder's metadata.
#[cfg(windows)]
fn is_hidden_or_system(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & HIDDEN_OR_SYSTEM != 0
}

/// Returns whether a folder is hidden or a system folder; never on other systems.
///
/// * `metadata` - the folder's metadata.
#[cfg(not(windows))]
fn is_hidden_or_system(_metadata: &std::fs::Metadata) -> bool {
    let _ = HIDDEN_OR_SYSTEM;
    false
}

/// Reads what a subfolder holds: empty (or only dot entries, such as the `.git` of a clone
/// just begun) and a folder Git still writes wait; then what `pendevo create` would find.
///
/// * `folder` - the subfolder.
fn read_contents(folder: &Path) -> Contents {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return Contents::Unusable(format!("PenDevo cannot read it: {error}.")),
    };
    let has_files = entries
        .flatten()
        .any(|entry| !entry.file_name().to_string_lossy().starts_with('.'));
    if !has_files || git_is_writing(folder) {
        return Contents::Waiting { note: None };
    }
    match examine_folder(folder).0 {
        FolderKind::Nothing => Contents::Waiting {
            note: Some(
                "Nothing PenDevo can run yet: no composer.json, PHP files, package.json or \
                 HTML files. It is added once it has them."
                    .to_owned(),
            ),
        },
        FolderKind::Foreign { found } => Contents::Unusable(format!(
            "PenDevo does not run this kind of project: {}.",
            found.join(", ")
        )),
        // A package.json without a dev or start script becomes a Not set up project, and
        // static files a Blank PHP project (roadmap 39.2).
        FolderKind::Php { .. } | FolderKind::Js { .. } | FolderKind::Static => Contents::Ready,
    }
}

/// Returns whether Git is cloning or checking out into a folder now: its index lock is
/// there and fresh.
///
/// * `folder` - the subfolder.
fn git_is_writing(folder: &Path) -> bool {
    let lock = folder.join(".git").join("index.lock");
    match std::fs::metadata(&lock).and_then(|metadata| metadata.modified()) {
        Ok(modified) => modified
            .elapsed()
            .map(|age| age < GIT_LOCK_FRESH)
            .unwrap_or(true),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Command;
    use crate::api::Save;
    use crate::catalog::ComponentKind;
    use crate::paths::Paths;
    use crate::ports::Port;
    use crate::project::{Runtime, Template, WebServer};
    use crate::settings::{PortRanges, Settings, WebServerKind};
    use crate::templates::{NewProject, RuntimeChoice, build_project};

    /// Makes an empty folder for one test, with its projects folder.
    fn test_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("pendevo-parked-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("www")).unwrap();
        root
    }

    /// Writes a file, making its folder.
    fn write(folder: &Path, file: &str, text: &str) {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join(file), text).unwrap();
    }

    /// Saves a project made by the owner before the engine loads.
    ///
    /// * `root` - the test folder.
    /// * `name` - the project name.
    /// * `folder` - its code folder, made with an `index.php`.
    /// * `first_port` - the first port it may get.
    fn owner_project(root: &Path, name: &str, folder: &Path, first_port: u16) {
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
            web: Port(first_port),
            fastcgi: Port(first_port + 100),
            ..PortRanges::default()
        };
        let project = build_project(&new, &ranges, &[], &|_| true).unwrap();
        project::save(&root.join("data"), &project).unwrap();
    }

    /// Loads an engine on a test folder, with PHP, Apache, Nginx and Node.js installed.
    fn test_core(root: &Path) -> Core {
        let paths = Paths::at(root);
        paths.create_folders().unwrap();
        for (kind, version) in [
            (ComponentKind::Php, "8.4.15"),
            (ComponentKind::Apache, "2.4.66"),
            (ComponentKind::Nginx, "1.30.8"),
            (ComponentKind::Node, "24.11.0"),
        ] {
            crate::builds::resolve::fake_build(&paths.bin(), kind, version, version);
        }
        let slot = std::sync::Arc::new(std::sync::RwLock::new(std::sync::Arc::new(
            Snapshot::default(),
        )));
        let repaint: super::super::Repaint = std::sync::Arc::new(|| {});
        Core::load(paths, slot, repaint).0
    }

    /// Returns the project of a name, if the engine has it.
    fn find<'a>(core: &'a Core, name: &str) -> Option<&'a project::Project> {
        core.projects
            .iter()
            .map(|entry| &entry.project)
            .find(|project| project.name.as_str() == name)
    }

    /// Returns the note of a skipped subfolder, by the subfolder's name.
    fn note<'a>(core: &'a Core, folder_name: &str) -> Option<&'a str> {
        core.parked
            .skipped
            .iter()
            .find(|skipped| {
                skipped
                    .folder
                    .file_name()
                    .is_some_and(|name| name == folder_name)
            })
            .map(|skipped| skipped.reason.as_str())
    }

    #[test]
    fn new_subfolders_become_projects_and_the_others_are_skipped() {
        let root = test_root("new");
        let www = root.join("www");
        // Made by the owner: one in the projects folder, one elsewhere named "taken".
        owner_project(&root, "store", &www.join("store"), 18_000);
        owner_project(
            &root,
            "taken",
            &root.join("elsewhere").join("taken"),
            18_010,
        );
        write(&www.join("shop"), "index.php", "<?php echo 'shop';");
        write(&www.join("My Blog"), "index.html", "<h1>blog</h1>");
        write(
            &www.join("app"),
            "package.json",
            r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"^7.0.0"}}"#,
        );
        write(&www.join(".hidden"), "index.php", "<?php");
        write(&www.join("_old"), "index.php", "<?php");
        write(&www.join("taken"), "index.php", "<?php");
        write(&www.join("docs"), "README.md", "# docs");
        write(&www.join("py"), "requirements.txt", "flask");
        std::fs::create_dir_all(www.join("empty")).unwrap();
        std::fs::create_dir_all(www.join("cloning").join(".git")).unwrap();
        std::fs::write(www.join("loose.php"), "<?php").unwrap();

        let mut core = test_core(&root);

        let shop = find(&core, "shop").expect("shop is registered when PenDevo opens");
        assert_eq!(shop.domain, "shop.localhost");
        assert_eq!(shop.template, Template::Existing);
        assert!(matches!(shop.runtime, Runtime::Php(_)));
        let origin = shop.parked.as_ref().unwrap();
        assert!(same_folder(&origin.folder, &www));
        assert!(!origin.changed);
        assert!(shop.is_new());
        let saved = project::load_all(core.paths.data()).0;
        assert!(
            saved
                .iter()
                .any(|project| project.name.as_str() == "shop" && project.parked.is_some())
        );

        assert!(find(&core, "my-blog").is_some(), "the name is made safe");
        let app = find(&core, "app").expect("a Vite app is registered");
        assert!(matches!(app.runtime, Runtime::Js(_)));

        // The owner's projects are kept as they are, and no folder is added twice.
        assert!(find(&core, "store").unwrap().parked.is_none());
        let store_count = core
            .projects
            .iter()
            .filter(|entry| same_folder(&entry.project.folder, &www.join("store")))
            .count();
        assert_eq!(store_count, 1);
        for skipped in ["hidden", "old", "empty", "cloning", "py", "docs", "loose"] {
            assert!(
                find(&core, skipped).is_none(),
                "{skipped} must not be a project"
            );
        }
        // The folder's name is taken by a project elsewhere: it gets a number.
        let taken = find(&core, "taken-2").expect("a taken name gets a number");
        assert!(same_folder(&taken.folder, &www.join("taken")));
        assert_eq!(taken.domain, "taken-2.localhost");
        assert_eq!(
            taken.parked.as_ref().unwrap().naming_note("taken-2"),
            Some(format!(
                "Named taken-2: taken is used by {}",
                root.join("elsewhere").join("taken").display()
            ))
        );
        assert_eq!(note(&core, "taken"), None);
        assert!(note(&core, "py").unwrap().contains("Python"));
        assert!(
            note(&core, "docs")
                .unwrap()
                .contains("Nothing PenDevo can run")
        );
        assert_eq!(note(&core, ".hidden"), None);
        assert_eq!(note(&core, "_old"), None);
        assert_eq!(note(&core, "empty"), None);
        assert_eq!(note(&core, "store"), None);
        assert_eq!(core.parked_view().skipped.len(), 2);
        let waiting = core.parked.waiting();
        assert!(waiting.iter().any(|folder| folder.ends_with("empty")));
        assert!(waiting.iter().any(|folder| folder.ends_with("cloning")));

        // The empty folder gets its files: a change in a folder that waits makes a look
        // due, and the look registers it.
        write(&www.join("empty"), "index.php", "<?php");
        core.on_folder_entries_changed(&www.join("empty"));
        assert!(core.parked.due.is_some());
        core.scan_parked();
        assert!(find(&core, "empty").is_some());
        assert!(core.parked.due.is_none());

        // A Git clone that still checks out waits and is looked at again, then registered.
        std::fs::write(www.join("cloning").join(".git").join("index.lock"), "").unwrap();
        write(&www.join("cloning"), "index.php", "<?php");
        core.scan_parked();
        assert!(find(&core, "cloning").is_none());
        assert!(
            core.parked.due.is_some(),
            "a running clone is looked at again"
        );
        std::fs::remove_file(www.join("cloning").join(".git").join("index.lock")).unwrap();
        core.scan_parked();
        assert!(find(&core, "cloning").is_some());

        // Nothing starts.
        assert!(core.projects.iter().all(|entry| !entry.is_up()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn renamed_and_deleted_folders() {
        let root = test_root("gone");
        let www = root.join("www");
        for name in ["alpha", "beta", "delta", "omega"] {
            write(&www.join(name), "index.php", "<?php");
        }
        let mut core = test_core(&root);
        for name in ["alpha", "beta", "delta", "omega"] {
            assert!(find(&core, name).is_some(), "{name} is registered");
        }
        // Opening the page clears New; that is not a change.
        let alpha = ProjectId::new("alpha").unwrap();
        core.handle(Command::CheckProject(alpha));
        let opened = find(&core, "alpha").unwrap();
        assert!(!opened.is_new());
        assert!(!opened.parked.as_ref().unwrap().changed);

        // The owner changes beta in its page and delta in the row's menu.
        let mut edited = find(&core, "beta").unwrap().clone();
        edited.proxy_read_timeout_secs = 600;
        // The page's copy may be older; the engine keeps its own origin.
        edited.parked = None;
        core.save_project(*Save::new(edited, None));
        let saved = find(&core, "beta").unwrap();
        assert!(saved.parked.as_ref().unwrap().changed);
        assert!(!saved.is_new(), "a change clears New");
        assert_eq!(saved.proxy_read_timeout_secs, 600);
        let delta = ProjectId::new("delta").unwrap();
        core.set_project_start_on_open(&delta, true);
        assert!(
            find(&core, "delta")
                .unwrap()
                .parked
                .as_ref()
                .unwrap()
                .changed
        );

        // alpha is renamed; beta, delta and omega are deleted.
        std::fs::rename(www.join("alpha"), www.join("gamma")).unwrap();
        for name in ["beta", "delta", "omega"] {
            std::fs::remove_dir_all(www.join(name)).unwrap();
        }
        core.scan_parked();
        assert!(
            find(&core, "alpha").is_none(),
            "unchanged and its folder is gone"
        );
        assert!(
            find(&core, "gamma").unwrap().is_new(),
            "the renamed folder is new"
        );
        assert!(find(&core, "omega").is_none());
        assert!(find(&core, "beta").is_some(), "a changed project stays");
        assert!(find(&core, "delta").is_some());
        let saved = project::load_all(core.paths.data()).0;
        assert!(!saved.iter().any(|project| project.name.as_str() == "alpha"));
        assert!(saved.iter().any(|project| project.name.as_str() == "beta"));

        // A parked folder added in Settings is read; while it cannot be reached, nothing of
        // it is removed.
        let unplugged = root.join("unplugged");
        write(&unplugged.join("site"), "index.php", "<?php");
        let mut settings = core.settings.clone();
        settings.parked_folders = vec![unplugged.clone()];
        core.save_settings(*Save::new(settings, None));
        assert!(find(&core, "site").is_some());
        std::fs::remove_dir_all(&unplugged).unwrap();
        core.scan_parked();
        assert!(find(&core, "site").is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The snapshot's folder warnings follow the projects folder set in Settings.
    #[test]
    fn the_folder_warnings_follow_the_projects_folder() {
        let root = test_root("folder-warnings");
        let mut core = test_core(&root);
        let spaces = |core: &mut Core| {
            core.publish();
            let snapshot = std::sync::Arc::clone(&core.slot.read().unwrap());
            snapshot
                .folders
                .warnings
                .iter()
                .any(|line| line.starts_with("The projects folder has spaces"))
        };
        assert!(!spaces(&mut core));
        let mut settings = core.settings.clone();
        settings.projects_folder = Some(root.join("my sites"));
        core.save_settings(*Save::new(settings, None));
        assert!(spaces(&mut core));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_package_json_without_scripts_and_static_files_are_registered() {
        let root = test_root("kinds");
        let www = root.join("www");
        write(
            &www.join("tool"),
            "package.json",
            r#"{"name":"tool","dependencies":{"express":"^5.0.0"}}"#,
        );
        write(&www.join("landing"), "index.html", "<h1>landing</h1>");
        let mut core = test_core(&root);

        let tool = find(&core, "tool").expect("a package.json without scripts is registered");
        assert!(matches!(tool.runtime, Runtime::Js(_)));
        assert!(tool.commands.processes.is_empty());
        let index = core
            .project_index(&ProjectId::new("tool").unwrap())
            .unwrap();
        assert_eq!(
            core.project_view(index).status,
            crate::api::ProjectStatus::NotSetUp
        );
        assert_eq!(note(&core, "tool"), None);

        let landing = find(&core, "landing").expect("static files are registered");
        assert_eq!(landing.template, Template::Blank);
        assert!(matches!(landing.runtime, Runtime::Php(_)));
        assert!(landing.web_root.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_taken_name_gets_the_next_free_number() {
        let root = test_root("numbers");
        let www = root.join("www");
        let first = root.join("first");
        let second = root.join("second");
        // Made by the owner, outside the parked folders, with the alias web.localhost.
        owner_project(&root, "shop", &root.join("elsewhere").join("shop"), 18_000);
        let mut shop = project::load_all(&root.join("data")).0.remove(0);
        shop.aliases = vec!["web.localhost".to_owned(), "blog.test".to_owned()];
        project::save(&root.join("data"), &shop).unwrap();
        write(&www.join("api"), "index.php", "<?php");
        write(&first.join("api"), "index.php", "<?php");
        write(&second.join("API"), "index.php", "<?php");
        write(&first.join("web"), "index.php", "<?php");
        write(&first.join("blog"), "index.php", "<?php");
        let settings = Settings {
            parked_folders: vec![first.clone(), second.clone()],
            ..Settings::default()
        };
        settings.save(&root.join("data")).unwrap();

        let mut core = test_core(&root);

        // The projects folder comes first, then the parked folders in list order.
        let api = find(&core, "api").unwrap();
        assert!(same_folder(&api.folder, &www.join("api")));
        assert!(api.parked.as_ref().unwrap().named.is_none());
        let api_2 = find(&core, "api-2").unwrap();
        assert!(same_folder(&api_2.folder, &first.join("api")));
        assert_eq!(api_2.domain, "api-2.localhost");
        let note_2 = api_2.parked.as_ref().unwrap().naming_note("api-2").unwrap();
        assert!(note_2.starts_with("Named api-2: api is used by "));
        assert!(note_2.ends_with(&format!("www{}api", std::path::MAIN_SEPARATOR)));
        // A name in other capitals is the same name.
        let api_3 = find(&core, "api-3").unwrap();
        assert!(same_folder(&api_3.folder, &second.join("API")));
        let named = api_3.parked.as_ref().unwrap().named.as_ref().unwrap();
        assert_eq!(named.taken, "api");
        // A domain taken as an alias counts too.
        let web = find(&core, "web-2").expect("web.localhost is an alias of shop");
        assert_eq!(
            web.parked.as_ref().unwrap().naming_note("web-2").as_deref(),
            Some("Named web-2: web.localhost is used by shop (alias)")
        );
        assert!(find(&core, "web").is_none());
        // So does an alias with the same .localhost twin (roadmap 41.6).
        let blog = find(&core, "blog-2").expect("blog.test answers on blog.localhost");
        assert_eq!(
            blog.parked
                .as_ref()
                .unwrap()
                .naming_note("blog-2")
                .as_deref(),
            Some("Named blog-2: blog.localhost is used by shop (alias)")
        );
        assert!(find(&core, "blog").is_none());
        assert!(core.parked_view().skipped.is_empty());

        // A registered project never changes its name: api's folder goes, api-2 stays.
        std::fs::remove_dir_all(www.join("api")).unwrap();
        core.scan_parked();
        assert!(find(&core, "api").is_none());
        assert!(find(&core, "api-2").is_some());
        assert!(find(&core, "api-3").is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_projects_folder_that_is_not_parked_adds_nothing() {
        let root = test_root("off");
        write(&root.join("www").join("shop"), "index.php", "<?php");
        let settings = Settings {
            park_projects_folder: false,
            ..Settings::default()
        };
        settings.save(&root.join("data")).unwrap();
        let core = test_core(&root);
        assert!(core.projects.is_empty());
        assert!(core.parked_view().folders.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
