//! Database instances in the engine (spec: "Database instances"): start, stop and restart
//! MySQL and Redis on worker threads, add instances, and the views the Databases screens draw.

use std::sync::{Arc, Mutex};

use super::{Core, Event, folder_size, now_ms};
use crate::api::{BackupInfo, DatabaseInfo, InstanceView, NoticeLevel, ProcessState};
use crate::catalog::install::is_installed;
use crate::databases::backup::list_backups;
use crate::databases::instance::{
    Engine, Instance, new_instance_port, save_instances, validate_instance_name,
};
use crate::paths::Paths;
use crate::ports::{Port, is_free};
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{Service, ServiceStatus};
use crate::runtime::mysql::{DatabaseSize, MysqlServer, error_log};
use crate::runtime::shared::{redis_log, redis_spec};
use crate::sync::lock;

use super::projects::process_state;

/// One instance and its server.
pub(super) struct InstanceEntry {
    pub instance: Instance,
    /// MySQL: the server, locked while a start or stop runs.
    mysql: Option<Arc<Mutex<MysqlServer>>>,
    /// Redis: the service, built at the first start.
    redis: Option<Arc<Service>>,
    /// What a worker does now, for the spinner.
    busy: Option<String>,
    started_ms: Option<u64>,
    /// The data folder size, read when the instance stops or starts.
    disk_bytes: Option<u64>,
    /// The databases, read from the running server after each change.
    pub databases: Vec<DatabaseSize>,
    /// The backups in `<data>\backups\<instance>`, newest first.
    pub backups: Vec<BackupInfo>,
}

impl InstanceEntry {
    /// Creates the entry of a stopped instance.
    ///
    /// * `instance` - the saved instance.
    /// * `paths` - the app folders.
    /// * `clock` - the clock for start timeouts.
    pub fn new(instance: Instance, paths: &Paths, clock: Arc<dyn Clock>) -> InstanceEntry {
        let mysql = match instance.engine {
            Engine::Mysql | Engine::Mariadb => {
                Some(Arc::new(Mutex::new(MysqlServer::new(paths, clock))))
            }
            Engine::Redis => None,
        };
        let disk_bytes = Some(folder_size(&instance.data_folder(paths.data())));
        let backups = list_backups(&paths.instance_backups(&instance.name));
        InstanceEntry {
            instance,
            mysql,
            redis: None,
            busy: None,
            started_ms: None,
            disk_bytes,
            databases: Vec::new(),
            backups,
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

    /// Returns the MySQL server, for a MySQL instance.
    pub fn mysql_server(&self) -> Option<Arc<Mutex<MysqlServer>>> {
        self.mysql.clone()
    }

    /// Returns whether the server is running and no start or stop is under way, so it can
    /// take SQL.
    pub fn is_running(&self) -> bool {
        if self.busy.is_some() {
            return false;
        }
        match self.status() {
            Some(status) => status.state.kind() == StateKind::Running,
            None => false,
        }
    }

    /// Returns whether the server is starting or running.
    pub fn is_up(&self) -> bool {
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
        let Some(index) = self.instance_index(name) else {
            return;
        };
        if self.instances[index].busy.is_some() {
            return;
        }
        let events = self.events.clone();
        let paths = self.paths.clone();
        let options = self.settings.databases.clone();
        let entry = &mut self.instances[index];
        let mut instance = entry.instance.clone();
        let id = name.to_owned();
        if let Some(mysql) = entry.mysql.clone() {
            entry.busy = Some(if instance.initialized {
                "Starting".to_owned()
            } else {
                "Initializing".to_owned()
            });
            entry.started_ms = Some(now_ms());
            std::thread::spawn(move || {
                let result = lock(&mysql).start(&mut instance, &options);
                let _ = events.send(Event::InstanceDone {
                    name: id,
                    result: result.map(|_| ()).map_err(|error| error.to_string()),
                    updated: Some(instance),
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
                    self.notify(
                        NoticeLevel::Error,
                        format!("{name} did not start. {message}"),
                    );
                    return;
                }
            },
        };
        let entry = &mut self.instances[index];
        entry.busy = Some("Starting".to_owned());
        entry.started_ms = Some(now_ms());
        std::thread::spawn(move || {
            let result = service.start();
            let _ = events.send(Event::InstanceDone {
                name: id,
                result: result.map(|_| ()).map_err(|error| error.to_string()),
                updated: None,
            });
        });
    }

    /// Returns whether an instance is a MySQL instance.
    ///
    /// * `name` - the instance.
    pub(super) fn instance_is_mysql(&self, name: &str) -> bool {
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
        let options = self.settings.databases.clone();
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
                .adopt(&instance, &options, pid)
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
        }
        Ok(())
    }

    /// Stops an instance on a worker thread; MySQL shuts down gracefully.
    ///
    /// * `name` - the instance.
    pub(super) fn stop_instance(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &mut self.instances[index];
        if entry.busy.is_some() {
            return;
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

    /// Restarts an instance: a stop, then a start on the same worker.
    ///
    /// * `name` - the instance.
    pub(super) fn restart_instance(&mut self, name: &str) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let entry = &self.instances[index];
        if entry.busy.is_some() {
            return;
        }
        if let Some(redis) = entry.redis.clone() {
            self.instances[index].busy = Some("Restarting".to_owned());
            self.instances[index].started_ms = Some(now_ms());
            let events = self.events.clone();
            let id = name.to_owned();
            std::thread::spawn(move || {
                let result = redis.restart();
                let _ = events.send(Event::InstanceDone {
                    name: id,
                    result: result.map(|_| ()).map_err(|error| error.to_string()),
                    updated: None,
                });
            });
            return;
        }
        if let Some(mysql) = entry.mysql.clone() {
            let events = self.events.clone();
            let options = self.settings.databases.clone();
            let mut instance = entry.instance.clone();
            self.instances[index].busy = Some("Restarting".to_owned());
            self.instances[index].started_ms = Some(now_ms());
            let id = name.to_owned();
            std::thread::spawn(move || {
                let mut server = lock(&mysql);
                server.stop();
                let result = server.start(&mut instance, &options);
                drop(server);
                let _ = events.send(Event::InstanceDone {
                    name: id,
                    result: result.map(|_| ()).map_err(|error| error.to_string()),
                    updated: Some(instance),
                });
            });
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
        updated: Option<Instance>,
    ) {
        let Some(index) = self.instance_index(name) else {
            return;
        };
        let data = self.paths.data().to_path_buf();
        let entry = &mut self.instances[index];
        entry.busy = None;
        entry.disk_bytes = Some(folder_size(&entry.instance.data_folder(&data)));
        if let Some(instance) = updated
            && instance != entry.instance
        {
            entry.instance = instance;
            self.save_instances();
        }
        if let Err(message) = result {
            self.notify(
                NoticeLevel::Error,
                format!("{name} did not start. {message}"),
            );
        }
        if self.instances[index].is_running() {
            self.read_databases(name);
        } else {
            self.instances[index].databases.clear();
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
        let options = self.settings.databases.clone();
        let mut instance = entry.instance.clone();
        self.instances[index].busy = Some("Restarting".to_owned());
        self.instances[index].started_ms = Some(now_ms());
        let id = name.to_owned();
        std::thread::spawn(move || {
            let result = lock(&mysql).recover_root(&mut instance, &options);
            let worked = result.is_ok();
            let _ = events.send(Event::InstanceDone {
                name: id.clone(),
                result: result.map(|_| ()).map_err(|error| error.to_string()),
                updated: Some(instance),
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
    /// * `engine` - MySQL or Redis.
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
        let instance = Instance {
            name: name.to_owned(),
            engine,
            version: version.to_owned(),
            port,
            start_on_open,
            initialized: false,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
        };
        let entry = InstanceEntry::new(instance, &self.paths, self.clock());
        self.instances.push(entry);
        self.save_instances();
        self.rescan_installed();
        if is_installed(&self.paths.bin(), engine.component(), version) {
            self.start_instance(name);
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
        let (state, pid) = match &status {
            Some(status) => (process_state(&status.state), status.pid),
            None => (ProcessState::Stopped, None),
        };
        let instance = entry.instance.clone();
        let busy = entry.busy.clone();
        let started_ms = if state.is_up() {
            entry.started_ms
        } else {
            None
        };
        let disk_bytes = entry.disk_bytes;
        let log = match instance.engine {
            Engine::Mysql | Engine::Mariadb => error_log(&self.paths, &instance),
            Engine::Redis => redis_log(&self.paths, &instance),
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
        let backups = entry.backups.clone();
        InstanceView {
            instance,
            state,
            pid,
            disk_bytes,
            databases,
            busy,
            logs,
            backups,
            started_ms,
        }
    }
}
