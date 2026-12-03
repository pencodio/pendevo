//! Installing and removing components (spec: "Components screen", "Downloads look like what
//! they are"; design updates D).
//!
//! An install goes download → verify SHA-256 (SHA-1 for old releases that publish only that)
//! → unpack into `<data>\bin\<kind>\.tmp-<name>` → check that the program runs → write
//! `pendevo.json` with a new build id → rename to `<data>\bin\<kind>\<name>`, where
//! `<name>` is the download's file name ("php-8.4.15-nts-Win32-vs17-x64"). A failed or
//! cancelled install leaves only the `.tmp-` folder, which is deleted at once or at the next
//! start, so a half-unpacked component can never be used.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::builds::manifest::{
    MANIFEST_FILE, Manifest, Source, VersionSource, new_id, write_manifest,
};
use crate::builds::registry::{KnownBuild, Registry};
use crate::builds::scan::{TEMPORARY_PREFIX, legacy_build_words};
use crate::builds::{Build, component_folder, list_builds, resolve};
use crate::catalog::download::{DownloadError, Downloader};
use crate::catalog::verify::sha256_file_unless_cancelled;
use crate::catalog::{ArchiveKind, ComponentKind, Release, validate};
use crate::platform::windows::{CommandLine, Job, SpawnRequest, Window, sha1_file, spawn};

pub use crate::builds::resolve::installed_versions;

/// How long the "does it run" check may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);

/// Exit code Windows uses when a program cannot load a DLL it needs.
const STATUS_DLL_NOT_FOUND: u32 = 0xC000_0135;

/// Where an install is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Downloading { done: u64, total: Option<u64> },
    Verifying,
    Unpacking { done: usize, total: usize },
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
    let (build, _, _) = legacy_build_words(&release.build);
    for found in list_builds(bin, release.kind) {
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
    let stem = match file_name.rsplit_once('.') {
        Some((stem, extension)) if extension.eq_ignore_ascii_case("zip") => stem,
        _ => file_name,
    };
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
    check_release(release)?;
    if let Some(existing) = find_installed(bin, release) {
        return Err(already_installed(release, &existing.folder));
    }
    create_dir(downloads)?;
    let archive = downloads.join(format!(
        "{}-{}.download",
        release.kind.folder_name(),
        release.version
    ));
    let mut on_bytes = |done: u64, total: Option<u64>| progress(Step::Downloading { done, total });
    let downloaded = downloader.download(&release.urls, &archive, &mut on_bytes, cancel);
    if let Err(error) = downloaded {
        return Err(InstallError::Download(error));
    }
    let result = install_from_file(&archive, release, bin, progress, cancel);
    let _ = std::fs::remove_file(&archive);
    result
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
        let actual = sha1_file(archive).map(Some);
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
    check_release(release)?;
    if let Some(existing) = find_installed(bin, release) {
        return Err(already_installed(release, &existing.folder));
    }

    progress(Step::Verifying);
    let checksum = verify_checksum(archive, release, cancel)?;

    let parent = component_folder(bin, release.kind);
    create_dir(&parent)?;
    let wanted = install_folder_name(release);
    let staging = parent.join(format!("{TEMPORARY_PREFIX}{wanted}"));
    if staging.exists() {
        remove_dir(&staging)?;
    }
    create_dir(&staging)?;
    let manifest = match fill_staging(archive, release, &staging, checksum, progress, cancel) {
        Ok(manifest) => manifest,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error);
        }
    };

    // A Cancel pressed during the run check still leaves nothing behind.
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(InstallError::Cancelled);
    }
    let name = free_folder_name(&parent, &wanted);
    let target = parent.join(&name);
    if let Err(source) = std::fs::rename(&staging, &target) {
        let _ = std::fs::remove_dir_all(&staging);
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
        ArchiveKind::File => {
            // validate() made sure a single-file release has a plain file name.
            let name = release.file_name.as_deref().unwrap_or("download");
            let destination = staging.join(name);
            if let Err(source) = std::fs::copy(archive, &destination) {
                return Err(io_error("copy to", &destination, source));
            }
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(InstallError::Cancelled);
    }
    progress(Step::Checking);
    check_runs(release.kind, staging)?;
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

/// Unpacks a zip into `destination`. Every entry name is checked before anything is written,
/// so no entry can land outside `destination`.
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
    for index in 0..zip.len() {
        let entry = match zip.by_index(index) {
            Ok(entry) => entry,
            Err(error) => return Err(unpack_error(archive, &error)),
        };
        is_dir.push(entry.is_dir());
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
        let relative = match &strip {
            Some(prefix) => match name.strip_prefix(prefix) {
                Ok(relative) => relative.to_path_buf(),
                // Outside the chosen root (a ReadMe next to Apache24): not installed.
                Err(_) => continue,
            },
            None => name.clone(),
        };
        if relative.as_os_str().is_empty() || is_skipped(&relative, skip) {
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
        let mut writer = match std::fs::File::create(&output) {
            Ok(writer) => writer,
            Err(source) => return Err(io_error("create", &output, source)),
        };
        match copy_unless_cancelled(&mut entry, &mut writer, cancel) {
            Ok(true) => {}
            Ok(false) => return Err(InstallError::Cancelled),
            Err(source) => {
                return Err(InstallError::Unpack {
                    archive: archive.to_path_buf(),
                    message: format!("{}: {source}", name.display()),
                });
            }
        }
    }
    progress(Step::Unpacking { done: total, total });
    Ok(())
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

/// Returns whether an entry lies in one of the skipped top-level folders.
///
/// * `relative` - the entry's path inside the installed root.
/// * `skip` - the folders to leave out, compared without regard to case.
fn is_skipped(relative: &Path, skip: &[String]) -> bool {
    let Some(Component::Normal(first)) = relative.components().next() else {
        return false;
    };
    let first = first.to_string_lossy();
    skip.iter()
        .any(|folder| folder.eq_ignore_ascii_case(&first))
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
        ComponentKind::Mailpit => Some(("mailpit.exe", &["version"])),
        ComponentKind::Cloudflared => Some(("cloudflared.exe", &["--version"])),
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
        | ComponentKind::Cloudflared => &[],
        ComponentKind::Node => &["npm.cmd"],
        ComponentKind::Composer => &["composer.phar"],
        ComponentKind::CaBundle => &["cacert.pem"],
        ComponentKind::Adminer => &["adminer.php"],
    }
}

/// Checks that the unpacked component has its files and that its program starts and exits
/// cleanly. The program runs inside its own job with a minimal environment.
fn check_runs(kind: ComponentKind, folder: &Path) -> Result<(), InstallError> {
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
    let log = folder.with_extension("check.log");
    let _ = std::fs::remove_file(&log);
    let output = run_check(&program, arguments, folder, &log);
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    match output {
        Ok(0) => Ok(()),
        Ok(STATUS_DLL_NOT_FOUND) => Err(InstallError::CheckFailed {
            program,
            message: "a DLL it needs is missing. Install the latest Microsoft Visual C++ Redistributable (x64) from Microsoft, then install again.".to_owned(),
        }),
        Ok(code) => Err(InstallError::CheckFailed {
            program,
            message: format!("it exited with code {code}. {}", text.trim()),
        }),
        Err(error) => Err(InstallError::CheckFailed {
            program,
            message: error.to_string(),
        }),
    }
}

/// Runs a program and waits for its exit code.
fn run_check(program: &Path, arguments: &[&str], folder: &Path, log: &Path) -> io::Result<u32> {
    let job = Job::new()?;
    let mut argument_list = Vec::new();
    for argument in arguments {
        argument_list.push(OsString::from(argument));
    }
    let request = SpawnRequest {
        program: program.to_path_buf(),
        command_line: CommandLine::Arguments(argument_list),
        working_dir: folder.to_path_buf(),
        environment: check_environment(program),
        output_log: Some(log.to_path_buf()),
        job: &job,
        window: Window::Hidden,
    };
    let child = spawn(&request)?;
    match child.wait(Some(CHECK_TIMEOUT))? {
        Some(code) => Ok(code),
        None => {
            job.terminate(1)?;
            Err(io::Error::other(format!(
                "it did not finish within {} seconds",
                CHECK_TIMEOUT.as_secs()
            )))
        }
    }
}

/// The environment for the check: Windows' own folders, and the program's folder first on
/// `PATH` so it loads its own DLLs.
fn check_environment(program: &Path) -> Vec<(OsString, OsString)> {
    let mut environment = Vec::new();
    for name in ["SystemRoot", "SystemDrive", "WINDIR", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    let mut path = OsString::new();
    if let Some(folder) = program.parent() {
        path.push(folder.as_os_str());
        path.push(";");
    }
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        let system_root = PathBuf::from(system_root);
        path.push(system_root.join("System32").as_os_str());
        path.push(";");
        path.push(system_root.as_os_str());
    }
    environment.push((OsString::from("PATH"), path));
    environment
}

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

fn already_installed(release: &Release, target: &Path) -> InstallError {
    InstallError::AlreadyInstalled {
        kind: release.kind,
        version: release.version.clone(),
        path: target.to_path_buf(),
    }
}

fn unpack_error(archive: &Path, error: &zip::result::ZipError) -> InstallError {
    InstallError::Unpack {
        archive: archive.to_path_buf(),
        message: error.to_string(),
    }
}

fn io_error(action: &'static str, path: &Path, source: io::Error) -> InstallError {
    InstallError::Io {
        action,
        path: path.to_path_buf(),
        source,
    }
}

fn create_dir(path: &Path) -> Result<(), InstallError> {
    match std::fs::create_dir_all(path) {
        Ok(()) => Ok(()),
        Err(source) => Err(io_error("create", path, source)),
    }
}

fn remove_dir(path: &Path) -> Result<(), InstallError> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(source) => Err(io_error("delete", path, source)),
    }
}
