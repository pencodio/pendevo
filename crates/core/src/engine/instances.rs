//! Database instances in the engine (spec: "Database instances"): start, stop and restart
//! MySQL, PostgreSQL, MongoDB, Meilisearch and Redis on worker threads, add instances, and the
//! views the Databases screens draw.

use std::sync::{Arc, Mutex};

use super::{Core, Event, folder_size, now_ms};
use crate::api::{
    BackupInfo, DatabaseInfo, IndexInfo, InstanceStatus, InstanceView, LogFile, NoticeAction,
    NoticeLevel, OpenTarget, PasswordChange, ProcessState, START_LINE_AFTER_MS, SearchKeyState,
};
use crate::builds::resolve::{PinnedBuild, describe_pin, is_build_id, resolve, version_of_pin};
use crate::catalog::ComponentKind;
use crate::catalog::install::is_installed;
use crate::databases::config::{InstanceConfig, validate_redis_password};
use crate::databases::instance::{
    Engine, Instance, new_instance_port, save_instances, validate_instance_name, version_line,
};
use crate::databases::secret::{Secret, generate_password};
use crate::paths::Paths;
use crate::ports::{Port, is_free};
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{Service, ServiceStatus};
use crate::runtime::RunError;
use crate::runtime::meilisearch::{MeilisearchServer, list_indexes};
use crate::runtime::mongodb::{MongodbServer, installed_client};
use crate::runtime::mysql::{DatabaseSize, MysqlServer, error_log};
use crate::runtime::postgres::PostgresServer;
use crate::runtime::redis::start_redis;
use crate::runtime::shared::{redis_log, redis_override_path, redis_override_text, redis_spec};
use crate::runtime::slow_start::StartControl;
use crate::services::create_if_missing;
use crate::services::meilisearch::{
    meilisearch_log, meilisearch_override_path, meilisearch_override_text,
};
use crate::services::mongodb::{mongod_log, mongod_override_path, mongod_override_text};
use crate::services::mysql::{my_override_path, my_override_text};
use crate::services::postgres::{postgres_log, postgres_override_path, postgres_override_text};
use crate::sync::lock;

use super::projects::process_state;

/// The server of a MySQL, MariaDB, PostgreSQL, MongoDB or Meilisearch instance. Each is
/// started and stopped on a worker that holds its lock; the first four stop gracefully,
/// Meilisearch keeps its data through a kill.
pub(super) enum SqlServer {
    Mysql(MysqlServer),
    Postgres(PostgresServer),
    Mongodb(MongodbServer),
    Meilisearch(MeilisearchServer),
}

impl SqlServer {
    /// Returns the server's status, or `None` before its first start.
    fn status(&self) -> Option<ServiceStatus> {
        match self {
            SqlServer::Mysql(server) => server.status(),
            SqlServer::Postgres(server) => server.status(),
            SqlServer::Mongodb(server) => server.status(),
            SqlServer::Meilisearch(server) => server.status(),
        }
    }

    /// Starts the server; see [`MysqlServer::start_reporting`],
    /// [`PostgresServer::start_reporting`] and [`MongodbServer::start_reporting`].
    ///
    /// * `instance` - the instance; `initialized` changes after the first start.
    /// * `data_folder_made` - called once a first start has made the data folder.
    ///
    /// Returns the status once it is ready, or why it did not start.
    fn start(
        &mut self,
        instance: &mut Instance,
        data_folder_made: &dyn Fn(),
    ) -> Result<ServiceStatus, RunError> {
        match self {
            SqlServer::Mysql(server) => server.start_reporting(instance, data_folder_made),
            SqlServer::Postgres(server) => server.start_reporting(instance, data_folder_made),
            SqlServer::Mongodb(server) => server.start_reporting(instance, data_folder_made),
            SqlServer::Meilisearch(server) => server.start_reporting(instance, data_folder_made),
        }
    }

    /// Takes over a running server left from the last session.
    ///
    /// * `instance` - the instance.
    /// * `pid` - the running server process.
    ///
    /// Returns the status, or why it could not be taken over.
    fn adopt(&mut self, instance: &Instance, pid: u32) -> Result<ServiceStatus, RunError> {
        match self {
            SqlServer::Mysql(server) => server.adopt(instance, pid),
            SqlServer::Postgres(server) => server.adopt(instance, pid),
            SqlServer::Mongodb(server) => server.adopt(instance, pid),
            SqlServer::Meilisearch(server) => server.adopt(instance, pid),
        }
    }

    /// Returns what lets Stop reach a start of the server from another thread.
    fn start_control(&self) -> Arc<StartControl> {
        match self {
            SqlServer::Mysql(server) => server.start_control(),
            SqlServer::Postgres(server) => server.start_control(),
            SqlServer::Mongodb(server) => server.start_control(),
            SqlServer::Meilisearch(server) => server.start_control(),
        }
    }

    /// Stops the server gracefully.
    ///
    /// Returns the status after the stop, or `None` when it never ran.
    pub(super) fn stop(&self) -> Option<ServiceStatus> {
        match self {
            SqlServer::Mysql(server) => server.stop(),
            SqlServer::Postgres(server) => server.stop(),
            SqlServer::Mongodb(server) => server.stop(),
            SqlServer::Meilisearch(server) => server.stop(),
        }
    }
}

/// One instance and its server.
pub(super) struct InstanceEntry {
    pub instance: Instance,
    /// MySQL, MariaDB, PostgreSQL, MongoDB and Meilisearch: the server, locked while a start
    /// or stop runs.
    mysql: Option<Arc<Mutex<SqlServer>>>,
    /// Redis: the service, built at the first start.
    redis: Option<Arc<Service>>,
    /// What a worker does now, for the spinner.
    busy: Option<String>,
    started_ms: Option<u64>,
    /// The data folder size, read when the instance stops or starts.
    disk_bytes: Option<u64>,
    /// The databases, read from the running server after each change.
    pub databases: Vec<DatabaseSize>,
    /// `databases` was read from the server since it last started (roadmap 37.2).
    pub databases_read: bool,
    /// Meilisearch: the indexes and their document counts, read from the running server.
    pub indexes: Vec<IndexInfo>,
    /// Meilisearch: what the last read found about the default search key, for the Copy key
    /// menu; never the key itself.
    pub search_key: Option<SearchKeyState>,
    /// Databases whose create job runs or waits.
    pub creating: Vec<String>,
    /// Databases whose drop runs, with the id of the backup task that drops them.
    pub dropping: Vec<(String, u64)>,
    /// The backups in `<data>\backups\<instance>`, newest first, once read.
    pub backups: Vec<BackupInfo>,
    /// The backup folder has been read at least once. It is read when the instance's page
    /// asks, not at start, so a sleeping disk does not slow PenDevo's start.
    pub backups_read: bool,
    /// A worker reads the backup folder now.
    pub backups_reading: bool,
    /// Another read was asked while one ran: it runs once that one ends, so a new or deleted
    /// file is never missed.
    pub backups_read_again: bool,
    /// Why the last start did not work, for a project that waited for it; cleared at each
    /// start.
    pub last_start_error: Option<String>,
    /// Lets Stop reach a start on its worker (every engine; Redis since roadmap 36.11).
    start_control: Arc<StartControl>,
    /// Stop was pressed while a worker started the server: the start's worker and the stop's
    /// worker each report their end, and the instance shows Stopping until both have.
    /// Counts the ends still to come.
    stop_during_start: u8,
    /// Tests: the server counts as running without a process.
    #[cfg(test)]
    pub running_for_test: bool,
}

impl InstanceEntry {
    /// Records the size of the instance's data folder.
    ///
    /// * `bytes` - the size in bytes.
    pub(super) fn set_disk_bytes(&mut self, bytes: u64) {
        self.disk_bytes = Some(bytes);
    }

    /// Creates the entry of a stopped instance.
    ///
    /// * `instance` - the saved instance.
    /// * `paths` - the app folders.
    /// * `clock` - the clock for start timeouts.
    pub fn new(instance: Instance, paths: &Paths, clock: Arc<dyn Clock>) -> InstanceEntry {
        let server = match instance.engine {
            Engine::Mysql | Engine::Mariadb => {
                Some(SqlServer::Mysql(MysqlServer::new(paths, clock)))
            }
            Engine::Postgresql => Some(SqlServer::Postgres(PostgresServer::new(paths, clock))),
            Engine::Mongodb => Some(SqlServer::Mongodb(MongodbServer::new(paths, clock))),
            Engine::Meilisearch => {
                Some(SqlServer::Meilisearch(MeilisearchServer::new(paths, clock)))
            }
            Engine::Redis => None,
        };
        // Redis has no server object; its starts share this control.
        let start_control = server
            .as_ref()
            .map_or_else(StartControl::new, SqlServer::start_control);
        let mysql = server.map(|server| Arc::new(Mutex::new(server)));
        // Counted on a worker thread after PenDevo opens (Core::count_folder_sizes).
        let disk_bytes = None;
        InstanceEntry {
            instance,
            mysql,
            redis: None,
            busy: None,
            started_ms: None,
            disk_bytes,
            databases: Vec::new(),
            indexes: Vec::new(),
            search_key: None,
            databases_read: false,
            creating: Vec::new(),
            dropping: Vec::new(),
            backups: Vec::new(),
            backups_read: false,
            backups_reading: false,
            backups_read_again: false,
            last_start_error: None,
            start_control,
            stop_during_start: 0,
            #[cfg(test)]
            running_for_test: false,
        }
    }

    /// Returns the server's status, or `None` before its first start or while a worker
    /// holds the MySQL lock.
    fn status(&self) -> Option<ServiceStatus> {
        if let Some(mysql) = &self.mysql {
            return match mysql.try_lock() {
                Ok(server) => server.status(),
                Err(_) => None,
            };
        }
        self.redis.as_ref().map(|service| service.status())
    }

    /// A short text that changes when the instance's state changes.
    pub fn signature(&self) -> String {
        match self.status() {
            Some(status) => format!(
                "{:?}{}{:?}{:?}",
                status.state.kind(),
                status.generation,
                status.pid,
                self.busy
            ),
            None => format!("-{:?}", self.busy),
        }
    }

    /// Returns the Redis service, once built.
    pub fn redis_service(&self) -> Option<Arc<Service>> {
        self.redis.clone()
    }

    /// Returns the server of a MySQL, MariaDB, PostgreSQL, MongoDB or Meilisearch instance.
    pub fn sql_server(&self) -> Option<Arc<Mutex<SqlServer>>> {
        self.mysql.clone()
    }

    /// Returns what a worker does with the instance now ("Initializing", "Starting"...).
    pub fn busy(&self) -> Option<&str> {
        self.busy.as_deref()
    }

    /// Marks the instance as busy with a worker ("Stopping").
    ///
    /// * `what` - what the worker does.
    pub fn set_busy(&mut self, what: &str) {
        self.busy = Some(what.to_owned());
    }

    /// Marks the instance as no longer busy with a worker.
    pub fn end_busy(&mut self) {
        self.busy = None;
    }

    /// Marks the instance as busy with a start ("Starting", "Initializing", "Restarting"):
    /// the time spent counts from now, and an earlier Stop no longer applies.
    ///
    /// * `what` - what the worker does.
    fn begin_start(&mut self, what: &str) {
        self.busy = Some(what.to_owned());
        self.started_ms = Some(now_ms());
        self.start_control.reset();
    }

    /// Records now as the time the server (re)started, for its uptime.
    pub fn mark_started(&mut self) {
        self.started_ms = Some(now_ms());
    }

    /// Returns whether the server is running and no start or stop is under way, so it can
    /// take SQL.
    pub fn is_running(&self) -> bool {
        if self.busy.is_some() {
            return false;
        }
        #[cfg(test)]
        if self.running_for_test {
            return true;
        }
        match self.status() {
            Some(status) => status.state.kind() == StateKind::Running,
            None => false,
        }
    }

    /// Returns whether the server is starting or running.
    pub fn is_up(&self) -> bool {
        #[cfg(test)]
        if self.running_for_test {
            return true;
        }
        match self.status() {
            Some(status) => process_state(&status.state).is_up(),
            None => self.busy.is_some(),
        }
    }
}

impl Core {
    /// Finds an instance.
    ///
    /// * `name` - its name.
    pub(super) fn instance_index(&self, name: &str) -> Option<usize> {
        self.instances
            .iter()
            .position(|entry| entry.instance.name == name)
    }

    /// Starts an instance on a worker thread.
    ///
    /// * `name` - the instance.
    pub(super) fn start_instance(&mut self, name: &str) {
        // A start takes it out of the start queue (roadmap milestone 40).
        self.dequeue_instance(name);
        if self.refuses_start_while_closing(name) {
            return;
        }
        let Some(index) = self.instance_index(name) else {
            return;
        };
        if self.instances[index].busy.is_some() {
            return;
        }
        if let Some(message) = self.missing_instance_build(&self.instances[index].instance) {
            self.instances[index].last_start_error = Some(message.clone());
            self.notify(NoticeLevel::Error, message);
            return;
        }
        if let Some(message) = self.missing_mongosh(&self.instances[index].instance) {
            self.instances[index].last_start_error = Some(message.clone());
            self.notify(NoticeLevel::Error, message);
            return;
        }
        let entry = &self.instances[index];
        if entry.instance.engine == Engine::Meilisearch
            && !entry.is_running()
            && let Err(message) = self.prepare_master_key(index)
        {
            self.instances[index].last_start_error = Some(message.clone());
            self.notify(NoticeLevel::Error, message);
            return;
        }
        self.instances[index].last_start_error = None;
        let events = self.events.clone();
        let paths = self.paths.clone();
        let entry = &mut self.instances[index];
        let mut instance = entry.instance.clone();
        let id = name.to_owned();
        if let Some(mysql) = entry.mysql.clone() {
            entry.begin_start(if instance.initialized {
                "Starting"
            } else {
                "Initializing"
            });
            std::thread::spawn(move || {
                let made_events = events.clone();
                let made_name = id.clone();
                let data_folder_made = move || {
                    let _ = made_events.send(Event::InstanceInitialized {
                        name: made_name.clone(),
                    });
                };
                let result = lock(&mysql).start(&mut instance, &data_folder_made);
                let _ = events.send(Event::InstanceDone {
                    name: id,
                    result: start_result(result),
                    updated: Some(Box::new(instance)),
                });
            });
            return;
        }
        let service = match &entry.redis {
            Some(service) => Arc::clone(service),
            None => match redis_spec(&paths, &instance) {
                Ok(spec) => {
                    let service = Service::new(spec, Arc::clone(&self.clock) as Arc<dyn Clock>);
                    self.instances[index].redis = Some(Arc::clone(&service));
                    service
                }
                Err(error) => {
                    let message = error.to_string();
                    self.instances[index].last_start_error = Some(message.clone());
                    self.notify(
                        NoticeLevel::Error,
                        format!("{name} did not start. {message}"),
                    );
                    return;
                }
            },
        };
        let entry = &mut self.instances[index];
        entry.begin_start("Starting");
        let control = Arc::clone(&entry.start_control);
        let clock = self.clock();
        std::thread::spawn(move || {
            let result = start_redis(&paths, &instance, &service, &control, &*clock, false);
            let _ = events.send(Event::InstanceDone {
                name: id,
                result: start_result(result),
                updated: None,
            });
        });
    }

    /// Gets a Meilisearch instance's master key ready before a start. An instance saved before
    /// the key was on by default gets it turned on, once, with a toast whose Copy .env button
    /// copies its new lines (design updates BG.2); a key the owner turned off later stays off.
    /// A switch that is on without a key (a new instance) gets one made. What changed is
    /// saved.
    ///
    /// * `index` - the instance's place in the list.
    ///
    /// Returns a message for the user when no key could be made.
    pub(super) fn prepare_master_key(&mut self, index: usize) -> Result<(), String> {
        let config = &mut self.instances[index].instance.config;
        let was_done = config.master_key_update_done;
        let turned_on = config.turn_master_key_on_once();
        let mut result = Ok(());
        let mut made_key = false;
        if config.master_key && config.master_key_secret.is_none() {
            match new_master_key() {
                Ok(secret) => {
                    config.master_key_secret = Some(secret);
                    made_key = true;
                }
                Err(message) => result = Err(message),
            }
        }
        if !was_done || made_key {
            self.save_instances();
        }
        if turned_on {
            let instance = &self.instances[index].instance;
            // Named as the Databases list shows it: "Meilisearch 1.59" (design 2.1cu).
            let version = version_of_pin(
                &self.paths.bin(),
                instance.engine.component(),
                &instance.version,
            );
            let label = format!(
                "{} {}",
                instance.engine.display_name(),
                version_line(instance.engine, &version)
            );
            let name = instance.name.clone();
            self.notify_with_action(
                NoticeLevel::Warning,
                format!("{label} now needs a key. Copy .env again for the projects that use it."),
                Some(NoticeAction::CopyMeilisearchEnv(name)),
            );
        }
        result
    }

    /// Starts an instance because the user asked for it (Start, Add instance). A MongoDB
    /// instance needs MongoDB Shell (`mongosh`): when it is not installed, its newest release
    /// is downloaded first (the click is the user action) and the instance starts once it is
    /// in place. Every other start ([`Core::start_instance`]) downloads nothing.
    ///
    /// * `name` - the instance.
    pub(super) fn start_instance_by_user(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let instance = &self.instances[index].instance;
        let needs_shell = instance.engine == Engine::Mongodb
            && self.missing_instance_build(instance).is_none()
            && self.missing_mongosh(instance).is_some();
        if needs_shell {
            self.install_mongosh_for(name);
            return;
        }
        self.start_instance(name);
    }

    /// Returns why a MongoDB instance cannot start because MongoDB Shell is not installed;
    /// `None` for other engines and when it is there.
    ///
    /// * `instance` - the instance.
    pub(super) fn missing_mongosh(&self, instance: &Instance) -> Option<String> {
        if instance.engine != Engine::Mongodb
            || installed_client(&self.paths, ComponentKind::Mongosh).is_some()
        {
            return None;
        }
        Some(format!(
            "{} cannot start: MongoDB Shell (mongosh) is not installed, and PenDevo needs it to start and stop MongoDB. Click Start on {} to download it (about 63 MB).",
            instance.name, instance.name
        ))
    }

    /// Downloads the newest MongoDB Shell for a MongoDB instance and makes the instance wait
    /// for it: it starts once the install is done (see `start_waiting_instances`).
    ///
    /// * `name` - the instance.
    pub(super) fn install_mongosh_for(&mut self, name: &str) {
        let release = self
            .catalog
            .releases(ComponentKind::Mongosh)
            .into_iter()
            .next()
            .cloned();
        let Some(release) = release else {
            let message = format!(
                "{name} cannot start: MongoDB Shell (mongosh) is not installed and not in the catalog. Check for new versions in Components, then start {name} again."
            );
            if let Some(index) = self.instance_index(name) {
                self.instances[index].last_start_error = Some(message.clone());
            }
            self.notify(NoticeLevel::Error, message);
            return;
        };
        if let Some(index) = self.instance_index(name) {
            self.instances[index].last_start_error = None;
        }
        if !self
            .waiting_for_install
            .iter()
            .any(|waiting| waiting == name)
        {
            self.waiting_for_install.push(name.to_owned());
        }
        let installing = self.tasks.iter().any(|entry| {
            entry.task.state == crate::api::TaskState::Running
                && matches!(
                    &entry.task.kind,
                    crate::api::TaskKind::Install {
                        kind: ComponentKind::Mongosh,
                        ..
                    }
                )
        });
        if !installing {
            tracing::info!(
                "{name} needs MongoDB Shell; downloading MongoDB Shell {}",
                release.version
            );
            self.install_build(ComponentKind::Mongosh, &release.version, release.arch, None);
        }
    }

    /// Returns why an instance cannot start because its build is not in `bin`, in words that
    /// name the version and say how to fix it; `None` when the build is there.
    ///
    /// * `instance` - the instance.
    pub(super) fn missing_instance_build(&self, instance: &Instance) -> Option<String> {
        let kind = instance.engine.component();
        let found = resolve(&self.paths.bin(), kind, &instance.version);
        if found.is_some_and(|build| build.main_file_exists()) {
            return None;
        }
        let engine = instance.engine.display_name();
        let name = &instance.name;
        let version = match &instance.pinned_build {
            Some(pinned) if !pinned.version.is_empty() => Some(pinned.clone()),
            _ if !is_build_id(kind, &instance.version) => Some(PinnedBuild {
                version: instance.version.clone(),
                folder: String::new(),
            }),
            _ => None,
        };
        Some(match version {
            Some(pinned) => {
                let folder = if pinned.folder.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", pinned.folder)
                };
                format!(
                    "{name} cannot start: its {engine} {} build{folder} is not in the bin folder. Install {engine} {} in Components, or choose another {engine} {} build in Config.",
                    pinned.version,
                    pinned.version,
                    version_line(instance.engine, &pinned.version)
                )
            }
            None => format!(
                "{name} cannot start: its {engine} build is not in the bin folder. Install {engine} in Components, then choose the build in Config."
            ),
        })
    }

    /// Returns the version of the build an instance runs: from the build when it is there,
    /// else what was remembered of it.
    ///
    /// * `instance` - the instance.
    fn instance_version(&self, instance: &Instance) -> Option<String> {
        let kind = instance.engine.component();
        if let Some(build) = resolve(&self.paths.bin(), kind, &instance.version) {
            return Some(build.manifest.version);
        }
        if let Some(pinned) = &instance.pinned_build
            && !pinned.version.is_empty()
        {
            return Some(pinned.version.clone());
        }
        if is_build_id(kind, &instance.version) {
            None
        } else {
            Some(instance.version.clone())
        }
    }

    /// Changes the build a stopped instance runs to another build of the same version line
    /// (dialog 2.8).
    ///
    /// * `index` - the instance's place in the list.
    /// * `pin` - the new build's id.
    ///
    /// Returns whether the build changed, or a message for the user.
    fn change_instance_build(&mut self, index: usize, pin: &str) -> Result<bool, String> {
        let instance = self.instances[index].instance.clone();
        if instance.version == pin {
            return Ok(false);
        }
        let name = &instance.name;
        if self.instances[index].is_up() {
            return Err(format!("Stop {name} before changing its build."));
        }
        let kind = instance.engine.component();
        let bin = self.paths.bin();
        let Some(build) = resolve(&bin, kind, pin).filter(|build| build.main_file_exists()) else {
            return Err("That build is not in the bin folder any more. Rescan in Components and choose again.".to_owned());
        };
        let engine = instance.engine;
        if let Some(current) = self.instance_version(&instance) {
            let line = version_line(engine, &current);
            let new_line = version_line(engine, &build.manifest.version);
            if line != new_line {
                return Err(format!(
                    "{name} holds {} {line} data, which {} {new_line} cannot open. Choose a {line} build, or add a new instance for {new_line}.",
                    engine.display_name(),
                    engine.display_name()
                ));
            }
        }
        let entry = &mut self.instances[index];
        entry.instance.version = build.manifest.id.clone();
        entry.instance.pinned_build = describe_pin(&bin, kind, &build.manifest.id);
        // A Redis service holds the old program; it is built again at the next start.
        entry.redis = None;
        Ok(true)
    }

    /// Returns whether an instance is a MySQL, MariaDB, PostgreSQL or MongoDB instance, which
    /// stops gracefully.
    ///
    /// * `name` - the instance.
    pub(super) fn instance_is_sql(&self, name: &str) -> bool {
        match self.instance_index(name) {
            Some(index) => self.instances[index].mysql.is_some(),
            None => false,
        }
    }

    /// Takes over a running instance left from the last session (Re-attach).
    ///
    /// * `name` - the instance.
    /// * `pid` - its running server process.
    ///
    /// Returns why it could not be taken over.
    pub(super) fn reattach_instance(&mut self, name: &str, pid: u32) -> Result<(), String> {
        let Some(index) = self.instance_index(name) else {
            return Err(format!("{name} is not an instance any more."));
        };
        let paths = self.paths.clone();
        let clock = Arc::clone(&self.clock) as Arc<dyn Clock>;
        let entry = &mut self.instances[index];
        if entry.is_up() {
            return Err(format!("{name} runs already."));
        }
        let instance = entry.instance.clone();
        if let Some(mysql) = entry.mysql.clone() {
            if !instance.initialized {
                return Err(format!("{name} was never started by PenDevo."));
            }
            lock(&mysql)
                .adopt(&instance, pid)
                .map_err(|error| error.to_string())?;
        } else {
            let spec = redis_spec(&paths, &instance).map_err(|error| error.to_string())?;
            let service = Service::new(spec, clock);
            service.adopt(pid).map_err(|error| error.to_string())?;
            entry.redis = Some(service);
        }
        entry.started_ms = Some(now_ms());
        if self.instances[index].is_running() {
            self.read_databases(name);
            self.read_indexes(name);
        }
        Ok(())
    }

    /// Stops an instance on a worker thread; MySQL, PostgreSQL and MongoDB shut down
    /// gracefully.
    ///
    /// * `name` - the instance.
    pub(super) fn stop_instance(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        // Stop of an instance that waits for its turn to start: it does not start.
        if self.dequeue_instance(name) && !self.instances[index].is_up() {
            return;
        }
        if self.refuses_while_database_task(name, "cannot stop") {
            return;
        }
        let entry = &mut self.instances[index];
        match entry.busy.as_deref() {
            None => {}
            Some("Starting" | "Initializing" | "Restarting") => {
                self.stop_while_starting(index);
                return;
            }
            Some(_) => return,
        }
        let mysql = entry.mysql.clone();
        let redis = entry.redis.clone();
        if mysql.is_none() && redis.is_none() {
            return;
        }
        entry.busy = Some("Stopping".to_owned());
        let events = self.events.clone();
        let id = name.to_owned();
        std::thread::spawn(move || {
            if let Some(mysql) = mysql {
                lock(&mysql).stop();
            }
            if let Some(redis) = redis {
                let _ = redis.stop();
            }
            let _ = events.send(Event::InstanceDone {
                name: id,
                result: Ok(()),
                updated: None,
            });
        });
    }

    /// Stops an instance whose start runs on a worker (Stop during a long start, roadmap
    /// 36.10). The server process is stopped at once (graceful command, then the kill); a
    /// start that is still making the data folder finishes that first and then does not
    /// start the server. The instance shows Stopping until both workers have ended.
    ///
    /// * `index` - the instance.
    fn stop_while_starting(&mut self, index: usize) {
        let entry = &mut self.instances[index];
        let name = entry.instance.name.clone();
        tracing::info!("{name}: Stop while it starts");
        let control = Arc::clone(&entry.start_control);
        let mysql = entry.mysql.clone();
        let redis = entry.redis.clone();
        entry.busy = Some("Stopping".to_owned());
        entry.stop_during_start = 2;
        let events = self.events.clone();
        std::thread::spawn(move || {
            control.ask_stop();
            if let Some(redis) = redis {
                let _ = redis.stop();
            }
            if let Some(mysql) = mysql {
                stop_after_start(&mysql, &control);
            }
            let _ = events.send(Event::InstanceDone {
                name,
                result: Ok(()),
                updated: None,
            });
        });
    }

    /// Refuses an action on an instance while a Backup or Import of one of its databases runs:
    /// stopping the server would break the task. Closing PenDevo does not come here; it
    /// cancels the tasks first.
    ///
    /// * `name` - the instance.
    /// * `action` - what cannot happen, such as "cannot stop".
    ///
    /// Returns `true` when the action was refused (an error toast names the task).
    pub(super) fn refuses_while_database_task(&mut self, name: &str, action: &str) -> bool {
        let Some(task) = self.running_database_task(name, None) else {
            return false;
        };
        self.notify(
            NoticeLevel::Error,
            format!("{name} {action} while {task} runs. Wait for it to end or cancel it, then try again."),
        );
        true
    }

    /// Restarts an instance: a stop, then a start on the same worker.
    ///
    /// * `name` - the instance.
    pub(super) fn restart_instance(&mut self, name: &str) {
        if self.refuses_start_while_closing(name) {
            return;
        }
        let Some(index) = self.instance_index(name) else {
            return;
        };
        if self.refuses_while_database_task(name, "cannot restart") {
            return;
        }
        let entry = &self.instances[index];
        if entry.busy.is_some() {
            return;
        }
        if let Some(redis) = entry.redis.clone() {
            let instance = entry.instance.clone();
            self.instances[index].begin_start("Restarting");
            let control = Arc::clone(&self.instances[index].start_control);
            let paths = self.paths.clone();
            let clock = self.clock();
            let events = self.events.clone();
            let id = name.to_owned();
            std::thread::spawn(move || {
                let result = start_redis(&paths, &instance, &redis, &control, &*clock, true);
                let _ = events.send(Event::InstanceDone {
                    name: id,
                    result: start_result(result),
                    updated: None,
                });
            });
            return;
        }
        if let Some(mysql) = entry.mysql.clone() {
            let events = self.events.clone();
            let mut instance = entry.instance.clone();
            self.instances[index].begin_start("Restarting");
            let id = name.to_owned();
            std::thread::spawn(move || {
                let mut server = lock(&mysql);
                server.stop();
                let result = server.start(&mut instance, &|| {});
                drop(server);
                let _ = events.send(Event::InstanceDone {
                    name: id,
                    result: start_result(result),
                    updated: Some(Box::new(instance)),
                });
            });
        }
    }

    /// A first start has made the instance's data folder: its status goes from Initializing
    /// to Starting while the server comes up.
    ///
    /// * `name` - the instance.
    pub(super) fn on_instance_initialized(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &mut self.instances[index];
        if entry.busy.as_deref() == Some("Initializing") {
            entry.busy = Some("Starting".to_owned());
        }
    }

    /// Applies the end of an instance start or stop.
    ///
    /// * `name` - the instance.
    /// * `result` - the error message when it failed.
    /// * `updated` - the instance after a MySQL start, to be saved.
    pub(super) fn on_instance_done(
        &mut self,
        name: &str,
        result: Result<(), String>,
        updated: Option<Box<Instance>>,
    ) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &mut self.instances[index];
        // Stop during a start: the start's worker and the stop's worker each end here; the
        // instance stays Stopping until the second, and the stopped start is no error.
        let mut result = result;
        if entry.stop_during_start > 0 {
            entry.stop_during_start -= 1;
            result = Ok(());
        }
        if entry.stop_during_start == 0 {
            entry.busy = None;
        }
        self.count_instance_size(index);
        let entry = &mut self.instances[index];
        if let Some(instance) = updated
            && (instance.initialized != entry.instance.initialized
                || instance.admin_password != entry.instance.admin_password
                || instance.root_password != entry.instance.root_password)
        {
            // Only what the start itself changed: a click on Start when PenDevo opens or a
            // new user made while it started must not be undone.
            entry.instance.initialized = instance.initialized;
            entry.instance.admin_password = instance.admin_password;
            entry.instance.root_password = instance.root_password;
            self.save_instances();
        }
        if let Err(message) = result {
            self.instances[index].last_start_error = Some(message.clone());
            self.notify(
                NoticeLevel::Error,
                format!("{name} did not start. {message}"),
            );
        }
        if self.instances[index].is_running() {
            self.read_databases(name);
            self.read_indexes(name);
        } else {
            self.instances[index].databases.clear();
            self.instances[index].databases_read = false;
            self.instances[index].indexes.clear();
            self.instances[index].search_key = None;
        }
    }

    /// Counts the size of an instance's data folder on a worker thread: a big database on a
    /// hard disk can take seconds, and the engine must not stop for it (roadmap 36.10). The
    /// size arrives as [`Event::FolderSizes`].
    ///
    /// * `index` - the instance.
    pub(super) fn count_instance_size(&self, index: usize) {
        let folder = self.instances[index]
            .instance
            .data_folder(self.paths.data());
        let events = self.events.clone();
        let spawned = std::thread::Builder::new()
            .name("pendevo-instance-size".to_owned())
            .spawn(move || {
                let size = folder_size(&folder);
                let _ = events.send(Event::FolderSizes {
                    sizes: vec![(folder, size)],
                });
            });
        if let Err(error) = spawned {
            tracing::warn!("cannot count the size of a data folder: {error}");
        }
    }

    /// Resets a forgotten root password: the instance restarts once with a one-time
    /// `--init-file` that makes root's password empty (spec: "Root password").
    ///
    /// * `name` - the instance.
    pub(super) fn recover_root(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        if self.refuses_while_database_task(name, "cannot reset its root password") {
            return;
        }
        let entry = &self.instances[index];
        let Some(mysql) = entry.mysql.clone() else {
            return;
        };
        if entry.busy.is_some() {
            return;
        }
        if !entry.instance.initialized {
            self.notify(
                NoticeLevel::Warning,
                format!("Start {name} once first; it has no root password yet."),
            );
            return;
        }
        let events = self.events.clone();
        let mut instance = entry.instance.clone();
        self.instances[index].begin_start("Restarting");
        let id = name.to_owned();
        std::thread::spawn(move || {
            let result = match &mut *lock(&mysql) {
                SqlServer::Mysql(server) => server.recover_root(&mut instance),
                SqlServer::Postgres(_) => Err(RunError::Database {
                    message: "PostgreSQL has no root password to reset.".to_owned(),
                }),
                SqlServer::Mongodb(_) => Err(RunError::Database {
                    message: "MongoDB has no root password to reset.".to_owned(),
                }),
                SqlServer::Meilisearch(_) => Err(RunError::Database {
                    message: "Meilisearch has no root password to reset.".to_owned(),
                }),
            };
            let worked = result.is_ok();
            let _ = events.send(Event::InstanceDone {
                name: id.clone(),
                result: start_result(result),
                updated: Some(Box::new(instance)),
            });
            if worked {
                let _ = events.send(Event::Notice {
                    level: NoticeLevel::Success,
                    text: format!(
                        "Root on {id} has no password now. Set a new one with Root password."
                    ),
                });
            }
        });
    }

    /// Saves every instance to `instances.json`.
    pub(super) fn save_instances(&mut self) {
        let mut list = Vec::new();
        for entry in &self.instances {
            list.push(entry.instance.clone());
        }
        if let Err(error) = save_instances(self.paths.data(), &list) {
            self.notify(NoticeLevel::Error, error.to_string());
        }
    }

    /// Adds an instance, and starts it when asked to start on open.
    ///
    /// * `engine` - the engine. The first MongoDB instance also downloads MongoDB Shell.
    /// * `name` - its name, also the folder name.
    /// * `version` - an installed version.
    /// * `port` - the port, or `None` for the next free one.
    /// * `start_on_open` - start it with PenDevo.
    pub(super) fn add_instance(
        &mut self,
        engine: Engine,
        name: &str,
        version: &str,
        port: Option<Port>,
        start_on_open: bool,
    ) {
        let name = name.trim();
        if let Err(message) = validate_instance_name(name) {
            self.notify(NoticeLevel::Error, message);
            return;
        }
        if self.instance_index(name).is_some() {
            self.notify(
                NoticeLevel::Error,
                format!("An instance named \"{name}\" already exists."),
            );
            return;
        }
        let port = match port {
            Some(port) => port,
            None => {
                let reserved = self.reserved_ports();
                match new_instance_port(engine, &self.settings.ports, &reserved, &is_free) {
                    Ok(port) => port,
                    Err(error) => {
                        self.notify(NoticeLevel::Error, error.to_string());
                        return;
                    }
                }
            }
        };
        let mut instance = Instance {
            pinned_build: None,
            name: name.to_owned(),
            engine,
            version: version.to_owned(),
            port,
            start_on_open,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        if engine == Engine::Meilisearch {
            // The master key is on from the start (design updates BG.1), so Copy .env has
            // the key even before the first start.
            match new_master_key() {
                Ok(secret) => instance.config.master_key_secret = Some(secret),
                Err(message) => {
                    self.notify(NoticeLevel::Error, message);
                    return;
                }
            }
        }
        let entry = InstanceEntry::new(instance, &self.paths, self.clock());
        self.instances.push(entry);
        self.save_instances();
        self.rescan_installed();
        if is_installed(&self.paths.bin(), engine.component(), version) {
            self.start_instance_by_user(name);
        } else {
            // The first-run box sends Install and AddInstance together.
            self.waiting_for_install.push(name.to_owned());
        }
    }

    /// Changes whether an instance starts with PenDevo.
    ///
    /// * `name` - the instance.
    /// * `on` - start it on open.
    pub(super) fn set_instance_start_on_open(&mut self, name: &str, on: bool) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        self.instances[index].instance.start_on_open = on;
        self.save_instances();
    }

    /// Saves the config of an instance from dialog 2.8. A running instance restarts with it;
    /// a stopped one uses it on its next start.
    ///
    /// * `name` - the instance.
    /// * `config` - the new fields; its password is ignored.
    /// * `password` - what happens to the Redis password.
    /// * `build` - the build id to run from now on, only for a stopped instance and only of
    ///   the same version line; `None` keeps the build.
    pub(super) fn set_instance_config(
        &mut self,
        name: &str,
        config: InstanceConfig,
        password: PasswordChange,
        build: Option<String>,
    ) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        if self.refuses_while_database_task(name, "cannot save its config") {
            return;
        }
        if self.instances[index].busy.is_some() {
            self.notify(
                NoticeLevel::Warning,
                format!("{name} is busy. Save the config again once it has started or stopped."),
            );
            return;
        }
        let engine = self.instances[index].instance.engine;
        if let Err(message) = config.validate(engine) {
            self.notify(NoticeLevel::Error, message);
            return;
        }
        let mut config = config;
        config.password = self.instances[index].instance.config.password.clone();
        // The key is PenDevo's: made once, kept while the switch is off (design updates AO.8).
        config.master_key_secret = self.instances[index]
            .instance
            .config
            .master_key_secret
            .clone();
        // So is the one-time switch-on of the update (design updates BG.2).
        config.master_key_update_done =
            self.instances[index].instance.config.master_key_update_done;
        if engine == Engine::Meilisearch && config.master_key && config.master_key_secret.is_none()
        {
            match new_master_key() {
                Ok(secret) => config.master_key_secret = Some(secret),
                Err(message) => {
                    self.notify(NoticeLevel::Error, message);
                    return;
                }
            }
        }
        if engine == Engine::Redis {
            match password {
                PasswordChange::Keep => {}
                PasswordChange::Clear => config.password = None,
                PasswordChange::Set(plain) => {
                    if let Err(message) = validate_redis_password(&plain) {
                        self.notify(NoticeLevel::Error, message);
                        return;
                    }
                    if plain.is_empty() {
                        config.password = None;
                    } else {
                        match Secret::protect(&plain) {
                            Ok(secret) => config.password = Some(secret),
                            Err(error) => {
                                self.notify(
                                    NoticeLevel::Error,
                                    format!(
                                        "Cannot encrypt the password with Windows DPAPI: {error}"
                                    ),
                                );
                                return;
                            }
                        }
                    }
                }
            }
        } else {
            config.password = None;
        }
        let build_changed = match &build {
            Some(pin) => match self.change_instance_build(index, pin) {
                Ok(changed) => changed,
                Err(message) => {
                    self.notify(NoticeLevel::Error, message);
                    return;
                }
            },
            None => false,
        };
        if config == self.instances[index].instance.config {
            if build_changed {
                self.save_instances();
                self.rescan_installed();
                self.notify(
                    NoticeLevel::Success,
                    format!("Saved the config of {name}. It is used on the next start."),
                );
            }
            return;
        }
        let running = self.instances[index].is_up();
        let old_auth = self.instances[index].instance.config.auth;
        let new_auth = config.auth;
        self.instances[index].instance.config = config;
        self.save_instances();
        if build_changed {
            self.rescan_installed();
        }
        if engine == Engine::Redis {
            // The service holds the old redis.conf and the old password for its stop, so it
            // is built again: now when it runs, else at the next start.
            let old = self.instances[index].redis.take();
            if running && let Some(old) = old {
                self.restart_redis_with_new_config(index, old);
            }
        } else if running && engine == Engine::Mongodb && old_auth != new_auth {
            self.switch_mongodb_authentication(index, old_auth, new_auth);
        } else if running {
            self.restart_instance(name);
        }
        let text = if running {
            format!("Saved the config of {name}. It restarts now.")
        } else {
            format!("Saved the config of {name}. It is used on the next start.")
        };
        self.notify(NoticeLevel::Success, text);
    }

    /// Turns authentication on or off on a running MongoDB instance (2.8m) and restarts it
    /// with the saved config. Turning it on makes `pendevo_admin` while the server still runs
    /// without authentication, so PenDevo can sign in after the restart.
    ///
    /// * `index` - the instance's place in the list; its saved config has the new switch.
    /// * `old_auth` - whether authentication was on.
    /// * `new_auth` - whether it is on now.
    fn switch_mongodb_authentication(&mut self, index: usize, old_auth: bool, new_auth: bool) {
        let Some(server) = self.instances[index].mysql.clone() else {
            return;
        };
        let mut instance = self.instances[index].instance.clone();
        // The server runs with the old switch; set_authentication changes it.
        instance.config.auth = old_auth;
        let entry = &mut self.instances[index];
        entry.begin_start("Restarting");
        let events = self.events.clone();
        let id = instance.name.clone();
        std::thread::spawn(move || {
            let result = match &mut *lock(&server) {
                SqlServer::Mongodb(server) => server
                    .set_authentication(&mut instance, new_auth)
                    .map(|_| ()),
                _ => Ok(()),
            };
            let result = match result {
                Err(RunError::StoppedDuringStart { .. }) => Ok(()),
                other => other.map_err(|error| error.to_string()),
            };
            let _ = events.send(Event::InstanceDone {
                name: id,
                result,
                updated: Some(Box::new(instance)),
            });
        });
    }

    /// Stops a running Redis with its old service, then starts a new one built from the
    /// saved config.
    ///
    /// * `index` - the instance's place in the list.
    /// * `old` - the running service.
    fn restart_redis_with_new_config(&mut self, index: usize, old: Arc<Service>) {
        let instance = self.instances[index].instance.clone();
        let spec = match redis_spec(&self.paths, &instance) {
            Ok(spec) => spec,
            Err(error) => {
                self.instances[index].redis = Some(old);
                self.notify(
                    NoticeLevel::Error,
                    format!(
                        "{} keeps running with its old config. {error}",
                        instance.name
                    ),
                );
                return;
            }
        };
        let clock = self.clock();
        let service = Service::new(spec, Arc::clone(&clock));
        let entry = &mut self.instances[index];
        entry.redis = Some(Arc::clone(&service));
        entry.begin_start("Restarting");
        let control = Arc::clone(&entry.start_control);
        let paths = self.paths.clone();
        let events = self.events.clone();
        let id = instance.name.clone();
        std::thread::spawn(move || {
            let _ = old.stop();
            let result = start_redis(&paths, &instance, &service, &control, &*clock, false);
            let _ = events.send(Event::InstanceDone {
                name: id,
                result: start_result(result),
                updated: None,
            });
        });
    }

    /// Opens the instance's override file in the editor, creating it first when missing.
    ///
    /// * `name` - the instance.
    pub(super) fn open_instance_override(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let instance = self.instances[index].instance.clone();
        let path = instance_override_path(&self.paths, &instance);
        let text = match instance.engine {
            Engine::Mysql | Engine::Mariadb => my_override_text(&self.paths, &instance),
            Engine::Redis => redis_override_text(&instance),
            Engine::Postgresql => postgres_override_text(&instance),
            Engine::Mongodb => mongod_override_text(&instance),
            Engine::Meilisearch => meilisearch_override_text(&instance),
        };
        if let Err(error) = create_if_missing(&path, &text) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.open(OpenTarget::InEditor(path));
    }

    /// Returns every port saved anywhere: projects, instances, the proxy and Mailpit.
    pub(super) fn reserved_ports(&self) -> Vec<Port> {
        let mut ports = Vec::new();
        for entry in &self.projects {
            ports.extend(entry.project.ports());
        }
        for entry in &self.instances {
            ports.push(entry.instance.port);
        }
        let ranges = &self.settings.ports;
        ports.push(self.settings.proxy.port);
        ports.push(ranges.mailpit_smtp);
        ports.push(ranges.mailpit_ui);
        if let Some(port) = self.adminer.port_if_up() {
            ports.push(port);
        }
        ports
    }

    /// Builds the view of one instance.
    ///
    /// * `index` - its place in the list.
    pub(super) fn instance_view(&mut self, index: usize) -> InstanceView {
        let entry = &self.instances[index];
        let status = entry.status();
        let (mut state, pid) = match &status {
            Some(status) => (process_state(&status.state), status.pid),
            None => (ProcessState::Stopped, None),
        };
        let mut busy = entry.busy.clone();
        // An instance that waits for its turn in the start order shows as Starting
        // (roadmap milestone 40).
        let queued = busy.is_none() && self.instance_queued(&entry.instance.name);
        if queued {
            busy = Some("Starting".to_owned());
        }
        // While a worker starts, restarts or stops the server, that is what every page
        // shows, also when the server's own state cannot be read (the worker holds its lock).
        if let Some(busy_state) = busy_state(busy.as_deref()) {
            state = busy_state;
        }
        let instance_status = InstanceStatus::from_parts(busy.as_deref(), &state);
        let instance = entry.instance.clone();
        let started_ms = if state.is_up() {
            entry.started_ms
        } else {
            None
        };
        let disk_bytes = entry.disk_bytes;
        let log = match instance.engine {
            Engine::Mysql | Engine::Mariadb => error_log(&self.paths, &instance),
            Engine::Redis => redis_log(&self.paths, &instance),
            Engine::Postgresql => postgres_log(&self.paths, &instance),
            Engine::Mongodb => mongod_log(&self.paths, &instance),
            Engine::Meilisearch => meilisearch_log(&self.paths, &instance),
        };
        let label = log
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let logs = vec![self.log_file(&log, &label)];
        let entry = &self.instances[index];
        let mut databases = Vec::new();
        for database in &entry.databases {
            let last_backup_ms = entry
                .backups
                .iter()
                .find(|backup| backup.database == database.name)
                .map(|backup| backup.made_ms);
            databases.push(DatabaseInfo {
                name: database.name.clone(),
                size_bytes: database.size_bytes,
                last_backup_ms,
            });
        }
        let creating = entry.creating.clone();
        let dropping = entry
            .dropping
            .iter()
            .map(|(database, _)| database.clone())
            .collect();
        let backups = entry.backups.clone();
        let backups_read = entry.backups_read;
        let backups_folder = self.paths.instance_backups(&instance.name);
        let override_file = instance_override_path(&self.paths, &instance);
        let linked_by = self.projects_linking(&instance.name);
        let connection = crate::api::ConnectionDetails::for_instance(&instance, &databases);
        let indexes = entry.indexes.clone();
        let search_key = entry.search_key.clone();
        let start_error = entry.last_start_error.clone();
        let start_line = if instance_status.is_coming_up() {
            started_ms.and_then(|since| start_line(&logs, since, now_ms()))
        } else {
            None
        };
        InstanceView {
            instance,
            state,
            pid,
            disk_bytes,
            databases,
            creating,
            dropping,
            busy,
            queued,
            status: instance_status,
            logs,
            backups,
            backups_read,
            backups_folder,
            started_ms,
            override_file,
            linked_by,
            connection,
            indexes,
            search_key,
            start_line,
            start_error,
        }
    }

    /// Reads a Meilisearch instance's indexes on a worker thread, when it is running.
    ///
    /// * `name` - the instance.
    pub(super) fn read_indexes(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &self.instances[index];
        if entry.instance.engine != Engine::Meilisearch || !entry.is_running() {
            return;
        }
        let instance = entry.instance.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            let result = list_indexes(&instance).map_err(|error| error.to_string());
            let _ = events.send(Event::IndexesRead {
                instance: instance.name.clone(),
                result,
            });
        });
    }

    /// Keeps a freshly read index list. A failed read keeps the old list.
    ///
    /// * `name` - the instance.
    /// * `result` - the indexes, or why they could not be read.
    pub(super) fn on_indexes_read(&mut self, name: &str, result: Result<Vec<IndexInfo>, String>) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        match result {
            Ok(list) => self.instances[index].indexes = list,
            Err(error) => tracing::warn!("Cannot read the indexes of {name}: {error}"),
        }
    }
}

/// Makes a new Meilisearch master key: 20 random letters and digits (Meilisearch asks for at
/// least 16 bytes), stored encrypted.
///
/// Returns the stored key, or a message for the user.
fn new_master_key() -> Result<Secret, String> {
    let plain = generate_password().map_err(|error| {
        format!("Cannot make a master key: the random source failed ({error}).")
    })?;
    Secret::protect(&plain)
        .map_err(|error| format!("Cannot encrypt the master key with Windows DPAPI: {error}"))
}

/// Returns the last line a server log got since a start began, once the start has run for
/// [`START_LINE_AFTER_MS`]: a long start shows it is working (design updates AZ).
///
/// * `logs` - the instance's logs; the first is the server log.
/// * `since_ms` - when the start began, milliseconds since 1970.
/// * `now_ms` - the time now.
///
/// Returns the line, trimmed, or `None` before the delay or when the log got nothing.
fn start_line(logs: &[LogFile], since_ms: u64, now_ms: u64) -> Option<String> {
    if now_ms.saturating_sub(since_ms) < START_LINE_AFTER_MS {
        return None;
    }
    let log = logs.first()?;
    let buffer = lock(&log.buffer);
    buffer
        .lines()
        .iter()
        .rev()
        .take_while(|line| line.time_ms >= since_ms)
        .map(|line| line.line.text().trim().to_owned())
        .find(|text| !text.is_empty())
}

/// Turns the result of a database start on a worker into what the worker reports: a start
/// the user stopped is no error.
///
/// * `result` - the start's result.
///
/// Returns `Ok` when it runs or was stopped by the user, otherwise the message.
fn start_result(result: Result<ServiceStatus, RunError>) -> Result<(), String> {
    match result {
        Ok(_) | Err(RunError::StoppedDuringStart { .. }) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Waits until the start worker has let go of the server, stopping any process it still
/// starts meanwhile, then stops the server as usual. Runs on the stop's worker.
///
/// * `server` - the server, locked by the start worker until its start ends.
/// * `control` - reaches the start's process.
fn stop_after_start(server: &Mutex<SqlServer>, control: &StartControl) {
    loop {
        match server.try_lock() {
            Ok(server) => {
                server.stop();
                return;
            }
            Err(std::sync::TryLockError::Poisoned(poisoned)) => {
                poisoned.into_inner().stop();
                return;
            }
            Err(std::sync::TryLockError::WouldBlock) => {}
        }
        // A process spawned after the first try is stopped too.
        control.stop_current();
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Returns the state an instance shows while a worker starts, restarts or stops it; the
/// worker may hold the server's lock, so the server's own state cannot be read then. A
/// MySQL that is still starting must count as up, or closing PenDevo would neither ask first
/// nor wait for it.
///
/// * `busy` - what the worker does, or `None`.
///
/// Returns `None` when no worker is busy with the instance.
fn busy_state(busy: Option<&str>) -> Option<ProcessState> {
    match busy {
        None => None,
        Some("Stopping") => Some(ProcessState::Stopping),
        Some(_) => Some(ProcessState::Starting),
    }
}

/// Returns the override file of an instance: `my.override.ini`, `redis.override.conf`,
/// `postgresql.override.conf`, `mongod.override.yaml` or `meilisearch.override.toml`.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn instance_override_path(paths: &Paths, instance: &Instance) -> std::path::PathBuf {
    match instance.engine {
        Engine::Mysql | Engine::Mariadb => my_override_path(paths, instance),
        Engine::Redis => redis_override_path(paths, instance),
        Engine::Postgresql => postgres_override_path(paths, instance),
        Engine::Mongodb => mongod_override_path(paths, instance),
        Engine::Meilisearch => meilisearch_override_path(paths, instance),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::databases::config::Persistence;

    #[test]
    fn an_instance_whose_worker_holds_the_lock_shows_what_the_worker_does() {
        assert_eq!(busy_state(None), None);
        assert_eq!(busy_state(Some("Starting")), Some(ProcessState::Starting));
        assert_eq!(
            busy_state(Some("Initializing")),
            Some(ProcessState::Starting)
        );
        assert_eq!(busy_state(Some("Restarting")), Some(ProcessState::Starting));
        assert_eq!(busy_state(Some("Stopping")), Some(ProcessState::Stopping));
        let initializing =
            InstanceStatus::from_parts(Some("Initializing"), &ProcessState::Starting);
        assert_eq!(initializing, InstanceStatus::Initializing);
        assert_eq!(initializing.word(), "Initializing");
        assert_eq!(
            InstanceStatus::from_parts(None, &ProcessState::Running),
            InstanceStatus::Running
        );
        assert_eq!(
            InstanceStatus::from_parts(None, &ProcessState::Stopped),
            InstanceStatus::Stopped
        );
    }

    use crate::databases::instance::load_instances;

    fn instance(name: &str, engine: Engine, port: u16) -> Instance {
        Instance {
            pinned_build: None,
            name: name.to_owned(),
            engine,
            version: "1.0.0".to_owned(),
            port: Port(port),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: InstanceConfig::default(),
        }
    }

    /// Loads an engine on a test folder that holds a stopped MySQL and Redis instance and a
    /// settings file with the old Database instances block.
    fn test_core(name: &str) -> (std::path::PathBuf, Core) {
        let root = std::env::temp_dir().join(format!(
            "pendevo-instance-config-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let list = vec![
            instance("mysql-8.4", Engine::Mysql, 3307),
            instance("redis-8", Engine::Redis, 6380),
        ];
        save_instances(paths.data(), &list).unwrap();
        std::fs::write(
            paths.data().join(crate::settings::SETTINGS_FILE),
            r#"{"databases":{"innodb_buffer_pool_size":"256M","sql_mode":""}}"#,
        )
        .unwrap();
        let slot = Arc::new(std::sync::RwLock::new(Arc::new(
            crate::api::Snapshot::default(),
        )));
        let repaint: super::super::Repaint = Arc::new(|| {});
        (root, Core::load(paths, slot, repaint).0)
    }

    /// A MongoDB instance runs under the graceful server like the SQL engines. Without
    /// MongoDB Shell, a start that is not a click downloads nothing and says why; Start
    /// downloads it and the instance waits for it (a project waiting for the instance sees it
    /// coming up); a failed download ends the wait with the reason.
    #[test]
    fn a_mongodb_start_gets_mongodb_shell_first_on_a_click_only() {
        use crate::api::{TaskKind, TaskState};
        use crate::builds::resolve::fake_build;

        let (root, mut core) = test_core("mongosh");
        core.downloader = crate::catalog::download::Downloader::with_proxy("http://bad proxy:80");
        fake_build(
            &core.paths.bin(),
            ComponentKind::Mongodb,
            "mongodb-1.0.0",
            "1.0.0",
        );
        let entry = InstanceEntry::new(
            instance("mongodb-1.0", Engine::Mongodb, 27018),
            &core.paths,
            core.clock(),
        );
        assert!(entry.sql_server().is_some(), "MongoDB stops gracefully");
        core.instances.push(entry);
        assert!(core.instance_is_sql("mongodb-1.0"));

        core.start_instance("mongodb-1.0");
        let index = core.instance_index("mongodb-1.0").unwrap();
        let reason = core.instances[index].last_start_error.clone().unwrap();
        assert!(
            reason.contains("MongoDB Shell (mongosh) is not installed"),
            "{reason}"
        );
        assert!(core.instances[index].busy().is_none());
        assert!(core.tasks.is_empty(), "nothing was downloaded");

        core.start_instance_by_user("mongodb-1.0");
        let install = core
            .tasks
            .iter()
            .find(|entry| {
                matches!(
                    &entry.task.kind,
                    TaskKind::Install {
                        kind: ComponentKind::Mongosh,
                        ..
                    }
                )
            })
            .map(|entry| entry.task.id)
            .expect("MongoDB Shell is downloaded");
        assert!(core.waiting_for_install.contains(&"mongodb-1.0".to_owned()));
        assert!(core.instances[index].last_start_error.is_none());
        assert_eq!(
            core.link_condition_for_test("mongodb-1.0"),
            "coming up",
            "a project waits for it"
        );
        // A second click starts no second download.
        core.start_instance_by_user("mongodb-1.0");
        assert_eq!(core.tasks.len(), 1);

        core.on_task_finished(
            install,
            TaskState::Failed {
                message: "no network".to_owned(),
            },
        );
        assert!(core.waiting_for_install.is_empty());
        let reason = core.instances[index].last_start_error.clone().unwrap();
        assert!(
            reason.contains("could not be installed: no network"),
            "{reason}"
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_instance_keeps_start_when_pendevo_opens() {
        let (root, mut core) = test_core("start-on-open");
        core.add_instance(Engine::Postgresql, "pg-new", "18.7", None, true);
        let saved = load_instances(core.paths.data()).unwrap();
        let added = saved
            .iter()
            .find(|instance| instance.name == "pg-new")
            .unwrap();
        assert!(added.start_on_open, "saved: {added:?}");

        // Unticked while the first start runs: the end of the start keeps the new choice.
        let mut started = added.clone();
        started.initialized = true;
        core.set_instance_start_on_open("pg-new", false);
        core.on_instance_done("pg-new", Ok(()), Some(Box::new(started)));
        let saved = load_instances(core.paths.data()).unwrap();
        let after = saved
            .iter()
            .find(|instance| instance.name == "pg-new")
            .unwrap();
        assert!(after.initialized);
        assert!(!after.start_on_open, "saved: {after:?}");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loading_moves_the_old_settings_and_drops_them() {
        let (root, core) = test_core("move");
        let saved = load_instances(core.paths.data()).unwrap();
        assert_eq!(saved[0].config.innodb_buffer_pool_size, "256M");
        assert_eq!(saved[1].config, InstanceConfig::default());
        let settings =
            std::fs::read_to_string(core.paths.data().join(crate::settings::SETTINGS_FILE))
                .unwrap();
        assert!(!settings.contains("\"databases\""), "{settings}");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_saved_config_is_kept_and_a_bad_one_refused() {
        let (root, mut core) = test_core("save");
        let mut config = InstanceConfig {
            max_connections: 0,
            ..InstanceConfig::default()
        };
        core.set_instance_config("mysql-8.4", config.clone(), PasswordChange::Keep, None);
        assert_eq!(core.instances[0].instance.config.max_connections, 151);

        config.max_connections = 500;
        core.set_instance_config(
            "mysql-8.4",
            config,
            PasswordChange::Set("x".to_owned()),
            None,
        );
        let saved = load_instances(core.paths.data()).unwrap();
        assert_eq!(saved[0].config.max_connections, 500);
        assert!(
            saved[0].config.password.is_none(),
            "SQL instances keep no Redis password"
        );

        let redis = InstanceConfig {
            maxmemory: "64M".to_owned(),
            persistence: Persistence::Off,
            ..InstanceConfig::default()
        };
        core.set_instance_config(
            "redis-8",
            redis.clone(),
            PasswordChange::Set("two words".to_owned()),
            None,
        );
        assert!(
            core.instances[1].instance.config.password.is_none(),
            "refused"
        );
        core.set_instance_config(
            "redis-8",
            redis.clone(),
            PasswordChange::Set("s3cret".to_owned()),
            None,
        );
        let secret = core.instances[1].instance.config.password.clone().unwrap();
        assert_eq!(secret.reveal().unwrap(), "s3cret");
        assert_eq!(
            core.instances[1].instance.config.persistence,
            Persistence::Off
        );
        core.set_instance_config("redis-8", redis.clone(), PasswordChange::Keep, None);
        assert_eq!(core.instances[1].instance.config.password, Some(secret));
        core.set_instance_config("redis-8", redis, PasswordChange::Clear, None);
        let saved = load_instances(core.paths.data()).unwrap();
        assert!(saved[1].config.password.is_none());
        assert_eq!(saved[1].config.maxmemory, "64M");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Stop, Restart, Recover root and Save config are refused with an error naming the task
    /// while a backup or an import of one of the instance's databases runs.
    #[test]
    fn instance_actions_are_refused_while_a_database_task_runs() {
        use crate::api::{TaskKind, TaskState};

        let (root, mut core) = test_core("busy-task");
        let (backup, _) = core.add_task(
            TaskKind::Backup {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
            },
            "Dumping",
        );
        let errors = |core: &Core| {
            core.notices
                .iter()
                .filter(|notice| notice.level == NoticeLevel::Error)
                .map(|notice| notice.text.clone())
                .collect::<Vec<_>>()
        };
        core.stop_instance("mysql-8.4");
        core.restart_instance("mysql-8.4");
        core.recover_root("mysql-8.4");
        let config = InstanceConfig {
            max_connections: 500,
            ..InstanceConfig::default()
        };
        core.set_instance_config("mysql-8.4", config.clone(), PasswordChange::Keep, None);
        let tail =
            " while the backup of shop runs. Wait for it to end or cancel it, then try again.";
        assert_eq!(
            errors(&core),
            [
                format!("mysql-8.4 cannot stop{tail}"),
                format!("mysql-8.4 cannot restart{tail}"),
                format!("mysql-8.4 cannot reset its root password{tail}"),
                format!("mysql-8.4 cannot save its config{tail}"),
            ]
        );
        assert_eq!(core.instances[0].instance.config.max_connections, 151);
        assert!(core.instances[0].busy.is_none());

        // An import is named the same way; Redis, with no such task, is not held back.
        core.finish_task_quietly(backup, TaskState::Done);
        core.add_task(
            TaskKind::Import {
                instance: "mysql-8.4".to_owned(),
                database: "blog".to_owned(),
                file: "blog.sql".to_owned(),
                collation_changes: Vec::new(),
            },
            "Importing",
        );
        core.stop_instance("mysql-8.4");
        assert!(
            errors(&core)
                .last()
                .is_some_and(|text| text.contains("while the import into blog runs")),
            "{:?}",
            errors(&core)
        );
        core.stop_instance("redis-8");
        assert_eq!(errors(&core).len(), 5);
        core.set_instance_config("mysql-8.4", config, PasswordChange::Keep, None);
        assert_eq!(core.instances[0].instance.config.max_connections, 151);
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Start says plainly that the build is missing; Config changes the build of a stopped
    /// instance only to a build of the same version line.
    #[test]
    fn a_missing_build_is_named_and_the_build_changes_within_its_line() {
        use crate::builds::resolve::fake_build;
        use crate::catalog::ComponentKind;

        let (root, mut core) = test_core("missing-build");
        let errors = |core: &Core| {
            core.notices
                .iter()
                .filter(|notice| notice.level == NoticeLevel::Error)
                .map(|notice| notice.text.clone())
                .collect::<Vec<_>>()
        };
        core.instances[0].instance.version = "mysql-0badc0de".to_owned();
        core.instances[0].instance.pinned_build = Some(PinnedBuild {
            version: "8.4.3".to_owned(),
            folder: "mysql-8.4.3-winx64".to_owned(),
        });
        core.start_instance("mysql-8.4");
        assert!(core.instances[0].busy.is_none(), "nothing was started");
        assert_eq!(
            errors(&core),
            [
                "mysql-8.4 cannot start: its MySQL 8.4.3 build (mysql-8.4.3-winx64) is not in the bin folder. Install MySQL 8.4.3 in Components, or choose another MySQL 8.4 build in Config."
            ]
        );

        let bin = core.paths.bin();
        let other_line = fake_build(&bin, ComponentKind::Mysql, "mysql-8.0.40-winx64", "8.0.40");
        let same_line = fake_build(&bin, ComponentKind::Mysql, "mysql-8.4.7-winx64", "8.4.7");
        let config = core.instances[0].instance.config.clone();
        core.set_instance_config(
            "mysql-8.4",
            config.clone(),
            PasswordChange::Keep,
            Some(other_line.manifest.id),
        );
        assert_eq!(core.instances[0].instance.version, "mysql-0badc0de");
        assert!(
            errors(&core)
                .last()
                .is_some_and(|text| text.contains("holds MySQL 8.4 data")),
            "{:?}",
            errors(&core)
        );

        core.set_instance_config(
            "mysql-8.4",
            config,
            PasswordChange::Keep,
            Some(same_line.manifest.id.clone()),
        );
        let saved = load_instances(core.paths.data()).unwrap();
        assert_eq!(saved[0].version, same_line.manifest.id);
        assert_eq!(
            saved[0].pinned_build,
            Some(PinnedBuild {
                version: "8.4.7".to_owned(),
                folder: "mysql-8.4.7-winx64".to_owned(),
            })
        );
        assert!(
            core.missing_instance_build(&core.instances[0].instance)
                .is_none()
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Turning the master key on makes a key once; it is kept while the switch is off, so
    /// turning it on again brings the same key back (design updates AO.8). Projects get it
    /// only while it is on.
    #[test]
    fn a_meilisearch_master_key_is_made_once_and_kept_while_off() {
        let (root, mut core) = test_core("meilisearch-key");
        let entry = InstanceEntry::new(
            instance("meilisearch-1.59", Engine::Meilisearch, 7701),
            &core.paths,
            core.clock(),
        );
        assert!(entry.sql_server().is_some(), "runs under the locked server");
        core.instances.push(entry);
        let index = core.instance_index("meilisearch-1.59").unwrap();
        let view = core.instance_view(index);
        assert!(view.override_file.ends_with("meilisearch.override.toml"));
        assert!(view.indexes.is_empty());
        assert!(view.connection.password.is_none());

        let on = InstanceConfig {
            master_key: true,
            max_indexing_threads: "2".to_owned(),
            ..InstanceConfig::default()
        };
        core.set_instance_config("meilisearch-1.59", on.clone(), PasswordChange::Keep, None);
        let saved = load_instances(core.paths.data()).unwrap();
        let first = saved[2].config.master_key_secret.clone().unwrap();
        let key = first.reveal().unwrap();
        assert!(key.len() >= 16, "Meilisearch asks for 16 bytes or more");
        assert!(saved[2].config.master_key);
        assert_eq!(saved[2].config.max_indexing_threads, "2");
        assert!(core.instance_view(index).connection.password.is_some());

        let off = InstanceConfig {
            master_key: false,
            ..on.clone()
        };
        core.set_instance_config("meilisearch-1.59", off, PasswordChange::Keep, None);
        let saved = load_instances(core.paths.data()).unwrap();
        assert!(!saved[2].config.master_key);
        assert_eq!(saved[2].config.master_key_secret.as_ref(), Some(&first));
        assert!(core.instance_view(index).connection.password.is_none());

        core.set_instance_config("meilisearch-1.59", on, PasswordChange::Keep, None);
        let saved = load_instances(core.paths.data()).unwrap();
        assert_eq!(
            saved[2]
                .config
                .master_key_secret
                .as_ref()
                .unwrap()
                .reveal()
                .unwrap(),
            key,
            "the same key comes back"
        );

        let bad = InstanceConfig {
            max_indexing_memory: "lots".to_owned(),
            ..InstanceConfig::default()
        };
        core.set_instance_config("meilisearch-1.59", bad, PasswordChange::Keep, None);
        assert_eq!(
            core.instances[index].instance.config.max_indexing_memory,
            ""
        );
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_override_file_is_made_before_it_opens() {
        let (root, mut core) = test_core("override");
        let index = core.instance_index("redis-8").unwrap();
        let view = core.instance_view(index);
        assert!(view.override_file.ends_with("redis.override.conf"));
        assert!(!view.override_file.exists());
        core.settings.editor = "pendevo-no-such-editor.exe".to_owned();
        core.open_instance_override("redis-8");
        let text = std::fs::read_to_string(&view.override_file).unwrap();
        assert!(text.contains("requirepass"), "{text}");
        drop(core);
        let _ = std::fs::remove_dir_all(&root);
    }
}
