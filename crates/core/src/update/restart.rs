//! Replacing PenDevo's files in place and restarting (roadmap 27.3; milestone 27, decisions 3
//! and 4).
//!
//! Once everything has stopped, the running PenDevo:
//! 1. writes `<data>\\update\\pending.json` (the versions, the folder, what ran before), then
//!    renames `pendevo.exe` and `pendevo-cli.exe` to `.old` and puts the new files in their
//!    place ([`swap`]);
//! 2. closes its window and, as its last work, starts the new `pendevo.exe` and watches it
//!    ([`restart_and_watch`]): the new version notes in `pending.json` that it has loaded
//!    ([`after_load`]). When it ends first, or has not loaded within [`START_LIMIT`], the old
//!    version puts the `.old` files back ([`restore`]), writes
//!    `<data>\\update\\rolled-back.json` with the reason, and starts itself again.
//! 3. The new version starts again what ran before and deletes the `.old` files once the old
//!    process has ended ([`remove_old_files_patiently`]).
//!
//! When the old process could not watch (the PC was turned off, say), the next launch of the
//! new version finds that its first launch never loaded and goes back by itself
//! ([`at_launch`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::settings::{read_json, write_json};
use crate::update::install::{APP_FILE, APP_FILES, cannot_write, update_folder};

/// The exit code of a PenDevo that hands its start over to another one: a second start while
/// one runs, or a start that put the old version back and started it. The old version's watch
/// and the `pendevo` command keep waiting for the other PenDevo instead of counting it as a
/// failed start.
pub const HANDED_OVER_EXIT_CODE: u32 = 75;

/// How long the new version may take to load before the old one goes back.
pub const START_LIMIT: Duration = Duration::from_secs(120);

/// How often the watch looks at the new version.
const WATCH_POLL: Duration = Duration::from_millis(250);

/// How long the watch waits for a new version it ended to be gone.
const END_WAIT: Duration = Duration::from_secs(10);

/// The file that keeps track of an update across the restart.
const PENDING_FILE: &str = "pending.json";

/// The file that tells the old version, started again, why the new one did not start.
const ROLLED_BACK_FILE: &str = "rolled-back.json";

/// The end of the name of a replaced file, kept until the new version has started.
const OLD_SUFFIX: &str = ".old";

/// The end of the name of a new file, copied next to the old one before the swap.
const NEW_SUFFIX: &str = ".new";

/// The end of the name of a new file that could not be deleted when going back.
const FAILED_SUFFIX: &str = ".failed";

/// How often, and how many times, the new version tries to delete the `.old` files while the
/// old process (or a `pendevo` command) still runs from them.
const CLEANUP_PAUSE: Duration = Duration::from_secs(1);
const CLEANUP_TRIES: u32 = 120;

/// What ran before an update, to start again after the restart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResumeList {
    /// The Web proxy ran.
    pub proxy: bool,
    /// Mailpit ran.
    pub mailpit: bool,
    /// The database instances that ran, by name.
    pub instances: Vec<String>,
    /// The projects that ran, by name.
    pub projects: Vec<String>,
}

impl ResumeList {
    /// Returns whether nothing ran.
    pub fn is_empty(&self) -> bool {
        !self.proxy && !self.mailpit && self.instances.is_empty() && self.projects.is_empty()
    }
}

/// How far an update has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingState {
    /// The files are being replaced.
    Swapping,
    /// The new files are in place; the new version has not loaded yet.
    Swapped,
    /// The new version has loaded; the `.old` files are deleted next.
    Loaded,
}

/// `<data>\\update\\pending.json`: an update between the swap and the new version's clean-up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUpdate {
    /// The version before the update.
    pub from: String,
    /// The version being installed.
    pub to: String,
    /// The folder of `pendevo.exe`.
    pub app_dir: PathBuf,
    pub state: PendingState,
    /// How many times the new version has started (and claimed the single-instance lock).
    #[serde(default)]
    pub launches: u32,
    /// The old process that watches the new one, while it does.
    #[serde(default)]
    pub watcher_pid: Option<u32>,
    /// The new version's process of its last start.
    #[serde(default)]
    pub app_pid: Option<u32>,
    /// What ran before the update.
    #[serde(default)]
    pub resume: ResumeList,
}

/// `<data>\\update\\rolled-back.json`: the new version did not start and the old one is back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackRecord {
    /// The version that did not start.
    pub failed: String,
    /// The version PenDevo went back to.
    pub restored: String,
    /// Why the new version did not start.
    pub reason: String,
    /// What ran before the update, to start again.
    #[serde(default)]
    pub resume: ResumeList,
}

/// Returns `<data>\\update\\pending.json`.
///
/// * `data` - PenDevo's data folder.
pub fn pending_path(data: &Path) -> PathBuf {
    update_folder(data).join(PENDING_FILE)
}

/// Returns `<data>\\update\\rolled-back.json`.
///
/// * `data` - PenDevo's data folder.
pub fn rolled_back_path(data: &Path) -> PathBuf {
    update_folder(data).join(ROLLED_BACK_FILE)
}

/// Reads the pending update.
///
/// * `data` - PenDevo's data folder.
///
/// Returns it, or `None` when there is none (or it cannot be read).
pub fn read_pending(data: &Path) -> Option<PendingUpdate> {
    read_json(&pending_path(data)).ok().flatten()
}

/// Writes the pending update.
///
/// * `data` - PenDevo's data folder.
/// * `pending` - the update.
///
/// Returns why it could not be written, if it could not.
fn write_pending(data: &Path, pending: &PendingUpdate) -> Result<(), String> {
    write_json(&pending_path(data), pending).map_err(|error| error.to_string())
}

/// Returns a file of PenDevo's folder with an end added to its name: `pendevo.exe.old`.
///
/// * `app_dir` - PenDevo's folder.
/// * `name` - the file name.
/// * `suffix` - the end to add.
fn with_suffix(app_dir: &Path, name: &str, suffix: &str) -> PathBuf {
    app_dir.join(format!("{name}{suffix}"))
}

/// Puts the new files in place of the running ones: each is copied next to the old one
/// first, so nothing changes when the folder cannot be written; then each old file is renamed
/// to `.old` (Windows allows that for a running exe) and the new one takes its name. Any step
/// that fails puts everything back. Call it only once everything has stopped.
///
/// * `data` - PenDevo's data folder, for `pending.json`.
/// * `app_dir` - the folder of `pendevo.exe`.
/// * `staging` - the folder with the new files.
/// * `from` - the running version.
/// * `to` - the new version.
/// * `resume` - what ran before, to start again after the restart.
///
/// Returns `Ok(())` once the new files are in place, or why nothing was changed.
pub fn swap(
    data: &Path,
    app_dir: &Path,
    staging: &Path,
    from: &str,
    to: &str,
    resume: &ResumeList,
) -> Result<(), String> {
    for name in APP_FILES {
        if !staging.join(name).is_file() {
            return Err(format!("The downloaded update has no {name}."));
        }
    }
    let remove_new_files = || {
        for name in APP_FILES {
            let _ = std::fs::remove_file(with_suffix(app_dir, name, NEW_SUFFIX));
        }
    };
    for name in APP_FILES {
        let new = with_suffix(app_dir, name, NEW_SUFFIX);
        let _ = std::fs::remove_file(&new);
        if let Err(error) = std::fs::copy(staging.join(name), &new) {
            remove_new_files();
            return Err(cannot_write(app_dir, &error));
        }
    }
    for name in APP_FILES {
        let old = with_suffix(app_dir, name, OLD_SUFFIX);
        if old.exists() && std::fs::remove_file(&old).is_err() {
            remove_new_files();
            return Err(format!(
                "{} from an earlier update is still in use. Close every pendevo command, then try again.",
                old.display()
            ));
        }
    }
    let mut pending = PendingUpdate {
        from: from.to_owned(),
        to: to.to_owned(),
        app_dir: app_dir.to_path_buf(),
        state: PendingState::Swapping,
        launches: 0,
        watcher_pid: None,
        app_pid: None,
        resume: resume.clone(),
    };
    if let Err(error) = write_pending(data, &pending) {
        remove_new_files();
        return Err(error);
    }
    let mut moved: Vec<(&str, bool)> = Vec::new();
    for name in APP_FILES {
        let target = app_dir.join(name);
        let old = with_suffix(app_dir, name, OLD_SUFFIX);
        let had_old = target.exists();
        if had_old && let Err(error) = std::fs::rename(&target, &old) {
            undo_swap(data, app_dir, &moved);
            return Err(format!("Cannot rename {}: {error}", target.display()));
        }
        if let Err(error) = std::fs::rename(with_suffix(app_dir, name, NEW_SUFFIX), &target) {
            if had_old {
                let _ = std::fs::rename(&old, &target);
            }
            undo_swap(data, app_dir, &moved);
            return Err(format!("Cannot put the new {name} in place: {error}"));
        }
        moved.push((name, had_old));
    }
    pending.state = PendingState::Swapped;
    if let Err(error) = write_pending(data, &pending) {
        undo_swap(data, app_dir, &moved);
        return Err(error);
    }
    tracing::info!("Update: the files of PenDevo {to} are in place of {from}'s");
    Ok(())
}

/// Puts back the files a failed swap had replaced, deletes the new files beside them and the
/// pending update.
///
/// * `data` - PenDevo's data folder.
/// * `app_dir` - the folder of `pendevo.exe`.
/// * `moved` - the files replaced so far, each with whether there was an old one.
fn undo_swap(data: &Path, app_dir: &Path, moved: &[(&str, bool)]) {
    for (name, had_old) in moved.iter().rev() {
        let target = app_dir.join(name);
        let _ = std::fs::remove_file(&target);
        if *had_old {
            let _ = std::fs::rename(with_suffix(app_dir, name, OLD_SUFFIX), &target);
        }
    }
    for name in APP_FILES {
        let _ = std::fs::remove_file(with_suffix(app_dir, name, NEW_SUFFIX));
    }
    let _ = std::fs::remove_file(pending_path(data));
}

/// Goes back to the old version: each `.old` file takes its name again (a new file that
/// cannot be deleted is renamed to `.failed`), `rolled-back.json` says why, and the pending
/// update is deleted. The new version must have ended.
///
/// * `data` - PenDevo's data folder.
/// * `pending` - the update that did not start.
/// * `reason` - why the new version did not start.
///
/// Returns what was written to `rolled-back.json`, or why the files could not be put back.
pub fn restore(
    data: &Path,
    pending: &PendingUpdate,
    reason: &str,
) -> Result<RollbackRecord, String> {
    let app_dir = &pending.app_dir;
    for name in APP_FILES {
        let old = with_suffix(app_dir, name, OLD_SUFFIX);
        if !old.exists() {
            continue;
        }
        let target = app_dir.join(name);
        if target.exists() && !remove_patiently(&target, END_WAIT) {
            let failed = with_suffix(app_dir, name, FAILED_SUFFIX);
            let _ = std::fs::remove_file(&failed);
            std::fs::rename(&target, &failed)
                .map_err(|error| format!("Cannot move {} away: {error}", target.display()))?;
        }
        std::fs::rename(&old, &target)
            .map_err(|error| format!("Cannot put {} back: {error}", target.display()))?;
    }
    let record = RollbackRecord {
        failed: pending.to.clone(),
        restored: pending.from.clone(),
        reason: reason.to_owned(),
        resume: pending.resume.clone(),
    };
    if let Err(error) = write_json(&rolled_back_path(data), &record) {
        tracing::warn!("Update: cannot write the rollback notice: {error}");
    }
    let _ = std::fs::remove_file(pending_path(data));
    tracing::warn!(
        "Update: PenDevo {} did not start ({reason}); PenDevo {} is back",
        pending.to,
        pending.from
    );
    Ok(record)
}

/// Deletes a file, trying again for a while when it is still in use.
///
/// * `path` - the file.
/// * `wait` - how long to keep trying.
///
/// Returns whether the file is gone.
fn remove_patiently(path: &Path, wait: Duration) -> bool {
    let started = Instant::now();
    loop {
        match std::fs::remove_file(path) {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) if started.elapsed() < wait => std::thread::sleep(Duration::from_millis(200)),
            Err(_) => return false,
        }
    }
}

/// Returns whether a process with this ID runs.
///
/// * `pid` - the process ID.
#[cfg(windows)]
fn runs(pid: u32) -> bool {
    match crate::platform::windows::open_process(pid) {
        Ok(Some(process)) => matches!(process.wait(Some(Duration::ZERO)), Ok(None)),
        Ok(None) => false,
        // A process PenDevo may not open still runs.
        Err(_) => true,
    }
}

/// What the old version's watch saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEnd {
    /// The new version loaded.
    Loaded,
    /// The new version did not start; why.
    Failed(String),
}

/// Watches the new version until it has loaded, ended or run out of time.
///
/// * `data` - PenDevo's data folder.
/// * `child` - the new version the watch started; `None` when it could not be started.
/// * `limit` - how long the new version may take to load.
///
/// Returns what the watch saw.
#[cfg(windows)]
pub fn watch(
    data: &Path,
    child: Option<&crate::platform::windows::ChildProcess>,
    limit: Duration,
) -> WatchEnd {
    let started = Instant::now();
    let mut ours = child;
    loop {
        let pending = read_pending(data);
        let Some(pending) = pending else {
            // Deleted by the new version once its clean-up was done.
            return WatchEnd::Loaded;
        };
        if pending.state == PendingState::Loaded {
            return WatchEnd::Loaded;
        }
        if let Some(process) = ours
            && let Ok(Some(code)) = process.wait(Some(Duration::ZERO))
        {
            if code != HANDED_OVER_EXIT_CODE {
                return WatchEnd::Failed(format!(
                    "PenDevo {} ended {} before it finished starting.",
                    pending.to,
                    exit_code_text(code)
                ));
            }
            // Another start of the new version (a pendevo command, say) holds the lock and
            // loads: it is watched by its process ID from here.
            ours = None;
        }
        if ours.is_none()
            && pending.launches > 0
            && let Some(pid) = pending.app_pid
            && !runs(pid)
        {
            return WatchEnd::Failed(format!(
                "PenDevo {} ended before it finished starting.",
                pending.to
            ));
        }
        if started.elapsed() >= limit {
            return WatchEnd::Failed(format!(
                "PenDevo {} did not finish starting within {} seconds.",
                pending.to,
                limit.as_secs()
            ));
        }
        std::thread::sleep(WATCH_POLL);
    }
}

/// Describes an exit code: `with exit code 3`, or in hex for Windows' error codes.
///
/// * `code` - the exit code.
fn exit_code_text(code: u32) -> String {
    if code >= 0x8000_0000 {
        format!("with exit code 0x{code:08X}")
    } else {
        format!("with exit code {code}")
    }
}

/// What [`restart_and_watch`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartEnd {
    /// There was no update to restart into.
    Nothing,
    /// The new version has loaded.
    Updated(String),
    /// The new version did not start; the old one is back and was started again.
    RolledBack(RollbackRecord),
}

/// The old version's last work after its window closed: starts the new `pendevo.exe`,
/// watches it, and goes back when it does not load. Call it only after the single-instance
/// lock and the command pipe are released.
///
/// * `data` - PenDevo's data folder.
///
/// Returns what happened.
#[cfg(windows)]
pub fn restart_and_watch(data: &Path) -> RestartEnd {
    use crate::platform::windows::{start_on_its_own, terminate_process};

    let Some(mut pending) = read_pending(data) else {
        return RestartEnd::Nothing;
    };
    if pending.state != PendingState::Swapped {
        return RestartEnd::Nothing;
    }
    pending.watcher_pid = Some(std::process::id());
    if let Err(error) = write_pending(data, &pending) {
        tracing::warn!("Update: {error}");
    }
    let app = pending.app_dir.join(APP_FILE);
    tracing::info!(
        "Update: starting PenDevo {} ({})",
        pending.to,
        app.display()
    );
    let started = start_on_its_own(&app, &[]);
    let end = match &started {
        Ok(child) => watch(data, Some(child), START_LIMIT),
        Err(error) => WatchEnd::Failed(format!(
            "Windows could not start {}: {error}",
            app.display()
        )),
    };
    let reason = match end {
        WatchEnd::Loaded => {
            tracing::info!("Update: PenDevo {} has started", pending.to);
            return RestartEnd::Updated(pending.to);
        }
        WatchEnd::Failed(reason) => reason,
    };
    // End what is left of the new version: the watch's own start, or the start it handed
    // over to.
    let latest = read_pending(data).unwrap_or(pending);
    let mut ended: Vec<u32> = Vec::new();
    if let Ok(child) = &started {
        ended.push(child.pid());
    }
    if let Some(pid) = latest.app_pid {
        ended.push(pid);
    }
    for pid in ended {
        if runs(pid) {
            let _ = terminate_process(pid, 1);
            if let Ok(Some(process)) = crate::platform::windows::open_process(pid) {
                let _ = process.wait(Some(END_WAIT));
            }
        }
    }
    let record = match restore(data, &latest, &reason) {
        Ok(record) => record,
        Err(error) => {
            tracing::warn!("Update: cannot go back to PenDevo {}: {error}", latest.from);
            return RestartEnd::Nothing;
        }
    };
    if let Err(error) = start_on_its_own(&app, &[]) {
        tracing::warn!(
            "Update: cannot start PenDevo {} again: {error}",
            latest.from
        );
    }
    RestartEnd::RolledBack(record)
}

/// What a start of PenDevo does about a pending update, right after it claimed the
/// single-instance lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchCheck {
    /// Start as usual.
    Continue,
    /// End at once with [`HANDED_OVER_EXIT_CODE`]: the old version's watch is going back.
    Exit,
    /// The files were put back: start this `pendevo.exe` (the old version) and end with
    /// [`HANDED_OVER_EXIT_CODE`].
    Reopen(PathBuf),
}

/// Looks at a pending update when PenDevo starts. The new version counts its starts; when an
/// earlier start of it never loaded and nothing watches it any more, it goes back to the old
/// files by itself. An old version that finds an update that never got its files in place
/// puts back what was moved.
///
/// * `data` - PenDevo's data folder.
/// * `version` - the version that starts.
///
/// Returns what the start does next.
#[cfg(windows)]
pub fn at_launch(data: &Path, version: &str) -> LaunchCheck {
    at_launch_with(data, version, std::process::id(), &runs)
}

/// [`at_launch`] with the process ID and the check whether a process runs given, for tests.
///
/// * `data` - PenDevo's data folder.
/// * `version` - the version that starts.
/// * `own_pid` - this process's ID.
/// * `runs` - tells whether a process ID runs.
///
/// Returns what the start does next.
pub fn at_launch_with(
    data: &Path,
    version: &str,
    own_pid: u32,
    runs: &dyn Fn(u32) -> bool,
) -> LaunchCheck {
    let Some(mut pending) = read_pending(data) else {
        return LaunchCheck::Continue;
    };
    if pending.to != version {
        if pending.state != PendingState::Loaded && pending.from == version {
            // This start runs the old files: the swap never finished, or someone put them
            // back. What it moved goes back too.
            for name in APP_FILES {
                let old = with_suffix(&pending.app_dir, name, OLD_SUFFIX);
                if old.exists() {
                    let target = pending.app_dir.join(name);
                    let _ = std::fs::remove_file(&target);
                    let _ = std::fs::rename(&old, &target);
                }
                let _ = std::fs::remove_file(with_suffix(&pending.app_dir, name, NEW_SUFFIX));
            }
            let _ = std::fs::remove_file(pending_path(data));
            tracing::info!(
                "Update: PenDevo {} was not installed; {version} stays",
                pending.to
            );
        }
        return LaunchCheck::Continue;
    }
    if pending.state == PendingState::Loaded {
        return LaunchCheck::Continue;
    }
    let earlier_failed = pending.launches > 0 && !pending.app_pid.is_some_and(runs);
    if earlier_failed {
        if pending.watcher_pid.is_some_and(runs) {
            return LaunchCheck::Exit;
        }
        let reason = format!(
            "PenDevo {version} stopped before it finished starting, so the next start went back to {}.",
            pending.from
        );
        return match restore(data, &pending, &reason) {
            Ok(_) => LaunchCheck::Reopen(pending.app_dir.join(APP_FILE)),
            Err(error) => {
                tracing::warn!(
                    "Update: cannot go back to PenDevo {}: {error}",
                    pending.from
                );
                LaunchCheck::Continue
            }
        };
    }
    pending.launches += 1;
    pending.app_pid = Some(own_pid);
    pending.state = PendingState::Swapped;
    if let Err(error) = write_pending(data, &pending) {
        tracing::warn!("Update: {error}");
    }
    LaunchCheck::Continue
}

/// What a PenDevo that has loaded takes over from an update.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AfterLoad {
    /// What ran before the update (or before the rollback), to start again.
    pub resume: ResumeList,
    /// The update did not start and this version is back: the notice to show once.
    pub rolled_back: Option<RollbackRecord>,
    /// The `.old` files of a finished update are to be deleted.
    pub clean_up: bool,
}

/// Notes that this version has loaded: an update to it is done (the old version's watch sees
/// it), and a rollback to it is shown once.
///
/// * `data` - PenDevo's data folder.
/// * `version` - the version that has loaded.
///
/// Returns what the loaded PenDevo takes over.
pub fn after_load(data: &Path, version: &str) -> AfterLoad {
    let mut result = AfterLoad::default();
    let rolled_back = rolled_back_path(data);
    if let Ok(Some(record)) = read_json::<RollbackRecord>(&rolled_back) {
        let _ = std::fs::remove_file(&rolled_back);
        if record.restored == version {
            result.resume = record.resume.clone();
            result.rolled_back = Some(record);
        }
    }
    if let Some(mut pending) = read_pending(data)
        && pending.to == version
    {
        if pending.state != PendingState::Loaded {
            result.resume = std::mem::take(&mut pending.resume);
            pending.state = PendingState::Loaded;
            if let Err(error) = write_pending(data, &pending) {
                tracing::warn!("Update: {error}");
            }
            tracing::info!("Update: PenDevo {version} has loaded");
        }
        result.clean_up = true;
    }
    result
}

/// Deletes the `.old`, `.new` and `.failed` files an update left in PenDevo's folder.
///
/// * `app_dir` - the folder of `pendevo.exe`.
///
/// Returns whether none is left.
pub fn remove_old_files(app_dir: &Path) -> bool {
    let mut all_gone = true;
    for name in APP_FILES {
        for suffix in [OLD_SUFFIX, NEW_SUFFIX, FAILED_SUFFIX] {
            let path = with_suffix(app_dir, name, suffix);
            if path.exists() && std::fs::remove_file(&path).is_err() {
                all_gone = false;
            }
        }
    }
    all_gone
}

/// Returns whether an update left files in PenDevo's folder.
///
/// * `app_dir` - the folder of `pendevo.exe`.
pub fn has_old_files(app_dir: &Path) -> bool {
    APP_FILES.iter().any(|name| {
        [OLD_SUFFIX, NEW_SUFFIX, FAILED_SUFFIX]
            .iter()
            .any(|suffix| with_suffix(app_dir, name, suffix).exists())
    })
}

/// Deletes the files an update left, trying again while the old process or a `pendevo`
/// command still runs from them; then the finished update's `pending.json`. Blocks for up to
/// two minutes: run it on its own thread.
///
/// * `data` - PenDevo's data folder.
/// * `app_dir` - the folder of `pendevo.exe`.
pub fn remove_old_files_patiently(data: &Path, app_dir: &Path) {
    for _ in 0..CLEANUP_TRIES {
        if remove_old_files(app_dir) {
            if read_pending(data).is_some_and(|pending| pending.state == PendingState::Loaded) {
                let _ = std::fs::remove_file(pending_path(data));
            }
            tracing::info!("Update: the old files are deleted");
            return;
        }
        std::thread::sleep(CLEANUP_PAUSE);
    }
    tracing::info!("Update: some old files are still in use; the next start deletes them");
}

/// The file next to the exe that makes one version end at start, for the self-update test's
/// rollback (`release-test` builds only): it holds the version that ends.
#[cfg(feature = "release-test")]
pub const TEST_CRASH_FILE: &str = "release-test-crash.txt";

/// Ends the process at once (exit code 13) when [`TEST_CRASH_FILE`] next to the exe names
/// this version, as a new version that cannot start would (`release-test` builds only).
#[cfg(feature = "release-test")]
pub fn end_when_test_asks() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(folder) = exe.parent() else {
        return;
    };
    if std::fs::read_to_string(folder.join(TEST_CRASH_FILE))
        .is_ok_and(|text| text.trim() == crate::VERSION)
    {
        std::process::exit(13);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh PenDevo folder with old files, its data folder and a staging folder with new
    /// files.
    ///
    /// * `name` - part of the folder name.
    ///
    /// Returns the data folder, the app folder and the staging folder.
    fn setup(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("pendevo-restart-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app_dir = root.join("app");
        let staging = root.join("staging");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&staging).unwrap();
        for file in APP_FILES {
            std::fs::write(app_dir.join(file), format!("old {file}")).unwrap();
            std::fs::write(staging.join(file), format!("new {file}")).unwrap();
        }
        (root.join("data"), app_dir, staging)
    }

    fn resume() -> ResumeList {
        ResumeList {
            proxy: true,
            mailpit: false,
            instances: vec!["mysql-8.4".to_owned()],
            projects: vec!["shop".to_owned()],
        }
    }

    fn content(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_swap_keeps_the_old_files_and_notes_the_update() {
        let (data, app_dir, staging) = setup("swap");
        swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).unwrap();
        assert_eq!(content(&app_dir.join("pendevo.exe")), "new pendevo.exe");
        assert_eq!(
            content(&app_dir.join("pendevo-cli.exe")),
            "new pendevo-cli.exe"
        );
        assert_eq!(content(&app_dir.join("pendevo.exe.old")), "old pendevo.exe");
        assert_eq!(
            content(&app_dir.join("pendevo-cli.exe.old")),
            "old pendevo-cli.exe"
        );
        assert!(!app_dir.join("pendevo.exe.new").exists());
        let pending = read_pending(&data).unwrap();
        assert_eq!(pending.state, PendingState::Swapped);
        assert_eq!(
            (pending.from.as_str(), pending.to.as_str()),
            ("0.2.0", "0.3.0")
        );
        assert_eq!(pending.resume, resume());

        // The new version loads: what ran is handed over once, and the old files go.
        let loaded = after_load(&data, "0.3.0");
        assert_eq!(loaded.resume, resume());
        assert!(loaded.clean_up);
        assert_eq!(read_pending(&data).unwrap().state, PendingState::Loaded);
        assert_eq!(after_load(&data, "0.3.0").resume, ResumeList::default());
        assert!(has_old_files(&app_dir));
        remove_old_files_patiently(&data, &app_dir);
        assert!(!has_old_files(&app_dir));
        assert!(read_pending(&data).is_none());
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_swap_that_cannot_finish_changes_nothing() {
        let (data, app_dir, staging) = setup("partial");
        std::fs::remove_file(staging.join("pendevo-cli.exe")).unwrap();
        let error = swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).unwrap_err();
        assert!(error.contains("pendevo-cli.exe"), "{error}");
        assert_eq!(content(&app_dir.join("pendevo.exe")), "old pendevo.exe");
        assert!(read_pending(&data).is_none());

        // The second file cannot be renamed (opened without sharing): the first one is put
        // back.
        std::fs::write(staging.join("pendevo-cli.exe"), "new").unwrap();
        let locked = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(app_dir.join("pendevo-cli.exe"))
                .unwrap()
        };
        assert!(swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).is_err());
        drop(locked);
        assert_eq!(
            content(&app_dir.join("pendevo-cli.exe")),
            "old pendevo-cli.exe"
        );
        assert_eq!(content(&app_dir.join("pendevo.exe")), "old pendevo.exe");
        assert!(!app_dir.join("pendevo.exe.old").exists());
        assert!(!app_dir.join("pendevo.exe.new").exists());
        assert!(!app_dir.join("pendevo-cli.exe.new").exists());
        assert!(read_pending(&data).is_none());
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_rollback_puts_the_old_files_back_and_says_why_once() {
        let (data, app_dir, staging) = setup("restore");
        swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).unwrap();
        let pending = read_pending(&data).unwrap();
        let record = restore(&data, &pending, "PenDevo 0.3.0 ended with exit code 3").unwrap();
        assert_eq!(record.failed, "0.3.0");
        assert_eq!(content(&app_dir.join("pendevo.exe")), "old pendevo.exe");
        assert_eq!(
            content(&app_dir.join("pendevo-cli.exe")),
            "old pendevo-cli.exe"
        );
        assert!(!has_old_files(&app_dir));
        assert!(read_pending(&data).is_none());

        // The new version is not the one that loads: nothing is taken over.
        assert_eq!(after_load(&data, "0.3.0").rolled_back, None);
        swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).unwrap();
        let pending = read_pending(&data).unwrap();
        restore(&data, &pending, "did not load").unwrap();
        let loaded = after_load(&data, "0.2.0");
        let shown = loaded.rolled_back.unwrap();
        assert_eq!(shown.reason, "did not load");
        assert_eq!(loaded.resume, resume());
        assert!(!loaded.clean_up);
        assert_eq!(after_load(&data, "0.2.0").rolled_back, None, "shown once");
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_start_of_the_new_version_counts_and_the_next_one_goes_back_when_nothing_watches() {
        let (data, app_dir, staging) = setup("launch");
        assert_eq!(
            at_launch_with(&data, "0.3.0", 1, &|_| false),
            LaunchCheck::Continue
        );
        swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).unwrap();
        // The first start of the new version.
        assert_eq!(
            at_launch_with(&data, "0.3.0", 100, &|_| false),
            LaunchCheck::Continue
        );
        let pending = read_pending(&data).unwrap();
        assert_eq!((pending.launches, pending.app_pid), (1, Some(100)));

        // It still runs: a second start is the usual second start, nothing goes back.
        assert_eq!(
            at_launch_with(&data, "0.3.0", 101, &|pid| pid == 100),
            LaunchCheck::Continue
        );
        let mut pending = read_pending(&data).unwrap();
        assert_eq!(pending.launches, 2);

        // It ended without loading while the old version still watches: the watch goes back.
        pending.watcher_pid = Some(50);
        write_pending(&data, &pending).unwrap();
        assert_eq!(
            at_launch_with(&data, "0.3.0", 102, &|pid| pid == 50),
            LaunchCheck::Exit
        );

        // Nothing watches any more: this start goes back by itself.
        let check = at_launch_with(&data, "0.3.0", 103, &|_| false);
        assert_eq!(check, LaunchCheck::Reopen(app_dir.join("pendevo.exe")));
        assert_eq!(content(&app_dir.join("pendevo.exe")), "old pendevo.exe");
        let back = after_load(&data, "0.2.0").rolled_back.unwrap();
        assert!(
            back.reason.contains("stopped before it finished starting"),
            "{}",
            back.reason
        );
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn the_old_version_cleans_up_an_update_that_never_got_its_files_in_place() {
        let (data, app_dir, staging) = setup("unfinished");
        swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).unwrap();
        // As if the PC went off right after pendevo-cli.exe was renamed: pendevo.exe is old.
        std::fs::remove_file(app_dir.join("pendevo.exe")).unwrap();
        std::fs::rename(app_dir.join("pendevo.exe.old"), app_dir.join("pendevo.exe")).unwrap();
        let mut pending = read_pending(&data).unwrap();
        pending.state = PendingState::Swapping;
        write_pending(&data, &pending).unwrap();
        assert_eq!(
            at_launch_with(&data, "0.2.0", 1, &|_| false),
            LaunchCheck::Continue
        );
        assert_eq!(
            content(&app_dir.join("pendevo-cli.exe")),
            "old pendevo-cli.exe"
        );
        assert!(!has_old_files(&app_dir));
        assert!(read_pending(&data).is_none());
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn exit_codes_read_as_people_know_them() {
        assert_eq!(exit_code_text(3), "with exit code 3");
        assert_eq!(exit_code_text(0xC000_0409), "with exit code 0xC0000409");
    }

    #[cfg(windows)]
    #[test]
    fn the_watch_sees_a_new_version_that_ends_or_loads() {
        use crate::platform::windows::start_on_its_own;
        use std::ffi::OsString;

        let (data, app_dir, staging) = setup("watch");
        swap(&data, &app_dir, &staging, "0.2.0", "0.3.0", &resume()).unwrap();
        let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        let arguments =
            |line: &str| -> Vec<OsString> { line.split(' ').map(OsString::from).collect() };
        let ended = start_on_its_own(&cmd, &arguments("/c exit 3")).unwrap();
        let end = watch(&data, Some(&ended), Duration::from_secs(20));
        assert_eq!(
            end,
            WatchEnd::Failed(
                "PenDevo 0.3.0 ended with exit code 3 before it finished starting.".to_owned()
            )
        );
        // A hand-over is not a failure; a new version that loads is.
        let handed = start_on_its_own(&cmd, &arguments("/c exit 75")).unwrap();
        let loader = {
            let data = data.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(700));
                let mut pending = read_pending(&data).unwrap();
                pending.state = PendingState::Loaded;
                write_pending(&data, &pending).unwrap();
            })
        };
        assert_eq!(
            watch(&data, Some(&handed), Duration::from_secs(20)),
            WatchEnd::Loaded
        );
        loader.join().unwrap();
        // Nothing loads in time.
        let mut pending = read_pending(&data).unwrap();
        pending.state = PendingState::Swapped;
        write_pending(&data, &pending).unwrap();
        let end = watch(&data, None, Duration::from_millis(300));
        assert!(
            matches!(end, WatchEnd::Failed(ref reason) if reason.contains("within 0 seconds")),
            "{end:?}"
        );
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }
}
