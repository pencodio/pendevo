//! PECL extensions PHP does not ship (milestone 15): a pinned list of the PHP for Windows
//! builds of `redis`, `apcu` and `imagick` with their SHA-256, the download that puts one into a
//! PHP build, and its removal.
//!
//! The builds come from `downloads.php.net/~windows/pecl/releases/`, which publishes no checksum,
//! so each SHA-256 here was taken when the list was made (2026-12-02). Every build is NTS x64,
//! like the PHP builds PenDevo installs. `php_<name>.dll` goes into the build's `ext` folder;
//! imagick also brings ImageMagick, whose libraries, coders and `config` folder go into
//! `<php>\imagick\`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::catalog::download::{DownloadError, Downloader, partial_path};
use crate::catalog::verify::sha256_file;

/// Where the PECL builds for Windows live.
const RELEASES: &str = "https://downloads.php.net/~windows/pecl/releases/";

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
}

impl PeclBuild {
    /// Returns the address of the zip.
    pub fn url(&self) -> String {
        format!(
            "{RELEASES}{}/{}/{}",
            self.extension, self.version, self.file_name
        )
    }
}

/// The extensions PenDevo can install, with the line the PHP tab shows under each name.
pub const EXTENSIONS: [(&str, &str); 3] = [
    ("apcu", "In-memory cache for PHP values"),
    ("imagick", "ImageMagick for images, with its own libraries"),
    ("redis", "Redis client (phpredis)"),
];

/// The newest stable build of each extension for each PHP series from 7.4 to 8.5, checked on
/// 2026-12-02.
const BUILDS: [PeclBuild; 21] = [
    PeclBuild {
        extension: "redis",
        version: "6.3.0",
        series: "7.4",
        file_name: "php_redis-6.3.0-7.4-nts-vc15-x64.zip",
        sha256: "c74f1fb5500b493050839330b4cbfb84dafc07da99b898939ac4b690fe74de1a",
        size_bytes: 720719,
    },
    PeclBuild {
        extension: "redis",
        version: "6.3.0",
        series: "8.0",
        file_name: "php_redis-6.3.0-8.0-nts-vs16-x64.zip",
        sha256: "9d3143049d3c27e715ea92a023dfab92389df985aec224d6ed9d092b4ba5ea9a",
        size_bytes: 750005,
    },
    PeclBuild {
        extension: "redis",
        version: "6.3.0",
        series: "8.1",
        file_name: "php_redis-6.3.0-8.1-nts-vs16-x64.zip",
        sha256: "952ec845408e343f273eab109e62a9c7732178d93985120736da4a171d41b9b0",
        size_bytes: 751232,
    },
    PeclBuild {
        extension: "redis",
        version: "6.3.0",
        series: "8.2",
        file_name: "php_redis-6.3.0-8.2-nts-vs16-x64.zip",
        sha256: "b2b730b99b97352212b338c01f7dde577857e31c5f8e1d011ec2871e63f8f87c",
        size_bytes: 763251,
    },
    PeclBuild {
        extension: "redis",
        version: "6.3.0",
        series: "8.3",
        file_name: "php_redis-6.3.0-8.3-nts-vs16-x64.zip",
        sha256: "519fc1bdf54323d3ab08443c66f77e783d314c13b532e27cc8b390def7f81b60",
        size_bytes: 764694,
    },
    PeclBuild {
        extension: "redis",
        version: "6.3.0",
        series: "8.4",
        file_name: "php_redis-6.3.0-8.4-nts-vs17-x64.zip",
        sha256: "6db881ed172703962002d7e02dacc8ddb3f789904c648fee3e6ceec1319679cd",
        size_bytes: 859841,
    },
    PeclBuild {
        extension: "redis",
        version: "6.3.0",
        series: "8.5",
        file_name: "php_redis-6.3.0-8.5-nts-vs17-x64.zip",
        sha256: "481d6d1af45060ab41af6abe250faa270276fc47a493badc2e178024cdf6e255",
        size_bytes: 861902,
    },
    PeclBuild {
        extension: "apcu",
        version: "5.1.28",
        series: "7.4",
        file_name: "php_apcu-5.1.28-7.4-nts-vc15-x64.zip",
        sha256: "68261223b11b5172a042d9596b033ef87c094eaec88c5ef470beb17b58348599",
        size_bytes: 178282,
    },
    PeclBuild {
        extension: "apcu",
        version: "5.1.28",
        series: "8.0",
        file_name: "php_apcu-5.1.28-8.0-nts-vs16-x64.zip",
        sha256: "3cfb6e7a6f40367c68018f6a79ae5f12705962e8de7566e672369aae506f0abd",
        size_bytes: 171164,
    },
    PeclBuild {
        extension: "apcu",
        version: "5.1.28",
        series: "8.1",
        file_name: "php_apcu-5.1.28-8.1-nts-vs16-x64.zip",
        sha256: "870290c0f9d2b0b7919761eb0e3998392c7b69c5e1f6b5d3a067db22fa8a5ddb",
        size_bytes: 170893,
    },
    PeclBuild {
        extension: "apcu",
        version: "5.1.28",
        series: "8.2",
        file_name: "php_apcu-5.1.28-8.2-nts-vs16-x64.zip",
        sha256: "f986389ec644894ac2c209420a2cd4eba04c340650e3461dfacecf93b846d35e",
        size_bytes: 172995,
    },
    PeclBuild {
        extension: "apcu",
        version: "5.1.28",
        series: "8.3",
        file_name: "php_apcu-5.1.28-8.3-nts-vs16-x64.zip",
        sha256: "1ff653f7a7375f3ebd04d33f5da611aad602c80728b00c1a52143bfec815fa17",
        size_bytes: 173713,
    },
    PeclBuild {
        extension: "apcu",
        version: "5.1.28",
        series: "8.4",
        file_name: "php_apcu-5.1.28-8.4-nts-vs17-x64.zip",
        sha256: "28f522ce9b65d8696dfcc999bf0ad9811d97d6ef9e26e35b117c3f8e9769e951",
        size_bytes: 233673,
    },
    PeclBuild {
        extension: "apcu",
        version: "5.1.28",
        series: "8.5",
        file_name: "php_apcu-5.1.28-8.5-nts-vs17-x64.zip",
        sha256: "8efdd54ba08c4af2075d207b2ba3aad52899214de261e4b1d5a41ba96689b622",
        size_bytes: 238068,
    },
    PeclBuild {
        extension: "imagick",
        version: "3.8.1",
        series: "7.4",
        file_name: "php_imagick-3.8.1-7.4-nts-vc15-x64.zip",
        sha256: "ea1e9c2ac2d85f984810a2d6d0b5317088b90af092c19073762e496a6b22ab2e",
        size_bytes: 27871990,
    },
    PeclBuild {
        extension: "imagick",
        version: "3.8.1",
        series: "8.0",
        file_name: "php_imagick-3.8.1-8.0-nts-vs16-x64.zip",
        sha256: "6d57c741e338eed606bd239e44d6ec144e54b8ff65ccf99dbb09d4b1b76b9de3",
        size_bytes: 27745676,
    },
    PeclBuild {
        extension: "imagick",
        version: "3.8.1",
        series: "8.1",
        file_name: "php_imagick-3.8.1-8.1-nts-vs16-x64.zip",
        sha256: "7297bd599f58b26ed209f9ffa373f29a2bdf6a88cacd46573ed673fb90071dba",
        size_bytes: 27747275,
    },
    PeclBuild {
        extension: "imagick",
        version: "3.8.1",
        series: "8.2",
        file_name: "php_imagick-3.8.1-8.2-nts-vs16-x64.zip",
        sha256: "c15582bfbe19abad8a7894965e82f51d6e5c167d1fa3c0876e5dc64573a4daa9",
        size_bytes: 27753631,
    },
    PeclBuild {
        extension: "imagick",
        version: "3.8.1",
        series: "8.3",
        file_name: "php_imagick-3.8.1-8.3-nts-vs16-x64.zip",
        sha256: "6954c4cd93fb2844616baab9c04a0dd83f3fde19289563f8b693f613b4cc825c",
        size_bytes: 27753322,
    },
    PeclBuild {
        extension: "imagick",
        version: "3.8.1",
        series: "8.4",
        file_name: "php_imagick-3.8.1-8.4-nts-vs17-x64.zip",
        sha256: "98bd9e5d7355aa8fbc348774613c0ee9844447a3ba5f2565a7aa08486aead541",
        size_bytes: 30753338,
    },
    PeclBuild {
        extension: "imagick",
        version: "3.8.1",
        series: "8.5",
        file_name: "php_imagick-3.8.1-8.5-nts-vs17-x64.zip",
        sha256: "67ab8675e59cbbbefd3462c91be662670592f5d02d862f5ee480d9e4707b1fc0",
        size_bytes: 30756391,
    },
];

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
    BUILDS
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
    downloader.download(&[build.url()], &partial, progress, cancel)?;
    let actual = sha256_file(&partial).map_err(io_error("read", &partial))?;
    if !actual.eq_ignore_ascii_case(build.sha256) {
        let _ = std::fs::remove_file(&partial);
        return Err(PeclError::Checksum {
            extension: build.extension.to_owned(),
            expected: build.sha256.to_owned(),
            actual,
        });
    }
    let result = unpack(&partial, build.extension, php_dir, task_id, cancel);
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
/// * `php_dir` - the PHP build folder.
/// * `task_id` - the task's id, which names the staging folder.
/// * `cancel` - set to `true` to stop.
///
/// Returns the path of the extension DLL.
fn unpack(
    zip_path: &Path,
    extension: &str,
    php_dir: &Path,
    task_id: u64,
    cancel: &AtomicBool,
) -> Result<PathBuf, PeclError> {
    let staging = staging_dir(php_dir, extension, task_id);
    let _ = std::fs::remove_dir_all(&staging);
    let result = unpack_files(zip_path, extension, &staging, cancel).and_then(|staged| {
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
/// * `staging` - the staging folder.
/// * `cancel` - set to `true` to stop.
///
/// Returns the path of every file written, relative to the staging folder.
fn unpack_files(
    zip_path: &Path,
    extension: &str,
    staging: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, PeclError> {
    let unpack_error = |error: zip::result::ZipError| PeclError::Unpack {
        extension: extension.to_owned(),
        message: error.to_string(),
    };
    let file = std::fs::File::open(zip_path).map_err(io_error("open", zip_path))?;
    let mut archive = zip::ZipArchive::new(file).map_err(unpack_error)?;
    let dll_name = format!("php_{extension}.dll");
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
        let relative = if lower == dll_name {
            found_dll = true;
            PathBuf::from("ext").join(&dll_name)
        } else if extension == "imagick" && is_imagemagick_file(&lower) {
            PathBuf::from("imagick").join(&name)
        } else {
            continue;
        };
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(io_error("read", zip_path))?;
        write_file(&staging.join(&relative), &bytes)?;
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

/// Writes a file, making its folder.
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), PeclError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io_error("create", parent))?;
    }
    std::fs::write(path, bytes).map_err(io_error("write", path))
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

    #[test]
    fn every_extension_has_a_build_for_each_series() {
        for (extension, _) in EXTENSIONS {
            for series in ["7.4", "8.0", "8.1", "8.2", "8.3", "8.4", "8.5"] {
                let build = build_for(extension, &format!("{series}.3")).unwrap();
                assert_eq!(build.sha256.len(), 64);
                assert!(build.file_name.contains(&format!("-{series}-nts-")));
                assert!(build.url().starts_with("https://downloads.php.net/"));
            }
        }
        assert!(build_for("redis", "7.3.33").is_none());
        assert!(build_for("xdebug", "8.4.15").is_none());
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
        let dll = unpack(&zip_path, "imagick", &php_dir, 1, &cancel).unwrap();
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
        let staged = unpack_files(&zip_path, "imagick", &staging, &cancel).unwrap();
        assert_eq!(staged.len(), 2);
        assert!(staging.join("ext").join("php_imagick.dll").is_file());
        assert!(!extension_dll(&php_dir, "imagick").exists());
        assert!(!imagick_dir(&php_dir).exists());
        assert!(crate::services::php_cgi::switchable_extensions(&php_dir).is_empty());
        // The full unpack moves the files in and drops its staging folder.
        let dll = unpack(&zip_path, "imagick", &php_dir, 8, &cancel).unwrap();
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
        let error = unpack(&zip_path, "imagick", &php_dir, 1, &cancel).unwrap_err();
        assert!(matches!(error, PeclError::NoDll { .. }), "{error}");
        assert!(!imagick_dir(&php_dir).exists());
        assert!(!extension_dll(&php_dir, "imagick").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
