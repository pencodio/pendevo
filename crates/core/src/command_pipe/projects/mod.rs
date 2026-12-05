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
mod plan;
mod plan_create;
mod versions;

pub(super) use self::config::project_config;
pub(super) use self::create::{create_project, install_release};
pub(super) use self::versions::create_choices;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, NoticeLevel, ProjectStatus, Snapshot};
use crate::catalog::ComponentKind;
use crate::command_pipe::answers::find_project;
use crate::command_pipe::protocol::{Failure, FailureKind, Progress};
use crate::command_pipe::server::closing_failure;
use crate::project::{Commands, InstallStep, JsEngine, Project, ProjectId, Runtime};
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

/// Makes a refusal: PenDevo does not do this, and the message says what to do instead.
///
/// * `message` - what is wrong and what to do.
fn refused(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Refused, message)
}

/// Makes the failure of work that ran and failed or did not end in time.
///
/// * `message` - what went wrong and what to do.
fn failed(message: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Failed, message)
}

/// Returns the component of a web server.
///
/// * `kind` - Apache or Nginx.
fn server_component(kind: WebServerKind) -> ComponentKind {
    match kind {
        WebServerKind::Apache => ComponentKind::Apache,
        WebServerKind::Nginx => ComponentKind::Nginx,
    }
}

/// Returns the component of a Node.js or Bun runtime.
///
/// * `engine` - Node.js or Bun.
fn engine_component(engine: JsEngine) -> ComponentKind {
    match engine {
        JsEngine::Node => ComponentKind::Node,
        JsEngine::Bun => ComponentKind::Bun,
    }
}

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
    let text = |path: &Path| {
        path.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    text(first) == text(second)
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

/// Returns the runtime word of a project: `php`, `node` or `bun`.
///
/// * `runtime` - the runtime.
fn runtime_word(runtime: &Runtime) -> &'static str {
    match runtime {
        Runtime::Php(_) => "php",
        Runtime::Js(js) => match js.engine {
            JsEngine::Node => "node",
            JsEngine::Bun => "bun",
        },
    }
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

/// Returns the id of the newest notice, so later ones can be told apart.
///
/// * `snapshot` - the snapshot.
fn newest_notice(snapshot: &Snapshot) -> u64 {
    snapshot
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0)
}

/// Saves a changed project as Save in the app does, and waits for the app's notice and, for a
/// project that was running, until it runs again with what changed.
///
/// * `core` - the handle to the engine.
/// * `changed` - the project with its changes.
/// * `was_up` - it was running or starting before the change.
/// * `deadline` - when the wait for the restart ends.
/// * `timeout` - the time the deadline was set from, for the message.
///
/// Returns what was done, or why it was not saved.
pub(super) fn save_project(
    core: &CoreHandle,
    changed: Project,
    was_up: bool,
    deadline: Instant,
    timeout: Duration,
) -> Result<String, Failure> {
    let name = changed.name.to_string();
    let notice_mark = core
        .snapshot()
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0);
    core.send(Command::SaveProject(Box::new(changed)));
    let save_deadline = Instant::now() + SAVE_WAIT;
    let saved_text = loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        let notices: Vec<&crate::api::Notice> = snapshot
            .notices
            .iter()
            .filter(|notice| notice.id > notice_mark)
            .collect();
        if let Some(notice) = notices
            .iter()
            .find(|notice| notice.level == NoticeLevel::Success && notice.text.contains(&name))
        {
            break notice.text.clone();
        }
        if let Some(notice) = notices
            .iter()
            .find(|notice| matches!(notice.level, NoticeLevel::Error | NoticeLevel::Warning))
        {
            return Err(failed(format!("{name} was not changed: {}", notice.text)));
        }
        if Instant::now() >= save_deadline {
            return Err(failed(format!(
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
            if Instant::now() >= deadline {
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

/// Deletes a project as Delete in the app does (a running one is stopped first) and waits
/// until it is gone. Its code folder and databases are kept.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `project` - the project.
/// * `timeout` - how long the stop and delete may take.
///
/// Returns the project's name and what was done, or why it was not deleted.
pub(super) fn delete_project(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    timeout: Duration,
) -> Result<(String, String), Failure> {
    let view = find_project(snapshot, project)?;
    let name = view.name().to_owned();
    let folder: PathBuf = view.project.folder.clone();
    let Ok(id) = ProjectId::new(&name) else {
        return Err(refused(format!("{name} is not a valid project name.")));
    };
    let notice_mark = core
        .snapshot()
        .notices
        .iter()
        .map(|notice| notice.id)
        .max()
        .unwrap_or(0);
    core.send(Command::DeleteProject(id));
    let deadline = Instant::now() + timeout;
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if find_project(&snapshot, &name).is_err() {
            let warning = snapshot.notices.iter().find(|notice| {
                notice.id > notice_mark
                    && notice.level == NoticeLevel::Warning
                    && notice.text.contains(&name)
            });
            let message = match warning {
                Some(notice) => notice.text.clone(),
                None => format!(
                    "{name} deleted: its settings, generated config, logs and proxy route are \
                     gone. Its code folder {} and its databases were kept.",
                    folder.display()
                ),
            };
            return Ok((name, message));
        }
        if Instant::now() >= deadline {
            return Err(failed(format!(
                "{name} is still being stopped and deleted after {} s; PenDevo goes on with \
                 it. Run pendevo list in a moment.",
                timeout.as_secs()
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
