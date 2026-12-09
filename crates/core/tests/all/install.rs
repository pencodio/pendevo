//! Installer tests with zip files made on the spot (spec: "Downloads look like what they are").
//! The network test at the end is ignored by default; run it with `--ignored`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use pendevo_core::builds::manifest::read_manifest;
use pendevo_core::builds::{Build, Source};
use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::{
    InstallError, Step, component_dir, find_installed, install, install_folder_name,
    install_from_file, installed_versions, is_installed, remove,
};
use pendevo_core::catalog::verify::sha256_file;
use pendevo_core::catalog::{ArchiveKind, Catalog, ComponentKind, Release};
use zip::write::SimpleFileOptions;

/// A fresh, empty folder for one test.
fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("install-{name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Writes a zip with the given entries. A name ending in '/' is a folder.
fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in entries {
        if name.ends_with('/') {
            zip.add_directory(name.trim_end_matches('/'), options)
                .unwrap();
        } else {
            zip.start_file(*name, options).unwrap();
            zip.write_all(content).unwrap();
        }
    }
    zip.finish().unwrap();
}

fn release(kind: ComponentKind, version: &str, archive: &Path) -> Release {
    Release {
        kind,
        version: version.to_owned(),
        build: "test".to_owned(),
        urls: vec!["https://example.org/download.zip".to_owned()],
        sha256: Some(sha256_file(archive).unwrap()),
        sha256_source: None,
        sha1: None,
        archived: false,
        arch: Default::default(),
        size: None,
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts: false,
        end_of_life_mark: false,
        support_until: None,
        note: None,
    }
}

fn run(archive: &Path, release: &Release, bin: &Path) -> Result<Build, InstallError> {
    let cancel = AtomicBool::new(false);
    let mut steps = Vec::new();
    let result = install_from_file(archive, release, bin, &mut |step| steps.push(step), &cancel);
    if result.is_ok() {
        assert_eq!(steps.first(), Some(&Step::Verifying));
        assert_eq!(steps.last(), Some(&Step::Checking));
    }
    result
}

/// Nothing may be left in the component folder after a failed install, not even the
/// `.tmp-` staging folder.
fn assert_nothing_left(bin: &Path, kind: ComponentKind, version: &str) {
    assert!(!is_installed(bin, kind, version));
    let folder = bin.join(kind.folder_name());
    if folder.exists() {
        let left: Vec<PathBuf> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert!(left.is_empty(), "left behind: {left:?}");
    }
}

#[test]
fn a_single_top_folder_is_unwrapped() {
    let folder = temp_dir("unwrap");
    let archive = folder.join("composer.zip");
    make_zip(
        &archive,
        &[
            ("composer-2.0/", b""),
            ("composer-2.0/composer.phar", b"phar"),
            ("composer-2.0/docs/readme.txt", b"hello"),
        ],
    );
    let bin = folder.join("bin");
    let build = run(
        &archive,
        &release(ComponentKind::Composer, "2.0", &archive),
        &bin,
    )
    .unwrap();
    let installed = build.folder.clone();
    assert_eq!(installed, bin.join("composer").join("download-2.0"));
    assert_eq!(build.manifest.source, Source::Install);
    assert_eq!(read_manifest(&installed), Some(build.manifest.clone()));
    assert!(is_installed(
        &bin,
        ComponentKind::Composer,
        &build.manifest.id
    ));
    assert_eq!(
        std::fs::read(installed.join("composer.phar")).unwrap(),
        b"phar"
    );
    assert!(installed.join("docs").join("readme.txt").is_file());
    assert!(is_installed(&bin, ComponentKind::Composer, "2.0"));
    assert_eq!(
        installed_versions(&bin, ComponentKind::Composer),
        vec!["2.0"]
    );
}

#[test]
fn files_at_the_top_are_kept_in_place() {
    let folder = temp_dir("flat");
    let archive = folder.join("flat.zip");
    make_zip(
        &archive,
        &[("composer.phar", b"phar"), ("LICENSE", b"text")],
    );
    let bin = folder.join("bin");
    let installed = run(
        &archive,
        &release(ComponentKind::Composer, "2.1", &archive),
        &bin,
    )
    .unwrap()
    .folder;
    assert!(installed.join("composer.phar").is_file());
    assert!(installed.join("LICENSE").is_file());
}

#[test]
fn an_explicit_root_skips_files_beside_it() {
    let folder = temp_dir("root");
    let archive = folder.join("apache-like.zip");
    make_zip(
        &archive,
        &[
            ("ReadMe.txt", b"read me"),
            ("Apache24/composer.phar", b"phar"),
            ("Apache24/conf/a.conf", b"conf"),
        ],
    );
    let mut entry = release(ComponentKind::Composer, "2.2", &archive);
    entry.root = Some("Apache24".to_owned());
    let bin = folder.join("bin");
    let installed = run(&archive, &entry, &bin).unwrap().folder;
    assert!(installed.join("conf").join("a.conf").is_file());
    assert!(!installed.join("ReadMe.txt").exists());
}

#[test]
fn skipped_folders_are_left_out() {
    let folder = temp_dir("skip");
    let archive = folder.join("pgsql-like.zip");
    make_zip(
        &archive,
        &[
            ("pgsql/composer.phar", b"phar"),
            ("pgsql/bin/tool.exe", b"tool"),
            ("pgsql/pgAdmin 4/runtime/big.dll", b"big"),
            ("pgsql/doc/index.html", b"doc"),
            ("pgsql/docs-kept/readme.txt", b"kept"),
        ],
    );
    let mut entry = release(ComponentKind::Composer, "2.3", &archive);
    entry.root = Some("pgsql".to_owned());
    entry.skip = vec!["pgadmin 4".to_owned(), "doc".to_owned()];
    let bin = folder.join("bin");
    let installed = run(&archive, &entry, &bin).unwrap().folder;
    assert!(installed.join("bin").join("tool.exe").is_file());
    assert!(installed.join("docs-kept").join("readme.txt").is_file());
    assert!(!installed.join("pgAdmin 4").exists());
    assert!(!installed.join("doc").exists());
}

/// The MongoDB zip: debug symbols, one program and two installers inside `bin` are left out,
/// the server and the licences stay.
#[test]
fn skipped_files_and_file_types_are_left_out() {
    let folder = temp_dir("skip-files");
    let archive = folder.join("mongodb-like.zip");
    make_zip(
        &archive,
        &[
            ("mongodb-win32-x86_64-windows-8.0.38/", b""),
            (
                "mongodb-win32-x86_64-windows-8.0.38/LICENSE-Community.txt",
                b"licence",
            ),
            ("mongodb-win32-x86_64-windows-8.0.38/bin/", b""),
            ("mongodb-win32-x86_64-windows-8.0.38/composer.phar", b"phar"),
            (
                "mongodb-win32-x86_64-windows-8.0.38/bin/mongod.exe",
                b"server",
            ),
            (
                "mongodb-win32-x86_64-windows-8.0.38/bin/MONGOD.PDB",
                b"symbols",
            ),
            (
                "mongodb-win32-x86_64-windows-8.0.38/bin/mongos.exe",
                b"router",
            ),
            (
                "mongodb-win32-x86_64-windows-8.0.38/bin/mongos.pdb",
                b"symbols",
            ),
            (
                "mongodb-win32-x86_64-windows-8.0.38/bin/sub/kept.pdb",
                b"deeper",
            ),
            (
                "mongodb-win32-x86_64-windows-8.0.38/bin/Install-Compass.ps1",
                b"script",
            ),
            ("mongodb-win32-x86_64-windows-8.0.38/top.pdb", b"top"),
        ],
    );
    let mut entry = release(ComponentKind::Composer, "2.4", &archive);
    entry.skip = vec![
        "bin/*.pdb".to_owned(),
        "bin/mongos.exe".to_owned(),
        "bin/install-compass.ps1".to_owned(),
    ];
    entry.file_name = None;
    let bin = folder.join("bin");
    let installed = run(&archive, &entry, &bin).unwrap().folder;
    assert!(installed.join("LICENSE-Community.txt").is_file());
    assert!(installed.join("composer.phar").is_file());
    assert!(installed.join("bin").join("mongod.exe").is_file());
    assert!(installed.join("bin").join("sub").join("kept.pdb").is_file());
    assert!(installed.join("top.pdb").is_file());
    for left_out in [
        "MONGOD.PDB",
        "mongos.exe",
        "mongos.pdb",
        "Install-Compass.ps1",
    ] {
        assert!(!installed.join("bin").join(left_out).exists(), "{left_out}");
    }
}

#[test]
fn a_path_leaving_the_folder_is_refused() {
    let folder = temp_dir("slip");
    let archive = folder.join("evil.zip");
    make_zip(
        &archive,
        &[("composer.phar", b"phar"), ("../../evil.txt", b"x")],
    );
    let bin = folder.join("bin");
    let error = run(
        &archive,
        &release(ComponentKind::Composer, "6.6", &archive),
        &bin,
    )
    .unwrap_err();
    assert!(matches!(error, InstallError::UnsafeEntry { .. }), "{error}");
    assert!(error.to_string().contains("evil.txt"));
    assert!(!folder.join("evil.txt").exists());
    assert!(!bin.join("evil.txt").exists());
    assert_nothing_left(&bin, ComponentKind::Composer, "6.6");
}

#[test]
fn a_wrong_checksum_installs_nothing() {
    let folder = temp_dir("checksum");
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar")]);
    let mut entry = release(ComponentKind::Composer, "2.3", &archive);
    entry.sha256 = Some("0".repeat(64));
    let bin = folder.join("bin");
    let error = run(&archive, &entry, &bin).unwrap_err();
    assert!(
        matches!(error, InstallError::ChecksumMismatch { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("composer.zip"));
    assert_nothing_left(&bin, ComponentKind::Composer, "2.3");
}

#[test]
fn a_missing_required_file_fails_the_check() {
    let folder = temp_dir("missing-file");
    let archive = folder.join("php.zip");
    make_zip(&archive, &[("php.exe", b"not really php")]);
    let bin = folder.join("bin");
    let error = run(
        &archive,
        &release(ComponentKind::Php, "8.4.0", &archive),
        &bin,
    )
    .unwrap_err();
    match &error {
        InstallError::CheckFailed { program, .. } => assert!(program.ends_with("php-cgi.exe")),
        other => panic!("expected CheckFailed, got {other}"),
    }
    assert_nothing_left(&bin, ComponentKind::Php, "8.4.0");
}

#[test]
fn a_program_that_fails_its_version_check_is_not_installed() {
    let folder = temp_dir("bad-program");
    // where.exe stands in for node.exe: it runs, but rejects --version with a non-zero exit.
    let system_root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let where_exe = std::fs::read(system_root.join("System32").join("where.exe")).unwrap();
    let archive = folder.join("node.zip");
    make_zip(
        &archive,
        &[
            ("node-v1/node.exe", &where_exe),
            ("node-v1/npm.cmd", b"@echo off"),
        ],
    );
    let bin = folder.join("bin");
    let error = run(
        &archive,
        &release(ComponentKind::Node, "1.0.0", &archive),
        &bin,
    )
    .unwrap_err();
    match &error {
        InstallError::CheckFailed { program, message } => {
            assert!(program.ends_with("node.exe"));
            assert!(message.contains("exited with code"), "{message}");
        }
        other => panic!("expected CheckFailed, got {other}"),
    }
    assert_nothing_left(&bin, ComponentKind::Node, "1.0.0");
}

#[test]
fn a_single_file_download_is_copied() {
    let folder = temp_dir("single-file");
    let archive = folder.join("download.bin");
    std::fs::write(&archive, b"-----BEGIN CERTIFICATE-----").unwrap();
    let mut entry = release(ComponentKind::CaBundle, "2026-11-05", &archive);
    entry.archive = ArchiveKind::File;
    entry.file_name = Some("cacert.pem".to_owned());
    let bin = folder.join("bin");
    let installed = run(&archive, &entry, &bin).unwrap().folder;
    assert!(installed.join("cacert.pem").is_file());
    assert!(
        installed.ends_with("cacert-2026-11-05"),
        "{}",
        installed.display()
    );
}

#[test]
fn install_twice_is_refused_and_remove_works() {
    let folder = temp_dir("twice");
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar")]);
    let entry = release(ComponentKind::Composer, "2.4", &archive);
    let bin = folder.join("bin");
    run(&archive, &entry, &bin).unwrap();
    let error = run(&archive, &entry, &bin).unwrap_err();
    assert!(
        matches!(error, InstallError::AlreadyInstalled { .. }),
        "{error}"
    );

    let id = find_installed(&bin, &entry).unwrap().manifest.id;
    remove(&bin, ComponentKind::Composer, &id).unwrap();
    assert_nothing_left(&bin, ComponentKind::Composer, "2.4");
    let error = remove(&bin, ComponentKind::Composer, &id).unwrap_err();
    assert!(matches!(error, InstallError::NotInstalled { .. }));
}

#[test]
fn a_users_folder_with_the_same_name_is_kept() {
    let folder = temp_dir("same-name");
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar")]);
    let bin = folder.join("bin");
    let entry = release(ComponentKind::Composer, "2.5", &archive);
    let users = bin.join("composer").join(install_folder_name(&entry));
    std::fs::create_dir_all(&users).unwrap();
    std::fs::write(users.join("mine.txt"), b"x").unwrap();
    let build = run(&archive, &entry, &bin).unwrap();
    assert!(
        users.join("mine.txt").exists(),
        "the user's folder is never touched"
    );
    assert_eq!(build.folder, bin.join("composer").join("download-2.5-2"));
    assert!(is_installed(&bin, ComponentKind::Composer, "2.5"));
    assert_eq!(
        component_dir(&bin, ComponentKind::Composer, &build.manifest.id),
        build.folder
    );
}

#[test]
fn a_leftover_staging_folder_is_replaced() {
    let folder = temp_dir("unfinished");
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar")]);
    let bin = folder.join("bin");
    let entry = release(ComponentKind::Composer, "2.7", &archive);
    let leftover = bin
        .join("composer")
        .join(format!(".tmp-{}", install_folder_name(&entry)));
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("half.txt"), b"x").unwrap();
    run(&archive, &entry, &bin).unwrap();
    assert!(!leftover.exists());
    assert!(is_installed(&bin, ComponentKind::Composer, "2.7"));
}

#[test]
fn folder_names_follow_the_download() {
    let folder = temp_dir("names");
    let archive_path = folder.join("any.zip");
    std::fs::write(&archive_path, b"x").unwrap();
    let archive = archive_path.as_path();
    let mut php = release(ComponentKind::Php, "8.4.15", archive);
    php.urls = vec![
        "https://downloads.php.net/~windows/releases/php-8.4.15-nts-Win32-vs17-x64.zip".to_owned(),
    ];
    assert_eq!(install_folder_name(&php), "php-8.4.15-nts-Win32-vs17-x64");
    let mut apache = release(ComponentKind::Apache, "2.4.65", archive);
    apache.urls = vec![
        "https://www.apachelounge.com/download/VS17/binaries/httpd-2.4.65-250724-Win64-VS17.zip"
            .to_owned(),
    ];
    assert_eq!(
        install_folder_name(&apache),
        "httpd-2.4.65-250724-Win64-VS17"
    );
    let mut redis = release(ComponentKind::Redis, "8.2.3", archive);
    redis.urls = vec![
        "https://github.com/example/redis/releases/download/8.2.3/Redis-Windows-x64.zip".to_owned(),
    ];
    assert_eq!(install_folder_name(&redis), "Redis-Windows-x64-8.2.3");
}

#[test]
fn a_sha1_checksum_is_checked_when_there_is_no_sha256() {
    let folder = temp_dir("sha1");
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar")]);
    let bin = folder.join("bin");
    let mut entry = release(ComponentKind::Composer, "2.8", &archive);
    entry.sha256 = None;
    entry.sha1 = Some("0".repeat(40));
    let error = run(&archive, &entry, &bin).unwrap_err();
    assert!(
        matches!(
            error,
            InstallError::ChecksumMismatch {
                algorithm: "SHA-1",
                ..
            }
        ),
        "{error}"
    );
    entry.sha1 = Some(pendevo_core::platform::windows::sha1_file(&archive).unwrap());
    let build = run(&archive, &entry, &bin).unwrap();
    assert!(build.manifest.checksum.unwrap().starts_with("sha1:"));
}

#[test]
fn a_cancelled_install_leaves_nothing() {
    let folder = temp_dir("cancel");
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar"), ("more.txt", b"x")]);
    let bin = folder.join("bin");
    let cancel = AtomicBool::new(true);
    let entry = release(ComponentKind::Composer, "2.6", &archive);
    let error = install_from_file(&archive, &entry, &bin, &mut |_| {}, &cancel).unwrap_err();
    assert!(matches!(error, InstallError::Cancelled));
    assert_nothing_left(&bin, ComponentKind::Composer, "2.6");
}

/// Installs a Composer zip and presses Cancel when the given step starts.
fn cancel_at(name: &str, wanted: fn(&Step) -> bool) {
    let folder = temp_dir(name);
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar"), ("more.txt", b"x")]);
    let bin = folder.join("bin");
    let cancel = AtomicBool::new(false);
    let entry = release(ComponentKind::Composer, "2.6", &archive);
    let mut press_cancel = |step: Step| {
        if wanted(&step) {
            cancel.store(true, Ordering::SeqCst);
        }
    };
    let error = install_from_file(&archive, &entry, &bin, &mut press_cancel, &cancel).unwrap_err();
    assert!(matches!(error, InstallError::Cancelled), "{error}");
    assert_nothing_left(&bin, ComponentKind::Composer, "2.6");
}

/// Whether a step is the checksum check.
fn is_verifying(step: &Step) -> bool {
    *step == Step::Verifying
}

/// Whether a step is the unzip.
fn is_unpacking(step: &Step) -> bool {
    matches!(step, Step::Unpacking { .. })
}

/// Whether a step is the run check.
fn is_checking(step: &Step) -> bool {
    *step == Step::Checking
}

#[test]
fn a_cancel_during_the_checksum_leaves_nothing() {
    cancel_at("cancel-verify", is_verifying);
}

#[test]
fn a_cancel_during_the_unzip_leaves_nothing() {
    cancel_at("cancel-unzip", is_unpacking);
}

#[test]
fn a_cancel_during_the_run_check_leaves_nothing() {
    cancel_at("cancel-check", is_checking);
}

/// A Cancel while the server accepts the connection but never answers stops the install
/// within a second and leaves nothing in `bin` or the downloads folder.
#[test]
fn a_cancel_while_the_server_never_answers_leaves_nothing() {
    let folder = temp_dir("cancel-silent");
    let bin = folder.join("bin");
    let downloads = folder.join("downloads");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            held.push(stream);
        }
    });
    let archive = folder.join("unused.zip");
    make_zip(&archive, &[("nginx.exe", b"MZ")]);
    let mut release = release(ComponentKind::Nginx, "1.31.10", &archive);
    release.urls = vec![format!("https://127.0.0.1:{port}/nginx-1.31.10.zip")];
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let pressed = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        flag.store(true, Ordering::SeqCst);
        std::time::Instant::now()
    });
    let error = install(
        &Downloader::new(),
        &release,
        &bin,
        &downloads,
        &mut |_| {},
        &cancel,
    )
    .unwrap_err();
    let waited = pressed.join().unwrap().elapsed();
    assert!(
        matches!(
            error,
            InstallError::Download(pendevo_core::catalog::download::DownloadError::Cancelled)
        ),
        "{error}"
    );
    assert!(waited.as_millis() < 1000, "Cancel took {waited:?}");
    assert_nothing_left(&bin, ComponentKind::Nginx, "1.31.10");
    assert_eq!(std::fs::read_dir(&downloads).unwrap().count(), 0);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Milestone 3 "done when": PHP, Apache and MySQL install into bin\ on Windows. Downloads
/// about 330 MB from the official sources.
#[test]
#[ignore = "downloads about 330 MB; run with --ignored"]
fn php_apache_and_mysql_install_from_the_official_sources() {
    let folder = temp_dir("network");
    let bin = folder.join("data").join("bin");
    let downloads = folder.join("data").join("downloads");
    let catalog = Catalog::built_in().unwrap();
    let downloader = Downloader::new();
    let cancel = AtomicBool::new(false);
    let wanted = [
        catalog
            .releases(ComponentKind::Php)
            .into_iter()
            .find(|release| release.version.starts_with("8.4."))
            .unwrap(),
        catalog.releases(ComponentKind::Apache)[0],
        catalog
            .releases(ComponentKind::Mysql)
            .into_iter()
            .find(|release| release.version.starts_with("8.4."))
            .unwrap(),
    ];
    for release in wanted {
        let mut last_download = (0, None);
        let installed = install(
            &downloader,
            release,
            &bin,
            &downloads,
            &mut |step| {
                if let Step::Downloading { done, total } = step {
                    last_download = (done, total);
                }
            },
            &cancel,
        )
        .unwrap_or_else(|error| panic!("{} {}: {error}", release.kind, release.version))
        .folder;
        assert!(is_installed(&bin, release.kind, &release.version));
        assert_eq!(
            Some(last_download.0),
            last_download.1,
            "progress reached the total"
        );
        println!(
            "{} {} installed in {}",
            release.kind,
            release.version,
            installed.display()
        );
    }
    assert!(
        component_dir(&bin, ComponentKind::Php, &wanted[0].version)
            .join("php-cgi.exe")
            .is_file()
    );
    assert!(
        component_dir(&bin, ComponentKind::Apache, &wanted[1].version)
            .join("bin")
            .join("httpd.exe")
            .is_file()
    );
    assert!(
        component_dir(&bin, ComponentKind::Mysql, &wanted[2].version)
            .join("bin")
            .join("mysqld.exe")
            .is_file()
    );
    let left = std::fs::read_dir(&downloads).map_or(0, |entries| entries.count());
    assert_eq!(left, 0, "a download was left in {}", downloads.display());
    assert!(!bin.join(".downloads").exists());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Milestone 25 "done when": a Cancel during the checksum or the unzip of a real MySQL zip
/// stops within seconds and leaves nothing in `bin`; the same file then installs. Downloads
/// about 260 MB.
#[test]
#[ignore = "downloads about 260 MB; run with --ignored"]
fn a_cancel_during_a_real_mysql_install_leaves_nothing() {
    let folder = temp_dir("network-cancel");
    let bin = folder.join("bin");
    let archive = folder.join("mysql.download");
    let catalog = Catalog::built_in().unwrap();
    let release = catalog
        .releases(ComponentKind::Mysql)
        .into_iter()
        .find(|release| release.version.starts_with("8.4."))
        .unwrap();
    let never = AtomicBool::new(false);
    Downloader::new()
        .download(&release.urls, &archive, &mut |_, _| {}, &never)
        .unwrap();

    // Cancel as soon as the checksum starts.
    let cancel = AtomicBool::new(false);
    let pressed = std::cell::Cell::new(None);
    let mut at_verify = |step: Step| {
        if step == Step::Verifying {
            cancel.store(true, Ordering::SeqCst);
            pressed.set(Some(std::time::Instant::now()));
        }
    };
    let error = install_from_file(&archive, release, &bin, &mut at_verify, &cancel).unwrap_err();
    assert!(matches!(error, InstallError::Cancelled), "{error}");
    let waited = pressed.get().unwrap().elapsed();
    assert!(waited.as_secs() < 2, "the checksum took {waited:?} to stop");
    assert_nothing_left(&bin, ComponentKind::Mysql, &release.version);

    // Cancel half way through the unzip.
    let cancel = AtomicBool::new(false);
    let pressed = std::cell::Cell::new(None);
    let mut half_way = |step: Step| {
        if let Step::Unpacking { done, total } = step
            && done * 2 >= total
            && pressed.get().is_none()
        {
            cancel.store(true, Ordering::SeqCst);
            pressed.set(Some(std::time::Instant::now()));
        }
    };
    let error = install_from_file(&archive, release, &bin, &mut half_way, &cancel).unwrap_err();
    assert!(matches!(error, InstallError::Cancelled), "{error}");
    let waited = pressed.get().unwrap().elapsed();
    assert!(waited.as_secs() < 10, "the unzip took {waited:?} to stop");
    assert_nothing_left(&bin, ComponentKind::Mysql, &release.version);
    println!("the unzip stopped {waited:?} after Cancel");

    // The cancelled tries did not harm the file: it still installs.
    let build = install_from_file(&archive, release, &bin, &mut |_| {}, &never).unwrap();
    assert!(build.folder.join("bin").join("mysqld.exe").is_file());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Reads every official version list once. Run with `--ignored`.
#[test]
#[ignore = "uses the network; run with --ignored"]
fn the_official_version_lists_can_be_read() {
    let downloader = Downloader::new();
    let report = pendevo_core::catalog::refresh::refresh(
        &downloader,
        1_796_083_200,
        &std::sync::atomic::AtomicBool::new(false),
    );
    for source in &report.sources {
        println!(
            "{:<14} {:5.1} s",
            source.kind.display_name(),
            source.elapsed.as_secs_f64()
        );
    }
    assert!(report.failures().is_empty(), "{:?}", report.failures());
    for kind in [
        ComponentKind::Php,
        ComponentKind::Node,
        ComponentKind::Redis,
        ComponentKind::Mailpit,
        ComponentKind::Bun,
        ComponentKind::Composer,
        ComponentKind::Cloudflared,
        ComponentKind::Mariadb,
        ComponentKind::Mongodb,
        ComponentKind::Mongosh,
        ComponentKind::MongodbTools,
        ComponentKind::Meilisearch,
    ] {
        assert!(
            report.releases().iter().any(|release| release.kind == kind),
            "nothing for {kind}"
        );
    }
}

/// Reads only nodejs.org, as `pendevo components refresh node` does. Run with `--ignored`.
#[test]
#[ignore = "uses the network; run with --ignored"]
fn node_alone_can_be_checked() {
    let downloader = Downloader::new();
    let mut seen = Vec::new();
    let report = pendevo_core::catalog::refresh::refresh_kinds(
        &downloader,
        &[ComponentKind::Node],
        1_796_083_200,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |outcome| seen.push(outcome.kind),
    );
    assert_eq!(seen, vec![ComponentKind::Node]);
    assert!(report.failures().is_empty(), "{:?}", report.failures());
    let releases = report.releases();
    assert!(!releases.is_empty());
    assert!(
        releases
            .iter()
            .all(|release| release.kind == ComponentKind::Node)
    );
    println!(
        "nodejs.org read in {:.1} s: {} releases",
        report.sources[0].elapsed.as_secs_f64(),
        releases.len()
    );
}

/// Runs the same refresh as Check for new versions and writes what it found to
/// `target/tmp/catalog-refresh.json`, the source for updating the refreshed components in
/// `assets/catalog.json` (roadmap 28.4). Run with `--ignored`.
#[test]
#[ignore = "uses the network; run with --ignored"]
fn write_the_refreshed_releases_for_the_built_in_catalog() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let report = pendevo_core::catalog::refresh::refresh(
        &Downloader::new(),
        now,
        &std::sync::atomic::AtomicBool::new(false),
    );
    assert!(report.failures().is_empty(), "{:?}", report.failures());
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("catalog-refresh.json");
    let text = serde_json::to_string_pretty(&report.releases()).unwrap();
    std::fs::write(&path, text).unwrap();
    println!(
        "wrote {} releases to {}",
        report.releases().len(),
        path.display()
    );
}

/// Release checklist: every built-in release still downloads from its official source and
/// matches the SHA-256 and size in the catalog. Where the source publishes a SHA-256 (PHP
/// releases.json, Node SHASUMS256.txt, Composer .sha256sum, GitHub asset digests), the catalog
/// value is also compared with the published one. Downloads about 1 GB.
#[test]
#[ignore = "downloads about 1 GB; run with --ignored"]
fn every_built_in_release_downloads_and_matches_its_checksum() {
    let folder = temp_dir("catalog");
    let catalog = Catalog::built_in().unwrap();
    let downloader = Downloader::new();
    let cancel = AtomicBool::new(false);
    let mut problems: Vec<String> = Vec::new();

    let published = pendevo_core::catalog::refresh::refresh(
        &downloader,
        1_796_083_200,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .releases();
    for release in catalog.all() {
        let name = format!("{} {}", release.kind, release.version);
        let source = published
            .iter()
            .find(|found| found.kind == release.kind && found.version == release.version);
        match (
            source.and_then(|found| found.sha256.as_ref()),
            &release.sha256,
        ) {
            (Some(official), Some(ours)) if official != ours => {
                problems.push(format!(
                    "{name}: catalog SHA-256 {ours}, published {official}"
                ));
            }
            (Some(_), Some(_)) => println!("{name}: SHA-256 matches the published one"),
            _ => println!("{name}: no published SHA-256 found to compare"),
        }
    }

    for release in catalog.all() {
        let name = format!("{} {}", release.kind, release.version);
        let file = folder.join(format!(
            "{}-{}.download",
            release.kind.folder_name(),
            release.version
        ));
        let downloaded = downloader.download(&release.urls, &file, &mut |_, _| {}, &cancel);
        if let Err(error) = downloaded {
            problems.push(format!("{name}: {error}"));
            continue;
        }
        let actual = sha256_file(&file).unwrap();
        match &release.sha256 {
            Some(expected) if *expected != actual => {
                problems.push(format!(
                    "{name}: downloaded SHA-256 {actual}, catalog {expected}"
                ));
            }
            Some(_) => {}
            None => problems.push(format!("{name}: the catalog has no SHA-256")),
        }
        let size = std::fs::metadata(&file).unwrap().len();
        if let Some(expected) = release.size
            && expected != size
        {
            problems.push(format!(
                "{name}: downloaded {size} bytes, catalog {expected}"
            ));
        }
        println!("{name}: downloaded {size} bytes, checked");
        std::fs::remove_file(&file).unwrap();
    }

    std::fs::remove_dir_all(&folder).unwrap();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
