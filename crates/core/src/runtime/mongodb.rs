//! Running a MongoDB instance (roadmap milestone 17).
//!
//! - First start: PenDevo creates the empty data folder; `mongod` makes its files there on
//!   its first run. `mongod.exe` runs under the supervisor with the generated `mongod.cfg`
//!   and counts as ready once `mongosh` gets an answer to `ping`.
//! - Stop: `db.adminCommand({ shutdown: 1 })` through `mongosh` (signed in as
//!   `pendevo_admin` when authentication is on), up to 30 s, then the job is terminated. A
//!   crashed instance is never restarted automatically.
//! - Authentication: off by default. Turning it on makes `pendevo_admin` (role `root`, a
//!   random password kept as a [`Secret`]) while the server still runs without it, then
//!   restarts with `security.authorization` enabled. A start with authentication on that
//!   finds no working `pendevo_admin` (switched on while stopped, or the user was deleted)
//!   starts once without it to make the user, then starts again with it. Turning it off only
//!   restarts; the users stay.
//! - Databases, users, sizes: `mongosh` scripts as `pendevo_admin`; users live in `admin`.
//!   Passwords reach `mongosh` through environment variables, never on a command line.
//! - Backups and import: `mongodump --archive --gzip` and `mongorestore` from MongoDB Database
//!   Tools, with the password in a temporary `--config` file.
//! - `mongosh` and the Database Tools are components of their own; [`install_newest`] fetches
//!   the newest one from the catalog the first time it is needed. `mongosh` runs with its
//!   own settings folder in `<data>\run\mongosh` (telemetry off), apart from the user's own.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::builds::newest_build;
use crate::catalog::download::Downloader;
use crate::catalog::install::{InstallError, Step, component_dir, install};
use crate::catalog::{Catalog, ComponentKind};
use crate::databases::admin::{ADMIN_USER, Access, validate_password};
use crate::databases::instance::Instance;
use crate::databases::mongodb::{
    self, AUTH_SOURCE, LIST_DATABASES_SCRIPT, NEW_PASSWORD_VARIABLE, PASSWORD_VARIABLE,
    SCRIPT_PRELUDE, SHUTDOWN_SCRIPT, SYSTEM_DATABASES, USER_VARIABLE,
};
use crate::databases::secret::{Secret, generate_password};
use crate::paths::Paths;
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{GracefulStop, Service, ServiceSpec, ServiceStatus};
use crate::runtime::env::Environment;
use crate::runtime::mysql::{DatabaseSize, parse_database_sizes};
use crate::runtime::oneshot::{self, OneShot, write_heading};
use crate::runtime::project::arguments;
use crate::runtime::temp_files::TempFile;
use crate::runtime::{RunError, STOP_EXTRA_WAIT};
use crate::services::mongodb::{mongod_log, write_mongod_cfg};

/// MongoDB must answer `ping` within this time; a recovery after a crash can take a while.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// How long MongoDB may take to exit after `shutdown`.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(30);
/// One readiness check may take this long (`mongosh` itself needs about a second).
const PING_TIMEOUT: Duration = Duration::from_secs(20);
/// One script may take this long.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// A dump or an import of one database may take this long.
const DUMP_TIMEOUT: Duration = Duration::from_secs(4 * 60 * 60);

/// What `mongosh` prints when a user name or password is refused.
const AUTHENTICATION_FAILED: &str = "Authentication failed";

/// The files `mongod` writes into a data folder it has used; any of them means the folder
/// holds MongoDB data.
const DATA_FILES: [&str; 3] = ["storage.bson", "WiredTiger", "mongod.lock"];

/// Makes the names of temporary files unique within this run.
static FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One MongoDB instance's server process.
pub struct MongodbServer {
    paths: Paths,
    clock: Arc<dyn Clock>,
    service: Option<Arc<Service>>,
}

impl std::fmt::Debug for MongodbServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MongodbServer")
            .field("status", &self.status())
            .finish()
    }
}

impl MongodbServer {
    /// Creates a stopped server.
    ///
    /// * `paths` - the app folders.
    /// * `clock` - the clock for start timeouts.
    pub fn new(paths: &Paths, clock: Arc<dyn Clock>) -> MongodbServer {
        MongodbServer {
            paths: paths.clone(),
            clock,
            service: None,
        }
    }

    /// Returns the server's status, or `None` before its first start.
    pub fn status(&self) -> Option<ServiceStatus> {
        self.service.as_ref().map(|service| service.status())
    }

    /// Returns the supervised service, once started.
    pub fn service(&self) -> Option<&Arc<Service>> {
        self.service.as_ref()
    }

    /// Returns whether the server is running now.
    pub fn is_running(&self) -> bool {
        self.status()
            .is_some_and(|status| status.state.kind() == StateKind::Running)
    }

    /// Starts the instance, creating its data folder on the first start, and with
    /// authentication on making sure `pendevo_admin` signs in. The caller saves the instance
    /// afterwards: `initialized` and `admin_password` may change.
    ///
    /// * `instance` - the instance.
    ///
    /// Returns the status once it answers, or why it did not start.
    pub fn start(&mut self, instance: &mut Instance) -> Result<ServiceStatus, RunError> {
        self.start_reporting(instance, &|| {})
    }

    /// Starts the instance as [`MongodbServer::start`] does, and says when the first start
    /// has made the data folder, so the instance's status can go from Initializing to Starting.
    ///
    /// * `instance` - the instance.
    /// * `data_folder_made` - called once the data folder is made, before the server starts.
    ///
    /// Returns the status once it answers, or why it did not start.
    pub fn start_reporting(
        &mut self,
        instance: &mut Instance,
        data_folder_made: &dyn Fn(),
    ) -> Result<ServiceStatus, RunError> {
        if let Some(status) = self.status()
            && matches!(
                status.state.kind(),
                StateKind::Running | StateKind::Starting
            )
        {
            return Ok(status);
        }
        if !instance.config.auth {
            return self.start_as_configured(instance, data_folder_made);
        }
        if instance.admin_password.is_some() {
            let status = self.start_as_configured(instance, data_folder_made)?;
            match check_admin(&self.paths, instance) {
                Ok(()) => return Ok(status),
                Err(error) if is_authentication_failure(&error) => {
                    tracing::warn!(
                        "{}: pendevo_admin could not sign in; it is made again ({error})",
                        instance.name
                    );
                    self.stop();
                }
                Err(error) => {
                    self.stop();
                    return Err(error);
                }
            }
        }
        // Authentication is on but pendevo_admin is missing (or its password is not the
        // stored one): the server runs once without authentication to make it.
        let mut open = instance.clone();
        open.config.auth = false;
        self.start_as_configured(&mut open, data_folder_made)?;
        instance.initialized = open.initialized;
        let made = ensure_admin_user(&self.paths, &mut open);
        instance.admin_password = open.admin_password.clone();
        self.stop();
        made?;
        let status = self.start_as_configured(instance, &|| {})?;
        if let Err(error) = check_admin(&self.paths, instance) {
            self.stop();
            return Err(error);
        }
        Ok(status)
    }

    /// Turns authentication on or off and restarts a running instance with it (2.8m). On:
    /// while the server still runs without authentication, `pendevo_admin` is made (or gets
    /// its stored password again) before the restart; a stopped instance makes it on its next
    /// start. Off: only the restart; every user stays. The caller saves the instance
    /// afterwards.
    ///
    /// * `instance` - the instance.
    /// * `on` - whether authentication should be on.
    ///
    /// Returns the status after the restart, or `None` when the instance was stopped.
    pub fn set_authentication(
        &mut self,
        instance: &mut Instance,
        on: bool,
    ) -> Result<Option<ServiceStatus>, RunError> {
        let running = self.is_running();
        if instance.config.auth == on {
            return Ok(self.status().filter(|_| running));
        }
        if on && running {
            ensure_admin_user(&self.paths, instance)?;
        }
        instance.config.auth = on;
        if !running {
            return Ok(None);
        }
        self.stop();
        self.start(instance).map(Some)
    }

    /// Takes over a running MongoDB left from an earlier PenDevo session (Re-attach). Its
    /// later stop is graceful, as for one PenDevo started.
    ///
    /// * `instance` - the instance; it must be initialized.
    /// * `pid` - the running `mongod.exe`.
    ///
    /// Returns the status (Running), or why the process could not be taken over.
    pub fn adopt(&mut self, instance: &Instance, pid: u32) -> Result<ServiceStatus, RunError> {
        let cfg = write_mongod_cfg(&self.paths, instance)?;
        let spec = self.spec(instance, &cfg)?;
        let service = Service::new(spec, Arc::clone(&self.clock));
        let status = service
            .adopt(pid)
            .map_err(|error| RunError::ServiceFailed {
                service: service_label(&self.paths, instance),
                reason: format!("could not be re-attached ({error})"),
                log: mongod_log(&self.paths, instance),
                log_tail: Vec::new(),
            })?;
        self.service = Some(service);
        Ok(status)
    }

    /// Stops the instance gracefully and waits until it has exited and its port is free.
    pub fn stop(&self) -> Option<ServiceStatus> {
        let service = self.service.as_ref()?;
        service.stop().ok()?;
        // Another thread may already be stopping it; wait for that stop too.
        Some(service.wait_while_stopping(SHUTDOWN_WAIT + STOP_EXTRA_WAIT))
    }

    /// Starts `mongod` with the instance's config as it is (authentication as set), creating
    /// the data folder when it is new, and waits until it answers `ping`.
    ///
    /// * `instance` - the instance; `initialized` is set once it answered.
    /// * `data_folder_made` - called once the data folder is made.
    fn start_as_configured(
        &mut self,
        instance: &mut Instance,
        data_folder_made: &dyn Fn(),
    ) -> Result<ServiceStatus, RunError> {
        let cfg = write_mongod_cfg(&self.paths, instance)?;
        let data_folder = instance.data_folder(self.paths.data());
        crate::runtime::discard_half_made(&data_folder, instance.initialized)?;
        let mut made_now = false;
        if !instance.initialized && !holds_mongodb_data(&data_folder) {
            if !is_empty_folder(&data_folder) {
                return Err(RunError::Database {
                    message: format!(
                        "{} is not empty and holds no MongoDB data. Empty it or pick another instance name.",
                        data_folder.display()
                    ),
                });
            }
            crate::runtime::initialize_marked(&instance.name, &data_folder, || {
                std::fs::create_dir_all(&data_folder).map_err(|source| RunError::Io {
                    action: "create",
                    path: data_folder.clone(),
                    source,
                })
            })?;
            data_folder_made();
            made_now = true;
        }
        let spec = self.spec(instance, &cfg)?;
        let service = Service::new(spec, Arc::clone(&self.clock));
        self.service = Some(Arc::clone(&service));
        let label = service_label(&self.paths, instance);
        let result = if made_now {
            service.start_after_initializing()
        } else {
            service.start()
        };
        let mut ready = false;
        if let Ok(status) = &result
            && status.state.kind() == StateKind::Running
        {
            ready = wait_until_ready(&self.paths, instance, &service);
            if !ready {
                let _ = service.stop();
            }
        }
        let status = result?;
        if status.state.kind() == StateKind::Running && !ready {
            return Err(RunError::ServiceFailed {
                service: label,
                reason: "did not answer in time".to_owned(),
                log: mongod_log(&self.paths, instance),
                log_tail: Vec::new(),
            });
        }
        if status.state.kind() != StateKind::Running {
            let mut reason = status.state.kind().to_string();
            if let crate::process::state::ServiceState::Crashed { reason: crash, .. } =
                &status.state
            {
                reason = crash.to_string();
            }
            return Err(RunError::ServiceFailed {
                service: label,
                reason,
                log: mongod_log(&self.paths, instance),
                log_tail: Vec::new(),
            });
        }
        instance.initialized = true;
        Ok(status)
    }

    fn spec(&self, instance: &Instance, cfg: &Path) -> Result<ServiceSpec, RunError> {
        let bin = mongod_bin(&self.paths, instance);
        let graceful = GracefulStop {
            program: mongosh_program(&self.paths)?,
            command_line: arguments(&[
                connection_uri(instance),
                "--quiet".to_owned(),
                "--norc".to_owned(),
                "--eval".to_owned(),
                SHUTDOWN_SCRIPT.to_owned(),
            ]),
            environment: shell_environment(&self.paths, instance)?.to_list(),
            wait: SHUTDOWN_WAIT,
        };
        Ok(ServiceSpec {
            name: service_label(&self.paths, instance),
            program: bin.join("mongod.exe"),
            command_line: arguments(&["--config".to_owned(), cfg.display().to_string()]),
            working_dir: bin.clone(),
            environment: Environment::from_system().to_list(),
            log_file: self
                .paths
                .instance_logs(&instance.name)
                .join("mongod-console.log"),
            ports: vec![instance.port],
            ipv6_optional: false,
            ready_port: Some(instance.port),
            start_timeout: START_TIMEOUT,
            auto_restart: false,
            graceful_stop: Some(graceful),
            terminal: None,
        })
    }
}

/// Returns "MongoDB 8.0.38 (mongodb-8.0)" for messages.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn service_label(paths: &Paths, instance: &Instance) -> String {
    let version =
        crate::builds::version_of_pin(&paths.bin(), instance.engine.component(), &instance.version);
    format!("MongoDB {version} ({})", instance.name)
}

/// Returns the `bin` folder of the instance's MongoDB build.
fn mongod_bin(paths: &Paths, instance: &Instance) -> PathBuf {
    component_dir(&paths.bin(), instance.engine.component(), &instance.version).join("bin")
}

/// Returns whether a data folder holds files `mongod` made.
fn holds_mongodb_data(folder: &Path) -> bool {
    DATA_FILES.iter().any(|name| folder.join(name).exists())
}

fn is_empty_folder(folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => true,
    }
}

/// Returns the URI `mongosh` connects with: the instance's `admin` database on 127.0.0.1,
/// without a user (scripts sign in themselves).
///
/// * `instance` - the instance.
pub fn connection_uri(instance: &Instance) -> String {
    format!(
        "mongodb://127.0.0.1:{}/{AUTH_SOURCE}?directConnection=true&serverSelectionTimeoutMS=10000&appName=PenDevo",
        instance.port.0
    )
}

/// Returns the folder of the newest installed build of MongoDB Shell or MongoDB Database
/// Tools, or `None` when there is none.
///
/// * `paths` - the app folders.
/// * `kind` - [`ComponentKind::Mongosh`] or [`ComponentKind::MongodbTools`].
pub fn installed_client(paths: &Paths, kind: ComponentKind) -> Option<PathBuf> {
    newest_build(&paths.bin(), kind).map(|build| build.folder)
}

/// Makes sure MongoDB Shell or MongoDB Database Tools are installed: when no build is there,
/// the newest release of the catalog is downloaded and installed (the user's click on Start,
/// Back up or Import is the user action).
///
/// * `paths` - the app folders.
/// * `catalog` - the catalog.
/// * `kind` - [`ComponentKind::Mongosh`] or [`ComponentKind::MongodbTools`].
/// * `downloader` - the HTTPS client.
/// * `progress` - told each step of the install, with the bytes while downloading.
/// * `cancel` - set to `true` to stop the install; nothing is left behind.
///
/// Returns the build folder.
pub fn install_newest(
    paths: &Paths,
    catalog: &Catalog,
    kind: ComponentKind,
    downloader: &Downloader,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<PathBuf, InstallError> {
    if let Some(folder) = installed_client(paths, kind) {
        return Ok(folder);
    }
    let Some(release) = catalog.releases(kind).into_iter().next() else {
        return Err(InstallError::NotInstalled {
            kind,
            version: "(none in the catalog)".to_owned(),
        });
    };
    let build = install(
        downloader,
        release,
        &paths.bin(),
        &paths.downloads(),
        progress,
        cancel,
    )?;
    Ok(build.folder)
}

/// Returns `mongosh.exe` of the newest installed MongoDB Shell.
fn mongosh_program(paths: &Paths) -> Result<PathBuf, RunError> {
    match installed_client(paths, ComponentKind::Mongosh) {
        Some(folder) => Ok(folder.join("bin").join("mongosh.exe")),
        None => Err(RunError::Database {
            message: "MongoDB Shell (mongosh) is not installed. PenDevo needs it to start, stop and manage MongoDB; install it in Components › MongoDB.".to_owned(),
        }),
    }
}

/// Returns the `bin` folder of the newest installed MongoDB Database Tools.
fn tools_bin(paths: &Paths) -> Result<PathBuf, RunError> {
    match installed_client(paths, ComponentKind::MongodbTools) {
        Some(folder) => Ok(folder.join("bin")),
        None => Err(RunError::Database {
            message: "MongoDB Database Tools are not installed. PenDevo needs them for backups and imports; install them in Components › MongoDB.".to_owned(),
        }),
    }
}

/// Returns PenDevo's own settings folder for `mongosh`, `<data>\run\mongosh`, with a user
/// config that turns telemetry off. `mongosh` keeps its logs there too, apart from the
/// user's own `mongosh`.
fn shell_home(paths: &Paths) -> Result<PathBuf, RunError> {
    let home = paths.run().join("mongosh");
    let config_folder = home.join("Roaming").join("mongodb").join("mongosh");
    let config = config_folder.join("config");
    if !config.is_file() {
        write(&config, "{\"enableTelemetry\":false}")?;
    }
    let local = home.join("Local");
    std::fs::create_dir_all(&local).map_err(|source| RunError::Io {
        action: "create",
        path: local,
        source,
    })?;
    Ok(home)
}

/// The environment of `mongosh`: its own settings folder and, with authentication on,
/// PenDevo's admin user and password for [`SCRIPT_PRELUDE`] and [`SHUTDOWN_SCRIPT`].
///
/// * `paths` - the app folders.
/// * `instance` - the instance; its `config.auth` says whether the server asks for a user.
fn shell_environment(paths: &Paths, instance: &Instance) -> Result<Environment, RunError> {
    let home = shell_home(paths)?;
    let mut environment = Environment::from_system();
    environment.set("APPDATA", home.join("Roaming"));
    environment.set("LOCALAPPDATA", home.join("Local"));
    environment.remove(USER_VARIABLE);
    environment.remove(PASSWORD_VARIABLE);
    environment.remove(NEW_PASSWORD_VARIABLE);
    if instance.config.auth {
        environment.set(USER_VARIABLE, ADMIN_USER);
        environment.set(PASSWORD_VARIABLE, admin_password(instance)?);
    }
    Ok(environment)
}

/// Waits until `mongosh` gets an answer to `ping`. `ping` needs no user, so it works with
/// authentication on before PenDevo signs in.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
/// * `service` - the server; the wait ends early when it is no longer running.
///
/// Returns `true` once it answers.
fn wait_until_ready(paths: &Paths, instance: &Instance, service: &Service) -> bool {
    let deadline = std::time::Instant::now() + START_TIMEOUT;
    let output = paths.run().join(format!("{}-ready.out", instance.name));
    let (Ok(program), Ok(environment)) =
        (mongosh_program(paths), shell_environment(paths, instance))
    else {
        return false;
    };
    loop {
        let command = OneShot {
            program: program.clone(),
            command_line: arguments(&[
                connection_uri(instance),
                "--quiet".to_owned(),
                "--norc".to_owned(),
                "--eval".to_owned(),
                "db.runCommand({ ping: 1 }).ok".to_owned(),
            ]),
            working_dir: paths.run(),
            environment: environment.to_list(),
            log_file: output.clone(),
            timeout: PING_TIMEOUT,
        };
        let _ = std::fs::remove_file(&output);
        let code = oneshot::run(&command, None);
        let answer = std::fs::read_to_string(&output).unwrap_or_default();
        let _ = std::fs::remove_file(&output);
        if matches!(code, Ok(0)) && answer.trim() == "1" {
            return true;
        }
        let running = service.status().state.kind() == StateKind::Running;
        if !running || std::time::Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Runs a script on a running instance through `mongosh`. With authentication on it signs in
/// as `pendevo_admin` first ([`SCRIPT_PRELUDE`]). The script goes through a temporary file.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `script` - JavaScript; `db` is the `admin` database.
/// * `secrets` - environment variables the script reads, such as a new user's password.
///
/// Returns what the script printed.
pub fn run_script(
    paths: &Paths,
    instance: &Instance,
    script: &str,
    secrets: &[(&str, &str)],
) -> Result<String, RunError> {
    let number = FILE_COUNTER.fetch_add(1, Ordering::SeqCst);
    let stem = format!("{}-script-{}-{number}", instance.name, std::process::id());
    let script_file = TempFile::new(paths.run().join(format!("{stem}.js")));
    let output_file = TempFile::new(paths.run().join(format!("{stem}.out")));
    let _ = std::fs::remove_file(output_file.path());
    write(script_file.path(), &format!("{SCRIPT_PRELUDE}{script}"))?;
    let mut environment = shell_environment(paths, instance)?;
    for (name, value) in secrets {
        environment.set(name, *value);
    }
    let command = OneShot {
        program: mongosh_program(paths)?,
        command_line: arguments(&[
            connection_uri(instance),
            "--quiet".to_owned(),
            "--norc".to_owned(),
            "--file".to_owned(),
            script_file.path().display().to_string(),
        ]),
        working_dir: paths.run(),
        environment: environment.to_list(),
        log_file: output_file.path().to_path_buf(),
        timeout: SCRIPT_TIMEOUT,
    };
    let result = oneshot::run(&command, None);
    drop(script_file);
    let output = std::fs::read_to_string(output_file.path()).unwrap_or_default();
    drop(output_file);
    let code = result?;
    if code != 0 {
        return Err(RunError::Database {
            message: format!(
                "MongoDB {} refused the command: {}",
                instance.name,
                output.trim()
            ),
        });
    }
    Ok(output)
}

/// Returns whether an error says that `pendevo_admin` could not sign in.
fn is_authentication_failure(error: &RunError) -> bool {
    match error {
        RunError::Database { message } => message.contains(AUTHENTICATION_FAILED),
        _ => false,
    }
}

/// Checks that `pendevo_admin` signs in with its stored password.
fn check_admin(paths: &Paths, instance: &Instance) -> Result<(), RunError> {
    if instance.admin_password.is_none() {
        return Err(RunError::Database {
            message: format!(
                "{AUTHENTICATION_FAILED}: {} has no pendevo_admin password yet.",
                instance.name
            ),
        });
    }
    run_script(
        paths,
        instance,
        "db.runCommand({ connectionStatus: 1 });\n",
        &[],
    )
    .map(|_| ())
}

/// Makes `pendevo_admin` (role `root` in `admin`) on a running instance, or gives it the
/// stored password again when it is there. A password is generated and stored the first
/// time. The caller saves the instance afterwards.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance; `config.auth` says whether the server asks for a
///   user now (with it on, `pendevo_admin` must already sign in).
pub fn ensure_admin_user(paths: &Paths, instance: &mut Instance) -> Result<(), RunError> {
    if instance.admin_password.is_none() {
        let password = generate_password().map_err(|error| RunError::Database {
            message: format!("Cannot generate a password: {error}"),
        })?;
        instance.admin_password = Some(protect(&password)?);
    }
    let password = admin_password(instance)?;
    run_script(
        paths,
        instance,
        &mongodb::admin_user_script(),
        &[(NEW_PASSWORD_VARIABLE, &password)],
    )?;
    Ok(())
}

/// Lists the databases of a running instance, without MongoDB's own.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
///
/// Returns the databases by name, with the bytes their collections and indexes take on disk
/// (`dbStats`).
pub fn list_databases(paths: &Paths, instance: &Instance) -> Result<Vec<DatabaseSize>, RunError> {
    let output = run_script(paths, instance, LIST_DATABASES_SCRIPT, &[])?;
    Ok(parse_database_sizes(&output))
}

/// Creates a database with its marker collection
/// ([`MARKER_COLLECTION`](crate::databases::mongodb::MARKER_COLLECTION)).
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `name` - the database name.
pub fn create_database(paths: &Paths, instance: &Instance, name: &str) -> Result<(), RunError> {
    let script = mongodb::create_database_script(name).map_err(invalid)?;
    let exists = list_databases(paths, instance)?
        .iter()
        .any(|database| database.name == name);
    if exists {
        return Err(RunError::Database {
            message: format!("{} already has a database named {name}.", instance.name),
        });
    }
    run_script(paths, instance, &script, &[]).map(|_| ())
}

/// Drops a database with everything in it.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `name` - the database name.
pub fn drop_database(paths: &Paths, instance: &Instance, name: &str) -> Result<(), RunError> {
    let script = mongodb::drop_database_script(name).map_err(invalid)?;
    run_script(paths, instance, &script, &[]).map(|_| ())
}

/// Creates a user in `admin` with `readWrite` on the chosen databases, or
/// `readWriteAnyDatabase` for all databases.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `user` - the user name.
/// * `password` - its password.
/// * `access` - the databases it may use.
pub fn create_user(
    paths: &Paths,
    instance: &Instance,
    user: &str,
    password: &str,
    access: &Access,
) -> Result<(), RunError> {
    validate_password(password).map_err(invalid)?;
    let script = mongodb::create_user_script(user, access).map_err(invalid)?;
    run_script(
        paths,
        instance,
        &script,
        &[(NEW_PASSWORD_VARIABLE, password)],
    )
    .map(|_| ())
}

/// Gives a user other databases (Edit access).
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `user` - the user name.
/// * `access` - the databases it may use from now on.
pub fn change_access(
    paths: &Paths,
    instance: &Instance,
    user: &str,
    access: &Access,
) -> Result<(), RunError> {
    let script = mongodb::change_access_script(user, access).map_err(invalid)?;
    run_script(paths, instance, &script, &[]).map(|_| ())
}

/// Sets a user's password (Reset password).
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `user` - the user name.
/// * `password` - the new password.
pub fn reset_password(
    paths: &Paths,
    instance: &Instance,
    user: &str,
    password: &str,
) -> Result<(), RunError> {
    validate_password(password).map_err(invalid)?;
    let script = mongodb::reset_password_script(user).map_err(invalid)?;
    run_script(
        paths,
        instance,
        &script,
        &[(NEW_PASSWORD_VARIABLE, password)],
    )
    .map(|_| ())
}

/// Deletes a user.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `user` - the user name.
pub fn delete_user(paths: &Paths, instance: &Instance, user: &str) -> Result<(), RunError> {
    let script = mongodb::delete_user_script(user).map_err(invalid)?;
    run_script(paths, instance, &script, &[]).map(|_| ())
}

/// Turns a refused name or password into a runtime error.
fn invalid(error: crate::databases::admin::InvalidInput) -> RunError {
    RunError::Database { message: error.0 }
}

/// Returns `<data>\logs\instances\<instance>\import.log`, where the output of `mongodump` and
/// `mongorestore` is kept.
pub fn import_log(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_logs(&instance.name).join("import.log")
}

/// The arguments that connect a Database Tool to the instance: host and port, and with
/// authentication on `pendevo_admin` with its password in a temporary `--config` file.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
///
/// Returns the arguments and the config file, which must live until the tool has ended.
fn tool_connection(
    paths: &Paths,
    instance: &Instance,
) -> Result<(Vec<String>, Option<TempFile>), RunError> {
    let mut list = vec![
        "--host=127.0.0.1".to_owned(),
        format!("--port={}", instance.port.0),
    ];
    if !instance.config.auth {
        return Ok((list, None));
    }
    let password = admin_password(instance)?;
    let number = FILE_COUNTER.fetch_add(1, Ordering::SeqCst);
    let config = TempFile::new(paths.run().join(format!(
        "{}-tools-{}-{number}.yaml",
        instance.name,
        std::process::id()
    )));
    write(config.path(), &tool_config_text(&password))?;
    list.push(format!("--username={ADMIN_USER}"));
    list.push(format!("--authenticationDatabase={AUTH_SOURCE}"));
    list.push(format!("--config={}", config.path().display()));
    Ok((list, Some(config)))
}

/// Returns the YAML of a Database Tools `--config` file that holds a password.
///
/// * `password` - the password.
fn tool_config_text(password: &str) -> String {
    // A JSON string is a valid double-quoted YAML string.
    format!(
        "password: {}\n",
        serde_json::Value::String(password.to_owned())
    )
}

/// The environment of the Database Tools: the user's own; the password goes in the
/// `--config` file.
fn tool_environment() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    Environment::from_system().to_list()
}

/// Backs up one database with `mongodump --archive --gzip` into `target`
/// (`<db>-<date>.archive.gz`). The archive is written as `.part` first and renamed when
/// complete, so a backup file is never half written.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - the database to back up.
/// * `target` - the `.archive.gz` file to write.
/// * `cancel` - set to `true` to stop `mongodump`.
pub fn dump_database(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    target: &Path,
    cancel: &AtomicBool,
) -> Result<(), RunError> {
    mongodb::validate_database_name(database).map_err(invalid)?;
    let tools = tools_bin(paths)?;
    let number = FILE_COUNTER.fetch_add(1, Ordering::SeqCst);
    let output_file = TempFile::new(paths.run().join(format!(
        "{}-dump-{}-{number}.out",
        instance.name,
        std::process::id()
    )));
    let _ = std::fs::remove_file(output_file.path());
    let partial = crate::databases::backup::partial_path(target);
    let _ = std::fs::remove_file(&partial);
    if let Some(folder) = target.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let (mut list, config) = tool_connection(paths, instance)?;
    list.push(format!("--db={database}"));
    list.push(format!("--archive={}", partial.display()));
    list.push("--gzip".to_owned());
    let command = OneShot {
        program: tools.join("mongodump.exe"),
        command_line: arguments(&list),
        working_dir: paths.run(),
        environment: tool_environment(),
        log_file: output_file.path().to_path_buf(),
        timeout: DUMP_TIMEOUT,
    };
    let result = oneshot::run(&command, Some(cancel));
    drop(config);
    let output = std::fs::read_to_string(output_file.path()).unwrap_or_default();
    drop(output_file);
    let code = match result {
        Ok(code) => code,
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            return Err(error.into());
        }
    };
    if code != 0 {
        let _ = std::fs::remove_file(&partial);
        return Err(RunError::Database {
            message: format!(
                "mongodump could not back up {database} on {}: {}",
                instance.name,
                last_lines(&output, 3)
            ),
        });
    }
    std::fs::rename(&partial, target).map_err(|source| RunError::Io {
        action: "rename the backup to",
        path: target.to_path_buf(),
        source,
    })
}

/// What kind of dump an import reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DumpKind {
    /// A `mongodump --archive` file, gzipped (`.archive.gz`, PenDevo's backups) or not
    /// (`.archive`).
    Archive { gzip: bool },
    /// A `.zip` of a `mongodump` folder (`<db>\<collection>.bson` and its metadata).
    ZippedFolder,
}

impl DumpKind {
    /// Returns the kind of a file from its name, or `None` for files Import does not read.
    ///
    /// * `path` - the file.
    pub fn of(path: &Path) -> Option<DumpKind> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        if name.ends_with(".archive.gz") || name.ends_with(".gz") {
            Some(DumpKind::Archive { gzip: true })
        } else if name.ends_with(".archive") {
            Some(DumpKind::Archive { gzip: false })
        } else if name.ends_with(".zip") {
            Some(DumpKind::ZippedFolder)
        } else {
            None
        }
    }
}

/// What an import reads and how it reports.
pub struct ImportInput {
    /// The dump.
    pub file: PathBuf,
    pub kind: DumpKind,
    /// Drop all collections first (dialog 2.7): the database is emptied before the import.
    pub drop_first: bool,
    /// Bytes of `file` read so far.
    pub read_bytes: Arc<AtomicU64>,
    /// Called now and then while the file is read.
    pub on_progress: Box<dyn FnMut(u64) + Send>,
}

/// Imports a dump into a database with `mongorestore`: every collection of the dump lands in
/// `database`, whatever database it came from (`--nsFrom`/`--nsTo`); MongoDB's own
/// databases in a dump are left out. It stops at the first error, as the SQL imports do.
/// The output goes to [`import_log`].
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - the target database.
/// * `input` - the file and the callbacks.
/// * `cancel` - set to `true` to stop.
pub fn import_dump(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    input: ImportInput,
    cancel: &Arc<AtomicBool>,
) -> Result<(), RunError> {
    mongodb::validate_database_name(database).map_err(invalid)?;
    let tools = tools_bin(paths)?;
    if input.drop_first {
        let script = mongodb::clear_database_script(database).map_err(invalid)?;
        run_script(paths, instance, &script, &[])?;
    }
    let log = import_log(paths, instance);
    write_heading(
        &log,
        &format!("Import into {database} from {}", input.file.display()),
    );
    let log_start = std::fs::metadata(&log)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    let (mut list, config) = tool_connection(paths, instance)?;
    list.push("--stopOnError".to_owned());
    match input.kind {
        DumpKind::Archive { gzip } => {
            list.push("--archive".to_owned());
            if gzip {
                list.push("--gzip".to_owned());
            }
            list.extend(archive_renames(database));
            let command = restore_command(&tools, &list, paths, &log);
            restore_streamed(&command, input, cancel, &log, log_start)?;
        }
        DumpKind::ZippedFolder => {
            let number = FILE_COUNTER.fetch_add(1, Ordering::SeqCst);
            let folder = TempFolder(paths.run().join(format!(
                "{}-import-{}-{number}",
                instance.name,
                std::process::id()
            )));
            let dump_root = folder.0.join("dump");
            unzip_folder(&input.file, &dump_root, cancel)?;
            let mut on_progress = input.on_progress;
            let size = std::fs::metadata(&input.file)
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            input.read_bytes.store(size, Ordering::Relaxed);
            on_progress(size);
            let found = find_database_folder(&folder.0)?;
            list.push(format!("--dir={}", found.parent.display()));
            if found.gzip {
                list.push("--gzip".to_owned());
            }
            list.extend(folder_renames(&found.name, database));
            let command = restore_command(&tools, &list, paths, &log);
            let code = oneshot::run(&command, Some(cancel))?;
            if code != 0 {
                return Err(restore_failed(&log, log_start));
            }
        }
    }
    drop(config);
    Ok(())
}

/// The `mongorestore` options that put every collection of an archive into `database` and
/// leave MongoDB's own databases out.
///
/// * `database` - the target database.
fn archive_renames(database: &str) -> Vec<String> {
    let mut list = Vec::new();
    for system in SYSTEM_DATABASES {
        list.push(format!("--nsExclude={system}.*"));
    }
    list.push("--nsFrom=$db$.$collection$".to_owned());
    list.push(format!("--nsTo={database}.$collection$"));
    list
}

/// The `mongorestore` options that put the collections of one database folder of a dump
/// into `database`.
///
/// * `source` - the database the folder holds.
/// * `database` - the target database.
fn folder_renames(source: &str, database: &str) -> Vec<String> {
    vec![
        format!("--nsInclude={source}.*"),
        format!("--nsFrom={source}.$collection$"),
        format!("--nsTo={database}.$collection$"),
    ]
}

/// Returns the `mongorestore` command with its output in the import log.
fn restore_command(tools: &Path, list: &[String], paths: &Paths, log: &Path) -> OneShot {
    OneShot {
        program: tools.join("mongorestore.exe"),
        command_line: arguments(list),
        working_dir: paths.run(),
        environment: tool_environment(),
        log_file: log.to_path_buf(),
        timeout: DUMP_TIMEOUT,
    }
}

/// Returns the error of a `mongorestore` that failed, with the last lines of its output.
fn restore_failed(log: &Path, log_start: u64) -> RunError {
    RunError::Database {
        message: format!(
            "mongorestore stopped the import: {} See {}.",
            log_tail_since(log, log_start),
            log.display()
        ),
    }
}

/// Runs `mongorestore --archive` with the dump streamed into its input, counting the bytes
/// for the progress.
fn restore_streamed(
    command: &OneShot,
    input: ImportInput,
    cancel: &Arc<AtomicBool>,
    log: &Path,
    log_start: u64,
) -> Result<(), RunError> {
    let feed_error: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let feeder_error = Arc::clone(&feed_error);
    let feeder_cancel = Arc::clone(cancel);
    let feed = Box::new(move |mut pipe: std::fs::File| {
        let ImportInput {
            file,
            read_bytes,
            mut on_progress,
            ..
        } = input;
        let opened = match std::fs::File::open(&file) {
            Ok(opened) => opened,
            Err(error) => {
                *crate::sync::lock(&feeder_error) =
                    Some(format!("Cannot open {}: {error}", file.display()));
                return;
            }
        };
        let mut reader = crate::databases::import::Counting::new(opened, Arc::clone(&read_bytes));
        let mut buffer = vec![0u8; 1024 * 1024];
        loop {
            if feeder_cancel.load(Ordering::SeqCst) {
                return;
            }
            let count = match reader.read(&mut buffer) {
                Ok(count) => count,
                Err(error) => {
                    *crate::sync::lock(&feeder_error) =
                        Some(format!("Cannot read {}: {error}", file.display()));
                    return;
                }
            };
            if count == 0 {
                break;
            }
            // A failed write means mongorestore has ended; its exit code tells why.
            if pipe.write_all(&buffer[..count]).is_err() {
                return;
            }
            on_progress(read_bytes.load(Ordering::Relaxed));
        }
        let _ = pipe.flush();
    });
    let result = oneshot::run_with_input(command, Some(cancel), feed);
    let code = result?;
    if code != 0 {
        return Err(restore_failed(log, log_start));
    }
    if let Some(message) = crate::sync::lock(&feed_error).take() {
        return Err(RunError::Database { message });
    }
    Ok(())
}

/// A temporary folder that is deleted with everything in it when the guard is dropped.
struct TempFolder(PathBuf);

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Unpacks a `.zip` into a folder; entries whose path would leave the folder are refused.
///
/// * `zip_path` - the archive.
/// * `target` - the folder to unpack into.
/// * `cancel` - stops the unpacking when `true`.
fn unzip_folder(zip_path: &Path, target: &Path, cancel: &AtomicBool) -> Result<(), RunError> {
    let failed = |message: String| RunError::Database { message };
    let file = std::fs::File::open(zip_path)
        .map_err(|error| failed(format!("Cannot open {}: {error}", zip_path.display())))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| {
        failed(format!(
            "{} is not a readable zip: {error}",
            zip_path.display()
        ))
    })?;
    for index in 0..archive.len() {
        if cancel.load(Ordering::SeqCst) {
            return Err(RunError::OneShot(oneshot::OneShotError::Cancelled));
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|error| failed(format!("Cannot read the zip: {error}")))?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(failed(format!(
                "{} holds an unsafe path; it was not imported.",
                zip_path.display()
            )));
        };
        let path = target.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|source| RunError::Io {
                action: "create",
                path: path.clone(),
                source,
            })?;
            continue;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut output = std::fs::File::create(&path).map_err(|source| RunError::Io {
            action: "write",
            path: path.clone(),
            source,
        })?;
        std::io::copy(&mut entry, &mut output).map_err(|source| RunError::Io {
            action: "unpack",
            path: path.clone(),
            source,
        })?;
    }
    Ok(())
}

/// The one database folder of an unpacked `mongodump` folder.
#[derive(Debug, PartialEq, Eq)]
struct DatabaseFolder {
    /// The folder that holds it, for `--dir`.
    parent: PathBuf,
    /// Its name: the database the dump came from.
    name: String,
    /// Whether its files are gzipped (`mongodump --gzip`).
    gzip: bool,
}

/// Finds the folder that holds the `.bson` files of one database in an unpacked dump,
/// leaving out MongoDB's own databases.
///
/// * `root` - the unpacked dump; the zip's content is in its `dump` folder.
///
/// Returns the folder, or a message when there is none or more than one.
fn find_database_folder(root: &Path) -> Result<DatabaseFolder, RunError> {
    let mut found = Vec::new();
    collect_database_folders(root, 0, &mut found);
    found.retain(|folder| !SYSTEM_DATABASES.contains(&folder.name.as_str()));
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(RunError::Database {
            message: "The zip holds no mongodump folder (no .bson files). Zip the folder mongodump made for one database.".to_owned(),
        }),
        count => Err(RunError::Database {
            message: format!(
                "The zip holds {count} databases; zip the mongodump folder of one database."
            ),
        }),
    }
}

/// Adds every folder under `folder` that directly holds `.bson` or `.bson.gz` files.
fn collect_database_folders(folder: &Path, depth: usize, found: &mut Vec<DatabaseFolder>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut has_bson = false;
    let mut gzip = false;
    let mut children = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            children.push(path);
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name == "oplog.bson" {
            continue;
        }
        if name.ends_with(".bson") {
            has_bson = true;
        } else if name.ends_with(".bson.gz") {
            has_bson = true;
            gzip = true;
        }
    }
    if has_bson && let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) {
        found.push(DatabaseFolder {
            parent: parent.to_path_buf(),
            name: name.to_string_lossy().into_owned(),
            gzip,
        });
    }
    if depth < 6 {
        for child in children {
            collect_database_folders(&child, depth + 1, found);
        }
    }
}

/// Returns the last lines a log got after `start`, joined into one line.
fn log_tail_since(log: &Path, start: u64) -> String {
    let text = std::fs::read(log).unwrap_or_default();
    let start = usize::try_from(start).unwrap_or(0).min(text.len());
    last_lines(&String::from_utf8_lossy(&text[start..]), 3)
}

/// Returns the last non-empty lines of a text, joined into one line.
fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let first = lines.len().saturating_sub(count);
    lines[first..].join(" ")
}

fn admin_password(instance: &Instance) -> Result<String, RunError> {
    let Some(secret) = &instance.admin_password else {
        return Err(RunError::Database {
            message: format!(
                "{} has no pendevo_admin password yet. Turn authentication on again in Config.",
                instance.name
            ),
        });
    };
    secret.reveal().map_err(|error| RunError::Database {
        message: format!(
            "Cannot read the stored pendevo_admin password of {} ({error}). It was saved by another Windows account.",
            instance.name
        ),
    })
}

fn protect(password: &str) -> Result<Secret, RunError> {
    Secret::protect(password).map_err(|error| RunError::Database {
        message: format!("Cannot encrypt the password with Windows DPAPI: {error}"),
    })
}

fn write(path: &Path, text: &str) -> Result<(), RunError> {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    std::fs::write(path, text).map_err(|source| RunError::Io {
        action: "write",
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-mongodb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn dumps_are_known_by_their_file_names() {
        assert_eq!(
            DumpKind::of(Path::new("shop-2026-12-04-0930.archive.gz")),
            Some(DumpKind::Archive { gzip: true })
        );
        assert_eq!(
            DumpKind::of(Path::new("C:\\x\\Shop.ARCHIVE")),
            Some(DumpKind::Archive { gzip: false })
        );
        assert_eq!(
            DumpKind::of(Path::new("dump.zip")),
            Some(DumpKind::ZippedFolder)
        );
        assert_eq!(DumpKind::of(Path::new("shop.sql")), None);
    }

    #[test]
    fn an_archive_lands_in_the_chosen_database_without_system_databases() {
        assert_eq!(
            archive_renames("shop_copy"),
            [
                "--nsExclude=admin.*",
                "--nsExclude=config.*",
                "--nsExclude=local.*",
                "--nsFrom=$db$.$collection$",
                "--nsTo=shop_copy.$collection$",
            ]
        );
        assert_eq!(
            folder_renames("shop", "shop_copy"),
            [
                "--nsInclude=shop.*",
                "--nsFrom=shop.$collection$",
                "--nsTo=shop_copy.$collection$",
            ]
        );
    }

    #[test]
    fn the_database_folder_of_a_dump_is_found() {
        let root = temp_folder("dump-folder");
        let shop = root.join("dump").join("dump").join("shop");
        std::fs::create_dir_all(&shop).unwrap();
        std::fs::write(shop.join("items.bson.gz"), "x").unwrap();
        std::fs::write(shop.join("items.metadata.json.gz"), "x").unwrap();
        let admin = root.join("dump").join("dump").join("admin");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(admin.join("system.users.bson"), "x").unwrap();
        std::fs::write(root.join("dump").join("dump").join("oplog.bson"), "x").unwrap();
        assert_eq!(
            find_database_folder(&root).unwrap(),
            DatabaseFolder {
                parent: root.join("dump").join("dump"),
                name: "shop".to_owned(),
                gzip: true,
            }
        );
        let blog = root.join("dump").join("dump").join("blog");
        std::fs::create_dir_all(&blog).unwrap();
        std::fs::write(blog.join("posts.bson"), "x").unwrap();
        let error = find_database_folder(&root).unwrap_err().to_string();
        assert!(error.contains("2 databases"), "{error}");
        let _ = std::fs::remove_dir_all(&root);

        // Files at the top of the zip: the database is named after the unpack folder.
        let root = temp_folder("dump-top");
        std::fs::create_dir_all(root.join("dump")).unwrap();
        std::fs::write(root.join("dump").join("items.bson"), "x").unwrap();
        let found = find_database_folder(&root).unwrap();
        assert_eq!(found.parent, root);
        assert_eq!(found.name, "dump");
        assert!(!found.gzip);
        let _ = std::fs::remove_dir_all(&root);

        let root = temp_folder("dump-empty");
        assert!(find_database_folder(&root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_tool_config_quotes_the_password() {
        assert_eq!(tool_config_text("a\"b:c"), "password: \"a\\\"b:c\"\n");
    }

    #[test]
    fn a_failed_sign_in_is_told_apart() {
        let failed = RunError::Database {
            message: "MongoDB x refused the command: MongoServerError: Authentication failed."
                .to_owned(),
        };
        assert!(is_authentication_failure(&failed));
        let other = RunError::Database {
            message: "MongoServerError: not authorized".to_owned(),
        };
        assert!(!is_authentication_failure(&other));
    }

    #[test]
    fn mongosh_connects_to_admin_on_loopback() {
        let instance: Instance = serde_json::from_str(
            r#"{"name":"mongodb-8.0","engine":"mongodb","version":"8.0.38","port":27018}"#,
        )
        .unwrap();
        assert_eq!(
            connection_uri(&instance),
            "mongodb://127.0.0.1:27018/admin?directConnection=true&serverSelectionTimeoutMS=10000&appName=PenDevo"
        );
    }
}
