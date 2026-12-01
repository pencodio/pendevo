//! Installing and removing components (spec: "Components screen", "Downloads look like what
//! they are").
//!
//! An install goes download → verify SHA-256 → unpack into a staging folder → check that the
//! program runs → move into `<data>\bin\<kind>\<version>`. A failed or cancelled install
//! leaves nothing in the version folder, so a half-unpacked component can never be used.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::catalog::download::{DownloadError, Downloader};
use crate::catalog::verify::sha256_file;
use crate::catalog::{ArchiveKind, ComponentKind, Release, validate};
use crate::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};

/// Written into a version folder as the last step of an install. A folder without it is not
/// a finished install.
pub const MARKER_FILE: &str = ".pendevo-installed.json";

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
        "The download {file} is damaged or not the expected file (SHA-256 {actual}, expected {expected}). Try again; if it keeps failing, check for new versions."
    )]
    ChecksumMismatch {
        file: PathBuf,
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

/// What the marker file records about an install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledInfo {
    pub kind: ComponentKind,
    pub version: String,
    pub build: String,
    pub sha256: Option<String>,
}

/// Returns the folder a version is installed in: `<bin>\<kind>\<version>`.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `version` - the version.
pub fn component_dir(bin: &Path, kind: ComponentKind, version: &str) -> PathBuf {
    bin.join(kind.folder_name()).join(version)
}

/// Returns whether a version is fully installed (its marker file exists).
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `version` - the version.
pub fn is_installed(bin: &Path, kind: ComponentKind, version: &str) -> bool {
    component_dir(bin, kind, version)
        .join(MARKER_FILE)
        .is_file()
}

/// Lists the installed versions of a component, in no particular order.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
pub fn installed_versions(bin: &Path, kind: ComponentKind) -> Vec<String> {
    let mut versions = Vec::new();
    let Ok(entries) = std::fs::read_dir(bin.join(kind.folder_name())) else {
        return versions;
    };
    for entry in entries.flatten() {
        if entry.path().join(MARKER_FILE).is_file()
            && let Some(name) = entry.file_name().to_str()
        {
            versions.push(name.to_owned());
        }
    }
    versions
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
/// Returns the version folder.
pub fn install(
    downloader: &Downloader,
    release: &Release,
    bin: &Path,
    downloads: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<PathBuf, InstallError> {
    check_release(release)?;
    let target = component_dir(bin, release.kind, &release.version);
    if target.exists() && is_installed(bin, release.kind, &release.version) {
        return Err(already_installed(release, &target));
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

/// Installs a release from an already downloaded file: verify, unpack, check, move.
///
/// * `archive` - the downloaded file.
/// * `release` - what it is.
/// * `bin` - `<data>\bin`.
/// * `progress` - called at each step.
/// * `cancel` - set to `true` to stop; nothing is left behind.
///
/// Returns the version folder.
pub fn install_from_file(
    archive: &Path,
    release: &Release,
    bin: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<PathBuf, InstallError> {
    check_release(release)?;
    let target = component_dir(bin, release.kind, &release.version);
    if target.exists() {
        if is_installed(bin, release.kind, &release.version) {
            return Err(already_installed(release, &target));
        }
        // A folder without the marker is left over from an install that did not finish.
        remove_dir(&target)?;
    }

    progress(Step::Verifying);
    if let Some(expected) = &release.sha256 {
        let actual = match sha256_file(archive) {
            Ok(actual) => actual,
            Err(source) => return Err(io_error("read", archive, source)),
        };
        if &actual != expected {
            return Err(InstallError::ChecksumMismatch {
                file: archive.to_path_buf(),
                expected: expected.clone(),
                actual,
            });
        }
    }

    let staging = bin.join(".staging").join(format!(
        "{}-{}",
        release.kind.folder_name(),
        release.version
    ));
    if staging.exists() {
        remove_dir(&staging)?;
    }
    create_dir(&staging)?;
    let result = fill_staging(archive, release, &staging, progress, cancel);
    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }

    let parent = bin.join(release.kind.folder_name());
    create_dir(&parent)?;
    if let Err(source) = std::fs::rename(&staging, &target) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(io_error("move the new install to", &target, source));
    }
    Ok(target)
}

/// Unpacks, checks and marks the staging folder.
fn fill_staging(
    archive: &Path,
    release: &Release,
    staging: &Path,
    progress: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<(), InstallError> {
    match release.archive {
        ArchiveKind::Zip => {
            unpack_zip(archive, release.root.as_deref(), staging, progress, cancel)?
        }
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
    let info = InstalledInfo {
        kind: release.kind,
        version: release.version.clone(),
        build: release.build.clone(),
        sha256: release.sha256.clone(),
    };
    let marker = staging.join(MARKER_FILE);
    let text = match serde_json::to_string_pretty(&info) {
        Ok(text) => text,
        Err(error) => return Err(io_error("write", &marker, io::Error::other(error))),
    };
    if let Err(source) = std::fs::write(&marker, text) {
        return Err(io_error("write", &marker, source));
    }
    Ok(())
}

/// Removes an installed version. The caller makes sure no project or instance uses it.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
/// * `version` - the version.
///
/// Returns nothing on success.
pub fn remove(bin: &Path, kind: ComponentKind, version: &str) -> Result<(), InstallError> {
    let target = component_dir(bin, kind, version);
    if !target.exists() {
        return Err(InstallError::NotInstalled {
            kind,
            version: version.to_owned(),
        });
    }
    // The marker goes first: if deleting the rest fails half way, the folder no longer
    // counts as installed.
    let _ = std::fs::remove_file(target.join(MARKER_FILE));
    remove_dir(&target)
}

/// Unpacks a zip into `destination`. Every entry name is checked before anything is written,
/// so no entry can land outside `destination`.
///
/// * `archive` - the zip file.
/// * `root` - the folder inside the zip to install; without it a single top-level folder is
///   unwrapped.
/// * `destination` - an existing folder.
/// * `progress` - told how many entries are done.
/// * `cancel` - set to `true` to stop.
///
/// Returns nothing on success.
pub fn unpack_zip(
    archive: &Path,
    root: Option<&str>,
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
        if relative.as_os_str().is_empty() {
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
        if let Err(source) = io::copy(&mut entry, &mut writer) {
            return Err(InstallError::Unpack {
                archive: archive.to_path_buf(),
                message: format!("{}: {source}", name.display()),
            });
        }
    }
    progress(Step::Unpacking { done: total, total });
    Ok(())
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
        ComponentKind::Redis => Some(("redis-server.exe", &["--version"])),
        ComponentKind::Mailpit => Some(("mailpit.exe", &["version"])),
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
        ComponentKind::Redis | ComponentKind::Mailpit | ComponentKind::Bun => &[],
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
