//! The listener's rules (design updates BL 1, 6): the proxy key, same-origin only, never
//! through a share tunnel, and the two addresses. Start and status of a real project are
//! tested with the engine in `engine::links`.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use super::*;
use crate::api::Snapshot;

/// A handle on an empty snapshot, and the receiver of the commands it sends.
fn empty_core() -> (CoreHandle, Receiver<Command>) {
    let (sender, receiver) = mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(Snapshot::default()))));
    (core, receiver)
}

/// A request as the Web proxy sends it for the start page of `shop`.
///
/// * `method` - GET or POST.
/// * `path` - the path.
/// * `extra` - more header lines, each ending in `\r\n`.
fn request(method: &str, path: &str, extra: &str) -> Request {
    let text = format!(
        "{method} {path} HTTP/1.1\r\nHost: shop.localhost\r\nX-PenDevo-Proxy: secret-key-123456\r\n\
         X-PenDevo-Project: shop\r\nSec-Fetch-Site: same-origin\r\n{extra}\r\n"
    );
    Request::parse(text.as_bytes()).unwrap()
}

#[test]
fn a_request_is_read_with_its_headers_and_without_its_query() {
    let parsed = Request::parse(
        b"GET /__pendevo/status?t=1 HTTP/1.0\r\nSec-Fetch-Site: same-origin\r\nX-Other:  a:b \r\n\r\nbody",
    )
    .unwrap();
    assert_eq!(parsed.method, "GET");
    assert_eq!(parsed.path, "/__pendevo/status");
    assert_eq!(parsed.header("SEC-FETCH-SITE"), Some("same-origin"));
    assert_eq!(parsed.header("x-other"), Some("a:b"));
    assert_eq!(parsed.header("missing"), None);
    assert!(Request::parse(b"not http at all").is_none());
    assert!(Request::parse(b"").is_none());
}

#[test]
fn only_the_proxy_with_its_key_is_answered() {
    let (core, commands) = empty_core();
    let wait = Duration::from_millis(1);
    let without = Request::parse(
        b"POST /__pendevo/start HTTP/1.1\r\nX-PenDevo-Project: shop\r\nSec-Fetch-Site: same-origin\r\n\r\n",
    )
    .unwrap();
    assert_eq!(
        answer(&without, Some("secret-key-123456"), &core, wait).status,
        403
    );
    let wrong = Request::parse(
        b"POST /__pendevo/start HTTP/1.1\r\nX-PenDevo-Proxy: secret-key-654321\r\nX-PenDevo-Project: shop\r\nSec-Fetch-Site: same-origin\r\n\r\n",
    )
    .unwrap();
    assert_eq!(
        answer(&wrong, Some("secret-key-123456"), &core, wait).status,
        403
    );
    // No key known yet: nothing is answered.
    let right = request("POST", "/__pendevo/start", "");
    assert_eq!(answer(&right, None, &core, wait).status, 403);
    assert!(
        commands.try_recv().is_err(),
        "a refused request sent a command"
    );
    assert!(same_text("abc", "abc"));
    assert!(!same_text("abc", "abd"));
    assert!(!same_text("abc", "abcd"));
}

#[test]
fn only_same_origin_requests_outside_a_tunnel_are_answered() {
    let (core, commands) = empty_core();
    let key = Some("secret-key-123456");
    let wait = Duration::from_millis(1);
    let cross = Request::parse(
        b"POST /__pendevo/start HTTP/1.1\r\nX-PenDevo-Proxy: secret-key-123456\r\nX-PenDevo-Project: shop\r\nSec-Fetch-Site: cross-site\r\n\r\n",
    )
    .unwrap();
    assert_eq!(answer(&cross, key, &core, wait).status, 403);
    let no_fetch_metadata = Request::parse(
        b"POST /__pendevo/start HTTP/1.1\r\nX-PenDevo-Proxy: secret-key-123456\r\nX-PenDevo-Project: shop\r\n\r\n",
    )
    .unwrap();
    assert_eq!(answer(&no_fetch_metadata, key, &core, wait).status, 403);
    for header in ["Cf-Ray: 8f1", "CF-Connecting-IP: 203.0.113.7"] {
        let tunnel = request("POST", "/__pendevo/start", &format!("{header}\r\n"));
        assert_eq!(answer(&tunnel, key, &core, wait).status, 403, "{header}");
    }
    assert!(
        commands.try_recv().is_err(),
        "a refused request sent a command"
    );
}

#[test]
fn unknown_projects_paths_and_methods_are_refused() {
    let (core, commands) = empty_core();
    let key = Some("secret-key-123456");
    let wait = Duration::from_millis(1);
    // The empty snapshot has no project `shop`.
    assert_eq!(
        answer(&request("POST", "/__pendevo/start", ""), key, &core, wait).status,
        404
    );
    assert_eq!(
        answer(&request("GET", "/__pendevo/status", ""), key, &core, wait).status,
        404
    );
    assert_eq!(
        answer(&request("GET", "/__pendevo/start", ""), key, &core, wait).status,
        405
    );
    assert_eq!(
        answer(&request("GET", "/__pendevo/other", ""), key, &core, wait).status,
        404
    );
    let no_project = Request::parse(
        b"GET /__pendevo/status HTTP/1.1\r\nX-PenDevo-Proxy: secret-key-123456\r\nSec-Fetch-Site: same-origin\r\n\r\n",
    )
    .unwrap();
    assert_eq!(answer(&no_project, key, &core, wait).status, 404);
    assert!(
        commands.try_recv().is_err(),
        "an unknown project was started"
    );
}

#[test]
fn the_listener_answers_over_tcp_and_ends_when_dropped() {
    let (core, _commands) = empty_core();
    let listener =
        WakeListener::start(core, Box::new(|| Some("secret-key-123456".to_owned()))).unwrap();
    let port = listener.port();
    let mut stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port.0))).unwrap();
    stream
        .write_all(b"GET /__pendevo/status HTTP/1.1\r\nX-PenDevo-Proxy: wrong\r\n\r\n")
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 403 Forbidden\r\n"), "{answer}");
    assert!(answer.contains("Cache-Control: no-store"), "{answer}");
    drop(listener);
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        crate::ports::is_free(port),
        "the listener still holds its port"
    );
}

#[test]
fn the_start_page_is_self_contained() {
    // System fonts only, nothing loaded from elsewhere (design updates BL 8).
    for outside in ["http://", "https://", "@import", "url(", "src="] {
        assert!(!START_PAGE.contains(outside), "{outside}");
    }
    assert!(START_PAGE.contains("'Segoe UI'"));
    assert!(START_PAGE.contains("Consolas"));
    assert!(START_PAGE.contains("/__pendevo/"));
    assert!(START_PAGE.len() < 24 * 1024, "{}", START_PAGE.len());
    // Rows are updated in place, so a spinner keeps turning.
    assert!(START_PAGE.contains("function updateSteps"));
}
