//! The live reload channel of the wake listener with a real project in the snapshot (roadmap
//! 43.2, design updates BX 8): the script and the stream, their checks and refusals, the
//! stream's first lines and events, and the limit of open streams.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use super::Core;
use super::links::engine_tests::{add_project, engine, finish, project_index};
use crate::api::{Command, CoreHandle, Snapshot};
use crate::live::LiveHub;
use crate::ports::Port;
use crate::project::{JsEngine, JsRuntime, Runtime};
use crate::wake::{Answer, LIVE_SCRIPT_PATH, LIVE_STREAM_PATH, Request, WakeListener, answer};

/// The proxy key of these tests.
const KEY: Option<&str> = Some("secret-key-123456");

/// The header of a same-origin request with Fetch metadata.
const SAME_ORIGIN: &str = "Sec-Fetch-Site: same-origin\r\n";

/// Publishes a snapshot and returns a handle on it.
///
/// * `core` - the engine.
///
/// Returns the handle and the receiver of the commands it sends.
fn handle_of(core: &mut Core) -> (CoreHandle, Receiver<Command>) {
    core.publish();
    let published: Arc<Snapshot> = match core.slot.read() {
        Ok(guard) => Arc::clone(&guard),
        Err(poisoned) => Arc::clone(&poisoned.into_inner()),
    };
    let (sender, commands) = std::sync::mpsc::channel();
    (
        CoreHandle::new(sender, Arc::new(RwLock::new(published))),
        commands,
    )
}

/// An engine with the PHP project `shop`, live reload on or off, and a handle on its snapshot.
///
/// * `case` - names the engine's folder.
/// * `live_reload` - the project's switch.
/// * `port` - the project's backend port.
///
/// Returns the engine, the handle and the receiver of the commands it sends.
fn live_core(case: &str, live_reload: bool, port: u16) -> (Core, CoreHandle, Receiver<Command>) {
    let (mut core, _build) = engine(case);
    let shop = add_project(&mut core, "shop", &[], port);
    let index = project_index(&core, &shop);
    core.projects[index].project.behaviour.live_reload = live_reload;
    let (handle, commands) = handle_of(&mut core);
    (core, handle, commands)
}

/// A request of `shop` as the Web proxy sends it from a page on https.
///
/// * `method` - the method.
/// * `path` - the path.
/// * `extra` - more header lines, each ending in `\r\n`.
fn live_request(method: &str, path: &str, extra: &str) -> Request {
    let text = format!(
        "{method} {path} HTTP/1.1\r\nHost: shop.localhost\r\nX-PenDevo-Proxy: secret-key-123456\r\n\
         X-PenDevo-Project: shop\r\nX-PenDevo-Scheme: https\r\n{extra}\r\n"
    );
    Request::parse(text.as_bytes()).unwrap()
}

/// Asks the listener's answer for a request of `shop`.
///
/// * `handle` - the engine's handle.
/// * `hub` - the live reload hub.
/// * `method` - the method.
/// * `path` - the path.
/// * `extra` - more header lines, each ending in `\r\n`.
fn ask(handle: &CoreHandle, hub: &Arc<LiveHub>, method: &str, path: &str, extra: &str) -> Answer {
    answer(
        &live_request(method, path, extra),
        KEY,
        handle,
        hub,
        Duration::from_millis(1),
    )
}

#[test]
fn the_script_and_the_stream_are_answered_only_with_the_checks_of_the_channel() {
    let (core, handle, commands) = live_core("live-checks", true, 18_094);
    let hub = Arc::new(LiveHub::new());

    // The page script, which the browser asks for again on each load.
    let script = ask(&handle, &hub, "GET", LIVE_SCRIPT_PATH, SAME_ORIGIN);
    let Answer::Reply(reply) = &script else {
        panic!("the script was answered as a stream");
    };
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, crate::live::PAGE_SCRIPT);
    assert_eq!(reply.content_type, "text/javascript; charset=utf-8");
    assert_eq!(reply.cache_control, "no-cache");

    // The stream.
    let stream = ask(&handle, &hub, "GET", LIVE_STREAM_PATH, SAME_ORIGIN);
    assert!(matches!(stream, Answer::Stream(_)), "{stream:?}");
    assert_eq!(hub.connected("shop"), 1);
    drop(stream);
    assert_eq!(hub.connected("shop"), 0);

    // Refused: a wrong or unknown key, a share tunnel, another site, another method.
    for path in [LIVE_SCRIPT_PATH, LIVE_STREAM_PATH] {
        let wrong_key = Request::parse(
            format!(
                "GET {path} HTTP/1.1\r\nHost: shop.localhost\r\nX-PenDevo-Proxy: secret-key-654321\r\n\
                 X-PenDevo-Project: shop\r\n{SAME_ORIGIN}\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
        let wait = Duration::from_millis(1);
        assert_eq!(
            answer(&wrong_key, KEY, &handle, &hub, wait).status(),
            403,
            "{path}"
        );
        let right = live_request("GET", path, SAME_ORIGIN);
        assert_eq!(
            answer(&right, None, &handle, &hub, wait).status(),
            403,
            "{path} without a known key"
        );
        for tunnel in ["Cf-Ray: 8f1\r\n", "CF-Connecting-IP: 203.0.113.7\r\n"] {
            let headers = format!("{SAME_ORIGIN}{tunnel}");
            assert_eq!(
                ask(&handle, &hub, "GET", path, &headers).status(),
                403,
                "{path} {tunnel}"
            );
        }
        let cross = "Sec-Fetch-Site: cross-site\r\n";
        assert_eq!(
            ask(&handle, &hub, "GET", path, cross).status(),
            403,
            "{path}"
        );
        let evil = "Origin: https://evil.localhost\r\n";
        assert_eq!(
            ask(&handle, &hub, "GET", path, evil).status(),
            403,
            "{path} from another origin"
        );
        assert_eq!(
            ask(&handle, &hub, "POST", path, SAME_ORIGIN).status(),
            405,
            "{path}"
        );
    }
    assert_eq!(hub.open_streams(), 0, "a refused request opened a stream");

    // Without Fetch metadata and without Origin (plain http on a .test suffix): its own host
    // only.
    assert_eq!(
        ask(&handle, &hub, "GET", LIVE_SCRIPT_PATH, "").status(),
        200
    );
    let own = ask(&handle, &hub, "GET", LIVE_STREAM_PATH, "");
    assert!(matches!(own, Answer::Stream(_)), "{own:?}");
    drop(own);
    let other_host = Request::parse(
        format!(
            "GET {LIVE_STREAM_PATH} HTTP/1.1\r\nHost: blog.localhost\r\n\
             X-PenDevo-Proxy: secret-key-123456\r\nX-PenDevo-Project: shop\r\n\r\n"
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        answer(&other_host, KEY, &handle, &hub, Duration::from_millis(1)).status(),
        403
    );
    assert!(commands.try_recv().is_err(), "live reload sent a command");
    finish(core);
}

#[test]
fn a_project_with_the_switch_off_or_not_on_php_has_no_live_reload() {
    let hub = Arc::new(LiveHub::new());

    let (core, off, _commands) = live_core("live-off", false, 18_095);
    for path in [LIVE_SCRIPT_PATH, LIVE_STREAM_PATH] {
        assert_eq!(
            ask(&off, &hub, "GET", path, SAME_ORIGIN).status(),
            404,
            "{path}"
        );
    }
    finish(core);

    let (mut core, _build) = engine("live-node");
    let shop = add_project(&mut core, "shop", &[], 18_096);
    let index = project_index(&core, &shop);
    core.projects[index].project.behaviour.live_reload = true;
    core.projects[index].project.runtime = Runtime::Js(JsRuntime {
        engine: JsEngine::Node,
        version: "22.12.0".to_owned(),
        app_port: Port(18_096),
    });
    let (node, _commands) = handle_of(&mut core);
    for path in [LIVE_SCRIPT_PATH, LIVE_STREAM_PATH] {
        assert_eq!(
            ask(&node, &hub, "GET", path, SAME_ORIGIN).status(),
            404,
            "{path}"
        );
    }
    assert_eq!(hub.open_streams(), 0);
    finish(core);
}

#[test]
fn one_stream_more_than_the_limit_is_refused_until_one_closes() {
    let (core, handle, _commands) = live_core("live-cap", true, 18_097);
    let hub = Arc::new(LiveHub::with_limit(2));
    let first = ask(&handle, &hub, "GET", LIVE_STREAM_PATH, SAME_ORIGIN);
    let second = ask(&handle, &hub, "GET", LIVE_STREAM_PATH, SAME_ORIGIN);
    assert!(matches!(first, Answer::Stream(_)));
    assert!(matches!(second, Answer::Stream(_)));
    let refused = ask(&handle, &hub, "GET", LIVE_STREAM_PATH, SAME_ORIGIN);
    assert_eq!(refused.status(), 503);
    assert!(refused.body().contains("too many"), "{}", refused.body());
    drop(first);
    let again = ask(&handle, &hub, "GET", LIVE_STREAM_PATH, SAME_ORIGIN);
    assert!(matches!(again, Answer::Stream(_)));
    drop(second);
    drop(again);
    finish(core);
}

/// Reads from a connection until a text arrived, it closed, or 5 s passed.
///
/// * `stream` - the connection, with a short read timeout.
/// * `received` - what was read so far; read bytes are added.
/// * `wanted` - the text to wait for.
///
/// Returns `true` when the text arrived.
fn read_until(stream: &mut TcpStream, received: &mut Vec<u8>, wanted: &str) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if String::from_utf8_lossy(received).contains(wanted) {
            return true;
        }
        let mut buffer = [0_u8; 1024];
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => received.extend_from_slice(&buffer[..read]),
            Err(_) => {}
        }
    }
    String::from_utf8_lossy(received).contains(wanted)
}

/// Waits until a project has a number of open streams, at most 5 s.
///
/// * `hub` - the hub.
/// * `project` - the project.
/// * `count` - the number.
fn wait_for_connected(hub: &LiveHub, project: &str, count: usize) {
    let started = Instant::now();
    while hub.connected(project) != count && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits until no stream is open over all projects, at most 5 s. Closing the hub forgets a
/// project's streams at once, but each stays counted until its thread has ended.
///
/// * `hub` - the hub.
fn wait_for_no_open_streams(hub: &LiveHub) {
    let started = Instant::now();
    while hub.open_streams() != 0 && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_listener_keeps_a_stream_open_and_passes_on_each_event() {
    let (core, handle, _commands) = live_core("live-stream", true, 18_098);
    let hub = Arc::new(LiveHub::new());
    let run = hub.begin_run("shop");
    let listener = WakeListener::start(
        handle,
        Box::new(|| Some("secret-key-123456".to_owned())),
        Arc::clone(&hub),
    )
    .unwrap();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, listener.port().0));
    let request = |path: &str| {
        format!(
            "GET {path} HTTP/1.1\r\nHost: shop.localhost\r\nX-PenDevo-Proxy: secret-key-123456\r\n\
             X-PenDevo-Project: shop\r\n{SAME_ORIGIN}\r\n"
        )
    };

    // The script over TCP, with its headers.
    let mut script = TcpStream::connect(address).unwrap();
    script
        .write_all(request(LIVE_SCRIPT_PATH).as_bytes())
        .unwrap();
    let mut answered = String::new();
    script.read_to_string(&mut answered).unwrap();
    assert!(answered.starts_with("HTTP/1.1 200 OK\r\n"), "{answered}");
    for header in [
        "Content-Type: text/javascript; charset=utf-8\r\n",
        "Cache-Control: no-cache\r\n",
        "X-Content-Type-Options: nosniff\r\n",
    ] {
        assert!(answered.contains(header), "{header}");
    }
    assert!(answered.ends_with(crate::live::PAGE_SCRIPT));

    // The stream's first lines: the head, the retry and a hello with the current run.
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    stream
        .write_all(request(LIVE_STREAM_PATH).as_bytes())
        .unwrap();
    let mut received = Vec::new();
    let hello = format!("event: hello\ndata: {{\"run\":\"{run}\"}}\n\n");
    assert!(read_until(&mut stream, &mut received, &hello));
    let text = String::from_utf8_lossy(&received).into_owned();
    assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text}");
    assert!(
        text.contains("Content-Type: text/event-stream; charset=utf-8\r\n"),
        "{text}"
    );
    assert!(text.contains("Cache-Control: no-store\r\n"), "{text}");
    assert!(!text.contains("Content-Length"), "{text}");
    assert!(
        text.contains("\r\n\r\nretry: 2000\n\nevent: hello\n"),
        "{text}"
    );
    wait_for_connected(&hub, "shop", 1);
    assert_eq!(hub.connected("shop"), 1);

    // Each event as it comes: the project stops, a batch, and the switch off ends the stream.
    hub.end_run("shop");
    let stopped = "event: hello\ndata: {\"run\":\"\"}\n\n";
    assert!(read_until(&mut stream, &mut received, stopped));
    hub.publish_change("shop", vec!["/css/site.css".to_owned()], false);
    let change = "event: change\ndata: {\"css\":[\"/css/site.css\"],\"reload\":false}\n\n";
    assert!(read_until(&mut stream, &mut received, change));
    hub.publish_off("shop");
    assert!(read_until(&mut stream, &mut received, "event: off\n"));
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut rest = Vec::new();
    let _ = stream.read_to_end(&mut rest);
    wait_for_connected(&hub, "shop", 0);
    assert_eq!(hub.connected("shop"), 0, "the stream did not end after off");

    // Closing the listener ends an open stream.
    let mut second = TcpStream::connect(address).unwrap();
    second
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    second
        .write_all(request(LIVE_STREAM_PATH).as_bytes())
        .unwrap();
    let mut opened = Vec::new();
    assert!(read_until(&mut second, &mut opened, "event: hello"));
    drop(listener);
    second
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let _ = second.read_to_end(&mut opened);
    wait_for_connected(&hub, "shop", 0);
    wait_for_no_open_streams(&hub);
    assert_eq!(hub.open_streams(), 0, "a stream outlived the listener");
    finish(core);
}
