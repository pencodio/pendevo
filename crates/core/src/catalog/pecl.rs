//! PECL extensions PHP does not ship (milestone 15): a pinned list of the Windows builds of
//! `redis`, `apcu`, `imagick` and `mongodb` with their SHA-256, the download that puts one into
//! a PHP build, and its removal. The list lives in `assets/pecl.json` (compiled into the exe,
//! rewritten by the catalog workflow; roadmap milestone 36).
//!
//! Most builds come from `downloads.php.net/~windows/pecl/releases/`, which publishes no
//! checksum, so each SHA-256 there was taken when the build was pinned. The `mongodb` builds
//! for PHP 8.1 and up come from the GitHub releases of mongodb/mongo-php-driver, whose SHA-256
//! is GitHub's digest of each asset (milestone 17). Every build is NTS x64, like the PHP builds
//! PenDevo installs. The extension DLL goes into the build's `ext` folder as `php_<name>.dll`;
//! imagick also brings ImageMagick, whose libraries, coders and `config` folder go into
//! `<php>\imagick\`. The others need nothing besides the DLL (mongodb uses the OpenSSL DLLs PHP
//! ships).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;

use crate::catalog::download::{DownloadError, Downloader, partial_path, size_limit};
use crate::catalog::verify::sha256_file;

/// Where the PECL builds for Windows live.
const RELEASES: &str = "https://downloads.php.net/~windows/pecl/releases/";

/// Where an extension zip is published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeclHost {
    /// PHP for Windows' PECL folder; the zip holds `php_<name>.dll`.
    PhpNet,
    /// A release of the extension's own GitHub project, tagged with the extension version.
    GitHub {
        /// "owner/project".
        repository: &'static str,
        /// The DLL in the zip, installed as `php_<name>.dll`.
        dll: &'static str,
    },
}

/// One extension build for one PHP series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeclBuild {
    /// The extension name, as in `php.ini` ("redis").
    pub extension: &'static str,
    /// The extension version ("6.3.0").
    pub version: &'static str,
    /// The PHP series it is built for ("8.4").
    pub series: &'static str,
    /// The zip on downloads.php.net.
    pub file_name: &'static str,
    /// Lower-case hex.
    pub sha256: &'static str,
    /// The size of the zip.
    pub size_bytes: u64,
    /// Where the zip is published.
    pub host: PeclHost,
}

impl PeclBuild {
    /// Returns the address of the zip.
    pub fn url(&self) -> String {
        match self.host {
            PeclHost::PhpNet => format!(
                "{RELEASES}{}/{}/{}",
                self.extension, self.version, self.file_name
            ),
            PeclHost::GitHub { repository, .. } => format!(
                "https://github.com/{repository}/releases/download/{}/{}",
                self.version, self.file_name
            ),
        }
    }

    /// Returns the name of the extension DLL inside the zip.
    pub fn dll_in_zip(&self) -> String {
        match self.host {
            PeclHost::PhpNet => format!("php_{}.dll", self.extension),
            PeclHost::GitHub { dll, .. } => dll.to_owned(),
        }
    }
}

/// The extensions PenDevo can install, with the line the PHP tab shows under each name.
pub const EXTENSIONS: [(&str, &str); 4] = [
    ("apcu", "In-memory cache for PHP values"),
    ("imagick", "ImageMagick for images, with its own libraries"),
    ("mongodb", "MongoDB driver (mongo-php-driver)"),
    ("redis", "Redis client (phpredis)"),
];

/// The pinned builds, compiled into the exe: the newest stable build of each extension for each
/// PHP series it supports.
const BUILT_IN: &str = include_str!("../../../../assets/pecl.json");

/// The schema number this PenDevo reads. A file with another number gives no builds.
pub const SCHEMA: u32 = 1;

/// The file `assets/pecl.json`. Its strings are borrowed from the built-in text.
#[derive(Debug, Deserialize)]
struct PeclFile<'a> {
    schema: u32,
    #[serde(borrow, default)]
    builds: Vec<RawBuild<'a>>,
}

/// One build as the file writes it.
#[derive(Debug, Deserialize)]
struct RawBuild<'a> {
    extension: &'a str,
    version: &'a str,
    series: &'a str,
    file_name: &'a str,
    sha256: &'a str,
    size_bytes: u64,
    /// "php_net" or "github".
    host: &'a str,
    /// For "github": "owner/project".
    #[serde(default)]
    repository: Option<&'a str>,
    /// For "github": the DLL in the zip.
    #[serde(default)]
    dll: Option<&'a str>,
}

impl RawBuild<'static> {
    /// Returns the build, or `None` when its host is unknown or a GitHub build misses its
    /// project or DLL name.
    fn to_build(&self) -> Option<PeclBuild> {
        let host = match self.host {
            "php_net" => PeclHost::PhpNet,
            "github" => PeclHost::GitHub {
                repository: self.repository?,
                dll: self.dll?,
            },
            _ => return None,
        };
        Some(PeclBuild {
            extension: self.extension,
            version: self.version,
            series: self.series,
            file_name: self.file_name,
            sha256: self.sha256,
            size_bytes: self.size_bytes,
            host,
        })
    }
}

/// Returns the pinned builds, read once. A broken file gives no builds, so no extension is
/// offered, never a wrong one; a unit test keeps the built-in file valid.
fn builds() -> &'static [PeclBuild] {
    static BUILDS: OnceLock<Vec<PeclBuild>> = OnceLock::new();
    BUILDS.get_or_init(
        || match serde_json::from_str::<PeclFile<'static>>(BUILT_IN) {
            Ok(file) if file.schema == SCHEMA => {
                file.builds.iter().filter_map(RawBuild::to_build).collect()
            }
            _ => Vec::new(),
        },
    )
}

/// Errors of a PECL install or removal.
#[derive(Debug, thiserror::Error)]
pub enum PeclError {
    #[error("PenDevo has no {extension} build for PHP {series}.")]
    NoBuild { extension: String, series: String },
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error(
        "The {extension} download does not match its SHA-256 (expected {expected}, got {actual})."
    )]
    Checksum {
        extension: String,
        expected: String,
        actual: String,
    },
    #[error("The {extension} zip has no php_{extension}.dll.")]
    NoDll { extension: String },
    #[error("The {extension} zip cannot be read: {message}")]
    Unpack { extension: String, message: String },
    #[error(
        "The {extension} zip unpacks to more than {limit_text}, far more than the extension needs, so it was not installed."
    )]
    TooLarge {
        extension: String,
        /// The limit for people, such as "1.0 GB".
        limit_text: String,
    },
    #[error("The install was cancelled.")]
    Cancelled,
    #[error("Cannot {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Returns the build of an extension for a PHP version, when PenDevo has one.
///
/// * `extension` - the extension name ("redis").
/// * `php_version` - the PHP version ("8.4.15") or series ("8.4").
pub fn build_for(extension: &str, php_version: &str) -> Option<PeclBuild> {
    let series = crate::builds::series(php_version);
    builds()
        .iter()
        .find(|build| build.extension == extension && build.series == series)
        .copied()
}

/// Returns whether a name is one of the extensions PenDevo installs.
///
/// * `extension` - the extension name.
pub fn is_pecl(extension: &str) -> bool {
    EXTENSIONS.iter().any(|(name, _)| *name == extension)
}

/// The folder that holds ImageMagick for imagick in a PHP build.
///
/// * `php_dir` - the PHP build folder.
pub fn imagick_dir(php_dir: &Path) -> PathBuf {
    php_dir.join("imagick")
}

/// Returns the DLL of an extension in a PHP build.
///
/// * `php_dir` - the PHP build folder.
/// * `extension` - the extension name.
pub fn extension_dll(php_dir: &Path, extension: &str) -> PathBuf {
    php_dir.join("ext").join(format!("php_{extension}.dll"))
}

/// Downloads an extension build, checks its SHA-256 and puts it into a PHP build.
///
/// * `downloader` - the HTTPS client.
/// * `build` - the build to install.
/// * `php_dir` - the PHP build folder.
/// * `downloads` - where the unchecked zip waits.
/// * `task_id` - the task's id, which makes the names of its temporary file and folder its own.
/// * `progress` - called with the bytes done and the total.
/// * `cancel` - set to `true` to stop.
///
/// Returns the path of the extension DLL.
pub fn install(
    downloader: &Downloader,
    build: &PeclBuild,
    php_dir: &Path,
    downloads: &Path,
    task_id: u64,
    progress: &mut dyn FnMut(u64, Option<u64>),
    cancel: &AtomicBool,
) -> Result<PathBuf, PeclError> {
    std::fs::create_dir_all(downloads).map_err(io_error("create", downloads))?;
    let partial = partial_path(downloads, build.file_name, task_id);
    downloader.download_at_most(
        &[build.url()],
        &partial,
        size_limit(Some(build.size_bytes)),
        progress,
        cancel,
    )?;
    let actual = sha256_file(&partial).map_err(io_error("read", &partial))?;
    if !actual.eq_ignore_ascii_case(build.sha256) {
        let _ = std::fs::remove_file(&partial);
        return Err(PeclError::Checksum {
            extension: build.extension.to_owned(),
            expected: build.sha256.to_owned(),
            actual,
        });
    }
    let result = unpack(
        &partial,
        build.extension,
        &build.dll_in_zip(),
        php_dir,
        task_id,
        cancel,
    );
    let _ = std::fs::remove_file(&partial);
    result
}

/// The start of the name of the folder, next to `ext` in a PHP build, where an install unpacks
/// its files before it moves them in.
pub const STAGING_PREFIX: &str = ".tmp-pecl-";

/// Returns the folder where a task unpacks an extension.
///
/// * `php_dir` - the PHP build folder.
/// * `extension` - the extension name.
/// * `task_id` - the task's id.
pub fn staging_dir(php_dir: &Path, extension: &str, task_id: u64) -> PathBuf {
    php_dir.join(format!("{STAGING_PREFIX}{extension}-{task_id}"))
}

/// Takes the extension DLL, and for imagick ImageMagick, out of a checked zip. The files are
/// unpacked into a staging folder and moved into the PHP build at the end, the DLL last, so a
/// half install never looks installed. When it is cancelled or fails part way, nothing stays.
///
/// * `zip_path` - the zip.
/// * `extension` - the extension name.
/// * `dll_in_zip` - the name of the extension DLL in the zip (see [`PeclBuild::dll_in_zip`]).
/// * `php_dir` - the PHP build folder.
/// * `task_id` - the task's id, which names the staging folder.
/// * `cancel` - set to `true` to stop.
///
/// Returns the path of the extension DLL.
fn unpack(
    zip_path: &Path,
    extension: &str,
    dll_in_zip: &str,
    php_dir: &Path,
    task_id: u64,
    cancel: &AtomicBool,
) -> Result<PathBuf, PeclError> {
    let staging = staging_dir(php_dir, extension, task_id);
    let _ = std::fs::remove_dir_all(&staging);
    let result =
        unpack_files(zip_path, extension, dll_in_zip, &staging, cancel).and_then(|staged| {
            // The last check: once the files move in, the install is done.
            if cancel.load(Ordering::SeqCst) {
                return Err(PeclError::Cancelled);
            }
            move_in(&staging, &staged, extension, php_dir)
        });
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Writes the files of an extension into a staging folder, laid out as in the PHP build.
///
/// * `zip_path` - the zip.
/// * `extension` - the extension name.
/// * `dll_in_zip` - the name of the extension DLL in the zip, at its top level.
/// * `staging` - the staging folder.
/// * `cancel` - set to `true` to stop.
///
/// Returns the path of every file written, relative to the staging folder. The files written
/// may add up to no more than the unpack limit archives have ([`unpacked_limit`] of the zip's
/// size).
///
/// [`unpacked_limit`]: crate::catalog::install::unpacked_limit
fn unpack_files(
    zip_path: &Path,
    extension: &str,
    dll_in_zip: &str,
    staging: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, PeclError> {
    let limit = crate::catalog::install::archive_limit(zip_path);
    unpack_files_within(zip_path, extension, dll_in_zip, staging, limit, cancel)
}

/// The body of [`unpack_files`], with the limit given.
///
/// * `limit` - the most bytes the files written may add up to.
///
/// The other arguments and the result are those of [`unpack_files`].
fn unpack_files_within(
    zip_path: &Path,
    extension: &str,
    dll_in_zip: &str,
    staging: &Path,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, PeclError> {
    let too_large = || PeclError::TooLarge {
        extension: extension.to_owned(),
        limit_text: crate::catalog::download::size_text(limit),
    };
    let mut left = limit;
    let unpack_error = |error: zip::result::ZipError| PeclError::Unpack {
        extension: extension.to_owned(),
        message: error.to_string(),
    };
    let file = std::fs::File::open(zip_path).map_err(io_error("open", zip_path))?;
    let mut archive = zip::ZipArchive::new(file).map_err(unpack_error)?;
    let dll_name = format!("php_{extension}.dll");
    let zip_dll = dll_in_zip.to_ascii_lowercase();
    let mut found_dll = false;
    let mut written = Vec::new();
    for index in 0..archive.len() {
        if cancel.load(Ordering::SeqCst) {
            return Err(PeclError::Cancelled);
        }
        let mut entry = archive.by_index(index).map_err(unpack_error)?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let text = name.to_string_lossy().replace('\\', "/");
        let lower = text.to_ascii_lowercase();
        let relative = if lower == zip_dll {
            found_dll = true;
            PathBuf::from("ext").join(&dll_name)
        } else if extension == "imagick" && is_imagemagick_file(&lower) {
            PathBuf::from("imagick").join(&name)
        } else {
            continue;
        };
        // A zip that declares too much stops before the file is written; the copy is counted
        // too, in case the declared size lies.
        if entry.size() > left {
            return Err(too_large());
        }
        let target = staging.join(&relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io_error("create", parent))?;
        }
        let mut output = std::fs::File::create(&target).map_err(io_error("create", &target))?;
        let copied = crate::catalog::install::copy_within(&mut entry, &mut output, left)
            .map_err(io_error("write", &target))?;
        let Some(copied) = copied else {
            drop(output);
            let _ = std::fs::remove_file(&target);
            return Err(too_large());
        };
        left -= copied;
        written.push(relative);
    }
    if !found_dll {
        return Err(PeclError::NoDll {
            extension: extension.to_owned(),
        });
    }
    Ok(written)
}

/// Moves the unpacked files into the PHP build, the extension DLL last. When a move fails,
/// the files already moved are deleted again.
///
/// * `staging` - the staging folder.
/// * `staged` - the files in it, relative to it.
/// * `extension` - the extension name.
/// * `php_dir` - the PHP build folder.
///
/// Returns the path of the extension DLL.
fn move_in(
    staging: &Path,
    staged: &[PathBuf],
    extension: &str,
    php_dir: &Path,
) -> Result<PathBuf, PeclError> {
    let dll = extension_dll(php_dir, extension);
    let dll_relative = PathBuf::from("ext").join(format!("php_{extension}.dll"));
    let library_dir = imagick_dir(php_dir);
    let library_was_there = library_dir.exists();
    let mut order: Vec<&PathBuf> = staged
        .iter()
        .filter(|path| **path != dll_relative)
        .collect();
    order.push(&dll_relative);
    let mut moved = Vec::new();
    for relative in order {
        let target = php_dir.join(relative);
        let result = move_file(&staging.join(relative), &target);
        if let Err(error) = result {
            for path in &moved {
                let _ = std::fs::remove_file(path);
            }
            if !library_was_there && library_dir.is_dir() {
                let _ = std::fs::remove_dir_all(&library_dir);
            }
            return Err(error);
        }
        moved.push(target);
    }
    Ok(dll)
}

/// Moves one file, making its folder; a file already there is replaced.
fn move_file(from: &Path, to: &Path) -> Result<(), PeclError> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(io_error("create", parent))?;
    }
    std::fs::rename(from, to).map_err(io_error("move", to))
}

/// Tells whether a file of the imagick zip belongs to ImageMagick: its libraries, coders and
/// filters at the top, and its `config` folder. Debug symbols, docs and examples are left out.
///
/// * `lower` - the path in the zip, in lower case with `/`.
fn is_imagemagick_file(lower: &str) -> bool {
    if lower.starts_with("config/") {
        return true;
    }
    !lower.contains('/') && lower.ends_with(".dll") && !lower.starts_with("php_")
}

/// Deletes an extension from a PHP build: its DLL, and for imagick the ImageMagick folder.
///
/// * `php_dir` - the PHP build folder.
/// * `extension` - the extension name.
pub fn remove(php_dir: &Path, extension: &str) -> Result<(), PeclError> {
    let dll = extension_dll(php_dir, extension);
    if dll.is_file() {
        std::fs::remove_file(&dll).map_err(io_error("delete", &dll))?;
    }
    if extension == "imagick" {
        let folder = imagick_dir(php_dir);
        if folder.is_dir() {
            std::fs::remove_dir_all(&folder).map_err(io_error("delete", &folder))?;
        }
    }
    Ok(())
}

/// Makes the error of a file action.
fn io_error(action: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> PeclError {
    let path = path.to_path_buf();
    move |source| PeclError::Io {
        action,
        path,
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// The built-in file reads, has the schema this PenDevo knows, and every entry becomes a
    /// build.
    #[test]
    fn the_built_in_file_is_valid() {
        let file: PeclFile = serde_json::from_str(BUILT_IN).unwrap();
        assert_eq!(file.schema, SCHEMA);
        assert!(!file.builds.is_empty());
        assert_eq!(builds().len(), file.builds.len());
    }

    #[test]
    fn every_extension_has_a_build_for_each_series() {
        for (extension, _) in EXTENSIONS {
            for series in ["7.4", "8.0", "8.1", "8.2", "8.3", "8.4", "8.5"] {
                let build = build_for(extension, &format!("{series}.3")).unwrap();
                assert_eq!(build.sha256.len(), 64);
                assert!(
                    build
                        .sha256
                        .chars()
                        .all(|character| character.is_ascii_hexdigit()
                            && !character.is_ascii_uppercase())
                );
                assert!(build.file_name.contains(&format!("-{series}-nts-")));
                assert!(build.file_name.starts_with(&format!("php_{extension}-")));
                assert!(build.url().starts_with("https://"));
                assert!(build.url().ends_with(build.file_name));
            }
        }
        assert!(build_for("redis", "7.3.33").is_none());
        assert!(build_for("xdebug", "8.4.15").is_none());
    }

    /// The mongodb driver: 2.5.10 from its GitHub releases for PHP 8.1 to 8.6, whose zips name
    /// the DLL after the zip, and 1.20.1 from the PECL folder for PHP 7.4 and 8.0.
    #[test]
    fn mongodb_comes_from_github_from_php_8_1_and_from_the_pecl_folder_below() {
        for series in ["8.1", "8.2", "8.3", "8.4", "8.5", "8.6"] {
            let build = build_for("mongodb", &format!("{series}.0")).unwrap();
            assert_eq!(build.version, "2.5.10");
            assert!(build.file_name.ends_with("-x86_64.zip"));
            assert_eq!(
                build.url(),
                format!(
                    "https://github.com/mongodb/mongo-php-driver/releases/download/2.5.10/{}",
                    build.file_name
                )
            );
            assert_eq!(build.dll_in_zip(), build.file_name.replace(".zip", ".dll"));
        }
        for series in ["7.4", "8.0"] {
            let build = build_for("mongodb", series).unwrap();
            assert_eq!(build.version, "1.20.1");
            assert_eq!(build.host, PeclHost::PhpNet);
            assert!(
                build.url().starts_with(
                    "https://downloads.php.net/~windows/pecl/releases/mongodb/1.20.1/"
                )
            );
            assert_eq!(build.dll_in_zip(), "php_mongodb.dll");
        }
        assert!(build_for("mongodb", "7.3.33").is_none());
        assert!(build_for("redis", "8.6.0").is_none());
    }

    /// A GitHub zip of the mongodb driver holds the DLL under its own long name, with the
    /// licences beside it: the DLL goes into `ext` as php_mongodb.dll and nothing else stays.
    #[test]
    fn a_dll_with_its_own_name_in_the_zip_becomes_php_name_dll() {
        let root =
            std::env::temp_dir().join(format!("pendevo-pecl-mongodb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("mongodb.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for name in [
            "LICENSE",
            "LICENSE.txt",
            "php_mongodb-2.5.10-8.4-nts-vs17-x86_64.dll",
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"x").unwrap();
        }
        writer.finish().unwrap();
        let php_dir = root.join("php");
        let cancel = AtomicBool::new(false);
        let build = build_for("mongodb", "8.4.15").unwrap();
        let dll = unpack(
            &zip_path,
            "mongodb",
            &build.dll_in_zip(),
            &php_dir,
            1,
            &cancel,
        )
        .unwrap();
        assert_eq!(dll, php_dir.join("ext").join("php_mongodb.dll"));
        assert!(dll.is_file());
        let in_ext: Vec<_> = std::fs::read_dir(php_dir.join("ext")).unwrap().collect();
        assert_eq!(in_ext.len(), 1);
        assert!(!php_dir.join("LICENSE").exists());
        // The PECL folder's name is not taken from such a zip.
        let error = unpack(
            &zip_path,
            "mongodb",
            "php_mongodb.dll",
            &php_dir,
            2,
            &cancel,
        )
        .unwrap_err();
        assert!(matches!(error, PeclError::NoDll { .. }), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn imagick_unpacks_its_libraries_and_remove_deletes_them() {
        let root = std::env::temp_dir().join(format!("pendevo-pecl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("imagick.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for name in [
            "php_imagick.dll",
            "php_imagick.pdb",
            "CORE_RL_MagickCore_.dll",
            "CORE_RL_MagickCore_.pdb",
            "IM_MOD_RL_png_.dll",
            "config/policy.xml",
            "examples/captcha.php",
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"x").unwrap();
        }
        writer.finish().unwrap();
        let php_dir = root.join("php");
        let cancel = AtomicBool::new(false);
        let dll = unpack(
            &zip_path,
            "imagick",
            "php_imagick.dll",
            &php_dir,
            1,
            &cancel,
        )
        .unwrap();
        assert_eq!(dll, php_dir.join("ext").join("php_imagick.dll"));
        let library = imagick_dir(&php_dir);
        assert!(library.join("CORE_RL_MagickCore_.dll").is_file());
        assert!(library.join("IM_MOD_RL_png_.dll").is_file());
        assert!(library.join("config").join("policy.xml").is_file());
        assert!(!library.join("CORE_RL_MagickCore_.pdb").exists());
        assert!(!library.join("examples").exists());
        remove(&php_dir, "imagick").unwrap();
        assert!(!dll.exists());
        assert!(!library.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A PECL zip may unpack to no more than the limit archives have (security review L19):
    /// one entry over it, or entries that add up to more, are refused.
    #[test]
    fn a_zip_that_unpacks_to_more_than_its_limit_is_refused() {
        let root = std::env::temp_dir().join(format!("pendevo-pecl-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let write_zip = |path: &Path, files: &[(&str, usize)]| {
            let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            for (name, size) in files {
                writer.start_file(*name, options).unwrap();
                writer.write_all(&vec![b'x'; *size]).unwrap();
            }
            writer.finish().unwrap();
        };
        let cancel = AtomicBool::new(false);

        let one = root.join("redis.zip");
        write_zip(&one, &[("php_redis.dll", 2000)]);
        let staging = root.join("staging-one");
        let error = unpack_files_within(&one, "redis", "php_redis.dll", &staging, 1000, &cancel)
            .unwrap_err();
        assert!(matches!(error, PeclError::TooLarge { .. }), "{error:?}");
        assert!(!staging.join("ext").join("php_redis.dll").exists());

        let two = root.join("imagick.zip");
        write_zip(
            &two,
            &[("php_imagick.dll", 600), ("CORE_RL_MagickCore_.dll", 600)],
        );
        let staging = root.join("staging-two");
        let error =
            unpack_files_within(&two, "imagick", "php_imagick.dll", &staging, 1000, &cancel)
                .unwrap_err();
        assert!(matches!(error, PeclError::TooLarge { .. }), "{error:?}");

        // Within the limit it unpacks.
        let staging = root.join("staging-three");
        let staged =
            unpack_files_within(&one, "redis", "php_redis.dll", &staging, 2000, &cancel).unwrap();
        assert_eq!(staged.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A PenDevo killed in the middle of an unpack leaves only the staging folder: no DLL in
    /// `ext`, so the PHP tab does not list the extension as installed.
    #[test]
    fn a_killed_unpack_leaves_only_the_staging_folder() {
        let root = std::env::temp_dir().join(format!("pendevo-pecl-kill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("imagick.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for name in ["php_imagick.dll", "CORE_RL_MagickCore_.dll"] {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"x").unwrap();
        }
        writer.finish().unwrap();
        let php_dir = root.join("php");
        std::fs::create_dir_all(php_dir.join("ext")).unwrap();
        let staging = staging_dir(&php_dir, "imagick", 7);
        let cancel = AtomicBool::new(false);
        // Only the unpack runs, as when the process dies before the files move in.
        let staged =
            unpack_files(&zip_path, "imagick", "php_imagick.dll", &staging, &cancel).unwrap();
        assert_eq!(staged.len(), 2);
        assert!(staging.join("ext").join("php_imagick.dll").is_file());
        assert!(!extension_dll(&php_dir, "imagick").exists());
        assert!(!imagick_dir(&php_dir).exists());
        assert!(crate::services::php_cgi::switchable_extensions(&php_dir).is_empty());
        // The full unpack moves the files in and drops its staging folder.
        let dll = unpack(
            &zip_path,
            "imagick",
            "php_imagick.dll",
            &php_dir,
            8,
            &cancel,
        )
        .unwrap();
        assert!(dll.is_file());
        assert!(
            imagick_dir(&php_dir)
                .join("CORE_RL_MagickCore_.dll")
                .is_file()
        );
        assert!(!staging_dir(&php_dir, "imagick", 8).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unpack_that_stops_part_way_leaves_no_files() {
        let root = std::env::temp_dir().join(format!("pendevo-pecl-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // The libraries come first and the extension DLL is missing, so the unpack stops
        // after it has written files, as a Cancel between two entries does.
        let zip_path = root.join("imagick.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for name in ["CORE_RL_MagickCore_.dll", "config/policy.xml"] {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"x").unwrap();
        }
        writer.finish().unwrap();
        let php_dir = root.join("php");
        let cancel = AtomicBool::new(false);
        let error = unpack(
            &zip_path,
            "imagick",
            "php_imagick.dll",
            &php_dir,
            1,
            &cancel,
        )
        .unwrap_err();
        assert!(matches!(error, PeclError::NoDll { .. }), "{error}");
        assert!(!imagick_dir(&php_dir).exists());
        assert!(!extension_dll(&php_dir, "imagick").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
