//! Engine tests of the command pipe (roadmap 22.1): a real engine on an empty data folder with
//! one PHP project, served on a test-only pipe name so the tests never meet a real PenDevo.
//! No components are installed, so a start fails the way a missing build does.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use pendevo_core::api::CoreHandle;
use pendevo_core::command_pipe::client::{ClientError, Connection, connect_to};
use pendevo_core::command_pipe::protocol::{
    Action, Answer, FailureKind, PROTOCOL, Request, Target, TargetKind,
};
use pendevo_core::command_pipe::{PipeServer, serve_named};
use pendevo_core::engine;
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::open_pipe;
use pendevo_core::project::Project;

/// An engine with one PHP project, `shop`, and its command pipe.
struct Setup {
    _core: CoreHandle,
    server: Option<PipeServer>,
    pipe: String,
    root: PathBuf,
}

impl Setup {
    /// Connects a client to the test pipe.
    fn client(&self) -> Connection {
        connect_to(&self.pipe).unwrap()
    }

    /// Sends one request on a new connection.
    fn ask(&self, request: Request) -> Result<Answer, ClientError> {
        self.client().send(&request)
    }
}

/// Starts an engine on a fresh root folder with the project `shop` in `<root>\www\shop`,
/// and serves it on a pipe of its own.
///
/// * `name` - a name for the folder and the pipe.
fn start(name: &str) -> Setup {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pipe-{name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("www").join("shop");
    std::fs::create_dir_all(folder.join("public")).unwrap();
    let paths = Paths::at(&root);
    paths.create_folders().unwrap();
    let project: Project = serde_json::from_value(serde_json::json!({
        "name": "shop",
        "folder": folder,
        "domain": "shop.localhost",
        "aliases": ["shop-admin.localhost"],
        "template": "blank",
        "runtime": {
            "kind": "php",
            "php": "8.4.28",
            "web_server": { "kind": "nginx", "version": "1.30.8" },
            "backend_port": 18080,
            "fastcgi_port": 19100,
            "workers": 2
        }
    }))
    .unwrap();
    pendevo_core::project::save(paths.data(), &project).unwrap();
    let core = engine::start(paths, Arc::new(|| {})).unwrap();
    let pipe = format!(
        "\\\\.\\pipe\\PenDevo-test-{name}-{}-{number}",
        std::process::id()
    );
    let server = serve_named(&pipe, core.clone()).unwrap();
    Setup {
        _core: core,
        server: Some(server),
        pipe,
        root,
    }
}

#[test]
fn hello_list_describe_and_find_answer_from_the_snapshot() {
    let setup = start("answers");
    let Answer::Hello(hello) = setup.ask(Request::Hello).unwrap() else {
        panic!("expected hello");
    };
    assert_eq!(hello.protocol, PROTOCOL);
    assert_eq!(hello.pid, std::process::id());

    // A list waits until the engine has loaded.
    let Answer::List(list) = setup.ask(Request::List).unwrap() else {
        panic!("expected the list");
    };
    assert_eq!(list.projects.len(), 1);
    assert_eq!(list.projects[0].name, "shop");
    assert_eq!(list.projects[0].status, "stopped");
    assert_eq!(list.projects[0].url, "http://shop.localhost/");
    assert_eq!(list.services.len(), 2);

    let Answer::Project(details) = setup
        .ask(Request::Describe {
            project: "shop".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected the details");
    };
    assert_eq!(
        details.urls,
        ["http://shop.localhost/", "http://shop-admin.localhost/"]
    );
    assert_eq!(details.direct_url, "http://127.0.0.1:18080/");
    assert_eq!(details.builds[0].component, "PHP");
    assert!(details.builds[0].folder.is_none(), "nothing is installed");
    assert!(!details.logs.is_empty());
    assert!(
        details.log_folder.ends_with("shop"),
        "{}",
        details.log_folder.display()
    );
    // The web root has no index file.
    let codes: Vec<&str> = details
        .problems
        .iter()
        .map(|problem| problem.code.as_str())
        .collect();
    assert_eq!(codes, ["index_missing"], "{:?}", details.problems);

    // composer.json is not watched: describe checks the project again before it answers.
    let folder = setup.root.join("www").join("shop");
    std::fs::write(folder.join("index.php"), "<?php echo 'shop';").unwrap();
    std::fs::write(
        folder.join("composer.json"),
        r#"{"require":{"php":"^9.0"}}"#,
    )
    .unwrap();
    let Answer::Project(details) = setup
        .ask(Request::Describe {
            project: "shop".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected the details");
    };
    let php = details
        .problems
        .iter()
        .find(|problem| problem.code == "php_version")
        .unwrap_or_else(|| panic!("no php_version in {:?}", details.problems));
    assert_eq!(php.severity, "problem");
    assert!(php.text.contains("8.4.28"), "{}", php.text);
    assert!(
        details
            .problems
            .iter()
            .all(|problem| problem.code != "index_missing"),
        "{:?}",
        details.problems
    );

    let inside = setup.root.join("www").join("shop").join("public");
    let Answer::Found { project } = setup.ask(Request::FindProject { folder: inside }).unwrap()
    else {
        panic!("expected the project");
    };
    assert_eq!(project, "shop");
    let outside = setup.ask(Request::FindProject {
        folder: setup.root.join("www"),
    });
    match outside {
        Err(ClientError::Failure(failure)) => assert_eq!(failure.kind, FailureKind::NotFound),
        other => panic!("expected not found, got {other:?}"),
    }
}

#[test]
fn a_failed_start_says_why_and_a_stop_of_a_stopped_project_is_done() {
    let setup = start("control");
    let answer = setup
        .ask(Request::Control {
            action: Action::Start,
            target: Target::Named {
                name: "shop".to_owned(),
                kind: None,
            },
            timeout_secs: 30,
        })
        .unwrap();
    let Answer::Control(outcome) = answer else {
        panic!("expected an outcome");
    };
    assert!(!outcome.all_ok());
    let shop = &outcome.targets[0];
    assert_eq!(shop.kind, TargetKind::Project);
    assert_eq!(shop.status, "crashed");
    assert!(shop.message.contains("did not start"), "{}", shop.message);
    assert!(
        shop.message.contains("pendevo start shop"),
        "{}",
        shop.message
    );
    // A start that did not come up tells what needs a look.
    let codes: Vec<&str> = shop
        .problems
        .iter()
        .map(|problem| problem.code.as_str())
        .collect();
    assert_eq!(codes, ["index_missing"], "{:?}", shop.problems);

    let Answer::Control(outcome) = setup
        .ask(Request::Control {
            action: Action::Stop,
            target: Target::AllProjects,
            timeout_secs: 30,
        })
        .unwrap()
    else {
        panic!("expected an outcome");
    };
    assert!(outcome.all_ok(), "{outcome:?}");
    assert_eq!(outcome.targets[0].status, "stopped");
    assert!(
        outcome.targets[0].problems.is_empty(),
        "only a failed start has them"
    );

    let Answer::Control(outcome) = setup.ask(Request::Poweroff { timeout_secs: 30 }).unwrap()
    else {
        panic!("expected an outcome");
    };
    assert!(outcome.targets.is_empty(), "nothing runs: {outcome:?}");

    let unknown = setup.ask(Request::Control {
        action: Action::Start,
        target: Target::Named {
            name: "nope".to_owned(),
            kind: None,
        },
        timeout_secs: 5,
    });
    match unknown {
        Err(ClientError::Failure(failure)) => {
            assert_eq!(failure.kind, FailureKind::NotFound);
            assert!(
                failure.message.contains("pendevo list"),
                "{}",
                failure.message
            );
        }
        other => panic!("expected not found, got {other:?}"),
    }
    let not_installed = setup
        .ask(Request::Control {
            action: Action::Start,
            target: Target::Named {
                name: "proxy".to_owned(),
                kind: Some(TargetKind::Service),
            },
            timeout_secs: 5,
        })
        .unwrap();
    let Answer::Control(outcome) = not_installed else {
        panic!("expected an outcome");
    };
    assert!(!outcome.all_ok());
    assert!(
        outcome.targets[0].message.contains("not installed"),
        "{}",
        outcome.targets[0].message
    );
}

/// Waits for a followed log line.
///
/// * `connection` - the connection that follows the log.
fn next_line(connection: &mut Connection) -> String {
    connection.next_log_line().unwrap().unwrap().text
}

#[test]
fn logs_give_the_last_lines_and_follow_new_ones() {
    let setup = start("logs");
    let Answer::Project(details) = setup
        .ask(Request::Describe {
            project: "shop".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected the details");
    };
    let log = details.logs[0].path.clone();
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "first line\nsecond line\n").unwrap();
    // The log tail reads the file every 100 ms.
    let started = Instant::now();
    loop {
        let Answer::Logs(logs) = setup
            .ask(Request::Logs {
                name: "shop".to_owned(),
                kind: None,
                tail: 1,
                follow: false,
            })
            .unwrap()
        else {
            panic!("expected log lines");
        };
        if logs.lines.len() == 1 {
            assert_eq!(logs.lines[0].text, "second line");
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(5), "{logs:?}");
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut follower = setup.client();
    let Answer::Logs(first) = follower
        .send(&Request::Logs {
            name: "shop".to_owned(),
            kind: Some(TargetKind::Project),
            tail: 10,
            follow: true,
        })
        .unwrap()
    else {
        panic!("expected log lines");
    };
    assert_eq!(first.lines.len(), 2);
    append(&log, "third line\n");
    assert_eq!(next_line(&mut follower), "third line");
    append(&log, "fourth line\n");
    assert_eq!(next_line(&mut follower), "fourth line");
    drop(follower);
}

/// Adds text to the end of a file.
///
/// * `path` - the file.
/// * `text` - the text.
fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

#[test]
fn another_protocol_is_refused_and_the_pipe_has_one_server() {
    let mut setup = start("protocol");
    let mut pipe = open_pipe(&setup.pipe).unwrap();
    pipe.write_all(b"{\"protocol\":99,\"request\":{\"type\":\"list\"}}\n")
        .unwrap();
    let mut line = String::new();
    BufReader::new(pipe).read_line(&mut line).unwrap();
    assert!(line.contains("\"protocol_mismatch\""), "{line}");
    assert!(line.contains("protocol 99"), "{line}");

    // A second server on the same name is refused, so nothing can serve in PenDevo's place.
    let core = engine::start(Paths::at(&setup.root.join("second")), Arc::new(|| {})).unwrap();
    assert!(serve_named(&setup.pipe, core).is_err());

    // Once the server is gone, a client hears that PenDevo is not running.
    drop(setup.server.take());
    let started = Instant::now();
    loop {
        match connect_to(&setup.pipe) {
            Err(ClientError::NotRunning) => break,
            Ok(_) | Err(_) => {
                assert!(
                    started.elapsed() < Duration::from_secs(5),
                    "the pipe stayed"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}
