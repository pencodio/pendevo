//! Running a MySQL instance (spec: "Instances", "MySQL" in Service-specific rules, "Root
//! password", "`pendevo_admin`").
//!
//! - First start: `mysqld --initialize-insecure` creates the data folder, then the server
//!   starts once with an `--init-file` that creates `pendevo_admin`; the file is deleted as
//!   soon as the server is up.
//! - Stop: `mysqladmin shutdown` as `pendevo_admin`, up to 20 s, then the job is
//!   terminated. A crashed instance is never restarted automatically.
//! - SQL runs through the instance's own `mysql` client as `pendevo_admin`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::catalog::ComponentKind;
use crate::catalog::install::component_dir;
use crate::databases::admin::{ADMIN_USER, first_start_init_file, root_recovery_init_file};
use crate::databases::instance::Instance;
use crate::databases::secret::{Secret, generate_password};
use crate::paths::Paths;
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{GracefulStop, Service, ServiceSpec, ServiceStatus};
use crate::runtime::RunError;
use crate::runtime::env::Environment;
use crate::runtime::oneshot::{self, OneShot, write_heading};
use crate::runtime::project::arguments;
use crate::services::mysql::write_my_ini;
use crate::services::slashed;
use crate::settings::DatabaseSettings;

/// MySQL must answer within this time (spec: MySQL 40 s).
const START_TIMEOUT: Duration = Duration::from_secs(40);
/// How long MySQL may take to exit after `mysqladmin shutdown`.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(20);
/// `--initialize-insecure` may take this long on a slow disk.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// One SQL batch may take this long.
const SQL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// A dump of one database may take this long.
const DUMP_TIMEOUT: Duration = Duration::from_secs(4 * 60 * 60);

/// Makes the names of temporary SQL files unique within this run.
static SQL_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Which one-time init file the next start uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitFile {
    None,
    /// Creates `pendevo_admin` (first start).
    FirstStart,
    /// Also resets root's password to empty (forgotten root password).
    RootRecovery,
}

/// One MySQL instance's server process.
pub struct MysqlServer {
    paths: Paths,
    clock: Arc<dyn Clock>,
    service: Option<Arc<Service>>,
}

impl std::fmt::Debug for MysqlServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MysqlServer")
            .field("status", &self.status())
            .finish()
    }
}

impl MysqlServer {
    /// Creates a stopped server.
    ///
    /// * `paths` - the app folders.
    /// * `clock` - the clock for start timeouts.
    pub fn new(paths: &Paths, clock: Arc<dyn Clock>) -> MysqlServer {
        MysqlServer {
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

    /// Starts the instance, creating its data folder and `pendevo_admin` on the first start.
    /// The caller saves the instance afterwards: `initialized` and `admin_password` change.
    ///
    /// * `instance` - the instance.
    /// * `options` - Settings → Database instances.
    ///
    /// Returns the status once Running, or why it did not start.
    pub fn start(
        &mut self,
        instance: &mut Instance,
        options: &DatabaseSettings,
    ) -> Result<ServiceStatus, RunError> {
        if let Some(status) = self.status()
            && matches!(
                status.state.kind(),
                StateKind::Running | StateKind::Starting
            )
        {
            return Ok(status);
        }
        let init = if instance.initialized {
            InitFile::None
        } else {
            InitFile::FirstStart
        };
        self.start_with(instance, options, init)
    }

    /// Restarts the instance once with a one-time init file that resets root's password to
    /// empty (spec: "if forgotten, PenDevo restarts the instance once with a one-time
    /// `--init-file` that resets root to empty, then deletes the file").
    ///
    /// * `instance` - the instance; its stored root password is cleared.
    /// * `options` - Settings → Database instances.
    ///
    /// Returns the status once Running again.
    pub fn recover_root(
        &mut self,
        instance: &mut Instance,
        options: &DatabaseSettings,
    ) -> Result<ServiceStatus, RunError> {
        self.stop();
        let status = self.start_with(instance, options, InitFile::RootRecovery)?;
        instance.root_password = None;
        Ok(status)
    }

    /// Stops the instance gracefully and waits until it has exited and its port is free.
    pub fn stop(&self) -> Option<ServiceStatus> {
        let service = self.service.as_ref()?;
        service.stop().ok()
    }

    fn start_with(
        &mut self,
        instance: &mut Instance,
        options: &DatabaseSettings,
        init: InitFile,
    ) -> Result<ServiceStatus, RunError> {
        let my_ini = write_my_ini(&self.paths, instance, options)?;
        let data_folder = instance.data_folder(self.paths.data());
        if !instance.initialized && is_empty_folder(&data_folder) {
            self.initialize(instance, &my_ini)?;
        }
        if instance.admin_password.is_none() {
            let password = generate_password().map_err(|error| RunError::Database {
                message: format!("Cannot generate a password: {error}"),
            })?;
            instance.admin_password = Some(protect(&password)?);
        }
        let mut init = init;
        if !instance.initialized && init == InitFile::None {
            init = InitFile::FirstStart;
        }
        let init_file = match init {
            InitFile::None => None,
            InitFile::FirstStart | InitFile::RootRecovery => {
                let password = admin_password(instance)?;
                let text = if init == InitFile::FirstStart {
                    first_start_init_file(&password)
                } else {
                    root_recovery_init_file(&password)
                }
                .map_err(|error| RunError::Database { message: error.0 })?;
                let path = self.paths.run().join(format!("{}-init.sql", instance.name));
                write(&path, &text)?;
                Some(path)
            }
        };
        let spec = self.spec(instance, &my_ini, init_file.as_deref())?;
        let service = Service::new(spec, Arc::clone(&self.clock));
        self.service = Some(Arc::clone(&service));
        let result = service.start();
        let mut ready = false;
        if let Ok(status) = &result
            && status.state.kind() == StateKind::Running
        {
            ready = wait_for_greeting(instance.port, &service);
            if !ready {
                let _ = service.stop();
            }
        }
        // MySQL greets clients only after it ran the init file, so it can go now. It is
        // deleted on every outcome: a password never stays on disk.
        if let Some(path) = &init_file {
            remove_init_file(path);
        }
        let status = result?;
        if status.state.kind() == StateKind::Running && !ready {
            return Err(RunError::ServiceFailed {
                service: format!("MySQL {}", instance.name),
                reason: "did not become ready in time".to_owned(),
                log: error_log(&self.paths, instance),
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
                service: format!("MySQL {}", instance.name),
                reason,
                log: error_log(&self.paths, instance),
                log_tail: Vec::new(),
            });
        }
        instance.initialized = true;
        Ok(status)
    }

    /// Runs `mysqld --initialize-insecure` into an empty data folder.
    fn initialize(&self, instance: &Instance, my_ini: &Path) -> Result<(), RunError> {
        let log = self
            .paths
            .instance_logs(&instance.name)
            .join("mysql-initialize.log");
        write_heading(&log, "mysqld --initialize-insecure");
        let command = OneShot {
            program: mysql_bin(&self.paths, instance).join("mysqld.exe"),
            command_line: arguments(&[
                format!("--defaults-file={}", slashed(my_ini)),
                "--initialize-insecure".to_owned(),
                "--console".to_owned(),
            ]),
            working_dir: mysql_bin(&self.paths, instance),
            environment: environment(&self.paths, instance).to_list(),
            log_file: log.clone(),
            timeout: INITIALIZE_TIMEOUT,
        };
        let code = oneshot::run(&command, None)?;
        if code != 0 {
            return Err(RunError::InstallFailed {
                step: format!("Creating the data folder of {}", instance.name),
                code,
                log,
            });
        }
        Ok(())
    }

    fn spec(
        &self,
        instance: &Instance,
        my_ini: &Path,
        init_file: Option<&Path>,
    ) -> Result<ServiceSpec, RunError> {
        let bin = mysql_bin(&self.paths, instance);
        let mut list = vec![format!("--defaults-file={}", slashed(my_ini))];
        if let Some(init_file) = init_file {
            list.push(format!("--init-file={}", slashed(init_file)));
        }
        let mut stop_environment = environment(&self.paths, instance);
        let password = admin_password(instance)?;
        stop_environment.set("MYSQL_PWD", password);
        let graceful = GracefulStop {
            program: bin.join("mysqladmin.exe"),
            command_line: arguments(&client_arguments(instance, &["shutdown"])),
            environment: stop_environment.to_list(),
            wait: SHUTDOWN_WAIT,
        };
        Ok(ServiceSpec {
            name: format!("MySQL {} ({})", instance.version, instance.name),
            program: bin.join("mysqld.exe"),
            command_line: arguments(&list),
            working_dir: bin.clone(),
            environment: environment(&self.paths, instance).to_list(),
            log_file: self
                .paths
                .instance_logs(&instance.name)
                .join("mysqld-console.log"),
            ports: vec![instance.port],
            ready_port: Some(instance.port),
            start_timeout: START_TIMEOUT,
            auto_restart: false,
            graceful_stop: Some(graceful),
        })
    }
}

/// Runs SQL on a running instance through its `mysql` client as `pendevo_admin`. The SQL
/// goes through a temporary file, so passwords never show on a command line.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `sql` - one or more statements.
///
/// Returns the client's output (tab-separated rows, no column names).
pub fn run_sql(paths: &Paths, instance: &Instance, sql: &str) -> Result<String, RunError> {
    let number = SQL_COUNTER.fetch_add(1, Ordering::SeqCst);
    let stem = format!("{}-sql-{}-{number}", instance.name, std::process::id());
    let sql_file = paths.run().join(format!("{stem}.sql"));
    let output_file = paths.run().join(format!("{stem}.out"));
    write(&sql_file, sql)?;
    let _ = std::fs::remove_file(&output_file);
    let mut environment = environment(paths, instance);
    environment.set("MYSQL_PWD", admin_password(instance)?);
    let source = format!("source {}", slashed(&sql_file));
    let command = OneShot {
        program: mysql_bin(paths, instance).join("mysql.exe"),
        command_line: arguments(&client_arguments(
            instance,
            &[
                "--batch",
                "--skip-column-names",
                "--default-character-set=utf8mb4",
                "-e",
                &source,
            ],
        )),
        working_dir: paths.run(),
        environment: environment.to_list(),
        log_file: output_file.clone(),
        timeout: SQL_TIMEOUT,
    };
    let result = oneshot::run(&command, None);
    let _ = std::fs::remove_file(&sql_file);
    let output = std::fs::read_to_string(&output_file).unwrap_or_default();
    let _ = std::fs::remove_file(&output_file);
    let code = result?;
    if code != 0 {
        return Err(RunError::Database {
            message: format!(
                "MySQL {} refused the statement: {}",
                instance.name,
                output.trim()
            ),
        });
    }
    Ok(output)
}

/// One database of a running instance and the space its tables use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseSize {
    pub name: String,
    pub size_bytes: u64,
}

/// Lists the databases of a running instance, without MySQL's own system databases.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
///
/// Returns the databases by name, with the size of their data and indexes.
pub fn list_databases(paths: &Paths, instance: &Instance) -> Result<Vec<DatabaseSize>, RunError> {
    // MySQL caches table sizes for a day unless the expiry is turned off for the session.
    let sql = "SET SESSION information_schema_stats_expiry = 0;
SELECT s.SCHEMA_NAME, COALESCE(SUM(t.DATA_LENGTH + t.INDEX_LENGTH), 0)
FROM information_schema.SCHEMATA s
LEFT JOIN information_schema.TABLES t ON t.TABLE_SCHEMA = s.SCHEMA_NAME
WHERE s.SCHEMA_NAME NOT IN ('mysql', 'sys', 'information_schema', 'performance_schema')
GROUP BY s.SCHEMA_NAME
ORDER BY s.SCHEMA_NAME;
";
    let output = run_sql(paths, instance, sql)?;
    Ok(parse_database_sizes(&output))
}

/// Reads the rows of the database list: a name and a size, separated by a tab.
fn parse_database_sizes(output: &str) -> Vec<DatabaseSize> {
    let mut list = Vec::new();
    for line in output.lines() {
        let mut columns = line.split('\t');
        let (Some(name), Some(size)) = (columns.next(), columns.next()) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        list.push(DatabaseSize {
            name: name.to_owned(),
            size_bytes: size.trim().parse().unwrap_or(0),
        });
    }
    list
}

/// Dumps one database with the instance's `mysqldump --single-transaction --routines
/// --triggers` into a plain `.sql` file (spec: "Backups"). The dump has no `CREATE
/// DATABASE` or `USE` line, so it can be imported into a database of any name.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - the database to dump.
/// * `target` - the `.sql` file to write.
/// * `cancel` - set to `true` to stop `mysqldump`.
pub fn dump_database(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    target: &Path,
    cancel: &AtomicBool,
) -> Result<(), RunError> {
    let number = SQL_COUNTER.fetch_add(1, Ordering::SeqCst);
    let output_file = paths.run().join(format!(
        "{}-dump-{}-{number}.out",
        instance.name,
        std::process::id()
    ));
    let _ = std::fs::remove_file(&output_file);
    let _ = std::fs::remove_file(target);
    let mut environment = environment(paths, instance);
    environment.set("MYSQL_PWD", admin_password(instance)?);
    let result_file = format!("--result-file={}", target.display());
    let command = OneShot {
        program: mysql_bin(paths, instance).join("mysqldump.exe"),
        command_line: arguments(&client_arguments(
            instance,
            &[
                "--single-transaction",
                "--routines",
                "--triggers",
                "--default-character-set=utf8mb4",
                &result_file,
                database,
            ],
        )),
        working_dir: paths.run(),
        environment: environment.to_list(),
        log_file: output_file.clone(),
        timeout: DUMP_TIMEOUT,
    };
    let result = oneshot::run(&command, Some(cancel));
    let output = std::fs::read_to_string(&output_file).unwrap_or_default();
    let _ = std::fs::remove_file(&output_file);
    let code = match result {
        Ok(code) => code,
        Err(error) => {
            let _ = std::fs::remove_file(target);
            return Err(error.into());
        }
    };
    if code != 0 {
        let _ = std::fs::remove_file(target);
        return Err(RunError::Database {
            message: format!(
                "mysqldump could not back up {database} on {}: {}",
                instance.name,
                output.trim()
            ),
        });
    }
    Ok(())
}

/// Deletes the one-time init file, retrying for a few seconds while MySQL still closes it.
///
/// * `path` - the init file.
fn remove_init_file(path: &Path) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match std::fs::remove_file(path) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => {}
        }
        if std::time::Instant::now() > deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until MySQL sends its protocol greeting. It opens the port before it is ready, and a
/// client that connects in that gap is dropped ("Lost connection ... reading initial
/// communication packet").
///
/// * `port` - the instance port.
/// * `service` - the server; the wait ends early when it is no longer running.
///
/// Returns `true` once a greeting (protocol version 10) arrived.
fn wait_for_greeting(port: crate::ports::Port, service: &Service) -> bool {
    use std::io::Read;
    let deadline = std::time::Instant::now() + START_TIMEOUT;
    loop {
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], port.0));
        if let Ok(mut stream) =
            std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2))
        {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut header = [0u8; 5];
            if stream.read_exact(&mut header).is_ok() && header[4] == 10 {
                return true;
            }
        }
        let running = service.status().state.kind() == StateKind::Running;
        if !running || std::time::Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Returns `<data>\logs\instances\<instance>\mysql-error.log`.
pub fn error_log(paths: &Paths, instance: &Instance) -> PathBuf {
    paths.instance_logs(&instance.name).join("mysql-error.log")
}

/// The arguments that connect a client to the instance as `pendevo_admin` over TCP, without
/// reading any option file of the user's own MySQL install.
fn client_arguments(instance: &Instance, extra: &[&str]) -> Vec<String> {
    let mut list = vec![
        "--no-defaults".to_owned(),
        "--protocol=TCP".to_owned(),
        "--host=127.0.0.1".to_owned(),
        format!("--port={}", instance.port),
        format!("--user={ADMIN_USER}"),
    ];
    for argument in extra {
        list.push((*argument).to_owned());
    }
    list
}

fn mysql_bin(paths: &Paths, instance: &Instance) -> PathBuf {
    component_dir(&paths.bin(), ComponentKind::Mysql, &instance.version).join("bin")
}

fn environment(paths: &Paths, instance: &Instance) -> Environment {
    let mut environment = Environment::from_system();
    environment.remove("MYSQL_PWD");
    environment.remove("MYSQL_HOST");
    environment.remove("MYSQL_TCP_PORT");
    environment.prepend_path(&[mysql_bin(paths, instance)]);
    environment
}

fn admin_password(instance: &Instance) -> Result<String, RunError> {
    let Some(secret) = &instance.admin_password else {
        return Err(RunError::Database {
            message: format!(
                "{} has no pendevo_admin password yet. Start it once first.",
                instance.name
            ),
        });
    };
    secret.reveal().map_err(|error| RunError::Database {
        message: format!(
            "Cannot read the stored pendevo_admin password of {} ({error}). It was saved by another Windows account; use Reset root password.",
            instance.name
        ),
    })
}

fn protect(password: &str) -> Result<Secret, RunError> {
    Secret::protect(password).map_err(|error| RunError::Database {
        message: format!("Cannot encrypt the password with Windows DPAPI: {error}"),
    })
}

fn is_empty_folder(folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => true,
    }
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

    #[test]
    fn database_sizes_are_read_from_tab_separated_rows() {
        let output = "blog\t16384\nshop\t1048576\n\nempty\t0\n";
        assert_eq!(
            parse_database_sizes(output),
            vec![
                DatabaseSize {
                    name: "blog".to_owned(),
                    size_bytes: 16384,
                },
                DatabaseSize {
                    name: "shop".to_owned(),
                    size_bytes: 1_048_576,
                },
                DatabaseSize {
                    name: "empty".to_owned(),
                    size_bytes: 0,
                },
            ]
        );
    }
}
