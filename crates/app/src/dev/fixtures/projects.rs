//! Fixtures of the Projects list screens (1.1 to 1.1o, 0.1), the New project dialogs (1.4 to
//! 1.7) and Share project (1.8): the ten sample projects and their states.

use std::path::PathBuf;

use pendevo_core::api::{
    FolderInfo, HttpCheck, InstanceStatus, Notice, NoticeLevel, ProcessKind, ProcessState,
    ProjectStatus, ProjectView, ProjectWarning, SharedService, Snapshot, SuggestionView, Task,
    TaskKind, TaskState, TerminalProcess,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::ports::Port;
use pendevo_core::project::{InstallStep, JsEngine, Runtime, Template};
use pendevo_core::settings::WebServerKind;
use pendevo_core::templates::detect::PackageManager;

use super::builders::{
    build_id, command, environment, installed_build, js, log_file, php, php_processes, process,
    project, release, running, simple_builds, view,
};
use super::databases::linked_instances;
use super::settings::connect_cloudflare;

/// Returns the ten projects every screen starts with, in list order.
///
/// * `now` - the fixtures' clock.
///
/// Returns their views.
pub(super) fn projects(now: u64) -> Vec<ProjectView> {
    let mut list = vec![
        joomla_demo(now),
        shop_next(now),
        shop_api(now),
        docs_vite(now),
        api_bun(now),
    ];
    list.extend(stopped_projects());
    list
}

/// joomla-demo: Joomla on Apache with PHP 8.3 and Xdebug, running with npm run watch.
///
/// * `now` - the fixtures' clock.
///
/// Returns its view.
fn joomla_demo(now: u64) -> ProjectView {
    let mut joomla = project(
        "joomla-demo",
        Template::Joomla,
        php("8.3.28", WebServerKind::Apache, "2.4.66", 8080, 9100),
    );
    joomla.xdebug = true;
    joomla.environment = environment(&[("APP_ENV", "local"), ("JOOMLA_DEBUG", "1")]);
    joomla.commands.processes = vec![command("watch", "npm run watch")];
    let mut joomla = view(joomla, ProjectStatus::Running);
    joomla.processes = php_processes("apache", "8.3", 8080, 9100);
    joomla
        .processes
        .push(running("watch", "npm run watch", ProcessKind::App, None));
    joomla.last_started_ms = Some(now - 40 * 60_000);
    joomla
}

/// shop-next: Next.js on Node.js 22, crashed on a MySQL connection to ::1.
///
/// * `now` - the fixtures' clock.
///
/// Returns its view.
fn shop_next(now: u64) -> ProjectView {
    let mut shop_next = project(
        "shop-next",
        Template::NextJs,
        js(JsEngine::Node, "22.21.1", 3000),
    );
    shop_next.commands.processes = vec![command("app", "npm run dev -- -p {port}")];
    shop_next.environment = environment(&[
        ("DB_HOST", "localhost"),
        ("DB_PORT", "3307"),
        ("NEXT_TELEMETRY_DISABLED", "1"),
    ]);
    let mut shop_next = view(shop_next, ProjectStatus::Crashed);
    shop_next.framework = Some("Next.js".to_owned());
    shop_next.error = Some(
        "app exited with code 1 · connect ECONNREFUSED ::1:3307 · 0 of 3 automatic restarts used"
            .to_owned(),
    );
    shop_next.processes = vec![
        process(
            "install-npm",
            "npm install",
            ProcessKind::Install,
            ProcessState::Done {
                at_ms: now - 3 * 60_000,
            },
            None,
        ),
        process(
            "app",
            "next dev",
            ProcessKind::App,
            ProcessState::Crashed {
                reason: "connect ECONNREFUSED ::1:3307".to_owned(),
                exit_code: Some(1),
                will_restart: false,
            },
            Some(3000),
        ),
    ];
    shop_next.last_started_ms = Some(now - 3 * 60_000);
    shop_next
}

/// shop-api: Laravel on Nginx with PHP 8.4, running with Vite, queue, schedule and reverb.
///
/// * `now` - the fixtures' clock.
///
/// Returns its view.
fn shop_api(now: u64) -> ProjectView {
    let mut shop_api = project(
        "shop-api",
        Template::Laravel,
        php("8.4.15", WebServerKind::Nginx, "1.30.8", 8081, 9101),
    );
    shop_api.web_root = "public".to_owned();
    shop_api.commands.processes = vec![
        command("vite", "npm run dev"),
        command("queue", "php artisan queue:work"),
        command("schedule", "php artisan schedule:work"),
        command("reverb", "php artisan reverb:start --port={port}"),
    ];
    let mut shop_api = view(shop_api, ProjectStatus::Running);
    shop_api.processes = php_processes("nginx", "8.4", 8081, 9101);
    shop_api
        .processes
        .push(running("vite", "npm run dev", ProcessKind::App, Some(5174)));
    shop_api
        .processes
        .push(running("queue", "queue:work", ProcessKind::App, None));
    let mut schedule = running("schedule", "schedule:work", ProcessKind::App, None);
    schedule.prefix = "sched".to_owned();
    shop_api.processes.push(schedule);
    shop_api.processes.push(running(
        "reverb",
        "reverb:start",
        ProcessKind::App,
        Some(8090),
    ));
    shop_api.last_started_ms = Some(now - 30 * 60_000);
    shop_api
}

/// docs-vite: Vite on Node.js 24, running.
///
/// * `now` - the fixtures' clock.
///
/// Returns its view.
fn docs_vite(now: u64) -> ProjectView {
    let mut docs_vite = project(
        "docs-vite",
        Template::Vite,
        js(JsEngine::Node, "24.11.0", 3001),
    );
    docs_vite.commands.processes = vec![command("app", "npm run dev")];
    docs_vite.environment = environment(&[
        ("VITE_API", "http://shop-api.localhost"),
        ("BROWSER", "none"),
        ("DEBUG", "vite:*"),
    ]);
    let mut docs_vite = view(docs_vite, ProjectStatus::Running);
    docs_vite.framework = Some("Vite".to_owned());
    let mut docs_vite_app = running("app", "npm run dev", ProcessKind::App, Some(3001));
    docs_vite_app.prefix = "vite".to_owned();
    docs_vite.processes = vec![docs_vite_app];
    docs_vite.last_started_ms = Some(now - 20 * 60_000);
    docs_vite
}

/// api-bun: Hono on Bun, running.
///
/// * `now` - the fixtures' clock.
///
/// Returns its view.
fn api_bun(now: u64) -> ProjectView {
    let mut api_bun = project(
        "api-bun",
        Template::Existing,
        js(JsEngine::Bun, "1.3.2", 3002),
    );
    api_bun.commands.processes = vec![command("app", "bun run dev")];
    let mut api_bun = view(api_bun, ProjectStatus::Running);
    api_bun.framework = Some("Hono".to_owned());
    api_bun.processes = vec![running("app", "bun run dev", ProcessKind::App, Some(3002))];
    api_bun.last_started_ms = Some(now - 10 * 60_000);
    api_bun
}

/// The stopped projects of the list: wp-test, blog-wp, crm-laravel, landing-nuxt and
/// legacy-site.
///
/// Returns their views, in list order.
fn stopped_projects() -> Vec<ProjectView> {
    let mut list = Vec::new();
    list.push(view(
        project(
            "wp-test",
            Template::WordPress,
            php("8.2.29", WebServerKind::Nginx, "1.30.8", 8082, 9105),
        ),
        ProjectStatus::Stopped,
    ));
    list.push(view(
        project(
            "blog-wp",
            Template::WordPress,
            php("8.3.28", WebServerKind::Apache, "2.4.66", 8083, 9109),
        ),
        ProjectStatus::Stopped,
    ));
    let mut crm = project(
        "crm-laravel",
        Template::Laravel,
        php("8.4.15", WebServerKind::Nginx, "1.30.8", 8084, 9113),
    );
    crm.commands.processes = vec![command("queue", "php artisan queue:work")];
    list.push(view(crm, ProjectStatus::Stopped));
    let mut nuxt = project(
        "landing-nuxt",
        Template::Nuxt,
        js(JsEngine::Bun, "1.3.2", 3003),
    );
    nuxt.commands.processes = vec![command("app", "nuxt dev")];
    let mut nuxt = view(nuxt, ProjectStatus::Stopped);
    nuxt.framework = Some("Nuxt".to_owned());
    list.push(nuxt);
    list.push(view(
        project(
            "legacy-site",
            Template::Existing,
            php("7.4.33", WebServerKind::Apache, "2.4.66", 8085, 9117),
        ),
        ProjectStatus::Stopped,
    ));
    list
}

/// 1.1b: shop-next reinstalls its dependencies after a Node 22 → 24 change.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn node_starting(snapshot: &mut Snapshot, now: u64) {
    let Some(shop_next) = snapshot
        .projects
        .iter_mut()
        .find(|project| project.name() == "shop-next")
    else {
        return;
    };
    shop_next.project.runtime = js(JsEngine::Node, "24.11.0", 3000);
    shop_next.status = ProjectStatus::Starting;
    shop_next.error = None;
    shop_next.progress = Some(
        "Step 1 of 2 · reinstalling dependencies after the Node 22 → 24 change · 38 s".to_owned(),
    );
    let mut install = process(
        "install-npm",
        "npm ci",
        ProcessKind::Install,
        ProcessState::Running,
        None,
    );
    install.started_ms = Some(now - 38_000);
    let app = process(
        "app",
        "next dev",
        ProcessKind::App,
        ProcessState::Waiting {
            on: "npm ci".to_owned(),
        },
        Some(3000),
    );
    shop_next.processes = vec![install, app];
    shop_next.last_started_ms = Some(now - 38_000);
    snapshot.footer = Some(Notice {
        id: 2,
        level: NoticeLevel::Warning,
        text: "shop-next is starting: npm ci, then next dev on :3000 (start timeout 120 s after install)"
            .to_owned(),
        at_ms: now - 38_000,
        action: None,
    });
}

/// 1.1o, 1.3l and 1.3m: a start waits until the project's URL answers HTTP (roadmap 22.13).
/// shop-next's dev server has opened its port and compiles its first page, so the project is
/// still Starting (1.1o, 1.3l); in 1.3m it gave no answer within the start timeout, so it runs
/// on with a warning while PenDevo keeps checking. In 1.1o landing-nuxt is such a project.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn http_wait(snapshot: &mut Snapshot, screen: &str, now: u64) {
    const GREY: Option<u8> = Some(8);
    const WHITE: Option<u8> = Some(15);
    const CYAN: Option<u8> = Some(14);
    const GREEN: Option<u8> = Some(10);
    const YELLOW: Option<u8> = Some(11);
    let late = screen == "1.3m";
    let paths = snapshot.folders.paths();
    for view in &mut snapshot.projects {
        match view.name() {
            "shop-next" => {
                let started = if late { now - 125_000 } else { now - 12_000 };
                let url = "http://shop-next.localhost".to_owned();
                view.last_started_ms = Some(started);
                view.error = None;
                let mut lines: Vec<&[(&str, Option<u8>)]> = vec![
                    &[("[00:00:00] Starting app: npm run dev -- -p 3000", GREY)],
                    &[("> shop-next@0.1.0 dev", WHITE)],
                    &[("> next dev -p 3000", WHITE)],
                    &[("", None)],
                    &[("   ▲ Next.js 15.5.2", CYAN)],
                    &[
                        ("   - Local:        ", None),
                        ("http://localhost:3000", CYAN),
                    ],
                    &[("", None)],
                    &[(" ✓ ", GREEN), ("Starting...", None)],
                    &[(" ✓ ", GREEN), ("Ready in 2.1s", None)],
                    &[(
                        "[00:00:03] Port 3000 is open · waiting for http://shop-next.localhost to answer",
                        GREY,
                    )],
                    &[(" ○ Compiling / ...", None)],
                ];
                let mut app = running("app", "next dev", ProcessKind::App, Some(3000));
                app.started_ms = Some(started);
                if late {
                    lines.push(&[(
                        "[00:02:03] No HTTP answer from http://shop-next.localhost after 120 s. Still checking.",
                        YELLOW,
                    )]);
                    lines.push(&[(
                        "[00:02:03] A slow first build needs a longer start timeout (Node tab).",
                        YELLOW,
                    )]);
                    view.status = ProjectStatus::Running;
                    view.progress = None;
                    view.http = HttpCheck::NotAnswering {
                        url,
                        after_secs: 120,
                    };
                } else {
                    view.status = ProjectStatus::Starting;
                    view.progress = Some(format!("Waiting for {url} to answer"));
                    view.http = HttpCheck::Waiting {
                        url,
                        since_ms: now - 12_000,
                    };
                }
                app.logs = vec![log_file(
                    paths.project_logs("shop-next").join("app.log"),
                    48_210,
                    started,
                    &lines,
                )];
                view.processes = vec![app];
            }
            "landing-nuxt" if screen == "1.1o" => {
                view.status = ProjectStatus::Running;
                view.last_started_ms = Some(now - 3 * 60_000);
                view.error = None;
                view.http = HttpCheck::NotAnswering {
                    url: "http://landing-nuxt.localhost".to_owned(),
                    after_secs: 120,
                };
                let mut app = running("app", "nuxt dev", ProcessKind::App, Some(3004));
                app.started_ms = Some(now - 3 * 60_000);
                view.processes = vec![app];
            }
            _ => {}
        }
    }
    if screen == "1.1o" {
        snapshot.footer = None;
    }
}

/// 1.1n: joomla-demo and shop-api (a new Laravel project, with no Vite process) have a
/// Node.js, so their terminal icon's tooltip names it; shop-api's `public/hot` is stale.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn terminal_hot(snapshot: &mut Snapshot) {
    for view in &mut snapshot.projects {
        let name = view.name().to_owned();
        if name != "joomla-demo" && name != "shop-api" {
            continue;
        }
        if let Runtime::Php(php) = &mut view.project.runtime {
            php.node = Some("24.11.0".to_owned());
        }
        if name == "shop-api" {
            view.project
                .commands
                .processes
                .retain(|command| command.name != "vite");
            view.processes.retain(|process| process.key != "vite");
            view.warning = Some(ProjectWarning::StaleViteHot);
        }
    }
    if let Some(footer) = &mut snapshot.footer {
        footer.text.push_str(" · shop-api has a stale public/hot");
    }
}

/// 1.1g: projects that are not set up, suggested commands and processes from a terminal.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn blank_states(snapshot: &mut Snapshot, now: u64) {
    let mut list = Vec::new();

    let landing = project(
        "landing",
        Template::Blank,
        js(JsEngine::Node, "24.11.0", 3006),
    );
    let mut landing = view(landing, ProjectStatus::NotSetUp);
    landing.folder_info.exists = true;
    list.push(landing);

    let docs = project(
        "docs-site",
        Template::Existing,
        js(JsEngine::Node, "24.11.0", 4322),
    );
    let mut docs = view(docs, ProjectStatus::NotSetUp);
    docs.framework = Some("Astro".to_owned());
    docs.folder_info.exists = true;
    docs.folder_info.has_package_json = true;
    docs.suggestion = Some(SuggestionView {
        framework: Some("Astro".to_owned()),
        command: "npm run dev -- --port {port} --host 127.0.0.1".to_owned(),
        display_command: "npm run dev -- --port 4322 --host 127.0.0.1".to_owned(),
    });
    list.push(docs);

    let bun_api = project(
        "bun-api",
        Template::Existing,
        js(JsEngine::Bun, "1.3.2", 3004),
    );
    let mut bun_api = view(bun_api, ProjectStatus::InTerminal);
    bun_api.framework = Some("Hono".to_owned());
    bun_api.terminal_process = Some(TerminalProcess {
        image: "bun.exe".to_owned(),
        pid: 18240,
        port: Port(3004),
    });
    list.push(bun_api);

    let vite_lab = project(
        "vite-lab",
        Template::Vite,
        js(JsEngine::Node, "22.21.1", 3005),
    );
    let mut vite_lab = view(vite_lab, ProjectStatus::InTerminal);
    vite_lab.framework = Some("Vite".to_owned());
    vite_lab.warning = Some(ProjectWarning::WrongPort {
        listening: Port(5173),
        expected: Port(3005),
    });
    list.push(vite_lab);

    for project in projects(now) {
        if project.name() == "joomla-demo" || project.name() == "wp-test" {
            list.push(project);
        }
    }
    snapshot.projects = list;
    snapshot.footer = Some(Notice {
        id: 3,
        level: NoticeLevel::Warning,
        text: "vite-lab is on the wrong port · 2 projects not set up yet".to_owned(),
        at_ms: now,
        action: None,
    });
}

/// 1.1h: only the Web proxy's Nginx installed, and the proxy running since that install; the
/// catalog offers the basics.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn first_run(snapshot: &mut Snapshot, now: u64) {
    snapshot.projects.clear();
    snapshot.instances.clear();
    // Install the Web proxy (0.1) has put Nginx in first.
    snapshot.components.installed = vec![installed_build(
        ComponentKind::Nginx,
        "1.30.8",
        "nginx-1.30.8",
        2,
    )];
    // The install from 0.1 starts the proxy as soon as it finishes (roadmap 26.9).
    snapshot.proxy = SharedService {
        state: ProcessState::Running,
        pid: Some(4120),
        port: Some(Port(80)),
        version: Some("1.30.8".to_owned()),
        started_ms: Some(now - 60_000),
        count: Some(0),
        start_page: true,
        ..SharedService::default()
    };
    snapshot.mailpit = SharedService::default();
    snapshot.components.catalog = vec![
        release(ComponentKind::Nginx, "1.30.8", "", 2, false),
        release(ComponentKind::Php, "8.4.15", "NTS x64", 32, false),
        release(ComponentKind::Php, "8.3.28", "NTS x64", 31, false),
        release(ComponentKind::Node, "25.2.0", "", 32, false),
        release(ComponentKind::Node, "24.11.0", "", 31, true),
        release(ComponentKind::Mysql, "8.4.7", "", 260, false),
        release(ComponentKind::Mysql, "8.0.44", "", 250, false),
    ];
    // No notice yet: the footer welcomes the user with the folders, as on a real first start.
    snapshot.footer = None;
}

/// 0.1: the first start, before the Web proxy's Nginx is installed; 0.1b while it downloads
/// ("0.1b-cancelling" after its Cancel was clicked).
///
/// * `snapshot` - the 1.1h snapshot to change.
/// * `screen` - "0.1", "0.1b", "0.1b-cancelling" or "0.1c".
pub(super) fn no_proxy_yet(snapshot: &mut Snapshot, screen: &str) {
    snapshot.components.installed.clear();
    snapshot.proxy = SharedService::default();
    if screen.starts_with("0.1b") {
        snapshot.tasks.push(Task {
            id: 3,
            kind: TaskKind::Install {
                kind: ComponentKind::Nginx,
                version: "1.30.8".to_owned(),
                arch: pendevo_core::builds::Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 880_000,
            total_bytes: Some(2_100_000),
            state: TaskState::Running,
        });
    }
}

/// 1.1m: blog-wp waits for mysql-8.4, which is starting; wp-test was not started because
/// mysql-8.0 did not start; the footer says what blog-wp waits for.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn projects_start_with(snapshot: &mut Snapshot, now: u64) {
    linked_instances(snapshot, "1.1m", now);
    for view in &mut snapshot.instances {
        match view.instance.name.as_str() {
            "mysql-8.4" => {
                view.state = ProcessState::Starting;
                view.busy = Some("Starting".to_owned());
                view.status = InstanceStatus::Starting;
                view.started_ms = Some(now - 7_000);
            }
            "mysql-8.0" => {
                view.state = ProcessState::Crashed {
                    reason: "Port 3308 is in use by another program.".to_owned(),
                    exit_code: Some(1),
                    will_restart: false,
                };
                view.status = InstanceStatus::Crashed;
            }
            _ => {}
        }
    }
    for view in &mut snapshot.projects {
        match view.name() {
            "shop-next" => {
                view.status = ProjectStatus::Running;
                view.error = None;
                view.processes = vec![running("app", "next dev", ProcessKind::App, Some(3000))];
            }
            "wp-test" => {
                view.project.start_with = vec!["mysql-8.0".to_owned()];
                view.status = ProjectStatus::Crashed;
                view.failed_link = Some("mysql-8.0".to_owned());
                view.error = Some(
                    "mysql-8.0 did not start: port 3308 is in use by another program".to_owned(),
                );
                view.last_started_ms = Some(now - 60_000);
            }
            "blog-wp" => {
                view.project.start_with = vec!["mysql-8.4".to_owned()];
                view.status = ProjectStatus::Starting;
                view.busy = false;
                view.waiting_for = Some("mysql-8.4".to_owned());
                view.progress = Some("Waiting for mysql-8.4…".to_owned());
                view.last_started_ms = Some(now - 6_000);
                let mut processes = php_processes("httpd", "8.3", 8084, 9104);
                for process in &mut processes {
                    if process.kind == ProcessKind::FastCgi {
                        process.label = "php-cgi".to_owned();
                    }
                    process.state = ProcessState::Waiting {
                        on: "mysql-8.4".to_owned(),
                    };
                    process.workers = None;
                }
                view.processes = processes;
            }
            _ => {}
        }
    }
    snapshot.footer = Some(Notice {
        id: 2,
        level: NoticeLevel::Info,
        text: "blog-wp is waiting for mysql-8.4 to start; its web server starts next".to_owned(),
        at_ms: now - 6_000,
        action: None,
    });
}

/// The components and folder contents behind the dialogs: PHP 8.4 and 8.3, Apache 2.4.71 and
/// Node.js 24 installed, PHP 8.2 to download; joomla-demo has composer.json and package.json.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn dialogs(snapshot: &mut Snapshot) {
    let installed = [
        (ComponentKind::Php, "8.4.15"),
        (ComponentKind::Php, "8.3.28"),
        (ComponentKind::Apache, "2.4.71"),
        (ComponentKind::Nginx, "1.30.8"),
        (ComponentKind::Node, "24.11.0"),
        (ComponentKind::Bun, "1.3.2"),
    ];
    snapshot.components.installed = simple_builds(&installed);
    snapshot.components.catalog = vec![release(ComponentKind::Php, "8.2.29", "NTS x64", 30, false)];
    snapshot.settings.defaults.php = Some(build_id(snapshot, ComponentKind::Php, "8.3.28"));
    snapshot.settings.defaults.apache = Some(build_id(snapshot, ComponentKind::Apache, "2.4.71"));
    for view in &mut snapshot.projects {
        if view.name() != "joomla-demo" {
            continue;
        }
        view.folder_info = FolderInfo {
            exists: true,
            has_composer_json: true,
            has_package_json: true,
            lockfile: Some("package-lock.json".to_owned()),
            package_manager: Some(PackageManager::Npm),
            scripts: [
                ("watch", "node build.mjs --watch"),
                ("dev", "vite"),
                ("build", "node build.mjs"),
                ("lint", "eslint src"),
            ]
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
            .collect(),
            engines_node: None,
            wordpress: None,
        };
        view.project.commands.install = vec![InstallStep::Composer, InstallStep::Node];
    }
}

/// Returns shop-api's live share on the user's own domain (1.1i, 1.1r, 1.3n).
pub(super) fn live_share() -> pendevo_core::api::ShareView {
    pendevo_core::api::ShareView {
        request: pendevo_core::api::ShareRequest::Named {
            hostname: "shop-api.example.com".to_owned(),
        },
        state: pendevo_core::api::ShareState::Live,
        url: Some("https://shop-api.example.com".to_owned()),
        log: PathBuf::from(r"D:\PenDevo\data\logs\share\named-tunnel.log"),
    }
}

/// Sets up the share screens: 1.8 (own domain, Laravel with Vite running), 1.8b (quick link,
/// WordPress with a fixed address), 1.1i (shop-api shared), 1.1r (its Copy link popup) and 1.1s (a quick link
/// that did not reach shop-api).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
pub(super) fn share_screens(snapshot: &mut Snapshot, screen: &str) {
    snapshot.components.installed.push(installed_build(
        ComponentKind::Cloudflared,
        "2026.11.2",
        "cloudflared-2026.11.2",
        53,
    ));
    if screen != "1.8b" {
        connect_cloudflare(snapshot);
    }
    for view in &mut snapshot.projects {
        match (screen, view.name()) {
            ("1.8", "shop-api") => view.vite_hot = true,
            ("1.8b", "blog-wp") => {
                view.status = ProjectStatus::Running;
                view.folder_info.wordpress =
                    Some(pendevo_core::wordpress::SiteAddress::Fixed { read_only: false });
            }
            ("1.1i" | "1.1r", "shop-api") => view.share = Some(live_share()),
            ("1.1s", "shop-api") => {
                view.share = Some(pendevo_core::api::ShareView {
                    request: pendevo_core::api::ShareRequest::Quick,
                    state: pendevo_core::api::ShareState::NotReachable {
                        reason: pendevo_core::api::ShareProblem::CloudflareNotReady,
                        checking: false,
                    },
                    url: Some("https://calm-river-pick-1234.trycloudflare.com".to_owned()),
                    log: PathBuf::from(r"D:\PenDevo\data\logs\share\shop-api.log"),
                });
            }
            _ => {}
        }
    }
}

/// 1.1fh (no design file; the user guide's front-page picture): the maximised Projects list
/// with most projects running on different PHP versions, web servers and JavaScript runtimes.
/// shop-next runs instead of crashing, wp-test (PHP 8.2, Nginx), crm-laravel (PHP 8.4, Nginx)
/// and legacy-site (PHP 7.4, Apache) run too; only blog-wp and landing-nuxt stay stopped.
/// Nothing crashed and the footer has no warning.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn projects_hero(snapshot: &mut Snapshot, now: u64) {
    for project in &mut snapshot.projects {
        match project.name() {
            "shop-next" => {
                project.status = ProjectStatus::Running;
                project.error = None;
                project.processes = vec![
                    process(
                        "install-npm",
                        "npm install",
                        ProcessKind::Install,
                        ProcessState::Done {
                            at_ms: now - 25 * 60_000,
                        },
                        None,
                    ),
                    running("app", "next dev", ProcessKind::App, Some(3000)),
                ];
                project.last_started_ms = Some(now - 25 * 60_000);
            }
            "wp-test" => {
                project.status = ProjectStatus::Running;
                project.processes = php_processes("nginx", "8.2", 8082, 9105);
                project.last_started_ms = Some(now - 15 * 60_000);
            }
            "crm-laravel" => {
                project.status = ProjectStatus::Running;
                project.processes = php_processes("nginx", "8.4", 8084, 9113);
                project
                    .processes
                    .push(running("queue", "queue:work", ProcessKind::App, None));
                project.last_started_ms = Some(now - 12 * 60_000);
            }
            "legacy-site" => {
                project.status = ProjectStatus::Running;
                project.processes = php_processes("apache", "7.4", 8085, 9117);
                project.last_started_ms = Some(now - 5 * 60_000);
            }
            _ => {}
        }
    }
    snapshot.footer = None;
}
