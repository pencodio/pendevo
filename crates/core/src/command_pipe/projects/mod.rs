//! The project commands over the command pipe (roadmap 22.8): `pendevo create` works out a new
//! project as New project does and creates it, `pendevo config` prints or changes a project's
//! settings as Save in the app does, and `pendevo delete` deletes one as Delete does. Each sends
//! the command the app sends and follows the snapshot until the work ends; nothing here
//! does the work itself. Downloads the user's command needs go through Install, as in New
//! project, and are reported as progress lines.
//!
//! Each choice of a create carries where it came from (`--php`, `default`, `folder`, or a
//! repo file such as `composer.json require ^8.2`). In an existing folder the choices come
//! from the repo's own files first (roadmap 22.9): builds, extensions, the package manager,
//! and the database instances, Mailpit and database `.env.example` names, with `--write-env`
//! filling `.env`.

mod config;
mod create;
mod live;
mod plan;
mod plan_create;
mod versions;

pub(super) use self::config::project_config;
pub(super) use self::create::{create_project, install_release};
pub(super) use self::live::project_live;
pub(crate) use self::plan_create::plan_parked;
pub(super) use self::versions::create_choices;

use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use crate::api::{
    CodeFolderFate, CodeRemoval, Command, CoreHandle, DeleteResult, ProjectStatus, ProjectView,
    Save, Snapshot,
};
use crate::command_pipe::answers::find_project;
use crate::command_pipe::protocol::{DeletedProject, Failure, FailureKind, Progress};
use crate::command_pipe::server::closing_failure;
use crate::command_pipe::{failed, refused, still_running};
use crate::project::{Commands, InstallStep, Project, ProjectId};
use crate::settings::WebServerKind;
use crate::templates::detect::PackageManager;

/// How often the snapshot is checked while waiting.
const POLL: Duration = Duration::from_millis(100);

/// The shortest time between two progress lines of the same step.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);

/// How long a save waits for the app's notice.
const SAVE_WAIT: Duration = Duration::from_secs(15);

/// How long a finished install waits for its build to show in the snapshot.
const SCAN_WAIT: Duration = Duration::from_secs(30);

/// The process name a `--command` gets when the project has no app process yet.
const COMMAND_NAME: &str = "dev";

/// Returns the word of a web server: `apache` or `nginx`.
///
/// * `kind` - the web server.
fn server_word(kind: WebServerKind) -> &'static str {
    match kind {
        WebServerKind::Apache => "apache",
        WebServerKind::Nginx => "nginx",
    }
}

/// Reads `--web-server KIND[@VERSION]`.
///
/// * `typed` - what the user typed.
///
/// Returns the web server and the version typed, if any.
pub fn parse_web_server(typed: &str) -> Result<(WebServerKind, Option<String>), String> {
    let (kind, version) = match typed.split_once('@') {
        Some((kind, version)) => (kind, Some(version.trim().to_owned())),
        None => (typed, None),
    };
    let kind = match kind.trim().to_lowercase().as_str() {
        "apache" | "httpd" => WebServerKind::Apache,
        "nginx" => WebServerKind::Nginx,
        _ => {
            return Err(format!(
                "--web-server takes apache or nginx, optionally with a version: \
                 --web-server nginx@1.28, not \"{typed}\"."
            ));
        }
    };
    let version = version.filter(|version| !version.is_empty());
    Ok((kind, version))
}

/// Returns whether two paths name the same folder, in any case.
///
/// * `first`, `second` - the paths.
fn same_folder(first: &Path, second: &Path) -> bool {
    // The same check New project in the app makes (roadmap 42.8).
    crate::single_instance::same_folder(first, second)
}

/// Returns the words of the install steps, as On start runs them. `composer install` is
/// left out for a folder without `composer.json`, where On start skips it.
///
/// * `commands` - the On start commands.
/// * `folder` - the project folder, when its files are there to look at; `None` for a
///   template that writes them.
fn install_words(commands: &Commands, folder: Option<&Path>) -> Vec<String> {
    let has_composer = folder.is_none_or(|folder| folder.join("composer.json").is_file());
    commands
        .install
        .iter()
        .filter(|step| **step != InstallStep::Composer || has_composer)
        .map(|step| {
            match step {
                InstallStep::Composer => "composer install",
                InstallStep::Node => "npm install (or pnpm, yarn by the lockfile)",
                InstallStep::Bun => "bun install",
            }
            .to_owned()
        })
        .collect()
}

/// Returns the app processes as `name: command` lines.
///
/// * `commands` - the On start commands.
fn process_lines(commands: &Commands) -> Vec<String> {
    commands
        .processes
        .iter()
        .map(|process| format!("{}: {}", process.name, process.command))
        .collect()
}

/// Returns the word of a package manager: `npm`, `pnpm`, `yarn` or `bun`.
///
/// * `manager` - the package manager.
fn manager_word(manager: PackageManager) -> &'static str {
    match manager {
        PackageManager::Npm => "npm",
        PackageManager::Pnpm => "pnpm",
        PackageManager::Yarn => "yarn",
        PackageManager::Bun => "bun",
    }
}

/// Sends progress lines for a task, at most one per [`PROGRESS_EVERY`] for the same step.
#[derive(Debug, Default)]
struct ProgressSender {
    last_step: String,
    last_sent: Option<Instant>,
}

impl ProgressSender {
    /// Sends a progress line when the step changed or enough time has passed.
    ///
    /// * `step` - what the task does now.
    /// * `done`, `total` - its bytes.
    /// * `progress` - where progress lines go.
    fn send(
        &mut self,
        step: &str,
        done: u64,
        total: Option<u64>,
        progress: &mut dyn FnMut(Progress),
    ) {
        let due = self
            .last_sent
            .is_none_or(|sent| sent.elapsed() >= PROGRESS_EVERY);
        if step == self.last_step && !due {
            return;
        }
        self.last_step = step.to_owned();
        self.last_sent = Some(Instant::now());
        progress(Progress {
            step: step.to_owned(),
            done_bytes: done,
            total_bytes: total,
            source: None,
        });
    }
}

/// Saves a changed project as Save in the app does, and waits for the outcome of this save
/// (its request id) and, for a project that was running, until it runs again with what
/// changed. The save is based on the copy the change was made from: when the project changed
/// elsewhere meanwhile (during a download), PenDevo refuses it instead of putting the other
/// change back (roadmap 42.4).
///
/// * `core` - the handle to the engine.
/// * `changed` - the project with its changes.
/// * `based_on` - the project as it was read before the change.
/// * `was_up` - it was running or starting before the change.
/// * `deadline` - when the wait for the restart ends.
/// * `timeout` - the time the deadline was set from, for the message.
///
/// Returns what was done, or why it was not saved.
pub(super) fn save_project(
    core: &CoreHandle,
    changed: Project,
    based_on: &Project,
    was_up: bool,
    deadline: Instant,
    timeout: Duration,
) -> Result<String, Failure> {
    let name = changed.name.to_string();
    let save = Save::new(changed, Some(based_on.clone()));
    let request = save.request;
    core.send(Command::SaveProject(save));
    let save_deadline = crate::command_pipe::deadline_after(SAVE_WAIT);
    let saved_text = loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if let Some(outcome) = snapshot.save_outcome(request) {
            if outcome.saved {
                break outcome.message.clone();
            }
            return Err(failed(format!(
                "{name} was not changed: {}",
                outcome.message
            )));
        }
        if crate::command_pipe::time_is_up(save_deadline) {
            return Err(still_running(format!(
                "PenDevo did not confirm the save of {name} within {} s. Run pendevo config \
                 {name} to see its settings.",
                SAVE_WAIT.as_secs()
            )));
        }
    };

    // A running project restarts what changed: wait until it runs again.
    let mut message = saved_text;
    if was_up {
        loop {
            let snapshot = core.snapshot();
            let Ok(view) = find_project(&snapshot, &name) else {
                break;
            };
            let settled = !view.busy
                && matches!(
                    view.status,
                    ProjectStatus::Running | ProjectStatus::Crashed | ProjectStatus::Stopped
                );
            if settled {
                if view.status != ProjectStatus::Running {
                    let error = view.error.clone().unwrap_or_default();
                    return Err(failed(format!(
                        "{name} was saved, but it did not run again: {error} Run pendevo logs \
                         {name} to see why."
                    )));
                }
                message.push_str(" It runs again.");
                break;
            }
            if crate::command_pipe::time_is_up(deadline) {
                message.push_str(&format!(
                    " It is still restarting after {} s; run pendevo describe {name} to see \
                     where it stands.",
                    timeout.as_secs()
                ));
                break;
            }
            std::thread::sleep(POLL);
        }
    }
    Ok(message)
}

/// Deletes a project as Delete in the app does and waits for the outcome: a running one is
/// stopped first; in a parked folder its code folder goes to the Recycle Bin (or for good with
/// `permanent`); elsewhere it is kept. Databases are never dropped (roadmap 39.6).
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `project` - the project.
/// * `permanent` - delete the code folder of a project in a parked folder for good.
/// * `timeout` - how long the stop and delete may take.
///
/// Returns what was deleted and kept, or why the project was not deleted.
pub(super) fn delete_project(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    permanent: bool,
    timeout: Duration,
) -> Result<DeletedProject, Failure> {
    let view = find_project(snapshot, project)?;
    let name = view.name().to_owned();
    let Ok(id) = ProjectId::new(&name) else {
        return Err(refused(format!("{name} is not a valid project name.")));
    };
    if permanent && snapshot.parked.holder_of(&view.project.folder).is_none() {
        return Err(refused(format!(
            "{name} is not in a parked folder, so pendevo delete keeps its code folder {} and \
             --permanent does not apply. Leave out --permanent.",
            view.project.folder.display()
        )));
    }
    if permanent && let Some(message) = permanent_refusal(&name, view.code_removal.as_ref()) {
        return Err(refused(message));
    }
    let (done, reply) = channel();
    core.send(Command::DeleteProject {
        name: id,
        permanent,
        done: Some(done),
    });
    let deadline = crate::command_pipe::deadline_after(timeout);
    let received = loop {
        match reply.recv_timeout(POLL) {
            Err(RecvTimeoutError::Timeout) if !crate::command_pipe::time_is_up(deadline) => {}
            other => break other,
        }
    };
    let outcome = match received {
        Ok(outcome) => outcome,
        Err(RecvTimeoutError::Timeout) => {
            return Err(still_running(format!(
                "{name} is still being stopped and deleted after {} s; PenDevo goes on with \
                 it. Run pendevo list in a moment.",
                timeout.as_secs()
            )));
        }
        Err(RecvTimeoutError::Disconnected) => {
            if core.snapshot().closing.is_some() {
                return Err(closing_failure());
            }
            return Err(failed(format!(
                "PenDevo stopped deleting {name}. Run pendevo list to see whether it is still \
                 there."
            )));
        }
    };
    match outcome.result {
        DeleteResult::Deleted(fate) => Ok(DeletedProject {
            project: outcome.project,
            message: outcome.message,
            code_folder: match fate {
                CodeFolderFate::Kept => "kept",
                CodeFolderFate::Recycled => "recycle_bin",
                CodeFolderFate::DeletedPermanently => "deleted",
            }
            .to_owned(),
            folder: outcome.folder,
            linked_databases: outcome.linked,
        }),
        DeleteResult::RecycleBinRefused(_) => Err(Failure::new(
            FailureKind::RecycleBinRefused,
            format!(
                "{} To delete the folder for good, run pendevo delete {name} --permanent --yes \
                 (only when the user agreed).",
                outcome.message
            ),
        )),
        DeleteResult::Failed(_) => Err(failed(outcome.message)),
    }
}

/// Returns why `--permanent` is refused, as the app's Delete offers a permanent delete only
/// after the Recycle Bin refused the code folder (1.6c).
///
/// * `name` - the project.
/// * `code_removal` - what the last Delete did with the code folder.
///
/// Returns the message, or `None` when the Recycle Bin refused the folder at the last Delete.
fn permanent_refusal(name: &str, code_removal: Option<&CodeRemoval>) -> Option<String> {
    if matches!(code_removal, Some(CodeRemoval::Refused(_))) {
        return None;
    }
    Some(format!(
        "--permanent is only for a code folder the Recycle Bin refused, and it has not \
         refused {name}'s. Run pendevo delete {name} --yes first: the folder goes to the \
         Recycle Bin, and only if the Recycle Bin refuses it can --permanent delete it for \
         good. Nothing was deleted."
    ))
}

/// Returns why a domain cannot be used: another project has it as its domain or alias, or
/// has a name with the same `.localhost` twin (roadmap 41.6).
///
/// * `projects` - every project.
/// * `domain` - the domain asked for.
/// * `except` - the project being changed, left out.
///
/// Returns the message without its last sentence, or `None` when the domain is free.
pub(super) fn domain_taken(
    projects: &[ProjectView],
    domain: &str,
    except: Option<&str>,
) -> Option<String> {
    for view in projects {
        if Some(view.name()) == except {
            continue;
        }
        let names = std::iter::once(&view.project.domain).chain(view.project.aliases.iter());
        for theirs in names {
            let Some(shared) = crate::domains::shared_name(domain, theirs) else {
                continue;
            };
            if theirs == domain {
                return Some(format!("{domain} is used by the project {}.", view.name()));
            }
            return Some(format!(
                "{domain} clashes with {theirs} of the project {}: the proxy answers both on \
                 {shared}.",
                view.name()
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `pendevo create` and `pendevo config` compare the `.localhost` twins too (roadmap 41.6).
    #[test]
    fn a_domain_with_a_taken_twin_is_taken() {
        let mut view = crate::command_pipe::answers::tests::project("shop", ProjectStatus::Stopped);
        view.project.domain = "shop.localhost".to_owned();
        let projects = vec![view];
        let taken = domain_taken(&projects, "shop.test", None).unwrap();
        assert!(taken.contains("answers both on shop.localhost"), "{taken}");
        let same = domain_taken(&projects, "shop.localhost", None).unwrap();
        assert_eq!(same, "shop.localhost is used by the project shop.");
        assert_eq!(domain_taken(&projects, "shop.test", Some("shop")), None);
        assert_eq!(domain_taken(&projects, "blog.test", None), None);
    }

    /// `--permanent` follows the app's rule: only after the Recycle Bin refused (roadmap 41.5).
    #[test]
    fn a_permanent_delete_needs_a_refusal_first() {
        let refusal = permanent_refusal("shop", None).unwrap();
        assert!(
            refusal.contains("pendevo delete shop --yes first"),
            "{refusal}"
        );
        assert!(permanent_refusal("shop", Some(&CodeRemoval::MovingToRecycleBin)).is_some());
        let refused = CodeRemoval::Refused("it is too large".to_owned());
        assert_eq!(permanent_refusal("shop", Some(&refused)), None);
    }

    #[test]
    fn composer_install_is_listed_only_with_a_composer_json() {
        let commands = Commands {
            install: vec![InstallStep::Composer, InstallStep::Node],
            ..Commands::default()
        };
        let folder = std::env::temp_dir().join(format!("pendevo-words-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let node_only = vec!["npm install (or pnpm, yarn by the lockfile)".to_owned()];
        assert_eq!(install_words(&commands, Some(&folder)), node_only);
        std::fs::write(folder.join("composer.json"), "{}").unwrap();
        assert_eq!(install_words(&commands, Some(&folder)).len(), 2);
        // A template writes composer.json itself.
        assert_eq!(install_words(&commands, None).len(), 2);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn web_servers_are_read_with_or_without_a_version() {
        assert_eq!(
            parse_web_server("nginx").unwrap(),
            (WebServerKind::Nginx, None)
        );
        assert_eq!(
            parse_web_server("Apache@2.4.65").unwrap(),
            (WebServerKind::Apache, Some("2.4.65".to_owned()))
        );
        assert!(
            parse_web_server("caddy")
                .unwrap_err()
                .contains("apache or nginx")
        );
    }
}
