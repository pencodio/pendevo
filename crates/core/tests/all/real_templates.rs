//! Milestone 6 "done when", with real downloads and servers: each template creates a project
//! that starts and serves its home page; the Joomla and WordPress installers reach their
//! database step and finish with a database and user made the way Databases makes them.
//!
//! Run with `cargo test -p pendevo-core --test all real_templates:: -- --ignored --nocapture`. The
//! components are shared with `real_services.rs` in `target\tmp\real-config`; the tests also
//! download Joomla, WordPress, Composer packages and npm packages.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::common::{Setup, clock, http_get, release, root, setup, start, wait_for_page};
use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::Step;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::admin::{self, Access};
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::ports::{self, Port};
use pendevo_core::project::{JsEngine, Project, Runtime, Template, WebServer};
use pendevo_core::runtime::mysql::{MysqlServer, run_sql};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::settings::{PortRanges, WebServerKind};
use pendevo_core::templates::{
    CreateStep, Creator, NewProject, RuntimeChoice, ViteFlavour, build_project,
};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The admin password used for the CMS installs (long enough for Joomla's 12 characters).
const PASSWORD: &str = "PenDevo-Test-2026";

fn folder(name: &str) -> PathBuf {
    root().join("www").join(name)
}

/// Builds and creates a project from a template, printing each step.
fn create(setup: &Setup, new: &NewProject, vite: ViteFlavour) -> Project {
    let _ = std::fs::remove_dir_all(&new.folder);
    let project = build_project(new, &PortRanges::default(), &[], &ports::is_free).unwrap();
    let downloader = Downloader::new();
    let creator = Creator {
        task: 0,
        paths: &setup.paths,
        settings: &setup.settings,
        downloader: &downloader,
        clock: clock(),
    };
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let mut last = String::new();
    let result = creator.create(
        &project,
        vite,
        &mut |step| {
            let line = match step {
                CreateStep::Checking => "checking the latest release".to_owned(),
                CreateStep::Package(step) => format!("{step:?}")
                    .split([' ', '{'])
                    .next()
                    .unwrap_or("")
                    .to_owned(),
                CreateStep::Running { label } => label,
                CreateStep::RemovingFiles => "removing the files it made".to_owned(),
            };
            if line != last {
                println!(
                    "[{:>5.1}s] {} {line}",
                    started.elapsed().as_secs_f32(),
                    new.name
                );
                last = line;
            }
        },
        &cancel,
    );
    if let Err(error) = result {
        panic!("creating {} failed: {error}", new.name);
    }
    println!(
        "[{:>5.1}s] {} created on port {}",
        started.elapsed().as_secs_f32(),
        new.name,
        project.backend_port()
    );
    project
}

/// Creates a project into a missing folder and presses Cancel `after` the first step that
/// `stage` picks, then checks that the create ended within `limit` of the Cancel and made
/// nothing that stays.
fn create_and_cancel(
    setup: &Setup,
    new: &NewProject,
    stage: &(dyn Fn(&CreateStep) -> bool + Sync),
    after: Duration,
    limit: Duration,
) {
    let _ = std::fs::remove_dir_all(&new.folder);
    let project = build_project(new, &PortRanges::default(), &[], &ports::is_free).unwrap();
    let downloader = Downloader::new();
    let creator = Creator {
        task: 0,
        paths: &setup.paths,
        settings: &setup.settings,
        downloader: &downloader,
        clock: clock(),
    };
    let cancel = AtomicBool::new(false);
    let stage_reached = AtomicBool::new(false);
    let cancelled_at: Mutex<Option<Instant>> = Mutex::new(None);
    let started = Instant::now();
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stage_reached.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::thread::sleep(after);
            println!(
                "[{:>5.1}s] {} Cancel",
                started.elapsed().as_secs_f32(),
                new.name
            );
            *cancelled_at.lock().unwrap() = Some(Instant::now());
            cancel.store(true, Ordering::SeqCst);
        });
        let mut last = String::new();
        let result = creator.create(
            &project,
            ViteFlavour::React,
            &mut |step| {
                let line = match &step {
                    CreateStep::Checking => "checking the latest release".to_owned(),
                    CreateStep::Package(package) => format!("{package:?}")
                        .split([' ', '{'])
                        .next()
                        .unwrap_or("")
                        .to_owned(),
                    CreateStep::Running { label } => label.clone(),
                    CreateStep::RemovingFiles => "removing the files it made".to_owned(),
                };
                if line != last {
                    println!(
                        "[{:>5.1}s] {} {line}",
                        started.elapsed().as_secs_f32(),
                        new.name
                    );
                    last = line;
                }
                if stage(&step) {
                    stage_reached.store(true, Ordering::SeqCst);
                }
            },
            &cancel,
        );
        // Lets the canceller end when the create failed before the stage.
        stage_reached.store(true, Ordering::SeqCst);
        result
    });
    let ended = Instant::now();
    println!(
        "[{:>5.1}s] {} ended: {result:?}",
        started.elapsed().as_secs_f32(),
        new.name
    );
    assert!(result.is_err(), "{} was not cancelled", new.name);
    let cancelled_at = cancelled_at
        .lock()
        .unwrap()
        .expect("Cancel was not pressed");
    assert!(cancelled_at <= ended, "{} failed before Cancel", new.name);
    let took = ended - cancelled_at;
    println!("{} stopped {} ms after Cancel", new.name, took.as_millis());
    assert!(took <= limit, "{} took {took:?} to stop", new.name);
    assert!(!new.folder.exists(), "{} folder stays", new.name);
    let name = new.name.as_str();
    assert!(!setup.paths.project_logs(name).exists(), "{name} logs stay");
    assert!(
        !setup.paths.project_etc(name).exists(),
        "{name} config stays"
    );
    assert!(
        !setup.paths.data().join("projects").join(name).exists(),
        "{name} settings stay"
    );
}

fn php_choice(setup: &Setup, kind: WebServerKind, node: Option<String>) -> RuntimeChoice {
    let version = match kind {
        WebServerKind::Apache => setup.apache.version.clone(),
        WebServerKind::Nginx => setup.nginx.version.clone(),
    };
    RuntimeChoice::Php {
        php: setup.php.version.clone(),
        web_server: WebServer { kind, version },
        node,
        workers: 2,
    }
}

fn new_project(name: &str, template: Template, runtime: RuntimeChoice) -> NewProject {
    NewProject {
        name: name.to_owned(),
        folder: folder(name),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template,
        runtime,
    }
}

/// Sends a form like a browser and returns the response.
fn http_post(port: Port, path: &str, form: &[(&str, &str)]) -> String {
    let mut body = String::new();
    for (key, value) in form {
        if !body.is_empty() {
            body.push('&');
        }
        body.push_str(&format!("{}={}", encode(key), encode(value)));
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port.0)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Percent-encodes a form value.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Creates a database and a user with access to it, as screens 2.3 and 2.4 do.
fn create_database_and_user(setup: &Setup, instance: &Instance, database: &str, user: &str) {
    let mut sql = vec![
        format!("DROP DATABASE IF EXISTS `{database}`;"),
        format!("DROP USER IF EXISTS '{user}'@'localhost', '{user}'@'127.0.0.1', '{user}'@'::1';"),
        admin::create_database(database, admin::DEFAULT_CHARSET, admin::DEFAULT_COLLATION).unwrap(),
    ];
    sql.extend(
        admin::create_user(
            user,
            PASSWORD,
            &Access::Databases(vec![database.to_owned()]),
        )
        .unwrap(),
    );
    run_sql(&setup.paths, instance, &sql.join("\n")).unwrap();
}

fn header<'a>(response: &'a str, name: &str) -> Option<&'a str> {
    for line in response.lines() {
        if line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case(name)
        {
            return Some(value.trim());
        }
    }
    None
}

#[test]
#[ignore = "downloads PHP, Apache, Nginx, MySQL, WordPress and Joomla; run with --ignored"]
fn php_templates_serve_and_the_cms_installers_finish() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Mysql, "8.4.")]);
    let catalog = Catalog::built_in().unwrap();
    let mysql = release(&catalog, ComponentKind::Mysql, "8.4.");
    let mut instance = Instance {
        pinned_build: None,
        name: "mysql-templates".to_owned(),
        engine: Engine::Mysql,
        version: mysql.version,
        port: Port(13308),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let mut server = MysqlServer::new(&setup.paths, clock());
    server.start(&mut instance).unwrap();

    // Blank with PHP: the folder stays empty until the user fills it.
    let blank = create(
        &setup,
        &new_project(
            "tpl-blank",
            Template::Blank,
            php_choice(&setup, WebServerKind::Nginx, None),
        ),
        ViteFlavour::React,
    );
    assert_eq!(std::fs::read_dir(&blank.folder).unwrap().count(), 0);
    std::fs::write(blank.folder.join("index.php"), "<?php phpinfo();\n").unwrap();
    let runner = ProjectRunner::prepare(&setup.paths, &setup.settings, &blank, clock()).unwrap();
    start(&runner);
    let page = wait_for_page(
        blank.backend_port(),
        "tpl-blank.localhost",
        "PHP Version",
        Duration::from_secs(10),
    );
    assert!(page.text.contains("PHP Version"), "{}", page.text);
    runner.stop();

    // Existing folder with PHP files.
    let existing_folder = folder("tpl-existing");
    let _ = std::fs::remove_dir_all(&existing_folder);
    std::fs::create_dir_all(&existing_folder).unwrap();
    std::fs::write(
        existing_folder.join("index.php"),
        "<?php echo 'existing ' . 'folder';",
    )
    .unwrap();
    let mut new = new_project(
        "tpl-existing",
        Template::Existing,
        php_choice(&setup, WebServerKind::Apache, None),
    );
    new.folder = existing_folder;
    let project = build_project(&new, &PortRanges::default(), &[], &ports::is_free).unwrap();
    let downloader = Downloader::new();
    let creator = Creator {
        task: 0,
        paths: &setup.paths,
        settings: &setup.settings,
        downloader: &downloader,
        clock: clock(),
    };
    creator
        .create(
            &project,
            ViteFlavour::React,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
    let runner = ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
    start(&runner);
    let page = wait_for_page(
        project.backend_port(),
        "tpl-existing.localhost",
        "existing folder",
        Duration::from_secs(10),
    );
    assert!(page.text.contains("existing folder"), "{}", page.text);
    runner.stop();

    // WordPress on Nginx: the installer opens at its database step; with a database and user
    // it writes wp-config.php and installs.
    let wordpress = create(
        &setup,
        &new_project(
            "tpl-wordpress",
            Template::WordPress,
            php_choice(&setup, WebServerKind::Nginx, None),
        ),
        ViteFlavour::React,
    );
    assert!(wordpress.folder.join("wp-load.php").is_file());
    let runner =
        ProjectRunner::prepare(&setup.paths, &setup.settings, &wordpress, clock()).unwrap();
    start(&runner);
    let port = wordpress.backend_port();
    let host = format!("127.0.0.1:{port}");
    let home = http_get(port, &host, "/").unwrap();
    assert_eq!(home.status, 302, "{}", home.text);
    assert!(
        header(&home.text, "Location")
            .unwrap()
            .contains("setup-config.php"),
        "{}",
        home.text
    );
    let step = http_get(port, &host, "/wp-admin/setup-config.php?step=1").unwrap();
    assert!(
        step.text.contains("name=\"dbname\""),
        "no database step:\n{}",
        step.text
    );
    println!("WordPress reached its database step");
    create_database_and_user(&setup, &instance, "wp_blog", "wp_user");
    let db_host = format!("127.0.0.1:{}", instance.port);
    let written = http_post(
        port,
        "/wp-admin/setup-config.php?step=2",
        &[
            ("dbname", "wp_blog"),
            ("uname", "wp_user"),
            ("pwd", PASSWORD),
            ("dbhost", &db_host),
            ("prefix", "wp_"),
            ("language", ""),
            ("submit", "Submit"),
        ],
    );
    assert!(
        wordpress.folder.join("wp-config.php").is_file(),
        "wp-config.php was not written:\n{written}"
    );
    let config = std::fs::read_to_string(wordpress.folder.join("wp-config.php")).unwrap();
    assert!(
        config.contains("define( 'WP_HOME'"),
        "the site address settings are missing:\n{config}"
    );
    let installed = http_post(
        port,
        "/wp-admin/install.php?step=2",
        &[
            ("weblog_title", "PenDevo Blog"),
            ("user_name", "admin"),
            ("admin_password", PASSWORD),
            ("admin_password2", PASSWORD),
            ("pw_weak", "on"),
            ("admin_email", "admin@example.com"),
            ("blog_public", "0"),
            ("language", ""),
        ],
    );
    assert!(
        installed.contains("Success!"),
        "WordPress did not install:\n{installed}"
    );
    let page = wait_for_page(port, &host, "PenDevo Blog", Duration::from_secs(10));
    assert!(page.text.contains("PenDevo Blog"), "{}", page.text);
    println!("WordPress installed");
    // Opened on another name (a new domain suffix), the admin does not redirect back to the
    // address WordPress was installed on.
    let admin = http_get(port, "tpl-wordpress.test", "/wp-admin/").unwrap();
    let location = header(&admin.text, "Location").unwrap_or_default();
    assert!(
        location.starts_with("http://tpl-wordpress.test/"),
        "the admin redirected to {location}"
    );
    // A WordPress project made before (no site address settings, wp-config.php read-only)
    // redirects to its old address until PenDevo adds the settings.
    let config_path = wordpress.folder.join("wp-config.php");
    let block_start = config.find("// Added by PenDevo").unwrap();
    let block_end = block_start + config[block_start..].find("\n}\n").unwrap() + 3;
    let old_config = format!("{}{}", &config[..block_start], &config[block_end..]);
    std::fs::write(&config_path, &old_config).unwrap();
    let mut permissions = std::fs::metadata(&config_path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&config_path, permissions).unwrap();
    let admin = http_get(port, "tpl-wordpress.test", "/wp-admin/").unwrap();
    let location = header(&admin.text, "Location").unwrap_or_default();
    assert!(
        !location.starts_with("http://tpl-wordpress.test/"),
        "without the settings WordPress should keep its old address: {location}"
    );
    assert!(
        pendevo_core::wordpress::add_site_address(
            &setup.paths,
            "tpl-wordpress",
            &wordpress.folder,
            "20261202-000000"
        )
        .unwrap()
    );
    assert!(
        std::fs::metadata(&config_path)
            .unwrap()
            .permissions()
            .readonly()
    );
    assert!(!setup.paths.backups().join("wordpress").exists());
    let admin = http_get(port, "tpl-wordpress.test", "/wp-admin/").unwrap();
    let location = header(&admin.text, "Location").unwrap_or_default();
    assert!(
        location.starts_with("http://tpl-wordpress.test/"),
        "after the change the admin redirected to {location}"
    );
    let mut permissions = std::fs::metadata(&config_path).unwrap().permissions();
    #[allow(
        clippy::permissions_set_readonly_false,
        reason = "the test makes the file writable again to clean up"
    )]
    permissions.set_readonly(false);
    std::fs::set_permissions(&config_path, permissions).unwrap();
    println!("WordPress follows a renamed domain after the change, read-only kept");
    runner.stop();

    // Joomla on Apache: the web installer opens with its database fields; the install is
    // finished with Joomla's own CLI installer.
    let joomla = create(
        &setup,
        &new_project(
            "tpl-joomla",
            Template::Joomla,
            php_choice(&setup, WebServerKind::Apache, None),
        ),
        ViteFlavour::React,
    );
    assert!(
        joomla
            .folder
            .join("installation")
            .join("joomla.php")
            .is_file()
    );
    let runner = ProjectRunner::prepare(&setup.paths, &setup.settings, &joomla, clock()).unwrap();
    println!("planned installs: {:?}", runner.planned_installs());
    start(&runner);
    let port = joomla.backend_port();
    let host = format!("127.0.0.1:{port}");
    let home = http_get(port, &host, "/").unwrap();
    assert!(home.status == 302 || home.status == 303, "{}", home.text);
    assert!(
        header(&home.text, "Location")
            .unwrap()
            .contains("installation"),
        "{}",
        home.text
    );
    let installer = http_get(port, &host, "/installation/index.php").unwrap();
    assert_eq!(installer.status, 200, "{}", installer.text);
    assert!(
        installer.text.contains("jform_db_host"),
        "no database step:\n{}",
        installer.text
    );
    println!("Joomla reached its database step");
    create_database_and_user(&setup, &instance, "jm_site", "jm_user");
    let line = runner
        .php_line(&format!(
            "installation\\joomla.php install --no-interaction --site-name=\"PenDevo Site\" --admin-user=\"PenDevo Admin\" --admin-username=admin --admin-password={PASSWORD} --admin-email=admin@example.com --db-type=mysqli --db-host={db_host} --db-user=jm_user --db-pass={PASSWORD} --db-name=jm_site --db-prefix=jos_ --db-encryption=0"
        ))
        .unwrap();
    if let Err(error) = runner.run_once(
        "joomla install",
        &line,
        "create.log",
        Duration::from_secs(300),
        &AtomicBool::new(false),
    ) {
        panic!("Joomla CLI install failed: {error}");
    }
    let page = wait_for_page(port, &host, "PenDevo Site", Duration::from_secs(10));
    assert!(page.text.contains("PenDevo Site"), "{}", page.text);
    println!("Joomla installed");
    runner.stop();

    server.stop();
}

#[test]
#[ignore = "downloads Composer, Laravel and npm packages; run with --ignored"]
fn laravel_template_serves_its_home_page() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24."), (ComponentKind::Composer, "")]);
    let catalog = Catalog::built_in().unwrap();
    let node = release(&catalog, ComponentKind::Node, "24.");
    let laravel = create(
        &setup,
        &new_project(
            "tpl-laravel",
            Template::Laravel,
            php_choice(&setup, WebServerKind::Nginx, Some(node.version)),
        ),
        ViteFlavour::React,
    );
    assert!(laravel.folder.join("artisan").is_file());
    assert!(laravel.folder.join("vendor").join("autoload.php").is_file());
    let runner = ProjectRunner::prepare(&setup.paths, &setup.settings, &laravel, clock()).unwrap();
    println!("planned installs: {:?}", runner.planned_installs());
    start(&runner);
    let page = wait_for_page(
        laravel.backend_port(),
        "tpl-laravel.localhost",
        "Laravel",
        Duration::from_secs(30),
    );
    assert_eq!(page.status, 200, "{}", page.text);
    assert!(page.text.contains("Laravel"), "{}", page.text);
    for status in runner.statuses() {
        println!("{status:?}");
    }
    runner.stop();
}

#[test]
#[ignore = "downloads Node.js and npm packages; run with --ignored"]
fn node_templates_serve_their_home_pages() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24.")]);
    let catalog = Catalog::built_in().unwrap();
    let node = release(&catalog, ComponentKind::Node, "24.");
    let choice = RuntimeChoice::Js {
        engine: JsEngine::Node,
        version: node.version,
    };
    let cases = [
        ("tpl-next", Template::NextJs, ViteFlavour::React, "__next"),
        (
            "tpl-nuxt",
            Template::Nuxt,
            ViteFlavour::React,
            "<div id=\"__nuxt\">",
        ),
        (
            "tpl-vite",
            Template::Vite,
            ViteFlavour::React,
            "id=\"root\"",
        ),
        (
            "tpl-vite-vue",
            Template::Vite,
            ViteFlavour::Vue,
            "id=\"app\"",
        ),
    ];
    for (name, template, vite, marker) in cases {
        let project = create(&setup, &new_project(name, template, choice.clone()), vite);
        assert!(project.folder.join("package.json").is_file());
        assert!(
            !project.folder.join("node_modules").exists(),
            "the scaffolder installed packages"
        );
        let Runtime::Js(js) = &project.runtime else {
            panic!("Node expected")
        };
        let runner =
            ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
        start(&runner);
        let page = wait_for_page(
            js.app_port,
            &format!("{name}.localhost"),
            marker,
            Duration::from_secs(60),
        );
        assert_eq!(page.status, 200, "{}", page.text);
        assert!(
            page.text.contains(marker),
            "{name}: no {marker}:\n{}",
            page.text
        );
        println!(
            "{name} serves its home page; dev server says {:?}",
            runner.local_url()
        );
        runner.stop();
    }
}

#[test]
#[ignore = "runs Composer and npm; run with --ignored"]
fn a_cancel_during_composer_or_npm_deletes_the_new_folder() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24."), (ComponentKind::Composer, "")]);
    let catalog = Catalog::built_in().unwrap();
    let node = release(&catalog, ComponentKind::Node, "24.");
    let scaffolder = |step: &CreateStep| matches!(step, CreateStep::Running { .. });
    create_and_cancel(
        &setup,
        &new_project(
            "tpl-cancel-laravel",
            Template::Laravel,
            php_choice(&setup, WebServerKind::Nginx, Some(node.version.clone())),
        ),
        &scaffolder,
        Duration::from_secs(4),
        SCAFFOLDER_STOP,
    );
    create_and_cancel(
        &setup,
        &new_project(
            "tpl-cancel-vite",
            Template::Vite,
            RuntimeChoice::Js {
                engine: JsEngine::Node,
                version: node.version,
            },
        ),
        &scaffolder,
        Duration::from_secs(4),
        SCAFFOLDER_STOP,
    );
}

/// How long a scaffolder may take to stop and have its folder deleted after Cancel.
const SCAFFOLDER_STOP: Duration = Duration::from_secs(15);

/// How long a CMS download or unpack may take to stop after Cancel (design updates: Cancel
/// stops every stage within a second).
const CMS_STOP: Duration = Duration::from_secs(1);

/// Picks the first progress report of the release download that has received bytes.
fn downloading(step: &CreateStep) -> bool {
    matches!(step, CreateStep::Package(Step::Downloading { done, .. }) if *done > 0)
}

/// Picks the progress report of the unpack once a few hundred files are out.
fn unpacking(step: &CreateStep) -> bool {
    matches!(step, CreateStep::Package(Step::Unpacking { done, .. }) if *done >= 300)
}

#[test]
#[ignore = "downloads Joomla; run with --ignored"]
fn a_cancel_during_the_joomla_download_or_unpack_deletes_the_new_folder() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    for (stage, name) in [
        (
            downloading as fn(&CreateStep) -> bool,
            "tpl-cancel-joomla-download",
        ),
        (unpacking, "tpl-cancel-joomla-unpack"),
    ] {
        create_and_cancel(
            &setup,
            &new_project(
                name,
                Template::Joomla,
                php_choice(&setup, WebServerKind::Apache, None),
            ),
            &stage,
            Duration::ZERO,
            CMS_STOP,
        );
    }
}

#[test]
#[ignore = "downloads WordPress; run with --ignored"]
fn a_cancel_during_the_wordpress_download_or_unpack_deletes_the_new_folder() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    for (stage, name) in [
        (
            downloading as fn(&CreateStep) -> bool,
            "tpl-cancel-wordpress-download",
        ),
        (unpacking, "tpl-cancel-wordpress-unpack"),
    ] {
        create_and_cancel(
            &setup,
            &new_project(
                name,
                Template::WordPress,
                php_choice(&setup, WebServerKind::Nginx, None),
            ),
            &stage,
            Duration::ZERO,
            CMS_STOP,
        );
    }
}
