//! Milestone 14 with the real `cloudflared` from GitHub: it installs and reports its version.
//!
//! Components are downloaded once into `target\tmp\real-config` (shared with the other real
//! tests). Run with `cargo test -p pendevo-core --test real_share -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Read, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pendevo_core::builds::list_builds;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::process::supervisor::Service;
use pendevo_core::runtime::tunnel::{
    QUICK_ADDRESS_TIMEOUT, log_length, quick_tunnel_spec, share_log, wait_for_quick_address,
};

mod common;

use common::{clock, ensure_installed, root};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "downloads cloudflared (55 MB) unless it is cached"]
fn cloudflared_installs_and_reports_its_version() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let releases = catalog.releases(ComponentKind::Cloudflared);
    assert_eq!(releases.len(), 1);
    ensure_installed(&paths, releases[0]);
    let builds = list_builds(&paths.bin(), ComponentKind::Cloudflared);
    let build = builds
        .iter()
        .find(|build| build.manifest.version == releases[0].version)
        .unwrap_or_else(|| panic!("cloudflared {} is not listed", releases[0].version));
    let program = build.folder.join("cloudflared.exe");
    assert!(program.is_file());
    let output = std::process::Command::new(&program)
        .arg("--version")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains(&releases[0].version),
        "cloudflared --version printed: {text}"
    );
}

/// Starts a tiny HTTP server on 127.0.0.1 that answers every request with the `Host` and
/// `X-Forwarded-Proto` it received.
///
/// Returns the port and a flag that stops the server.
fn echo_server() -> (u16, std::sync::Arc<AtomicBool>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&stop);
    std::thread::spawn(move || {
        while !flag.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut buffer = [0u8; 8192];
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let mut host = String::new();
                    let mut proto = String::new();
                    for line in request.lines() {
                        let lower = line.to_ascii_lowercase();
                        if let Some(value) = lower.strip_prefix("host:") {
                            host = value.trim().to_owned();
                        }
                        if let Some(value) = lower.strip_prefix("x-forwarded-proto:") {
                            proto = value.trim().to_owned();
                        }
                    }
                    let body = format!("host={host};proto={proto}");
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    });
    (port, stop)
}

/// Fetches a public URL with Windows' curl.exe, retrying while Cloudflare's DNS learns the
/// new name.
///
/// * `url` - the address.
///
/// Returns the body of the first 200 answer.
fn fetch_public(url: &str) -> String {
    let started = std::time::Instant::now();
    let mut last = String::new();
    while started.elapsed() < Duration::from_secs(90) {
        let output = std::process::Command::new("curl.exe")
            .args(["-s", "-S", "--max-time", "15", "-w", "\n%{http_code}", url])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if text.trim_end().ends_with("200") {
            let body = text
                .trim_end()
                .trim_end_matches("200")
                .trim_end()
                .to_owned();
            return body;
        }
        last = format!("{text} {}", String::from_utf8_lossy(&output.stderr));
        std::thread::sleep(Duration::from_secs(3));
    }
    panic!("{url} did not answer 200: {last}");
}

#[test]
#[ignore = "opens a real quick tunnel on trycloudflare.com"]
fn a_quick_tunnel_passes_the_public_host() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let release = catalog.releases(ComponentKind::Cloudflared)[0];
    ensure_installed(&paths, release);
    let program = list_builds(&paths.bin(), ComponentKind::Cloudflared)
        .into_iter()
        .find(|build| build.manifest.version == release.version)
        .unwrap()
        .folder
        .join("cloudflared.exe");
    let (port, stop) = echo_server();
    let spec = quick_tunnel_spec(&paths, &program, "echo", Port(port));
    std::fs::create_dir_all(&spec.working_dir).unwrap();
    std::fs::create_dir_all(paths.share_logs()).unwrap();
    let log = share_log(&paths, "echo");
    let from = log_length(&log);
    let service = Service::new(spec, clock());
    service.start().unwrap();
    let address = wait_for_quick_address(&service, &log, from, QUICK_ADDRESS_TIMEOUT).unwrap();
    println!("quick tunnel: {address}");
    let body = fetch_public(&address);
    println!("answer: {body}");
    let host = address.trim_start_matches("https://");
    assert!(body.contains(&format!("host={host}")), "{body}");
    assert!(body.contains("proto=https"), "{body}");
    service.stop().unwrap();
    stop.store(true, Ordering::SeqCst);
}
