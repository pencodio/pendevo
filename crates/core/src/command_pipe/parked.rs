//! Parked folders over the command pipe (roadmap 39.2): `pendevo parked` lists them,
//! `pendevo park` and `pendevo unpark` change Settings › Parked folders as the app does.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, Snapshot};
use crate::command_pipe::protocol::{
    Failure, FailureKind, ParkedFolder, ParkedList, ParkedProject, SkippedSubfolder,
};
use crate::command_pipe::{failed, refused};
use crate::single_instance::same_folder;

/// How often the snapshot is read while the engine applies the change.
const POLL: Duration = Duration::from_millis(100);

/// Returns the parked folders with the projects each gives and the subfolders skipped.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `changed` - whether a park or an unpark changed the setting.
/// * `message` - what was done; empty for the plain list, which then says how many folders
///   are parked.
pub fn parked_list(snapshot: &Snapshot, changed: bool, message: String) -> ParkedList {
    let mut folders = Vec::new();
    for folder in &snapshot.parked.folders {
        let mut projects = Vec::new();
        for view in &snapshot.projects {
            let holder = snapshot.parked.holder_of(&view.project.folder);
            if holder.is_some_and(|holder| same_folder(holder, folder)) {
                projects.push(ParkedProject {
                    name: view.name().to_owned(),
                    new: view.is_new(),
                    naming: view
                        .project
                        .parked
                        .as_ref()
                        .and_then(|origin| origin.naming_note(view.name())),
                });
            }
        }
        let skipped = snapshot
            .parked
            .skipped
            .iter()
            .filter(|skipped| {
                skipped
                    .folder
                    .parent()
                    .is_some_and(|parent| same_folder(parent, folder))
            })
            .map(|skipped| SkippedSubfolder {
                folder: skipped.folder.clone(),
                reason: skipped.reason.clone(),
            })
            .collect();
        folders.push(ParkedFolder {
            folder: folder.clone(),
            projects_folder: same_folder(folder, &snapshot.folders.projects),
            reachable: folder.is_dir(),
            projects,
            skipped,
        });
    }
    let message = if message.is_empty() {
        match folders.len() {
            0 => "No folder is parked. Park one with pendevo park FOLDER.".to_owned(),
            1 => "1 folder is parked: each of its subfolders is a project.".to_owned(),
            count => format!("{count} folders are parked: each of their subfolders is a project."),
        }
    } else {
        message
    };
    ParkedList {
        folders,
        changed,
        message,
    }
}

/// Parks a folder as Settings › Parked folders does, and waits until the engine has looked
/// at its subfolders.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the engine's latest snapshot.
/// * `folder` - the folder, an absolute path.
/// * `timeout` - how long to wait for the engine.
///
/// Returns the parked folders, or why the folder cannot be parked.
pub(super) fn park(
    core: &CoreHandle,
    snapshot: &Snapshot,
    folder: &Path,
    timeout: Duration,
) -> Result<ParkedList, Failure> {
    let folder = plain_folder(folder);
    if !folder.is_dir() {
        return Err(Failure::new(
            FailureKind::NotFound,
            format!("There is no folder {}.", folder.display()),
        ));
    }
    check_parkable(snapshot, &folder)?;
    if is_parked(snapshot, &folder) {
        let message = format!("{} is parked already.", folder.display());
        return Ok(parked_list(snapshot, false, message));
    }
    let mut settings = snapshot.settings.clone();
    if same_folder(&folder, &snapshot.folders.projects) {
        settings.park_projects_folder = true;
    } else {
        settings.parked_folders.push(folder.clone());
    }
    core.send(Command::SaveSettings(Box::new(settings)));
    let latest = wait_for(core, timeout, |latest| is_parked(latest, &folder))?;
    let count = parked_list(&latest, false, String::new())
        .folders
        .iter()
        .find(|parked| same_folder(&parked.folder, &folder))
        .map_or(0, |parked| parked.projects.len());
    let message = format!(
        "Parked {}: each of its subfolders is a project. It gives {}.",
        folder.display(),
        projects_word(count)
    );
    Ok(parked_list(&latest, true, message))
}

/// Stops parking a folder; the projects found in it stay.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the engine's latest snapshot.
/// * `folder` - the folder, an absolute path.
/// * `timeout` - how long to wait for the engine.
///
/// Returns the parked folders left, or a not-found failure when the folder is not parked.
pub(super) fn unpark(
    core: &CoreHandle,
    snapshot: &Snapshot,
    folder: &Path,
    timeout: Duration,
) -> Result<ParkedList, Failure> {
    let folder = plain_folder(folder);
    if !is_parked(snapshot, &folder) {
        let parked: Vec<String> = snapshot
            .parked
            .folders
            .iter()
            .map(|parked| parked.display().to_string())
            .collect();
        let known = if parked.is_empty() {
            "No folder is parked.".to_owned()
        } else {
            format!("The parked folders are {}.", parked.join(", "))
        };
        return Err(Failure::new(
            FailureKind::NotFound,
            format!("{} is not a parked folder. {known}", folder.display()),
        ));
    }
    let mut settings = snapshot.settings.clone();
    if same_folder(&folder, &snapshot.folders.projects) {
        settings.park_projects_folder = false;
    }
    settings
        .parked_folders
        .retain(|parked| !same_folder(parked, &folder));
    core.send(Command::SaveSettings(Box::new(settings)));
    let latest = wait_for(core, timeout, |latest| !is_parked(latest, &folder))?;
    let message = format!(
        "{} is no longer parked. The projects found in it stay; new subfolders are no longer \
         added.",
        folder.display()
    );
    Ok(parked_list(&latest, true, message))
}

/// Returns a folder without a trailing backslash, so `D:\sites\` and `D:\sites` are kept
/// alike.
///
/// * `folder` - the folder as given.
fn plain_folder(folder: &Path) -> PathBuf {
    let text = folder.to_string_lossy();
    let trimmed = text.trim_end_matches(['\\', '/']);
    // A drive root keeps its backslash: `D:` alone is the current folder of the drive.
    if trimmed.ends_with(':') {
        return folder.to_path_buf();
    }
    PathBuf::from(trimmed)
}

/// Returns whether a folder is parked now.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `folder` - the folder.
fn is_parked(snapshot: &Snapshot, folder: &Path) -> bool {
    snapshot
        .parked
        .folders
        .iter()
        .any(|parked| same_folder(parked, folder))
}

/// Refuses folders whose subfolders are not projects: a drive root, PenDevo's own folder or
/// a folder inside its data folder, and a project's folder or a folder inside one.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `folder` - the folder.
///
/// Returns nothing when the folder can be parked, or the refusal.
fn check_parkable(snapshot: &Snapshot, folder: &Path) -> Result<(), Failure> {
    if folder.parent().is_none() {
        return Err(refused(format!(
            "{} is a whole drive. Park the folder that holds your projects, such as \
             {}.",
            folder.display(),
            folder.join("sites").display()
        )));
    }
    let root = &snapshot.folders.root;
    let data = &snapshot.folders.data;
    if same_folder(folder, root) || is_inside(folder, data) {
        return Err(refused(format!(
            "{} is PenDevo's own folder. Park the folder that holds your projects.",
            folder.display()
        )));
    }
    for view in &snapshot.projects {
        if is_inside(folder, &view.project.folder) {
            return Err(refused(format!(
                "{} is in the folder of the project {}, so its subfolders are not projects. \
                 Park the folder that holds your projects.",
                folder.display(),
                view.name()
            )));
        }
    }
    Ok(())
}

/// Returns whether a folder is another folder or inside it.
///
/// * `folder` - the folder.
/// * `outer` - the folder it may be in.
fn is_inside(folder: &Path, outer: &Path) -> bool {
    folder
        .ancestors()
        .any(|ancestor| same_folder(ancestor, outer))
}

/// Returns "no projects", "1 project" or "N projects".
///
/// * `count` - how many.
fn projects_word(count: usize) -> String {
    match count {
        0 => "no projects yet".to_owned(),
        1 => "1 project".to_owned(),
        count => format!("{count} projects"),
    }
}

/// Waits until the engine's snapshot shows a change.
///
/// * `core` - the handle to the engine.
/// * `timeout` - how long to wait.
/// * `done` - whether a snapshot shows the change.
///
/// Returns the snapshot that shows it, or a failure when PenDevo closes or the time runs out.
fn wait_for(
    core: &CoreHandle,
    timeout: Duration,
    done: impl Fn(&Snapshot) -> bool,
) -> Result<std::sync::Arc<Snapshot>, Failure> {
    let deadline = Instant::now() + timeout;
    loop {
        let latest = core.snapshot();
        if latest.closing.is_some() {
            return Err(Failure::new(
                FailureKind::Closing,
                "PenDevo is closing and did not save the change.",
            ));
        }
        if done(&latest) {
            return Ok(latest);
        }
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "PenDevo did not save the change within {} s. Run pendevo parked in a moment.",
                timeout.as_secs()
            )));
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ParkedView, SkippedFolder};

    #[test]
    fn folders_list_their_projects_and_skipped_subfolders() {
        let mut snapshot = Snapshot::default();
        snapshot.folders.projects = PathBuf::from("D:\\PenDevo\\www");
        snapshot.parked = ParkedView {
            folders: vec![
                PathBuf::from("D:\\PenDevo\\www"),
                PathBuf::from("E:\\clients"),
            ],
            skipped: vec![SkippedFolder {
                folder: PathBuf::from("E:\\clients\\py"),
                reason: "Python".to_owned(),
            }],
        };
        let list = parked_list(&snapshot, false, String::new());
        assert_eq!(list.folders.len(), 2);
        assert!(list.folders[0].projects_folder);
        assert!(!list.folders[1].projects_folder);
        assert!(list.folders[0].skipped.is_empty());
        assert_eq!(list.folders[1].skipped[0].reason, "Python");
        assert!(list.message.starts_with("2 folders are parked"));
        assert_eq!(
            plain_folder(Path::new("E:\\clients\\")),
            Path::new("E:\\clients")
        );
        assert_eq!(plain_folder(Path::new("E:\\")), Path::new("E:\\"));
    }

    #[test]
    fn a_drive_pendevo_and_a_project_folder_are_not_parked() {
        let mut snapshot = Snapshot::default();
        snapshot.folders.root = PathBuf::from("D:\\PenDevo");
        snapshot.folders.data = PathBuf::from("D:\\PenDevo\\data");
        let refused = |folder: &str| check_parkable(&snapshot, Path::new(folder)).is_err();
        assert!(refused("E:\\"));
        assert!(refused("D:\\PenDevo"));
        assert!(refused("D:\\PenDevo\\data\\bin"));
        assert!(!refused("D:\\PenDevo\\www"));
        assert!(!refused("E:\\clients"));
    }
}
