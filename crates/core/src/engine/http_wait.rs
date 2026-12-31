//! The app's wait for a started project's first HTTP answer (roadmap 22.13). After Start,
//! Restart or Start with, a project whose processes run stays Starting until its own server
//! and then the Web proxy (when it runs), on its HTTP port and with local HTTPS on also on its
//! HTTPS port, give any HTTP answer, the same check `pendevo start`
//! makes. One that gives none within its start timeout keeps running: it shows Running with a
//! warning, and PenDevo keeps checking every few seconds until the page answers.

use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{Core, Event, now_ms};
use crate::api::HttpCheck;
use crate::http_check::http_status;
use crate::project::{Project, ProjectId, Runtime};

/// How long to wait between attempts while the start timeout runs.
const RETRY_PAUSE: Duration = Duration::from_millis(500);

/// How often an address that gave no answer within the start timeout is checked again.
const RECHECK_PAUSE: Duration = Duration::from_secs(3);

/// The longest one attempt may wait for its answer: a dev server may build the page first.
const LONGEST_ATTEMPT: Duration = Duration::from_secs(30);

/// How long one attempt may wait once the start timeout has passed.
const LATE_ATTEMPT: Duration = Duration::from_secs(10);

/// ANSI colours of PenDevo's own lines in a project log.
const GREY: &str = "\x1b[90m";
const AMBER: &str = "\x1b[93m";
const RESET: &str = "\x1b[0m";

/// The check of one project, kept in its entry.
#[derive(Debug, Default)]
pub(super) struct HttpWatch {
    /// What the views show.
    pub state: HttpCheck,
    /// Counts the checks begun, so a report of an older one is ignored.
    generation: u64,
    /// Ends the checking thread.
    stop: Arc<AtomicBool>,
}

impl HttpWatch {
    /// Ends the check: the project stopped, or a new start begins.
    pub fn end(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.state = HttpCheck::Done;
    }

    /// Returns whether the first answer is still awaited within the start timeout.
    pub fn is_waiting(&self) -> bool {
        self.state.is_waiting()
    }

    /// Moves the state on after a report of the checking thread.
    ///
    /// * `generation` - the check the report belongs to.
    /// * `answered` - the address answered; `false` means the start timeout passed first.
    /// * `after_secs` - the start timeout.
    ///
    /// Returns what changed, for the log line: `None` when the report is stale or changes
    /// nothing.
    pub fn apply(&mut self, generation: u64, answered: bool, after_secs: u32) -> Option<HttpStep> {
        if generation != self.generation {
            return None;
        }
        let url = match &self.state {
            HttpCheck::Waiting { url, .. } | HttpCheck::NotAnswering { url, .. } => url.clone(),
            HttpCheck::Done => return None,
        };
        let late = matches!(self.state, HttpCheck::NotAnswering { .. });
        if answered {
            self.state = HttpCheck::Done;
            return late.then_some(HttpStep::AnswersNow { url });
        }
        if late {
            return None;
        }
        self.state = HttpCheck::NotAnswering {
            url: url.clone(),
            after_secs,
        };
        Some(HttpStep::NoAnswer { url, after_secs })
    }

    /// Begins a new check: the old thread ends and the state is Waiting.
    ///
    /// * `url` - the address checked.
    ///
    /// Returns the generation and the stop flag of the new check.
    fn begin(&mut self, url: String) -> (u64, Arc<AtomicBool>) {
        self.end();
        self.generation += 1;
        self.stop = Arc::new(AtomicBool::new(false));
        self.state = HttpCheck::Waiting {
            url,
            since_ms: now_ms(),
        };
        (self.generation, Arc::clone(&self.stop))
    }
}

impl Drop for HttpWatch {
    fn drop(&mut self) {
        // A deleted project's thread stops too.
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// What a report changed, for PenDevo's line in the project log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HttpStep {
    /// The start timeout passed without an answer.
    NoAnswer { url: String, after_secs: u32 },
    /// An address that gave no answer in time answers now.
    AnswersNow { url: String },
}

impl Core {
    /// Returns the address a project's check reports and the addresses it asks: its own web
    /// server or dev server, then the Web proxy's ports when it runs or is starting.
    ///
    /// * `project` - the project.
    fn http_targets(&self, project: &Project) -> (String, Vec<SocketAddr>) {
        let port = project.backend_port();
        let mut targets = vec![SocketAddr::from(([127, 0, 0, 1], port.0))];
        let proxy_runs = self.proxy_nginx().is_some() && self.proxy.is_up_or_starting();
        if !proxy_runs {
            return (format!("http://127.0.0.1:{port}"), targets);
        }
        targets.push(SocketAddr::from((
            [127, 0, 0, 1],
            self.settings.proxy.port.0,
        )));
        let https = self.https_view();
        if https.is_on() {
            // No TLS needed: Nginx answers plain HTTP on its HTTPS port with a 400.
            targets.push(SocketAddr::from(([127, 0, 0, 1], https.port.0)));
        }
        let url = https
            .url(&project.domain, self.settings.proxy.port)
            .trim_end_matches('/')
            .to_owned();
        (url, targets)
    }

    /// Begins the check of a project whose processes have just started: it shows Starting
    /// until the address answers.
    ///
    /// * `index` - the project's place in the list.
    pub(super) fn begin_http_wait(&mut self, index: usize) {
        let (url, targets) = self.http_targets(&self.projects[index].project);
        let log = self.own_line_log(index);
        let entry = &mut self.projects[index];
        let host = entry.project.domain.clone();
        let port = entry.project.backend_port();
        let timeout = Duration::from_secs(u64::from(entry.project.node.start_timeout_secs.max(1)));
        let started_ms = entry.last_started_ms;
        let (generation, stop) = entry.http.begin(url.clone());
        if let Some(log) = &log {
            let text = format!("Port {port} is open · waiting for {url} to answer");
            append_own_line(log, started_ms, &text, GREY);
        }
        let events = self.events.clone();
        let name = entry.project.name.clone();
        std::thread::spawn(move || {
            let report = |answered: bool| {
                let _ = events.send(Event::HttpChecked {
                    name: name.clone(),
                    generation,
                    answered,
                });
            };
            watch(&targets, &host, timeout, &stop, &report);
        });
    }

    /// Begins the checks that still go on again, after the Web proxy's ports changed: they ask
    /// the old ports.
    pub(super) fn renew_http_waits(&mut self) {
        for index in 0..self.projects.len() {
            if self.projects[index].http.state != HttpCheck::Done {
                self.begin_http_wait(index);
            }
        }
    }

    /// Ends the wait for a project's first answer when `pendevo start` got that answer first,
    /// so the app and the command agree that the project runs.
    ///
    /// * `name` - the project.
    pub(super) fn on_http_answered_elsewhere(&mut self, name: &ProjectId) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        if !self.projects[index].http.is_waiting() {
            return;
        }
        let generation = self.projects[index].http.generation;
        self.on_http_checked(name, generation, true);
        self.projects[index].http.end();
    }

    /// Applies a report of a project's check.
    ///
    /// * `name` - the project.
    /// * `generation` - the check the report belongs to.
    /// * `answered` - the address answered; `false` means the start timeout passed first.
    pub(super) fn on_http_checked(&mut self, name: &ProjectId, generation: u64, answered: bool) {
        let Some(index) = self.project_index(name) else {
            return;
        };
        let log = self.own_line_log(index);
        let entry = &mut self.projects[index];
        let after_secs = entry.project.node.start_timeout_secs.max(1);
        let Some(step) = entry.http.apply(generation, answered, after_secs) else {
            return;
        };
        if matches!(step, HttpStep::NoAnswer { .. }) {
            // The log may show the app listening on another port than PORT (roadmap 37.2).
            self.find_start_port(index);
        }
        let entry = &self.projects[index];
        let Some(log) = log else {
            return;
        };
        let started_ms = entry.last_started_ms;
        match step {
            HttpStep::NoAnswer { url, after_secs } => {
                let text =
                    format!("No HTTP answer from {url} after {after_secs} s. Still checking.");
                append_own_line(&log, started_ms, &text, AMBER);
                if matches!(entry.project.runtime, Runtime::Js(_)) {
                    let hint = "A slow first build needs a longer start timeout (Node tab).";
                    append_own_line(&log, started_ms, hint, AMBER);
                }
            }
            HttpStep::AnswersNow { url } => {
                append_own_line(&log, started_ms, &format!("{url} answers now."), GREY);
            }
        }
    }
}

/// Asks the addresses until all of them give an HTTP answer, reporting once when the start
/// timeout passes first, then checking every few seconds. Ends when `stop` is set.
///
/// * `targets` - the addresses, asked in order.
/// * `host` - the Host header, the project's domain.
/// * `timeout` - the project's start timeout.
/// * `stop` - set when the project stops or starts again.
/// * `report` - called with `true` on the answer, with `false` when the start timeout passed.
fn watch(
    targets: &[SocketAddr],
    host: &str,
    timeout: Duration,
    stop: &AtomicBool,
    report: &dyn Fn(bool),
) {
    let deadline = Instant::now() + timeout;
    let mut late = false;
    while !stop.load(Ordering::SeqCst) {
        let wait = if late {
            LATE_ATTEMPT
        } else {
            deadline
                .saturating_duration_since(Instant::now())
                .clamp(Duration::from_secs(2), LONGEST_ATTEMPT)
        };
        let answered = targets.iter().all(|address| {
            !stop.load(Ordering::SeqCst) && http_status(*address, host, wait).is_some()
        });
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if answered {
            report(true);
            return;
        }
        if !late && Instant::now() >= deadline {
            late = true;
            report(false);
        }
        let pause = if late { RECHECK_PAUSE } else { RETRY_PAUSE };
        let until = Instant::now() + pause;
        while Instant::now() < until && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Adds one of PenDevo's own lines to a project log: "[00:00:03] text", in a colour.
///
/// * `log` - the log file.
/// * `started_ms` - when the project started, for the time since then.
/// * `text` - the line.
/// * `color` - an ANSI colour.
fn append_own_line(log: &Path, started_ms: Option<u64>, text: &str, color: &str) {
    let seconds = started_ms.map_or(0, |started| now_ms().saturating_sub(started) / 1000);
    let line = format!(
        "{color}[{:02}:{:02}:{:02}] {text}{RESET}\n",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    if let Some(folder) = log.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    if let Err(error) = written {
        crate::applog::info(&format!("Could not write to {}: {error}", log.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_start_waits_then_answers() {
        let mut watch = HttpWatch::default();
        let (generation, _) = watch.begin("http://shop.localhost".to_owned());
        assert!(watch.is_waiting());
        assert_eq!(
            watch.apply(generation, true, 120),
            None,
            "no log line for a quick answer"
        );
        assert_eq!(watch.state, HttpCheck::Done);
    }

    #[test]
    fn no_answer_in_time_keeps_running_with_a_warning_until_it_answers() {
        let mut watch = HttpWatch::default();
        let (generation, _) = watch.begin("http://shop.localhost".to_owned());
        assert_eq!(
            watch.apply(generation, false, 120),
            Some(HttpStep::NoAnswer {
                url: "http://shop.localhost".to_owned(),
                after_secs: 120
            })
        );
        assert!(!watch.is_waiting());
        assert_eq!(
            watch.state.warning().as_deref(),
            Some("No HTTP answer from http://shop.localhost after 120 s")
        );
        assert_eq!(watch.apply(generation, false, 120), None, "reported once");
        assert_eq!(
            watch.apply(generation, true, 120),
            Some(HttpStep::AnswersNow {
                url: "http://shop.localhost".to_owned()
            })
        );
        assert_eq!(watch.state, HttpCheck::Done);
    }

    #[test]
    fn a_report_of_an_older_start_or_after_a_stop_is_ignored() {
        let mut watch = HttpWatch::default();
        let (first, first_stop) = watch.begin("http://shop.localhost".to_owned());
        let (second, _) = watch.begin("http://shop.localhost".to_owned());
        assert!(
            first_stop.load(Ordering::SeqCst),
            "a new start ends the old check"
        );
        assert_eq!(watch.apply(first, true, 120), None);
        assert!(watch.is_waiting());
        watch.end();
        assert_eq!(watch.apply(second, true, 120), None);
        assert_eq!(watch.state, HttpCheck::Done);
    }

    #[test]
    fn the_thread_reports_the_timeout_once_then_the_answer() {
        // Nothing listens at first: the timeout passes, then a server comes up.
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = free.local_addr().unwrap();
        drop(free);
        let reports = std::sync::Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                watch(
                    &[address],
                    "shop.localhost",
                    Duration::from_millis(300),
                    &stop,
                    &|answered| {
                        reports.lock().unwrap().push(answered);
                    },
                );
            });
            // A refused connection takes Windows about 2 s, so the server comes up later.
            std::thread::sleep(Duration::from_millis(4000));
            let listener = TcpListener::bind(address).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 512];
            let _ = std::io::Read::read(&mut stream, &mut request);
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
        });
        assert_eq!(*reports.lock().unwrap(), [false, true]);
    }

    #[test]
    fn the_engine_logs_the_wait_the_missing_answer_and_the_late_answer() {
        use crate::api::Snapshot;
        use crate::paths::Paths;
        use std::sync::RwLock;

        let root = std::env::temp_dir().join(format!("pendevo-http-wait-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        // A port nothing listens on, so the thread's own reports come only after the timeout.
        let free = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let project = crate::project::tests::php_project("shop", free, free + 1);
        let name = project.name.clone();
        core.projects
            .push(super::super::projects::ProjectEntry::new(project));
        let index = core.project_index(&name).unwrap();
        core.projects[index].last_started_ms = Some(now_ms() - 3_000);

        core.begin_http_wait(index);
        let generation = core.projects[index].http.generation;
        let url = format!("http://127.0.0.1:{free}");
        assert_eq!(
            core.projects[index].http.state,
            HttpCheck::Waiting {
                url: url.clone(),
                since_ms: match core.projects[index].http.state {
                    HttpCheck::Waiting { since_ms, .. } => since_ms,
                    _ => 0,
                },
            }
        );
        core.on_http_checked(&name, generation, false);
        assert_eq!(
            core.projects[index].http.state.warning(),
            Some(format!("No HTTP answer from {url} after 120 s"))
        );
        core.on_http_checked(&name, generation, true);
        assert_eq!(core.projects[index].http.state, HttpCheck::Done);

        let log = core.own_line_log(index).unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(
            lines[0].contains(&format!(
                "[00:00:03] Port {free} is open · waiting for {url} to answer"
            )),
            "{text}"
        );
        assert!(
            lines[1].contains(&format!(
                "No HTTP answer from {url} after 120 s. Still checking."
            )),
            "{text}"
        );
        assert!(lines[2].contains(&format!("{url} answers now.")), "{text}");

        // An answer that `pendevo start` got first ends the wait and the thread at once.
        core.begin_http_wait(index);
        assert!(core.projects[index].http.is_waiting());
        core.on_http_answered_elsewhere(&name);
        assert_eq!(core.projects[index].http.state, HttpCheck::Done);
        assert!(core.projects[index].http.stop.load(Ordering::SeqCst));
        core.on_http_answered_elsewhere(&name);
        assert_eq!(core.projects[index].http.state, HttpCheck::Done);
        core.projects[index].http.end();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    /// The warning named the https address while only the HTTP port was asked, and a check
    /// begun before the ports changed asked the old ones for ever.
    #[test]
    fn the_check_asks_both_proxy_ports_and_follows_their_change() {
        use super::super::links::engine_tests::{add_project, engine, finish, install_proxy};
        use crate::ports::Port;

        let (mut core, _) = engine("http-wait-ports");
        install_proxy(&core);
        let shop = add_project(&mut core, "shop", &[], 18_087);
        let blog = add_project(&mut core, "blog", &[], 18_088);
        let shop = core.project_index(&shop).unwrap();
        let blog = core.project_index(&blog).unwrap();
        core.proxy.set_busy_for_test();
        core.settings.proxy.port = Port(18_480);
        core.settings.proxy.https_port = Port(18_443);
        let asked = |core: &Core| {
            let (_, targets) = core.http_targets(&core.projects[shop].project);
            targets.iter().map(SocketAddr::port).collect::<Vec<u16>>()
        };
        assert_eq!(asked(&core), [18_087, 18_480], "HTTPS is off");
        core.https_state = crate::certs::TrustState::Trusted;
        assert_eq!(asked(&core), [18_087, 18_480, 18_443]);

        core.begin_http_wait(shop);
        let old_check = Arc::clone(&core.projects[shop].http.stop);
        let mut settings = core.settings.clone();
        settings.proxy.https_port = Port(18_444);
        core.save_settings(*crate::api::Save::new(settings, None));
        assert!(old_check.load(Ordering::SeqCst), "the old check goes on");
        let HttpCheck::Waiting { url, .. } = &core.projects[shop].http.state else {
            panic!("no new check: {:?}", core.projects[shop].http.state);
        };
        assert!(url.ends_with(":18444"), "{url}");
        assert_eq!(core.projects[blog].http.state, HttpCheck::Done);
        finish(core);
    }

    #[test]
    fn a_node_start_without_an_answer_reads_the_port_its_log_shows() {
        use crate::api::Snapshot;
        use crate::paths::Paths;
        use crate::project::{JsEngine, JsRuntime};
        use std::sync::RwLock;

        let root = std::env::temp_dir().join(format!("pendevo-http-port-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let (mut core, _) = Core::load(paths, slot, Arc::new(|| {}));
        let free = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut project = crate::project::tests::php_project("api", free, free + 1);
        project.folder = root.join("api");
        project.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "node-a1b2c3d4".to_owned(),
            app_port: crate::ports::Port(free),
        });
        project.commands.processes = vec![crate::project::ProcessCommand {
            name: "app".to_owned(),
            command: "npm start".to_owned(),
            auto_restart: false,
        }];
        let name = project.name.clone();
        core.projects
            .push(super::super::projects::ProjectEntry::new(project));
        let index = core.project_index(&name).unwrap();
        let log = core.own_line_log(index).unwrap();
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        core.mark_start_log(index);
        std::fs::write(
            &log,
            "\n> api@1.0.0 start\n> node index.js\n\nExample app listening on port 3000\n",
        )
        .unwrap();

        core.begin_http_wait(index);
        let generation = core.projects[index].http.generation;
        core.on_http_checked(&name, generation, false);
        let problem = core.projects[index].start_port.clone().unwrap();
        assert_eq!(
            problem.text,
            format!("The app listens on 3000; PenDevo gave it {free} through PORT")
        );
        assert_eq!(problem.found, "Example app listening on port 3000");
        core.projects[index].http.end();
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn own_lines_carry_the_time_since_the_start() {
        let folder = std::env::temp_dir().join(format!("pendevo-own-line-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let log = folder.join("app.log");
        append_own_line(&log, Some(now_ms() - 123_000), "No HTTP answer", AMBER);
        let text = std::fs::read_to_string(&log).unwrap();
        assert_eq!(text, "\x1b[93m[00:02:03] No HTTP answer\x1b[0m\n");
        let _ = std::fs::remove_dir_all(folder);
    }
}
