//! Fixtures of the project page (1.3 to 1.3m): installed versions for the Runtime tab, PHP
//! extensions, missing builds and the logs of the projects whose pages are shown.

use pendevo_core::api::ProjectStatus;
use pendevo_core::api::{
    Hint, HintPiece, InstalledComponent, LiveHint, LiveState, LiveView, PeclOffer, PhpExtension,
    ProcessKind, ProcessState, ProjectView, Snapshot, Task, TaskKind, TaskState, TerminalWindow,
    WatchScriptOffer,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::project::{RunIn, Runtime, Template, UrlRewriting};
use pendevo_core::project_check::url_rewriting::{RewriteMode, UrlRewritingInEffect};
use pendevo_core::settings::WebServerKind;
use pendevo_core::templates::detect::PackageManager;

use super::builders::{
    id, log_file, php, process, project, release, simple_builds, timed_log, view,
};
use super::projects::{http_wait, live_share};

/// 1.3 to 1.3g: installed versions for the Runtime dropdowns, and logs, hints and the
/// terminal window of the projects whose pages are shown.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn project_page(snapshot: &mut Snapshot, screen: &str, now: u64) {
    if screen == "1.3x" {
        // Not a design screen: the PHP tab while the Xdebug DLL downloads.
        snapshot.tasks.push(Task {
            id: 9,
            kind: TaskKind::Xdebug {
                php: "8.4.15".to_owned(),
                php_dir: std::path::PathBuf::from(r"C:\PenDevo\bin\php\8.4.15"),
                projects: vec![id("joomla-demo")],
            },
            step: "Downloading Xdebug".to_owned(),
            done_bytes: 140_000,
            total_bytes: Some(331_776),
            state: TaskState::Running,
        });
    }
    let installed = [
        (ComponentKind::Php, "8.4.15"),
        (ComponentKind::Php, "8.3.28"),
        (ComponentKind::Php, "8.2.29"),
        (ComponentKind::Php, "7.4.33"),
        (ComponentKind::Apache, "2.4.66"),
        (ComponentKind::Nginx, "1.30.8"),
        (ComponentKind::Node, "24.11.0"),
        (ComponentKind::Node, "22.21.1"),
        (ComponentKind::Bun, "1.3.2"),
    ];
    snapshot.components.installed = simple_builds(&installed);
    let php_83 = php_extensions_of(&mut snapshot.components.installed, "8.3.28");
    if screen == "1.3h" {
        snapshot.tasks.push(Task {
            id: 9,
            kind: TaskKind::PeclExtension {
                php: php_83,
                extension: "imagick".to_owned(),
            },
            step: "Downloading imagick 3.8.1".to_owned(),
            done_bytes: 12_000_000,
            total_bytes: Some(30_753_338),
            state: TaskState::Running,
        });
    }
    snapshot.components.catalog = vec![
        release(ComponentKind::Nginx, "1.30.8", "stable", 2, false),
        release(ComponentKind::Node, "24.11.0", "", 31, true),
        release(ComponentKind::Node, "22.21.1", "", 30, true),
    ];
    let paths = snapshot.folders.paths();
    for view in &mut snapshot.projects {
        let logs = paths.project_logs(view.name());
        match view.name() {
            "joomla-demo" => {
                view.has_htaccess = true;
                if let Runtime::Php(php) = &mut view.project.runtime {
                    php.node = Some("24.11.0".to_owned());
                }
            }
            "shop-next" => shop_next_logs(view, &logs, now),
            "shop-api" => shop_api_logs(view, &logs, now),
            "docs-vite" if screen == "1.3g" => docs_vite_terminal(view, &logs, now),
            _ => {}
        }
    }
    if screen == "1.3l" || screen == "1.3m" {
        http_wait(snapshot, screen, now);
    }
    if screen == "1.3r" || screen == "1.3t" {
        long_or_stopped(snapshot, screen);
    }
    if screen == "1.3er" {
        // Not a design screen: 1.3e while the queue worker writes more than 2,000 lines a
        // second, so the Logs tab shows the "high log rate" chip (spec: "Rate hint").
        for view in &mut snapshot.projects {
            if view.name() != "shop-api" {
                continue;
            }
            for process in &mut view.processes {
                if process.key == "queue" {
                    pendevo_core::sync::lock(&process.logs[0].buffer).set_high_rate(true);
                }
            }
        }
    }
    if screen == "1.3n" {
        // shop-api shared on the user's own domain, as in 1.1i.
        for view in &mut snapshot.projects {
            if view.name() == "shop-api" {
                view.share = Some(live_share());
            }
        }
    }
    if screen == "1.3k" {
        // Changed by the pendevo command while the page was open (see set_up_project_page).
        for view in &mut snapshot.projects {
            if view.name() == "joomla-demo" {
                if let Runtime::Php(runtime) = &mut view.project.runtime {
                    runtime.php = "8.4.15".to_owned();
                }
                view.project.php.memory_limit = Some("1G".to_owned());
            }
        }
    }
    if matches!(screen, "1.3q" | "1.3qb" | "1.3qc") {
        url_rewriting(snapshot, screen);
    }
    if matches!(screen, "1.3v" | "1.3vb") {
        live_reload(snapshot, screen);
    }
    if screen == "1.3i" {
        // The PHP 7.4.33 build was deleted, and no other 7.4.33 build is installed.
        snapshot
            .components
            .installed
            .retain(|build| !(build.kind == ComponentKind::Php && build.version == "7.4.33"));
        missing_builds(snapshot, screen);
    }
}

/// 1.3v and 1.3vb: the Live reload row of the Behaviour tab (design updates BX 4). blog-wp, a
/// running WordPress project, has it saved on and a page connected (1.3v); joomla-demo has it
/// saved off, the draft turns it on, and the folder holds cached pages (1.3vb).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
fn live_reload(snapshot: &mut Snapshot, screen: &str) {
    let (name, live) = if screen == "1.3v" {
        (
            "blog-wp",
            LiveView {
                state: LiveState::Watching,
                connected: 1,
                hints: Vec::new(),
                watch_script: Some(WatchScriptOffer {
                    script: "watch".to_owned(),
                    command: "npm run watch".to_owned(),
                    has_node: true,
                }),
            },
        )
    } else {
        (
            "joomla-demo",
            LiveView {
                state: LiveState::Off,
                connected: 0,
                hints: vec![LiveHint {
                    title: "Page cache found.".to_owned(),
                    text: vec![
                        HintPiece::plain("The folder "),
                        HintPiece::code("cache\\page"),
                        HintPiece::plain(
                            " holds cached pages. While System - Page Cache is on, Joomla sends those \
                             copies and a change may not show. Turn it off while you work.",
                        ),
                    ],
                }],
                watch_script: None,
            },
        )
    };
    for view in &mut snapshot.projects {
        if view.name() == name {
            view.status = ProjectStatus::Running;
            view.project.behaviour.live_reload = screen == "1.3v";
            view.project.behaviour.live_skip_paths = if screen == "1.3v" {
                vec!["/wp-admin".to_owned(), "/wp-login.php".to_owned()]
            } else {
                vec!["/administrator".to_owned()]
            };
            view.live = Some(live.clone());
        }
    }
}

/// 1.3q, 1.3qb and 1.3qc: the URL rewriting of the Proxy tab (design updates BB). crm-laravel
/// runs on Nginx and Auto found Laravel (1.3q); tasks-api, a repo cloned from GitHub, runs on
/// Nginx and Auto found no front controller (1.3qb); blog-wp runs on Apache (1.3qc).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
fn url_rewriting(snapshot: &mut Snapshot, screen: &str) {
    let in_effect = |mode: RewriteMode, reason: &str| UrlRewritingInEffect {
        setting: UrlRewriting::Auto,
        mode,
        reason: reason.to_owned(),
        auto_mode: mode,
    };
    if screen == "1.3qb" {
        let mut tasks = project(
            "tasks-api",
            Template::Existing,
            php("8.3.28", WebServerKind::Nginx, "1.30.8", 8086, 9121),
        );
        tasks.folder = std::path::PathBuf::from(r"D:\Code\tasks-api");
        tasks.proxy_read_timeout_secs = 300;
        let mut tasks = view(tasks, ProjectStatus::Running);
        tasks.url_rewriting = Some(in_effect(
            RewriteMode::FilesOnly,
            "no front controller found",
        ));
        snapshot.projects.push(tasks);
        return;
    }
    let (name, found) = match screen {
        "1.3q" => (
            "crm-laravel",
            in_effect(RewriteMode::FrontController, "Laravel detected"),
        ),
        _ => (
            "blog-wp",
            in_effect(RewriteMode::FrontController, "WordPress detected"),
        ),
    };
    for view in &mut snapshot.projects {
        if view.name() == name {
            view.status = ProjectStatus::Running;
            view.url_rewriting = Some(found.clone());
            view.project.proxy_read_timeout_secs = 300;
        }
    }
}

/// 1.1l and 1.3i: builds deleted by hand from `bin` (design updates D.4). legacy-site's PHP
/// 7.4.33 is missing and the catalog has it, so Install is offered; in 1.1l blog-wp's Apache
/// 2.4.66 is missing too, and the catalog no longer has that version, so its Install is
/// greyed.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
pub(super) fn missing_builds(snapshot: &mut Snapshot, screen: &str) {
    let php_id = "php-7a4c3e21";
    let php_folder = "php-7.4.33-nts-Win32-vc15-x64";
    let apache_id = "apache-5d02b9f4";
    let apache_folder = "httpd-2.4.66-250207-win64-VS17";
    for view in &mut snapshot.projects {
        let (kind, id, version, folder, in_catalog) = match view.name() {
            "legacy-site" => (ComponentKind::Php, php_id, "7.4.33", php_folder, true),
            "blog-wp" if screen == "1.1l" => (
                ComponentKind::Apache,
                apache_id,
                "2.4.66",
                apache_folder,
                false,
            ),
            _ => continue,
        };
        if let Runtime::Php(php) = &mut view.project.runtime {
            if kind == ComponentKind::Php {
                php.php = id.to_owned();
            } else {
                php.web_server.version = id.to_owned();
            }
        }
        let pinned = pendevo_core::builds::PinnedBuild {
            version: version.to_owned(),
            folder: folder.to_owned(),
        };
        view.project
            .pinned_builds
            .insert(id.to_owned(), pinned.clone());
        snapshot
            .components
            .pinned
            .push((kind, id.to_owned(), pinned));
        view.missing_builds = vec![pendevo_core::api::MissingBuild {
            kind,
            pin: id.to_owned(),
            version: version.to_owned(),
            folder: folder.to_owned(),
            in_catalog,
        }];
    }
}

/// 1.3c, 1.3d: shop-next crashed on a MySQL connection to ::1.
///
/// * `view` - the project to change.
/// * `logs` - the project's log folder.
/// * `now` - the fixtures' clock.
pub(super) fn shop_next_logs(view: &mut ProjectView, logs: &std::path::Path, now: u64) {
    const GREY: Option<u8> = Some(8);
    const WHITE: Option<u8> = Some(15);
    const CYAN: Option<u8> = Some(14);
    const GREEN: Option<u8> = Some(10);
    const RED: Option<u8> = Some(9);
    const YELLOW: Option<u8> = Some(11);
    view.folder_info.package_manager = Some(PackageManager::Npm);
    view.folder_info.lockfile = Some("package-lock.json".to_owned());
    view.folder_info.engines_node = Some(">=20".to_owned());
    let start = now - 3 * 60_000;
    for process in &mut view.processes {
        match process.key.as_str() {
            "install-npm" => {
                process.logs = vec![log_file(
                    logs.join("install.log"),
                    48_000,
                    start - 60_000,
                    &[&[("up to date, audited 412 packages in 3s", None)]],
                )];
            }
            "app" => {
                process.hint = Some(Hint {
                    text: "The app tried ::1:3307. MySQL listens on 127.0.0.1 only. Set DB_HOST to \
                           127.0.0.1 in the project's .env (Databases › Copy › .env lines gives the right lines)."
                        .to_owned(),
                    copy: None,
                });
                process.logs = vec![log_file(
                    logs.join("app.log"),
                    1_258_291,
                    start,
                    &[
                        &[("[00:01:12] Starting app: npm run dev -- -p 3000", GREY)],
                        &[("> shop-next@0.1.0 dev", WHITE)],
                        &[("> next dev -p 3000", WHITE)],
                        &[("", None)],
                        &[("   ▲ Next.js", CYAN)],
                        &[
                            ("   - Local:        ", None),
                            ("http://localhost:3000", CYAN),
                        ],
                        &[("   - Environments: .env.local", None)],
                        &[("", None)],
                        &[(" ✓ ", GREEN), ("Starting...", None)],
                        &[(" ✓ ", GREEN), ("Ready in 2.1s", None)],
                        &[(" ○ Compiling / ...", None)],
                        &[(" ⨯ Error: connect ECONNREFUSED ::1:3307", RED)],
                        &[(
                            "     at TCPConnectWrap.afterConnect [as oncomplete] (node:net:1611:16)",
                            None,
                        )],
                        &[("     at lib/db.ts:8:22", None)],
                        &[(
                            " ⨯ unhandledRejection: Error: connect ECONNREFUSED ::1:3307",
                            RED,
                        )],
                        &[("[00:01:19] app exited with code 1", GREY)],
                        &[(
                            "[00:01:19] Not restarting automatically: app processes wait for you. Press Restart.",
                            YELLOW,
                        )],
                    ],
                )];
            }
            _ => {}
        }
    }
}

/// 1.3e: the six processes of shop-api, merged by time.
///
/// * `view` - the project to change.
/// * `logs` - the project's log folder.
/// * `now` - the fixtures' clock.
pub(super) fn shop_api_logs(view: &mut ProjectView, logs: &std::path::Path, now: u64) {
    const RED: Option<u8> = Some(9);
    let at = |second: u64| now - 10 * 60_000 + second * 1000;
    for process in &mut view.processes {
        let lines: Vec<(u64, &str, Option<u8>)> = match process.key.as_str() {
            "nginx" => vec![
                (
                    at(3),
                    r#"127.0.0.1 "GET /dashboard HTTP/1.1" 200 18342 0.091s"#,
                    None,
                ),
                (
                    at(5),
                    r#"127.0.0.1 "POST /api/orders HTTP/1.1" 201 88 0.118s"#,
                    None,
                ),
                (
                    at(12),
                    r#"127.0.0.1 "GET /cart HTTP/1.1" 200 9120 0.064s"#,
                    None,
                ),
            ],
            "php-cgi" => vec![
                (
                    at(4),
                    "[30-Nov-2026 08:20:01] NOTICE: request /dashboard 87 ms, 14 MB",
                    None,
                ),
                (
                    at(11),
                    r#"[30-Nov-2026 08:21:12] WARNING: Undefined array key "coupon" in app/Http/Controllers/CartController.php on line 58"#,
                    RED,
                ),
            ],
            "vite" => vec![
                (
                    at(1),
                    "  VITE v6.2.1  ready in 412 ms · ➜ Local: http://127.0.0.1:5174/",
                    None,
                ),
                (
                    at(9),
                    "  08:20:05 [vite] hmr update /resources/js/Pages/Orders.vue",
                    None,
                ),
            ],
            "queue" => vec![
                (
                    at(6),
                    r"2026-11-30 08:20:02 App\Jobs\SendOrderMail ......... RUNNING",
                    None,
                ),
                (
                    at(8),
                    r"2026-11-30 08:20:02 App\Jobs\SendOrderMail ......... 41ms DONE",
                    None,
                ),
                (
                    at(13),
                    r"2026-11-30 08:21:30 App\Jobs\SyncStock ................ RUNNING",
                    None,
                ),
                (
                    at(14),
                    r"2026-11-30 08:21:31 App\Jobs\SyncStock ................ 512ms DONE",
                    None,
                ),
            ],
            "schedule" => vec![(
                at(10),
                "2026-11-30 08:21:00 Running [php artisan orders:prune] ... 23ms DONE",
                None,
            )],
            "reverb" => vec![
                (
                    at(2),
                    "  INFO  Starting server on 127.0.0.1:8090 (shop-api.localhost).",
                    None,
                ),
                (at(7), "  Connection established · socket 7183.24", None),
            ],
            _ => continue,
        };
        let file_name = format!("{}.log", process.key);
        process.logs = vec![timed_log(logs.join(file_name), &lines)];
    }
}

/// 1.3g: docs-vite runs its dev server in a terminal window; only `npm ci` has a log.
///
/// * `view` - the project to change.
/// * `logs` - the project's log folder.
/// * `now` - the fixtures' clock.
pub(super) fn docs_vite_terminal(view: &mut ProjectView, logs: &std::path::Path, now: u64) {
    view.project.behaviour.run_in = RunIn::TerminalWindow;
    let mut install = process(
        "install-npm",
        "npm ci",
        ProcessKind::Install,
        ProcessState::Done {
            at_ms: now - 2 * 24 * 3_600_000,
        },
        None,
    );
    install.logs = vec![log_file(
        logs.join("install.log"),
        52_000,
        now - 2 * 24 * 3_600_000,
        &[&[("added 286 packages in 9s", None)]],
    )];
    for process in &mut view.processes {
        if process.key == "app" {
            process.terminal_window = Some(TerminalWindow {
                title: "PenDevo · docs-vite".to_owned(),
                shell: "pwsh 7".to_owned(),
                shell_pid: 7712,
            });
        }
    }
    view.processes.insert(0, install);
}

/// Gives a PHP build the extension DLLs of the official build, with redis installed, and apcu
/// and imagick to install.
///
/// * `installed` - the builds; the first PHP build of the version is changed.
/// * `version` - the PHP version.
///
/// Returns the id of that build.
pub(super) fn php_extensions_of(installed: &mut [InstalledComponent], version: &str) -> String {
    let names = [
        "bz2",
        "com_dotnet",
        "curl",
        "dba",
        "enchant",
        "exif",
        "ffi",
        "fileinfo",
        "ftp",
        "gd",
        "gettext",
        "gmp",
        "intl",
        "ldap",
        "mbstring",
        "mysqli",
        "odbc",
        "openssl",
        "pdo_firebird",
        "pdo_mysql",
        "pdo_odbc",
        "pdo_pgsql",
        "pdo_sqlite",
        "pgsql",
        "redis",
        "shmop",
        "snmp",
        "soap",
        "sockets",
        "sodium",
        "sqlite3",
        "sysvshm",
        "tidy",
        "xsl",
        "zip",
    ];
    let Some(row) = installed
        .iter_mut()
        .find(|row| row.kind == ComponentKind::Php && row.version == version)
    else {
        return String::new();
    };
    for name in names {
        row.php_extensions.push(PhpExtension {
            name: name.to_owned(),
            on_by_default: pendevo_core::services::php_cgi::extension_on_by_default(name),
            pecl: name == "redis",
        });
    }
    row.pecl_offers = vec![
        PeclOffer {
            name: "apcu".to_owned(),
            version: "5.1.28".to_owned(),
            description: "In-memory cache for PHP values".to_owned(),
            size_bytes: 233_673,
        },
        PeclOffer {
            name: "imagick".to_owned(),
            version: "3.8.1".to_owned(),
            description: "ImageMagick for images, with its own libraries".to_owned(),
            size_bytes: 30_753_338,
        },
    ];
    row.id.clone().unwrap_or_default()
}

/// The name of the project in 1.3t, long enough to be cut in the page header.
pub(super) const LONG_NAME: &str = "acme-customer-portal-staging";

/// 1.3r and 1.3t (design updates BL): joomla-demo stopped (1.3r), or renamed to a long name
/// with a long domain and folder (1.3t).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
fn long_or_stopped(snapshot: &mut Snapshot, screen: &str) {
    for view in &mut snapshot.projects {
        if view.name() != "joomla-demo" {
            continue;
        }
        if screen == "1.3r" {
            view.status = ProjectStatus::Stopped;
            view.last_started_ms = None;
            for process in &mut view.processes {
                process.state = ProcessState::Stopped;
                process.pid = None;
                process.started_ms = None;
            }
        } else {
            view.project.name = id(LONG_NAME);
            view.project.domain = "acme-customer-portal-staging-environment.localhost".to_owned();
            view.project.folder = std::path::PathBuf::from(
                r"D:\Clients\Acme Holdings\2026\websites\acme-customer-portal-staging",
            );
            view.framework = Some("Laravel".to_owned());
        }
    }
}
