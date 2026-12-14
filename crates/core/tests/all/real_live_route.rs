//! Roadmap 43.1 (design updates BX 6, 7): the live reload lines of a PHP project's route are
//! accepted by the real Nginx (`nginx -t`, then a running proxy) and do what they say. With
//! stand-ins for the project's backend and PenDevo's wake listener: the backend is asked for
//! uncompressed answers, an HTML page gets the page script once, `.css` and `.js` answers get
//! `Cache-Control: no-cache` while every other answer keeps the backend's header, the event
//! stream reaches the page unbuffered, a page under a path with no live reload (design
//! updates BX 12) is left as the backend sent it, and a share route gets none of it. Only Nginx is
//! installed. Uses the proxy port 18040, never the owner's 80 or 443.
//!
//! Run with `cargo test -p pendevo-core --test all real_live_route:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::{blank_project, clock, ensure_installed, http_raw, root, run_program};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::process::state::StateKind;
use pendevo_core::project::{PhpRuntime, Runtime, WebServer};
use pendevo_core::runtime::project::nginx_arguments;
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::services::proxy::{ProxyFolders, ShareRoute};
use pendevo_core::settings::WebServerKind;

/// The proxy's test port.
const PROXY_PORT: Port = Port(18040);

/// The project's domain.
const DOMAIN: &str = "live-route.localhost";

/// A share's public name for the same project.
const SHARE_HOST: &str = "live-route-calm-river-1234.trycloudflare.com";

/// The page the stand-in backend answers `/` with.
const PAGE: &str = "<html><head><title>page</title></head><body>page</body></html>";

/// Stops the proxy when the test ends, also when it fails.
struct ProxyGuard(ProxyServer);

impl Drop for ProxyGuard {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Reads one request from a stand-in's connection.
///
/// * `stream` - the connection.
///
/// Returns the request's head and body as text.
fn read_request(stream: &mut TcpStream) -> String {
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut buffer = [0u8; 8192];
    let read = stream.read(&mut buffer).unwrap_or(0);
    String::from_utf8_lossy(&buffer[..read]).into_owned()
}

/// Starts a stand-in server on a free port that answers each connection with `answer`.
///
/// * `answer` - writes the answer for a request to its connection.
///
/// Returns the port and a flag that stops the server.
fn stand_in(answer: fn(&str, &mut TcpStream)) -> (u16, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    std::thread::spawn(move || {
        while !flag.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    std::thread::spawn(move || {
                        let request = read_request(&mut stream);
                        answer(&request, &mut stream);
                    });
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    });
    (port, stop)
}

/// The requests the stand-in backend got, newest last.
static BACKEND_REQUESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The requests the stand-in wake listener got, newest last.
static WAKE_REQUESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The paths the stand-in backend answers with [`PAGE`] besides `/`: admin pages and pages
/// whose names look like them (design updates BX 12).
const OTHER_PAGES: [&str; 7] = [
    "/wp-admin",
    "/wp-admin/",
    "/wp-admin/post.php",
    "/WP-Admin/index.php",
    "/wp-login.php",
    "/wp-adminx",
    "/administrator",
];

/// The stand-in PHP backend: pages, a stylesheet, a script and an image, each with its own
/// `Cache-Control`, and 404 for anything else.
///
/// * `request` - the request.
/// * `stream` - the connection.
fn backend_answer(request: &str, stream: &mut TcpStream) {
    BACKEND_REQUESTS.lock().unwrap().push(request.to_owned());
    let path = request.split(' ').nth(1).unwrap_or("/");
    let path = path.split('?').next().unwrap_or("/");
    let (status, content_type, cache, body) = match path {
        "/" => ("200 OK", "text/html", Some("private, max-age=5"), PAGE),
        _ if OTHER_PAGES.contains(&path) => ("200 OK", "text/html", None, PAGE),
        "/style.css" => ("200 OK", "text/css", Some("max-age=3600"), "body{}"),
        "/app.js" => ("200 OK", "text/javascript", None, "let a;"),
        "/logo.png" => ("200 OK", "image/png", Some("max-age=3600"), "png"),
        _ => (
            "404 Not Found",
            "text/html",
            Some("no-store"),
            "<html><head></head>missing</html>",
        ),
    };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(cache) = cache {
        head.push_str(&format!("Cache-Control: {cache}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

/// The stand-in wake listener: an event stream that sends one event at once and keeps the
/// connection open for 5 s before it ends.
///
/// * `request` - the request.
/// * `stream` - the connection.
fn wake_answer(request: &str, stream: &mut TcpStream) {
    WAKE_REQUESTS.lock().unwrap().push(request.to_owned());
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(b"retry: 2000\n\nevent: hello\ndata: {\"run\": \"1\"}\n\n");
    let _ = stream.flush();
    std::thread::sleep(Duration::from_secs(5));
}

/// Sends a GET for a path to the proxy with a `Host` and returns the whole answer.
///
/// * `host` - the `Host` header.
/// * `path` - the path.
fn get(host: &str, path: &str) -> String {
    http_raw(
        PROXY_PORT,
        &format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nAccept-Encoding: gzip, br\r\nConnection: close\r\n\r\n"
        ),
    )
}

/// Returns the value of a header of an answer, if it has it.
///
/// * `answer` - the whole answer.
/// * `name` - the header's name, any case.
fn header(answer: &str, name: &str) -> Option<String> {
    for line in answer.lines() {
        if line.is_empty() {
            break;
        }
        if let Some((found, value)) = line.split_once(':')
            && found.eq_ignore_ascii_case(name)
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

/// Returns the last request a stand-in got for a path.
///
/// * `requests` - the stand-in's requests.
/// * `path` - the path.
fn last_request_for(requests: &Mutex<Vec<String>>, path: &str) -> String {
    let wanted = format!("GET {path} ");
    let requests = requests.lock().unwrap();
    requests
        .iter()
        .rev()
        .find(|request| request.starts_with(&wanted))
        .cloned()
        .unwrap_or_else(|| panic!("no request for {path}"))
}

#[test]
#[ignore = "downloads Nginx once and runs the Web proxy on port 18040; run with --ignored"]
fn the_live_reload_route_works_in_the_real_nginx() {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let nginx = catalog
        .releases(ComponentKind::Nginx)
        .into_iter()
        .find(|release| release.build.contains("stable"))
        .unwrap()
        .clone();
    ensure_installed(&paths, &nginx);
    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &nginx.version);

    let (backend_port, stop_backend) = stand_in(backend_answer);
    let (wake_port, stop_wake) = stand_in(wake_answer);
    let folder = root().join("www").join("live-route");
    std::fs::create_dir_all(&folder).unwrap();
    let runtime = Runtime::Php(PhpRuntime {
        php: "8.4.0".to_owned(),
        web_server: WebServer {
            kind: WebServerKind::Nginx,
            version: nginx.version,
        },
        backend_port: Port(backend_port),
        fastcgi_port: Port(19400),
        workers: 1,
        node: None,
    });
    let mut project = blank_project("live-route", &folder, runtime);
    project.behaviour.live_reload = true;
    project.behaviour.live_skip_paths = vec!["/wp-admin".to_owned(), "/wp-login.php".to_owned()];

    let proxy = ProxyGuard(ProxyServer::new(&paths, &nginx_dir, PROXY_PORT, clock()));
    proxy.0.set_wake_port(Some(Port(wake_port)));
    proxy.0.set_share_routes(vec![ShareRoute {
        project: "live-route".to_owned(),
        hosts: vec![SHARE_HOST.to_owned()],
    }]);
    // `start` writes the routes and refuses to start unless `nginx -t` passes.
    let status = proxy.0.start(std::slice::from_ref(&project)).unwrap();
    assert_eq!(status.state.kind(), StateKind::Running);
    let folders = ProxyFolders::of(&paths);
    let route = std::fs::read_to_string(folders.site_file("live-route")).unwrap();
    assert!(route.contains("sub_filter '</head>'"), "{route}");
    let arguments = nginx_arguments(
        &folders.run,
        &folders.main_conf(),
        &folders.logs.join("error.log"),
        &["-t"],
    );
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (code, output) = run_program(
        &nginx_dir.join("nginx.exe"),
        &arguments,
        &folders.run,
        &[],
        Duration::from_secs(60),
    );
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("test is successful"), "{output}");

    // The page: the script once before </head>, the backend's Cache-Control kept, and the
    // backend asked for an uncompressed answer.
    let page = get(DOMAIN, "/");
    println!("page:\n{page}");
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    let script = "<script src=\"/__pendevo/live.js\" defer></script></head>";
    assert_eq!(page.matches(script).count(), 1, "{page}");
    assert_eq!(
        header(&page, "Cache-Control").as_deref(),
        Some("private, max-age=5")
    );
    let asked = last_request_for(&BACKEND_REQUESTS, "/").to_ascii_lowercase();
    assert!(!asked.contains("accept-encoding"), "{asked}");

    // Pages under a path with no live reload are left as the backend sent them (whole
    // segments, any case, the query ignored); a name that only starts the same way, or the
    // path in the query, still gets the script.
    for path in [
        "/wp-admin",
        "/wp-admin/",
        "/wp-admin/post.php?action=edit&post=1",
        "/WP-Admin/index.php",
        "/wp-login.php?redirect_to=%2Fwp-admin%2F",
    ] {
        let skipped = get(DOMAIN, path);
        assert!(skipped.starts_with("HTTP/1.1 200"), "{path}: {skipped}");
        assert!(skipped.contains(PAGE), "{path}: {skipped}");
        assert!(!skipped.contains("/__pendevo/live.js"), "{path}: {skipped}");
    }
    for path in ["/wp-adminx", "/administrator", "/?page=/wp-admin"] {
        let live = get(DOMAIN, path);
        assert!(live.starts_with("HTTP/1.1 200"), "{path}: {live}");
        assert_eq!(live.matches(script).count(), 1, "{path}: {live}");
    }

    // .css and .js are asked again on each load; other answers keep the backend's header.
    let css = get(DOMAIN, "/style.css?ver=6.8");
    assert_eq!(header(&css, "Cache-Control").as_deref(), Some("no-cache"));
    assert!(css.ends_with("body{}"), "{css}");
    let js = get(DOMAIN, "/app.js");
    assert_eq!(header(&js, "Cache-Control").as_deref(), Some("no-cache"));
    let image = get(DOMAIN, "/logo.png");
    assert_eq!(
        header(&image, "Cache-Control").as_deref(),
        Some("max-age=3600")
    );
    let missing = get(DOMAIN, "/missing");
    assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
    assert_eq!(
        header(&missing, "Cache-Control").as_deref(),
        Some("no-store")
    );

    // The event stream goes to the wake listener with the proxy key and arrives before the
    // listener ends it (unbuffered).
    let mut stream = TcpStream::connect(("127.0.0.1", PROXY_PORT.0)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    stream
        .write_all(
            format!("GET /__pendevo/live HTTP/1.1\r\nHost: {DOMAIN}\r\nAccept: text/event-stream\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    let asked_at = Instant::now();
    let mut received = Vec::new();
    while asked_at.elapsed() < Duration::from_secs(3) {
        let mut buffer = [0u8; 1024];
        if let Ok(read) = stream.read(&mut buffer) {
            if read == 0 {
                break;
            }
            received.extend_from_slice(&buffer[..read]);
        }
        if String::from_utf8_lossy(&received).contains("event: hello") {
            break;
        }
    }
    let received = String::from_utf8_lossy(&received).into_owned();
    println!("stream after {:?}:\n{received}", asked_at.elapsed());
    assert!(received.contains("event: hello"), "{received}");
    assert!(asked_at.elapsed() < Duration::from_secs(3));
    drop(stream);
    let to_wake = last_request_for(&WAKE_REQUESTS, "/__pendevo/live");
    assert!(
        to_wake.contains("X-PenDevo-Project: live-route"),
        "{to_wake}"
    );
    assert!(to_wake.contains("X-PenDevo-Scheme: http"), "{to_wake}");

    // A share visitor's page gets no script, and its /__pendevo/live is the backend's.
    let shared = get(SHARE_HOST, "/");
    assert!(shared.starts_with("HTTP/1.1 200"), "{shared}");
    assert!(!shared.contains("/__pendevo/live.js"), "{shared}");
    let shared_css = get(SHARE_HOST, "/style.css");
    assert_eq!(
        header(&shared_css, "Cache-Control").as_deref(),
        Some("max-age=3600")
    );
    let shared_stream = get(SHARE_HOST, "/__pendevo/live");
    assert!(shared_stream.starts_with("HTTP/1.1 404"), "{shared_stream}");

    // Switched off: the route no longer touches the page.
    project.behaviour.live_reload = false;
    let ticket = proxy.0.update(vec![project]);
    ticket
        .wait(Duration::from_secs(30))
        .expect("the reload finished")
        .unwrap();
    let mut plain = String::new();
    let reloaded_at = Instant::now();
    while reloaded_at.elapsed() < Duration::from_secs(10) {
        plain = get(DOMAIN, "/");
        if !plain.contains("/__pendevo/live.js") {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!plain.contains("/__pendevo/live.js"), "{plain}");
    let css = get(DOMAIN, "/style.css");
    assert_eq!(
        header(&css, "Cache-Control").as_deref(),
        Some("max-age=3600")
    );

    stop_backend.store(true, Ordering::SeqCst);
    stop_wake.store(true, Ordering::SeqCst);
}
