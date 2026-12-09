//! Installing and removing components (spec: "Components screen", "Downloads look like what
//! they are"; design updates D).
//!
//! An install goes download → verify SHA-256 (SHA-1 for old releases that publish only that)
//! → unpack (zip, or tar.bz2 for Git for Windows) into `<data>\bin\<kind>\.tmp-<name>` → check that the program runs → write
//! `pendevo.json` with a new build id → rename to `<data>\bin\<kind>\<name>`, where
//! `<name>` is the download's file name ("php-8.4.15-nts-Win32-vs17-x64"). A failed or
//! cancelled install leaves only the `.tmp-` folder, which is deleted at once or at the next
//! start, so a half-unpacked component can never be used.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::builds::detect::program_environment;
use crate::builds::manifest::{
    MANIFEST_FILE, Manifest, Source, VersionSource, new_id, write_manifest,
};
use crate::builds::registry::{KnownBuild, Registry};
use crate::builds::scan::{TEMPORARY_PREFIX, legacy_build_words};
use crate::builds::{Build, component_folder, list_builds, resolve};
use crate::catalog::download::{DownloadError, Downloader, size_limit};
use crate::catalog::verify::sha256_file_unless_cancelled;
use crate::catalog::{ArchiveKind, ComponentKind, Release, validate};
use crate::platform::windows::{
    CommandLine, Job, SpawnRequest, Window, sha1_file_unless_cancelled, spawn,
};

pub use crate::builds::resolve::installed_versions;

/// How long the "does it run" check may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);

/// How often the run check looks at Cancel while the program runs.
const CHECK_CANCEL_POLL: Duration = Duration::from_millis(100);

/// The file the run check writes the program's output to, inside the staging folder, so two
/// installs never share it and a killed PenDevo leaves it only in a `.tmp-` folder that the
/// next start deletes.
const CHECK_LOG: &str = "pendevo-check.log";

/// How many times a staging folder is tried again when it cannot be deleted: a run check that
/// was just killed can hold its files for a moment.
const STAGING_DELETE_ATTEMPTS: u32 = 25;

/// The pause between those tries.
const STAGING_DELETE_PAUSE: Duration = Duration::from_millis(200);

/// How often an install that waits for another download of the same build looks at Cancel.
const WAIT_POLL: Duration = Duration::from_millis(100);

/// The downloads that run now, by the file they download to. Two installs of one build (one
/// from Components, one from New project) share that file and the staging folder, so the
/// second one waits for the first.
static RUNNING_DOWNLOADS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Wakes the installs that wait in [`RUNNING_DOWNLOADS`].
static DOWNLOAD_ENDED: Condvar = Condvar::new();

/// Exit code Windows uses when a program cannot load a DLL it needs.
const STATUS_DLL_NOT_FOUND: u32 = 0xC000_0135;

/// Where an install is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Another install of the same build runs; this one waits for it to end.
    Waiting,
    Downloading {
        done: u64,
        total: Option<u64>,
    },
    Verifying,
    Unpacking {
        done: usize,
        total: usize,
    },
    Checking,
}

/// An install or removal that failed. Each message names the file or component involved.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error("{kind} {version} is not a valid catalog entry: {message}.")]
    InvalidRelease {
        kind: ComponentKind,
        version: String,
        message: String,
    },
    #[error(
        "The download {file} is damaged or not the expected file ({algorithm} {actual}, expected {expected}). Try again; if it keeps failing, check for new versions."
    )]
    ChecksumMismatch {
        file: PathBuf,
        algorithm: &'static str,
        expected: String,
        actual: String,
    },
    #[error("Cannot unpack {archive}: {message}. Try the install again.")]
    Unpack { archive: PathBuf, message: String },
    #[error(
        "{archive} unpacks to more than {limit_text}, far more than any build needs, so it was not installed. Try the install again; if it keeps failing, check for new versions."
    )]
    TooLargeUnpacked {
        archive: PathBuf,
        limit: u64,
        /// The limit for people, such as "1.0 GB".
        limit_text: String,
    },
    #[error("{archive} contains an unsafe path ({entry}); it was not installed.")]
    UnsafeEntry { archive: PathBuf, entry: String },
    #[error("{program} does not run: {message}")]
    CheckFailed { program: PathBuf, message: String },
    #[error("{kind} {version} is already installed in {path}.")]
    AlreadyInstalled {
        kind: ComponentKind,
        version: String,
        path: PathBuf,
    },
    #[error("{kind} {version} is not installed.")]
    NotInstalled {
        kind: ComponentKind,
        version: String,
    },
    #[error("Cannot {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    #[error("The install was cancelled.")]
    Cancelled,
}

impl InstallError {
    /// Returns whether this is how a cancelled install stops, rather than a failure.
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self,
            InstallError::Cancelled | InstallError::Download(DownloadError::Cancelled)
        )
    }
}

/// Returns the folder of the build a project or instance pins.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - a build id, or a version from an older project.
///
/// Returns the build folder, or `<bin>\<kind>\<pin>` (which does not exist) when the build
/// is missing, so the error that follows names a path.
pub fn component_dir(bin: &Path, kind: ComponentKind, pin: &str) -> PathBuf {
    match resolve(bin, kind, pin) {
        Some(build) => build.folder,
        None => component_folder(bin, kind).join(pin),
    }
}

/// Returns whether the build a pin names is there with its program.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - a build id, or a version.
pub fn is_installed(bin: &Path, kind: ComponentKind, pin: &str) -> bool {
    match resolve(bin, kind, pin) {
        Some(build) => build.main_file_exists(),
        None => false,
    }
}

/// Returns the build of a release that PenDevo installed before, if any: same version,
/// processor and (for PHP) thread safety.
///
/// * `bin` - `<data>\bin`.
/// * `release` - the catalog release.
pub fn find_installed(bin: &Path, release: &Release) -> Option<Build> {
    find_installed_except(bin, release, None)
}

/// Returns the build of a release that PenDevo installed before, like [`find_installed`],
/// but never the build that an install replaces.
///
/// * `bin` - `<data>\bin`.
/// * `release` - the catalog release.
/// * `replaces` - the folder of the build the install replaces, if any.
fn find_installed_except(bin: &Path, release: &Release, replaces: Option<&Path>) -> Option<Build> {
    let (build, _, _) = legacy_build_words(&release.build);
    for found in list_builds(bin, release.kind) {
        if replaces.is_some_and(|folder| found.folder == folder) {
            continue;
        }
        let manifest = &found.manifest;
        let same_build = release.kind != ComponentKind::Php || manifest.build == build;
        if manifest.source == Source::Install
            && manifest.version == release.version
            && manifest.arch == release.arch
            && same_build
        {
            return Some(found);
        }
    }
    None
}

/// Returns the folder name an install uses: the download's file name without its extension
/// ("php-8.4.15-nts-Win32-vs17-x64", "node-v24.11.1-win-x64"), with "-<version>" added when
/// the name does not hold the version. A single-file download uses "<kind>-<version>".
///
/// * `release` - the catalog release.
pub fn install_folder_name(release: &Release) -> String {
    let plain = format!("{}-{}", release.kind.folder_name(), release.version);
    if release.archive == ArchiveKind::File {
        return plain;
    }
    let Some(url) = release.urls.first() else {
        return plain;
    };
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let stem = archive_stem(file_name);
    let safe = !stem.is_empty()
        && !stem.starts_with('.')
        && stem.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_')
        });
    if !safe {
        return plain;
    }
    if stem.contains(&release.version) {
        stem.to_owned()
    } else {
        format!("{stem}-{}", release.version)
    }
}

/// Returns a folder name that is free in `parent`: `name`, else "name-2", "name-3"…
/// A folder the user put there under the same name is never replaced.
fn free_folder_name(parent: &Path, name: &str) -> String {
    if !parent.join(name).exists() {
        return name.to_owned();
    }
    let mut number = 2;
    loop {
        let candidate = format!("{name}-{number}");
        if !parent.join(&candidate).exists() {
            return candidate;
        }
        number += 1;
    }
}

/// Downloads and installs a release.
///
/// * `downloader` - the HTTPS client.
/// * `release` - what to install.
/// * `bin` - `<data>\bin`.
/// * `downloads` - `<data>\downloads`, where the file is kept until it is checked.
/// * `progress` - called at each step and while downloading.
/// * `cancel` - set to `true` to stop; nothing is left behind.
///
/// Returns the new build.
pub fn install(
    downloader: &Downloader,
    release: &Release,
    bin: &Path,
    downloads: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<Build, InstallError> {
    install_replacing(downloader, release, bin, downloads, None, progress, cancel)
}

/// Downloads and installs a release that will replace an installed build. The old build is
/// left as it is: the caller deletes it once the new one is in place, so a Cancel or a
/// failure keeps the old build. The new build gets a folder of its own even when the old one
/// has the same version.
///
/// * `downloader` - the HTTPS client.
/// * `release` - what to install.
/// * `bin` - `<data>\bin`.
/// * `downloads` - `<data>\downloads`, where the file is kept until it is checked.
/// * `replaces` - the folder of the build the new one replaces, if any.
/// * `progress` - called at each step and while downloading.
/// * `cancel` - set to `true` to stop; nothing is left behind.
///
/// Returns the new build.
pub fn install_replacing(
    downloader: &Downloader,
    release: &Release,
    bin: &Path,
    downloads: &Path,
    replaces: Option<&Path>,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<Build, InstallError> {
    check_release(release)?;
    let archive = downloads.join(download_file_name(release));
    let (_slot, waited) = take_download_slot(&archive, progress, cancel)?;
    if let Some(existing) = find_installed_except(bin, release, replaces) {
        // The install this one waited for put the build in place: it is this install's too.
        if waited {
            return Ok(existing);
        }
        return Err(already_installed(release, &existing.folder));
    }
    create_dir(downloads)?;
    let mut on_bytes = |done: u64, total: Option<u64>| progress(Step::Downloading { done, total });
    // The catalog size is rough for some sources; size_limit leaves room for that.
    let downloaded = downloader.download_at_most(
        &release.urls,
        &archive,
        size_limit(release.size),
        &mut on_bytes,
        cancel,
    );
    if let Err(error) = downloaded {
        return Err(InstallError::Download(error));
    }
    let result = install_from_file_replacing(&archive, release, bin, replaces, progress, cancel);
    let _ = std::fs::remove_file(&archive);
    result
}

/// Holds the download file of an install, so a second install of the same build waits.
/// Dropping it lets the next one go.
struct DownloadSlot {
    archive: PathBuf,
}

impl Drop for DownloadSlot {
    fn drop(&mut self) {
        let mut running = lock_downloads();
        running.retain(|archive| *archive != self.archive);
        drop(running);
        DOWNLOAD_ENDED.notify_all();
    }
}

/// Locks the list of running downloads; a thread that panicked while holding it leaves the
/// list usable.
fn lock_downloads() -> MutexGuard<'static, Vec<PathBuf>> {
    RUNNING_DOWNLOADS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Takes the download file of an install, waiting while another install of the same build
/// runs.
///
/// * `archive` - the file the install downloads to.
/// * `progress` - told [`Step::Waiting`] while it waits.
/// * `cancel` - set to `true` to stop waiting.
///
/// Returns the slot and whether the install had to wait for another one.
fn take_download_slot(
    archive: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(DownloadSlot, bool), InstallError> {
    let mut waited = false;
    let mut running = lock_downloads();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(InstallError::Cancelled);
        }
        if !running.iter().any(|other| other == archive) {
            running.push(archive.to_path_buf());
            let slot = DownloadSlot {
                archive: archive.to_path_buf(),
            };
            return Ok((slot, waited));
        }
        if !waited {
            waited = true;
            drop(running);
            progress(Step::Waiting);
            running = lock_downloads();
            continue;
        }
        running = DOWNLOAD_ENDED
            .wait_timeout(running, WAIT_POLL)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// Returns the name of the file an install downloads into `<data>\downloads`:
/// "<kind>-<version>-<processor>.download", so the x64 and x86 builds of one version never
/// share it.
///
/// * `release` - the catalog release.
pub fn download_file_name(release: &Release) -> String {
    format!(
        "{}-{}-{}.download",
        release.kind.folder_name(),
        release.version,
        release.arch.label()
    )
}

/// Checks a downloaded file against the release's SHA-256, or its SHA-1 when that is all
/// the source publishes.
///
/// * `archive` - the downloaded file.
/// * `release` - the release.
/// * `cancel` - set to `true` to stop.
///
/// Returns the checksum to record ("sha256:<hex>"), or `None` when the release has none.
fn verify_checksum(
    archive: &Path,
    release: &Release,
    cancel: &AtomicBool,
) -> Result<Option<String>, InstallError> {
    let (algorithm, prefix, expected, actual) = if let Some(expected) = &release.sha256 {
        let actual = sha256_file_unless_cancelled(archive, cancel);
        ("SHA-256", "sha256", expected, actual)
    } else if let Some(expected) = &release.sha1 {
        let actual = sha1_file_unless_cancelled(archive, cancel);
        ("SHA-1", "sha1", expected, actual)
    } else {
        return Ok(None);
    };
    let actual = match actual {
        Ok(Some(actual)) => actual.to_ascii_lowercase(),
        Ok(None) => return Err(InstallError::Cancelled),
        Err(source) => return Err(io_error("read", archive, source)),
    };
    if cancel.load(Ordering::SeqCst) {
        return Err(InstallError::Cancelled);
    }
    if &actual != expected {
        return Err(InstallError::ChecksumMismatch {
            file: archive.to_path_buf(),
            algorithm,
            expected: expected.clone(),
            actual,
        });
    }
    Ok(Some(format!("{prefix}:{actual}")))
}

/// Installs a release from an already downloaded file: verify, unpack, check, move.
///
/// * `archive` - the downloaded file.
/// * `release` - what it is.
/// * `bin` - `<data>\bin`.
/// * `progress` - called at each step.
/// * `cancel` - set to `true` to stop; nothing is left behind.
///
/// Returns the new build.
pub fn install_from_file(
    archive: &Path,
    release: &Release,
    bin: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<Build, InstallError> {
    install_from_file_replacing(archive, release, bin, None, progress, cancel)
}

/// Does [`install_from_file`] for an install that replaces a build; see
/// [`install_replacing`].
fn install_from_file_replacing(
    archive: &Path,
    release: &Release,
    bin: &Path,
    replaces: Option<&Path>,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<Build, InstallError> {
    check_release(release)?;
    if let Some(existing) = find_installed_except(bin, release, replaces) {
        return Err(already_installed(release, &existing.folder));
    }

    progress(Step::Verifying);
    let checksum = verify_checksum(archive, release, cancel)?;

    let parent = component_folder(bin, release.kind);
    create_dir(&parent)?;
    let wanted = install_folder_name(release);
    let staging = parent.join(format!("{TEMPORARY_PREFIX}{wanted}"));
    // A staging folder left by an earlier try whose run check still held its files.
    remove_dir_retrying(&staging)?;
    create_dir(&staging)?;
    let manifest = match fill_staging(archive, release, &staging, checksum, progress, cancel) {
        Ok(manifest) => manifest,
        Err(error) => {
            let _ = remove_dir_retrying(&staging);
            return Err(error);
        }
    };

    // A Cancel pressed during the run check still leaves nothing behind.
    if cancel.load(Ordering::SeqCst) {
        let _ = remove_dir_retrying(&staging);
        return Err(InstallError::Cancelled);
    }
    let name = free_folder_name(&parent, &wanted);
    let target = parent.join(&name);
    if let Err(source) = std::fs::rename(&staging, &target) {
        let _ = remove_dir_retrying(&staging);
        return Err(io_error("move the new install to", &target, source));
    }
    let known = KnownBuild {
        id: manifest.id.clone(),
        kind: release.kind,
        folder: name,
    };
    // The manifest is the source of truth; a registry that cannot be written is rebuilt by
    // the next scan.
    let _ = Registry::record(bin, known);
    Ok(Build {
        folder: target,
        manifest,
    })
}

/// Unpacks and checks the staging folder, then writes its manifest.
fn fill_staging(
    archive: &Path,
    release: &Release,
    staging: &Path,
    checksum: Option<String>,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<Manifest, InstallError> {
    match release.archive {
        ArchiveKind::Zip => unpack_zip(
            archive,
            release.root.as_deref(),
            &release.skip,
            staging,
            progress,
            cancel,
        )?,
        ArchiveKind::TarBz2 => unpack_tar_bz2(
            archive,
            release.root.as_deref(),
            &release.skip,
            staging,
            progress,
            cancel,
        )?,
        ArchiveKind::File => {
            // validate() made sure a single-file release has a plain file name.
            let name = release.file_name.as_deref().unwrap_or("download");
            let destination = staging.join(name);
            copy_file_unless_cancelled(archive, &destination, cancel)?;
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(InstallError::Cancelled);
    }
    progress(Step::Checking);
    check_runs(release.kind, staging, cancel)?;
    let (build, toolset, _) = legacy_build_words(&release.build);
    let is_php = release.kind == ComponentKind::Php;
    let manifest = Manifest {
        id: new_id(release.kind),
        component: release.kind,
        version: release.version.clone(),
        build: if is_php { build } else { None },
        arch: release.arch,
        toolset: if is_php { toolset } else { None },
        source: Source::Install,
        version_source: VersionSource::Run,
        checksum,
        added_at: now_seconds(),
    };
    if let Err(source) = write_manifest(staging, &manifest) {
        return Err(io_error("write", &staging.join(MANIFEST_FILE), source));
    }
    Ok(manifest)
}

/// Returns the time in Unix seconds.
fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// Removes a build folder. The caller makes sure no project, instance or the Web proxy uses
/// it.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `pin` - the build id (or a version, for older callers).
///
/// Returns nothing on success.
pub fn remove(bin: &Path, kind: ComponentKind, pin: &str) -> Result<(), InstallError> {
    let Some(build) = resolve(bin, kind, pin) else {
        return Err(InstallError::NotInstalled {
            kind,
            version: pin.to_owned(),
        });
    };
    remove_folder(&build.folder)
}

/// Deletes a build folder. The manifest goes first: if deleting the rest fails half way,
/// the folder is no longer a build projects can use.
///
/// * `folder` - the build folder.
///
/// Returns nothing on success.
pub fn remove_folder(folder: &Path) -> Result<(), InstallError> {
    let _ = std::fs::remove_file(folder.join(MANIFEST_FILE));
    remove_dir(folder)
}

/// The fewest bytes an archive may always unpack to (security review L19).
const UNPACKED_FLOOR: u64 = 1024 * 1024 * 1024;

/// An archive may unpack to this many times its own size, but never less than
/// [`UNPACKED_FLOOR`] or more than [`UNPACKED_CEILING`]. Builds unpack to about 4 times
/// their size.
const UNPACKED_RATIO: u64 = 50;

/// The most bytes any archive may unpack to.
const UNPACKED_CEILING: u64 = 16 * 1024 * 1024 * 1024;

/// Returns the most bytes an archive may unpack to, so a zip or tar bomb cannot fill the
/// drive (security review L19).
///
/// * `archive_size` - the archive file's size.
pub fn unpacked_limit(archive_size: u64) -> u64 {
    archive_size
        .saturating_mul(UNPACKED_RATIO)
        .clamp(UNPACKED_FLOOR, UNPACKED_CEILING)
}

/// How many more bytes an unpack may write.
struct UnpackBudget {
    /// The archive, for the error.
    archive: PathBuf,
    /// The limit for the whole archive.
    limit: u64,
    /// What is left of it.
    left: u64,
}

impl UnpackBudget {
    /// Returns the budget of an archive.
    ///
    /// * `archive` - the archive.
    /// * `limit` - the most bytes it may unpack to.
    fn new(archive: &Path, limit: u64) -> UnpackBudget {
        UnpackBudget {
            archive: archive.to_path_buf(),
            limit,
            left: limit,
        }
    }

    /// Returns the error of an archive that unpacks to more than its limit.
    fn exceeded(&self) -> InstallError {
        InstallError::TooLargeUnpacked {
            archive: self.archive.clone(),
            limit: self.limit,
            limit_text: crate::catalog::download::size_text(self.limit),
        }
    }
}

/// Copies one archive entry, but no more than `left` bytes, so an entry that lies about its
/// size cannot fill the drive (security review L19). Used where a few files are taken out of
/// a zip by hand: PECL builds and the update zip.
///
/// * `entry` - the entry's content.
/// * `output` - where it goes.
/// * `left` - the most bytes the entry may have.
///
/// Returns the bytes written, `None` when the entry holds more than `left` bytes (one byte
/// more than `left` was then written, and the caller drops the output), or the read or write
/// error.
pub(crate) fn copy_within(
    entry: &mut dyn io::Read,
    output: &mut dyn io::Write,
    left: u64,
) -> io::Result<Option<u64>> {
    let mut limited = io::Read::take(entry, left.saturating_add(1));
    let written = io::copy(&mut limited, output)?;
    if written > left {
        Ok(None)
    } else {
        Ok(Some(written))
    }
}

/// Returns the unpack limit of an archive file, from its size on disk.
///
/// * `archive` - the archive.
pub(crate) fn archive_limit(archive: &Path) -> u64 {
    let size = std::fs::metadata(archive)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    unpacked_limit(size)
}

/// Unpacks a zip into `destination`. Every entry name is checked before anything is written,
/// so no entry can land outside `destination`, and the zip may unpack to no more than
/// [`unpacked_limit`] of its size.
///
/// * `archive` - the zip file.
/// * `root` - the folder inside the zip to install; without it a single top-level folder is
///   unwrapped.
/// * `skip` - top-level folders of the installed root to leave out.
/// * `destination` - an existing folder.
/// * `progress` - told how many entries are done.
/// * `cancel` - set to `true` to stop.
///
/// Returns nothing on success.
pub fn unpack_zip(
    archive: &Path,
    root: Option<&str>,
    skip: &[String],
    destination: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    let limit = archive_limit(archive);
    unpack_zip_within(archive, root, skip, destination, limit, progress, cancel)
}

/// The body of [`unpack_zip`], with the limit given.
///
/// * `limit` - the most bytes the archive may unpack to.
///
/// The other arguments and the result are those of [`unpack_zip`].
fn unpack_zip_within(
    archive: &Path,
    root: Option<&str>,
    skip: &[String],
    destination: &Path,
    limit: u64,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    let mut budget = UnpackBudget::new(archive, limit);
    let file = match std::fs::File::open(archive) {
        Ok(file) => file,
        Err(source) => return Err(io_error("open", archive, source)),
    };
    let mut zip = match zip::ZipArchive::new(file) {
        Ok(zip) => zip,
        Err(error) => return Err(unpack_error(archive, &error)),
    };

    // First pass: every name must be safe; find the folder to unwrap.
    let mut names: Vec<PathBuf> = Vec::new();
    let mut is_dir: Vec<bool> = Vec::new();
    // The sizes the zip declares: a zip that declares too much stops before anything is
    // written. The writes below are counted too, in case the declared sizes lie.
    let mut declared: u64 = 0;
    for index in 0..zip.len() {
        if cancel.load(Ordering::SeqCst) {
            return Err(InstallError::Cancelled);
        }
        let entry = match zip.by_index(index) {
            Ok(entry) => entry,
            Err(error) => return Err(unpack_error(archive, &error)),
        };
        is_dir.push(entry.is_dir());
        declared = declared.saturating_add(entry.size());
        if declared > limit {
            return Err(budget.exceeded());
        }
        match entry.enclosed_name() {
            Some(name) => names.push(name),
            None => {
                return Err(InstallError::UnsafeEntry {
                    archive: archive.to_path_buf(),
                    entry: entry.name_raw().escape_ascii().to_string(),
                });
            }
        }
    }
    let strip: Option<PathBuf> = match root {
        Some(root) => Some(PathBuf::from(root)),
        None => single_top_folder(&names, &is_dir),
    };

    let total = names.len();
    for (index, name) in names.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err(InstallError::Cancelled);
        }
        progress(Step::Unpacking { done: index, total });
        // Outside the chosen root (a ReadMe next to Apache24): not installed.
        let Some(relative) = inside_root(name, strip.as_deref()) else {
            continue;
        };
        if is_skipped(&relative, skip) {
            continue;
        }
        let output = destination.join(&relative);
        let mut entry = match zip.by_index(index) {
            Ok(entry) => entry,
            Err(error) => return Err(unpack_error(archive, &error)),
        };
        if entry.is_symlink() {
            // Windows builds ship no symlinks; one would need admin rights to create anyway.
            continue;
        }
        if entry.is_dir() {
            create_dir(&output)?;
            continue;
        }
        if let Some(parent) = output.parent() {
            create_dir(parent)?;
        }
        write_entry(archive, name, &mut entry, &output, &mut budget, cancel)?;
    }
    progress(Step::Unpacking { done: total, total });
    Ok(())
}

/// Returns a download's file name without its archive extension: ".zip" or ".tar.bz2"
/// ("Git-2.56.1.2-64-bit.tar.bz2" gives "Git-2.56.1.2-64-bit"); other names are kept whole.
///
/// * `file_name` - the file name from the download address.
fn archive_stem(file_name: &str) -> &str {
    let lower = file_name.to_ascii_lowercase();
    for extension in [".tar.bz2", ".zip"] {
        if lower.ends_with(extension) {
            return &file_name[..file_name.len() - extension.len()];
        }
    }
    file_name
}

/// Counts the bytes read from the archive file, so the unpack progress can follow the
/// compressed file (a tar has no list of its entries up front).
struct CountingReader<'a> {
    inner: std::fs::File,
    read: &'a std::cell::Cell<u64>,
}

impl io::Read for CountingReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.read.set(self.read.get() + count as u64);
        Ok(count)
    }
}

/// Returns a tar entry's path as plain folder and file names, or `None` when it could leave
/// the destination (an absolute path, a drive, "..").
///
/// * `path` - the path written in the archive.
fn enclosed_tar_path(path: &Path) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => clean.push(name),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(clean)
}

/// Returns an entry's path inside the installed root: `name` without `root`, or `None`
/// when the entry lies outside `root` or is the root itself.
///
/// * `name` - the entry's path inside the archive.
/// * `root` - the folder of the archive to install, if not all of it.
fn inside_root(name: &Path, root: Option<&Path>) -> Option<PathBuf> {
    let relative = match root {
        Some(prefix) => name.strip_prefix(prefix).ok()?.to_path_buf(),
        None => name.to_path_buf(),
    };
    if relative.as_os_str().is_empty() {
        return None;
    }
    Some(relative)
}

/// Unpacks a `.tar.bz2` into `destination`, reading it once. Every entry name is checked
/// before it is written, so nothing can land outside `destination`. Hard links become hard
/// links to the file unpacked before (a copy where the drive has none); symbolic links are
/// left out, as in zips (Git for Windows' `/dev/fd` and `/etc/mtab` links are made by its
/// runtime anyway). The archive may unpack to no more than [`unpacked_limit`] of its size.
///
/// * `archive` - the `.tar.bz2` file.
/// * `root` - the folder inside the archive to install; without it the whole archive is.
/// * `skip` - the paths of the installed root to leave out (see [`Release::skip`]).
/// * `destination` - an existing folder.
/// * `progress` - told how much of the compressed file is read, in bytes.
/// * `cancel` - set to `true` to stop.
///
/// Returns nothing on success.
pub fn unpack_tar_bz2(
    archive: &Path,
    root: Option<&str>,
    skip: &[String],
    destination: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    let limit = archive_limit(archive);
    unpack_tar_bz2_within(archive, root, skip, destination, limit, progress, cancel)
}

/// The body of [`unpack_tar_bz2`], with the limit given.
///
/// * `limit` - the most bytes the archive may unpack to.
///
/// The other arguments and the result are those of [`unpack_tar_bz2`].
fn unpack_tar_bz2_within(
    archive: &Path,
    root: Option<&str>,
    skip: &[String],
    destination: &Path,
    limit: u64,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    let mut budget = UnpackBudget::new(archive, limit);
    let file = match std::fs::File::open(archive) {
        Ok(file) => file,
        Err(source) => return Err(io_error("open", archive, source)),
    };
    let total_bytes = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let total = usize::try_from(total_bytes).unwrap_or(usize::MAX);
    let read = std::cell::Cell::new(0u64);
    let counting = CountingReader {
        inner: file,
        read: &read,
    };
    let decoder = bzip2::read::MultiBzDecoder::new(io::BufReader::new(counting));
    let mut tar = tar::Archive::new(decoder);
    let entries = match tar.entries() {
        Ok(entries) => entries,
        Err(error) => return Err(tar_error(archive, &error)),
    };
    let root = root.map(PathBuf::from);
    for entry in entries {
        if cancel.load(Ordering::SeqCst) {
            return Err(InstallError::Cancelled);
        }
        let done = usize::try_from(read.get()).unwrap_or(usize::MAX).min(total);
        progress(Step::Unpacking { done, total });
        let mut entry = match entry {
            Ok(entry) => entry,
            Err(error) => return Err(tar_error(archive, &error)),
        };
        let raw_path = match entry.path() {
            Ok(path) => path.into_owned(),
            Err(error) => return Err(tar_error(archive, &error)),
        };
        let Some(name) = enclosed_tar_path(&raw_path) else {
            return Err(InstallError::UnsafeEntry {
                archive: archive.to_path_buf(),
                entry: raw_path.display().to_string(),
            });
        };
        let Some(relative) = inside_root(&name, root.as_deref()) else {
            continue;
        };
        if is_skipped(&relative, skip) {
            continue;
        }
        let output = destination.join(&relative);
        let entry_type = entry.header().entry_type();
        if entry_type.is_dir() {
            create_dir(&output)?;
            continue;
        }
        if let Some(parent) = output.parent() {
            create_dir(parent)?;
        }
        if entry_type.is_hard_link() {
            let target = match entry.link_name() {
                Ok(Some(target)) => target.into_owned(),
                Ok(None) => continue,
                Err(error) => return Err(tar_error(archive, &error)),
            };
            let Some(target) = enclosed_tar_path(&target) else {
                return Err(InstallError::UnsafeEntry {
                    archive: archive.to_path_buf(),
                    entry: format!("{} -> {}", raw_path.display(), target.display()),
                });
            };
            let Some(target_relative) = inside_root(&target, root.as_deref()) else {
                continue;
            };
            if is_skipped(&target_relative, skip) {
                // The file it shares its content with is left out, so it is left out too.
                continue;
            }
            link_or_copy(archive, &destination.join(&target_relative), &output)?;
            continue;
        }
        if !entry_type.is_file() && !entry_type.is_contiguous() {
            // Symbolic links, devices and the like: Windows builds do not need them.
            continue;
        }
        // A file unpacked before under this name may be a hard link: writing into it would
        // change the file it shares its content with.
        remove_existing_file(&output)?;
        write_entry(archive, &name, &mut entry, &output, &mut budget, cancel)?;
    }
    progress(Step::Unpacking { done: total, total });
    Ok(())
}

/// Writes one file of an archive.
///
/// * `archive` - the archive, for the error message.
/// * `name` - the entry's path inside the archive, for the error message.
/// * `entry` - the entry's content.
/// * `output` - the file to create; its folder exists.
/// * `budget` - what the archive may still unpack to; the file's size is taken off it.
/// * `cancel` - set to `true` to stop.
///
/// Returns nothing on success, `Cancelled` after a Cancel, TooLargeUnpacked when the file
/// goes past the budget (the file is deleted), or why the file was not written.
fn write_entry(
    archive: &Path,
    name: &Path,
    entry: &mut dyn io::Read,
    output: &Path,
    budget: &mut UnpackBudget,
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    let mut writer = match std::fs::File::create(output) {
        Ok(writer) => writer,
        Err(source) => return Err(io_error("create", output, source)),
    };
    // One byte past the budget is read, so a file that goes past it is noticed.
    let mut limited = io::Read::take(entry, budget.left.saturating_add(1));
    match copy_unless_cancelled(&mut limited, &mut writer, cancel) {
        Ok(true) => {}
        Ok(false) => return Err(InstallError::Cancelled),
        Err(source) => {
            return Err(InstallError::Unpack {
                archive: archive.to_path_buf(),
                message: format!("{}: {source}", name.display()),
            });
        }
    }
    let written = match io::Seek::stream_position(&mut writer) {
        Ok(written) => written,
        Err(source) => return Err(io_error("write", output, source)),
    };
    if written > budget.left {
        drop(writer);
        let _ = std::fs::remove_file(output);
        return Err(budget.exceeded());
    }
    budget.left -= written;
    Ok(())
}

/// Makes `link` a hard link to `target`, a file unpacked before; copies it where the drive
/// has no hard links (FAT32, exFAT).
///
/// * `archive` - the archive, for the error message.
/// * `target` - the file unpacked before.
/// * `link` - the new file.
fn link_or_copy(archive: &Path, target: &Path, link: &Path) -> Result<(), InstallError> {
    if !target.is_file() {
        return Err(InstallError::Unpack {
            archive: archive.to_path_buf(),
            message: format!(
                "{} links to {}, which is not in the archive before it",
                link.display(),
                target.display()
            ),
        });
    }
    remove_existing_file(link)?;
    if std::fs::hard_link(target, link).is_ok() {
        return Ok(());
    }
    match std::fs::copy(target, link) {
        Ok(_) => Ok(()),
        Err(source) => Err(io_error("copy to", link, source)),
    }
}

/// Deletes a file that may not exist.
///
/// * `path` - the file.
fn remove_existing_file(path: &Path) -> Result<(), InstallError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(io_error("replace", path, source)),
    }
}

/// Copies a single-file download into the staging folder in pieces, so a Cancel stops a
/// large file too.
///
/// * `source` - the downloaded file.
/// * `destination` - the file to write.
/// * `cancel` - set to `true` to stop.
///
/// Returns nothing when the whole file was copied.
fn copy_file_unless_cancelled(
    source: &Path,
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    let mut reader = match std::fs::File::open(source) {
        Ok(reader) => reader,
        Err(error) => return Err(io_error("open", source, error)),
    };
    let mut writer = match std::fs::File::create(destination) {
        Ok(writer) => writer,
        Err(error) => return Err(io_error("create", destination, error)),
    };
    match copy_unless_cancelled(&mut reader, &mut writer, cancel) {
        Ok(true) => Ok(()),
        Ok(false) => Err(InstallError::Cancelled),
        Err(error) => Err(io_error("copy to", destination, error)),
    }
}

/// Copies one zip entry to its file in pieces, so a Cancel stops a large file too.
///
/// * `reader` - the zip entry.
/// * `writer` - the new file.
/// * `cancel` - set to `true` to stop.
///
/// Returns true when the whole entry was copied, false when it was cancelled.
fn copy_unless_cancelled(
    reader: &mut dyn io::Read,
    writer: &mut dyn io::Write,
    cancel: &AtomicBool,
) -> io::Result<bool> {
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        writer.write_all(&buffer[..read])?;
    }
}

/// Returns whether an entry is left out: it lies in a skipped folder, is a skipped file, or
/// is a file of a skipped type ("bin/*.pdb").
///
/// * `relative` - the entry's path inside the installed root.
/// * `skip` - the paths to leave out (see [`Release::skip`]), compared without regard to
///   case.
fn is_skipped(relative: &Path, skip: &[String]) -> bool {
    let mut names: Vec<String> = Vec::new();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return false;
        };
        names.push(name.to_string_lossy().to_ascii_lowercase());
    }
    skip.iter().any(|path| skip_path_matches(&names, path))
}

/// Returns whether one skipped path covers an entry.
///
/// * `names` - the entry's folder and file names inside the installed root, in lower case.
/// * `path` - one entry of [`Release::skip`].
fn skip_path_matches(names: &[String], path: &str) -> bool {
    let parts: Vec<String> = path
        .split('/')
        .map(|part| part.to_ascii_lowercase())
        .collect();
    if names.len() < parts.len() {
        return false;
    }
    let last = parts.len() - 1;
    for (index, part) in parts.iter().enumerate() {
        if index == last
            && let Some((start, end)) = part.split_once('*')
        {
            // "*.pdb" covers the files right in that folder, not deeper ones.
            let name = &names[index];
            return names.len() == parts.len()
                && name.len() >= start.len() + end.len()
                && name.starts_with(start)
                && name.ends_with(end);
        }
        if names[index] != *part {
            return false;
        }
    }
    true
}

/// Returns the top-level folder when every entry lies inside one and the same folder.
///
/// * `names` - the entry names.
/// * `is_dir` - for each name, whether the entry is a folder.
fn single_top_folder(names: &[PathBuf], is_dir: &[bool]) -> Option<PathBuf> {
    let mut top: Option<PathBuf> = None;
    for (index, name) in names.iter().enumerate() {
        let mut components = name.components();
        let first = match components.next() {
            Some(Component::Normal(first)) => PathBuf::from(first),
            _ => return None,
        };
        // A file at the top level means there is nothing to unwrap.
        let at_top = components.next().is_none();
        if at_top && !is_dir[index] {
            return None;
        }
        match &top {
            None => top = Some(first),
            Some(existing) if *existing == first => {}
            Some(_) => return None,
        }
    }
    top
}

/// The program that proves a component works, and the arguments that make it print its
/// version and exit.
fn check_command(kind: ComponentKind) -> Option<(&'static str, &'static [&'static str])> {
    match kind {
        ComponentKind::Php => Some(("php.exe", &["-v"])),
        ComponentKind::Apache => Some(("bin\\httpd.exe", &["-v"])),
        ComponentKind::Nginx => Some(("nginx.exe", &["-v"])),
        ComponentKind::Mysql => Some(("bin\\mysqld.exe", &["--version"])),
        ComponentKind::Mariadb => Some(("bin\\mariadbd.exe", &["--version"])),
        ComponentKind::Redis => Some(("redis-server.exe", &["--version"])),
        ComponentKind::Postgresql => Some(("bin\\postgres.exe", &["--version"])),
        ComponentKind::Mongodb => Some(("bin\\mongod.exe", &["--version"])),
        ComponentKind::Mongosh => Some(("bin\\mongosh.exe", &["--version"])),
        ComponentKind::MongodbTools => Some(("bin\\mongodump.exe", &["--version"])),
        ComponentKind::Mailpit => Some(("mailpit.exe", &["version"])),
        ComponentKind::Cloudflared => Some(("cloudflared.exe", &["--version"])),
        ComponentKind::Git => Some(("cmd\\git.exe", &["--version"])),
        ComponentKind::Meilisearch => Some(("meilisearch.exe", &["--version"])),
        ComponentKind::Node => Some(("node.exe", &["--version"])),
        ComponentKind::Bun => Some(("bun.exe", &["--version"])),
        ComponentKind::Composer | ComponentKind::CaBundle | ComponentKind::Adminer => None,
    }
}

/// Files that must exist besides the checked program.
fn required_files(kind: ComponentKind) -> &'static [&'static str] {
    match kind {
        ComponentKind::Php => &["php-cgi.exe", "php.ini-development"],
        ComponentKind::Apache => &["conf\\mime.types", "modules\\mod_proxy_fcgi.so"],
        ComponentKind::Nginx => &["conf\\mime.types"],
        ComponentKind::Mysql => &["bin\\mysqladmin.exe", "bin\\mysql.exe"],
        ComponentKind::Mariadb => &[
            "bin\\mariadb-admin.exe",
            "bin\\mariadb.exe",
            "bin\\mariadb-dump.exe",
            "bin\\mariadb-install-db.exe",
        ],
        ComponentKind::Postgresql => &[
            "bin\\initdb.exe",
            "bin\\pg_ctl.exe",
            "bin\\psql.exe",
            "bin\\pg_dump.exe",
            "bin\\pg_isready.exe",
        ],
        ComponentKind::Redis
        | ComponentKind::Mailpit
        | ComponentKind::Bun
        | ComponentKind::Cloudflared
        | ComponentKind::Meilisearch
        | ComponentKind::Mongodb
        | ComponentKind::Mongosh => &[],
        ComponentKind::MongodbTools => &["bin\\mongorestore.exe"],
        // Git Bash, the pager and ssh: the parts of the full build MinGit does not have.
        ComponentKind::Git => &["bin\\bash.exe", "usr\\bin\\less.exe", "usr\\bin\\ssh.exe"],
        ComponentKind::Node => &["npm.cmd"],
        ComponentKind::Composer => &["composer.phar"],
        ComponentKind::CaBundle => &["cacert.pem"],
        ComponentKind::Adminer => &["adminer.php"],
    }
}

/// Checks that the unpacked component has its files and that its program starts and exits
/// cleanly. The program runs inside its own job with a minimal environment.
///
/// * `kind` - the component.
/// * `folder` - the staging folder.
/// * `cancel` - set to `true` to stop; the program is killed.
///
/// Returns nothing when the program ran cleanly.
fn check_runs(kind: ComponentKind, folder: &Path, cancel: &AtomicBool) -> Result<(), InstallError> {
    for file in required_files(kind) {
        let path = folder.join(file);
        if !path.is_file() {
            return Err(InstallError::CheckFailed {
                program: path,
                message: "the file is missing from the download".to_owned(),
            });
        }
    }
    let Some((program, arguments)) = check_command(kind) else {
        return Ok(());
    };
    let program = folder.join(program);
    if !program.is_file() {
        return Err(InstallError::CheckFailed {
            program,
            message: "the file is missing from the download".to_owned(),
        });
    }
    let log = folder.join(CHECK_LOG);
    let _ = std::fs::remove_file(&log);
    let output = run_check(&program, arguments, folder, &log, cancel);
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    match output {
        Ok(None) => Err(InstallError::Cancelled),
        Ok(Some(0)) => Ok(()),
        Ok(Some(STATUS_DLL_NOT_FOUND)) => Err(InstallError::CheckFailed {
            program,
            message: "a DLL it needs is missing. Install the latest Microsoft Visual C++ Redistributable (x64) from Microsoft, then install again.".to_owned(),
        }),
        Ok(Some(code)) => Err(InstallError::CheckFailed {
            program,
            message: format!("it exited with code {code}. {}", text.trim()),
        }),
        Err(error) => Err(InstallError::CheckFailed {
            program,
            message: error.to_string(),
        }),
    }
}

/// Runs a program and waits for its exit code, looking at Cancel meanwhile.
///
/// * `program` - the program.
/// * `arguments` - its arguments.
/// * `folder` - its working folder.
/// * `log` - the file its output goes to.
/// * `cancel` - set to `true` to stop; the program's job is killed.
///
/// Returns the exit code, or `None` when it was cancelled.
fn run_check(
    program: &Path,
    arguments: &[&str],
    folder: &Path,
    log: &Path,
    cancel: &AtomicBool,
) -> io::Result<Option<u32>> {
    let job = Job::new()?;
    let mut argument_list = Vec::new();
    for argument in arguments {
        argument_list.push(OsString::from(argument));
    }
    let request = SpawnRequest {
        program: program.to_path_buf(),
        command_line: CommandLine::Arguments(argument_list),
        working_dir: folder.to_path_buf(),
        environment: program_environment(program),
        output_log: Some(log.to_path_buf()),
        job: &job,
        window: Window::Hidden,
    };
    let child = spawn(&request)?;
    let started = std::time::Instant::now();
    loop {
        if let Some(code) = child.wait(Some(CHECK_CANCEL_POLL))? {
            return Ok(Some(code));
        }
        if cancel.load(Ordering::SeqCst) {
            job.terminate(1)?;
            // The output log is closed once the program is gone.
            let _ = child.wait(Some(CHECK_CANCEL_POLL * 10));
            return Ok(None);
        }
        if started.elapsed() >= CHECK_TIMEOUT {
            job.terminate(1)?;
            let _ = child.wait(Some(CHECK_CANCEL_POLL * 10));
            return Err(io::Error::other(format!(
                "it did not finish within {} seconds",
                CHECK_TIMEOUT.as_secs()
            )));
        }
    }
}

/// Checks a release entry against the catalog rules before anything is downloaded.
///
/// * `release` - the release.
///
/// Returns why the release cannot be installed, if it cannot.
fn check_release(release: &Release) -> Result<(), InstallError> {
    match validate(release) {
        Ok(()) => Ok(()),
        Err(message) => Err(InstallError::InvalidRelease {
            kind: release.kind,
            version: release.version.clone(),
            message,
        }),
    }
}

/// Makes the error of a release whose folder already exists.
///
/// * `release` - the release.
/// * `target` - its install folder.
fn already_installed(release: &Release, target: &Path) -> InstallError {
    InstallError::AlreadyInstalled {
        kind: release.kind,
        version: release.version.clone(),
        path: target.to_path_buf(),
    }
}

/// Makes the error of a `.tar.gz` archive that cannot be unpacked.
///
/// * `archive` - the archive.
/// * `error` - what went wrong.
fn tar_error(archive: &Path, error: &io::Error) -> InstallError {
    InstallError::Unpack {
        archive: archive.to_path_buf(),
        message: error.to_string(),
    }
}

/// Makes the error of a zip archive that cannot be unpacked.
///
/// * `archive` - the archive.
/// * `error` - what went wrong.
fn unpack_error(archive: &Path, error: &zip::result::ZipError) -> InstallError {
    InstallError::Unpack {
        archive: archive.to_path_buf(),
        message: error.to_string(),
    }
}

/// Makes the error of a file operation.
///
/// * `action` - what was done, such as "create" or "delete".
/// * `path` - the file or folder.
/// * `source` - the OS error.
fn io_error(action: &'static str, path: &Path, source: io::Error) -> InstallError {
    InstallError::Io {
        action,
        path: path.to_path_buf(),
        source,
    }
}

/// Creates a folder and its parents.
///
/// * `path` - the folder.
///
/// Returns the error when it cannot be created.
fn create_dir(path: &Path) -> Result<(), InstallError> {
    match std::fs::create_dir_all(path) {
        Ok(()) => Ok(()),
        Err(source) => Err(io_error("create", path, source)),
    }
}

/// Deletes a folder, trying again for a few seconds while its files are still held (a run
/// check that was just killed). A folder that is not there counts as deleted.
///
/// * `path` - the folder.
///
/// Returns the last error when the folder could not be deleted.
fn remove_dir_retrying(path: &Path) -> Result<(), InstallError> {
    remove_dir_trying(path, STAGING_DELETE_ATTEMPTS, STAGING_DELETE_PAUSE)
}

/// Does [`remove_dir_retrying`] with a given number of tries.
///
/// * `path` - the folder.
/// * `attempts` - how many times to try.
/// * `pause` - the pause between tries.
fn remove_dir_trying(path: &Path, attempts: u32, pause: Duration) -> Result<(), InstallError> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) if attempt < attempts => std::thread::sleep(pause),
            Err(source) => return Err(io_error("delete", path, source)),
        }
    }
}

/// Deletes a folder and everything in it.
///
/// * `path` - the folder.
///
/// Returns the error when it cannot be deleted.
fn remove_dir(path: &Path) -> Result<(), InstallError> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(source) => Err(io_error("delete", path, source)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_cancel_during_the_run_check_kills_the_program_at_once() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-check-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let system_root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        // ping waits about 30 seconds: a check program that hangs.
        let ping = system_root.join("System32").join("ping.exe");
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let pressed = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
            std::time::Instant::now()
        });
        let log = folder.join(CHECK_LOG);
        let result = run_check(&ping, &["-n", "30", "127.0.0.1"], &folder, &log, &cancel);
        let waited = pressed.join().unwrap().elapsed();
        assert_eq!(result.unwrap(), None);
        assert!(waited < Duration::from_secs(2), "Cancel took {waited:?}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_check_log_is_inside_the_staging_folder() {
        let folder = std::env::temp_dir().join(format!("pendevo-check-log-{}", std::process::id()));
        let staging = folder.join(".tmp-php-8.4.15-nts-Win32-vs17-x64");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&staging).unwrap();
        // where.exe stands in for php.exe; it rejects -v, so the check fails and says why.
        let system_root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        std::fs::copy(
            system_root.join("System32").join("where.exe"),
            staging.join("php.exe"),
        )
        .unwrap();
        std::fs::write(staging.join("php-cgi.exe"), b"MZ").unwrap();
        std::fs::write(staging.join("php.ini-development"), b"").unwrap();
        let never = AtomicBool::new(false);
        let error = check_runs(ComponentKind::Php, &staging, &never).unwrap_err();
        assert!(matches!(error, InstallError::CheckFailed { .. }), "{error}");
        // Nothing beside the staging folder: two builds of one series never share a log.
        let beside: Vec<PathBuf> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(beside, vec![staging.clone()]);
        assert!(!staging.join(CHECK_LOG).exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A release of Adminer installed from a local file, for the tests.
    fn adminer_release(archive: &Path) -> Release {
        Release {
            kind: ComponentKind::Adminer,
            version: "5.4.1".to_owned(),
            build: String::new(),
            urls: vec!["https://example.org/adminer-5.4.1.php".to_owned()],
            sha256: Some(crate::catalog::verify::sha256_file(archive).unwrap()),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: crate::builds::Arch::X64,
            size: None,
            archive: ArchiveKind::File,
            root: None,
            skip: Vec::new(),
            file_name: Some("adminer.php".to_owned()),
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        }
    }

    /// A second install of a build (New project while Components installs it) waits for the
    /// first one and takes the build it made, without a download of its own.
    #[test]
    fn an_install_of_the_same_build_waits_and_takes_the_first_ones_build() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-same-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let bin = folder.join("bin");
        let downloads = folder.join("downloads");
        let source = folder.join("adminer.php");
        std::fs::write(&source, b"<?php // every driver").unwrap();
        let release = adminer_release(&source);
        let never = AtomicBool::new(false);
        let archive = downloads.join(download_file_name(&release));
        let (first, waited) = take_download_slot(&archive, &mut |_| {}, &never).unwrap();
        assert!(!waited);

        let second_release = release.clone();
        let second_bin = bin.clone();
        let second = std::thread::spawn(move || {
            let mut steps = Vec::new();
            let result = install(
                &Downloader::new(),
                &second_release,
                &second_bin,
                &downloads,
                &mut |step| steps.push(step),
                &AtomicBool::new(false),
            );
            (result, steps)
        });
        std::thread::sleep(Duration::from_millis(300));
        let made = install_from_file(&source, &release, &bin, &mut |_| {}, &never).unwrap();
        drop(first);
        let (result, steps) = second.join().unwrap();
        assert_eq!(result.unwrap().folder, made.folder);
        assert_eq!(steps, vec![Step::Waiting]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A Cancel stops an install that waits for another download of the same build.
    #[test]
    fn a_cancel_stops_the_wait_for_the_same_download() {
        let archive = std::env::temp_dir().join(format!(
            "pendevo-wait-cancel-{}.download",
            std::process::id()
        ));
        let never = AtomicBool::new(false);
        let (_first, _) = take_download_slot(&archive, &mut |_| {}, &never).unwrap();
        let cancel = AtomicBool::new(true);
        let second = take_download_slot(&archive, &mut |_| {}, &cancel);
        assert!(matches!(second, Err(InstallError::Cancelled)));
    }

    /// A staging folder whose files a killed run check still holds is deleted once they are
    /// let go, instead of failing with "Cannot delete".
    #[test]
    fn a_held_staging_folder_is_deleted_once_it_is_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = std::env::temp_dir().join(format!(
            "pendevo-held-staging-{}/.tmp-php-8.4.15",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("php.exe");
        std::fs::write(&file, b"MZ").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        assert!(remove_dir_trying(&folder, 1, Duration::ZERO).is_err());
        let holder = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(held);
        });
        remove_dir_trying(&folder, 25, Duration::from_millis(100)).unwrap();
        holder.join().unwrap();
        assert!(!folder.exists());
        let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    }

    #[test]
    fn a_replacement_with_the_same_version_gets_its_own_folder() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-replace-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let bin = folder.join("bin");
        let archive = folder.join("adminer.php");
        std::fs::write(&archive, b"<?php // every driver").unwrap();
        let release = Release {
            kind: ComponentKind::Adminer,
            version: "5.4.1".to_owned(),
            build: String::new(),
            urls: vec!["https://example.org/adminer-5.4.1.php".to_owned()],
            sha256: Some(crate::catalog::verify::sha256_file(&archive).unwrap()),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: crate::builds::Arch::X64,
            size: None,
            archive: ArchiveKind::File,
            root: None,
            skip: Vec::new(),
            file_name: Some("adminer.php".to_owned()),
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        };
        let never = AtomicBool::new(false);
        let old = install_from_file(&archive, &release, &bin, &mut |_| {}, &never).unwrap();
        // A plain install of the same build is refused; a replacement is not.
        assert!(install_from_file(&archive, &release, &bin, &mut |_| {}, &never).is_err());
        let new = install_from_file_replacing(
            &archive,
            &release,
            &bin,
            Some(&old.folder),
            &mut |_| {},
            &never,
        )
        .unwrap();
        assert_ne!(new.folder, old.folder);
        assert!(old.folder.is_dir());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_sha1_check_and_the_single_file_copy_stop_on_cancel() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-sha1-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("wordpress.zip");
        std::fs::write(&file, b"zip").unwrap();
        let cancel = AtomicBool::new(true);
        assert_eq!(sha1_file_unless_cancelled(&file, &cancel).unwrap(), None);
        let copy = copy_file_unless_cancelled(&file, &folder.join("copy.zip"), &cancel);
        assert!(matches!(copy, Err(InstallError::Cancelled)));
        let never = AtomicBool::new(false);
        assert_eq!(
            sha1_file_unless_cancelled(&file, &never)
                .unwrap()
                .unwrap()
                .len(),
            40
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_download_file_names_the_processor() {
        let mut release = Release {
            kind: ComponentKind::Php,
            version: "8.4.15".to_owned(),
            build: "NTS x64 VS17".to_owned(),
            urls: Vec::new(),
            sha256: None,
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: crate::builds::Arch::X64,
            size: None,
            archive: ArchiveKind::Zip,
            root: None,
            skip: Vec::new(),
            file_name: None,
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        };
        assert_eq!(download_file_name(&release), "php-8.4.15-x64.download");
        release.arch = crate::builds::Arch::X86;
        assert_eq!(download_file_name(&release), "php-8.4.15-x86.download");
    }

    /// Writes a small `.tar.bz2` like Git for Windows': a program, a hard link to it, a
    /// symbolic link, the HTML manual with a hard link inside it, a compiler library that is
    /// left out, and a hard link to that left-out library.
    fn write_git_like_archive(path: &Path, unsafe_entry: bool) {
        let file = std::fs::File::create(path).unwrap();
        let encoder = bzip2::write::BzEncoder::new(file, bzip2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut add_file = |name: &str, data: &[u8]| {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder.append_data(&mut header, name, data).unwrap();
        };
        add_file("cmd/git.exe", b"MZ git");
        add_file("ucrt64/share/doc/git-doc/git.html", b"<html>");
        add_file("ucrt64/libexec/git-core/rustc_driver-c0d488bf.dll", b"big");
        add_file("ucrt64/libexec/git-core/libgit2-1.9.dll", b"kept");
        let mut link = |kind: tar::EntryType, name: &str, target: &str| {
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            header.set_entry_type(kind);
            header.set_cksum();
            builder.append_link(&mut header, name, target).unwrap();
        };
        link(tar::EntryType::Link, "ucrt64/bin/git.exe", "cmd/git.exe");
        link(
            tar::EntryType::Link,
            "ucrt64/share/doc/git-doc/index.html",
            "ucrt64/share/doc/git-doc/git.html",
        );
        link(
            tar::EntryType::Link,
            "ucrt64/bin/rustc_driver-c0d488bf.dll",
            "ucrt64/libexec/git-core/rustc_driver-c0d488bf.dll",
        );
        link(tar::EntryType::Symlink, "dev/fd", "/proc/self/fd");
        if unsafe_entry {
            let mut header = tar::Header::new_gnu();
            let name = b"../outside.txt";
            header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
            header.set_size(1);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder.append(&header, &b"x"[..]).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn a_tar_bz2_unpacks_with_hard_links_and_without_the_skipped_parts() {
        let folder = std::env::temp_dir().join(format!("pendevo-tar-bz2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let archive = folder.join("Git-2.56.1.2-64-bit.tar.bz2");
        write_git_like_archive(&archive, false);
        let destination = folder.join("out");
        std::fs::create_dir_all(&destination).unwrap();
        let skip = crate::catalog::refresh::git_skip();
        let never = AtomicBool::new(false);
        let mut steps = Vec::new();
        unpack_tar_bz2(
            &archive,
            None,
            &skip,
            &destination,
            &mut |step| steps.push(step),
            &never,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(destination.join("ucrt64\\bin\\git.exe")).unwrap(),
            b"MZ git",
            "the hard link has the content of the file it links to"
        );
        assert!(destination.join("cmd\\git.exe").is_file());
        assert!(
            destination
                .join("ucrt64\\libexec\\git-core\\libgit2-1.9.dll")
                .is_file()
        );
        assert_eq!(
            std::fs::read(destination.join("ucrt64\\share\\doc\\git-doc\\index.html")).unwrap(),
            b"<html>",
            "the HTML manual is kept, with its hard links"
        );
        assert!(
            !destination
                .join("ucrt64\\bin\\rustc_driver-c0d488bf.dll")
                .exists(),
            "a hard link to a left-out file is left out too"
        );
        assert!(
            !destination
                .join("ucrt64\\libexec\\git-core\\rustc_driver-c0d488bf.dll")
                .exists()
        );
        assert!(!destination.join("dev\\fd").exists(), "no symbolic links");
        let total = usize::try_from(std::fs::metadata(&archive).unwrap().len()).unwrap();
        assert_eq!(steps.last(), Some(&Step::Unpacking { done: total, total }));

        let cancel = AtomicBool::new(true);
        let again = folder.join("cancelled");
        std::fs::create_dir_all(&again).unwrap();
        let result = unpack_tar_bz2(&archive, None, &skip, &again, &mut |_| {}, &cancel);
        assert!(matches!(result, Err(InstallError::Cancelled)));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_tar_bz2_entry_that_leaves_the_folder_is_refused() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-tar-unsafe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let archive = folder.join("evil.tar.bz2");
        write_git_like_archive(&archive, true);
        let destination = folder.join("out");
        std::fs::create_dir_all(&destination).unwrap();
        let never = AtomicBool::new(false);
        let result = unpack_tar_bz2(&archive, None, &[], &destination, &mut |_| {}, &never);
        assert!(
            matches!(result, Err(InstallError::UnsafeEntry { .. })),
            "{result:?}"
        );
        assert!(!folder.join("outside.txt").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_install_folder_drops_the_archive_extension() {
        let mut release = Release {
            kind: ComponentKind::Git,
            version: "2.56.1.2".to_owned(),
            build: "64-bit".to_owned(),
            urls: vec![
                "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/Git-2.56.1.2-64-bit.tar.bz2"
                    .to_owned(),
            ],
            sha256: None,
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: crate::builds::Arch::X64,
            size: None,
            archive: ArchiveKind::TarBz2,
            root: None,
            skip: Vec::new(),
            file_name: None,
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        };
        assert_eq!(install_folder_name(&release), "Git-2.56.1.2-64-bit");
        release.urls = vec!["https://example.org/node-v24.11.1-win-x64.zip".to_owned()];
        release.version = "24.11.1".to_owned();
        assert_eq!(install_folder_name(&release), "node-v24.11.1-win-x64");
    }

    /// Meilisearch is one program: it lands as `meilisearch.exe` in `meilisearch-<version>`,
    /// the folder the scan of `bin` recognises by its name.
    #[test]
    fn meilisearch_installs_as_one_program_in_a_version_folder() {
        let catalog = crate::catalog::Catalog::built_in().unwrap();
        let release = catalog.releases(ComponentKind::Meilisearch)[0].clone();
        let folder_name = install_folder_name(&release);
        assert_eq!(folder_name, format!("meilisearch-{}", release.version));
        assert_eq!(release.file_name.as_deref(), Some("meilisearch.exe"));
        assert_eq!(
            crate::builds::main_file(ComponentKind::Meilisearch),
            "meilisearch.exe"
        );
        assert_eq!(
            check_command(ComponentKind::Meilisearch),
            Some(("meilisearch.exe", &["--version"][..]))
        );
        let guess =
            crate::builds::names::guess_from_folder_name(ComponentKind::Meilisearch, &folder_name)
                .unwrap();
        assert_eq!(guess.version, release.version);
    }

    #[test]
    fn an_archive_that_unpacks_to_more_than_its_limit_is_refused() {
        use std::io::Write as _;
        let folder =
            std::env::temp_dir().join(format!("pendevo-unpack-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let never = AtomicBool::new(false);

        // A zip whose entries declare 1200 bytes in all: refused before anything is written.
        let zip_path = folder.join("bomb.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for name in ["a.txt", "b.txt"] {
            writer.start_file(name, options).unwrap();
            writer.write_all(&[b'x'; 600]).unwrap();
        }
        writer.finish().unwrap();
        let zip_out = folder.join("zip-out");
        std::fs::create_dir_all(&zip_out).unwrap();
        let error = unpack_zip_within(&zip_path, None, &[], &zip_out, 1000, &mut |_| {}, &never)
            .unwrap_err();
        assert!(
            matches!(error, InstallError::TooLargeUnpacked { limit: 1000, .. }),
            "{error:?}"
        );
        assert!(
            error
                .to_string()
                .contains("unpacks to more than 1000 bytes"),
            "{error}"
        );
        assert!(!zip_out.join("a.txt").exists());
        unpack_zip_within(&zip_path, None, &[], &zip_out, 1200, &mut |_| {}, &never).unwrap();
        assert_eq!(std::fs::read(zip_out.join("b.txt")).unwrap().len(), 600);

        // A tar is counted while it is written: the file that goes past the limit is deleted.
        let tar_path = folder.join("bomb.tar.bz2");
        let file = std::fs::File::create(&tar_path).unwrap();
        let encoder = bzip2::write::BzEncoder::new(file, bzip2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        for name in ["one.txt", "two.txt"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(600);
            header.set_mode(0o644);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder
                .append_data(&mut header, name, &[7u8; 600][..])
                .unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
        let tar_out = folder.join("tar-out");
        std::fs::create_dir_all(&tar_out).unwrap();
        let error =
            unpack_tar_bz2_within(&tar_path, None, &[], &tar_out, 1000, &mut |_| {}, &never)
                .unwrap_err();
        assert!(
            matches!(error, InstallError::TooLargeUnpacked { limit: 1000, .. }),
            "{error:?}"
        );
        assert!(tar_out.join("one.txt").exists());
        assert!(!tar_out.join("two.txt").exists());
        unpack_tar_bz2_within(&tar_path, None, &[], &tar_out, 1200, &mut |_| {}, &never).unwrap();
        assert_eq!(std::fs::read(tar_out.join("two.txt")).unwrap().len(), 600);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_unpack_limit_follows_the_archive_size_within_bounds() {
        assert_eq!(unpacked_limit(0), UNPACKED_FLOOR);
        assert_eq!(unpacked_limit(100 * 1024 * 1024), 5000 * 1024 * 1024);
        assert_eq!(unpacked_limit(1024 * 1024 * 1024), UNPACKED_CEILING);
    }

    #[test]
    fn copy_within_stops_an_entry_longer_than_what_is_left() {
        let mut output = Vec::new();
        let copied = copy_within(&mut &[7u8; 1000][..], &mut output, 1000).unwrap();
        assert_eq!(copied, Some(1000));
        assert_eq!(output.len(), 1000);

        // An entry that says less than it holds is stopped one byte past the limit.
        let mut output = Vec::new();
        let copied = copy_within(&mut &[7u8; 5000][..], &mut output, 1000).unwrap();
        assert_eq!(copied, None);
        assert_eq!(output.len(), 1001);
    }
}
