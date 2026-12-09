//! Downloading an update and getting its files ready (roadmap 27.3): the release zip is
//! downloaded over HTTPS, its size and SHA-256 are checked against the release manifest, and
//! only then are `pendevo.exe` and `pendevo-cli.exe` taken out of it into
//! `<data>\\update\\<version>`. Nothing next to the running PenDevo changes here; that is
//! [`crate::update::restart::swap`], after everything has stopped.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::catalog::download::{DownloadError, Downloader};
use crate::update::check::AvailableUpdate;
use crate::update::manifest::{ManifestError, verify_download};

/// The app's file name.
pub const APP_FILE: &str = "pendevo.exe";

/// The files an update replaces, in the order they are replaced: the app, then the
/// `pendevo` command. The rest of the zip (the font licence) is left out.
pub const APP_FILES: [&str; 2] = [APP_FILE, crate::pendevo_command::CLI_FILE];

/// The folder in the data folder that holds the downloaded zip, the files taken out of it
/// and the files that keep track of an update across the restart.
const UPDATE_FOLDER: &str = "update";

/// The name of the file that shows PenDevo may write its own folder.
const PROBE_FILE: &str = ".pendevo-update-probe";

/// Why an update could not be got ready. Nothing was changed in any of these cases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    /// The user clicked Cancel during the download.
    Cancelled,
    /// The download failed; the reason, with what to do.
    Download(String),
    /// The download does not match the release manifest; it was deleted.
    Mismatch {
        /// The SHA-256 (or size) the manifest gives.
        expected: String,
        /// The SHA-256 (or size) of the download.
        found: String,
    },
    /// PenDevo cannot put the new files in place, or the zip lacks one of them.
    CannotInstall(String),
}

/// Returns `<data>\\update`.
///
/// * `data` - PenDevo's data folder.
pub fn update_folder(data: &Path) -> PathBuf {
    data.join(UPDATE_FOLDER)
}

/// Returns the folder the new files of a version are taken out into:
/// `<data>\\update\\<version>`.
///
/// * `data` - PenDevo's data folder.
/// * `version` - the version being installed.
pub fn staging_folder(data: &Path, version: &str) -> PathBuf {
    update_folder(data).join(version)
}

/// Checks that PenDevo can replace its own files: it runs as `pendevo.exe` and may write its
/// folder (not a folder under Program Files, for example). Nothing is left behind.
///
/// * `app` - the running app's exe.
///
/// Returns `Ok(())`, or why the files cannot be replaced, with what to do instead.
pub fn check_replaceable(app: &Path) -> Result<(), String> {
    let named_right = app
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(APP_FILE));
    let Some(folder) = app.parent().filter(|_| named_right) else {
        return Err(format!(
            "PenDevo runs as {}, not as {APP_FILE}, so it cannot replace its own files. Download the new version from the release page and replace the files by hand.",
            app.display()
        ));
    };
    let probe = folder.join(PROBE_FILE);
    let written = File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe);
    match written {
        Ok(file) => {
            drop(file);
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(error) => Err(cannot_write(folder, &error)),
    }
}

/// Returns the message for a PenDevo folder that cannot be written.
///
/// * `folder` - PenDevo's folder.
/// * `error` - what Windows said.
pub fn cannot_write(folder: &Path, error: &std::io::Error) -> String {
    format!(
        "PenDevo cannot write to its own folder, {} ({error}). Move the PenDevo folder to a place you can write to (for example D:\\PenDevo), or download the new version from the release page and replace the files by hand.",
        folder.display()
    )
}

/// Downloads a release zip, checks it against its manifest and takes the new files out of
/// it. The zip is deleted afterwards in every case.
///
/// * `downloader` - the downloader, with the HTTP proxy of the settings.
/// * `update` - the release, with its manifest.
/// * `data` - PenDevo's data folder.
/// * `progress` - called with the bytes downloaded and the total.
/// * `cancel` - set by Cancel; the partial download is deleted.
/// * `checking` - called once the download is complete and the check starts.
///
/// Returns the folder that holds the new `pendevo.exe` and `pendevo-cli.exe`, or why not.
pub fn download_and_stage(
    downloader: &Downloader,
    update: &AvailableUpdate,
    data: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
    cancel: &AtomicBool,
    checking: &mut dyn FnMut(),
) -> Result<PathBuf, PrepareError> {
    let folder = update_folder(data);
    std::fs::create_dir_all(&folder).map_err(|error| {
        PrepareError::Download(format!("Cannot create {}: {error}", folder.display()))
    })?;
    let zip = folder.join(&update.manifest.file);
    // The manifest gives the exact size (docs/update-contract.md, rule 3).
    let downloaded = downloader.download_at_most(
        std::slice::from_ref(&update.zip_url),
        &zip,
        update.manifest.size,
        progress,
        cancel,
    );
    match downloaded {
        Ok(()) => {}
        Err(DownloadError::Cancelled) => return Err(PrepareError::Cancelled),
        Err(error) => return Err(PrepareError::Download(error.to_string())),
    }
    checking();
    let result = check_and_take_out(&zip, update, data);
    let _ = std::fs::remove_file(&zip);
    result
}

/// Checks the downloaded zip against the manifest, then takes the new files out of it.
///
/// * `zip` - the downloaded zip.
/// * `update` - the release, with its manifest.
/// * `data` - PenDevo's data folder.
///
/// Returns the folder with the new files, or why not.
fn check_and_take_out(
    zip: &Path,
    update: &AvailableUpdate,
    data: &Path,
) -> Result<PathBuf, PrepareError> {
    match verify_download(zip, &update.manifest) {
        Ok(()) => {}
        Err(ManifestError::SizeMismatch { expected, found }) => {
            return Err(PrepareError::Mismatch {
                expected: format!("{expected} bytes"),
                found: format!("{found} bytes"),
            });
        }
        Err(ManifestError::Sha256Mismatch { expected, found }) => {
            return Err(PrepareError::Mismatch { expected, found });
        }
        Err(error) => return Err(PrepareError::Download(error.to_string())),
    }
    let staging = staging_folder(data, &update.version);
    take_out_app_files(zip, &staging)?;
    Ok(staging)
}

/// Takes `pendevo.exe` and `pendevo-cli.exe` out of the top of a release zip into a
/// folder, which is emptied first.
///
/// * `zip` - the release zip, already checked.
/// * `staging` - where the files go.
///
/// Returns `Ok(())`, or why the files could not be taken out. The two files may add up to no
/// more than the unpack limit archives have ([`unpacked_limit`] of the zip's size).
///
/// [`unpacked_limit`]: crate::catalog::install::unpacked_limit
pub fn take_out_app_files(zip: &Path, staging: &Path) -> Result<(), PrepareError> {
    let limit = crate::catalog::install::archive_limit(zip);
    take_out_app_files_within(zip, staging, limit)
}

/// The body of [`take_out_app_files`], with the limit given.
///
/// * `limit` - the most bytes the two files may add up to.
///
/// The other arguments and the result are those of [`take_out_app_files`].
fn take_out_app_files_within(zip: &Path, staging: &Path, limit: u64) -> Result<(), PrepareError> {
    let too_large = || {
        PrepareError::CannotInstall(format!(
            "The release zip {} unpacks to more than {}, far more than PenDevo needs, so it was not installed.",
            zip.display(),
            crate::catalog::download::size_text(limit)
        ))
    };
    let mut left = limit;
    let unreadable = |error: &dyn std::fmt::Display| {
        PrepareError::CannotInstall(format!(
            "The release zip {} cannot be read: {error}",
            zip.display()
        ))
    };
    let file = File::open(zip).map_err(|error| unreadable(&error))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| unreadable(&error))?;
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).map_err(|error| {
        PrepareError::CannotInstall(format!("Cannot create {}: {error}", staging.display()))
    })?;
    for name in APP_FILES {
        let mut entry = archive.by_name(name).map_err(|_| {
            PrepareError::CannotInstall(format!(
                "The release zip has no {name}, so it cannot be installed."
            ))
        })?;
        // A zip that declares too much stops before the file is written; the copy is counted
        // too, in case the declared size lies.
        if entry.size() > left {
            let _ = std::fs::remove_dir_all(staging);
            return Err(too_large());
        }
        let target = staging.join(name);
        let mut output = File::create(&target).map_err(|error| {
            PrepareError::CannotInstall(format!("Cannot write {}: {error}", target.display()))
        })?;
        let copied = crate::catalog::install::copy_within(&mut entry, &mut output, left).map_err(
            |error| {
                PrepareError::CannotInstall(format!("Cannot write {}: {error}", target.display()))
            },
        )?;
        let Some(copied) = copied else {
            drop(output);
            let _ = std::fs::remove_dir_all(staging);
            return Err(too_large());
        };
        left -= copied;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::manifest::ReleaseManifest;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    /// A fresh folder for one test.
    ///
    /// * `name` - part of the folder name.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "pendevo-update-install-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Writes a zip with the given files at its top.
    ///
    /// * `path` - the zip.
    /// * `files` - each file's name and content.
    fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, content) in files {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }

    /// Serves one file over plain HTTP to every request, and counts the requests.
    ///
    /// * `body` - the file.
    ///
    /// Returns the port and the request count.
    fn serve(body: Vec<u8>) -> (u16, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut reader = BufReader::new(&stream);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (port, count)
    }

    /// The release of a zip served at a port.
    ///
    /// * `port` - the server's port.
    /// * `zip` - the zip's bytes, for the manifest's size and SHA-256.
    fn release(port: u16, zip: &[u8]) -> AvailableUpdate {
        use sha2::Digest;
        let sha256: String = sha2::Sha256::digest(zip)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        AvailableUpdate {
            version: "9.9.9".to_owned(),
            notes: String::new(),
            published: String::new(),
            page: String::new(),
            zip_url: format!("http://127.0.0.1:{port}/pendevo-9.9.9-windows-x64.zip"),
            manifest: ReleaseManifest {
                version: "9.9.9".to_owned(),
                file: "pendevo-9.9.9-windows-x64.zip".to_owned(),
                size: zip.len() as u64,
                sha256,
            },
        }
    }

    #[test]
    fn a_checked_download_gives_the_two_new_files_and_the_zip_is_deleted() {
        let root = folder("stage");
        let zip_path = root.join("built.zip");
        write_zip(
            &zip_path,
            &[
                ("pendevo.exe", b"new app"),
                ("pendevo-cli.exe", b"new cli"),
                ("OFL.txt", b"licence"),
            ],
        );
        let bytes = std::fs::read(&zip_path).unwrap();
        let (port, _) = serve(bytes.clone());
        let update = release(port, &bytes);
        let data = root.join("data");
        let mut seen = Vec::new();
        let mut checked = false;
        let staging = download_and_stage(
            &Downloader::allowing_http(),
            &update,
            &data,
            &mut |done, _| seen.push(done),
            &AtomicBool::new(false),
            &mut || checked = true,
        )
        .unwrap();
        assert!(checked);
        assert_eq!(seen.last().copied(), Some(bytes.len() as u64));
        assert_eq!(staging, staging_folder(&data, "9.9.9"));
        assert_eq!(
            std::fs::read(staging.join("pendevo.exe")).unwrap(),
            b"new app"
        );
        assert_eq!(
            std::fs::read(staging.join("pendevo-cli.exe")).unwrap(),
            b"new cli"
        );
        assert!(!staging.join("OFL.txt").exists());
        assert!(!update_folder(&data).join(&update.manifest.file).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_download_that_does_not_match_the_manifest_changes_nothing() {
        let root = folder("mismatch");
        let zip_path = root.join("built.zip");
        write_zip(
            &zip_path,
            &[("pendevo.exe", b"a"), ("pendevo-cli.exe", b"b")],
        );
        let bytes = std::fs::read(&zip_path).unwrap();
        let (port, _) = serve(bytes.clone());
        let mut update = release(port, &bytes);
        update.manifest.sha256 = "0".repeat(64);
        let data = root.join("data");
        let error = download_and_stage(
            &Downloader::allowing_http(),
            &update,
            &data,
            &mut |_, _| {},
            &AtomicBool::new(false),
            &mut || {},
        )
        .unwrap_err();
        match error {
            PrepareError::Mismatch { expected, found } => {
                assert_eq!(expected, "0".repeat(64));
                assert_eq!(found.len(), 64);
            }
            other => panic!("{other:?}"),
        }
        assert!(!staging_folder(&data, "9.9.9").exists());
        assert!(!update_folder(&data).join(&update.manifest.file).exists());

        // A size that differs is told in bytes.
        update.manifest.size += 1;
        let error = download_and_stage(
            &Downloader::allowing_http(),
            &update,
            &data,
            &mut |_, _| {},
            &AtomicBool::new(false),
            &mut || {},
        )
        .unwrap_err();
        assert!(
            matches!(error, PrepareError::Mismatch { ref expected, .. } if expected.ends_with(" bytes")),
            "{error:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cancelled_or_failed_download_is_told_apart() {
        let root = folder("cancel");
        let (port, _) = serve(b"zip".to_vec());
        let update = release(port, b"zip");
        let cancelled = download_and_stage(
            &Downloader::allowing_http(),
            &update,
            &root,
            &mut |_, _| {},
            &AtomicBool::new(true),
            &mut || {},
        );
        assert_eq!(cancelled.unwrap_err(), PrepareError::Cancelled);
        let mut nowhere = update;
        nowhere.zip_url = "https://github.com/pencodio/pendevo/releases/download/x.zip".to_owned();
        let failed = download_and_stage(
            &Downloader::with_proxy("http://bad proxy:80"),
            &nowhere,
            &root,
            &mut |_, _| {},
            &AtomicBool::new(false),
            &mut || {},
        );
        assert!(
            matches!(failed, Err(PrepareError::Download(_))),
            "{failed:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_zip_whose_files_unpack_to_more_than_its_limit_is_refused() {
        let root = folder("too-large");
        let zip_path = root.join("built.zip");
        let big = vec![b'x'; 2000];
        let small = vec![b'y'; 600];
        write_zip(
            &zip_path,
            &[("pendevo.exe", &big[..]), ("pendevo-cli.exe", &small[..])],
        );
        let staging = root.join("staging");
        // One file over the limit.
        let error = take_out_app_files_within(&zip_path, &staging, 1000).unwrap_err();
        match error {
            PrepareError::CannotInstall(message) => {
                assert!(message.contains("unpacks to more than"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        // The two files together over the limit.
        let error = take_out_app_files_within(&zip_path, &staging, 2500).unwrap_err();
        assert!(
            matches!(&error, PrepareError::CannotInstall(message) if message.contains("unpacks to more than")),
            "{error:?}"
        );
        assert!(!staging.join("pendevo.exe").exists());
        // Within the limit both files come out.
        take_out_app_files_within(&zip_path, &staging, 2600).unwrap();
        assert_eq!(std::fs::read(staging.join("pendevo.exe")).unwrap(), big);
        assert_eq!(
            std::fs::read(staging.join("pendevo-cli.exe")).unwrap(),
            small
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_zip_without_the_command_cannot_be_installed() {
        let root = folder("missing");
        let zip_path = root.join("built.zip");
        write_zip(&zip_path, &[("pendevo.exe", b"a")]);
        let error = take_out_app_files(&zip_path, &root.join("staging")).unwrap_err();
        match error {
            PrepareError::CannotInstall(message) => {
                assert!(message.contains("pendevo-cli.exe"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_pendevo_exe_in_a_writable_folder_can_be_replaced() {
        let root = folder("writable");
        assert_eq!(check_replaceable(&root.join("pendevo.exe")), Ok(()));
        assert!(!root.join(PROBE_FILE).exists());
        let renamed = check_replaceable(&root.join("my-pendevo.exe")).unwrap_err();
        assert!(renamed.contains("not as pendevo.exe"), "{renamed}");
        let missing =
            check_replaceable(&root.join("no such folder").join("pendevo.exe")).unwrap_err();
        assert!(
            missing.contains("cannot write to its own folder"),
            "{missing}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
