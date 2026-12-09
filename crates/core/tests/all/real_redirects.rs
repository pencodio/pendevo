//! Roadmap 36.13: redirects keep the address the browser used. A folder opened without its
//! last slash (`/administrator`, `/wp-admin`, a plain folder) on the project's Nginx or Apache
//! gets a `Location` that is relative or keeps the browser's name, port and scheme, through
//! the Web proxy over HTTP and HTTPS and through a share route (each kind of share's public
//! `Host` sent straight to the proxy, no Cloudflare). A stand-in Node app checks the
//! `.localhost` twin rule and that other redirects pass unchanged; PHP on both servers sees the
//! browser's name and port.
//!
//! Run with `cargo test -p pendevo-core --test all real_redirects:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::common::{
    Setup, blank_project, clock, http_raw, node_project, php_runtime, root, setup, start,
    wait_for_page, web_server,
};
use crate::real_https::CaCleanup;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::certs::{Authority, DEFAULT_CERT, ensure_project_cert};
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::project::Project;
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::services::proxy::ShareRoute;
use pendevo_core::settings::WebServerKind;

const HTTP_PORT: Port = Port(18020);
const HTTPS_PORT: Port = Port(18463);

/// The end of a quick share's public name; the test puts the project name in front.
pub(crate) const QUICK_HOST: &str = "calm-river-1234.trycloudflare.com";

/// The folders opened without their last slash.
const FOLDERS: [&str; 3] = ["/administrator", "/wp-admin", "/plain"];

/// A PHP project with the folders of [`FOLDERS`] and an `index.php` that prints what PHP sees.
fn php_project(
    setup: &Setup,
    name: &str,
    kind: WebServerKind,
    backend: u16,
    fastcgi: u16,
) -> Project {
    let folder = root().join("www").join(name);
    for sub in ["administrator", "wp-admin", "plain"] {
        std::fs::create_dir_all(folder.join(sub)).unwrap();
    }
    std::fs::write(
        folder.join("administrator").join("index.php"),
        "<?php echo 'admin';\n",
    )
    .unwrap();
    std::fs::write(
        folder.join("wp-admin").join("index.php"),
        "<?php echo 'wp';\n",
    )
    .unwrap();
    std::fs::write(folder.join("plain").join("index.html"), "plain\n").unwrap();
    std::fs::write(
        folder.join("index.php"),
        "<?php echo 'name=' . $_SERVER['SERVER_NAME'] . ' port=' . $_SERVER['SERVER_PORT'] . ' https=' . ($_SERVER['HTTPS'] ?? '');\n",
    )
    .unwrap();
    let runtime = php_runtime(
        &setup.php.version,
        web_server(setup, kind),
        (backend, fastcgi),
        2,
    );
    blank_project(name, &folder, runtime)
}

/// Returns the `Location` header of a response with its headers, if any.
pub(crate) fn location(response: &str) -> Option<String> {
    for line in response.lines() {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("location")
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

/// Sends a GET over HTTP to the proxy and returns the `Location` it answers with.
fn http_location(port: Port, host: &str, path: &str) -> Option<String> {
    let response = http_raw(
        port,
        &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
    );
    location(&response)
}

/// Sends a GET over HTTPS to the proxy with Windows' curl.exe (the certificate is not
/// checked here; `real_https.rs` does that) and returns the `Location` it answers with.
fn https_location(name: &str, path: &str) -> Option<String> {
    let port = HTTPS_PORT.0;
    let output = std::process::Command::new("curl.exe")
        .args([
            "-s",
            "-k",
            "-i",
            "--max-time",
            "30",
            "--resolve",
            &format!("{name}:{port}:127.0.0.1"),
            &format!("https://{name}:{port}{path}"),
        ])
        .output()
        .unwrap();
    location(&String::from_utf8_lossy(&output.stdout))
}

/// Checks that a folder redirect is relative or keeps the browser's address, and never shows
/// the backend port.
///
/// * `label` - what was asked, for the message.
/// * `found` - the `Location`.
/// * `path` - the folder asked for.
/// * `public` - the address the browser used, such as `https://shop.localhost:18463`.
/// * `backend` - the project's backend port.
fn check_folder(label: &str, found: Option<String>, path: &str, public: &str, backend: u16) {
    println!("{label} {path}: {found:?}");
    let found = found.unwrap_or_else(|| panic!("{label} {path}: no Location"));
    let relative = format!("{path}/");
    let absolute = format!("{public}{path}/");
    assert!(
        found == relative || found == absolute,
        "{label} {path}: Location {found}, expected {relative} or {absolute}"
    );
    assert!(!found.contains(&format!(":{backend}")), "{label}: {found}");
}

/// A stand-in Node app: answers each path with a redirect built the way apps do.
///
/// Returns the port and a flag that stops the server.
fn redirect_server() -> (u16, Arc<AtomicBool>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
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
                    let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                    let mut host = String::new();
                    for line in request.lines() {
                        if let Some((name, value)) = line.split_once(':')
                            && name.eq_ignore_ascii_case("host")
                        {
                            host = value.trim().to_owned();
                        }
                    }
                    let target = match path.as_str() {
                        "/to-host" => format!("http://{host}/login"),
                        "/to-https" => format!("https://{host}/secure"),
                        "/to-other" => "https://example.com/x".to_owned(),
                        "/to-relative" => "/rel".to_owned(),
                        _ => format!("http://127.0.0.1:{port}/x"),
                    };
                    let response = format!(
                        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    });
    (port, stop)
}

#[test]
#[ignore = "downloads PHP, Apache and Nginx once; run with --ignored"]
fn redirects_keep_the_address_the_browser_used() {
    let setup = setup(&[]);
    let paths = setup.paths.clone();
    let _cleanup = CaCleanup(paths.clone());
    let now = time::OffsetDateTime::now_utc();
    let authority = Authority::create(now, "test").unwrap();
    authority.save(&paths).unwrap();

    let nginx = php_project(&setup, "redir-nginx", WebServerKind::Nginx, 18195, 19230);
    let apache = php_project(&setup, "redir-apache", WebServerKind::Apache, 18196, 19240);
    let (app_port, stop_app) = redirect_server();
    let mut node = node_project(
        "redir-node",
        &root().join("www").join("redir-node"),
        "24.0.0",
        app_port,
    );
    node.domain = "redir-node.test".to_owned();
    let projects = vec![nginx.clone(), apache.clone(), node];
    for project in &projects {
        let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&project.domain));
        ensure_project_cert(&paths, &authority, project.name.as_str(), &names, now).unwrap();
    }
    ensure_project_cert(
        &paths,
        &authority,
        DEFAULT_CERT,
        &["localhost".to_owned()],
        now,
    )
    .unwrap();

    let nginx_runner = ProjectRunner::prepare(&paths, &setup.settings, &nginx, clock()).unwrap();
    let apache_runner = ProjectRunner::prepare(&paths, &setup.settings, &apache, clock()).unwrap();
    start(&nginx_runner);
    start(&apache_runner);

    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let proxy = ProxyServer::new(&paths, &nginx_dir, HTTP_PORT, clock());
    proxy.set_https(Some(HTTPS_PORT));
    let mut shares = Vec::new();
    for project in &projects {
        shares.push(ShareRoute {
            project: project.name.to_string(),
            hosts: vec![
                format!("{}-{QUICK_HOST}", project.name),
                format!("{}.example.com", project.name),
            ],
        });
    }
    proxy.set_share_routes(shares);
    assert_eq!(
        proxy.start(&projects).unwrap().state.kind(),
        StateKind::Running
    );

    for (project, backend) in [(&nginx, 18195u16), (&apache, 18196u16)] {
        let name = project.name.as_str();
        let local = format!("{name}.localhost");
        wait_for_page(HTTP_PORT, &local, "name=", Duration::from_secs(15));
        let http_host = format!("{local}:{HTTP_PORT}");
        let http_public = format!("http://{http_host}");
        let https_public = format!("https://{local}:{HTTPS_PORT}");
        for path in FOLDERS {
            check_folder(
                &format!("{name} http"),
                http_location(HTTP_PORT, &http_host, path),
                path,
                &http_public,
                backend,
            );
            check_folder(
                &format!("{name} https"),
                https_location(&local, path),
                path,
                &https_public,
                backend,
            );
            for public in [
                format!("{name}-{QUICK_HOST}"),
                format!("{name}.example.com"),
            ] {
                check_folder(
                    &format!("{name} share {public}"),
                    http_location(HTTP_PORT, &public, path),
                    path,
                    &format!("https://{public}"),
                    backend,
                );
            }
        }

        // PHP sees the browser's name and port, not the backend's.
        let page = http_raw(
            HTTP_PORT,
            &format!("GET / HTTP/1.1\r\nHost: {http_host}\r\nConnection: close\r\n\r\n"),
        );
        let body = info_line(&page);
        println!("{name} info over http: {body}");
        assert!(
            body.contains(&format!("name={local} port={HTTP_PORT} ")),
            "{name}: {body}"
        );
        let shared = http_raw(
            HTTP_PORT,
            &format!("GET / HTTP/1.1\r\nHost: {name}.example.com\r\nConnection: close\r\n\r\n"),
        );
        let body = info_line(&shared);
        println!("{name} info shared: {body}");
        assert!(
            body.contains(&format!("name={name}.example.com port=443 https=on")),
            "{name}: {body}"
        );
    }

    // Opened on its own port, the project's Nginx keeps the folder redirect relative.
    let direct = http_location(Port(18195), "127.0.0.1:18195", "/administrator");
    println!("redir-nginx direct: {direct:?}");
    assert_eq!(direct.as_deref(), Some("/administrator/"));

    // A Node share route sends the .localhost twin as Host: a redirect the app builds from it
    // becomes a path. Redirects on the backend port do too; the others pass unchanged.
    let quick = format!("redir-node-{QUICK_HOST}");
    assert_eq!(
        http_location(HTTP_PORT, &quick, "/to-host").as_deref(),
        Some("/login")
    );
    assert_eq!(
        http_location(HTTP_PORT, &quick, "/to-port").as_deref(),
        Some("/x")
    );
    assert_eq!(
        http_location(HTTP_PORT, "redir-node.test", "/to-https").as_deref(),
        Some("https://redir-node.test/secure")
    );
    assert_eq!(
        http_location(HTTP_PORT, "redir-node.test", "/to-other").as_deref(),
        Some("https://example.com/x")
    );
    assert_eq!(
        http_location(HTTP_PORT, "redir-node.test", "/to-relative").as_deref(),
        Some("/rel")
    );
    assert_eq!(
        http_location(HTTP_PORT, "redir-node.test", "/to-port").as_deref(),
        Some("/x")
    );
    stop_app.store(true, Ordering::SeqCst);

    nginx_runner.stop();
    apache_runner.stop();
    proxy.stop();
    for port in [18195, 18196, 19230, 19240, HTTP_PORT.0, HTTPS_PORT.0] {
        assert!(ports::is_free(Port(port)), "port {port} is still in use");
    }
}

/// Returns the line `index.php` printed, or an empty string.
fn info_line(response: &str) -> String {
    for line in response.lines() {
        if line.starts_with("name=") {
            return line.to_owned();
        }
    }
    String::new()
}
