//! Helpers shared by the nightly tests that run real servers. Components are downloaded once
//! into `target\tmp\real-config`.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::{install, install_from_file, is_installed};
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::power::{Clock, SleepAwareClock};
use pendevo_core::runtime::project::{ProjectRunner, StartStep};
use pendevo_core::settings::Settings;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-config")
}

pub fn clock() -> Arc<dyn Clock> {
    Arc::new(SleepAwareClock::new())
}

/// Installs a release unless it is there already.
pub fn ensure_installed(paths: &Paths, release: &Release) {
    let bin = paths.bin();
    if is_installed(&bin, release.kind, &release.version) {
        return;
    }
    let cancel = AtomicBool::new(false);
    let cached = root().join("downloads-cache").join(format!(
        "{}-{}.zip",
        release.kind.folder_name(),
        release.version
    ));
    let result = if cached.is_file() {
        install_from_file(&cached, release, &bin, &mut |_| {}, &cancel)
    } else {
        install(
            &Downloader::new(),
            release,
            &bin,
            &paths.downloads(),
            &mut |_| {},
            &cancel,
        )
    };
    result.unwrap_or_else(|error| panic!("{} {}: {error}", release.kind, release.version));
}

/// Picks a release: the first whose version starts with `prefix`, or the first listed.
pub fn release(catalog: &Catalog, kind: ComponentKind, prefix: &str) -> Release {
    let releases = catalog.releases(kind);
    let found = releases
        .iter()
        .find(|release| release.version.starts_with(prefix));
    (*found.unwrap_or(&releases[0])).clone()
}

pub struct Setup {
    pub paths: Paths,
    pub settings: Settings,
    pub php: Release,
    pub apache: Release,
    pub nginx: Release,
}

pub fn setup(extra: &[(ComponentKind, &str)]) -> Setup {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let php = release(&catalog, ComponentKind::Php, "8.4.");
    let apache = release(&catalog, ComponentKind::Apache, "");
    let nginx = catalog
        .releases(ComponentKind::Nginx)
        .into_iter()
        .find(|release| release.build.contains("stable"))
        .unwrap()
        .clone();
    let ca_bundle = release(&catalog, ComponentKind::CaBundle, "");
    for item in [&php, &apache, &nginx, &ca_bundle] {
        ensure_installed(&paths, item);
    }
    for (kind, prefix) in extra {
        ensure_installed(&paths, &release(&catalog, *kind, prefix));
    }
    Setup {
        paths,
        settings: Settings::default(),
        php,
        apache,
        nginx,
    }
}

/// An HTTP response read with a plain socket, so any Host header can be sent.
pub struct Response {
    pub status: u16,
    pub text: String,
}

pub fn http_get(port: Port, host: &str, path: &str) -> Option<Response> {
    let mut stream = TcpStream::connect(("127.0.0.1", port.0)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .ok()?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: text/html\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let status = text.split(' ').nth(1)?.parse().ok()?;
    Some(Response { status, text })
}

/// Requests a page until its body contains `expected` or the time is up.
pub fn wait_for_page(port: Port, host: &str, expected: &str, timeout: Duration) -> Response {
    let started = Instant::now();
    loop {
        let response = http_get(port, host, "/");
        if let Some(response) = response {
            if response.text.contains(expected) || started.elapsed() > timeout {
                return response;
            }
        } else if started.elapsed() > timeout {
            panic!("no answer from 127.0.0.1:{port} for {host}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub fn start(runner: &ProjectRunner) {
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let result = runner.start(
        &mut |step| match step {
            StartStep::Installing { step, total, label } => {
                println!(
                    "[{:>5.1}s] step {step} of {total}: {label}",
                    started.elapsed().as_secs_f32()
                );
            }
            StartStep::Starting { name } => {
                println!(
                    "[{:>5.1}s] starting {name}",
                    started.elapsed().as_secs_f32()
                );
            }
        },
        &cancel,
    );
    if let Err(error) = result {
        panic!("start failed: {error}");
    }
    println!("[{:>5.1}s] running", started.elapsed().as_secs_f32());
}
