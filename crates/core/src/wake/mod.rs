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
//!
//! The same listener serves live reload (roadmap 43.2, design updates BX 8): the page script
//! [`LIVE_SCRIPT_PATH`] and the event stream [`LIVE_STREAM_PATH`], which reads the
//! [`LiveHub`] on a thread of its own until the page goes or a write fails.

pub mod status;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, ProjectStatus};
use crate::live::{LiveEvent, LiveHub, Next, Subscription};
use crate::ports::Port;
use crate::project::{ProjectId, Runtime};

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

/// How often an open live reload stream writes a comment, so the connection stays open
/// (design updates BX 8).
pub const STREAM_KEEP_ALIVE: Duration = Duration::from_secs(15);

/// How long a write to a live reload stream may take before the stream ends.
const STREAM_WRITE_WAIT: Duration = Duration::from_secs(10);

/// The stack of a live reload stream's thread: it only waits and writes short lines.
const STREAM_STACK: usize = 64 * 1024;

/// The start of every live reload stream: the head, and the browser's wait before it asks
/// again after the stream ended (design updates BX 8, 9).
const STREAM_HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
     Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Accel-Buffering: no\r\n\
     Connection: close\r\n\r\nretry: 2000\n\n";

/// The comment line a quiet live reload stream writes.
const STREAM_COMMENT: &str = ": still here\n\n";

/// The local listener the Web proxy sends `/__pendevo/` to. It runs as long as the engine and
/// ends when dropped.
pub struct WakeListener {
    port: Port,
    stop: Arc<AtomicBool>,
    hub: Arc<LiveHub>,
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
    /// * `hub` - the live reload hub the event streams read; it is closed with the listener.
    ///
    /// Returns the listener, or why the port could not be opened.
    pub fn start(
        core: CoreHandle,
        key: KeySource,
        hub: Arc<LiveHub>,
    ) -> std::io::Result<WakeListener> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = Port(listener.local_addr()?.port());
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let known_key: Arc<OnceLock<String>> = Arc::new(OnceLock::new());
        let key = Arc::new(key);
        let listener_hub = Arc::clone(&hub);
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
                    let hub = Arc::clone(&listener_hub);
                    let _ = std::thread::Builder::new()
                        .name("pendevo-wake-request".to_owned())
                        .spawn(move || {
                            let current = match known_key.get() {
                                Some(found) => Some(found.clone()),
                                None => key().map(|found| known_key.get_or_init(|| found).clone()),
                            };
                            serve(stream, current.as_deref(), &core, &hub);
                        });
                }
            })?;
        Ok(WakeListener { port, stop, hub })
    }

    /// Returns the port the listener runs on.
    pub fn port(&self) -> Port {
        self.port
    }
}

impl Drop for WakeListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Every open live reload stream ends, so its page asks again (design updates BX 9).
        self.hub.close();
        // Wakes the waiting accept, which then sees the stop.
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port.0)),
            Duration::from_millis(500),
        );
    }
}

/// Reads one request, answers it and closes the connection. A live reload stream goes on in a
/// thread of its own with a small stack.
///
/// * `stream` - the connection from the Web proxy.
/// * `key` - the proxy key; `None` when it cannot be read, which refuses every request.
/// * `core` - the engine's handle.
/// * `hub` - the live reload hub.
fn serve(mut stream: TcpStream, key: Option<&str>, core: &CoreHandle, hub: &Arc<LiveHub>) {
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
    let answered = match Request::parse(&received) {
        Some(request) => answer(&request, key, core, hub, START_WAIT),
        None => Answer::Reply(Reply::error(400, "bad request")),
    };
    match answered {
        Answer::Reply(reply) => {
            let _ = stream.write_all(&reply.to_bytes());
            let _ = stream.flush();
        }
        Answer::Stream(subscription) => {
            let _ = stream.set_write_timeout(Some(STREAM_WRITE_WAIT));
            // When the thread cannot start, the subscription is dropped with the closure, the
            // connection closes and the page asks again.
            let _ = std::thread::Builder::new()
                .name("pendevo-live-stream".to_owned())
                .stack_size(STREAM_STACK)
                .spawn(move || {
                    write_stream(&mut stream, &subscription, STREAM_KEEP_ALIVE);
                });
        }
    }
}

/// Writes a live reload stream until the page goes (a write fails), the switch is turned off
/// or the hub closes (design updates BX 8): the head, `retry: 2000`, a `hello` with the run id
/// of the moment the stream opened, then each event, and a comment line after each quiet
/// `keep_alive`.
///
/// * `writer` - the connection.
/// * `subscription` - the stream's place in the hub.
/// * `keep_alive` - how long the stream may be quiet before it writes a comment.
pub fn write_stream(writer: &mut impl Write, subscription: &Subscription, keep_alive: Duration) {
    let hello = LiveEvent::Hello {
        run: subscription.first_run().to_owned(),
    };
    let start = format!("{STREAM_HEAD}{}", hello.to_sse());
    if write_flushed(writer, &start).is_err() {
        return;
    }
    loop {
        let (text, is_last) = match subscription.next(keep_alive) {
            Next::Event(LiveEvent::Off) => (LiveEvent::Off.to_sse(), true),
            Next::Event(event) => (event.to_sse(), false),
            Next::Quiet => (STREAM_COMMENT.to_owned(), false),
            Next::Closed => return,
        };
        if write_flushed(writer, &text).is_err() || is_last {
            return;
        }
    }
}

/// Writes a text and sends it at once.
///
/// * `writer` - the connection.
/// * `text` - the text.
///
/// Returns the error when the connection is gone.
fn write_flushed(writer: &mut impl Write, text: &str) -> std::io::Result<()> {
    writer.write_all(text.as_bytes())?;
    writer.flush()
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

/// What the listener does with a request: answer it at once, or keep it open as a live
/// reload stream.
#[derive(Debug)]
pub enum Answer {
    /// One answer, after which the connection closes.
    Reply(Reply),
    /// A live reload stream for the subscription's project.
    Stream(Subscription),
}

impl Answer {
    /// Returns the HTTP status: 200 for a stream.
    pub fn status(&self) -> u16 {
        match self {
            Answer::Reply(reply) => reply.status,
            Answer::Stream(_) => 200,
        }
    }

    /// Returns the answer's body: empty for a stream.
    pub fn body(&self) -> &str {
        match self {
            Answer::Reply(reply) => &reply.body,
            Answer::Stream(_) => "",
        }
    }
}

/// The listener's answer: a status, a body and its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    /// The `Content-Type` header.
    pub content_type: &'static str,
    /// The `Cache-Control` header.
    pub cache_control: &'static str,
}

impl Reply {
    /// Returns a JSON answer that the browser never keeps.
    ///
    /// * `status` - the HTTP status.
    /// * `body` - the JSON text.
    fn json(status: u16, body: String) -> Reply {
        Reply {
            status,
            body,
            content_type: "application/json; charset=utf-8",
            cache_control: "no-store",
        }
    }

    /// Returns an error answer.
    ///
    /// * `status` - the HTTP status.
    /// * `reason` - a short reason, put in the body.
    fn error(status: u16, reason: &str) -> Reply {
        Reply::json(status, serde_json::json!({ "error": reason }).to_string())
    }

    /// Returns the live reload page script (design updates BX 8), asked again on each load.
    fn script() -> Reply {
        Reply {
            status: 200,
            body: crate::live::PAGE_SCRIPT.to_owned(),
            content_type: "text/javascript; charset=utf-8",
            cache_control: "no-cache",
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
            503 => "Service Unavailable",
            _ => "Error",
        };
        format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\n\
             Cache-Control: {}\r\nX-Content-Type-Options: nosniff\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.status,
            self.content_type,
            self.cache_control,
            self.body.len(),
            self.body
        )
        .into_bytes()
    }
}

/// Answers one request (design updates BL 1, 6, BX 8): only the Web proxy, with the key, for
/// a same-origin request that did not come through a tunnel.
///
/// * `request` - the request.
/// * `key` - the proxy key; `None` refuses everything.
/// * `core` - the engine's handle.
/// * `hub` - the live reload hub, for a stream.
/// * `start_wait` - how long a start waits for the engine to take it.
///
/// Returns the answer, or the live reload stream to keep open.
pub fn answer(
    request: &Request,
    key: Option<&str>,
    core: &CoreHandle,
    hub: &Arc<LiveHub>,
    start_wait: Duration,
) -> Answer {
    let Some(key) = key else {
        return Answer::Reply(Reply::error(403, "forbidden"));
    };
    let sent = request
        .header(crate::services::proxy::BACKEND_KEY_HEADER)
        .unwrap_or_default();
    if !same_text(sent, key) {
        return Answer::Reply(Reply::error(403, "forbidden"));
    }
    if TUNNEL_HEADERS
        .iter()
        .any(|header| request.header(header).is_some())
    {
        return Answer::Reply(Reply::error(403, "not through a share"));
    }
    let Some(name) = request
        .header(PROJECT_HEADER)
        .and_then(|name| ProjectId::new(name).ok())
    else {
        return Answer::Reply(Reply::error(404, "no project"));
    };
    let action = request.path.strip_prefix(PATH_PREFIX).unwrap_or_default();
    if !is_same_origin(request, core, name.as_str(), action) {
        return Answer::Reply(Reply::error(403, "same-origin only"));
    }
    let reply = match (request.method.as_str(), action) {
        ("POST", "start") => {
            if wake_status(&core.snapshot(), name.as_str()).is_none() {
                return Answer::Reply(Reply::error(404, "no project"));
            }
            core.send(Command::StartFromBrowser(name.clone()));
            wait_for_start(core, name.as_str(), start_wait);
            status_reply(core, name.as_str())
        }
        ("GET", "status") => status_reply(core, name.as_str()),
        ("GET", LIVE_SCRIPT_ACTION) => {
            if !has_live_reload(&core.snapshot(), name.as_str()) {
                return Answer::Reply(Reply::error(404, "live reload is off"));
            }
            Reply::script()
        }
        ("GET", LIVE_STREAM_ACTION) => {
            if !has_live_reload(&core.snapshot(), name.as_str()) {
                return Answer::Reply(Reply::error(404, "live reload is off"));
            }
            match LiveHub::subscribe(hub, name.as_str()) {
                Some(subscription) => return Answer::Stream(subscription),
                None => Reply::error(503, "too many live reload streams"),
            }
        }
        (_, "start" | "status" | LIVE_SCRIPT_ACTION | LIVE_STREAM_ACTION) => {
            Reply::error(405, "method not allowed")
        }
        _ => Reply::error(404, "not found"),
    };
    Answer::Reply(reply)
}

/// [`LIVE_SCRIPT_PATH`] after [`PATH_PREFIX`].
const LIVE_SCRIPT_ACTION: &str = "live.js";

/// [`LIVE_STREAM_PATH`] after [`PATH_PREFIX`].
const LIVE_STREAM_ACTION: &str = "live";

/// Tells whether a project's pages may have live reload (design updates BX 2, 8): a PHP
/// project with the switch on. Whether it runs does not matter: a stream stays open while
/// the project is stopped.
///
/// * `snapshot` - the engine's snapshot.
/// * `name` - the project.
///
/// Returns `false` for an unknown project.
fn has_live_reload(snapshot: &crate::api::Snapshot, name: &str) -> bool {
    snapshot
        .projects
        .iter()
        .find(|view| view.name() == name)
        .is_some_and(|view| {
            matches!(view.project.runtime, Runtime::Php(_)) && view.project.behaviour.live_reload
        })
}

/// Tells whether a request came from the project's own page.
///
/// A request with Fetch metadata must say `Sec-Fetch-Site: same-origin`. Browsers send no Fetch
/// metadata to plain http on a suffix other than localhost (design updates BL 13); such a
/// request must name one of the project's domains as `Host`, and its `Origin` must be its own
/// scheme and host. Browsers send `Origin` on every POST, so only a GET of the status, the live
/// reload script or its stream may come without one (design updates BX 8).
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
        None => {
            request.method == "GET"
                && matches!(action, "status" | LIVE_SCRIPT_ACTION | LIVE_STREAM_ACTION)
        }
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
        Some(status) => Reply::json(
            200,
            serde_json::to_string(&status).unwrap_or_else(|_| "{}".to_owned()),
        ),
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
