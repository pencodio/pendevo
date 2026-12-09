//! Running a PostgreSQL instance (milestone 13).
//!
//! - First start: `initdb` creates the data folder with the superuser `postgres`, UTF8 and
//!   the C locale. PenDevo's own `postgresql.conf` and `pg_hba.conf` are used on every start.
//! - Start: `postgres.exe` runs under the supervisor like `mysqld`; it counts as ready once
//!   `pg_isready` says it accepts connections.
//! - Stop: `pg_ctl stop -m fast` (open sessions are closed and the data is written), up to
//!   30 s, then the job is terminated. A crashed instance is never restarted automatically.
//! - SQL runs through the instance's own `psql` as `postgres`, which needs no password from
//!   127.0.0.1.
//! - An import signs in as a user of its database that the owner picks, never as
//!   `postgres` (roadmap 34.5); temporary roles left by imports of earlier builds (roadmap
//!   34.4) are dropped after the next start.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::catalog::install::component_dir;
use crate::databases::admin::Access;
use crate::databases::import_user::ImportUser;
use crate::databases::instance::Instance;
use crate::databases::postgres::{self, MAINTENANCE_DATABASE, SUPERUSER};
use crate::databases::secret::generate_password;
use crate::paths::Paths;
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{GracefulStop, Service, ServiceSpec, ServiceStatus};
use crate::runtime::database_helpers::{
    import_log, is_empty_folder, log_tail_since, parse_database_sizes, write,
};
use crate::runtime::env::Environment;
use crate::runtime::mysql::DatabaseSize;
use crate::runtime::oneshot::{self, OneShot, write_heading};
use crate::runtime::project::arguments;
use crate::runtime::slow_start::{
    DATABASE_START_LIMIT, StartControl, finish_start, start_limit_passed,
};
use crate::runtime::temp_files::TempFile;
use crate::runtime::{RunError, STOP_EXTRA_WAIT};
use crate::services::postgres::{postgres_log, write_postgres_conf};
use crate::services::slashed;

/// How long PostgreSQL may take to exit after `pg_ctl stop -m fast`.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(30);
/// `initdb` may take this long on a slow disk.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// One SQL batch may take this long.
const SQL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// A dump or an import of one database may take this long.
const DUMP_TIMEOUT: Duration = Duration::from_secs(4 * 60 * 60);

/// What PostgreSQL writes when it is started with administrator rights.
const ADMIN_REFUSAL: &str = "administrative permissions";

/// Makes the names of temporary SQL files unique within this run.
static SQL_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One PostgreSQL instance's server process.
pub struct PostgresServer {
    paths: Paths,
    clock: Arc<dyn Clock>,
    service: Option<Arc<Service>>,
    /// Lets Stop reach a start that runs on another thread.
    control: Arc<StartControl>,
}

impl std::fmt::Debug for PostgresServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PostgresServer")
            .field("status", &self.status())
            .finish()
    }
}

impl PostgresServer {
    /// Creates a stopped server.
    ///
    /// * `paths` - the app folders.
    /// * `clock` - the clock for start timeouts.
    pub fn new(paths: &Paths, clock: Arc<dyn Clock>) -> PostgresServer {
        PostgresServer {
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

    /// Starts the instance, creating its data folder on the first start. The caller saves
    /// the instance afterwards: `initialized` changes.
    ///
    /// * `instance` - the instance.
    ///
    /// Returns the status once it accepts connections, or why it did not start.
    pub fn start(&mut self, instance: &mut Instance) -> Result<ServiceStatus, RunError> {
        self.start_reporting(instance, &|| {})
    }

    /// Starts the instance as [`PostgresServer::start`] does, and says when the first start
    /// has made the data folder, so the instance's status can go from Initializing to Starting.
    ///
    /// * `instance` - the instance.
    /// * `data_folder_made` - called once the data folder is made, before the server starts.
    ///
    /// Returns the status once it accepts connections, or why it did not start.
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
        let conf = write_postgres_conf(&self.paths, instance)?;
        let data_folder = instance.data_folder(self.paths.data());
        crate::runtime::discard_half_made(&data_folder, instance.initialized)?;
        let mut made_now = false;
        if !data_folder.join("PG_VERSION").is_file() {
            if !is_empty_folder(&data_folder) {
                return Err(RunError::Database {
                    message: format!(
                        "{} is not empty and holds no PostgreSQL data. Empty it or pick another instance name.",
                        data_folder.display()
                    ),
                });
            }
            crate::runtime::initialize_marked(&instance.name, &data_folder, || {
                self.initialize(instance)
            })?;
            data_folder_made();
            made_now = true;
        }
        let spec = self.spec(instance, &conf);
        let service = Service::new(spec, Arc::clone(&self.clock));
        self.service = Some(Arc::clone(&service));
        let label = service_label(&self.paths, instance);
        if !self.control.begin(&service) {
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
            ready = wait_until_ready(&self.paths, instance, &service, &*self.clock, since);
        }
        if let Err(error) = result {
            return Err(self.explain(instance, error.into()));
        }
        let status = finish_start(&service, ready, label, postgres_log(&self.paths, instance))
            .map_err(|error| self.explain(instance, error))?;
        instance.initialized = true;
        if !made_now {
            tidy_roles_after_start(&self.paths, instance);
        }
        Ok(status)
    }

    /// Takes over a running PostgreSQL left from an earlier PenDevo session (Re-attach). Its
    /// later stop is graceful, as for one PenDevo started.
    ///
    /// * `instance` - the instance; it must be initialized.
    /// * `pid` - the running `postgres.exe` that the others were started from.
    ///
    /// Returns the status (Running), or why the process could not be taken over.
    pub fn adopt(&mut self, instance: &Instance, pid: u32) -> Result<ServiceStatus, RunError> {
        let conf = write_postgres_conf(&self.paths, instance)?;
        let spec = self.spec(instance, &conf);
        let service = Service::new(spec, Arc::clone(&self.clock));
        let status = service
            .adopt(pid)
            .map_err(|error| RunError::ServiceFailed {
                service: service_label(&self.paths, instance),
                reason: format!("could not be re-attached ({error})"),
                log: postgres_log(&self.paths, instance),
                log_tail: Vec::new(),
            })?;
        self.service = Some(service);
        // The role check of each start runs after a Re-attach too, so an "All databases"
        // user of an earlier build loses SUPERUSER now, not at the next real start (roadmap
        // 34.8 left over). It runs psql, so it goes on its own thread.
        let paths = self.paths.clone();
        let adopted = instance.clone();
        std::thread::spawn(move || tidy_roles_after_start(&paths, &adopted));
        Ok(status)
    }

    /// Stops the instance gracefully and waits until it has exited and its port is free.
    pub fn stop(&self) -> Option<ServiceStatus> {
        let service = self.service.as_ref()?;
        service.stop().ok()?;
        // Another thread may already be stopping it; wait for that stop too.
        Some(service.wait_while_stopping(SHUTDOWN_WAIT + STOP_EXTRA_WAIT))
    }

    /// Replaces a start error with a clear message when the log says PostgreSQL refused to
    /// run with administrator rights.
    fn explain(&self, instance: &Instance, error: RunError) -> RunError {
        if matches!(error, RunError::StoppedDuringStart { .. }) {
            return error;
        }
        let log = std::fs::read_to_string(postgres_log(&self.paths, instance)).unwrap_or_default();
        let tail: String = log.lines().rev().take(20).collect::<Vec<&str>>().join("\n");
        if tail.contains(ADMIN_REFUSAL) {
            return RunError::Database {
                message: format!(
                    "PostgreSQL does not run with administrator rights, so {} did not start. Close PenDevo and open it again without \"Run as administrator\".",
                    instance.name
                ),
            };
        }
        error
    }

    /// Creates the data folder with `initdb`: superuser `postgres`, UTF8, C locale.
    fn initialize(&self, instance: &Instance) -> Result<(), RunError> {
        let log = self
            .paths
            .instance_logs(&instance.name)
            .join("postgresql-initdb.log");
        write_heading(&log, "initdb");
        let data_folder = instance.data_folder(self.paths.data());
        let bin = postgres_bin(&self.paths, instance);
        let command = OneShot {
            program: bin.join("initdb.exe"),
            command_line: arguments(&[
                format!("--pgdata={}", data_folder.display()),
                format!("--username={SUPERUSER}"),
                "--encoding=UTF8".to_owned(),
                "--locale=C".to_owned(),
                "--auth=trust".to_owned(),
                "--no-instructions".to_owned(),
            ]),
            working_dir: bin.clone(),
            environment: environment(&self.paths, instance).to_list(),
            log_file: log.clone(),
            timeout: INITIALIZE_TIMEOUT,
        };
        let code = oneshot::run(&command, None)?;
        if code != 0 {
            // A half-made data folder would block the next try.
            if !data_folder.join("PG_VERSION").is_file() {
                let _ = std::fs::remove_dir_all(&data_folder);
            }
            return Err(RunError::InstallFailed {
                step: format!("Creating the data folder of {}", instance.name),
                code,
                log,
            });
        }
        Ok(())
    }

    /// Returns how the supervisor runs `postgres`, and how it stops it with `pg_ctl stop`.
    ///
    /// * `instance` - the instance.
    /// * `conf` - its config file.
    fn spec(&self, instance: &Instance, conf: &Path) -> ServiceSpec {
        let bin = postgres_bin(&self.paths, instance);
        let data_folder = instance.data_folder(self.paths.data());
        let graceful = GracefulStop {
            program: bin.join("pg_ctl.exe"),
            command_line: arguments(&[
                "stop".to_owned(),
                format!("--pgdata={}", data_folder.display()),
                "--mode=fast".to_owned(),
                "--no-wait".to_owned(),
            ]),
            environment: environment(&self.paths, instance).to_list(),
            wait: SHUTDOWN_WAIT,
        };
        ServiceSpec {
            name: service_label(&self.paths, instance),
            program: bin.join("postgres.exe"),
            command_line: arguments(&[
                "-c".to_owned(),
                format!("config_file={}", slashed(conf)),
                "-p".to_owned(),
                instance.port.to_string(),
                "-c".to_owned(),
                "listen_addresses=127.0.0.1".to_owned(),
            ]),
            working_dir: bin.clone(),
            environment: environment(&self.paths, instance).to_list(),
            log_file: postgres_log(&self.paths, instance),
            ports: vec![instance.port],
            ipv6_optional: false,
            ready_port: Some(instance.port),
            start_timeout: DATABASE_START_LIMIT,
            auto_restart: false,
            slow_start: true,
            graceful_stop: Some(graceful),
            terminal: None,
        }
    }
}

/// Returns "PostgreSQL 18.7 (postgresql-18)" for messages.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn service_label(paths: &Paths, instance: &Instance) -> String {
    let version =
        crate::builds::version_of_pin(&paths.bin(), instance.engine.component(), &instance.version);
    format!("PostgreSQL {version} ({})", instance.name)
}

/// Waits until `pg_isready` says the server accepts connections. The port opens before the
/// server is ready; a client that connects in that gap gets "the database system is starting
/// up".
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
/// * `service` - the server; the wait ends early when it is no longer running.
/// * `clock` - the server's clock.
/// * `since` - when the start began on that clock; the wait ends at the start limit.
///
/// Returns `true` once it accepts connections.
fn wait_until_ready(
    paths: &Paths,
    instance: &Instance,
    service: &Service,
    clock: &dyn Clock,
    since: Duration,
) -> bool {
    let output = paths.run().join(format!("{}-ready.out", instance.name));
    loop {
        let command = OneShot {
            program: postgres_bin(paths, instance).join("pg_isready.exe"),
            command_line: arguments(&client_arguments(
                instance,
                MAINTENANCE_DATABASE,
                &["--timeout=2"],
            )),
            working_dir: paths.run(),
            environment: environment(paths, instance).to_list(),
            log_file: output.clone(),
            timeout: Duration::from_secs(10),
        };
        let ready = matches!(oneshot::run(&command, None), Ok(0));
        let _ = std::fs::remove_file(&output);
        if ready {
            return true;
        }
        let running = service.status().state.kind() == StateKind::Running;
        if !running || start_limit_passed(clock, since) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The arguments that connect a client to the instance as `postgres` over TCP.
///
/// * `instance` - the instance.
/// * `database` - the database to connect to.
/// * `extra` - more arguments, after the connection ones.
fn client_arguments(instance: &Instance, database: &str, extra: &[&str]) -> Vec<String> {
    client_arguments_as(instance, SUPERUSER, database, extra)
}

/// The arguments that connect a client to the instance as a given role over TCP.
///
/// * `instance` - the instance.
/// * `role` - the role to sign in as; a password goes in `PGPASSWORD`, never here.
/// * `database` - the database to connect to.
/// * `extra` - more arguments, after the connection ones.
fn client_arguments_as(
    instance: &Instance,
    role: &str,
    database: &str,
    extra: &[&str],
) -> Vec<String> {
    let mut list = vec![
        "--host=127.0.0.1".to_owned(),
        format!("--port={}", instance.port),
        format!("--username={role}"),
        format!("--dbname={database}"),
    ];
    for argument in extra {
        list.push((*argument).to_owned());
    }
    list
}

/// Runs SQL on a running instance through its `psql` as `postgres`. The SQL goes through a
/// temporary file, so passwords never show on a command line. It may hold `\connect` lines.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `sql` - one or more statements.
///
/// Returns the output: rows with tab-separated columns, no column names.
pub fn run_sql(paths: &Paths, instance: &Instance, sql: &str) -> Result<String, RunError> {
    let number = SQL_COUNTER.fetch_add(1, Ordering::SeqCst);
    let stem = format!("{}-sql-{}-{number}", instance.name, std::process::id());
    // Both files go on every path out of here: the SQL can hold passwords.
    let sql_file = TempFile::new(paths.run().join(format!("{stem}.sql")));
    let output_file = TempFile::new(paths.run().join(format!("{stem}.out")));
    let _ = std::fs::remove_file(output_file.path());
    write(sql_file.path(), sql)?;
    let file_argument = format!("--file={}", sql_file.path().display());
    let command = OneShot {
        program: postgres_bin(paths, instance).join("psql.exe"),
        command_line: arguments(&client_arguments(
            instance,
            MAINTENANCE_DATABASE,
            &[
                "--no-psqlrc",
                "--quiet",
                "--no-align",
                "--tuples-only",
                "--field-separator=\t",
                "--set=ON_ERROR_STOP=1",
                &file_argument,
            ],
        )),
        working_dir: paths.run(),
        environment: environment(paths, instance).to_list(),
        log_file: output_file.path().to_path_buf(),
        timeout: SQL_TIMEOUT,
    };
    let result = oneshot::run(&command, None);
    let sql_path = sql_file.path().to_path_buf();
    drop(sql_file);
    let output = std::fs::read_to_string(output_file.path()).unwrap_or_default();
    drop(output_file);
    let code = result?;
    if code != 0 {
        return Err(RunError::Database {
            message: format!(
                "PostgreSQL {} refused the statement: {}",
                instance.name,
                without_file_prefix(&output, &sql_path).trim()
            ),
        });
    }
    Ok(output)
}

/// Removes the temporary file's path that `psql` puts in front of each error.
fn without_file_prefix(output: &str, sql_file: &Path) -> String {
    let prefix = format!("psql:{}:", sql_file.display());
    output.replace(&prefix, "line ")
}

/// Lists the databases of a running instance, without `postgres` and the templates.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
///
/// Returns the databases by name, with their size on disk.
pub fn list_databases(paths: &Paths, instance: &Instance) -> Result<Vec<DatabaseSize>, RunError> {
    let output = run_sql(paths, instance, LIST_DATABASES_SQL)?;
    Ok(parse_database_sizes(&output))
}

/// The query of [`list_databases`]. It works from any database, so it can end a script that
/// has `\connect`ed elsewhere (Create database reads the new list this way).
pub const LIST_DATABASES_SQL: &str = "SELECT datname, pg_database_size(datname) FROM pg_database
WHERE NOT datistemplate AND datname <> 'postgres'
ORDER BY datname;
";

/// Dumps one database with `pg_dump` into a plain `.sql` file, without owners and grants, so
/// it can be imported into a database of any name on any instance.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - the database to dump.
/// * `target` - the `.sql` file to write.
/// * `cancel` - set to `true` to stop `pg_dump`.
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
    let file_argument = format!("--file={}", target.display());
    let command = OneShot {
        program: postgres_bin(paths, instance).join("pg_dump.exe"),
        command_line: arguments(&client_arguments(
            instance,
            database,
            &[
                "--format=plain",
                "--encoding=UTF8",
                "--no-owner",
                "--no-privileges",
                &file_argument,
            ],
        )),
        working_dir: paths.run(),
        environment: environment(paths, instance).to_list(),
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
                "pg_dump could not back up {database} on {}: {}",
                instance.name,
                output.trim()
            ),
        });
    }
    Ok(())
}

/// What an import reads, who it runs as and how it reports.
pub struct ImportInput {
    /// A `.sql` file, or a `.sql.gz` when `gzip` is set.
    pub file: PathBuf,
    pub gzip: bool,
    /// The user `psql` signs in as, a user of the target database (roadmap 34.5); it owns
    /// what the import creates.
    pub user: ImportUser,
    /// Bytes of `file` read so far.
    pub read_bytes: Arc<AtomicU64>,
    /// Called now and then while the file is read.
    pub on_progress: Box<dyn FnMut(u64) + Send>,
}

/// Streams a dump into a database through the instance's `psql`, stopping at the first
/// error. `psql` signs in as the chosen user of the database with its own password, never
/// as `postgres`; its backslash commands are locked with `\restrict` before the dump starts,
/// and it runs in a job that lets it start no program. Lines that would create or switch
/// databases are skipped. The output of `psql` goes to [`import_log`].
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - the target database.
/// * `input` - the file, the user and the callbacks.
/// * `cancel` - set to `true` to stop `psql`.
///
/// Returns how many lines were skipped.
pub fn import_sql(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    input: ImportInput,
    cancel: &Arc<AtomicBool>,
) -> Result<u64, RunError> {
    let version =
        crate::builds::version_of_pin(&paths.bin(), instance.engine.component(), &instance.version);
    if !postgres::psql_can_restrict(&version) {
        return Err(RunError::Database {
            message: format!(
                "The psql of PostgreSQL {version} cannot lock its own commands (\restrict), so a file could run programs on this computer. PenDevo imports only with PostgreSQL 13.22, 14.19, 15.14, 16.10, 17.6, 18 or later; install a newer build of this series."
            ),
        });
    }
    feed_import(paths, instance, database, input, cancel)
}

/// Looks after the roles of an instance after each start and Re-attach; a failure is only
/// logged.
/// - Drops the temporary import roles that imports of earlier builds (roadmap 34.4) left
///   when they never ended (PenDevo was closed or the computer stopped).
/// - Gives each "All databases" user its rights on every database, also ones created outside
///   PenDevo, and turns one that earlier builds made a superuser into a normal user
///   (roadmap 34.8).
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
pub fn tidy_roles_after_start(paths: &Paths, instance: &Instance) {
    let roles = match run_sql(paths, instance, postgres::ROLE_NAMES_SQL) {
        Ok(output) => output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect::<Vec<String>>(),
        Err(error) => {
            tracing::warn!("Cannot list the roles of {}: {error}", instance.name);
            return;
        }
    };
    let leftovers: Vec<String> = roles
        .iter()
        .filter(|role| role.starts_with(postgres::IMPORT_ROLE_PREFIX))
        .cloned()
        .collect();
    // Only users PenDevo created and that still exist on the server.
    let all_users: Vec<&str> = instance
        .users
        .iter()
        .filter(|user| user.access == Access::All && roles.contains(&user.name))
        .map(|user| user.name.as_str())
        .collect();
    if leftovers.is_empty() && all_users.is_empty() {
        return;
    }
    let databases: Vec<String> = match list_databases(paths, instance) {
        Ok(list) => list.into_iter().map(|database| database.name).collect(),
        Err(error) => {
            tracing::warn!("Cannot list the databases of {}: {error}", instance.name);
            return;
        }
    };
    if !leftovers.is_empty() {
        match drop_leftover_roles(paths, instance, &leftovers, &databases) {
            Ok(()) => tracing::info!(
                "Dropped {} temporary import role(s) left on {}",
                leftovers.len(),
                instance.name
            ),
            Err(error) => tracing::warn!(
                "Cannot drop the temporary import roles left on {}: {error}",
                instance.name
            ),
        }
    }
    for user in all_users {
        if let Err(error) = give_all_databases_access(paths, instance, user, &databases) {
            tracing::warn!(
                "Cannot give {user} its access to all databases of {}: {error}",
                instance.name
            );
        }
    }
}

/// Drops temporary import roles left on the instance.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
/// * `roles` - the leftover roles.
/// * `databases` - every database of the instance except `postgres`.
fn drop_leftover_roles(
    paths: &Paths,
    instance: &Instance,
    roles: &[String],
    databases: &[String],
) -> Result<(), RunError> {
    let statements = postgres::drop_leftover_import_roles(roles, databases)
        .map_err(|error| RunError::Database { message: error.0 })?;
    run_sql(paths, instance, &statements.join("\n")).map(|_| ())
}

/// Gives an "All databases" user its rights on every database of the instance.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
/// * `user` - the user.
/// * `databases` - every database of the instance except `postgres`.
fn give_all_databases_access(
    paths: &Paths,
    instance: &Instance,
    user: &str,
    databases: &[String],
) -> Result<(), RunError> {
    let statements = postgres::all_databases_access(user, databases)
        .map_err(|error| RunError::Database { message: error.0 })?;
    run_sql(paths, instance, &statements.join("\n")).map(|_| ())
}

/// Runs `psql` as the import's user and streams the dump into it.
///
/// * `paths` - the app folders.
/// * `instance` - a running, initialized instance.
/// * `database` - the target database.
/// * `input` - the file, the user and the callbacks.
/// * `cancel` - set to `true` to stop `psql`.
///
/// Returns how many lines were skipped.
fn feed_import(
    paths: &Paths,
    instance: &Instance,
    database: &str,
    input: ImportInput,
    cancel: &Arc<AtomicBool>,
) -> Result<u64, RunError> {
    use crate::databases::import::{Counting, PostgresFilter, copy_postgres};
    use std::io::Write;

    let restrict_key = generate_password().map_err(|error| RunError::Database {
        message: format!("Cannot make a random key for the import: {error}"),
    })?;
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
    environment.set("PGPASSWORD", &input.user.password);
    let command = OneShot {
        program: postgres_bin(paths, instance).join("psql.exe"),
        command_line: arguments(&client_arguments_as(
            instance,
            &input.user.name,
            database,
            &["--no-psqlrc", "--quiet", "--set=ON_ERROR_STOP=1"],
        )),
        working_dir: paths.run(),
        environment: environment.to_list(),
        log_file: log.clone(),
        timeout: DUMP_TIMEOUT,
    };
    let outcome: Arc<std::sync::Mutex<(u64, Option<String>)>> =
        Arc::new(std::sync::Mutex::new((0, None)));
    let feeder_outcome = Arc::clone(&outcome);
    let feeder_cancel = Arc::clone(cancel);
    let feed = Box::new(move |pipe: std::fs::File| {
        let ImportInput {
            file,
            gzip,
            user: _,
            read_bytes,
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
        let mut filter = PostgresFilter::new();
        let mut last_report = 0;
        let mut after_line = || {
            let done = read_bytes.load(Ordering::Relaxed);
            if done >= last_report + 1024 * 1024 {
                last_report = done;
                on_progress(done);
            }
        };
        // From here on psql runs no backslash command but \unrestrict with this key, which
        // the dump cannot know.
        let head = format!("\\restrict {restrict_key}\n");
        let mut result = writer.write_all(head.as_bytes());
        if result.is_ok() {
            result = copy_postgres(
                &mut reader,
                &mut writer,
                &mut filter,
                &feeder_cancel,
                &mut after_line,
            );
        }
        let result = result.and_then(|()| writer.flush());
        on_progress(read_bytes.load(Ordering::Relaxed));
        let mut shared = crate::sync::lock(&feeder_outcome);
        shared.0 = filter.skipped();
        if let Err(error) = result {
            shared.1 = Some(format!("Cannot read {}: {error}", file.display()));
        }
    });
    let result = oneshot::run_alone_with_input(&command, Some(cancel), feed);
    let (skipped, feed_error) = crate::sync::lock(&outcome).clone();
    let code = result?;
    if code != 0 {
        let tail = log_tail_since(&log, log_start);
        return Err(RunError::Database {
            message: format!(
                "PostgreSQL stopped the import: {}{tail} See {}.",
                refusal_reason(&tail),
                log.display()
            ),
        });
    }
    if let Some(message) = feed_error {
        return Err(RunError::Database { message });
    }
    Ok(skipped)
}

/// Explains in words why an import was refused, when the output of `psql` shows that the
/// file tried something an import may not do.
///
/// * `output` - the last lines `psql` wrote.
///
/// Returns a sentence to put before the output, or nothing.
fn refusal_reason(output: &str) -> &'static str {
    if output.contains("backslash commands are restricted") {
        "the file holds a psql command (a line that starts with \\, such as \\! or \\copy), which PenDevo does not run in an import. "
    } else if output.contains("pg_execute_server_program")
        || output.contains("pg_write_server_files")
    {
        "the file tried to run a program or write a file on this computer, which an import may not do. "
    } else if output.contains("session_replication_role") || output.contains("is a system trigger")
    {
        "the file turns triggers off (a data-only dump made with pg_dump --disable-triggers), which only postgres may do. Make the dump again without --disable-triggers. "
    } else if output.contains("permission denied to create extension") {
        "the file creates an extension that is not trusted, which only postgres may create. Create it first as postgres (in Adminer or psql), then import again. "
    } else if output.contains("permission denied") || output.contains("must be owner of") {
        "the file tried to change something its user may not change (another database, a role or a setting of the server), which an import may not do. "
    } else {
        ""
    }
}

/// Returns the `bin` folder of the instance's build.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn postgres_bin(paths: &Paths, instance: &Instance) -> PathBuf {
    component_dir(&paths.bin(), instance.engine.component(), &instance.version).join("bin")
}

/// The environment of the server and its tools: the build's `bin` first on `PATH`, none of
/// the user's own `PG…` variables, UTF8 for clients, and only warnings and errors from the
/// server in the output PenDevo reads.
fn environment(paths: &Paths, instance: &Instance) -> Environment {
    let mut environment = Environment::from_system();
    for name in [
        "PGPASSWORD",
        "PGPASSFILE",
        "PGHOST",
        "PGHOSTADDR",
        "PGPORT",
        "PGUSER",
        "PGDATABASE",
        "PGSERVICE",
        "PGSERVICEFILE",
        "PGSYSCONFDIR",
        "PGDATA",
        "PGOPTIONS",
        "PGSSLMODE",
        "PGTZ",
    ] {
        environment.remove(name);
    }
    environment.set("PGCLIENTENCODING", "UTF8");
    environment.set("PGOPTIONS", "-c client_min_messages=warning");
    environment.prepend_path(&[postgres_bin(paths, instance)]);
    environment
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An extension that is not trusted gets its own message: create it as postgres first.
    #[test]
    fn refused_imports_say_why() {
        assert!(
            refusal_reason("ERROR:  permission denied to create extension \"postgis\"")
                .contains("Create it first as postgres")
        );
        assert!(
            refusal_reason("ERROR:  permission denied to create role").contains("may not change")
        );
        for output in [
            "ERROR:  permission denied to set parameter \"session_replication_role\"",
            "ERROR:  permission denied: \"RI_ConstraintTrigger_c_16410\" is a system trigger",
        ] {
            assert!(
                refusal_reason(output).contains("--disable-triggers"),
                "{output}"
            );
        }
        assert_eq!(refusal_reason("ERROR:  syntax error at or near \"(\""), "");
    }

    #[test]
    fn database_sizes_are_read_from_tab_separated_rows() {
        let output = "blog\t7700000\nshop\t8000000\n\n";
        assert_eq!(
            parse_database_sizes(output),
            vec![
                DatabaseSize {
                    name: "blog".to_owned(),
                    size_bytes: 7_700_000,
                },
                DatabaseSize {
                    name: "shop".to_owned(),
                    size_bytes: 8_000_000,
                },
            ]
        );
    }

    #[test]
    fn the_temporary_file_is_not_named_in_errors() {
        let file = Path::new("D:\\PenDevo\\data\\run\\x.sql");
        let output = "psql:D:\\PenDevo\\data\\run\\x.sql:3: ERROR:  role \"dev\" already exists";
        assert_eq!(
            without_file_prefix(output, file),
            "line 3: ERROR:  role \"dev\" already exists"
        );
    }
}
