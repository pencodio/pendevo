//! Roadmap 43.7 (design updates BX): live reload of a PHP project in headless Edge, for real.
//! The engine runs the project (Nginx, its page made with `ob_gzhandler` and two stylesheets),
//! the Web proxy on the test port 18000 with the `.test` suffix, the wake listener, the live
//! reload hub and the folder watch. Edge is driven through the DevTools protocol by
//! `tests/assets/live-reload-check.js` while this test changes the project's files:
//! - over HTTPS: a CSS change swaps in without a navigation and the page mark stays; a PHP
//!   change reloads once; five CSS files and one PHP file written together give one reload;
//!   three CSS files give one update; two tabs both update over one stream; Stop leaves the
//!   pages waiting (no start page, the project stays stopped) and Start reloads them once;
//! - on plain HTTP with the `.test` suffix (Edge's host resolver rules): a CSS swap and a PHP
//!   reload, without Fetch metadata;
//! - a page with an inline `<style>` made from `css/inline.css` (as WordPress inlines small
//!   theme stylesheets): a change of that file reloads it once, and a change of its linked
//!   stylesheet still swaps in without a reload;
//! - a swapped stylesheet keeps its query text and gets only `pdv` added or replaced
//!   (`?ver=1&pdv=`, `?abc&pdv=`);
//! - a request with a share route's host (a real quick tunnel) and `Cf-Ray` gets no script and
//!   no stream;
//! - switching live reload off sends `event: off`, and the next load has no script.
//!
//! The engine serves HTTPS only with a CA that Windows trusts, which needs the owner's click.
//! So the HTTPS pages go through a second Web proxy (HTTP 18040, HTTPS 18443) with a test CA,
//! the engine's proxy key and the engine's wake listener: the stream, the hub and the watch
//! are the engine's own. Downloads PHP, Nginx, Node.js and cloudflared once.
//!
//! Run with `cargo test -p pendevo-core --test all real_live_reload:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pendevo_core::api::{
    Command, LiveState, LiveView, ProcessState, ProjectStatus, Save, ShareRequest, Snapshot,
};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::certs::{Authority, DEFAULT_CERT, ensure_project_cert};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn_with_input};
use pendevo_core::ports::Port;
use pendevo_core::process::state::StateKind;
use pendevo_core::project::{Project, ProjectId};
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::services::proxy::ProxyFolders;
use pendevo_core::settings::{Settings, WebServerKind};

use crate::common::{
    TestEngine, blank_project, clock, edge, http_raw, php_runtime, release, root, setup,
    wait_for_free_port, wait_for_snapshot, web_server,
};
use crate::real_https::CaCleanup;
use crate::real_share::project_view;

/// The engine's Web proxy port.
const PROXY_PORT: Port = Port(18000);

/// The test port for HTTPS, served by the second proxy.
const HTTPS_PORT: Port = Port(18443);

/// The second proxy's plain HTTP port (it needs one; the test does not use it).
const SECOND_PROXY_PORT: Port = Port(18040);

/// The project's name.
const NAME: &str = "live-php";

/// The project's domain on the `.test` suffix.
const DOMAIN: &str = "live-php.test";

/// The page over HTTPS, on the domain's `.localhost` twin, which Edge resolves by itself.
const HTTPS_PAGE: &str = "https://live-php.localhost:18443/";

/// The page on plain HTTP and the `.test` suffix, which Edge resolves by its host rules.
const PLAIN_PAGE: &str = "http://live-php.test:18000/";

/// Edge's host resolver rules for `.test` names.
const RESOLVER_RULES: &str = "MAP *.test 127.0.0.1";

/// The page: three stylesheets (one with a WordPress-like `?ver=`, one with a bare Joomla-like
/// hash), its output through `ob_gzhandler` (compressed when the request allows it), and a
/// text from `inc.php`.
const INDEX_PHP: &str = "<?php ob_start('ob_gzhandler'); ?>\n<!doctype html>\n<html><head><title>live</title>\n<link rel=\"stylesheet\" href=\"/css/site.css?ver=1\">\n<link rel=\"stylesheet\" href=\"/css/other.css?abc\">\n<link rel=\"stylesheet\" href=\"/css/extra1.css\">\n</head><body><div id=\"a\">A</div><div id=\"b\">B</div><p id=\"text\"><?php include __DIR__ . '/inc.php'; ?></p></body></html>\n";

/// A page that puts css/inline.css inline in a `<style>`, as WordPress 6 does with small theme
/// stylesheets, and links css/site.css.
const INLINE_PHP: &str = "<!doctype html>\n<html><head><title>inline</title>\n<link rel=\"stylesheet\" href=\"/css/site.css?ver=1\">\n<style id=\"theme-inline-css\"><?php readfile(__DIR__ . '/css/inline.css'); ?></style>\n</head><body><div id=\"a\">A</div><div id=\"c\">C</div></body></html>\n";

/// The inline page on plain HTTP.
const PLAIN_INLINE_PAGE: &str = "http://live-php.test:18000/inline.php";

/// The longest wait for a change to reach a page.
const CHANGE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long the test watches a page after an update, so a second update would show.
const SETTLE: Duration = Duration::from_secs(3);

/// Stops a proxy when the test ends, also when it fails.
struct ProxyGuard(ProxyServer);

impl Drop for ProxyGuard {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// What the live reload script of a page reports (`window.__pendevoLive`).
#[derive(Debug, Clone, Default)]
struct PageLive {
    /// The change batches that swapped stylesheets.
    updates: u64,
    /// The run id the page keeps.
    run: String,
    /// Whether this tab holds the stream its origin's tabs share.
    leading: bool,
}

/// What a tab's page shows and what the tab did, from live-reload-check.js.
#[derive(Debug, Clone, Default)]
struct TabState {
    /// The page's address.
    url: String,
    /// Main-frame navigations since the tab opened.
    navigations: u64,
    /// The test's mark in the page's script state; a reload loses it.
    mark: Option<String>,
    /// The live reload script's state; `None` when the page has no script.
    live: Option<PageLive>,
    /// How many `<script src="/__pendevo/live.js">` the page has.
    scripts: u64,
    /// The colour of `#a` (set by site.css).
    color_a: String,
    /// The colour of `#b` (set by other.css).
    color_b: String,
    /// The colour of `#c` (set by the inline css/inline.css).
    color_c: String,
    /// The text from inc.php.
    text: String,
    /// The tab's requests of the live reload stream.
    streams: u64,
    /// Every request the tab made.
    requests: Vec<String>,
    /// The page's console lines.
    console: Vec<String>,
}

impl TabState {
    /// Reads a state from the script's answer.
    ///
    /// * `value` - the answer.
    ///
    /// Returns the state.
    fn from_json(value: &serde_json::Value) -> TabState {
        let live = if value["live"].is_object() {
            Some(PageLive {
                updates: value["live"]["updates"].as_u64().unwrap_or_default(),
                run: value["live"]["run"].as_str().unwrap_or_default().to_owned(),
                leading: value["live"]["leading"].as_bool().unwrap_or_default(),
            })
        } else {
            None
        };
        TabState {
            url: text_of(value, "url"),
            navigations: value["navigations"].as_u64().unwrap_or_default(),
            mark: value["mark"].as_str().map(str::to_owned),
            live,
            scripts: value["scripts"].as_u64().unwrap_or_default(),
            color_a: text_of(value, "colorA"),
            color_b: text_of(value, "colorB"),
            color_c: text_of(value, "colorC"),
            text: text_of(value, "text"),
            streams: value["streams"].as_u64().unwrap_or_default(),
            requests: crate::common::strings(value, "requests"),
            console: crate::common::strings(value, "console"),
        }
    }

    /// Returns the run id the page keeps, empty without a script.
    fn run(&self) -> String {
        self.live
            .as_ref()
            .map(|live| live.run.clone())
            .unwrap_or_default()
    }

    /// Returns the change batches that swapped stylesheets, 0 without a script.
    fn updates(&self) -> u64 {
        self.live
            .as_ref()
            .map(|live| live.updates)
            .unwrap_or_default()
    }

    /// Returns whether the tab holds its origin's shared stream.
    fn leading(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.leading)
    }

    /// Returns the requests whose address contains a text.
    ///
    /// * `part` - the text.
    fn requests_with(&self, part: &str) -> Vec<String> {
        self.requests
            .iter()
            .filter(|url| url.contains(part))
            .cloned()
            .collect()
    }
}

/// Returns a text field of a JSON object, empty when it is missing or not a text.
///
/// * `value` - the object.
/// * `key` - the field.
fn text_of(value: &serde_json::Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

/// Headless Edge driven by live-reload-check.js, in a job: dropping it ends Node and Edge.
struct EdgeDriver {
    job: Job,
    input: std::fs::File,
    log: PathBuf,
    /// How far the log has been read.
    read_to: u64,
    /// Read text after the last whole line.
    pending: String,
    /// The lines read so far that are not answers yet asked for.
    lines: Vec<String>,
    next_id: u64,
}

impl EdgeDriver {
    /// Starts Node with the driver script, which starts headless Edge.
    ///
    /// * `node` - `node.exe`.
    ///
    /// Returns the driver once Edge is ready.
    fn start(node: &Path) -> EdgeDriver {
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("assets")
            .join("live-reload-check.js");
        let work = root().join("live-reload-browser");
        std::fs::create_dir_all(&work).unwrap();
        let log = work.join("driver.log");
        let _ = std::fs::remove_file(&log);
        let job = Job::new().unwrap();
        let environment: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        let (child, input) = spawn_with_input(&SpawnRequest {
            program: node.to_path_buf(),
            command_line: CommandLine::Arguments(vec![
                script.into_os_string(),
                edge().into_os_string(),
                work.join("profile").into_os_string(),
                RESOLVER_RULES.into(),
            ]),
            working_dir: work,
            environment,
            output_log: Some(log.clone()),
            job: &job,
            window: Window::Hidden,
        })
        .unwrap();
        println!("live-reload-check.js started, pid {}", child.pid());
        let mut driver = EdgeDriver {
            job,
            input,
            log,
            read_to: 0,
            pending: String::new(),
            lines: Vec::new(),
            next_id: 0,
        };
        driver.wait_for_line("READY", Duration::from_secs(60));
        driver
    }

    /// Reads the lines the script wrote since the last read.
    fn read_lines(&mut self) {
        let Ok(mut file) = std::fs::File::open(&self.log) else {
            return;
        };
        if file.seek(SeekFrom::Start(self.read_to)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return;
        }
        self.read_to += bytes.len() as u64;
        self.pending.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(end) = self.pending.find('\n') {
            let line = self.pending[..end].trim_end().to_owned();
            self.pending = self.pending[end + 1..].to_owned();
            if line.starts_with("FATAL") {
                panic!("live-reload-check.js failed: {line}");
            }
            self.lines.push(line);
        }
    }

    /// Waits for a line that starts with a text and takes it.
    ///
    /// * `start` - the text.
    /// * `timeout` - how long to wait.
    ///
    /// Returns the line.
    fn wait_for_line(&mut self, start: &str, timeout: Duration) -> String {
        let begun = Instant::now();
        loop {
            self.read_lines();
            if let Some(index) = self.lines.iter().position(|line| line.starts_with(start)) {
                return self.lines.remove(index);
            }
            if begun.elapsed() > timeout {
                panic!(
                    "live-reload-check.js wrote no {start:?} in {timeout:?}; it wrote:\n{}",
                    self.lines.join("\n")
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Sends a command and waits for its answer.
    ///
    /// * `command` - the command and its arguments, such as `state one`.
    ///
    /// Returns the answer; an answer with an error stops the test.
    fn ask(&mut self, command: &str) -> serde_json::Value {
        self.next_id += 1;
        let id = self.next_id;
        self.input
            .write_all(format!("{id} {command}\n").as_bytes())
            .unwrap();
        self.input.flush().unwrap();
        let line = self.wait_for_line(&format!("ANSWER {id} "), Duration::from_secs(120));
        let json = &line[format!("ANSWER {id} ").len()..];
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        if let Some(error) = value["error"].as_str() {
            panic!("{command}: {error}");
        }
        value
    }

    /// Opens a page in a new tab and waits for its load event.
    ///
    /// * `tab` - the tab's name.
    /// * `url` - the page.
    ///
    /// Returns the tab's state.
    fn open(&mut self, tab: &str, url: &str) -> TabState {
        let value = self.ask(&format!("open {tab} {url}"));
        assert_eq!(value["loaded"].as_bool(), Some(true), "{url}: {value}");
        TabState::from_json(&value)
    }

    /// Loads a page in a tab again and waits for its load event.
    ///
    /// * `tab` - the tab's name.
    /// * `url` - the page.
    ///
    /// Returns the tab's state.
    fn navigate(&mut self, tab: &str, url: &str) -> TabState {
        let value = self.ask(&format!("navigate {tab} {url}"));
        assert_eq!(value["loaded"].as_bool(), Some(true), "{url}: {value}");
        TabState::from_json(&value)
    }

    /// Sets the test's mark in a tab's page.
    ///
    /// * `tab` - the tab's name.
    ///
    /// Returns the tab's state.
    fn mark(&mut self, tab: &str) -> TabState {
        TabState::from_json(&self.ask(&format!("mark {tab}")))
    }

    /// Reads a tab's state.
    ///
    /// * `tab` - the tab's name.
    fn state(&mut self, tab: &str) -> TabState {
        TabState::from_json(&self.ask(&format!("state {tab}")))
    }

    /// Closes a tab.
    ///
    /// * `tab` - the tab's name.
    fn close(&mut self, tab: &str) {
        self.ask(&format!("close {tab}"));
    }

    /// Waits until a tab's state passes a check, and stops the test with the last state when
    /// the time is up.
    ///
    /// * `tab` - the tab's name.
    /// * `what` - what is awaited, for the panic message.
    /// * `timeout` - how long to wait.
    /// * `check` - what the state must show.
    ///
    /// Returns the first state that passes.
    fn wait_for(
        &mut self,
        tab: &str,
        what: &str,
        timeout: Duration,
        check: &dyn Fn(&TabState) -> bool,
    ) -> TabState {
        let begun = Instant::now();
        loop {
            let state = self.state(tab);
            if check(&state) {
                return state;
            }
            if begun.elapsed() > timeout {
                panic!(
                    "tab {tab}: timed out after {timeout:?} waiting for {what}; console {:?}; state {state:?}",
                    state.console
                );
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

impl Drop for EdgeDriver {
    fn drop(&mut self) {
        self.next_id += 1;
        let _ = self
            .input
            .write_all(format!("{} quit\n", self.next_id).as_bytes());
        let _ = self.input.flush();
        if !matches!(self.job.wait_until_empty(Duration::from_secs(10)), Ok(true)) {
            let _ = self.job.terminate(1);
            let _ = self.job.wait_until_empty(Duration::from_secs(10));
        }
    }
}

/// Writes the project's files: the page, the inline page, inc.php, the three stylesheets the
/// page links, two more no page links, and the stylesheet the inline page puts inline.
///
/// * `folder` - the project folder.
fn write_project_files(folder: &Path) {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder.join("css")).unwrap();
    std::fs::write(folder.join("index.php"), INDEX_PHP).unwrap();
    std::fs::write(folder.join("inline.php"), INLINE_PHP).unwrap();
    write_text(folder, "version 1");
    write_site_css(folder, 10);
    write_other_css(folder, 20);
    write_inline_css(folder, 30);
    for extra in 1..=3 {
        write_extra_css(folder, extra, 0);
    }
}

/// Writes inc.php with the text the page shows.
///
/// * `folder` - the project folder.
/// * `text` - the text.
fn write_text(folder: &Path, text: &str) {
    std::fs::write(folder.join("inc.php"), format!("<?php echo '{text}';\n")).unwrap();
}

/// Writes css/site.css, which colours `#a` rgb(red, 0, 0).
///
/// * `folder` - the project folder.
/// * `red` - the red part.
fn write_site_css(folder: &Path, red: u8) {
    std::fs::write(
        folder.join("css").join("site.css"),
        format!("#a {{ color: rgb({red}, 0, 0); }}\n"),
    )
    .unwrap();
}

/// Writes css/other.css, which colours `#b` rgb(red, 0, 0).
///
/// * `folder` - the project folder.
/// * `red` - the red part.
fn write_other_css(folder: &Path, red: u8) {
    std::fs::write(
        folder.join("css").join("other.css"),
        format!("#b {{ color: rgb({red}, 0, 0); }}\n"),
    )
    .unwrap();
}

/// Writes css/inline.css, which colours `#c` rgb(red, 0, 0) and which inline.php puts inline.
///
/// * `folder` - the project folder.
/// * `red` - the red part.
fn write_inline_css(folder: &Path, red: u8) {
    std::fs::write(
        folder.join("css").join("inline.css"),
        format!("#c {{ color: rgb({red}, 0, 0); }}\n"),
    )
    .unwrap();
}

/// Returns the last request of a stylesheet whose address contains a text.
///
/// * `state` - the tab's state.
/// * `part` - the text, such as `/css/site.css`.
///
/// Returns the address; the test stops when there is none.
fn last_request(state: &TabState, part: &str) -> String {
    state
        .requests_with(part)
        .last()
        .cloned()
        .unwrap_or_else(|| panic!("no request of {part}"))
}

/// Checks that a swapped stylesheet's address is its original address with only `pdv` added:
/// `<path>?<query>&pdv=<digits>` (or `<path>?pdv=<digits>` without a query), `pdv` once.
///
/// * `url` - the swapped address.
/// * `original` - the address the page links, such as `/css/site.css?ver=1`.
fn assert_swapped_address(url: &str, original: &str) {
    let marker = if original.contains('?') {
        format!("{original}&pdv=")
    } else {
        format!("{original}?pdv=")
    };
    let at = url
        .find(&marker)
        .unwrap_or_else(|| panic!("the swapped address {url} does not keep {original}"));
    let rest = &url[at + marker.len()..];
    assert!(
        !rest.is_empty() && rest.chars().all(|character| character.is_ascii_digit()),
        "the swapped address {url} has more after pdv"
    );
    assert_eq!(url.matches("pdv=").count(), 1, "pdv twice in {url}");
}

/// Writes css/extra<number>.css; the page links extra1.css only.
///
/// * `folder` - the project folder.
/// * `number` - 1, 2 or 3.
/// * `red` - a value that makes the content new.
fn write_extra_css(folder: &Path, number: u8, red: u8) {
    std::fs::write(
        folder.join("css").join(format!("extra{number}.css")),
        format!(".extra{number} {{ color: rgb({red}, 0, 0); }}\n"),
    )
    .unwrap();
}

/// Returns the CSS colour text of rgb(red, 0, 0).
///
/// * `red` - the red part.
fn red(red: u8) -> String {
    format!("rgb({red}, 0, 0)")
}

/// Returns the live view of the project.
///
/// * `snapshot` - the engine's snapshot.
fn live_of(snapshot: &Snapshot) -> LiveView {
    project_view(snapshot, NAME)
        .and_then(|view| view.live.clone())
        .expect("the PHP project has a live view")
}

/// Waits until the engine reports a number of open live reload streams of the project. A
/// stream of a closed tab ends at its next write, the comment sent every 15 s (BX 8), so the
/// wait is longer than that.
///
/// * `core` - the engine.
/// * `count` - the number.
fn wait_for_streams(core: &TestEngine, count: usize) {
    wait_for_snapshot(
        core,
        &format!("{count} live reload stream(s)"),
        Duration::from_secs(35),
        &|snapshot| live_of(snapshot).connected == count,
    );
}

/// Returns the wake listener's port from the engine's route of the project.
///
/// * `paths` - the engine's folders.
fn wake_port_of(paths: &Paths) -> Port {
    let file = ProxyFolders::of(paths).site_file(NAME);
    let begun = Instant::now();
    loop {
        let route = std::fs::read_to_string(&file).unwrap_or_default();
        if let Some(start) = route.find("location = /__pendevo/live {") {
            let rest = &route[start..];
            let marker = "proxy_pass http://127.0.0.1:";
            let from = rest
                .find(marker)
                .expect("the stream goes to the wake listener")
                + marker.len();
            let digits: String = rest[from..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            return Port(digits.parse().unwrap());
        }
        assert!(
            begun.elapsed() < Duration::from_secs(30),
            "the route has no live reload stream:\n{route}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Starts the second Web proxy that serves the project over HTTPS with a test CA, sending
/// `/__pendevo/` to the engine's wake listener with the engine's proxy key.
///
/// * `paths` - the engine's folders, for the proxy key and Nginx.
/// * `nginx_dir` - the proxy's Nginx.
/// * `project` - the project as the engine runs it.
/// * `wake` - the engine's wake listener port.
///
/// Returns the proxy and the folders it uses (its CA is removed when the cleanup drops).
fn start_https_proxy(
    paths: &Paths,
    nginx_dir: &Path,
    project: &Project,
    wake: Port,
) -> (ProxyGuard, CaCleanup) {
    let https_paths = Paths::at(&root().join("live-reload-https"));
    https_paths.create_folders().unwrap();
    let cleanup = CaCleanup(https_paths.clone());
    let now = time::OffsetDateTime::now_utc();
    let authority = Authority::create(now, "localhost").unwrap();
    authority.save(&https_paths).unwrap();
    let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&project.domain));
    ensure_project_cert(&https_paths, &authority, NAME, &names, now).unwrap();
    ensure_project_cert(
        &https_paths,
        &authority,
        DEFAULT_CERT,
        &["localhost".to_owned()],
        now,
    )
    .unwrap();
    let key_file = ProxyFolders::of(&https_paths).backend_key_file();
    std::fs::create_dir_all(key_file.parent().unwrap()).unwrap();
    std::fs::copy(ProxyFolders::of(paths).backend_key_file(), &key_file).unwrap();
    let proxy = ProxyGuard(ProxyServer::new(
        &https_paths,
        nginx_dir,
        SECOND_PROXY_PORT,
        clock(),
    ));
    proxy.0.set_https(Some(HTTPS_PORT));
    proxy.0.set_wake_port(Some(wake));
    let status = proxy.0.start(std::slice::from_ref(project)).unwrap();
    assert_eq!(status.state.kind(), StateKind::Running);
    (proxy, cleanup)
}

/// Sends a request to the engine's proxy and reads the answer until the connection closes or
/// the time is up, so an event stream does not hold the test.
///
/// * `request` - the whole request.
/// * `timeout` - how long to read.
///
/// Returns what arrived.
fn ask_briefly(request: &str, timeout: Duration) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", PROXY_PORT.0)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    read_until(&mut stream, None, timeout)
}

/// Reads from a connection until a text arrived, it closed, or the time is up.
///
/// * `stream` - the connection.
/// * `wanted` - the text to stop at, if any.
/// * `timeout` - how long to read.
///
/// Returns what arrived.
fn read_until(stream: &mut TcpStream, wanted: Option<&str>, timeout: Duration) -> String {
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let begun = Instant::now();
    let mut received = Vec::new();
    while begun.elapsed() < timeout {
        let mut buffer = [0u8; 4096];
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => received.extend_from_slice(&buffer[..read]),
            Err(_) => {}
        }
        if let Some(text) = wanted
            && String::from_utf8_lossy(&received).contains(text)
        {
            break;
        }
    }
    String::from_utf8_lossy(&received).into_owned()
}

/// Opens the live reload stream on the engine's proxy as a page on plain HTTP does (no Fetch
/// metadata, no `Origin`) and waits for its first `hello`.
///
/// Returns the open connection.
fn open_stream() -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", PROXY_PORT.0)).unwrap();
    stream
        .write_all(
            format!(
                "GET /__pendevo/live HTTP/1.1\r\nHost: {DOMAIN}:{PROXY_PORT}\r\nAccept: text/event-stream\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
    let first = read_until(&mut stream, Some("event: hello"), Duration::from_secs(10));
    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    assert!(first.contains("event: hello"), "{first}");
    stream
}

/// Checks the HTTPS page: a CSS swap, a PHP reload, five CSS files and one PHP file, three CSS
/// files.
///
/// * `driver` - headless Edge.
/// * `core` - the engine.
/// * `folder` - the project folder.
fn check_https_changes(driver: &mut EdgeDriver, core: &TestEngine, folder: &Path) {
    let opened = driver.open("one", HTTPS_PAGE);
    // A cold first load may pass through the start page (design updates BL); say so.
    let start_requests = opened.requests_with("/__pendevo/start");
    if !start_requests.is_empty() {
        println!("HTTPS: the first load went through the start page: {start_requests:?}");
    }
    assert_eq!(opened.scripts, 1, "the page script once: {opened:?}");
    assert_eq!(opened.text, "version 1");
    let state = driver.wait_for("one", "the first hello", CHANGE_TIMEOUT, &|state| {
        !state.run().is_empty() && state.leading()
    });
    assert_eq!(state.color_a, red(10));
    assert_eq!(state.color_b, red(20));
    let hello_line =
        "PenDevo live reload is on: CSS changes swap in, other changes reload the page.";
    assert!(
        state.console.iter().any(|line| line.contains(hello_line)),
        "{:?}",
        state.console
    );
    wait_for_streams(core, 1);

    // A CSS change swaps in without a navigation; the mark stays and other.css is not asked
    // for again.
    let before = driver.mark("one");
    let changed_at = Instant::now();
    write_site_css(folder, 11);
    driver.wait_for("one", "site.css to swap in", CHANGE_TIMEOUT, &|state| {
        state.color_a == red(11)
    });
    println!("HTTPS: CSS swapped in {:?}", changed_at.elapsed());
    std::thread::sleep(SETTLE);
    let after = driver.state("one");
    assert_eq!(
        after.navigations, before.navigations,
        "the CSS change navigated"
    );
    assert_eq!(after.mark.as_deref(), Some("kept"));
    assert_eq!(after.updates(), before.updates() + 1);
    assert_eq!(after.color_b, red(20));
    assert_eq!(
        after.requests_with("/css/other.css").len(),
        before.requests_with("/css/other.css").len(),
        "other.css was asked for again"
    );
    assert_swapped_address(
        &last_request(&after, "/css/site.css"),
        "/css/site.css?ver=1",
    );

    // A PHP change reloads the page once.
    let before = driver.mark("one");
    let changed_at = Instant::now();
    write_text(folder, "version 2");
    driver.wait_for("one", "the PHP reload", CHANGE_TIMEOUT, &|state| {
        state.text == "version 2"
    });
    println!("HTTPS: PHP change reloaded in {:?}", changed_at.elapsed());
    std::thread::sleep(SETTLE);
    let after = driver.state("one");
    assert_eq!(after.navigations, before.navigations + 1, "not one reload");
    assert_eq!(after.mark, None, "the page did not reload");

    // Five CSS files and one PHP file written together: one reload, nothing swapped.
    let before = driver.mark("one");
    write_site_css(folder, 12);
    write_other_css(folder, 21);
    for extra in 1..=3 {
        write_extra_css(folder, extra, 1);
    }
    write_text(folder, "version 3");
    driver.wait_for("one", "the batch's reload", CHANGE_TIMEOUT, &|state| {
        state.text == "version 3"
    });
    std::thread::sleep(SETTLE);
    let after = driver.state("one");
    assert_eq!(
        after.navigations,
        before.navigations + 1,
        "five CSS files and one PHP file did not give one reload"
    );
    assert_eq!(after.updates(), 0, "the reloaded page swapped stylesheets");
    assert_eq!(after.color_a, red(12), "a stale site.css after the reload");
    assert_eq!(after.color_b, red(21), "a stale other.css after the reload");

    // Three linked CSS files written together: one update, no navigation; the bare `?abc`
    // gets no `=`.
    let before = driver.mark("one");
    write_site_css(folder, 13);
    write_other_css(folder, 22);
    write_extra_css(folder, 1, 2);
    driver.wait_for("one", "the three stylesheets", CHANGE_TIMEOUT, &|state| {
        state.color_a == red(13) && state.color_b == red(22)
    });
    std::thread::sleep(SETTLE);
    let after = driver.state("one");
    assert_eq!(after.updates(), before.updates() + 1, "not one update");
    assert_eq!(
        after.navigations, before.navigations,
        "three CSS files navigated"
    );
    assert_eq!(after.mark.as_deref(), Some("kept"));
    assert_swapped_address(
        &last_request(&after, "/css/other.css"),
        "/css/other.css?abc",
    );
    assert_swapped_address(&last_request(&after, "/css/extra1.css"), "/css/extra1.css");
}

/// Checks two HTTPS tabs: both update over one stream, Stop leaves them waiting, Start reloads
/// each once. Tab `one` is open already.
///
/// * `driver` - headless Edge.
/// * `core` - the engine.
/// * `folder` - the project folder.
fn check_two_tabs_and_restart(driver: &mut EdgeDriver, core: &TestEngine, folder: &Path) {
    driver.open("two", HTTPS_PAGE);
    let second = driver.wait_for("two", "the hello from tab one", CHANGE_TIMEOUT, &|state| {
        !state.run().is_empty()
    });
    let first = driver.state("one");
    assert!(first.leading(), "tab one lost the stream: {first:?}");
    assert!(!second.leading(), "tab two holds a stream too");
    assert_eq!(second.streams, 0, "tab two opened its own stream");
    assert_eq!(second.run(), first.run());
    wait_for_streams(core, 1);

    let one_before = driver.mark("one");
    let two_before = driver.mark("two");
    write_site_css(folder, 14);
    for tab in ["one", "two"] {
        driver.wait_for(tab, "site.css to swap in", CHANGE_TIMEOUT, &|state| {
            state.color_a == red(14)
        });
    }
    std::thread::sleep(SETTLE);
    for (tab, before) in [("one", &one_before), ("two", &two_before)] {
        let after = driver.state(tab);
        assert_eq!(after.updates(), before.updates() + 1, "tab {tab}");
        assert_eq!(after.navigations, before.navigations, "tab {tab} navigated");
        assert_eq!(after.mark.as_deref(), Some("kept"), "tab {tab}");
        // Tab one swapped site.css before: its `pdv` is replaced, not added twice.
        assert_swapped_address(
            &last_request(&after, "/css/site.css"),
            "/css/site.css?ver=1",
        );
    }
    wait_for_streams(core, 1);

    // Stop: the pages wait, show no start page, and the project stays stopped.
    let id = ProjectId::new(NAME).unwrap();
    let one_before = driver.state("one");
    let two_before = driver.state("two");
    core.send(Command::StopProject(id.clone()));
    wait_for_snapshot(core, "the stop", Duration::from_secs(60), &|snapshot| {
        project_view(snapshot, NAME).is_some_and(|view| view.status == ProjectStatus::Stopped)
    });
    std::thread::sleep(Duration::from_secs(6));
    let snapshot = core.snapshot();
    assert_eq!(
        project_view(&snapshot, NAME).unwrap().status,
        ProjectStatus::Stopped,
        "an open page started the stopped project"
    );
    assert_eq!(
        live_of(&snapshot).connected,
        1,
        "the stream closed while stopped"
    );
    for (tab, before) in [("one", &one_before), ("two", &two_before)] {
        let after = driver.state(tab);
        assert_eq!(after.navigations, before.navigations, "tab {tab} navigated");
        assert_eq!(after.url, HTTPS_PAGE, "tab {tab}");
        assert_eq!(after.mark.as_deref(), Some("kept"), "tab {tab}");
        assert_eq!(after.run(), before.run(), "tab {tab}");
        let start_requests = after.requests_with("/__pendevo/start");
        assert_eq!(
            start_requests.len(),
            before.requests_with("/__pendevo/start").len(),
            "tab {tab} asked to start the project: {start_requests:?}; console {:?}",
            after.console
        );
    }

    // Start: each page reloads once and keeps the new run.
    let started_at = Instant::now();
    core.send(Command::StartProject(id));
    wait_for_snapshot(core, "the start", Duration::from_secs(60), &|snapshot| {
        project_view(snapshot, NAME).is_some_and(|view| view.status == ProjectStatus::Running)
    });
    for tab in ["one", "two"] {
        driver.wait_for(
            tab,
            "the reload after Start",
            Duration::from_secs(30),
            &|state| state.mark.is_none() && !state.run().is_empty(),
        );
    }
    println!("Start reloaded both tabs in {:?}", started_at.elapsed());
    std::thread::sleep(SETTLE);
    for (tab, before) in [("one", &one_before), ("two", &two_before)] {
        let after = driver.state(tab);
        assert_eq!(
            after.navigations,
            before.navigations + 1,
            "tab {tab} did not reload once"
        );
        assert_ne!(after.run(), before.run(), "tab {tab} kept the old run");
        assert_eq!(after.text, "version 3", "tab {tab}");
    }
    driver.close("two");
    driver.close("one");
    wait_for_streams(core, 0);
}

/// Checks the page on plain HTTP and the `.test` suffix: a CSS swap and a PHP reload.
///
/// * `driver` - headless Edge.
/// * `folder` - the project folder.
fn check_plain_http(driver: &mut EdgeDriver, folder: &Path) {
    let opened = driver.open("plain", PLAIN_PAGE);
    assert_eq!(opened.scripts, 1, "the page script once: {opened:?}");
    driver.wait_for("plain", "the first hello", CHANGE_TIMEOUT, &|state| {
        !state.run().is_empty()
    });

    let before = driver.mark("plain");
    let changed_at = Instant::now();
    write_site_css(folder, 15);
    driver.wait_for("plain", "site.css to swap in", CHANGE_TIMEOUT, &|state| {
        state.color_a == red(15)
    });
    println!("plain HTTP: CSS swapped in {:?}", changed_at.elapsed());
    std::thread::sleep(SETTLE);
    let after = driver.state("plain");
    assert_eq!(
        after.navigations, before.navigations,
        "the CSS change navigated"
    );
    assert_eq!(after.mark.as_deref(), Some("kept"));
    assert_eq!(after.updates(), before.updates() + 1);

    let before = driver.mark("plain");
    write_text(folder, "version 4");
    driver.wait_for("plain", "the PHP reload", CHANGE_TIMEOUT, &|state| {
        state.text == "version 4"
    });
    std::thread::sleep(SETTLE);
    let after = driver.state("plain");
    assert_eq!(after.navigations, before.navigations + 1, "not one reload");
    assert_eq!(after.mark, None);
}

/// Checks a page with an inline `<style>` on plain HTTP: a change of the inlined file reloads
/// it once (no link matches it); a change of its linked stylesheet still swaps in without a
/// reload. The `plain` tab is back on the plain page afterwards.
///
/// * `driver` - headless Edge, with the `plain` tab open.
/// * `folder` - the project folder.
fn check_inline_css(driver: &mut EdgeDriver, folder: &Path) {
    driver.navigate("plain", PLAIN_INLINE_PAGE);
    let state = driver.wait_for("plain", "the first hello", CHANGE_TIMEOUT, &|state| {
        !state.run().is_empty()
    });
    assert_eq!(state.color_c, red(30));

    let before = driver.mark("plain");
    let changed_at = Instant::now();
    write_inline_css(folder, 31);
    driver.wait_for("plain", "the inline CSS reload", CHANGE_TIMEOUT, &|state| {
        state.color_c == red(31)
    });
    println!(
        "plain HTTP: inline CSS reloaded in {:?}",
        changed_at.elapsed()
    );
    std::thread::sleep(SETTLE);
    let after = driver.state("plain");
    assert_eq!(
        after.navigations,
        before.navigations + 1,
        "the inline CSS change did not reload once"
    );
    assert_eq!(after.mark, None, "the page did not reload");
    assert_eq!(after.updates(), 0, "the reloaded page counted a swap");

    driver.wait_for(
        "plain",
        "the hello after the reload",
        CHANGE_TIMEOUT,
        &|state| !state.run().is_empty(),
    );
    let before = driver.mark("plain");
    write_site_css(folder, 16);
    driver.wait_for("plain", "site.css to swap in", CHANGE_TIMEOUT, &|state| {
        state.color_a == red(16)
    });
    std::thread::sleep(SETTLE);
    let after = driver.state("plain");
    assert_eq!(
        after.navigations, before.navigations,
        "the linked CSS change navigated"
    );
    assert_eq!(after.mark.as_deref(), Some("kept"));
    assert_eq!(after.updates(), before.updates() + 1);
    assert_eq!(after.color_c, red(31));

    driver.navigate("plain", PLAIN_PAGE);
    driver.wait_for("plain", "the hello", CHANGE_TIMEOUT, &|state| {
        !state.run().is_empty()
    });
}

/// Shares the project with a real quick tunnel and checks that a request with the share's
/// host and `Cf-Ray` gets no script and no stream.
///
/// * `core` - the engine.
/// * `paths` - the engine's folders.
fn check_share(core: &TestEngine, paths: &Paths) {
    let id = ProjectId::new(NAME).unwrap();
    let streams_before = live_of(&core.snapshot()).connected;
    core.send(Command::StartShare {
        project: id.clone(),
        request: ShareRequest::Quick,
    });
    let snapshot = wait_for_snapshot(
        core,
        "the share's address",
        Duration::from_secs(180),
        &|snapshot| {
            project_view(snapshot, NAME)
                .and_then(|view| view.share.as_ref())
                .is_some_and(|share| share.url.is_some())
        },
    );
    let url = project_view(&snapshot, NAME)
        .unwrap()
        .share
        .as_ref()
        .unwrap()
        .url
        .clone()
        .unwrap();
    let host = url.trim_start_matches("https://").to_owned();
    println!("shared at {url}");
    let route_file = ProxyFolders::of(paths).share_file(NAME);
    let begun = Instant::now();
    while !route_file.is_file() && begun.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(route_file.is_file(), "no share route");
    // The proxy reloads after writing the route; give its workers a moment.
    std::thread::sleep(Duration::from_secs(2));

    let tunnel = "Cf-Ray: 8f1a2b3c4d5e6f70-AMS\r\nCF-Connecting-IP: 203.0.113.7\r\nX-Forwarded-Proto: https\r\n";
    let page = ask_briefly(
        &format!("GET / HTTP/1.1\r\nHost: {host}\r\n{tunnel}Connection: close\r\n\r\n"),
        Duration::from_secs(10),
    );
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains("</head>"), "{page}");
    assert!(page.contains("version"), "not the project's page: {page}");
    assert!(!page.contains("/__pendevo/live.js"), "{page}");
    let script = ask_briefly(
        &format!(
            "GET /__pendevo/live.js HTTP/1.1\r\nHost: {host}\r\n{tunnel}Connection: close\r\n\r\n"
        ),
        Duration::from_secs(10),
    );
    assert!(!script.starts_with("HTTP/1.1 200"), "{script}");
    assert!(!script.contains("__pendevoLive"), "{script}");
    let stream = ask_briefly(
        &format!(
            "GET /__pendevo/live HTTP/1.1\r\nHost: {host}\r\n{tunnel}Accept: text/event-stream\r\nConnection: close\r\n\r\n"
        ),
        Duration::from_secs(5),
    );
    println!(
        "a share visitor's stream request got: {}",
        stream.lines().next().unwrap_or_default()
    );
    assert!(!stream.starts_with("HTTP/1.1 200"), "{stream}");
    assert!(!stream.contains("event: hello"), "{stream}");
    assert!(!stream.contains("text/event-stream"), "{stream}");
    assert_eq!(
        live_of(&core.snapshot()).connected,
        streams_before,
        "a share visitor opened a stream"
    );

    core.send(Command::StopShare(id));
    wait_for_snapshot(
        core,
        "the share to end",
        Duration::from_secs(30),
        &|snapshot| project_view(snapshot, NAME).is_some_and(|view| view.share.is_none()),
    );
}

/// Switches live reload off: the open stream gets `event: off`, the page stops listening, and
/// the next load has no script.
///
/// * `driver` - headless Edge, with the `plain` tab open.
/// * `core` - the engine.
fn check_switch_off(driver: &mut EdgeDriver, core: &TestEngine) {
    let mut stream = open_stream();
    let snapshot = core.snapshot();
    let saved = project_view(&snapshot, NAME).unwrap().project.clone();
    let mut changed = saved.clone();
    changed.behaviour.live_reload = false;
    let before = driver.state("plain");
    core.send(Command::SaveProject(Save::new(changed, Some(saved))));
    let events = read_until(&mut stream, Some("event: off"), Duration::from_secs(15));
    println!("the stream after the switch went off:\n{events}");
    assert!(events.contains("event: off"), "{events}");
    drop(stream);
    wait_for_snapshot(
        core,
        "the switch off",
        Duration::from_secs(15),
        &|snapshot| live_of(snapshot).state == LiveState::Off,
    );

    // The page got `off` too: it neither reloads nor asks for the stream again (it would
    // after 2 s).
    std::thread::sleep(Duration::from_secs(5));
    let after = driver.state("plain");
    assert_eq!(
        after.navigations, before.navigations,
        "the page reloaded on off"
    );
    assert_eq!(
        after.streams, before.streams,
        "the page asked for the stream again"
    );
    assert_eq!(after.mark, before.mark);

    // The proxy reloads without the script; a new load has none.
    let begun = Instant::now();
    loop {
        let page = http_raw(
            PROXY_PORT,
            &format!("GET / HTTP/1.1\r\nHost: {DOMAIN}\r\nConnection: close\r\n\r\n"),
        );
        if !page.contains("/__pendevo/live.js") {
            break;
        }
        assert!(
            begun.elapsed() < Duration::from_secs(15),
            "the route still adds the script"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    let loaded = driver.navigate("plain", PLAIN_PAGE);
    assert_eq!(loaded.scripts, 0, "{loaded:?}");
    assert!(loaded.live.is_none(), "{loaded:?}");
    assert_eq!(loaded.text, "version 4");
    let script = http_raw(
        PROXY_PORT,
        &format!(
            "GET /__pendevo/live.js HTTP/1.1\r\nHost: {DOMAIN}:{PROXY_PORT}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(script.starts_with("HTTP/1.1 404"), "{script}");
}

#[test]
#[ignore = "downloads PHP, Nginx, Node.js and cloudflared once, opens a quick tunnel and drives headless Edge; run with --ignored"]
fn live_reload_updates_the_open_pages_in_edge() {
    let test_started = Instant::now();
    let setup = setup(&[
        (ComponentKind::Node, "24."),
        (ComponentKind::Cloudflared, ""),
    ]);
    let paths = setup.paths.clone();
    let catalog = Catalog::built_in().unwrap();
    let node_version = release(&catalog, ComponentKind::Node, "24.").version;
    let node = component_dir(&paths.bin(), ComponentKind::Node, &node_version).join("node.exe");
    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);

    let folder = root().join("www").join(NAME);
    write_project_files(&folder);
    let runtime = php_runtime(
        &setup.php.version,
        web_server(&setup, WebServerKind::Nginx),
        (18197, 19210),
        2,
    );
    let mut project = blank_project(NAME, &folder, runtime);
    project.domain = DOMAIN.to_owned();
    project.behaviour.live_reload = true;
    pendevo_core::project::save(paths.data(), &project).unwrap();
    let mut settings = Settings::load(paths.data()).unwrap();
    settings.proxy.port = PROXY_PORT;
    settings.proxy.https_port = HTTPS_PORT;
    settings.proxy.start_on_open = true;
    settings.proxy.domain_suffix = "test".to_owned();
    settings.mailpit_start_on_open = false;
    settings.restart_running_projects = false;
    settings.save(paths.data()).unwrap();

    let core = TestEngine::start(paths.clone());
    wait_for_snapshot(
        &core,
        "the Web proxy",
        Duration::from_secs(60),
        &|snapshot| snapshot.proxy.state == ProcessState::Running,
    );
    core.send(Command::StartProject(ProjectId::new(NAME).unwrap()));
    let snapshot = wait_for_snapshot(
        &core,
        "the project and its folder watch",
        Duration::from_secs(90),
        &|snapshot| {
            project_view(snapshot, NAME).is_some_and(|view| {
                view.status == ProjectStatus::Running
                    && view
                        .live
                        .as_ref()
                        .is_some_and(|live| live.state == LiveState::Watching)
            })
        },
    );
    let running = project_view(&snapshot, NAME).unwrap().project.clone();
    let wake = wake_port_of(&paths);
    println!("the wake listener runs on {wake}");
    let (https_proxy, https_cleanup) = start_https_proxy(&paths, &nginx_dir, &running, wake);
    let mut driver = EdgeDriver::start(&node);
    println!("[{:>5.1}s] ready", test_started.elapsed().as_secs_f32());

    check_https_changes(&mut driver, &core, &folder);
    println!(
        "[{:>5.1}s] HTTPS changes checked",
        test_started.elapsed().as_secs_f32()
    );
    check_two_tabs_and_restart(&mut driver, &core, &folder);
    println!(
        "[{:>5.1}s] two tabs, Stop and Start checked",
        test_started.elapsed().as_secs_f32()
    );
    check_plain_http(&mut driver, &folder);
    println!(
        "[{:>5.1}s] plain HTTP checked",
        test_started.elapsed().as_secs_f32()
    );
    check_inline_css(&mut driver, &folder);
    println!(
        "[{:>5.1}s] inline CSS checked",
        test_started.elapsed().as_secs_f32()
    );
    check_share(&core, &paths);
    println!(
        "[{:>5.1}s] share checked",
        test_started.elapsed().as_secs_f32()
    );
    check_switch_off(&mut driver, &core);
    println!(
        "[{:>5.1}s] switch off checked",
        test_started.elapsed().as_secs_f32()
    );

    drop(driver);
    drop(https_proxy);
    drop(https_cleanup);
    core.send(Command::StopProject(ProjectId::new(NAME).unwrap()));
    wait_for_snapshot(&core, "the stop", Duration::from_secs(60), &|snapshot| {
        project_view(snapshot, NAME).is_some_and(|view| view.status == ProjectStatus::Stopped)
    });
    drop(core);
    wait_for_free_port(PROXY_PORT, Duration::from_secs(60));
    let _ = std::fs::remove_dir_all(paths.data().join("projects").join(NAME));
    println!("whole test: {:.1}s", test_started.elapsed().as_secs_f32());
}
