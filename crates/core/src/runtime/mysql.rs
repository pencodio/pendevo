//! Running a MySQL or MariaDB instance (spec: "Instances", "MySQL" in Service-specific
//! rules, "Root password", "`pendevo_admin`"; design updates J for MariaDB).
//!
//! - First start: `mysqld --initialize-insecure` (MariaDB: `mariadb-install-db`) creates
//!   the data folder, then the server starts once with an `--init-file` that creates
//!   `pendevo_admin`; the file is deleted as soon as the server is up.
//! - Stop: `mysqladmin shutdown` as `pendevo_admin`, up to 20 s, then the job is
//!   terminated. A crashed instance is never restarted automatically.
//! - SQL runs through the instance's own `mysql` client as `pendevo_admin`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::catalog::install::component_dir;
use crate::databases::admin::{ADMIN_USER, first_start_init_file, root_recovery_init_file};
use crate::databases::import_user::ImportUser;
use crate::databases::instance::{Engine, Instance};
use crate::databases::secret::generate_password;
use crate::paths::Paths;
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{GracefulStop, Service, ServiceSpec, ServiceStatus};
use crate::runtime::database_helpers::{
    import_log, is_empty_folder, log_tail_since, parse_database_sizes, protect, write,
};
use crate::runtime::env::Environment;
use crate::runtime::oneshot::{self, OneShot, write_heading};
use crate::runtime::project::arguments;
use crate::runtime::slow_start::{
    DATABASE_START_LIMIT, StartControl, finish_start, start_limit_passed,
};
use crate::runtime::temp_files::TempFile;
use crate::runtime::{RunError, STOP_EXTRA_WAIT};
use crate::services::mysql::write_my_ini;
use crate::services::slashed;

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

/// The programs of one SQL engine, in its `bin` folder.
struct Programs {
    /// The server.
    server: &'static str,
    /// The command-line client, for SQL and imports.
    client: &'static str,
    /// The dump tool, for backups.
    dump: &'static str,
    /// The admin tool, for shutting the server down.
    admin: &'static str,
}

/// Returns the programs of an engine. MariaDB still ships the old mysql names, but newer
/// releases print a warning when they are used, so its own names are used.
///
/// * `engine` - MySQL or MariaDB.
fn programs(engine: Engine) -> Programs {
    match engine {
        Engine::Mariadb => Programs {
            server: "mariadbd.exe",
            client: "mariadb.exe",
            dump: "mariadb-dump.exe",
            admin: "mariadb-admin.exe",
        },
        // Redis, PostgreSQL and MongoDB never reach this file; they are listed only to keep
        // the match complete.
        Engine::Mysql
        | Engine::Redis
        | Engine::Postgresql
        | Engine::Mongodb
        | Engine::Meilisearch => Programs {
            server: "mysqld.exe",
            client: "mysql.exe",
            dump: "mysqldump.exe",
            admin: "mysqladmin.exe",
        },
    }
}

/// One MySQL or MariaDB instance's server process.
pub struct MysqlServer {
    paths: Paths,
    clock: Arc<dyn Clock>,
    service: Option<Arc<Service>>,
    /// Lets Stop reach a start that runs on another thread.
    control: Arc<StartControl>,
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
            control: StartControl::new(),
        }
    }

    /// Returns what lets Stop reach a start of this server from another thread.
    pub fn start_control(&self) -> Arc<StartControl> {
        Arc::clone(&self.control)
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
    ///
    /// Returns the status once Running, or why it did not start.
    pub fn start(&mut self, instance: &mut Instance) -> Result<ServiceStatus, RunError> {
        self.start_reporting(instance, &|| {})
    }

    /// Starts the instance as [`MysqlServer::start`] does, and says when the first start has
    /// made the data folder, so the instance's status can go from Initializing to Starting.
    ///
    /// * `instance` - the instance.
    /// * `data_folder_made` - called once the data folder is made, before the server starts.
    ///
    /// Returns the status once Running, or why it did not start.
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
        let init = if instance.initialized {
            InitFile::None
        } else {
            InitFile::FirstStart
        };
        self.start_with(instance, init, data_folder_made)
    }

    /// Restarts the instance once with a one-time init file that resets root's password to
    /// empty (spec: "if forgotten, PenDevo restarts the instance once with a one-time
    /// `--init-file` that resets root to empty, then deletes the file").
    ///
    /// * `instance` - the instance; its stored root password is cleared.
    ///
    /// Returns the status once Running again.
    pub fn recover_root(&mut self, instance: &mut Instance) -> Result<ServiceStatus, RunError> {
        self.stop();
        let status = self.start_with(instance, InitFile::RootRecovery, &|| {})?;
        instance.root_password = None;
        Ok(status)
    }

    /// Takes over a running MySQL left from an earlier PenDevo session (Re-attach). Its
    /// later stop is graceful, as for one PenDevo started.
    ///
    /// * `instance` - the instance; it must be initialized.
    /// * `pid` - the running `mysqld.exe`.
    ///
    /// Returns the status (Running), or why the process could not be taken over.
    pub fn adopt(&mut self, instance: &Instance, pid: u32) -> Result<ServiceStatus, RunError> {
        let my_ini = write_my_ini(&self.paths, instance)?;
        let spec = self.spec(instance, &my_ini, None)?;
        let service = Service::new(spec, Arc::clone(&self.clock));
        let status = service
            .adopt(pid)
            .map_err(|error| RunError::ServiceFailed {
                service: format!("{} {}", instance.engine.display_name(), instance.name),
                reason: format!("could not be re-attached ({error})"),
                log: error_log(&self.paths, instance),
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

    /// Starts the server: writes `my.ini`, makes the data folder on the first start (with
    /// the `pendevo_admin` account), and hands the process to the supervisor.
    ///
    /// * `instance` - the instance, changed when its data folder is made.
    /// * `init` - the one-time init file of this start: none, the first start, or a root
    ///   password recovery.
    /// * `data_folder_made` - called once a new data folder is made, so it is saved.
    ///
    /// Returns the status, or why the server cannot start.
    fn start_with(
        &mut self,
        instance: &mut Instance,
        init: InitFile,
        data_folder_made: &dyn Fn(),
    ) -> Result<ServiceStatus, RunError> {
        let my_ini = write_my_ini(&self.paths, instance)?;
        let data_folder = instance.data_folder(self.paths.data());
        crate::runtime::discard_half_made(&data_folder, instance.initialized)?;
        let mut made_now = false;
        if !instance.initialized && is_empty_folder(&data_folder) {
            crate::runtime::initialize_marked(&instance.name, &data_folder, || {
                self.initialize(instance, &my_ini)
            })?;
            data_folder_made();
            made_now = true;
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
                    first_start_init_file(&password, instance.engine)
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
        let label = format!("{} {}", instance.engine.display_name(), instance.name);
        if !self.control.begin(&service) {
            if let Some(path) = &init_file {
                remove_init_file(path);
            }
            return Err(RunError::StoppedDuringStart { service: label });
        }
        let since = self.clock.now();
        let result = if made_now {
            service.start_after_initializing()
        } else {
            service.start()
        };
        let mut ready = false;
        if let Ok(status) = &result
            && status.state.kind() == StateKind::Running
        {
            ready = wait_for_greeting(instance.port, &service, &*self.clock, since);
        }
        // MySQL greets clients only after it ran the init file, so it can go now. It is
        // deleted on every outcome: a password never stays on disk.
        if let Some(path) = &init_file {
            remove_init_file(path);
        }
        result?;
        let status = finish_start(&service, ready, label, error_log(&self.paths, instance))?;
        instance.initialized = true;
        Ok(status)
    }

    /// Creates the system tables in an empty data folder: `mysqld --initialize-insecure` for
    /// MySQL, `mariadb-install-db` for MariaDB. Both leave root with an empty password.
    fn initialize(&self, instance: &Instance, my_ini: &Path) -> Result<(), RunError> {
        let log = self
            .paths
            .instance_logs(&instance.name)
            .join("mysql-initialize.log");
        let data_folder = instance.data_folder(self.paths.data());
        let (program, command_line) = match instance.engine {
            Engine::Mariadb => {
                write_heading(&log, "mariadb-install-db");
                (
                    "mariadb-install-db.exe",
                    arguments(&[format!("--datadir={}", slashed(&data_folder))]),
                )
            }
            Engine::Mysql
            | Engine::Redis
            | Engine::Postgresql
            | Engine::Mongodb
            | Engine::Meilisearch => {
                write_heading(&log, "mysqld --initialize-insecure");
                (
                    "mysqld.exe",
                    arguments(&[
                        format!("--defaults-file={}", slashed(my_ini)),
                        "--initialize-insecure".to_owned(),
                        "--console".to_owned(),
                    ]),
                )
            }
        };
        let command = OneShot {
            program: mysql_bin(&self.paths, instance).join(program),
            command_line,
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
        if instance.engine == Engine::Mariadb {
            // mariadb-install-db also writes a my.ini into the data folder. The server always
            // starts with PenDevo's own my.ini, so this one would only mislead.
            let _ = std::fs::remove_file(data_folder.join("my.ini"));
        }
        Ok(())
    }

    /// Returns how the supervisor runs `mysqld`, and how it stops it with `mysqladmin`.
    ///
    /// * `instance` - the instance.
    /// * `my_ini` - its config file.
    /// * `init_file` - an init file to run once, if any.
    ///
    /// Returns the spec, or why the admin password cannot be read.
    fn spec(
        &self,
        instance: &Instance,
        my_ini: &Path,
        init_file: Option<&Path>,
    ) -> Result<ServiceSpec, RunError> {
        let bin = mysql_bin(&self.paths, instance);
        let names = programs(instance.engine);
        let mut list = vec![format!("--defaults-file={}", slashed(my_ini))];
        if let Some(init_file) = init_file {
            list.push(format!("--init-file={}", slashed(init_file)));
        }
        let mut stop_environment = environment(&self.paths, instance);
        let password = admin_password(instance)?;
        stop_environment.set("MYSQL_PWD", password);
        let graceful = GracefulStop {
            program: bin.join(names.admin),
            command_line: arguments(&client_arguments(instance, &["shutdown"])),
            environment: stop_environment.to_list(),
            wait: SHUTDOWN_WAIT,
        };
        Ok(ServiceSpec {
            name: format!(
                "{} {} ({})",
                instance.engine.display_name(),
                crate::builds::version_of_pin(
                    &self.paths.bin(),
                    instance.engine.component(),
                    &instance.version
                ),
                instance.name
            ),
            program: bin.join(names.server),
            command_line: arguments(&list),
            working_dir: bin.clone(),
            environment: environment(&self.paths, instance).to_list(),
            log_file: self
                .paths
                .instance_logs(&instance.name)
                .join("mysqld-console.log"),
            ports: vec![instance.port],
            ipv6_optional: false,
            ready_port: Some(instance.port),
            start_timeout: DATABASE_START_LIMIT,
            auto_restart: false,
            slow_start: true,
            graceful_stop: Some(graceful),
            terminal: None,
        })
    }
}

/// Runs SQL on a running instance through its `mysql` (or `mariadb`) client as `pendevo_admin`. The SQL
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
    let mut environment = environment(paths, instance);
    environment.set("MYSQL_PWD", admin_password(instance)?);
    // Both files go on every path out of here: the SQL can hold passwords.
    let sql_file = TempFile::new(paths.run().join(format!("{stem}.sql")));
    let output_file = TempFile::new(paths.run().join(format!("{stem}.out")));
    let _ = std::fs::remove_file(output_file.path());
    write(sql_file.path(), sql)?;
    let source = format!("source {}", slashed(sql_file.path()));
    let command = OneShot {
        program: mysql_bin(paths, instance).join(programs(instance.engine).client),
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
        log_file: output_file.path().to_path_buf(),
        timeout: SQL_TIMEOUT,
    };
    let result = oneshot::run(&command, None);
    drop(sql_file);
    let output = std::fs::read_to_string(output_file.path()).unwrap_or_default();
    drop(output_file);
    let code = result?;
    if code != 0 {
        return Err(RunError::Database {
            message: format!(
                "{} {} refused the statement: {}",
                instance.engine.display_name(),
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
    // MariaDB has no such cache and no such variable.
    let expiry = match instance.engine {
        Engine::Mysql => "SET SESSION information_schema_stats_expiry = 0;\n",
        Engine::Mariadb
        | Engine::Redis
        | Engine::Postgresql
        | Engine::Mongodb
        | Engine::Meilisearch => "",
    };
    let list = "SELECT s.SCHEMA_NAME, COALESCE(SUM(t.DATA_LENGTH + t.INDEX_LENGTH), 0)
FROM information_schema.SCHEMATA s
LEFT JOIN information_schema.TABLES t ON t.TABLE_SCHEMA = s.SCHEMA_NAME
WHERE s.SCHEMA_NAME NOT IN ('mysql', 'sys', 'information_schema', 'performance_schema')
GROUP BY s.SCHEMA_NAME
ORDER BY s.SCHEMA_NAME;
";
    let sql = format!("{expiry}{list}");
    let output = run_sql(paths, instance, &sql)?;
    Ok(parse_database_sizes(&output))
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
        program: mysql_bin(paths, instance).join(programs(instance.engine).dump),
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
                "{} could not back up {database} on {}: {}",
                programs(instance.engine).dump.trim_end_matches(".exe"),
                instance.name,
                output.trim()
            ),
        });
    }
    Ok(())
}

/// Returns every collation the server knows, in lower case, for Import's collation mapping.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
pub fn known_collations(
    paths: &Paths,
    instance: &Instance,
) -> Result<std::collections::HashSet<String>, RunError> {
    let output = run_sql(
        paths,
        instance,
        "SELECT COLLATION_NAME FROM information_schema.COLLATIONS;",
    )?;
    let mut known = std::collections::HashSet::new();
    for line in output.lines() {
        let name = line.trim();
        if !name.is_empty() {
            known.insert(name.to_lowercase());
        }
    }
    Ok(known)
}

/// Returns a database's default character set and collation.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - a checked database name.
pub fn database_defaults(
    paths: &Paths,
    instance: &Instance,
    database: &str,
) -> Result<(String, String), RunError> {
    crate::databases::admin::validate_database_name(database)
        .map_err(|error| RunError::Database { message: error.0 })?;
    let output = run_sql(
        paths,
        instance,
        &format!(
            "SELECT DEFAULT_CHARACTER_SET_NAME, DEFAULT_COLLATION_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME = '{database}';"
        ),
    )?;
    let mut columns = output.lines().next().unwrap_or_default().split('\t');
    match (columns.next(), columns.next()) {
        (Some(charset), Some(collation)) if !charset.is_empty() => {
            Ok((charset.trim().to_owned(), collation.trim().to_owned()))
        }
        _ => Err(RunError::Database {
            message: format!("{} has no database named {database}.", instance.name),
        }),
    }
}

/// What an import reads, who it runs as and how it reports.
pub struct ImportInput {
    /// A `.sql` file, or a `.sql.gz` when `gzip` is set.
    pub file: PathBuf,
    pub gzip: bool,
    /// Every collation the server knows, in lower case.
    pub known_collations: std::collections::HashSet<String>,
    /// The user the client signs in as, a user of the target database (roadmap 34.5); it
    /// becomes the definer of the views, triggers and routines the import creates.
    pub user: ImportUser,
    /// Bytes of `file` read so far.
    pub read_bytes: Arc<AtomicU64>,
    /// Called with the collation changes each time one is added.
    pub on_changes: Box<dyn FnMut(Vec<String>) + Send>,
    /// Called now and then while the file is read.
    pub on_progress: Box<dyn FnMut(u64) + Send>,
}

/// Streams a dump into a database through the instance's `mysql` client (spec: "Import and
/// restore"). The client signs in as the chosen user of the database with its own password,
/// never as `root` or `pendevo_admin`, reads no local file and runs in a job that lets it
/// start no program; every `DEFINER=` of the dump becomes that user. The client's output
/// goes to [`import_log`].
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - the target database.
/// * `input` - the file, the user and the callbacks.
/// * `cancel` - set to `true` to stop the client.
///
/// Returns the collation changes made.
pub fn import_sql(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    input: ImportInput,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<String>, RunError> {
    use crate::databases::import::{Counting, Rewriter, copy_rewritten};
    use std::io::Write;

    let log = import_log(paths, instance);
    write_heading(
        &log,
        &format!(
            "Import into {database} as {} from {}",
            input.user.name,
            input.file.display()
        ),
    );
    let log_start = std::fs::metadata(&log)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    let mut environment = environment(paths, instance);
    environment.set("MYSQL_PWD", &input.user.password);
    let command = OneShot {
        program: mysql_bin(paths, instance).join(programs(instance.engine).client),
        command_line: arguments(&client_arguments_as(
            instance,
            &input.user.name,
            &[
                "--batch",
                "--binary-mode",
                "--local-infile=0",
                "--default-character-set=utf8mb4",
                "--max-allowed-packet=1073741824",
                database,
            ],
        )),
        working_dir: paths.run(),
        environment: environment.to_list(),
        log_file: log.clone(),
        timeout: DUMP_TIMEOUT,
    };
    let outcome: Arc<std::sync::Mutex<(Vec<String>, Option<String>)>> =
        Arc::new(std::sync::Mutex::new((Vec::new(), None)));
    let feeder_outcome = Arc::clone(&outcome);
    let feeder_cancel = Arc::clone(cancel);
    let feed = Box::new(move |pipe: std::fs::File| {
        let ImportInput {
            file,
            gzip,
            known_collations,
            user: _,
            read_bytes,
            mut on_changes,
            mut on_progress,
        } = input;
        let opened = match std::fs::File::open(&file) {
            Ok(opened) => opened,
            Err(error) => {
                crate::sync::lock(&feeder_outcome).1 =
                    Some(format!("Cannot open {}: {error}", file.display()));
                return;
            }
        };
        let counted = Counting::new(opened, Arc::clone(&read_bytes));
        let raw: Box<dyn std::io::Read> = if gzip {
            Box::new(flate2::read::MultiGzDecoder::new(counted))
        } else {
            Box::new(counted)
        };
        let mut reader = std::io::BufReader::with_capacity(1024 * 1024, raw);
        let mut writer = std::io::BufWriter::with_capacity(1024 * 1024, pipe);
        let mut rewriter = Rewriter::new(known_collations);
        let mut last_report = 0;
        let mut after_line = || {
            let done = read_bytes.load(Ordering::Relaxed);
            if done >= last_report + 1024 * 1024 {
                last_report = done;
                on_progress(done);
            }
        };
        let result = copy_rewritten(
            &mut reader,
            &mut writer,
            &mut rewriter,
            &feeder_cancel,
            &mut on_changes,
            &mut after_line,
        );
        let result = result.and_then(|()| writer.flush());
        on_progress(read_bytes.load(Ordering::Relaxed));
        let mut shared = crate::sync::lock(&feeder_outcome);
        shared.0 = rewriter.changes();
        if let Err(error) = result {
            shared.1 = Some(format!("Cannot read {}: {error}", file.display()));
        }
    });
    // The client may start no program, whatever the file holds.
    let result = oneshot::run_alone_with_input(&command, Some(cancel), feed);
    let (changes, feed_error) = crate::sync::lock(&outcome).clone();
    let code = result?;
    if code != 0 {
        let tail = log_tail_since(&log, log_start);
        return Err(RunError::Database {
            message: format!(
                "{} stopped the import: {}{tail} See {}.",
                instance.engine.display_name(),
                import_refusal_reason(&tail),
                log.display()
            ),
        });
    }
    if let Some(message) = feed_error {
        return Err(RunError::Database { message });
    }
    Ok(changes)
}

/// Explains in words why an import was refused, when the client's output shows that the file
/// tried something its user may not do.
///
/// * `output` - the last lines the client wrote.
///
/// Returns a sentence to put before the output, or nothing.
fn import_refusal_reason(output: &str) -> &'static str {
    if output.contains("ERROR 1227") || output.contains("SUPER") || output.contains("SET_USER_ID") {
        "the file needs a right the import's user does not have (a server setting, another user as definer, or a file on this computer), which an import may not do. "
    } else if output.contains("ERROR 1044")
        || output.contains("ERROR 1142")
        || output.contains("ERROR 1045")
        || output.contains("Access denied")
    {
        "the file tried to reach something outside its database (another database, a user or a file on this computer), which an import may not do. "
    } else {
        ""
    }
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
/// * `clock` - the server's clock.
/// * `since` - when the start began on that clock; the wait ends at the start limit.
///
/// Returns `true` once a greeting (protocol version 10) arrived.
fn wait_for_greeting(
    port: crate::ports::Port,
    service: &Service,
    clock: &dyn Clock,
    since: Duration,
) -> bool {
    use std::io::Read;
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
        if !running || start_limit_passed(clock, since) {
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
///
/// * `instance` - the instance.
/// * `extra` - more arguments, after the connection ones.
fn client_arguments(instance: &Instance, extra: &[&str]) -> Vec<String> {
    client_arguments_as(instance, ADMIN_USER, extra)
}

/// The arguments that connect a client to the instance as a given user over TCP, without
/// reading any option file of the user's own MySQL install.
///
/// * `instance` - the instance.
/// * `user` - the user to sign in as; its password goes in `MYSQL_PWD`, never here.
/// * `extra` - more arguments, after the connection ones.
fn client_arguments_as(instance: &Instance, user: &str, extra: &[&str]) -> Vec<String> {
    let mut list = vec![
        "--no-defaults".to_owned(),
        "--protocol=TCP".to_owned(),
        "--host=127.0.0.1".to_owned(),
        format!("--port={}", instance.port),
        format!("--user={user}"),
    ];
    if instance.engine == Engine::Mariadb {
        // MariaDB 11.4 and later clients print a warning line about the server certificate
        // when the password comes from MYSQL_PWD; it would be read as a result row. The
        // connection stays on this machine.
        list.push("--skip-ssl-verify-server-cert".to_owned());
    }
    for argument in extra {
        list.push((*argument).to_owned());
    }
    list
}

/// Returns the `bin` folder of the instance's build.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn mysql_bin(paths: &Paths, instance: &Instance) -> PathBuf {
    component_dir(&paths.bin(), instance.engine.component(), &instance.version).join("bin")
}

/// Returns the environment of the server and its clients: the build's `bin` first on
/// `PATH`, and none of the user's own `MYSQL_…` connection variables.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn environment(paths: &Paths, instance: &Instance) -> Environment {
    let mut environment = Environment::from_system();
    environment.remove("MYSQL_PWD");
    environment.remove("MYSQL_HOST");
    environment.remove("MYSQL_TCP_PORT");
    environment.prepend_path(&[mysql_bin(paths, instance)]);
    environment
}

/// Reads the saved `pendevo_admin` password of an instance.
///
/// * `instance` - the instance.
///
/// Returns the password, or why there is none that can be read.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::databases::secret::Secret;

    #[test]
    fn refused_imports_say_why() {
        assert!(
            import_refusal_reason("ERROR 1227 (42000) at line 1: Access denied; you need (at least one of) the SUPER or SYSTEM_VARIABLES_ADMIN privilege(s) for this operation")
                .contains("a server setting")
        );
        assert!(
            import_refusal_reason("ERROR 1044 (42000) at line 1: Access denied for user 'shop_user'@'localhost' to database 'other'")
                .contains("outside its database")
        );
        assert_eq!(
            import_refusal_reason("ERROR 1064 (42000) at line 1: You have an error"),
            ""
        );
    }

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

    /// The files in `<data>\run` of a test root.
    fn run_files(paths: &Paths) -> Vec<String> {
        match std::fs::read_dir(paths.run()) {
            Ok(entries) => entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    #[test]
    fn run_sql_leaves_no_file_when_it_fails() {
        let root =
            std::env::temp_dir().join(format!("pendevo-run-sql-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        std::fs::create_dir_all(paths.run()).unwrap();
        let mut instance = Instance {
            pinned_build: None,
            name: "mysql-84".to_owned(),
            engine: Engine::Mysql,
            version: "8.4.3".to_owned(),
            port: crate::ports::Port(3307),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            config: Default::default(),
            users: Vec::new(),
        };
        // No stored password: refused before anything is written.
        assert!(run_sql(&paths, &instance, "SET PASSWORD = 'secret';").is_err());
        assert!(run_files(&paths).is_empty(), "{:?}", run_files(&paths));
        // A password, but no client to run: the SQL file still goes.
        instance.admin_password = Some(Secret::protect("admin-secret").unwrap());
        assert!(run_sql(&paths, &instance, "SET PASSWORD = 'secret';").is_err());
        assert!(run_files(&paths).is_empty(), "{:?}", run_files(&paths));
        let _ = std::fs::remove_dir_all(&root);
    }
}
