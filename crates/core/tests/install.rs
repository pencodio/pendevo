//! Installer tests with zip files made on the spot (spec: "Downloads look like what they are").
//! The network test at the end is ignored by default; run it with `--ignored`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::{
    InstallError, Step, component_dir, install, install_from_file, installed_versions,
    is_installed, remove,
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
        size: None,
        archive: ArchiveKind::Zip,
        root: None,
        file_name: None,
        lts: false,
        end_of_life: false,
        note: None,
    }
}

fn run(archive: &Path, release: &Release, bin: &Path) -> Result<PathBuf, InstallError> {
    let cancel = AtomicBool::new(false);
    let mut steps = Vec::new();
    let result = install_from_file(archive, release, bin, &mut |step| steps.push(step), &cancel);
    if result.is_ok() {
        assert_eq!(steps.first(), Some(&Step::Verifying));
        assert_eq!(steps.last(), Some(&Step::Checking));
    }
    result
}

/// Nothing may be left in the version folder or the staging folder after a failed install.
fn assert_nothing_left(bin: &Path, kind: ComponentKind, version: &str) {
    assert!(!component_dir(bin, kind, version).exists());
    assert!(!is_installed(bin, kind, version));
    let staging = bin.join(".staging");
    if staging.exists() {
        assert_eq!(
            std::fs::read_dir(&staging).unwrap().count(),
            0,
            "staging not cleaned up"
        );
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
    let installed = run(
        &archive,
        &release(ComponentKind::Composer, "2.0", &archive),
        &bin,
    )
    .unwrap();
    assert_eq!(installed, bin.join("composer").join("2.0"));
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
    .unwrap();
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
    let installed = run(&archive, &entry, &bin).unwrap();
    assert!(installed.join("conf").join("a.conf").is_file());
    assert!(!installed.join("ReadMe.txt").exists());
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
    let installed = run(&archive, &entry, &bin).unwrap();
    assert!(installed.join("cacert.pem").is_file());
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

    remove(&bin, ComponentKind::Composer, "2.4").unwrap();
    assert_nothing_left(&bin, ComponentKind::Composer, "2.4");
    let error = remove(&bin, ComponentKind::Composer, "2.4").unwrap_err();
    assert!(matches!(error, InstallError::NotInstalled { .. }));
}

#[test]
fn a_folder_left_by_an_unfinished_install_is_replaced() {
    let folder = temp_dir("unfinished");
    let archive = folder.join("composer.zip");
    make_zip(&archive, &[("composer.phar", b"phar")]);
    let bin = folder.join("bin");
    let leftover = component_dir(&bin, ComponentKind::Composer, "2.5");
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("half.txt"), b"x").unwrap();
    run(
        &archive,
        &release(ComponentKind::Composer, "2.5", &archive),
        &bin,
    )
    .unwrap();
    assert!(!leftover.join("half.txt").exists());
    assert!(is_installed(&bin, ComponentKind::Composer, "2.5"));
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
        .unwrap_or_else(|error| panic!("{} {}: {error}", release.kind, release.version));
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
        bin.join("php")
            .join(&wanted[0].version)
            .join("php-cgi.exe")
            .is_file()
    );
    assert!(
        bin.join("apache")
            .join(&wanted[1].version)
            .join("bin")
            .join("httpd.exe")
            .is_file()
    );
    assert!(
        bin.join("mysql")
            .join(&wanted[2].version)
            .join("bin")
            .join("mysqld.exe")
            .is_file()
    );
    assert!(!downloads.join("php-8.4.download").exists());
    assert!(!bin.join(".downloads").exists());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Reads every official version list once. Run with `--ignored`.
#[test]
#[ignore = "uses the network; run with --ignored"]
fn the_official_version_lists_can_be_read() {
    let downloader = Downloader::new();
    let report = pendevo_core::catalog::refresh::refresh(&downloader, 1_796_083_200);
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    for kind in [
        ComponentKind::Php,
        ComponentKind::Node,
        ComponentKind::Redis,
        ComponentKind::Mailpit,
        ComponentKind::Bun,
        ComponentKind::Composer,
    ] {
        assert!(
            report.releases.iter().any(|release| release.kind == kind),
            "nothing for {kind}"
        );
    }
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

    let published = pendevo_core::catalog::refresh::refresh(&downloader, 1_796_083_200);
    for release in catalog.all() {
        let name = format!("{} {}", release.kind, release.version);
        let source = published
            .releases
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
