//! Database instances linked to projects (design updates AE, roadmap milestone 30): a project
//! starts the instances it starts with and waits until they run before its own processes;
//! Remove instance forgets an instance and unlinks it; the connection details the project page
//! shows. Nothing here knows an engine: a new engine only adds an `Engine` value.

use std::path::PathBuf;
use std::time::Duration;

use super::{Core, Event};
use crate::api::NoticeLevel;
use crate::power::Clock;
use crate::project::{self, ProjectId, Runtime};
#[cfg(doc)]
use crate::runtime::slow_start::DATABASE_START_LIMIT;
use crate::sync::lock;

/// The longest a project waits for its linked instances. Each instance start already ends
/// at its own time limit and reports why, which ends the wait: a database may take
/// [`DATABASE_START_LIMIT`] (20 minutes) while its server is alive (roadmap 36.10; Redis and
/// Meilisearch too since 36.11), and a first start makes the data folder before that (up to 5 minutes). This limit
/// is longer than all of them together, so it only ends a wait that would never end.
const WAIT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// One linked instance a start waits for.
#[derive(Debug)]
struct Awaited {
    name: String,
    /// A start of the instance was asked for or already under way, so an instance that is
    /// down now did not start.
    asked: bool,
}

/// What a project's start waits for before its processes start.
#[derive(Debug)]
pub(super) struct LinkWait {
    /// The linked instances that do not run yet, in the project's order.
    pending: Vec<Awaited>,
    /// When the wait began, on the engine's sleep-aware clock.
    since: Duration,
}

impl LinkWait {
    /// Returns the instance the wait names now: the first that does not run yet.
    pub fn current(&self) -> Option<&str> {
        self.pending.first().map(|awaited| awaited.name.as_str())
    }

    /// Returns the progress line of the project row: "Waiting for mysql-8.4…".
    pub fn progress_line(&self) -> String {
        format!("Waiting for {}…", self.current().unwrap_or_default())
    }
}

/// Where a linked instance stands, as a waiting project sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LinkCondition {
    Running,
    /// Starting, initializing or restarting.
    ComingUp,
    /// It stops; the wait starts it again once it has stopped.
    Stopping,
    /// Not running and not busy, with the reason its last start failed, if it did.
    Down(Option<String>),
    /// No instance has this name any more.
    Missing,
}

/// Turns a message into the part after "did not start: ", without its capital and full
/// stop: "Port 3308 is in use." becomes "port 3308 is in use". A first word in capitals
/// ("MySQL") is kept.
///
/// * `text` - the message.
fn as_clause(text: &str) -> String {
    let trimmed = text.trim().trim_end_matches('.');
    let first_word = trimmed.split_whitespace().next().unwrap_or_default();
    let mut characters = first_word.chars();
    let Some(first) = characters.next() else {
        return trimmed.to_owned();
    };
    let rest_is_lower = characters.all(|character| !character.is_uppercase());
    if first.is_uppercase() && rest_is_lower {
        let mut clause: String = first.to_lowercase().collect();
        clause.push_str(&trimmed[first.len_utf8()..]);
        return clause;
    }
    trimmed.to_owned()
}

/// Keeps the instance names that exist, each once, in the given order.
///
/// * `names` - the names asked for.
/// * `known` - every instance name.
fn known_names(names: &[String], known: &[String]) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for name in names {
        let name = name.trim();
        if known.iter().any(|instance| instance == name) && !list.iter().any(|kept| kept == name) {
            list.push(name.to_owned());
        }
    }
    list
}

/// Deletes a folder and everything in it; a folder that is not there counts as deleted. A
/// log file that a reader holds for a moment can make one try fail, so it tries again.
///
/// * `folder` - the folder.
///
/// Returns the error of the last try.
fn delete_folder(folder: &std::path::Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..5 {
        match std::fs::remove_dir_all(folder) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = Err(error),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    last
}

impl Core {
    /// Returns the names of every database instance.
    pub(super) fn instance_names(&self) -> Vec<String> {
        self.instances
            .iter()
            .map(|entry| entry.instance.name.clone())
            .collect()
    }

    /// Keeps the instance names of a Start with list that exist, each once.
    ///
    /// * `names` - the names asked for.
    pub(super) fn known_instances(&self, names: &[String]) -> Vec<String> {
        known_names(names, &self.instance_names())
    }

    /// Returns the projects whose Start with lists an instance.
    ///
    /// * `instance` - the instance name.
    pub(super) fn projects_linking(&self, instance: &str) -> Vec<ProjectId> {
        self.projects
            .iter()
            .filter(|entry| entry.project.start_with.iter().any(|name| name == instance))
            .map(|entry| entry.project.name.clone())
            .collect()
    }

    /// Returns where a linked instance stands.
    ///
    /// * `name` - the instance.
    fn link_condition(&self, name: &str) -> LinkCondition {
        let Some(index) = self.instance_index(name) else {
            return LinkCondition::Missing;
        };
        let entry = &self.instances[index];
        if entry.is_running() {
            return LinkCondition::Running;
        }
        match entry.busy() {
            Some("Stopping") => return LinkCondition::Stopping,
            Some(_) => return LinkCondition::ComingUp,
            None => {}
        }
        if entry.is_up() {
            return LinkCondition::ComingUp;
        }
        // A MongoDB instance whose MongoDB Shell downloads starts once it is in place.
        if self
            .waiting_for_install
            .iter()
            .any(|waiting| waiting == name)
        {
            return LinkCondition::ComingUp;
        }
        // Waiting for its turn in the start queue (roadmap 40.4).
        if self.instance_queued(name) {
            return LinkCondition::ComingUp;
        }
        LinkCondition::Down(entry.last_start_error.clone())
    }

    /// Tests: where a linked instance stands, in words ("running", "coming up", "stopping",
    /// "down", "missing").
    ///
    /// * `name` - the instance.
    #[cfg(test)]
    pub(super) fn link_condition_for_test(&self, name: &str) -> &'static str {
        match self.link_condition(name) {
            LinkCondition::Running => "running",
            LinkCondition::ComingUp => "coming up",
            LinkCondition::Stopping => "stopping",
            LinkCondition::Down(_) => "down",
            LinkCondition::Missing => "missing",
        }
    }

    /// Queues the starts of the instances a project starts with that do not run yet (the
    /// start queue, roadmap 40.4), and makes the project wait for them. An instance that is
    /// already starting or waiting in the queue is waited for, not started twice. A name with
    /// no instance is skipped with a warning in PenDevo's log.
    ///
    /// * `index` - the project, idle.
    ///
    /// Returns whether the project waits; `false` when its processes can start now.
    pub(super) fn wait_for_links(&mut self, index: usize) -> bool {
        let project = self.projects[index].project.name.clone();
        let links = self.projects[index].project.start_with.clone();
        let mut pending: Vec<Awaited> = Vec::new();
        let mut to_start: Vec<String> = Vec::new();
        for name in links {
            if pending.iter().any(|awaited| awaited.name == name) {
                continue;
            }
            match self.link_condition(&name) {
                LinkCondition::Missing => tracing::warn!(
                    "{project}: Start with names {name}, which is not a database instance any more; it is skipped"
                ),
                LinkCondition::Running => {}
                LinkCondition::ComingUp => pending.push(Awaited { name, asked: true }),
                LinkCondition::Stopping => pending.push(Awaited { name, asked: false }),
                LinkCondition::Down(_) => {
                    to_start.push(name.clone());
                    pending.push(Awaited { name, asked: true });
                }
            }
        }
        self.queue_instance_starts(to_start);
        if pending.is_empty() {
            return false;
        }
        let names: Vec<&str> = pending
            .iter()
            .map(|awaited| awaited.name.as_str())
            .collect();
        tracing::info!(
            "{project} waits for {} before its processes start",
            names.join(", ")
        );
        let first = names[0].to_owned();
        let wait = LinkWait {
            pending,
            since: self.clock.now(),
        };
        self.projects[index].begin_link_wait(wait);
        let next = match &self.projects[index].project.runtime {
            Runtime::Php(_) => "web server",
            Runtime::Js(_) => "app",
        };
        self.notify(
            NoticeLevel::Info,
            format!("{project} is waiting for {first} to start; its {next} starts next"),
        );
        self.advance_link_wait(index);
        true
    }

    /// Moves on every project that waits for linked instances. Called on every tick.
    pub(super) fn advance_link_waits(&mut self) {
        if self.closing.is_some() {
            return;
        }
        for index in 0..self.projects.len() {
            if self.projects[index].is_waiting_for_links() {
                self.advance_link_wait(index);
            }
        }
    }

    /// Looks at the instances one project waits for: once all run, its processes start; when
    /// one did not start, the project ends Crashed with a message naming it, and its
    /// processes are not started.
    ///
    /// * `index` - the waiting project.
    fn advance_link_wait(&mut self, index: usize) {
        let Some(wait) = self.projects[index].waiting.take() else {
            return;
        };
        let project = self.projects[index].project.name.clone();
        let mut pending = Vec::new();
        // The instance that did not start, its reason, and whether its own start already
        // showed that reason in a toast.
        let mut failure: Option<(String, String, bool)> = None;
        for mut awaited in wait.pending {
            if failure.is_some() {
                pending.push(awaited);
                continue;
            }
            let mut condition = self.link_condition(&awaited.name);
            if matches!(condition, LinkCondition::Down(_)) && !awaited.asked {
                // It was stopping when the wait began; it has stopped, so it starts in its
                // turn.
                self.queue_instance_starts(vec![awaited.name.clone()]);
                awaited.asked = true;
                condition = self.link_condition(&awaited.name);
            }
            match condition {
                LinkCondition::Running => {}
                LinkCondition::ComingUp => {
                    awaited.asked = true;
                    pending.push(awaited);
                }
                LinkCondition::Stopping => pending.push(awaited),
                LinkCondition::Down(Some(reason)) => {
                    failure = Some((awaited.name, reason, true));
                }
                LinkCondition::Down(None) => {
                    failure = Some((awaited.name, "it stopped".to_owned(), false));
                }
                LinkCondition::Missing => {
                    failure = Some((
                        awaited.name,
                        "it was removed from PenDevo".to_owned(),
                        false,
                    ));
                }
            }
        }
        if failure.is_none()
            && !pending.is_empty()
            && self.clock.now().saturating_sub(wait.since) >= WAIT_LIMIT
        {
            failure = Some((
                pending[0].name.clone(),
                format!(
                    "it was still starting after {} minutes",
                    WAIT_LIMIT.as_secs() / 60
                ),
                false,
            ));
        }
        if let Some((instance, reason, shown)) = failure {
            let message = format!("{instance} did not start: {}", as_clause(&reason));
            tracing::warn!("{project}: {message}; the project was not started");
            self.projects[index].fail_link_wait(&instance, message.clone());
            if !shown {
                self.notify(
                    NoticeLevel::Error,
                    format!("{project} was not started. {message}."),
                );
            }
            self.save_running();
            return;
        }
        if pending.is_empty() {
            self.projects[index].end_link_wait();
            tracing::info!("{project}: the instances it starts with run; its processes start");
            self.start_project_processes(&project);
            return;
        }
        self.projects[index].waiting = Some(LinkWait {
            pending,
            since: wait.since,
        });
        self.projects[index].refresh_wait_progress();
    }

    /// Ends every wait for linked instances, for the closing: nothing new starts then, and
    /// the instances that are starting are stopped with the others once they are up.
    pub(super) fn end_link_waits(&mut self) {
        for entry in &mut self.projects {
            if entry.is_waiting_for_links() {
                tracing::info!(
                    "Closing: {} stops waiting for the instances it starts with",
                    entry.project.name
                );
                entry.end_link_wait();
            }
        }
    }

    /// Changes the instances a project starts with. Saved at once; used at the next start,
    /// so a running project does not restart. Names with no instance are dropped.
    ///
    /// * `name` - the project.
    /// * `instances` - the instance names, in the order chosen.
    pub(super) fn set_project_start_with(&mut self, name: &ProjectId, instances: &[String]) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let list = self.known_instances(instances);
        let mut project = self.projects[index].project.clone();
        if project.start_with == list {
            return;
        }
        project.start_with = list;
        // A linked database keeps a parked project when its folder goes (roadmap 39).
        project.mark_changed_by_owner();
        if let Err(error) = project::save(self.paths.data(), &project) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.projects[index].project = project;
        self.dirty = true;
    }

    /// Removes an instance (2.9): stops it first when it runs, as Stop does, then deletes its
    /// config, logs and data folder. Its backups stay. Every project
    /// that starts with it is unlinked once it is gone. Refused while a backup, an import or
    /// an SQL change of the instance runs, and while it starts or stops.
    ///
    /// * `name` - the instance.
    pub(super) fn remove_instance(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        if self.refuses_while_database_task(name, "cannot be removed") {
            return;
        }
        if self.has_admin_job_on(name) {
            self.notify(
                NoticeLevel::Error,
                format!("{name} cannot be removed while a change of its users or databases runs. Try again when it is done."),
            );
            return;
        }
        let entry = &mut self.instances[index];
        if let Some(busy) = entry.busy() {
            let doing = busy.to_lowercase();
            self.notify(
                NoticeLevel::Warning,
                format!("{name} is {doing}. Remove it once that has ended."),
            );
            return;
        }
        let mysql = entry.sql_server();
        let redis = entry.redis_service();
        let running = entry.is_up();
        // Also keeps every start away while the files go.
        entry.set_busy("Stopping");
        let paths = self.paths.clone();
        let instance = entry.instance.clone();
        let events = self.events.clone();
        tracing::info!("Removing instance {name} and its data folder");
        std::thread::spawn(move || {
            if running {
                if let Some(mysql) = mysql {
                    lock(&mysql).stop();
                }
                if let Some(redis) = redis {
                    let _ = redis.stop();
                }
            }
            let folders: Vec<PathBuf> = vec![
                paths.instance_etc(&instance.name),
                paths.instance_logs(&instance.name),
                instance.data_folder(paths.data()),
            ];
            let _ = std::fs::remove_file(paths.run().join(format!("{}.pid", instance.name)));
            let mut problems = Vec::new();
            for folder in folders {
                if let Err(error) = delete_folder(&folder) {
                    problems.push(format!("{}: {error}", folder.display()));
                }
            }
            let result = if problems.is_empty() {
                Ok(())
            } else {
                Err(problems.join("; "))
            };
            let _ = events.send(Event::InstanceRemoved {
                name: instance.name,
                result,
            });
        });
    }

    /// Forgets a removed instance and unlinks it from every project that starts with it.
    ///
    /// * `name` - the instance.
    /// * `result` - the folders that could not be deleted.
    pub(super) fn on_instance_removed(&mut self, name: &str, result: Result<(), String>) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        self.instances.remove(index);
        self.save_instances();
        self.waiting_for_install.retain(|waiting| waiting != name);
        let logs = self.paths.instance_logs(name);
        self.tails.retain(|path, _| !path.starts_with(&logs));
        let mut unlinked = Vec::new();
        for position in 0..self.projects.len() {
            let entry = &self.projects[position];
            if !entry.project.start_with.iter().any(|linked| linked == name) {
                continue;
            }
            let mut project = entry.project.clone();
            project.start_with.retain(|linked| linked != name);
            match project::save(self.paths.data(), &project) {
                Ok(()) => {
                    unlinked.push(project.name.as_str().to_owned());
                    self.projects[position].project = project;
                }
                Err(error) => self.notify(NoticeLevel::Error, error.to_string()),
            }
        }
        self.rescan_installed();
        let mut text = format!("{name} deleted with its data folder. Its backups are kept.");
        if !unlinked.is_empty() {
            text.push_str(&format!(" Unlinked from {}.", unlinked.join(", ")));
        }
        match result {
            Ok(()) => self.notify(NoticeLevel::Success, text),
            Err(problems) => self.notify(
                NoticeLevel::Warning,
                format!("{text} Some of its files could not be deleted: {problems}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_read_as_a_clause() {
        assert_eq!(
            as_clause("Port 3308 is in use by another program."),
            "port 3308 is in use by another program"
        );
        assert_eq!(as_clause("MySQL did not answer."), "MySQL did not answer");
        assert_eq!(as_clause("it stopped"), "it stopped");
    }

    #[test]
    fn start_with_keeps_known_names_once() {
        let known = vec!["mysql-8.4".to_owned(), "redis-8".to_owned()];
        let asked = vec![
            "redis-8".to_owned(),
            "gone".to_owned(),
            " mysql-8.4 ".to_owned(),
            "redis-8".to_owned(),
        ];
        assert_eq!(known_names(&asked, &known), vec!["redis-8", "mysql-8.4"]);
    }
}

#[cfg(test)]
pub(super) mod engine_tests {
    use std::sync::{Arc, RwLock};
    use std::time::Instant;

    use super::*;
    use crate::api::{ProcessState, ProjectStatus, Snapshot, TaskKind};
    use crate::builds::resolve::fake_build;
    use crate::catalog::ComponentKind;
    use crate::databases::instance::{Engine, Instance, load_instances};
    use crate::paths::Paths;
    use crate::ports::Port;

    use super::super::instances::InstanceEntry;
    use super::super::projects::ProjectEntry;

    /// An engine on a fresh data folder with a fake Redis build.
    ///
    /// * `case` - names the folder of this test.
    ///
    /// Returns the engine and the fake build's id.
    pub(in crate::engine) fn engine(case: &str) -> (Core, String) {
        let root =
            std::env::temp_dir().join(format!("pendevo-links-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let build = fake_build(&paths.bin(), ComponentKind::Redis, "redis-8.10.2", "8.10.2");
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (core, _) = Core::load(paths, slot, Arc::new(|| {}));
        (core, build.manifest.id)
    }

    /// Ends a test: drops the engine and deletes its folder.
    pub(in crate::engine) fn finish(core: Core) {
        let root = core.paths.root().to_path_buf();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Adds a stopped Redis instance on the fake build.
    pub(in crate::engine) fn add_instance(core: &mut Core, build: &str, name: &str, port: u16) {
        let instance = Instance {
            pinned_build: None,
            name: name.to_owned(),
            engine: Engine::Redis,
            version: build.to_owned(),
            port: Port(port),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        let entry = InstanceEntry::new(instance, &core.paths, core.clock());
        core.instances.push(entry);
        core.save_instances();
    }

    /// Adds a saved project that starts with the given instances.
    pub(in crate::engine) fn add_project(
        core: &mut Core,
        name: &str,
        links: &[&str],
        port: u16,
    ) -> ProjectId {
        let mut project = crate::project::tests::php_project(name, port, port + 100);
        project.start_with = links.iter().map(|link| (*link).to_owned()).collect();
        project::save(core.paths.data(), &project).unwrap();
        let id = project.name.clone();
        core.projects.push(ProjectEntry::new(project));
        id
    }

    /// The worker of an instance start reports that the server runs.
    pub(in crate::engine) fn instance_runs(core: &mut Core, name: &str) {
        let index = core.instance_index(name).unwrap();
        core.instances[index].running_for_test = true;
        core.on_instance_done(name, Ok(()), None);
    }

    pub(in crate::engine) fn project_index(core: &Core, name: &ProjectId) -> usize {
        core.project_index(name).unwrap()
    }

    pub(in crate::engine) fn busy(core: &Core, instance: &str) -> Option<String> {
        let index = core.instance_index(instance).unwrap();
        core.instances[index].busy().map(str::to_owned)
    }

    #[test]
    fn a_project_waits_for_its_instance_then_starts_its_processes() {
        let (mut core, build) = engine("waits");
        add_instance(&mut core, &build, "redis-a", 16_379);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_080);

        core.start_project(&shop);
        let index = project_index(&core, &shop);
        assert!(core.projects[index].is_waiting_for_links());
        assert_eq!(busy(&core, "redis-a").as_deref(), Some("Starting"));
        let view = core.project_view(index);
        assert_eq!(view.status, ProjectStatus::Starting);
        assert_eq!(view.progress.as_deref(), Some("Waiting for redis-a…"));
        assert_eq!(view.waiting_for.as_deref(), Some("redis-a"));
        assert!(!view.processes.is_empty());
        for process in &view.processes {
            assert_eq!(
                process.state,
                ProcessState::Waiting {
                    on: "redis-a".to_owned()
                }
            );
        }

        // Still starting: the project keeps waiting.
        core.advance_link_waits();
        assert!(core.projects[index].is_waiting_for_links());

        instance_runs(&mut core, "redis-a");
        core.advance_link_waits();
        let entry = &core.projects[index];
        assert!(!entry.is_waiting_for_links());
        assert!(entry.failed_link.is_none());
        assert!(entry.waiting.is_none());
        finish(core);
    }

    #[test]
    fn a_running_instance_is_not_started_again() {
        let (mut core, build) = engine("running");
        add_instance(&mut core, &build, "redis-a", 16_380);
        let shop = add_project(&mut core, "shop", &["redis-a", "gone"], 18_081);
        let index = core.instance_index("redis-a").unwrap();
        core.instances[index].running_for_test = true;

        core.start_project(&shop);
        assert!(!core.projects[project_index(&core, &shop)].is_waiting_for_links());
        assert_eq!(
            busy(&core, "redis-a"),
            None,
            "the instance was started again"
        );
        finish(core);
    }

    #[test]
    fn an_instance_that_does_not_start_fails_the_project_start() {
        let (mut core, build) = engine("fails");
        add_instance(&mut core, &build, "redis-a", 16_381);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_082);

        core.start_project(&shop);
        core.on_instance_done(
            "redis-a",
            Err("Port 16381 is in use by another program.".to_owned()),
            None,
        );
        core.advance_link_waits();
        let index = project_index(&core, &shop);
        let view = core.project_view(index);
        assert_eq!(view.status, ProjectStatus::Crashed);
        assert_eq!(
            view.error.as_deref(),
            Some("redis-a did not start: port 16381 is in use by another program")
        );
        assert_eq!(view.failed_link.as_deref(), Some("redis-a"));
        assert!(view.waiting_for.is_none());
        assert!(
            core.projects[index].runner_if_up().is_none(),
            "the project's processes were started"
        );

        // A start whose instance has no build fails at once, naming it.
        let mut no_build = core.instances[0].instance.clone();
        no_build.name = "redis-b".to_owned();
        no_build.version = "redis-missing".to_owned();
        no_build.port = Port(16_382);
        let entry = InstanceEntry::new(no_build, &core.paths, core.clock());
        core.instances.push(entry);
        let blog = add_project(&mut core, "blog", &["redis-b"], 18_083);
        core.start_project(&blog);
        let index = project_index(&core, &blog);
        assert!(!core.projects[index].is_waiting_for_links());
        assert_eq!(core.projects[index].failed_link.as_deref(), Some("redis-b"));
        finish(core);
    }

    #[test]
    fn stop_during_the_wait_leaves_the_instance_starting() {
        let (mut core, build) = engine("stop");
        add_instance(&mut core, &build, "redis-a", 16_383);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_084);

        core.start_project(&shop);
        core.stop_project(&shop, false);
        let index = project_index(&core, &shop);
        assert!(!core.projects[index].is_waiting_for_links());
        assert_eq!(core.project_view(index).status, ProjectStatus::Stopped);
        assert_eq!(busy(&core, "redis-a").as_deref(), Some("Starting"));

        // The instance comes up later: the stopped project does not start.
        instance_runs(&mut core, "redis-a");
        core.advance_link_waits();
        assert_eq!(core.project_view(index).status, ProjectStatus::Stopped);
        finish(core);
    }

    #[test]
    fn two_projects_share_one_instance() {
        let (mut core, build) = engine("shared");
        add_instance(&mut core, &build, "redis-a", 16_384);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_085);
        let blog = add_project(&mut core, "blog", &["redis-a"], 18_086);

        core.start_project(&shop);
        core.start_project(&blog);
        let shop_index = project_index(&core, &shop);
        let blog_index = project_index(&core, &blog);
        assert!(core.projects[shop_index].is_waiting_for_links());
        assert!(core.projects[blog_index].is_waiting_for_links());

        instance_runs(&mut core, "redis-a");
        core.advance_link_waits();
        assert!(!core.projects[shop_index].is_waiting_for_links());
        assert!(!core.projects[blog_index].is_waiting_for_links());
        assert!(core.projects[shop_index].failed_link.is_none());
        assert!(core.projects[blog_index].failed_link.is_none());

        // Stopping one project never stops the instance the other uses.
        core.stop_project(&shop, false);
        assert_eq!(busy(&core, "redis-a"), None);
        assert!(core.instances[0].is_running());
        finish(core);
    }

    #[test]
    fn closing_during_the_wait_starts_nothing_more() {
        let (mut core, build) = engine("closing");
        add_instance(&mut core, &build, "redis-a", 16_385);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_087);

        core.start_project(&shop);
        core.stop_all_for_exit();
        let index = project_index(&core, &shop);
        assert!(!core.projects[index].is_waiting_for_links());
        instance_runs(&mut core, "redis-a");
        core.advance_link_waits();
        assert!(core.projects[index].runner_if_up().is_none());
        assert!(!core.projects[index].is_up());
        finish(core);
    }

    /// Waits for the worker of Remove instance and applies its report.
    fn finish_removal(core: &mut Core) {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Ok(event) = core.events_in.recv_timeout(Duration::from_millis(100))
                && matches!(event, Event::InstanceRemoved { .. })
            {
                core.on_event(event);
                return;
            }
        }
        panic!("Remove instance never ended");
    }

    /// Makes the data, config and log folders of an instance, each with a file.
    fn instance_folders(core: &Core, name: &str) -> [PathBuf; 3] {
        let index = core.instance_index(name).unwrap();
        let data = core.instances[index]
            .instance
            .data_folder(core.paths.data());
        let folders = [
            data,
            core.paths.instance_etc(name),
            core.paths.instance_logs(name),
        ];
        for folder in &folders {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("file.txt"), "x").unwrap();
        }
        folders
    }

    #[test]
    fn remove_instance_unlinks_it_and_deletes_its_folders() {
        let (mut core, build) = engine("remove");
        add_instance(&mut core, &build, "redis-a", 16_386);
        add_instance(&mut core, &build, "redis-b", 16_387);
        let shop = add_project(&mut core, "shop", &["redis-a", "redis-b"], 18_088);
        let blog = add_project(&mut core, "blog", &["redis-a"], 18_089);
        let [data, etc, logs] = instance_folders(&core, "redis-a");
        let index = core.instance_index("redis-a").unwrap();
        let view = core.instance_view(index);
        assert_eq!(view.linked_by, vec![shop.clone(), blog.clone()]);
        assert_eq!(view.connection.host, "127.0.0.1");
        assert_eq!(view.connection.port, Port(16_386));
        assert_eq!(view.connection.user, None);
        assert!(!view.connection.has_password());

        core.remove_instance("redis-a");
        finish_removal(&mut core);
        assert!(core.instance_index("redis-a").is_none());
        let saved = load_instances(core.paths.data()).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "redis-b");
        assert!(!data.exists(), "the data folder was kept");
        assert!(!etc.exists());
        assert!(!logs.exists());
        let (projects, _) = project::load_all(core.paths.data());
        for project in projects {
            let expected: Vec<String> = if project.name == shop {
                vec!["redis-b".to_owned()]
            } else {
                Vec::new()
            };
            assert_eq!(project.start_with, expected, "{}", project.name);
        }
        let index = project_index(&core, &blog);
        assert!(core.projects[index].project.start_with.is_empty());
        finish(core);
    }

    #[test]
    fn remove_instance_keeps_the_backups() {
        let (mut core, build) = engine("remove-data");
        add_instance(&mut core, &build, "redis-a", 16_388);
        let [data, _, _] = instance_folders(&core, "redis-a");
        let backups = core.paths.data().join("backups").join("redis-a");
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::write(backups.join("shop.sql.gz"), "x").unwrap();
        core.remove_instance("redis-a");
        finish_removal(&mut core);
        assert!(core.instances.is_empty());
        assert!(!data.exists());
        assert!(
            backups.join("shop.sql.gz").is_file(),
            "the backups were deleted"
        );
        finish(core);
    }

    #[test]
    fn remove_instance_is_refused_while_a_backup_runs() {
        let (mut core, build) = engine("remove-refused");
        add_instance(&mut core, &build, "redis-a", 16_389);
        core.add_task(
            TaskKind::Backup {
                instance: "redis-a".to_owned(),
                database: "shop".to_owned(),
            },
            "Dumping",
        );
        core.remove_instance("redis-a");
        assert!(core.instance_index("redis-a").is_some());
        assert_eq!(busy(&core, "redis-a"), None);
        let last = core.notices.last().unwrap();
        assert!(
            last.text
                .contains("cannot be removed while the backup of shop runs")
        );
        finish(core);
    }

    #[test]
    fn start_with_is_saved_with_known_instances_only() {
        let (mut core, build) = engine("set");
        add_instance(&mut core, &build, "redis-a", 16_390);
        let shop = add_project(&mut core, "shop", &[], 18_090);
        core.set_project_start_with(&shop, &["redis-a".to_owned(), "gone".to_owned()]);
        let (projects, _) = project::load_all(core.paths.data());
        assert_eq!(projects[0].start_with, vec!["redis-a".to_owned()]);
        finish(core);
    }

    /// Adds a fake Nginx build, so the Web proxy counts as installed.
    pub(in crate::engine) fn install_proxy(core: &Core) {
        fake_build(
            &core.paths.bin(),
            ComponentKind::Nginx,
            "nginx-1.30.8",
            "1.30.8",
        );
    }

    /// Starting a project starts the Web proxy when it is installed but stopped (design
    /// updates AR), from Start and from Start when PenDevo opens alike.
    #[test]
    fn a_project_start_starts_the_installed_proxy() {
        let (mut core, build) = engine("proxy-starts");
        install_proxy(&core);
        add_instance(&mut core, &build, "redis-a", 16_383);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_083);
        assert!(!core.proxy.is_up());

        core.start_project(&shop);
        assert!(
            core.proxy.is_busy(),
            "the proxy did not start with the project"
        );
        assert!(core.projects[project_index(&core, &shop)].is_waiting_for_links());
        finish(core);

        let (mut core, build) = engine("proxy-starts-on-open");
        install_proxy(&core);
        add_instance(&mut core, &build, "redis-a", 16_384);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_084);
        let index = project_index(&core, &shop);
        core.projects[index].project.behaviour.start_on_open = true;
        core.settings.proxy.start_on_open = false;
        core.start_on_open();
        assert!(
            core.proxy.is_busy(),
            "Start when PenDevo opens left the proxy stopped"
        );
        finish(core);
    }

    /// Without the Web proxy a project starts on its own port as before, and nothing says the
    /// proxy is missing.
    #[test]
    fn without_the_proxy_a_project_starts_alone() {
        let (mut core, build) = engine("no-proxy");
        add_instance(&mut core, &build, "redis-a", 16_385);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_085);
        let notices = core.notices.len();

        core.start_project(&shop);
        assert!(!core.proxy.is_busy());
        assert!(core.projects[project_index(&core, &shop)].is_waiting_for_links());
        let about_the_proxy = core.notices[notices..]
            .iter()
            .any(|notice| notice.text.contains("Web proxy") || notice.text.contains("Nginx"));
        assert!(!about_the_proxy, "{:?}", core.notices);
        finish(core);
    }

    /// A proxy that does not start shows the usual toast; the project goes on starting.
    #[test]
    fn a_proxy_that_fails_does_not_fail_the_project() {
        let (mut core, build) = engine("proxy-fails");
        install_proxy(&core);
        add_instance(&mut core, &build, "redis-a", 16_386);
        let shop = add_project(&mut core, "shop", &["redis-a"], 18_086);

        core.start_project(&shop);
        core.on_proxy_done(Err("Port 80 is in use by another program.".to_owned()));
        let notice = core.notices.last().unwrap();
        assert_eq!(notice.level, crate::api::NoticeLevel::Error);
        assert_eq!(
            notice.text,
            "The Web proxy did not start. Port 80 is in use by another program."
        );
        let index = project_index(&core, &shop);
        assert!(core.projects[index].is_waiting_for_links());
        assert!(core.project_view(index).error.is_none());

        // The next project start tries the proxy again.
        core.stop_project(&shop, false);
        core.start_project(&shop);
        assert!(core.proxy.is_busy(), "the proxy was not tried again");
        finish(core);
    }
}
