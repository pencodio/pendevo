//! Real test of roadmap 40.3 (design updates BL): a stopped PHP project opened through the Web
//! proxy gets the start page, the page's start request starts it through the engine, and the
//! project then answers on its domain; the start page shows in under a second and its own
//! address answers at once (roadmap 40.6). Uses the test ports (proxy 18000, HTTPS 18443), never
//! the owner's 80, 443 or 8025.

use std::time::{Duration, Instant};

use pendevo_core::api::{Command, ProjectStatus};
use pendevo_core::ports::Port;
use pendevo_core::project::ProjectId;
use pendevo_core::settings::WebServerKind;

use crate::common::{
    TestEngine, blank_project, http_raw, php_runtime, root, setup, wait_for_free_port,
    wait_for_snapshot, web_server,
};
use crate::real_share::project_view;

/// The proxy's test port.
const PROXY_PORT: Port = Port(18000);

/// Sends one request to the proxy for the project's domain.
///
/// * `method` - GET or POST.
/// * `path` - the path.
/// * `headers` - more header lines, each ending in `\r\n`.
fn ask(method: &str, path: &str, headers: &str) -> String {
    http_raw(
        PROXY_PORT,
        &format!(
            "{method} {path} HTTP/1.1\r\nHost: wake-php.localhost\r\nConnection: close\r\n\
             Content-Length: 0\r\n{headers}\r\n"
        ),
    )
}

/// Returns the status code of a raw answer.
///
/// * `answer` - the whole answer.
fn status_of(answer: &str) -> u16 {
    answer
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_default()
}

#[test]
#[ignore = "starts a real Web proxy and a PHP project through the engine"]
fn a_stopped_project_starts_when_its_page_is_loaded() {
    let setup = setup(&[]);
    let paths = setup.paths.clone();
    let name = "wake-php";
    let folder = root().join("www").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("index.php"), "<?php echo 'woke up';\n").unwrap();
    let runtime = php_runtime(
        &setup.php.version,
        web_server(&setup, WebServerKind::Nginx),
        (18195, 19196),
        2,
    );
    let mut project = blank_project(name, &folder, runtime);
    // Short, so the silent backend below times out quickly.
    project.proxy_read_timeout_secs = 1;
    pendevo_core::project::save(paths.data(), &project).unwrap();
    let mut settings = pendevo_core::settings::Settings::load(paths.data()).unwrap();
    settings.proxy.port = PROXY_PORT;
    settings.proxy.https_port = Port(18443);
    settings.proxy.start_on_open = true;
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();

    let core = TestEngine::start(paths.clone());
    wait_for_snapshot(
        &core,
        "the Web proxy",
        Duration::from_secs(60),
        &|snapshot| snapshot.proxy.state == pendevo_core::api::ProcessState::Running,
    );
    let id = ProjectId::new(name).unwrap();
    let snapshot = core.snapshot();
    let view = project_view(&snapshot, name).unwrap();
    assert_eq!(view.status, ProjectStatus::Stopped);

    // The start page's own address (roadmap 40.6) answers at once from the file and never
    // connects to the project's port: a listener on that port sees no connection.
    let backend = std::net::TcpListener::bind(("127.0.0.1", view.project.backend_port().0))
        .expect("the stopped project's port is free");
    backend.set_nonblocking(true).unwrap();
    let asked = Instant::now();
    let starting = ask(
        "GET",
        pendevo_core::wake::STARTING_PATH,
        "Sec-Fetch-Mode: navigate\r\n",
    );
    let starting_time = asked.elapsed();
    println!("/__pendevo/starting answered in {starting_time:?}");
    assert_eq!(status_of(&starting), 200, "{starting}");
    assert!(starting.contains("var STARTING_PATH"), "{starting}");
    assert!(starting.contains("Content-Type: text/html"), "{starting}");
    assert!(starting.contains("Cache-Control: no-store"), "{starting}");
    assert!(
        starting.contains("X-PenDevo-Fallback: start page"),
        "{starting}"
    );
    assert!(
        starting_time < Duration::from_millis(500),
        "{starting_time:?}"
    );
    assert!(
        matches!(backend.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "the start page's address connected to the project's port"
    );
    // A backend that takes the connection and never answers (the listener does not accept,
    // so the connection waits in its queue) keeps nginx's 504 after the 1 s read timeout: a
    // page load gets no start page.
    let asked = Instant::now();
    let silent = ask("GET", "/", "Sec-Fetch-Mode: navigate\r\n");
    let silent_time = asked.elapsed();
    println!(
        "a page load of a silent backend got {} in {silent_time:?}",
        status_of(&silent)
    );
    assert_eq!(status_of(&silent), 504, "{silent}");
    assert!(!silent.contains("__pendevo"), "{silent}");
    assert!(!silent.contains("X-PenDevo-Fallback"), "{silent}");
    assert!(silent_time >= Duration::from_millis(900), "{silent_time:?}");
    drop(backend);

    // Images, fetch and websockets keep a plain 502 and start nothing, also after the 504 of
    // the 300 ms connect timeout.
    let plain = ask("GET", "/", "Sec-Fetch-Mode: no-cors\r\n");
    assert_eq!(status_of(&plain), 502, "{plain}");
    assert!(!plain.contains("__pendevo"), "{plain}");
    // A page load gets the start page, in well under the ~2 s Windows takes to refuse a
    // connect to a closed port (roadmap 40.6): 502 when refused in time, else 504.
    let asked = Instant::now();
    let page = ask("GET", "/some/page?x=1", "Sec-Fetch-Mode: navigate\r\n");
    let page_time = asked.elapsed();
    println!("a page load of the stopped project got the start page in {page_time:?}");
    assert!(matches!(status_of(&page), 502 | 504), "{page}");
    assert!(page.contains("/__pendevo/"), "{page}");
    assert!(page.contains("Cache-Control: no-store"), "{page}");
    assert!(page.contains("X-PenDevo-Fallback: start page"), "{page}");
    assert!(page_time < Duration::from_secs(1), "{page_time:?}");
    let post_load = ask("POST", "/", "Sec-Fetch-Mode: navigate\r\n");
    assert!(
        !post_load.contains("__pendevo"),
        "a form post got the start page"
    );
    // Plain http on another suffix sends no Sec-Fetch headers (design updates BL 13): a GET
    // that accepts HTML and is no websocket is a page load.
    let html_accept = "Accept: text/html,application/xhtml+xml,*/*;q=0.8\r\n";
    let plain_page = ask("GET", "/", html_accept);
    assert!(plain_page.contains("/__pendevo/"), "{plain_page}");
    let plain_socket = ask(
        "GET",
        "/",
        &format!("{html_accept}Upgrade: websocket\r\nConnection: Upgrade\r\n"),
    );
    assert!(!plain_socket.contains("__pendevo"), "{plain_socket}");
    let plain_image = ask("GET", "/logo.png", "Accept: image/avif,image/*\r\n");
    assert!(!plain_image.contains("__pendevo"), "{plain_image}");
    let fetch_html = ask(
        "GET",
        "/",
        &format!("{html_accept}Sec-Fetch-Mode: cors\r\n"),
    );
    assert!(
        !fetch_html.contains("__pendevo"),
        "a fetch with Fetch metadata got the start page"
    );
    // Without Fetch metadata the status needs the project's host, a start its own Origin.
    let plain_status = ask("GET", "/__pendevo/status", "");
    assert_eq!(status_of(&plain_status), 200, "{plain_status}");
    let other_origin = ask(
        "POST",
        "/__pendevo/start",
        "Origin: http://evil.localhost:18000\r\n",
    );
    assert_eq!(status_of(&other_origin), 403, "{other_origin}");
    let no_origin = ask("POST", "/__pendevo/start", "");
    assert_eq!(status_of(&no_origin), 403, "{no_origin}");

    // Not same-origin, through a tunnel, or a forged key: refused, nothing starts.
    let cross = ask("POST", "/__pendevo/start", "Sec-Fetch-Site: cross-site\r\n");
    assert_eq!(status_of(&cross), 403, "{cross}");
    let tunnel = ask(
        "POST",
        "/__pendevo/start",
        "Sec-Fetch-Site: same-origin\r\nCf-Ray: 8f1\r\n",
    );
    assert_eq!(status_of(&tunnel), 403, "{tunnel}");
    std::thread::sleep(Duration::from_secs(1));
    let snapshot = core.snapshot();
    assert_eq!(
        project_view(&snapshot, name).unwrap().status,
        ProjectStatus::Stopped,
        "a refused request started the project"
    );

    // The start page's own request: the proxy adds the key, the engine starts the project.
    let started = ask(
        "POST",
        "/__pendevo/start",
        "Sec-Fetch-Site: same-origin\r\nX-PenDevo-Proxy: forged\r\n",
    );
    assert_eq!(status_of(&started), 200, "{started}");
    assert!(started.contains("\"parts\":["), "{started}");
    assert!(started.contains("\"key\":\"open\""), "{started}");

    let begun = Instant::now();
    let mut last = String::new();
    while begun.elapsed() < Duration::from_secs(90) {
        last = ask(
            "GET",
            "/__pendevo/status",
            "Sec-Fetch-Site: same-origin\r\n",
        );
        if last.contains("\"state\":\"ready\"") || last.contains("\"state\":\"failed\"") {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    println!("{last}");
    assert!(last.contains("\"state\":\"ready\""), "{last}");
    let snapshot = core.snapshot();
    assert_eq!(
        project_view(&snapshot, name).unwrap().status,
        ProjectStatus::Running
    );

    // The page now loads the project itself.
    let project_page = ask("GET", "/", "Sec-Fetch-Mode: navigate\r\n");
    assert_eq!(status_of(&project_page), 200, "{project_page}");
    assert!(project_page.contains("woke up"), "{project_page}");

    // A second start of a running project changes nothing.
    let again = ask(
        "POST",
        "/__pendevo/start",
        "Sec-Fetch-Site: same-origin\r\n",
    );
    assert!(again.contains("\"state\":\"ready\""), "{again}");
    // The proxy names the scheme, so the page's own Origin on plain http is accepted. `ask`
    // sends `Host` without the port, so the Origin has none either.
    let own_origin = ask(
        "POST",
        "/__pendevo/start",
        "Origin: http://wake-php.localhost\r\n",
    );
    assert!(own_origin.contains("\"state\":\"ready\""), "{own_origin}");

    core.send(Command::StopProject(id));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(30), &|snapshot| {
        project_view(snapshot, name).is_some_and(|view| view.status == ProjectStatus::Stopped)
    });
    drop(core);
    wait_for_free_port(PROXY_PORT, Duration::from_secs(60));
    let _ = std::fs::remove_dir_all(paths.data().join("projects").join(name));
}
