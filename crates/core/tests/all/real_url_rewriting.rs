//! Roadmap 37.7: URL rewriting on Nginx, checked with the real Nginx and PHP builds through
//! the engine. A PHP folder with a front controller `index.php`: Files only gives 404 for
//! `/about`, Send to index.php gives the front controller, and Save restarts only Nginx
//! (php-cgi keeps its process). Then Auto with nothing in the folder gives 404 again, and a
//! Laravel-like `.htaccess` added while Nginx runs makes the folder watch reload Nginx:
//! `/about` answers without restarting php-cgi. The project's web root is its folder, so the
//! `.htaccess` is a watched file of the project folder; a web root in a subfolder is not
//! watched (roadmap 39.7) and is read again when the page opens, on focus and on Start.
//!
//! Run with `cargo test -p pendevo-core --test all real_url_rewriting:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::time::{Duration, Instant};

use pendevo_core::api::{Command, ProcessKind, ProcessState, Snapshot};
use pendevo_core::ports::Port;
use pendevo_core::project::{Project, ProjectId, UrlRewriting};
use pendevo_core::project_check::url_rewriting::RewriteMode;
use pendevo_core::settings::WebServerKind;

use crate::common::{
    Response, TestEngine, blank_project, http_get, php_runtime, poll_snapshot, root, setup,
    web_server,
};

/// The project's backend port (Nginx) and its php-cgi port.
const PORTS: (u16, u16) = (19790, 19791);

/// The front controller: every answer says it came from `index.php` and which URL it got.
const INDEX_PHP: &str = "<?php echo 'front controller uri=' . $_SERVER['REQUEST_URI'] . ' end';\n";

/// What Laravel's `public/.htaccess` does: send what is not a file or folder to `index.php`.
const HTACCESS: &str = "<IfModule mod_rewrite.c>\n    RewriteEngine On\n    RewriteCond %{REQUEST_FILENAME} !-d\n    RewriteCond %{REQUEST_FILENAME} !-f\n    RewriteRule ^ index.php [L]\n</IfModule>\n";

/// Asks the project's Nginx for a path.
///
/// * `path` - the URL path.
fn get(path: &str) -> Option<Response> {
    http_get(Port(PORTS.0), "rewrite-check.localhost", path)
}

/// Asks for a path until the answer passes a check or the time is up.
///
/// * `path` - the URL path.
/// * `what` - what is awaited, for the panic message.
/// * `check` - what the answer must show.
fn wait_for_answer(path: &str, what: &str, check: &dyn Fn(&Response) -> bool) -> Response {
    let started = Instant::now();
    loop {
        if let Some(response) = get(path)
            && check(&response)
        {
            return response;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "timed out waiting for {what}; last answer: {:?}",
            get(path).map(|response| response.text)
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Returns whether an answer came from the front controller.
fn from_front_controller(response: &Response) -> bool {
    response.status == 200 && response.text.contains("front controller uri=/about end")
}

/// Returns the PID of a running process of the project.
///
/// * `snapshot` - the engine's snapshot.
/// * `name` - the project.
/// * `kind` - php-cgi or the web server.
fn pid_of(snapshot: &Snapshot, name: &ProjectId, kind: ProcessKind) -> Option<u32> {
    let view = snapshot
        .projects
        .iter()
        .find(|view| &view.project.name == name)?;
    view.processes
        .iter()
        .find(|process| process.kind == kind && process.state == ProcessState::Running)
        .and_then(|process| process.pid)
}

/// Returns the project as the engine shows it.
fn project_of(snapshot: &Snapshot, name: &ProjectId) -> Project {
    snapshot
        .projects
        .iter()
        .find(|view| &view.project.name == name)
        .unwrap()
        .project
        .clone()
}

/// Saves a project with another URL rewriting setting, as the Proxy tab's Save does.
///
/// * `core` - the engine.
/// * `name` - the project.
/// * `setting` - the new setting.
fn save_setting(core: &TestEngine, name: &ProjectId, setting: UrlRewriting) {
    let mut changed = project_of(&core.snapshot(), name);
    changed.url_rewriting = setting;
    core.send(Command::SaveProject(pendevo_core::api::Save::new(
        changed, None,
    )));
    poll_snapshot(core, Duration::from_secs(10), &|snapshot| {
        project_of(snapshot, name).url_rewriting == setting
    })
    .expect("the setting is saved");
}

/// Waits until the project's php-cgi and Nginx both run, and returns their PIDs.
fn running_pids(core: &TestEngine, name: &ProjectId) -> (u32, u32) {
    let snapshot = poll_snapshot(core, Duration::from_secs(60), &|snapshot| {
        pid_of(snapshot, name, ProcessKind::FastCgi).is_some()
            && pid_of(snapshot, name, ProcessKind::WebServer).is_some()
    })
    .expect("php-cgi and Nginx run");
    (
        pid_of(&snapshot, name, ProcessKind::FastCgi).unwrap(),
        pid_of(&snapshot, name, ProcessKind::WebServer).unwrap(),
    )
}

#[test]
#[ignore = "runs the real Nginx and PHP builds"]
fn url_rewriting_on_real_nginx() {
    let setup = setup(&[]);
    let folder = root().join("www").join("rewrite-check");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("index.php"), INDEX_PHP).unwrap();
    let runtime = php_runtime(
        &setup.php.version,
        web_server(&setup, WebServerKind::Nginx),
        PORTS,
        2,
    );
    let mut project = blank_project("rewrite-check", &folder, runtime);
    project.url_rewriting = UrlRewriting::FilesOnly;
    pendevo_core::project::save(setup.paths.data(), &project).unwrap();
    let name = project.name;
    let core = TestEngine::start(setup.paths);
    core.send(Command::StartProject(name.clone()));
    let (cgi_pid, _) = running_pids(&core, &name);

    // Files only: the folder's own file answers, /about gives 404.
    let home = wait_for_answer("/", "the home page", &|response| response.status == 200);
    assert!(
        home.text.contains("front controller uri=/ end"),
        "{}",
        home.text
    );
    let about = get("/about").expect("an answer");
    assert_eq!(about.status, 404, "Files only: {}", about.text);
    println!("Files only: /about gave {}", about.status);

    // Send to index.php: Save restarts only Nginx; /about reaches the front controller.
    save_setting(&core, &name, UrlRewriting::FrontController);
    let about = wait_for_answer("/about", "Send to index.php", &from_front_controller);
    println!("Send to index.php: /about gave {}", about.status);
    let (cgi_after_save, _) = running_pids(&core, &name);
    assert_eq!(cgi_after_save, cgi_pid, "saving kept php-cgi running");

    // Auto with nothing in the folder: Files only again.
    save_setting(&core, &name, UrlRewriting::Auto);
    let about = wait_for_answer("/about", "Auto finding nothing", &|response| {
        response.status == 404
    });
    println!("Auto, nothing found: /about gave {}", about.status);
    let snapshot = core.snapshot();
    let found = snapshot
        .projects
        .iter()
        .find(|view| view.project.name == name)
        .and_then(|view| view.url_rewriting.clone())
        .expect("a PHP project has its URL rewriting");
    assert_eq!(found.mode, RewriteMode::FilesOnly);
    let (cgi_before, nginx_before) = running_pids(&core, &name);

    // A Laravel-like .htaccess while Nginx runs: the watch reloads Nginx.
    std::fs::write(folder.join(".htaccess"), HTACCESS).unwrap();
    let started = Instant::now();
    let about = wait_for_answer(
        "/about",
        "the reload after .htaccess",
        &from_front_controller,
    );
    println!(
        "Auto after .htaccess: /about gave {} after {:?}",
        about.status,
        started.elapsed()
    );
    let snapshot = poll_snapshot(&core, Duration::from_secs(10), &|snapshot| {
        snapshot
            .projects
            .iter()
            .find(|view| view.project.name == name)
            .and_then(|view| view.url_rewriting.as_ref())
            .is_some_and(|found| found.mode == RewriteMode::FrontController)
    })
    .expect("the view shows Send to index.php");
    let view = snapshot
        .projects
        .iter()
        .find(|view| view.project.name == name)
        .unwrap();
    assert_eq!(
        view.url_rewriting.as_ref().unwrap().reason,
        ".htaccess sends to index.php"
    );
    let (cgi_after, nginx_after) = running_pids(&core, &name);
    assert_eq!(cgi_after, cgi_before, "the reload kept php-cgi running");
    assert_eq!(
        nginx_after, nginx_before,
        "a reload keeps the Nginx master process"
    );
    let failed: Vec<String> = snapshot
        .notices
        .iter()
        .map(|notice| notice.text.clone())
        .filter(|text| text.contains("Nginx did not take"))
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    println!("php-cgi PID {cgi_after} and Nginx PID {nginx_after} kept through the reload");

    core.send(Command::StopProject(name.clone()));
    poll_snapshot(&core, Duration::from_secs(30), &|snapshot| {
        pid_of(snapshot, &name, ProcessKind::WebServer).is_none()
    })
    .expect("the project stops");
}
