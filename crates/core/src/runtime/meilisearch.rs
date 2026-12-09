//! Running a Meilisearch instance (roadmap milestone 18).
//!
//! - Start: `meilisearch.exe --config-file-path <etc>\config.toml` under the supervisor (see
//!   `services::meilisearch`). It listens on 127.0.0.1 only and always runs in the
//!   development environment, so its mini dashboard works with the master key on and off. It
//!   counts as ready once its port answers and `GET /health` says "available".
//! - Master key: on by default (design updates BG). When on, the key PenDevo made (a
//!   [`Secret`]) reaches the server in `MEILI_MASTER_KEY`, never in a file or on a command
//!   line, and PenDevo sends it with each request. `MEILI_*` variables of the user's own environment are left out, so
//!   only PenDevo's settings apply.
//! - Stop: the job is terminated, with no command first. Meilisearch has no shutdown command,
//!   and its data lives in LMDB, which commits each change whole: a killed server loses
//!   nothing it had reported done, and a task cut off while it ran is run again at the next
//!   start (checked for real: 300,000 documents killed half indexed came back complete).
//! - Indexes: `GET /stats`, one request for every index and its document count.
//! - Backups: `POST /dumps` makes a dump of the whole instance in
//!   `<data>\run\meilisearch-dumps\<instance>`; PenDevo moves it into the backup folder.
//! - Restore: the data folder is moved aside to `<instance>.before-restore` and the server
//!   starts with `--import-dump`; Meilisearch imports before it opens its port. If the import
//!   fails, the new folder is deleted and the old one put back. A restore cut short (PenDevo
//!   closed or killed) is undone the same way at the next start.
//! - The data folder holds the version that wrote it (`VERSION`). Meilisearch opens it only
//!   with that exact version: a newer build of the same release series starts with
//!   `--upgrade-db`, which upgrades the folder in place (it cannot go back to the older
//!   build); a build of another series is refused with a message, before Meilisearch does.
//!   Moving to another series is a new instance with Backup and Restore.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::api::IndexInfo;
use crate::builds::resolve::resolve;
use crate::catalog::compare_versions;
use crate::catalog::install::component_dir;
use crate::databases::instance::{Instance, series};
use crate::databases::secret::Secret;
use crate::paths::Paths;
use crate::power::Clock;
use crate::process::state::StateKind;
use crate::process::supervisor::{Service, ServiceSpec, ServiceStatus};
use crate::runtime::database_helpers::is_empty_folder;
use crate::runtime::env::Environment;
use crate::runtime::project::arguments;
use crate::runtime::slow_start::{
    DATABASE_START_LIMIT, StartControl, finish_start, start_limit_passed,
};
use crate::runtime::{RunError, STOP_EXTRA_WAIT};
use crate::services::meilisearch::{
    meilisearch_dump_dir, meilisearch_log, write_meilisearch_config,
};

/// A start that imports a dump may take this long: the port opens only after the import. A
/// normal start may take [`DATABASE_START_LIMIT`] while the process is alive (roadmap 36.11).
const IMPORT_TIMEOUT: Duration = Duration::from_secs(4 * 60 * 60);
/// One request to the HTTP API may take this long.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// A dump may take this long to be made.
const DUMP_TIMEOUT: Duration = Duration::from_secs(4 * 60 * 60);
/// Pause between two looks at a running task.
const TASK_POLL: Duration = Duration::from_millis(200);
/// How long a folder rename is tried again while another program (an antivirus scan, the
/// search indexer) still holds a file in it.
const RENAME_WAIT: Duration = Duration::from_secs(10);

/// The files Meilisearch writes into a data folder it has used; any of them means the folder
/// holds Meilisearch data.
const DATA_FILES: [&str; 2] = ["VERSION", "tasks"];

/// Added to the data folder's name while a restore runs: the data as it was before.
const BEFORE_RESTORE: &str = ".before-restore";
/// Added to the data folder's name of the old data once a restore worked, while it is deleted.
const REPLACED: &str = ".replaced";

/// One Meilisearch instance's server process.
pub struct MeilisearchServer {
    paths: Paths,
    clock: Arc<dyn Clock>,
    service: Option<Arc<Service>>,
    /// Lets Stop reach a start that runs on another thread.
    control: Arc<StartControl>,
}

impl std::fmt::Debug for MeilisearchServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MeilisearchServer")
            .field("status", &self.status())
            .finish()
    }
}

impl MeilisearchServer {
    /// Creates a stopped server.
    ///
    /// * `paths` - the app folders.
    /// * `clock` - the clock for start timeouts.
    pub fn new(paths: &Paths, clock: Arc<dyn Clock>) -> MeilisearchServer {
        MeilisearchServer {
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

    /// Returns whether the server is running now.
    pub fn is_running(&self) -> bool {
        self.status()
            .is_some_and(|status| status.state.kind() == StateKind::Running)
    }

    /// Starts the instance, creating its data folder on the first start. The caller saves
    /// the instance afterwards: `initialized` may change.
    ///
    /// * `instance` - the instance.
    ///
    /// Returns the status once it answers, or why it did not start.
    pub fn start(&mut self, instance: &mut Instance) -> Result<ServiceStatus, RunError> {
        self.start_reporting(instance, &|| {})
    }

    /// Starts the instance as [`MeilisearchServer::start`] does, and says when the first start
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
        let data_folder = instance.data_folder(self.paths.data());
        undo_cut_restore(&data_folder)?;
        self.start_with(instance, None, data_folder_made)
    }

    /// Takes over a running Meilisearch left from an earlier PenDevo session (Re-attach).
    ///
    /// * `instance` - the instance; it must be initialized.
    /// * `pid` - the running `meilisearch.exe`.
    ///
    /// Returns the status (Running), or why the process could not be taken over.
    pub fn adopt(&mut self, instance: &Instance, pid: u32) -> Result<ServiceStatus, RunError> {
        let config = write_meilisearch_config(&self.paths, instance)?;
        let spec = self.spec(instance, &config, None, false)?;
        let service = Service::new(spec, Arc::clone(&self.clock));
        let status = service
            .adopt(pid)
            .map_err(|error| RunError::ServiceFailed {
                service: service_label(&self.paths, instance),
                reason: format!("could not be re-attached ({error})"),
                log: meilisearch_log(&self.paths, instance),
                log_tail: Vec::new(),
            })?;
        self.service = Some(service);
        Ok(status)
    }

    /// Stops the instance and waits until it has exited and its port is free. The job is
    /// terminated: Meilisearch keeps every finished change through a kill (see the module
    /// notes).
    ///
    /// Returns the status after the stop, or `None` when it never ran.
    pub fn stop(&self) -> Option<ServiceStatus> {
        let service = self.service.as_ref()?;
        service.stop().ok()?;
        // Another thread may already be stopping it; wait for that stop too.
        Some(service.wait_while_stopping(STOP_EXTRA_WAIT))
    }

    /// Replaces all the instance's data with a dump (design updates AO.7). With `back_up_to`,
    /// a dump of the data as it is now is made there first (a stopped instance is started for
    /// it); nothing is replaced when that fails. Then the server restarts with the dump. When
    /// the import fails, the data as it was before is put back and the server runs again if
    /// it ran before. A stopped instance is left running with the new data. The caller saves
    /// the instance afterwards: `initialized` may change.
    ///
    /// * `instance` - the instance.
    /// * `dump` - the `.dump` file to import.
    /// * `back_up_to` - where to write the dump of the current data, or `None`.
    ///
    /// Returns the status once the server answers with the new data, or why the data was not
    /// replaced.
    pub fn restore(
        &mut self,
        instance: &mut Instance,
        dump: &Path,
        back_up_to: Option<&Path>,
    ) -> Result<ServiceStatus, RunError> {
        if !dump.is_file() {
            return Err(RunError::Database {
                message: format!("{} is not a file.", dump.display()),
            });
        }
        // A restore is no start the user can stop; a Stop of an earlier start no longer applies.
        self.control.reset();
        let was_running = self.is_running();
        if let Some(target) = back_up_to
            && instance.initialized
        {
            if !was_running {
                self.start(instance)?;
            }
            if let Err(error) = make_dump(&self.paths, instance, target) {
                if !was_running {
                    self.stop();
                }
                return Err(RunError::Database {
                    message: format!(
                        "The data was not replaced, because the backup before the restore failed: {error}"
                    ),
                });
            }
        }
        self.stop();
        let data_folder = instance.data_folder(self.paths.data());
        undo_cut_restore(&data_folder)?;
        let before = with_suffix(&data_folder, BEFORE_RESTORE);
        if data_folder.exists() {
            rename_folder(&data_folder, &before)?;
        } else {
            // An empty folder in its place, so a cut restore of a new instance is undone too.
            std::fs::create_dir_all(&before).map_err(|source| RunError::Io {
                action: "create",
                path: before.clone(),
                source,
            })?;
        }
        tracing::info!(
            "{}: restoring {}; the data as it was is kept in {} until the import worked",
            instance.name,
            dump.display(),
            before.display()
        );
        match self.start_with(instance, Some(dump), &|| {}) {
            Ok(status) => {
                drop_old_data(&data_folder);
                Ok(status)
            }
            Err(error) => {
                self.stop();
                tracing::warn!(
                    "{}: the dump could not be imported; putting the data back ({error})",
                    instance.name
                );
                if let Err(rollback) = undo_cut_restore(&data_folder) {
                    return Err(RunError::Database {
                        message: format!(
                            "The dump could not be imported ({error}), and the data as it was could not be put back: {rollback} It is in {}.",
                            before.display()
                        ),
                    });
                }
                let mut message = format!(
                    "The dump could not be imported, so the data as it was before is back. {error}"
                );
                if was_running && let Err(again) = self.start(instance) {
                    message.push_str(&format!(" It did not start again: {again}"));
                }
                Err(RunError::Database { message })
            }
        }
    }

    /// Starts `meilisearch.exe` with the instance's config, creating the data folder on a
    /// first start (not for an import: Meilisearch makes it then), and waits until it answers.
    ///
    /// * `instance` - the instance; `initialized` is set once it answered.
    /// * `import` - a dump to import, which needs the data folder to be missing.
    /// * `data_folder_made` - called once the data folder is made.
    fn start_with(
        &mut self,
        instance: &mut Instance,
        import: Option<&Path>,
        data_folder_made: &dyn Fn(),
    ) -> Result<ServiceStatus, RunError> {
        let config = write_meilisearch_config(&self.paths, instance)?;
        let data_folder = instance.data_folder(self.paths.data());
        crate::runtime::discard_half_made(&data_folder, instance.initialized)?;
        let mut made_now = false;
        let mut upgrade = false;
        if import.is_none() {
            upgrade = data_needs_upgrade(&self.paths, instance, &data_folder)?;
            if !instance.initialized && !holds_meilisearch_data(&data_folder) {
                if !is_empty_folder(&data_folder) {
                    return Err(RunError::Database {
                        message: format!(
                            "{} is not empty and holds no Meilisearch data. Empty it or pick another instance name.",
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
        }
        let api = Api::for_instance(instance)?;
        if upgrade {
            tracing::info!(
                "{}: the data folder was written by an older build of the same release series; Meilisearch upgrades it as it starts",
                instance.name
            );
        }
        let spec = self.spec(instance, &config, import, upgrade)?;
        let service = Service::new(spec, Arc::clone(&self.clock));
        self.service = Some(Arc::clone(&service));
        let label = service_label(&self.paths, instance);
        let log = meilisearch_log(&self.paths, instance);
        let log_start = std::fs::metadata(&log)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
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
            ready = wait_until_healthy(&api, &service, &*self.clock, since);
        }
        result?;
        let crashed = matches!(
            service.status().state,
            crate::process::state::ServiceState::Crashed { .. }
        );
        let mut outcome = finish_start(&service, ready, label, log.clone());
        // A server that ended by itself printed why.
        if crashed
            && let Err(RunError::ServiceFailed { reason, .. }) = &mut outcome
            && let Some(said) = last_error(&log, log_start)
        {
            reason.push_str(&format!(" (Meilisearch said: {said})"));
        }
        let status = outcome?;
        instance.initialized = true;
        Ok(status)
    }

    /// Returns how the server runs.
    ///
    /// * `instance` - the instance.
    /// * `config` - its `config.toml`.
    /// * `import` - a dump to import at the start, or `None`.
    /// * `upgrade` - let Meilisearch upgrade a data folder of an older build of the same
    ///   release series (`--upgrade-db`).
    fn spec(
        &self,
        instance: &Instance,
        config: &Path,
        import: Option<&Path>,
        upgrade: bool,
    ) -> Result<ServiceSpec, RunError> {
        let folder = component_dir(
            &self.paths.bin(),
            instance.engine.component(),
            &instance.version,
        );
        let mut list = vec![
            "--config-file-path".to_owned(),
            config.display().to_string(),
        ];
        if let Some(dump) = import {
            list.push("--import-dump".to_owned());
            list.push(dump.display().to_string());
        }
        if upgrade {
            list.push("--upgrade-db".to_owned());
        }
        let mut environment = Environment::from_system();
        environment.remove_starting_with("MEILI_");
        if let Some(key) = master_key(instance)? {
            environment.set("MEILI_MASTER_KEY", key);
        }
        Ok(ServiceSpec {
            name: service_label(&self.paths, instance),
            program: folder.join("meilisearch.exe"),
            command_line: arguments(&list),
            working_dir: self.paths.instance_etc(&instance.name),
            environment: environment.to_list(),
            log_file: meilisearch_log(&self.paths, instance),
            ports: vec![instance.port],
            ipv6_optional: false,
            ready_port: Some(instance.port),
            start_timeout: if import.is_some() {
                IMPORT_TIMEOUT
            } else {
                DATABASE_START_LIMIT
            },
            auto_restart: false,
            // A big index can take minutes to open (roadmap 36.11); an import keeps its own
            // limit and ends as before.
            slow_start: import.is_none(),
            graceful_stop: None,
            terminal: None,
        })
    }
}

/// Returns "Meilisearch 1.59.0 (meilisearch-1.59)" for messages.
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
fn service_label(paths: &Paths, instance: &Instance) -> String {
    let version =
        crate::builds::version_of_pin(&paths.bin(), instance.engine.component(), &instance.version);
    format!("Meilisearch {version} ({})", instance.name)
}

/// Returns the last `Error: ...` line Meilisearch printed before it exited, from the part of
/// its log written since `start`.
///
/// * `log` - the instance's `meilisearch.log`.
/// * `start` - the log's length before the start.
fn last_error(log: &Path, start: u64) -> Option<String> {
    let bytes = std::fs::read(log).ok()?;
    let start = usize::try_from(start).unwrap_or(0).min(bytes.len());
    let text = String::from_utf8_lossy(&bytes[start..]).into_owned();
    text.lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("Error: "))
        .map(|message| message.trim().to_owned())
}

/// Returns whether a data folder holds files Meilisearch made.
fn holds_meilisearch_data(folder: &Path) -> bool {
    DATA_FILES.iter().any(|name| folder.join(name).exists())
}

/// Checks the data folder's `VERSION` against the build before a start (see [`data_step`]).
///
/// * `paths` - the app folders.
/// * `instance` - the instance.
/// * `data_folder` - its data folder.
///
/// Returns whether Meilisearch must upgrade the folder as it starts, or why the build cannot
/// open it.
fn data_needs_upgrade(
    paths: &Paths,
    instance: &Instance,
    data_folder: &Path,
) -> Result<bool, RunError> {
    let Ok(text) = std::fs::read_to_string(data_folder.join("VERSION")) else {
        return Ok(false);
    };
    let Some(build) = resolve(&paths.bin(), instance.engine.component(), &instance.version) else {
        return Ok(false);
    };
    match data_step(text.trim(), &build.manifest.version) {
        Ok(step) => Ok(step == DataStep::Upgrade),
        Err(reason) => Err(RunError::Database {
            message: format!("{} cannot start: {reason}", instance.name),
        }),
    }
}

/// What a start does with a data folder written by another build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DataStep {
    /// The same version wrote it.
    Open,
    /// An older build of the same release series wrote it. Meilisearch opens a data folder
    /// only with the exact version that wrote it (checked for real: 1.56.2 refuses the data of
    /// 1.56.1), so the start lets it upgrade the folder (`--upgrade-db`); a build change
    /// within the series in Config keeps working that way.
    Upgrade,
}

/// Decides how a build opens a data folder.
///
/// * `data_version` - the version in the folder's `VERSION`; empty when unknown.
/// * `build_version` - the build's version.
///
/// Returns the step, or why the build cannot open the folder, with what to do: another
/// series needs a new instance with Backup and Restore; an older build cannot open data an
/// upgrade has changed.
fn data_step(data_version: &str, build_version: &str) -> Result<DataStep, String> {
    if data_version.is_empty() || data_version == build_version {
        return Ok(DataStep::Open);
    }
    let data_line = series(data_version);
    let build_line = series(build_version);
    if data_line != build_line {
        return Err(format!(
            "it holds Meilisearch {data_line} data, which Meilisearch {build_line} cannot open. Choose a {data_line} build in Config, or add an instance for {build_line} and move the data with Backup here and Restore there."
        ));
    }
    if compare_versions(data_version, build_version).is_gt() {
        return Err(format!(
            "its data was written by Meilisearch {data_version}, which Meilisearch {build_version} cannot open. Choose Meilisearch {data_version} or a newer {data_line} build in Config."
        ));
    }
    Ok(DataStep::Upgrade)
}

/// Returns a folder's path with text added to its name: `meilisearch-1.59.before-restore`.
///
/// * `folder` - the folder.
/// * `suffix` - the text to add.
fn with_suffix(folder: &Path, suffix: &str) -> PathBuf {
    let mut name = folder
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(suffix);
    folder.with_file_name(name)
}

/// Renames a folder, trying again for a while when another program holds a file in it.
///
/// * `from` - the folder.
/// * `to` - its new path, which must not exist.
fn rename_folder(from: &Path, to: &Path) -> Result<(), RunError> {
    let started = Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(source) => {
                if started.elapsed() >= RENAME_WAIT {
                    return Err(RunError::Io {
                        action: "rename",
                        path: from.to_path_buf(),
                        source,
                    });
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

/// Puts the data of a restore that did not finish back in place: when
/// `<instance>.before-restore` is there, whatever is in the data folder now is deleted and
/// the old data renamed back. Also finishes deleting old data a restore that worked left
/// behind.
///
/// * `data_folder` - the instance's data folder.
///
/// Returns why the old data could not be put back.
fn undo_cut_restore(data_folder: &Path) -> Result<(), RunError> {
    let replaced = with_suffix(data_folder, REPLACED);
    if replaced.exists() {
        let _ = std::fs::remove_dir_all(&replaced);
    }
    let before = with_suffix(data_folder, BEFORE_RESTORE);
    if !before.is_dir() {
        return Ok(());
    }
    if data_folder.exists() {
        std::fs::remove_dir_all(data_folder).map_err(|source| RunError::Io {
            action: "delete the data of the restore that did not finish in",
            path: data_folder.to_path_buf(),
            source,
        })?;
    }
    rename_folder(&before, data_folder)?;
    crate::applog::info(&format!(
        "Put the data as it was before a restore back in {}.",
        data_folder.display()
    ));
    Ok(())
}

/// Deletes the data a restore replaced. It is renamed first, so a delete cut short can never
/// be mistaken for a restore to undo.
///
/// * `data_folder` - the instance's data folder, which holds the new data.
fn drop_old_data(data_folder: &Path) {
    let before = with_suffix(data_folder, BEFORE_RESTORE);
    let replaced = with_suffix(data_folder, REPLACED);
    let _ = std::fs::remove_dir_all(&replaced);
    match rename_folder(&before, &replaced) {
        Ok(()) => {
            if let Err(error) = std::fs::remove_dir_all(&replaced) {
                tracing::warn!(
                    "Cannot delete the replaced data in {}: {error}",
                    replaced.display()
                );
            }
        }
        Err(error) => tracing::warn!("Cannot remove the replaced data: {error}"),
    }
}

/// Reads the plain master key of an instance.
///
/// * `instance` - a Meilisearch instance.
///
/// Returns `None` while the master key is off.
pub fn master_key(instance: &Instance) -> Result<Option<String>, RunError> {
    if !instance.config.master_key {
        return Ok(None);
    }
    let Some(secret) = &instance.config.master_key_secret else {
        return Err(RunError::Database {
            message: format!(
                "The master key of {} is on, but PenDevo has no key for it. Turn the Master key off and on again in Config.",
                instance.name
            ),
        });
    };
    reveal(secret, instance).map(Some)
}

/// Decrypts a stored master key.
///
/// * `secret` - the stored key.
/// * `instance` - its instance, for the message.
fn reveal(secret: &Secret, instance: &Instance) -> Result<String, RunError> {
    secret.reveal().map_err(|error| RunError::Database {
        message: format!(
            "Cannot read the stored master key of {} ({error}). It was saved by another Windows account; turn the Master key off and on again in Config.",
            instance.name
        ),
    })
}

/// PenDevo's client for an instance's HTTP API on 127.0.0.1, with the master key when it is
/// on. No proxy is used.
struct Api {
    base: String,
    key: Option<String>,
    agent: ureq::Agent,
}

impl Api {
    /// Creates the client of an instance.
    ///
    /// * `instance` - a Meilisearch instance.
    fn for_instance(instance: &Instance) -> Result<Api, RunError> {
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .user_agent(concat!("PenDevo/", env!("CARGO_PKG_VERSION")))
            .build();
        Ok(Api {
            base: format!("http://127.0.0.1:{}", instance.port.0),
            key: master_key(instance)?,
            agent: ureq::Agent::new_with_config(config),
        })
    }

    /// Sends a request and reads the answer.
    ///
    /// * `post` - `POST` with an empty body when true, else `GET`.
    /// * `path` - the path, such as `/stats`.
    ///
    /// Returns the status code and the body.
    fn send(&self, post: bool, path: &str) -> Result<(u16, String), String> {
        let url = format!("{}{path}", self.base);
        let result = if post {
            let mut request = self.agent.post(&url);
            if let Some(key) = &self.key {
                request = request.header("Authorization", &format!("Bearer {key}"));
            }
            request.send_empty()
        } else {
            let mut request = self.agent.get(&url);
            if let Some(key) = &self.key {
                request = request.header("Authorization", &format!("Bearer {key}"));
            }
            request.call()
        };
        let mut response = result.map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| error.to_string())?;
        Ok((status, body))
    }

    /// Sends a request and reads a JSON answer, turning a refusal into Meilisearch's own
    /// message.
    ///
    /// * `post` - `POST` when true, else `GET`.
    /// * `path` - the path.
    fn json(&self, post: bool, path: &str) -> Result<serde_json::Value, RunError> {
        let failed = |reason: String| RunError::Database {
            message: format!("Meilisearch did not answer {path}: {reason}"),
        };
        let (status, body) = self.send(post, path).map_err(failed)?;
        let value: serde_json::Value =
            serde_json::from_str(&body).map_err(|error| failed(format!("not JSON ({error})")))?;
        if (200..300).contains(&status) {
            return Ok(value);
        }
        let message = value
            .get("message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(body.as_str())
            .to_owned();
        Err(RunError::Database {
            message: format!("Meilisearch refused {path} ({status}): {message}"),
        })
    }

    /// Returns whether `GET /health` says "available".
    fn is_healthy(&self) -> bool {
        match self.json(false, "/health") {
            Ok(value) => {
                value.get("status").and_then(serde_json::Value::as_str) == Some("available")
            }
            Err(_) => false,
        }
    }
}

/// Waits until a started server says it is available.
///
/// * `api` - its client.
/// * `service` - the server; the wait ends when it stops running.
/// * `clock` - the server's clock.
/// * `since` - when the start began on that clock; the wait ends at the start limit.
///
/// Returns `true` once it says it is available.
fn wait_until_healthy(api: &Api, service: &Service, clock: &dyn Clock, since: Duration) -> bool {
    loop {
        if api.is_healthy() {
            return true;
        }
        if service.status().state.kind() != StateKind::Running || start_limit_passed(clock, since) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Reads the indexes of a running instance with their document counts, by name.
///
/// * `instance` - a running instance.
pub fn list_indexes(instance: &Instance) -> Result<Vec<IndexInfo>, RunError> {
    let stats = Api::for_instance(instance)?.json(false, "/stats")?;
    Ok(parse_indexes(&stats))
}

/// What the Copy key menu and its toast say when Meilisearch has no default search key
/// (design updates BG.4).
pub const NO_SEARCH_KEY: &str = "Meilisearch has no default search key; make one in the dashboard.";

/// The name Meilisearch gives the search-only key it makes with a master key.
const DEFAULT_SEARCH_KEY_NAME: &str = "Default Search API Key";

/// Reads Meilisearch's "Default Search API Key" of a running instance with the master key
/// (`GET /keys`), for Copy key › Search key (design updates BG.4). The key is not kept and
/// never logged.
///
/// * `instance` - a running instance with its master key on.
///
/// Returns the key, or `None` when Meilisearch has no such key (it was deleted in the
/// dashboard).
pub fn read_search_key(instance: &Instance) -> Result<Option<String>, RunError> {
    let keys = Api::for_instance(instance)?.json(false, "/keys?limit=1000")?;
    Ok(default_search_key(&keys))
}

/// Finds the default search key in the answer to `GET /keys`.
///
/// * `keys` - the answer: `{"results": [{"name": …, "key": …}, …]}`.
fn default_search_key(keys: &serde_json::Value) -> Option<String> {
    keys.get("results")?
        .as_array()?
        .iter()
        .find(|entry| {
            entry.get("name").and_then(serde_json::Value::as_str) == Some(DEFAULT_SEARCH_KEY_NAME)
        })?
        .get("key")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

/// Reads the indexes out of the answer to `GET /stats`.
///
/// * `stats` - the answer.
fn parse_indexes(stats: &serde_json::Value) -> Vec<IndexInfo> {
    let mut indexes = Vec::new();
    if let Some(map) = stats.get("indexes").and_then(serde_json::Value::as_object) {
        for (name, index) in map {
            indexes.push(IndexInfo {
                name: name.clone(),
                documents: index
                    .get("numberOfDocuments")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0),
            });
        }
    }
    indexes.sort_by(|first, second| first.name.cmp(&second.name));
    indexes
}

/// How much of a dump, uncompressed, is read to find its `metadata.json`; a file that gets
/// this far as a tar archive without an error is taken as a dump.
const DUMP_CHECK_LIMIT: u64 = 64 * 1024 * 1024;

/// Returns whether a file is a Meilisearch dump: a gzip-compressed tar archive with
/// `metadata.json` at its top, as Meilisearch writes them. Only the start of the file is
/// read (at most [`DUMP_CHECK_LIMIT`] uncompressed), so a restore can refuse another file
/// before it stops or changes anything (design updates AP.7).
///
/// * `path` - the `.dump` file.
pub fn is_meilisearch_dump(path: &Path) -> bool {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let reader = flate2::read::GzDecoder::new(file).take(DUMP_CHECK_LIMIT);
    let mut archive = tar::Archive::new(reader);
    let Ok(entries) = archive.entries() else {
        return false;
    };
    let mut any_entry = false;
    for entry in entries {
        let Ok(entry) = entry else {
            break;
        };
        any_entry = true;
        let Ok(name) = entry.path() else {
            continue;
        };
        if name == Path::new("metadata.json") || name == Path::new("./metadata.json") {
            return true;
        }
    }
    // The archive ended (or broke off) without metadata.json: a dump only when the check
    // stopped at its limit inside a valid archive.
    any_entry && archive.into_inner().limit() == 0
}

/// Returns the message for a file that is not a Meilisearch dump (design updates AP.7).
///
/// * `path` - the file.
pub fn not_a_dump_message(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    format!(
        "{name} is not a Meilisearch dump. Nothing was restored; pick a .dump file made by Backup or by Meilisearch."
    )
}

/// Makes a dump of every index of a running instance and puts it at `target` (a backup
/// file, `dump-<date>-<reason>.dump`). The dump is moved in as `.part` first and renamed
/// when complete, so a backup file is never half written. A dump cannot be cancelled.
///
/// * `paths` - the app folders.
/// * `instance` - a running instance.
/// * `target` - the backup file to write.
pub fn make_dump(paths: &Paths, instance: &Instance, target: &Path) -> Result<(), RunError> {
    let api = Api::for_instance(instance)?;
    let enqueued = api.json(true, "/dumps")?;
    let Some(task) = enqueued.get("taskUid").and_then(serde_json::Value::as_u64) else {
        return Err(RunError::Database {
            message: format!("Meilisearch gave no task for the dump: {enqueued}"),
        });
    };
    let finished = wait_for_task(&api, task, DUMP_TIMEOUT)?;
    let Some(uid) = finished
        .get("details")
        .and_then(|details| details.get("dumpUid"))
        .and_then(serde_json::Value::as_str)
    else {
        return Err(RunError::Database {
            message: format!("Meilisearch did not name the dump it made: {finished}"),
        });
    };
    let made = meilisearch_dump_dir(paths, instance).join(format!("{uid}.dump"));
    let partial = crate::databases::backup::partial_path(target);
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).map_err(|source| RunError::Io {
            action: "create",
            path: folder.to_path_buf(),
            source,
        })?;
    }
    let moved = move_file(&made, &partial).and_then(|()| std::fs::rename(&partial, target));
    if let Err(source) = moved {
        let _ = std::fs::remove_file(&partial);
        let _ = std::fs::remove_file(&made);
        return Err(RunError::Io {
            action: "move the dump to",
            path: target.to_path_buf(),
            source,
        });
    }
    Ok(())
}

/// Moves a file, copying it when a rename is not possible (another drive).
///
/// * `from` - the file.
/// * `to` - its new path.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    std::fs::remove_file(from)
}

/// Waits until a task has ended.
///
/// * `api` - the instance's client.
/// * `task` - the task's uid.
/// * `timeout` - the longest wait.
///
/// Returns the task as Meilisearch shows it once it succeeded, or why it did not.
fn wait_for_task(api: &Api, task: u64, timeout: Duration) -> Result<serde_json::Value, RunError> {
    let started = Instant::now();
    loop {
        let value = api.json(false, &format!("/tasks/{task}"))?;
        match value.get("status").and_then(serde_json::Value::as_str) {
            Some("succeeded") => return Ok(value),
            Some("failed" | "canceled") => {
                let reason = value
                    .get("error")
                    .and_then(|error| error.get("message"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("no reason given");
                return Err(RunError::Database {
                    message: format!("Meilisearch task {task} failed: {reason}"),
                });
            }
            _ => {}
        }
        if started.elapsed() > timeout {
            return Err(RunError::Database {
                message: format!("Meilisearch task {task} did not end in time."),
            });
        }
        std::thread::sleep(TASK_POLL);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes a small gzip-compressed tar archive with a dump's `metadata.json`.
    ///
    /// * `path` - where to write it.
    pub(crate) fn write_tar_gz(path: &Path) {
        let file = std::fs::File::create(path).unwrap();
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(encoder);
        let body = br#"{"dumpVersion":"V6"}"#;
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "metadata.json", &body[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }

    /// Only a gzip-compressed tar archive with metadata.json passes as a dump; a text file,
    /// gzipped text, another archive, an empty or a missing file do not, and the message
    /// names the file (design updates AP.7).
    #[test]
    fn only_a_gzipped_tar_archive_is_a_dump() {
        let folder = temp_folder("dump-check");
        let dump = folder.join("good.dump");
        write_tar_gz(&dump);
        assert!(is_meilisearch_dump(&dump));

        let text = folder.join("text.dump");
        std::fs::write(&text, b"this is not a dump").unwrap();
        assert!(!is_meilisearch_dump(&text));

        let gzipped = folder.join("gzipped.dump");
        let file = std::fs::File::create(&gzipped).unwrap();
        let mut encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        std::io::Write::write_all(&mut encoder, &[b'x'; 2048]).unwrap();
        encoder.finish().unwrap();
        assert!(!is_meilisearch_dump(&gzipped));

        // A tar archive without metadata.json is not a dump either.
        let other = folder.join("other.dump");
        let file = std::fs::File::create(&other).unwrap();
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "notes.txt", &b"note"[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
        assert!(!is_meilisearch_dump(&other));

        let empty = folder.join("empty.dump");
        std::fs::write(&empty, b"").unwrap();
        assert!(!is_meilisearch_dump(&empty));
        assert!(!is_meilisearch_dump(&folder.join("missing.dump")));

        assert_eq!(
            not_a_dump_message(&text),
            "text.dump is not a Meilisearch dump. Nothing was restored; pick a .dump file made by Backup or by Meilisearch."
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn temp_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-meili-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn indexes_are_read_from_stats_by_name() {
        let stats = serde_json::json!({
            "databaseSize": 1,
            "indexes": {
                "movies": {"numberOfDocuments": 2, "isIndexing": false},
                "books": {"numberOfDocuments": 12480},
                "odd": {}
            }
        });
        assert_eq!(
            parse_indexes(&stats),
            [
                IndexInfo {
                    name: "books".to_owned(),
                    documents: 12480
                },
                IndexInfo {
                    name: "movies".to_owned(),
                    documents: 2
                },
                IndexInfo {
                    name: "odd".to_owned(),
                    documents: 0
                },
            ]
        );
        assert!(parse_indexes(&serde_json::json!({})).is_empty());
    }

    /// A restore cut short leaves `.before-restore`: the next start deletes what the import
    /// wrote and puts the old data back. Old data left by a restore that worked is deleted.
    #[test]
    fn a_restore_cut_short_is_undone_at_the_next_start() {
        let root = temp_folder("undo");
        let data = root.join("meilisearch-1.59");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("VERSION"), "half imported").unwrap();
        let before = with_suffix(&data, BEFORE_RESTORE);
        std::fs::create_dir_all(&before).unwrap();
        std::fs::write(before.join("VERSION"), "1.59.0").unwrap();
        let replaced = with_suffix(&data, REPLACED);
        std::fs::create_dir_all(replaced.join("tasks")).unwrap();
        undo_cut_restore(&data).unwrap();
        assert_eq!(
            std::fs::read_to_string(data.join("VERSION")).unwrap(),
            "1.59.0"
        );
        assert!(!before.exists());
        assert!(!replaced.exists());
        undo_cut_restore(&data).unwrap();
        assert!(data.join("VERSION").is_file(), "nothing to undo");

        std::fs::create_dir_all(&before).unwrap();
        drop_old_data(&data);
        assert!(!before.exists());
        assert!(!replaced.exists());
        assert!(data.is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_error_meilisearch_printed_last_is_read_from_its_log() {
        let root = temp_folder("error");
        let log = root.join("meilisearch.log");
        std::fs::write(&log, "Error: an old one\n").unwrap();
        let start = std::fs::metadata(&log).unwrap().len();
        assert_eq!(last_error(&log, start), None);
        std::fs::write(
            &log,
            "Error: an old one\n2026 ERROR meilisearch: error=bad\nError: database already exists\n",
        )
        .unwrap();
        assert_eq!(
            last_error(&log, start).as_deref(),
            Some("database already exists")
        );
        assert_eq!(last_error(&root.join("missing.log"), 0), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_newer_build_of_the_series_upgrades_the_data_and_others_are_refused() {
        assert_eq!(data_step("1.59.0", "1.59.0"), Ok(DataStep::Open));
        assert_eq!(data_step("", "1.59.0"), Ok(DataStep::Open));
        assert_eq!(data_step("1.59.0", "1.59.2"), Ok(DataStep::Upgrade));
        let older = data_step("1.59.2", "1.59.0").unwrap_err();
        assert!(older.contains("written by Meilisearch 1.59.2"), "{older}");
        let other = data_step("1.58.0", "1.59.0").unwrap_err();
        assert!(other.contains("Meilisearch 1.58 data"), "{other}");
        assert!(other.contains("Backup here and Restore there"), "{other}");
        assert!(data_step("1.59.0", "1.58.0").is_err());
    }

    #[test]
    fn data_folders_are_told_apart() {
        let root = temp_folder("data");
        assert!(is_empty_folder(&root.join("missing")));
        assert!(is_empty_folder(&root));
        assert!(!holds_meilisearch_data(&root));
        std::fs::write(root.join("VERSION"), "1.59.0").unwrap();
        assert!(holds_meilisearch_data(&root));
        assert_eq!(
            with_suffix(&root.join("meilisearch-1.59"), BEFORE_RESTORE),
            root.join("meilisearch-1.59.before-restore")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn the_master_key_is_read_only_while_it_is_on() {
        use crate::databases::instance::Engine;
        let mut instance = Instance {
            pinned_build: None,
            name: "meilisearch-1.59".to_owned(),
            engine: Engine::Meilisearch,
            version: "1.59.0".to_owned(),
            port: crate::ports::Port(7701),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        };
        instance.config.master_key = false;
        assert_eq!(master_key(&instance).unwrap(), None);
        instance.config.master_key = true;
        let error = master_key(&instance).unwrap_err().to_string();
        assert!(error.contains("no key"), "{error}");
        instance.config.master_key_secret = Some(Secret::protect("0123456789abcdefABCD").unwrap());
        assert_eq!(
            master_key(&instance).unwrap().as_deref(),
            Some("0123456789abcdefABCD")
        );
        instance.config.master_key = false;
        assert_eq!(master_key(&instance).unwrap(), None, "kept while off");
    }

    #[test]
    fn the_default_search_key_is_found_by_its_name() {
        let keys = serde_json::json!({
            "results": [
                {"name": "Default Admin API Key", "key": "admin-key", "actions": ["*"]},
                {"name": "Default Search API Key", "key": "search-key", "actions": ["search"]},
                {"name": null, "key": "other-key", "actions": ["search"]}
            ],
            "offset": 0, "limit": 1000, "total": 3
        });
        assert_eq!(default_search_key(&keys).as_deref(), Some("search-key"));
        let deleted = serde_json::json!({
            "results": [{"name": "Default Admin API Key", "key": "admin-key"}]
        });
        assert_eq!(default_search_key(&deleted), None);
        assert_eq!(default_search_key(&serde_json::json!({})), None);
    }
}
