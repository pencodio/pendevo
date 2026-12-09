//! When the project check runs and where its problems land (roadmap 37.2). The check
//! ([`crate::project_check::check_project`]) runs on Start before the start sequence, when a
//! watched file of the folder changes or the folder goes away, when the project page opens
//! ([`crate::api::Command::CheckProject`]), on window focus, after the project's settings
//! change and when PenDevo opens. It never blocks anything. Its problems, and the timeout port
//! problem found after a start, land in [`crate::api::ProjectView::problems`].

use std::path::Path;

use super::Core;
use crate::api::find_installed;
use crate::builds::resolve::is_build_id;
use crate::catalog::ComponentKind;
use crate::project::{JsEngine, Project, ProjectId, Runtime};
use crate::project_check::start_port::{listening_port, log_lines, start_port_problem};
use crate::project_check::{CheckInputs, InstanceFacts, InstanceLists, Problem, check_project};
use crate::templates::detect::{detect, suggest_command};

/// How much of the end of the app's log the timeout port reader looks at.
const LOG_TAIL_BYTES: u64 = 64 * 1024;

impl Core {
    /// Checks one project again and keeps its problems.
    ///
    /// * `index` - the project's place in the list.
    pub(super) fn check_project_at(&mut self, index: usize) {
        let inputs = self.check_inputs(&self.projects[index].project);
        let problems = check_project(&self.projects[index].project, &inputs);
        self.projects[index].problems = problems;
    }

    /// Checks every project again.
    pub(super) fn check_all_projects(&mut self) {
        for index in 0..self.projects.len() {
            self.check_project_at(index);
        }
    }

    /// Checks a project the page of which has just opened, or that `pendevo describe` asks
    /// about. Its folder is read again first, so the URL rewriting in effect is current
    /// (roadmap 37.7).
    ///
    /// * `name` - the project.
    pub(super) fn on_check_project(&mut self, name: &ProjectId) {
        if let Some(index) = self.project_index(name) {
            self.reread_folder(index);
            self.check_project_at(index);
        }
    }

    /// Checks again the projects that use an instance whose database list was just read, so
    /// a database created or dropped in PenDevo is not reported wrongly until the next check.
    pub(super) fn check_projects_after_databases_read(&mut self) {
        for index in 0..self.projects.len() {
            if matches!(self.projects[index].project.runtime, Runtime::Php(_)) {
                self.check_project_at(index);
            }
        }
    }

    /// Returns what the check needs besides the folder: the project's resolved versions and
    /// PenDevo's database instances, with their databases while they run.
    ///
    /// * `project` - the project.
    fn check_inputs(&self, project: &Project) -> CheckInputs {
        let (php_version, node_version) = match &project.runtime {
            Runtime::Php(php) => (
                self.pin_version(project, ComponentKind::Php, &php.php),
                None,
            ),
            Runtime::Js(js) if js.engine == JsEngine::Node => (
                None,
                self.pin_version(project, ComponentKind::Node, &js.version),
            ),
            Runtime::Js(_) => (None, None),
        };
        let instances = self
            .instances
            .iter()
            .map(|entry| InstanceFacts {
                name: entry.instance.name.clone(),
                engine: entry.instance.engine,
                port: entry.instance.port,
                lists: (entry.is_running() && entry.databases_read).then(|| InstanceLists {
                    databases: entry
                        .databases
                        .iter()
                        .map(|database| database.name.clone())
                        .collect(),
                    // PenDevo does not read the users from the server; a list of the users it
                    // made would call users made elsewhere missing.
                    users: None,
                }),
            })
            .collect();
        CheckInputs {
            php_version,
            node_version,
            instances,
        }
    }

    /// Returns the version of the build a project pins: the installed build's, else the one
    /// remembered with the pin, else the pin itself when it is a version.
    ///
    /// * `project` - the project.
    /// * `kind` - the component.
    /// * `pin` - a build id, or a version from an older project.
    fn pin_version(&self, project: &Project, kind: ComponentKind, pin: &str) -> Option<String> {
        if pin.is_empty() {
            return None;
        }
        if let Some(build) = find_installed(&self.installed, kind, pin)
            && !build.version.is_empty()
        {
            return Some(build.version.clone());
        }
        if let Some(pinned) = project.pinned_builds.get(pin)
            && !pinned.version.is_empty()
        {
            return Some(pinned.version.clone());
        }
        (!is_build_id(kind, pin)).then(|| pin.to_owned())
    }

    /// Remembers where the app's log ends as a start begins, so the timeout port reader
    /// reads only this start's lines.
    ///
    /// * `index` - the project's place in the list.
    pub(super) fn mark_start_log(&mut self, index: usize) {
        let offset = match self.projects[index].project.runtime {
            Runtime::Js(_) => self
                .own_line_log(index)
                .and_then(|log| std::fs::metadata(log).ok())
                .map_or(0, |metadata| metadata.len()),
            Runtime::Php(_) => 0,
        };
        self.projects[index].start_log_offset = offset;
    }

    /// A Node.js or Bun start timed out with no HTTP answer: reads the app's log of this
    /// start for the port it listens on, and keeps the timeout port problem when that is not
    /// the port PenDevo gave it through `PORT`.
    ///
    /// * `index` - the project's place in the list.
    pub(super) fn find_start_port(&mut self, index: usize) {
        let Runtime::Js(js) = &self.projects[index].project.runtime else {
            return;
        };
        let given = js.app_port;
        let bun = js.engine == JsEngine::Bun;
        let Some(log) = self.own_line_log(index) else {
            return;
        };
        let bytes = read_since(&log, self.projects[index].start_log_offset);
        let lines = log_lines(&bytes);
        let Some(found) = listening_port(&lines) else {
            return;
        };
        let hint = start_port_hint(&self.projects[index].project, bun);
        if let Some(problem) = start_port_problem(&found, given, hint) {
            self.projects[index].start_port = Some(problem);
        }
    }
}

/// Returns what the user can do about the timeout port: the start command with the port flag
/// of a known framework, else to make the app read `PORT`.
///
/// * `project` - the project.
/// * `bun` - the project runs on Bun.
fn start_port_hint(project: &Project, bun: bool) -> String {
    let port = project.backend_port();
    let uses_port = project
        .commands
        .processes
        .first()
        .is_some_and(|command| command.command.contains("{port}"));
    if !uses_port
        && let Some(suggestion) = suggest_command(&detect(&project.folder), bun)
        && suggestion.known_framework
    {
        let command = suggestion.command.replace("{port}", &port.to_string());
        return format!("Pass the port: {command}");
    }
    "Make the app listen on process.env.PORT".to_owned()
}

/// Reads the end of a log written since an offset: at most [`LOG_TAIL_BYTES`], from the
/// offset on. A log that got shorter (it was rotated) is read from its start.
///
/// * `log` - the log file.
/// * `offset` - where the log ended when the start began.
fn read_since(log: &Path, offset: u64) -> Vec<u8> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(log) else {
        return Vec::new();
    };
    let length = file.metadata().map_or(0, |metadata| metadata.len());
    let from_offset = if length >= offset { offset } else { 0 };
    let start = from_offset.max(length.saturating_sub(LOG_TAIL_BYTES));
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_ok() {
        let _ = file.read_to_end(&mut bytes);
    }
    bytes
}

/// Returns a project's problems for its view: the check's and the timeout port problem,
/// problems before notes.
///
/// * `checked` - what the last check found.
/// * `start_port` - the timeout port problem of the last start, if any.
pub(super) fn view_problems(checked: &[Problem], start_port: Option<&Problem>) -> Vec<Problem> {
    let mut problems: Vec<Problem> = checked.to_vec();
    if let Some(problem) = start_port {
        problems.push(problem.clone());
    }
    problems.sort_by_key(|problem| problem.severity);
    problems
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, RwLock};
    use std::time::{Duration, Instant};

    use super::super::projects::ProjectEntry;
    use super::*;
    use crate::api::{Command, Snapshot};
    use crate::paths::Paths;
    use crate::ports::Port;
    use crate::project::{JsRuntime, ProcessCommand, Template};

    const VITE_PACKAGE: &str = r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"^7.0.0"}}"#;

    /// A loaded engine with one Vite project `site` whose folder looks fine.
    struct Setup {
        core: Core,
        root: PathBuf,
        folder: PathBuf,
        name: ProjectId,
    }

    impl Setup {
        /// Makes the data folder, the project folder and the engine.
        ///
        /// * `test` - the test's name, unique among the tests.
        fn new(test: &str) -> Setup {
            let root = std::env::temp_dir().join(format!(
                "pendevo-check-engine-{test}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let paths = Paths::at(&root.join("data"));
            paths.create_folders().unwrap();
            let folder = root.join("www").join("site");
            std::fs::create_dir_all(folder.join("node_modules")).unwrap();
            std::fs::write(folder.join("package.json"), VITE_PACKAGE).unwrap();
            let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
            let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
            let mut project = crate::project::tests::php_project("site", 41234, 41235);
            project.template = Template::Vite;
            project.folder = folder.clone();
            project.runtime = Runtime::Js(JsRuntime {
                engine: JsEngine::Node,
                version: "node-a1b2c3d4".to_owned(),
                app_port: Port(41234),
            });
            project.commands.processes = vec![ProcessCommand {
                name: "vite".to_owned(),
                command: "npm run dev".to_owned(),
                auto_restart: false,
            }];
            let name = project.name.clone();
            core.projects.push(ProjectEntry::new(project));
            Setup {
                core,
                root,
                folder,
                name,
            }
        }

        /// Returns the codes of the problems the project's view shows.
        fn codes(&self) -> Vec<&'static str> {
            let index = self.core.project_index(&self.name).unwrap();
            let entry = &self.core.projects[index];
            view_problems(&entry.problems, entry.start_port.as_ref())
                .iter()
                .map(|problem| problem.code.as_str())
                .collect()
        }

        /// Handles the engine's events until the project shows a problem code, for at most
        /// ten seconds.
        ///
        /// * `code` - the code awaited.
        fn wait_for(&mut self, code: &str) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                while let Ok(event) = self.core.events_in.try_recv() {
                    self.core.on_event(event);
                }
                if self.codes().contains(&code) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("{code} did not come; the project shows {:?}", self.codes());
        }
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            self.core.folder_watch.sync(&[]);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_removed_file_a_folder_renamed_away_and_a_deleted_folder_are_found() {
        let mut setup = Setup::new("watch");
        setup.core.handle(Command::CheckProject(setup.name.clone()));
        assert_eq!(setup.codes(), Vec::<&str>::new());

        // A watched file removed: the folder watch reports it.
        setup.core.sync_folder_watch();
        std::fs::remove_file(setup.folder.join("package.json")).unwrap();
        setup.wait_for("package_json_missing");

        // The folder renamed away: the watch cannot see it; window focus finds it.
        let moved = setup.folder.with_file_name("site-old");
        std::fs::rename(&setup.folder, &moved).unwrap();
        setup.core.handle(Command::WindowFocused);
        assert_eq!(setup.codes(), ["folder_missing"]);

        // Back with its package.json: the page opening checks it again.
        std::fs::rename(&moved, &setup.folder).unwrap();
        std::fs::write(setup.folder.join("package.json"), VITE_PACKAGE).unwrap();
        setup.core.handle(Command::CheckProject(setup.name.clone()));
        assert_eq!(setup.codes(), Vec::<&str>::new());

        // The folder deleted: the watch of the folder itself reports it.
        setup.core.sync_folder_watch();
        std::fs::remove_dir_all(&setup.folder).unwrap();
        setup.wait_for("folder_missing");
    }

    #[test]
    fn start_checks_before_the_start_sequence() {
        let mut setup = Setup::new("start");
        std::fs::remove_dir_all(setup.folder.join("node_modules")).unwrap();
        // The start goes on (it fails later on the missing Node.js build); the check ran.
        let name = setup.name.clone();
        setup.core.start_project(&name);
        assert_eq!(setup.codes(), ["node_modules_missing"]);
    }

    #[test]
    fn the_start_port_problem_comes_from_this_start_and_goes_with_a_stop() {
        let mut setup = Setup::new("start-port");
        let index = setup.core.project_index(&setup.name).unwrap();
        let log = setup.core.own_line_log(index).unwrap();
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        // An earlier run on another port: not this start's line.
        std::fs::write(&log, "  \u{279C}  Local:   http://localhost:3999/\n").unwrap();
        setup.core.mark_start_log(index);
        let mut text = std::fs::read_to_string(&log).unwrap();
        text.push_str(
            "\n> site@0.0.0 dev\n> vite\n\n  \x1b[32m\x1b[1mVITE\x1b[22m v7.0.0\x1b[39m  ready in 312 ms\n\n\
             \x20 \x1b[32m\u{279C}\x1b[39m  \x1b[1mLocal\x1b[22m:   \x1b[36mhttp://localhost:\x1b[1m5173\x1b[22m/\x1b[39m\n",
        );
        std::fs::write(&log, text).unwrap();
        setup.core.find_start_port(index);
        let problem = setup.core.projects[index].start_port.clone().unwrap();
        assert_eq!(
            problem.text,
            "The app listens on 5173; PenDevo gave it 41234 through PORT"
        );
        assert_eq!(problem.found, "\u{279C}  Local:   http://localhost:5173/");
        assert_eq!(
            problem.hint.as_deref(),
            Some("Pass the port: npm run dev -- --port 41234 --strictPort --host 127.0.0.1")
        );
        assert_eq!(setup.codes(), ["start_port"]);
        let view = setup.core.project_view(index);
        assert_eq!(view.problems, [problem]);

        // An app of no known framework is told to read PORT.
        std::fs::write(
            setup.folder.join("package.json"),
            r#"{"scripts":{"dev":"node server.js"},"dependencies":{"express":"^5.0.0"}}"#,
        )
        .unwrap();
        setup.core.find_start_port(index);
        assert_eq!(
            setup.core.projects[index]
                .start_port
                .as_ref()
                .and_then(|problem| problem.hint.as_deref()),
            Some("Make the app listen on process.env.PORT")
        );

        let name = setup.name.clone();
        setup.core.stop_project(&name, false);
        assert_eq!(setup.core.projects[index].start_port, None);
    }
}
