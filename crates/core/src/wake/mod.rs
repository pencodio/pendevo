//! Starting a stopped project on its first visit (roadmap 40.3, design updates BL).
//!
//! When a page load reaches a stopped project through the Web proxy, the proxy shows the start
//! page ([`START_PAGE`], screens 6.1, 6.1b and 6.1c). The page asks `POST /__pendevo/start`
//! and then `GET /__pendevo/status` about once a second. Every project route of the proxy
//! sends `/__pendevo/` to this module's [`WakeListener`] on 127.0.0.1, adding the proxy key
//! (roadmap 34.6) and the project's name, so a web page can never ask PenDevo directly: the
//! listener refuses every request without the key. It also refuses requests that are not
//! same-origin and requests that came through a Cloudflare tunnel. Same-origin is
//! `Sec-Fetch-Site`; a request with no Fetch metadata at all (plain http on a suffix other than
//! localhost, design updates BL 13) needs an `Origin` equal to its own address instead, and only
//! the status may be asked without one.
//!
//! The listener only reads the engine's snapshot and sends [`Command::StartFromBrowser`]; the
//! engine starts the project as Start does.

pub mod status;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, ProjectStatus};
use crate::ports::Port;
use crate::project::ProjectId;

pub use status::{PartState, WakeState, WakeStatus, wake_status, wake_status_at};

/// The start page the Web proxy shows for a page load of a stopped project.
pub const START_PAGE: &str = include_str!("../../../../assets/templates/pendevo-start.html");

/// The file name of [`START_PAGE`] in the proxy's `html` folder.
pub const START_PAGE_FILE: &str = "pendevo-start.html";

/// The path every project route sends to the listener.
pub const PATH_PREFIX: &str = "/__pendevo/";

/// The start page's own address on a project's domain (roadmap 40.6). The Web proxy serves
/// it straight from [`START_PAGE_FILE`], without waiting for the project's port, so PenDevo
/// opens it to follow a start; on ready the page goes to `/`.
pub const STARTING_PATH: &str = "/__pendevo/starting";

/// The live reload page script on a project's domain (design updates BX 7, 8): the Web proxy
/// adds a `<script>` for it to the pages of a PHP project with live reload on.
pub const LIVE_SCRIPT_PATH: &str = "/__pendevo/live.js";

/// The live reload event stream on a project's domain (design updates BX 7, 8). Its route
/// location sends it to the listener unbuffered, with a long read timeout.
pub const LIVE_STREAM_PATH: &str = "/__pendevo/live";

/// The header in which the Web proxy names the project of a request.
pub const PROJECT_HEADER: &str = "X-PenDevo-Project";

/// The header in which the Web proxy names the scheme the browser used (`http` or `https`).
pub const SCHEME_HEADER: &str = "X-PenDevo-Scheme";

/// How long a start request waits for the engine to take the start, so the first answer
/// already shows it.
const START_WAIT: Duration = Duration::from_secs(2);

/// How long the listener waits for a request's headers.
const READ_WAIT: Duration = Duration::from_secs(5);

/// The most bytes of a request's headers.
const HEADERS_LIMIT: usize = 16 * 1024;

/// Headers that only a request through a Cloudflare tunnel carries, in lower case.
const TUNNEL_HEADERS: [&str; 2] = ["cf-connecting-ip", "cf-ray"];

/// The local listener the Web proxy sends `/__pendevo/` to. It runs as long as the engine and
/// ends when dropped.
pub struct WakeListener {
    port: Port,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for WakeListener {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WakeListener")
            .field("port", &self.port)
            .finish()
    }
}

/// Reads the proxy key, once it is needed.
pub type KeySource = Box<dyn Fn() -> Option<String> + Send + Sync>;

impl WakeListener {
    /// Starts listening on a free port of 127.0.0.1.
    ///
    /// * `core` - the engine's handle: its snapshot and its command channel.
    /// * `key` - reads the proxy key ([`crate::services::proxy::backend_key`]); it is read at
    ///   the first request, when the proxy has written it.
    ///
    /// Returns the listener, or why the port could not be opened.
    pub fn start(core: CoreHandle, key: KeySource) -> std::io::Result<WakeListener> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = Port(listener.local_addr()?.port());
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let known_key: Arc<OnceLock<String>> = Arc::new(OnceLock::new());
        let key = Arc::new(key);
        std::thread::Builder::new()
            .name("pendevo-wake".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else {
                        continue;
                    };
                    let core = core.clone();
                    let known_key = Arc::clone(&known_key);
                    let key = Arc::clone(&key);
                    let _ = std::thread::Builder::new()
                        .name("pendevo-wake-request".to_owned())
                        .spawn(move || {
                            let current = match known_key.get() {
                                Some(found) => Some(found.clone()),
                                None => key().map(|found| known_key.get_or_init(|| found).clone()),
                            };
                            serve(stream, current.as_deref(), &core);
                        });
                }
            })?;
        Ok(WakeListener { port, stop })
    }

    /// Returns the port the listener runs on.
    pub fn port(&self) -> Port {
        self.port
    }
}

impl Drop for WakeListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the waiting accept, which then sees the stop.
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port.0)),
            Duration::from_millis(500),
        );
    }
}

/// Reads one request, answers it and closes the connection.
///
/// * `stream` - the connection from the Web proxy.
/// * `key` - the proxy key; `None` when it cannot be read, which refuses every request.
/// * `core` - the engine's handle.
fn serve(mut stream: TcpStream, key: Option<&str>, core: &CoreHandle) {
    let _ = stream.set_read_timeout(Some(READ_WAIT));
    let _ = stream.set_write_timeout(Some(READ_WAIT));
    let mut received = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !received.windows(4).any(|four| four == b"\r\n\r\n") {
        if received.len() > HEADERS_LIMIT {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => received.extend_from_slice(&chunk[..read]),
        }
    }
    let reply = match Request::parse(&received) {
        Some(request) => answer(&request, key, core, START_WAIT),
        None => Reply::error(400, "bad request"),
    };
    let _ = stream.write_all(&reply.to_bytes());
    let _ = stream.flush();
}

/// A request to the listener: its method, path and headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// The path without its query.
    pub path: String,
    /// The headers, names in lower case.
    pub headers: Vec<(String, String)>,
}

impl Request {
    /// Reads a request's start line and headers.
    ///
    /// * `bytes` - the request as received.
    ///
    /// Returns the request, or `None` when it is not HTTP.
    pub fn parse(bytes: &[u8]) -> Option<Request> {
        let text = String::from_utf8_lossy(bytes);
        let head = text.split("\r\n\r\n").next()?;
        let mut lines = head.split("\r\n");
        let mut start = lines.next()?.split(' ');
        let method = start.next()?.to_owned();
        let target = start.next()?;
        if !start.next()?.starts_with("HTTP/") {
            return None;
        }
        let path = target.split('?').next().unwrap_or_default().to_owned();
        let mut headers = Vec::new();
        for line in lines {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
        Some(Request {
            method,
            path,
            headers,
        })
    }

    /// Returns a header's value.
    ///
    /// * `name` - the header's name, in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(found, _)| *found == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The listener's answer: a status and a JSON body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

impl Reply {
    /// Returns an error answer.
    ///
    /// * `status` - the HTTP status.
    /// * `reason` - a short reason, put in the body.
    fn error(status: u16, reason: &str) -> Reply {
        Reply {
            status,
            body: serde_json::json!({ "error": reason }).to_string(),
        }
    }

    /// Returns the bytes sent back.
    fn to_bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            _ => "Error",
        };
        format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: application/json; charset=utf-8\r\n\
             Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.status,
            self.body.len(),
            self.body
        )
        .into_bytes()
    }
}

/// Answers one request (design updates BL 1, 6): only the Web proxy, with the key, for a
/// same-origin request that did not come through a tunnel.
///
/// * `request` - the request.
/// * `key` - the proxy key; `None` refuses everything.
/// * `core` - the engine's handle.
/// * `start_wait` - how long a start waits for the engine to take it.
///
/// Returns the answer.
pub fn answer(
    request: &Request,
    key: Option<&str>,
    core: &CoreHandle,
    start_wait: Duration,
) -> Reply {
    let Some(key) = key else {
        return Reply::error(403, "forbidden");
    };
    let sent = request
        .header(crate::services::proxy::BACKEND_KEY_HEADER)
        .unwrap_or_default();
    if !same_text(sent, key) {
        return Reply::error(403, "forbidden");
    }
    if TUNNEL_HEADERS
        .iter()
        .any(|header| request.header(header).is_some())
    {
        return Reply::error(403, "not through a share");
    }
    let Some(name) = request
        .header(PROJECT_HEADER)
        .and_then(|name| ProjectId::new(name).ok())
    else {
        return Reply::error(404, "no project");
    };
    let action = request.path.strip_prefix(PATH_PREFIX).unwrap_or_default();
    if !is_same_origin(request, core, name.as_str(), action) {
        return Reply::error(403, "same-origin only");
    }
    match (request.method.as_str(), action) {
        ("POST", "start") => {
            if wake_status(&core.snapshot(), name.as_str()).is_none() {
                return Reply::error(404, "no project");
            }
            core.send(Command::StartFromBrowser(name.clone()));
            wait_for_start(core, name.as_str(), start_wait);
            status_reply(core, name.as_str())
        }
        ("GET", "status") => status_reply(core, name.as_str()),
        (_, "start" | "status") => Reply::error(405, "method not allowed"),
        _ => Reply::error(404, "not found"),
    }
}

/// Tells whether a request came from the project's own page.
///
/// A request with Fetch metadata must say `Sec-Fetch-Site: same-origin`. Browsers send no Fetch
/// metadata to plain http on a suffix other than localhost (design updates BL 13); such a
/// request must name one of the project's domains as `Host`, and its `Origin` must be its own
/// scheme and host. Browsers send `Origin` on every POST, so only a GET of the status may come
/// without one.
///
/// * `request` - the request.
/// * `core` - the engine's handle, for the project's domains.
/// * `name` - the project the proxy named.
/// * `action` - the path after [`PATH_PREFIX`].
///
/// Returns `true` when the request may be answered.
fn is_same_origin(request: &Request, core: &CoreHandle, name: &str, action: &str) -> bool {
    let has_fetch_metadata = request
        .headers
        .iter()
        .any(|(header, _)| header.starts_with("sec-fetch-"));
    if has_fetch_metadata {
        return request.header("sec-fetch-site") == Some("same-origin");
    }
    let Some(host) = request.header("host") else {
        return false;
    };
    if !is_project_host(&core.snapshot(), name, host) {
        return false;
    }
    match request.header("origin") {
        Some(origin) => {
            let Some(scheme) = request.header(SCHEME_HEADER) else {
                return false;
            };
            origin.eq_ignore_ascii_case(&format!("{scheme}://{host}"))
        }
        None => request.method == "GET" && action == "status",
    }
}

/// Tells whether a `Host` header names one of a project's domains: its domain, an alias, or
/// their `.localhost` twins, with or without a port.
///
/// * `snapshot` - the engine's snapshot.
/// * `name` - the project.
/// * `host` - the `Host` header.
fn is_project_host(snapshot: &crate::api::Snapshot, name: &str, host: &str) -> bool {
    let Some(view) = snapshot.projects.iter().find(|view| view.name() == name) else {
        return false;
    };
    let host_name = match host.rsplit_once(':') {
        Some((before, port)) if port.chars().all(|digit| digit.is_ascii_digit()) => before,
        _ => host,
    };
    let mut names = vec![view.project.domain.clone()];
    names.extend(view.project.aliases.iter().cloned());
    crate::domains::names_with_twins(&names)
        .iter()
        .any(|domain| domain.eq_ignore_ascii_case(host_name))
}

/// Returns the status of a project as an answer.
///
/// * `core` - the engine's handle.
/// * `name` - the project.
fn status_reply(core: &CoreHandle, name: &str) -> Reply {
    match wake_status(&core.snapshot(), name) {
        Some(status) => Reply {
            status: 200,
            body: serde_json::to_string(&status).unwrap_or_else(|_| "{}".to_owned()),
        },
        None => Reply::error(404, "no project"),
    }
}

/// Waits until the engine took a start: the project starts, stops before its new start, or
/// runs. A start the engine did not take (PenDevo is closing) waits the whole time.
///
/// * `core` - the engine's handle.
/// * `name` - the project.
/// * `wait` - the longest wait.
fn wait_for_start(core: &CoreHandle, name: &str, wait: Duration) {
    let started = Instant::now();
    loop {
        let taken = core
            .snapshot()
            .projects
            .iter()
            .find(|view| view.name() == name)
            .is_none_or(|view| {
                matches!(
                    view.status,
                    ProjectStatus::Starting
                        | ProjectStatus::Stopping
                        | ProjectStatus::Running
                        | ProjectStatus::InTerminal
                )
            });
        if taken || started.elapsed() >= wait {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Compares two texts in a time that does not depend on where they differ.
///
/// * `sent` - the text a request sent.
/// * `expected` - the key.
fn same_text(sent: &str, expected: &str) -> bool {
    let sent = sent.as_bytes();
    let expected = expected.as_bytes();
    if sent.len() != expected.len() {
        return false;
    }
    let mut difference = 0_u8;
    for (left, right) in sent.iter().zip(expected) {
        difference |= left ^ right;
    }
    difference == 0
}

#[cfg(test)]
mod tests;
