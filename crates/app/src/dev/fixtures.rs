//! The sample data of the design screens as a fake [`Snapshot`] (spec: Design files and the
//! preview loop). Ten projects: shop-next crashed; shop-api with nginx, php-cgi 8.4, npm run
//! dev, queue:work, schedule:work and reverb:start; docs-vite and api-bun running; MySQL 8.4
//! running, MySQL 8.0 and Redis stopped; Web proxy and Mailpit running.
//!
//! This is the only place where the designs' example data may appear.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pendevo_core::api::{
    BackupInfo, BackupReason, Closing, DatabaseInfo, FolderInfo, Folders, Hint, HttpCheck,
    IndexInfo, InstalledComponent, InstanceStatus, InstanceView, Leftover, LogFile, Notice,
    NoticeAction, NoticeLevel, PeclOffer, PhpExtension, ProcessKind, ProcessState, ProcessView,
    ProjectStatus, ProjectView, ProjectWarning, SharedService, Snapshot, StartProgress, StartStage,
    StillStarting, SuggestionView, Task, TaskKind, TaskState, TerminalProcess, TerminalWindow,
};
use pendevo_core::api::{
    FoundCommand, PathChoice, PathSlotView, PathWinner, PendevoCommandView, TerminalPathView,
};
use pendevo_core::api::{RolledBack, UpdateFailure, UpdateInstall, UpdateStage};
use pendevo_core::builds::Arch;
use pendevo_core::builds::detect::Health;
use pendevo_core::builds::vcruntime::VcRuntime;
use pendevo_core::catalog::{ArchiveKind, ComponentKind, Release};
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::instance::{DbUser, Engine, Instance};
use pendevo_core::databases::secret::Secret;
use pendevo_core::logs::clean::{Color, Span, Style, StyledLine};
use pendevo_core::logs::tail::{LogBuffer, LogLine};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::project::{
    Behaviour, Commands, InstallStep, JsEngine, JsRuntime, NodeOptions, PhpOverrides, PhpRuntime,
    ProcessCommand, Project, ProjectId, RunIn, Runtime, Template, WebServer,
};
use pendevo_core::settings::{ProjectSort, RuntimeFilter, Settings, StatusTab, WebServerKind};
use pendevo_core::templates::detect::PackageManager;
use pendevo_core::terminal_path::PathSlot;
use pendevo_core::update::check::{AvailableUpdate, CheckError};
use pendevo_core::update::manifest::ReleaseManifest;

use crate::app::{Dialog, Page, ProjectTab, UiState};
use crate::ui::dialogs::db_form::Ticks;
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::dialogs::{
    add_instance, create_database, create_user, edit_access, import_database, install_component,
    instance_config, new_project, reset_password,
};
use crate::ui::pages::databases::BackupsCardState;
use crate::ui::pages::databases::search::RestoreAsk;
use crate::ui::pages::settings::{self, SettingsTab};

/// Returns the snapshot a screen is drawn from.
///
/// * `screen` - the screen number ("1.1", "1.3d").
pub fn snapshot(screen: &str) -> Snapshot {
    if let Some(progress) = loading(screen) {
        return Snapshot {
            loading: Some(progress),
            ..Snapshot::default()
        };
    }
    let now = now_ms();
    let mut snapshot = Snapshot {
        version: 1,
        folders: Folders {
            root: PathBuf::from(r"D:\PenDevo"),
            data: PathBuf::from(r"D:\PenDevo\data"),
            projects: PathBuf::from(r"D:\PenDevo\www"),
            is_fallback: false,
            warnings: Vec::new(),
        },
        settings: Settings {
            editor: r"C:\Program Files\Microsoft VS Code\Code.exe".to_owned(),
            ..Settings::default()
        },
        projects: projects(now),
        instances: instances(now),
        proxy: SharedService {
            state: ProcessState::Running,
            pid: Some(4120),
            port: Some(Port(80)),
            version: Some("1.30.8".to_owned()),
            started_ms: Some(now - 3_600_000),
            count: Some(7),
            ..SharedService::default()
        },
        mailpit: SharedService {
            state: ProcessState::Running,
            pid: Some(4388),
            port: Some(Port(1025)),
            ui_port: Some(Port(8025)),
            version: Some("1.27.10".to_owned()),
            started_ms: Some(now - 3_600_000),
            ..SharedService::default()
        },
        footer: Some(Notice {
            id: 1,
            level: NoticeLevel::Warning,
            text: "shop-next crashed {ago} · 0 of 3 automatic restarts used".to_owned(),
            at_ms: now - 2 * 60_000 - 5_000,
            action: None,
        }),
        auto_terminal: "pwsh 7".to_owned(),
        heidisql: Some(PathBuf::from("C:\\Program Files\\HeidiSQL\\heidisql.exe")),
        ..Snapshot::default()
    };
    match screen {
        "toasts" => toasts(&mut snapshot, now),
        "leftovers" => {
            let bin = PathBuf::from(r"D:\PenDevo\data\bin");
            snapshot.leftovers = vec![
                Leftover {
                    label: "mysql-8.4".to_owned(),
                    pid: 6120,
                    program: bin.join(r"mysql\8.4.7\bin\mysqld.exe"),
                },
                Leftover {
                    label: "shop: php-cgi".to_owned(),
                    pid: 7344,
                    program: bin.join(r"php\8.4.15\php-cgi.exe"),
                },
                Leftover {
                    label: "Web proxy".to_owned(),
                    pid: 4120,
                    program: bin.join(r"nginx\1.30.8\nginx.exe"),
                },
            ];
        }
        "closing" => {
            pin_mysql_instances_to_builds(&mut snapshot);
            snapshot.closing = Some(Closing {
                waiting_for: vec!["mysql-8.4".to_owned(), "shop-api".to_owned()],
                ..Default::default()
            });
        }
        "strip-starting" => {
            // MySQL 8.0 is still starting: its chip shows it like a starting project row.
            let view = &mut snapshot.instances[1];
            view.state = ProcessState::Starting;
            view.busy = Some("Starting".to_owned());
            view.status = InstanceStatus::Starting;
        }
        "closing-starting" => {
            pin_mysql_instances_to_builds(&mut snapshot);
            snapshot.closing = Some(Closing {
                waiting_for: vec!["mysql-8.4".to_owned(), "mysql-8.0".to_owned()],
                still_starting: vec![
                    StillStarting {
                        name: "mysql-8.4".to_owned(),
                        initializing: false,
                    },
                    StillStarting {
                        name: "mysql-8.0".to_owned(),
                        initializing: true,
                    },
                ],
                ..Default::default()
            });
        }
        "closing-initializing" => {
            // A first start still creates the data folder (54 s on a hard disk).
            pin_mysql_instances_to_builds(&mut snapshot);
            snapshot.closing = Some(Closing {
                waiting_for: vec!["mysql-8.4".to_owned(), "shop-api".to_owned()],
                still_starting: vec![StillStarting {
                    name: "mysql-8.4".to_owned(),
                    initializing: true,
                }],
                ..Default::default()
            });
        }
        "closing-tasks" | "closing-limit" => {
            // Closing during a download and a new project: both are cancelled first.
            pin_mysql_instances_to_builds(&mut snapshot);
            snapshot.closing = Some(Closing {
                waiting_for: vec!["mysql-8.4".to_owned(), "shop-api".to_owned()],
                ..Default::default()
            });
            snapshot.tasks.push(Task {
                id: 21,
                kind: TaskKind::Install {
                    kind: ComponentKind::Mysql,
                    version: "8.4.13".to_owned(),
                    arch: Arch::X64,
                },
                step: "Downloading".to_owned(),
                done_bytes: 120_000_000,
                total_bytes: Some(310_000_000),
                state: TaskState::Running,
            });
            snapshot.tasks.push(Task {
                id: 22,
                kind: TaskKind::CreateProject {
                    name: "shop".to_owned(),
                },
                step: "Downloading Joomla".to_owned(),
                done_bytes: 0,
                total_bytes: None,
                state: TaskState::Running,
            });
        }
        "closing-cloudflare" => {
            // Closing while Disconnect deletes the tunnel: the closing waits for it.
            pin_mysql_instances_to_builds(&mut snapshot);
            snapshot.closing = Some(Closing {
                waiting_for: vec!["mysql-8.4".to_owned(), "shop-api".to_owned()],
                ..Default::default()
            });
            snapshot.cloudflare.connected = true;
            snapshot.cloudflare.tunnel = Some("pendevo-desktop".to_owned());
            snapshot.cloudflare.task = Some(pendevo_core::api::CloudflareTask::Disconnecting);
        }
        "closing-long" => {
            let mut waiting_for = vec!["mysql-8.4".to_owned()];
            for number in 1..=30 {
                waiting_for.push(format!("project-{number}"));
            }
            snapshot.closing = Some(Closing {
                waiting_for,
                ..Default::default()
            });
        }
        "quit-long" => {
            let first = snapshot.projects[0].clone();
            for number in 1..=30 {
                let mut view = first.clone();
                view.status = ProjectStatus::Running;
                if let Ok(name) =
                    pendevo_core::project::ProjectId::new(&format!("project-{number}"))
                {
                    view.project.name = name;
                }
                snapshot.projects.push(view);
            }
        }
        "1.1b" => node_starting(&mut snapshot, now),
        "1.1o" => http_wait(&mut snapshot, "1.1o", now),
        "1.1l" => missing_builds(&mut snapshot, screen),
        "1.1g" => blank_states(&mut snapshot, now),
        "1.1n" => terminal_hot(&mut snapshot),
        "1.1h" => first_run(&mut snapshot, now),
        "0.1" | "0.1b" | "0.1b-cancelling" | "0.1c" => {
            first_run(&mut snapshot, now);
            no_proxy_yet(&mut snapshot, screen);
        }
        _ if screen.starts_with("1.3") => {
            project_page(&mut snapshot, screen, now);
            if screen == "1.3j" || screen == "1.3js" {
                linked_instances(&mut snapshot, screen, now);
            }
        }
        "1.4" | "1.4b" | "1.4c" | "1.4d" | "1.4ds" | "1.4e" | "1.4f" | "1.4g" | "1.5" | "1.6" => {
            dialogs(&mut snapshot);
            if screen.starts_with("1.4") {
                linked_instances(&mut snapshot, screen, now);
            }
        }
        "1.1m" => projects_start_with(&mut snapshot, now),
        "1.7" => components(&mut snapshot, now),
        _ if screen.starts_with("2.") => databases(&mut snapshot, screen, now),
        "3.1" | "3.1b" | "3.4" => services(&mut snapshot, now),
        "3.2" | "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling" | "3.3d" => {
            components(&mut snapshot, now);
            install_releases(&mut snapshot, screen);
        }
        "3.2g" => {
            // Not a design screen: the Git tab (roadmap milestone 31).
            components(&mut snapshot, now);
            git_builds(&mut snapshot);
        }
        "3.2c" | "3.2d" => {
            components(&mut snapshot, now);
            version_check(&mut snapshot, screen == "3.2c");
        }
        "3.2a" => {
            // Not a design screen: the Adminer tab while Adminer is open.
            components(&mut snapshot, now);
            for build in &mut snapshot.components.installed {
                if build.folder_name == "adminer-5.4.1" {
                    build.used_by_adminer = true;
                }
            }
        }
        "4.1" | "4.1b" | "4.1c" | "4.1d" | "4.1e" | "sharing" => {
            // "sharing" is not a design screen: Web and domains down to the Sharing group.
            components(&mut snapshot, now);
            settings_page(&mut snapshot);
            if screen == "4.1e" {
                // Changed elsewhere while the page had an unsaved edit (see set_up).
                snapshot.settings.defaults.php =
                    Some(build_id(&snapshot, ComponentKind::Php, "8.4.15"));
                snapshot.settings.defaults.web_server = WebServerKind::Nginx;
            }
            connect_cloudflare(&mut snapshot);
        }
        "1.8" | "1.8b" | "1.1i" => share_screens(&mut snapshot, screen),
        // "5.1g" is not a design screen: 5.1 in a taller window, down to the Git row. "5.1n"
        // is not one either: the PenDevo command row without pendevo-cli.exe.
        "5.1" | "5.1g" | "5.1h" | "5.1n" => terminal_path_page(&mut snapshot, screen),
        // Not a design screen: Share project before cloudflared is installed.
        "share-setup" => {}
        "https" => {
            // Not a design screen: Settings with local HTTPS on (design updates M).
            components(&mut snapshot, now);
            settings_page(&mut snapshot);
            snapshot.https = pendevo_core::api::HttpsView {
                state: pendevo_core::certs::TrustState::Trusted,
                port: Port(443),
                busy: false,
                ca_file: PathBuf::from(r"D:\PenDevo\data\certs\ca.pem"),
            };
        }
        "dns" | "suffix" => {
            components(&mut snapshot, now);
            settings_page(&mut snapshot);
            if screen == "dns" {
                custom_suffix(&mut snapshot);
            } else {
                // A WordPress project whose address comes from the database.
                for view in &mut snapshot.projects {
                    if view.name() == "wp-test" || view.name() == "blog-wp" {
                        view.folder_info.wordpress =
                            Some(pendevo_core::wordpress::SiteAddress::Fixed {
                                read_only: view.name() == "blog-wp",
                            });
                    }
                }
            }
        }
        "orphans" => {
            components(&mut snapshot, now);
            settings_page(&mut snapshot);
            let bin = PathBuf::from(r"D:\PenDevo\data\bin");
            snapshot.orphans = Some(vec![
                Leftover {
                    label: "node.exe".to_owned(),
                    pid: 9012,
                    program: bin.join(r"node\22.21.1\node.exe"),
                },
                Leftover {
                    label: "php-cgi.exe".to_owned(),
                    pid: 7344,
                    program: bin.join(r"php\8.4.15\php-cgi.exe"),
                },
            ]);
        }
        "4.1f" | "4.1g" | "4.1h" | "4.1i" | "4.2" | "4.2b" | "4.2c" | "4.2d" => {
            components(&mut snapshot, now);
            settings_page(&mut snapshot);
        }
        _ => {}
    }
    update_check(&mut snapshot, screen, now);
    snapshot
}

/// The newer release the update screens offer.
fn newer_release() -> AvailableUpdate {
    let version = "0.3.0";
    AvailableUpdate {
        version: version.to_owned(),
        notes: "## New\n- Update PenDevo from Settings › General › Updates, with a daily check.\n- Projects and databases that ran before an update start again after it.\n\n## Fixes\n- A faster start from an HDD.\n- Mailpit keeps its port after a restart.".to_owned(),
        published: "2026-11-27".to_owned(),
        page: "https://github.com/pencodio/pendevo/releases/tag/v0.3.0".to_owned(),
        zip_url: format!(
            "https://github.com/pencodio/pendevo/releases/download/v{version}/pendevo-{version}-windows-x64.zip"
        ),
        manifest: ReleaseManifest {
            version: version.to_owned(),
            file: format!("pendevo-{version}-windows-x64.zip"),
            size: 19_293_798,
            sha256: "3f2ab7c41e9d0a6b5c8e7f1d2a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d".to_owned(),
        },
    }
}

/// The update check on every screen: PenDevo 0.2.0, checked today at 09:00, and what the
/// update screens (1.1p, 4.1f to 4.1i, 4.2 to 4.2e) show.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' time.
fn update_check(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let update = &mut snapshot.update;
    update.current = "0.2.0".to_owned();
    update.last_check_ms = Some(now - 3 * 3_600_000);
    match screen {
        "1.1p" | "4.1f" | "4.2" => update.available = Some(newer_release()),
        "4.1g" => snapshot.tasks.push(Task {
            id: 951,
            kind: TaskKind::CheckForUpdates,
            step: String::new(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        }),
        "4.1i" => {
            let error = CheckError::Offline("no answer within 30 seconds".to_owned());
            update.error = Some(error.to_string());
        }
        "4.2b" | "4.2c" | "4.2d" => {
            let release = newer_release();
            let total = release.manifest.size;
            let stage = match screen {
                "4.2b" => UpdateStage::Downloading {
                    task: 952,
                    done: 7_548_000,
                    total,
                },
                "4.2c" => UpdateStage::Failed(UpdateFailure::Mismatch {
                    expected: release.manifest.sha256.clone(),
                    found: "9b1c04e7aa3d52f86e0b1c7d93f4a2e65b08c1d7f3e9a2b4c6d8e0f1a3b5c7d9"
                        .to_owned(),
                }),
                _ => UpdateStage::Failed(UpdateFailure::Download(
                    "Cannot download github.com: the server sent nothing for 30 seconds. Check the internet connection and try again.".to_owned(),
                )),
            };
            update.install = Some(UpdateInstall {
                version: release.version.clone(),
                stage,
            });
            update.available = Some(release);
        }
        "4.2e" => {
            update.rolled_back = Some(RolledBack {
                failed: "0.3.0".to_owned(),
                restored: "0.2.0".to_owned(),
                reason: "pendevo.exe 0.3.0 closed before its window opened (exit code 0xC0000135: a DLL is missing).".to_owned(),
            });
        }
        _ => {}
    }
}

/// Settings with the custom suffix .test saved: project domains on .test, the DNS server
/// running and the Windows rule not set up yet.
fn custom_suffix(snapshot: &mut Snapshot) {
    snapshot.settings.proxy.domain_suffix = "test".to_owned();
    for view in &mut snapshot.projects {
        if let Some(moved) =
            pendevo_core::domains::project_with_suffix(&view.project, "localhost", "test")
        {
            view.project = moved;
        }
    }
    let file = r"D:\PenDevo\data\etc\dns\pendevo-dns-rule.reg";
    snapshot.dns = pendevo_core::api::DnsView {
        running: true,
        error: None,
        rule: pendevo_core::nrpt::RuleState::Missing,
        rule_busy: false,
        setup_command: pendevo_core::nrpt::setup_command(std::path::Path::new(file)),
        remove_command: pendevo_core::nrpt::remove_command(),
    };
}

/// 1.3 to 1.3g: installed versions for the Runtime dropdowns, and logs, hints and the
/// terminal window of the projects whose pages are shown.
fn project_page(snapshot: &mut Snapshot, screen: &str, now: u64) {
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
    if screen == "1.3i" {
        // The PHP 7.4.33 build was deleted, and no other 7.4.33 build is installed.
        snapshot
            .components
            .installed
            .retain(|build| !(build.kind == ComponentKind::Php && build.version == "7.4.33"));
        missing_builds(snapshot, screen);
    }
}

/// 1.1l and 1.3i: builds deleted by hand from `bin` (design updates D.4). legacy-site's PHP
/// 7.4.33 is missing and the catalog has it, so Install is offered; in 1.1l blog-wp's Apache
/// 2.4.66 is missing too, and the catalog no longer has that version, so its Install is
/// greyed.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
fn missing_builds(snapshot: &mut Snapshot, screen: &str) {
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

/// Gives a PHP build the extension DLLs of the official build, with redis installed, and apcu
/// and imagick to install.
///
/// * `installed` - the builds; the first PHP build of the version is changed.
/// * `version` - the PHP version.
///
/// Returns the id of that build.
fn php_extensions_of(installed: &mut [InstalledComponent], version: &str) -> String {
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

/// The components and folder contents behind the dialogs: PHP 8.4 and 8.3, Apache 2.4.71 and
/// Node.js 24 installed, PHP 8.2 to download; joomla-demo has composer.json and package.json.
///
/// * `snapshot` - the snapshot to change.
fn dialogs(snapshot: &mut Snapshot) {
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

/// The instances of the milestone 30 screens (design updates AE): Redis 8.10 as
/// `redis-8.10` on :6380, and in 1.4d MariaDB 11.8 (stopped) and PostgreSQL 18 (running) too;
/// 1.4e has none. The variants 1.4ds and 1.3js (no design file; design updates AO.10) add
/// Meilisearch 1.59 (running, its master key on in 1.3js).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn linked_instances(snapshot: &mut Snapshot, screen: &str, now: u64) {
    for view in &mut snapshot.instances {
        if view.instance.engine == Engine::Redis {
            view.instance.name = "redis-8.10".to_owned();
            view.instance.port = Port(6380);
        }
    }
    if screen == "1.4ds" || screen == "1.3js" {
        let mut search = instance("meilisearch-1.59", Engine::Meilisearch, "1.59.0", 7701);
        if screen == "1.3js" {
            search.config.master_key = true;
            search.config.master_key_secret = Secret::protect("fixture-master-key-0123").ok();
        }
        snapshot.instances.push(instance_view(
            search,
            ProcessState::Running,
            Some(now - 3_600_000),
        ));
    }
    match screen {
        "1.4d" | "1.4ds" => {
            snapshot.instances.insert(
                2,
                instance_view(
                    instance("mariadb-11.8", Engine::Mariadb, "11.8.5", 3309),
                    ProcessState::Stopped,
                    None,
                ),
            );
            snapshot.instances.insert(
                3,
                instance_view(
                    instance("postgresql-18", Engine::Postgresql, "18.7", 5433),
                    ProcessState::Running,
                    Some(now - 3_600_000),
                ),
            );
        }
        "1.4e" => snapshot.instances.clear(),
        "1.3j" | "1.3js" => {
            for view in &mut snapshot.instances {
                match view.instance.name.as_str() {
                    "mysql-8.4" => {
                        view.databases = vec![
                            database("joomla_demo", 24, None),
                            database("shop", 61, None),
                            database("old_test", 3, None),
                        ];
                    }
                    "redis-8.10" => {
                        view.state = ProcessState::Running;
                        view.status = InstanceStatus::Running;
                        view.started_ms = Some(now - 3_600_000);
                        view.instance.config.password = Secret::protect("kq8-Vt2r-Xw9p-4mZ").ok();
                    }
                    _ => {}
                }
            }
            for view in &mut snapshot.projects {
                if view.name() == "joomla-demo" {
                    let second = if screen == "1.3js" {
                        "meilisearch-1.59"
                    } else {
                        "redis-8.10"
                    };
                    view.project.start_with = vec!["mysql-8.4".to_owned(), second.to_owned()];
                }
            }
        }
        _ => {}
    }
    refresh_connections(snapshot);
}

/// Works out the connection details of every instance again after a fixture changed it.
///
/// * `snapshot` - the snapshot to change.
fn refresh_connections(snapshot: &mut Snapshot) {
    for view in &mut snapshot.instances {
        view.connection =
            pendevo_core::api::ConnectionDetails::for_instance(&view.instance, &view.databases);
    }
}

/// 1.1m: blog-wp waits for mysql-8.4, which is starting; wp-test was not started because
/// mysql-8.0 did not start; the footer says what blog-wp waits for.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn projects_start_with(snapshot: &mut Snapshot, now: u64) {
    linked_instances(snapshot, "1.1m", now);
    for view in &mut snapshot.instances {
        match view.instance.name.as_str() {
            "mysql-8.4" => {
                view.state = ProcessState::Starting;
                view.busy = Some("Starting".to_owned());
                view.status = InstanceStatus::Starting;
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

/// The Databases screens: MySQL 8.4 running with joomla_demo, shop and old_test (crm too in
/// 2.5) and the user shop; MySQL 8.0 and Redis stopped; an import running in 2.7.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn databases(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let day = 86_400_000;
    let installed = [
        (ComponentKind::Mysql, "8.4.11"),
        (ComponentKind::Mysql, "8.0.46"),
        (ComponentKind::Redis, "8.10.0"),
        (ComponentKind::Adminer, "5.4.1"),
    ];
    snapshot.components.installed = simple_builds(&installed);
    if screen == "2.1p" || screen == "2.8c" {
        add_postgresql(snapshot, now);
    }
    if matches!(screen, "2.1m" | "2.1mb" | "2.8m") {
        add_mongodb(snapshot, screen, now);
    }
    if matches!(screen, "2.1s" | "2.1sb" | "2.2s" | "2.8s") {
        add_meilisearch(snapshot, screen, now);
    }
    if matches!(screen, "2.1g" | "2.1gf") {
        add_many_instances(snapshot, now);
    }
    if screen == "2.2m" {
        // MongoDB 8.0 is installed, MongoDB Shell not yet: the first instance brings it.
        let mut installed = simple_builds(&[(ComponentKind::Mongodb, "8.0.38")]);
        snapshot.components.installed.append(&mut installed);
    }
    if screen == "2.2" {
        // The design adds the MySQL 8.0 instance, so it does not exist yet.
        snapshot
            .instances
            .retain(|view| view.instance.name != "mysql-8.0");
    }
    for view in &mut snapshot.instances {
        match view.instance.name.as_str() {
            "mysql-8.4" => {
                view.instance.version = "8.4.11".to_owned();
                view.instance.start_on_open = true;
                view.disk_bytes = Some(88_000_000);
                let mut databases = vec![
                    database("joomla_demo", 24, None),
                    database("shop", 61, Some(now - day)),
                    database("old_test", 3, Some(now - 2 * day)),
                ];
                if screen == "2.5" {
                    databases.insert(2, database("crm", 2, None));
                }
                view.databases = databases;
                if screen != "2.4" {
                    let access = if screen == "2.5" {
                        Access::Databases(vec!["shop".to_owned(), "old_test".to_owned()])
                    } else {
                        Access::Databases(vec!["shop".to_owned()])
                    };
                    if let Ok(password) = Secret::protect("fixture-password") {
                        view.instance.users.push(DbUser {
                            name: "shop".to_owned(),
                            password,
                            access,
                        });
                    }
                }
                let backups = snapshot.folders.data.join("backups").join("mysql-8.4");
                view.backups = (0..5)
                    .map(|index| {
                        // The newest one has its reason in its name; older ones were made
                        // before PenDevo recorded it.
                        let (tag, reason) = if index == 0 {
                            ("-manual", Some(BackupReason::Manual))
                        } else {
                            ("", None)
                        };
                        BackupInfo {
                            database: "shop".to_owned(),
                            path: backups
                                .join(format!("shop-2026-11-{}-1012{tag}.sql.gz", 29 - index)),
                            size_bytes: 61_000_000,
                            made_ms: now - (index + 1) * day,
                            reason,
                        }
                    })
                    .collect();
                if matches!(screen, "2.1bk" | "2.1bkf") {
                    view.backups = backups_card_list(&backups, now);
                }
            }
            "mysql-8.0" => view.instance.version = "8.0.46".to_owned(),
            "redis" => view.instance.port = Port(6380),
            _ => {}
        }
        if screen == "2.9" && view.instance.name == "mysql-8.4" {
            view.linked_by = vec![id("shop-api"), id("blog-wp")];
        }
        if (screen == "2.8" || screen == "2.8d") && view.instance.name == "mysql-8.4" {
            view.instance.config.innodb_buffer_pool_size = "512M".to_owned();
            view.instance.config.max_connections = 300;
        }
        if screen == "2.8d" && view.instance.name == "mysql-8.4" {
            // Changed elsewhere while Instance config was open (see set_up_databases).
            view.instance.config.innodb_buffer_pool_size = "1G".to_owned();
            view.instance.config.max_allowed_packet = "256M".to_owned();
        }
        if screen == "2.8b" && view.instance.name == "redis" {
            view.instance.config.maxmemory = "256M".to_owned();
            view.instance.config.maxmemory_policy = "allkeys-lru".to_owned();
            view.instance.config.password = Secret::protect("kq8-Vt2r-Xw9p-4mZ").ok();
        }
    }
    if screen == "2.1y" {
        // Not a design screen: the Adminer button before Adminer is installed.
        snapshot
            .components
            .installed
            .retain(|build| build.kind != ComponentKind::Adminer);
    }
    if screen == "2.1x" {
        // The connection box while the first Adminer click downloads Adminer.
        snapshot
            .components
            .installed
            .retain(|build| build.kind != ComponentKind::Adminer);
        snapshot.tasks.push(Task {
            id: 8,
            kind: TaskKind::Install {
                kind: ComponentKind::Adminer,
                version: "5.4.1".to_owned(),
                arch: pendevo_core::builds::Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 300_000,
            total_bytes: Some(500_000),
            state: TaskState::Running,
        });
    }
    add_pending_rows(snapshot, screen, now);
    if screen == "2.1bkf" {
        // The toast of the backup just made, with Show in folder.
        let file = "shop-2026-11-29-1012-manual.sql.gz";
        snapshot.notices.push(Notice {
            id: 20,
            level: NoticeLevel::Success,
            text: format!("Backed up shop to {file}."),
            at_ms: now,
            action: Some(NoticeAction::ShowInFolder(
                snapshot
                    .folders
                    .data
                    .join("backups")
                    .join("mysql-8.4")
                    .join(file),
            )),
        });
    }
    if screen == "2.7" {
        snapshot.tasks.push(Task {
            id: 7,
            kind: TaskKind::Import {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
                file: "shop-live-2026-11-28.sql.gz".to_owned(),
                collation_changes: vec!["utf8mb4_uca1400_ai_ci → utf8mb4_0900_ai_ci".to_owned()],
            },
            step: "Backup done · now importing".to_owned(),
            done_bytes: 182_000_000,
            total_bytes: Some(412_000_000),
            state: TaskState::Running,
        });
    }
}

/// Adds the rows of design updates AL: in 2.1p crm is being created and old_logs dropped
/// (its backup runs), in 2.1bk shop is being backed up, and in 2.1m analytics is being
/// backed up while its row asks "Cancel this backup?".
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn add_pending_rows(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let backup = |id: u64, instance: &str, database: &str| Task {
        id,
        kind: TaskKind::Backup {
            instance: instance.to_owned(),
            database: database.to_owned(),
        },
        step: "Dumping".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state: TaskState::Running,
    };
    match screen {
        "2.1p" => {
            if let Some(view) = snapshot
                .instances
                .iter_mut()
                .find(|view| view.instance.name == "postgresql-18")
            {
                view.creating.push("crm".to_owned());
                view.databases
                    .push(database("old_logs", 8, Some(now - 5 * 86_400_000)));
                view.dropping.push("old_logs".to_owned());
            }
            snapshot.tasks.push(backup(11, "postgresql-18", "old_logs"));
        }
        "2.1bk" => snapshot.tasks.push(backup(12, "mysql-8.4", "shop")),
        "2.1m" => snapshot.tasks.push(backup(13, "mongodb-8.0", "analytics")),
        _ => {}
    }
}

/// Returns the backups of mysql-8.4 in the Backups card screens (2.1bk, 2.1bkf): twelve
/// backups, newest first, of shop and old_test, and of crm_old and blog_test, which were
/// dropped; the older ones were made before PenDevo recorded the reason.
///
/// * `folder` - the instance's backups folder.
/// * `now` - the fixtures' clock.
fn backups_card_list(folder: &std::path::Path, now: u64) -> Vec<BackupInfo> {
    let hour = 3_600_000;
    let day = 24 * hour;
    let rows: [(&str, u64, Option<BackupReason>, u64, &str); 12] = [
        (
            "shop",
            day,
            Some(BackupReason::Manual),
            61,
            "2026-11-29-1012-manual",
        ),
        (
            "shop",
            2 * day,
            Some(BackupReason::BeforeImport),
            60,
            "2026-11-28-1640-before-import",
        ),
        (
            "old_test",
            2 * day + 3 * hour,
            Some(BackupReason::Manual),
            3,
            "2026-11-28-1312-manual",
        ),
        (
            "crm_old",
            3 * day,
            Some(BackupReason::BeforeDrop),
            9,
            "2026-11-27-1012-before-drop",
        ),
        ("shop", 4 * day, None, 59, "2026-11-26-1012"),
        ("shop", 5 * day, None, 59, "2026-11-25-1012"),
        ("shop", 6 * day, None, 58, "2026-11-24-1012"),
        (
            "blog_test",
            7 * day,
            Some(BackupReason::BeforeDrop),
            14,
            "2026-11-23-1012-before-drop",
        ),
        ("shop", 8 * day, None, 57, "2026-11-22-1012"),
        (
            "old_test",
            9 * day,
            Some(BackupReason::BeforeImport),
            3,
            "2026-11-21-1012-before-import",
        ),
        ("shop", 10 * day, None, 57, "2026-11-20-1012"),
        ("shop", 12 * day, None, 56, "2026-11-18-1012"),
    ];
    rows.into_iter()
        .map(|(database, ago, reason, megabytes, stamp)| BackupInfo {
            database: database.to_owned(),
            path: folder.join(format!("{database}-{stamp}.sql.gz")),
            size_bytes: megabytes * 1_000_000,
            made_ms: now - ago,
            reason,
        })
        .collect()
}

/// Adds the running PostgreSQL 18 instance of 2.1p and 2.8c, with the database shop and its
/// user.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn add_postgresql(snapshot: &mut Snapshot, now: u64) {
    let day = 86_400_000;
    let mut installed = simple_builds(&[(ComponentKind::Postgresql, "18.7")]);
    snapshot.components.installed.append(&mut installed);
    let mut instance = instance("postgresql-18", Engine::Postgresql, "18.7", 5433);
    instance.config.shared_buffers = "256MB".to_owned();
    instance.config.work_mem = "16MB".to_owned();
    instance.config.log_min_duration_statement = 500;
    if let Ok(password) = Secret::protect("fixture-password") {
        instance.users.push(DbUser {
            name: "shop".to_owned(),
            password,
            access: Access::Databases(vec!["shop".to_owned()]),
        });
    }
    let mut view = instance_view(instance, ProcessState::Running, Some(now - 3_600_000));
    view.disk_bytes = Some(47_000_000);
    view.databases = vec![
        database("shop", 12, Some(now - day)),
        database("analytics", 31, None),
    ];
    snapshot.instances.push(view);
}

/// Adds the MongoDB screens' instances (2.1m, 2.1mb, 2.8m): MongoDB 8.0 running with shop
/// and analytics, PostgreSQL 18 stopped, and no MySQL 8.0. In 2.1mb authentication is on with
/// the user shop, Compass is installed and the first Backup of shop gets MongoDB Database
/// Tools; in 2.8m the Authentication switch is being turned on.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn add_mongodb(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let day = 86_400_000;
    snapshot
        .instances
        .retain(|view| view.instance.name != "mysql-8.0");
    add_postgresql(snapshot, now);
    if let Some(view) = snapshot
        .instances
        .iter_mut()
        .find(|view| view.instance.name == "postgresql-18")
    {
        view.state = ProcessState::Stopped;
        view.status = InstanceStatus::from_parts(None, &view.state);
        view.started_ms = None;
        view.databases.clear();
        view.disk_bytes = None;
    }
    let mut installed = simple_builds(&[
        (ComponentKind::Mongodb, "8.0.38"),
        (ComponentKind::Mongosh, "2.14.3"),
    ]);
    snapshot.components.installed.append(&mut installed);
    let mut instance = instance("mongodb-8.0", Engine::Mongodb, "8.0.38", 27018);
    if screen == "2.1mb" {
        instance.config.auth = true;
        instance.admin_password = Secret::protect("fixture-admin-password").ok();
        if let Ok(password) = Secret::protect("fixture-password") {
            instance.users.push(DbUser {
                name: "shop".to_owned(),
                password,
                access: Access::Databases(vec!["shop".to_owned()]),
            });
        }
        snapshot.compass = Some(PathBuf::from(
            r"C:\Users\you\AppData\Local\MongoDBCompass\MongoDBCompass.exe",
        ));
        snapshot.tasks.push(Task {
            id: 9,
            kind: TaskKind::Backup {
                instance: "mongodb-8.0".to_owned(),
                database: "shop".to_owned(),
            },
            step: pendevo_core::api::GETTING_DATABASE_TOOLS_STEP.to_owned(),
            done_bytes: 12_000_000,
            total_bytes: Some(46_000_000),
            state: TaskState::Running,
        });
    }
    let mut view = instance_view(instance, ProcessState::Running, Some(now - 3_600_000));
    view.disk_bytes = Some(164_000_000);
    view.databases = vec![
        database("shop", 18, Some(now - day)),
        database("analytics", 140, None),
    ];
    snapshot.instances.push(view);
}

/// Adds the instances of the many-instances screens (2.1g, 2.1gf): ten instances in six
/// groups, MySQL 5.7 running with five databases, MariaDB 11.8 crashed, PostgreSQL 17
/// stopped, Redis 8.10 running, a second Redis stopped and Meilisearch running, with the
/// MONGODB group folded (design updates AP).
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn add_many_instances(snapshot: &mut Snapshot, now: u64) {
    let started = Some(now - 3_600_000);
    add_postgresql(snapshot, now);
    let mut installed = simple_builds(&[
        (ComponentKind::Mysql, "5.7.44"),
        (ComponentKind::Mariadb, "11.8.10"),
        (ComponentKind::Postgresql, "17.6"),
        (ComponentKind::Mongodb, "8.0.38"),
        (ComponentKind::Redis, "7.4.7"),
        (ComponentKind::Meilisearch, "1.59.0"),
    ]);
    snapshot.components.installed.append(&mut installed);
    if let Some(view) = snapshot
        .instances
        .iter_mut()
        .find(|view| view.instance.name == "redis")
    {
        view.state = ProcessState::Running;
        view.status = InstanceStatus::from_parts(None, &view.state);
        view.started_ms = started;
    }
    let mut mysql = instance_view(
        instance("mysql-5.7", Engine::Mysql, "5.7.44", 3310),
        ProcessState::Running,
        started,
    );
    mysql.databases = ["legacy", "forum", "wiki", "crm_old", "stats"]
        .into_iter()
        .map(|name| database(name, 4, None))
        .collect();
    let crashed = ProcessState::Crashed {
        reason: "exited with code 1".to_owned(),
        exit_code: Some(1),
        will_restart: false,
    };
    let mariadb = instance_view(
        instance("mariadb-11.8", Engine::Mariadb, "11.8.10", 3309),
        crashed,
        None,
    );
    let postgresql = instance_view(
        instance("postgresql-17", Engine::Postgresql, "17.6", 5434),
        ProcessState::Stopped,
        None,
    );
    let mut mongodb = instance_view(
        instance("mongodb-8.0", Engine::Mongodb, "8.0.38", 27018),
        ProcessState::Running,
        started,
    );
    mongodb.databases = vec![database("shop", 18, None)];
    let redis = instance_view(
        instance("redis-7.4", Engine::Redis, "7.4.7", 6381),
        ProcessState::Stopped,
        None,
    );
    let mut search = instance_view(
        instance("meilisearch-1.59", Engine::Meilisearch, "1.59.0", 7701),
        ProcessState::Running,
        started,
    );
    search.indexes = ["posts", "users", "products"]
        .into_iter()
        .map(|name| IndexInfo {
            name: name.to_owned(),
            documents: 100,
        })
        .collect();
    snapshot
        .instances
        .extend([mysql, mariadb, postgresql, mongodb, redis, search]);
    snapshot.settings.databases_folded = vec![Engine::Mongodb];
}

/// Adds the Meilisearch screens' instances (2.1s, 2.1sb, 2.2s, 2.8s): Meilisearch 1.59 running
/// with three indexes and three dumps, MongoDB 8.0 stopped, and no MySQL 8.0. In 2.1sb the
/// master key is on; 2.2s has the newest build of the three newest lines installed, the two
/// older lines past their end of life.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn add_meilisearch(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let minute = 60_000;
    let hour = 60 * minute;
    let day = 24 * hour;
    snapshot
        .instances
        .retain(|view| view.instance.name != "mysql-8.0");
    let versions: &[&str] = if screen == "2.2s" {
        &["1.59.0", "1.58.3", "1.57.2"]
    } else {
        &["1.59.0"]
    };
    for version in versions {
        let mut installed = simple_builds(&[(ComponentKind::Meilisearch, version)]);
        snapshot.components.installed.append(&mut installed);
        let mut entry = release(ComponentKind::Meilisearch, version, "x64", 353, false);
        entry.end_of_life = *version != "1.59.0";
        snapshot.components.catalog.push(entry);
    }
    if screen == "2.2s" {
        // The design adds the first Meilisearch instance.
        return;
    }
    let mongodb = instance("mongodb-8.0", Engine::Mongodb, "8.0.38", 27018);
    let mut installed = simple_builds(&[(ComponentKind::Mongodb, "8.0.38")]);
    snapshot.components.installed.append(&mut installed);
    snapshot
        .instances
        .push(instance_view(mongodb, ProcessState::Stopped, None));
    let mut search = instance("meilisearch-1.59", Engine::Meilisearch, "1.59.0", 7701);
    if screen == "2.1sb" {
        search.config.master_key = true;
        search.config.master_key_secret = Secret::protect("fixture-master-key-0123").ok();
    }
    let mut view = instance_view(search, ProcessState::Running, Some(now - 3_600_000));
    view.disk_bytes = Some(42_000_000);
    view.indexes = [("posts", 10_214), ("users", 2_140), ("products", 126)]
        .into_iter()
        .map(|(name, documents)| IndexInfo {
            name: name.to_owned(),
            documents,
        })
        .collect();
    let folder = view.backups_folder.clone();
    // The fixtures' clock reads Nov 30, 12:00.
    let dumps = [
        (
            day + hour + 48 * minute,
            BackupReason::Manual,
            6_100_000,
            "2026-11-29-1012-manual",
        ),
        (
            day + 17 * hour + 20 * minute,
            BackupReason::BeforeRestore,
            6_000_000,
            "2026-11-28-1840-before-restore",
        ),
        (
            10 * day + 2 * hour + 55 * minute,
            BackupReason::Manual,
            5_800_000,
            "2026-11-20-0905-manual",
        ),
    ];
    view.backups = dumps
        .into_iter()
        .map(|(ago, reason, size_bytes, stamp)| BackupInfo {
            database: "dump".to_owned(),
            path: folder.join(format!("dump-{stamp}.dump")),
            size_bytes,
            made_ms: now - ago,
            reason: Some(reason),
        })
        .collect();
    view.connection = pendevo_core::api::ConnectionDetails::for_instance(&view.instance, &[]);
    snapshot.instances.push(view);
}

/// Opens the Databases page and the dialog of a 2.x screen, with the passwords of the
/// designs instead of random ones.
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
fn set_up_databases(screen: &str, state: &mut UiState) {
    const PASSWORD: &str = "kq8-Vt2r-Xw9p-4mZ";
    let instance = "mysql-8.4";
    state.navigate(Page::Databases);
    state.databases.selected = Some(instance.to_owned());
    let dialog = match screen {
        "2.2" => {
            state.dialogs.add_instance = Some(add_instance::Form {
                version: "8.0.46".to_owned(),
                ..add_instance::Form::default()
            });
            Some(Dialog::AddInstance)
        }
        "2.3" => {
            let mut form = create_database::Form::new(instance);
            form.name = "crm".to_owned();
            form.user = "crm".to_owned();
            form.password = PASSWORD.to_owned();
            state.dialogs.create_database = Some(form);
            Some(Dialog::CreateDatabase(instance.to_owned()))
        }
        "2.4" => {
            let mut form = create_user::Form::new(instance);
            form.name = "shop".to_owned();
            form.password = PASSWORD.to_owned();
            form.ticks.databases = vec!["shop".to_owned()];
            state.dialogs.create_user = Some(form);
            Some(Dialog::CreateUser(instance.to_owned()))
        }
        "2.5" => {
            state.dialogs.edit_access = Some(edit_access::Form {
                instance: instance.to_owned(),
                user: "shop".to_owned(),
                ticks: Ticks {
                    all: false,
                    databases: vec!["shop".to_owned(), "crm".to_owned()],
                },
            });
            Some(Dialog::EditAccess(instance.to_owned(), "shop".to_owned()))
        }
        "2.6" => {
            let mut form = reset_password::Form::new(instance, Some("shop"));
            form.password = PASSWORD.to_owned();
            state.dialogs.reset_password = Some(form);
            Some(Dialog::ResetPassword(
                instance.to_owned(),
                "shop".to_owned(),
            ))
        }
        "2.6r" => {
            // Not a design screen: Root password, with Recover root.
            let mut form = reset_password::Form::new(instance, None);
            form.password = PASSWORD.to_owned();
            state.dialogs.reset_password = Some(form);
            Some(Dialog::RootPassword(instance.to_owned()))
        }
        "2.8" => Some(Dialog::InstanceConfig(instance.to_owned())),
        "2.8d" => {
            // An unsaved edit, and two options changed outside the dialog meanwhile.
            let snapshot = snapshot("2.8d");
            if let Some(view) = snapshot
                .instances
                .iter()
                .find(|view| view.instance.name == instance)
            {
                // The dialog was opened before the two options changed elsewhere.
                let mut opened = view.clone();
                opened.instance.config.innodb_buffer_pool_size = "512M".to_owned();
                opened.instance.config.max_allowed_packet = "64M".to_owned();
                let mut form = instance_config::Form::new(&opened);
                form.max_connections = "500".to_owned();
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig(instance.to_owned()))
        }
        "2.9" => Some(Dialog::RemoveInstance(instance.to_owned())),
        "2.1p" => {
            state.databases.selected = Some("postgresql-18".to_owned());
            None
        }
        "2.8c" => {
            state.databases.selected = Some("postgresql-18".to_owned());
            Some(Dialog::InstanceConfig("postgresql-18".to_owned()))
        }
        "2.1m" | "2.1mb" => {
            state.databases.selected = Some("mongodb-8.0".to_owned());
            if screen == "2.1m" {
                state.databases.preview_env_tip = Some("shop".to_owned());
                // The backup of analytics asks whether to cancel it (design updates AL).
                state.databases.cancel_backup =
                    Some(("mongodb-8.0".to_owned(), "analytics".to_owned()));
            }
            None
        }
        "2.2m" => {
            state.dialogs.add_instance = Some(add_instance::Form {
                engine: Engine::Mongodb,
                ..add_instance::Form::default()
            });
            Some(Dialog::AddInstance)
        }
        "2.1s" | "2.1sb" => {
            let search = "meilisearch-1.59";
            state.databases.selected = Some(search.to_owned());
            state.databases.indexes_asked = Some(search.to_owned());
            if screen == "2.1s" {
                state.databases.preview_env_tip = Some(search.to_owned());
            } else {
                state.databases.restore = Some(RestoreAsk {
                    instance: search.to_owned(),
                    dump: PathBuf::from(r"D:\PenDevo\data\backups\meilisearch-1.59")
                        .join("dump-2026-11-29-1012-manual.dump"),
                    what: "the dump of Nov 29, 10:12".to_owned(),
                    from_file: false,
                    backup_first: true,
                });
            }
            None
        }
        "2.2s" => {
            state.dialogs.add_instance = Some(add_instance::Form {
                engine: Engine::Meilisearch,
                ..add_instance::Form::default()
            });
            Some(Dialog::AddInstance)
        }
        "2.8s" => {
            let search = "meilisearch-1.59";
            state.databases.selected = Some(search.to_owned());
            // The master key is being turned on, with a memory limit, and is not saved yet.
            let fixture = snapshot(screen);
            if let Some(view) = fixture
                .instances
                .iter()
                .find(|view| view.instance.name == search)
            {
                let mut form = instance_config::Form::new(view);
                form.master_key = true;
                form.max_indexing_memory = "2 GiB".to_owned();
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig(search.to_owned()))
        }
        "2.8m" => {
            state.databases.selected = Some("mongodb-8.0".to_owned());
            // Authentication is being turned on and is not saved yet.
            let fixture = snapshot(screen);
            if let Some(view) = fixture
                .instances
                .iter()
                .find(|view| view.instance.name == "mongodb-8.0")
            {
                let mut form = instance_config::Form::new(view);
                form.auth = true;
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig("mongodb-8.0".to_owned()))
        }
        "2.1g" => {
            // The pointer rests on MySQL 5.7: its line is hovered and shows its tooltip.
            state.databases.preview_hover = Some("mysql-5.7".to_owned());
            state.databases.preview_row_tip = Some("mysql-5.7".to_owned());
            None
        }
        "2.1gf" => {
            state.databases.filter = Some(Engine::Mysql);
            None
        }
        "2.8b" => {
            state.databases.selected = Some("redis".to_owned());
            Some(Dialog::InstanceConfig("redis".to_owned()))
        }
        "2.1bk" => {
            // Delete of a dropped database's backup waits for its confirmation.
            state.databases.backups = BackupsCardState {
                instance: Some(instance.to_owned()),
                confirm_delete: Some(
                    PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                        .join("blog_test-2026-11-23-1012-before-drop.sql.gz"),
                ),
                ..BackupsCardState::default()
            };
            None
        }
        "2.1bkf" => {
            // The date of shop in the Backups column was clicked.
            state.databases.backups = BackupsCardState {
                instance: Some(instance.to_owned()),
                filter: Some("shop".to_owned()),
                scroll_frames: 30,
                ..BackupsCardState::default()
            };
            None
        }
        "2.7b" => {
            // Restore on the Backups card: the third backup of shop is the source.
            let backup = PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                .join("shop-2026-11-27-1012.sql.gz");
            state.dialogs.import_database =
                Some(import_database::Form::restore(instance, "shop", &backup));
            Some(Dialog::ImportDatabase(
                instance.to_owned(),
                Some("shop".to_owned()),
            ))
        }
        "2.7c" | "2.7d" => {
            // Import clicked with Drop all tables ticked: the dialog asks first (design
            // updates AM); 2.7c backs up first, 2.7d does not.
            let mut form = import_database::Form::new(instance, Some("shop"));
            form.path = r"C:\Users\you\Downloads\shop-live-2026-11-28.sql.gz".to_owned();
            form.backup_first = screen == "2.7c";
            form.confirm_drop = true;
            state.dialogs.import_database = Some(form);
            Some(Dialog::ImportDatabase(
                instance.to_owned(),
                Some("shop".to_owned()),
            ))
        }
        "2.7" => {
            let mut form = import_database::Form::new(instance, Some("shop"));
            form.path = r"C:\Users\you\Downloads\shop-live-2026-11-28.sql.gz".to_owned();
            form.following = Some(import_database::Following {
                instance: instance.to_owned(),
                database: "shop".to_owned(),
                after: 6,
                seen: false,
                cancel_asked: false,
                close_when_asked: false,
            });
            state.dialogs.import_database = Some(form);
            Some(Dialog::ImportDatabase(
                instance.to_owned(),
                Some("shop".to_owned()),
            ))
        }
        _ => None,
    };
    state.dialog = dialog;
}

/// The Services screens: process ids for the running projects, the proxy's
/// routes and reload time, Mailpit's message count and its two builds, and the proxy's two
/// log files.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn services(snapshot: &mut Snapshot, now: u64) {
    let numbers: [(&str, &str, u32); 11] = [
        ("joomla-demo", "apache", 4120),
        ("joomla-demo", "php-cgi", 4188),
        ("joomla-demo", "watch", 5212),
        ("shop-api", "nginx", 3340),
        ("shop-api", "php-cgi", 3398),
        ("shop-api", "vite", 3456),
        ("shop-api", "queue", 3502),
        ("shop-api", "schedule", 3518),
        ("shop-api", "reverb", 3530),
        ("docs-vite", "app", 7712),
        ("api-bun", "app", 6904),
    ];
    for view in &mut snapshot.projects {
        for process in &mut view.processes {
            let found = numbers.iter().find(|(project, key, _)| {
                view.project.name.as_str() == *project && process.key == *key
            });
            if let Some((_, _, pid)) = found {
                process.pid = Some(*pid);
            }
        }
    }
    snapshot.proxy.count = Some(10);
    snapshot.proxy.start_on_open = true;
    snapshot.proxy.last_reload_ms = Some(now - 2 * 60_000);
    snapshot.proxy.started_ms = Some(now - (4 * 60 + 19) * 60_000);
    snapshot.mailpit.count = Some(12);
    snapshot.mailpit.start_on_open = true;
    // Two Mailpit builds for the Build list (design updates AP.5).
    let mut mailpit = simple_builds(&[
        (ComponentKind::Mailpit, "1.27.10"),
        (ComponentKind::Mailpit, "1.26.2"),
    ]);
    snapshot.components.installed.append(&mut mailpit);
    let logs = snapshot.folders.paths().proxy_logs();
    let start = now - 2 * 60_000;
    let mut access = log_file(
        logs.join("access.log"),
        340_000,
        start,
        &[
            &[(
                "2026/11/30 07:58:02 [notice] 4120#2210: signal process started",
                Some(8),
            )],
            &[(
                "2026/11/30 07:58:02 [notice] 4120#2210: reconfiguring (12 routes)",
                Some(8),
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:58:10 +0700] \"GET / HTTP/1.1\" 200 5120 host=joomla-demo.localhost upstream=127.0.0.1:8080 0.042s",
                None,
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:58:11 +0700] \"GET /media/system/js/core.min.js HTTP/1.1\" 200 9312 host=joomla-demo.localhost 0.004s",
                None,
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:58:14 +0700] \"GET /_next/webpack-hmr HTTP/1.1\" 101 0 host=docs-vite.localhost upstream=127.0.0.1:3001",
                None,
            )],
            &[(
                "2026/11/30 07:59:40 [error] 4188#3020: *58 connect() failed (10061: No connection could be made) while connecting to upstream, host: \"shop-next.localhost\", upstream: \"http://127.0.0.1:3000/\"",
                Some(9),
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:59:40 +0700] \"GET / HTTP/1.1\" 502 157 host=shop-next.localhost upstream=127.0.0.1:3000 0.001s",
                None,
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:08:01:03 +0700] \"POST /api/orders HTTP/1.1\" 201 88 host=shop-api.localhost upstream=127.0.0.1:8081 0.118s",
                None,
            )],
        ],
    );
    access.label = "access".to_owned();
    let mut errors = log_file(
        logs.join("error.log"),
        12_000,
        start,
        &[&[(
            "2026/11/30 07:59:40 [error] 4188#3020: *58 connect() failed (10061)",
            Some(9),
        )]],
    );
    errors.label = "errors".to_owned();
    snapshot.proxy.logs = vec![access, errors];
}

/// The Components screens: what is installed and used, the catalog, and PHP 8.2 downloading.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn components(snapshot: &mut Snapshot, now: u64) {
    let php = ComponentKind::Php;
    let mut builds = vec![
        installed_build(php, "8.5.13", "php-8.5.13-nts-Win32-vs17-x64", 36),
        installed_build(php, "8.4.16", "php-8.4.16-nts-Win32-vs17-x64", 34),
        installed_build(php, "8.4.15", "php-8.4.15-nts-Win32-vs17-x64", 33),
        installed_build(php, "8.4.15", "php84-custom-pecl", 35),
        installed_build(php, "8.3.14", "php-8.3.14-nts-Win32-vs17-x64", 32),
        installed_build(php, "8.2.29", "php-8.2.29-nts-Win32-vs17-x64", 31),
        installed_build(php, "7.4.33", "php-7.4.33-nts-Win32-vc15-x64", 27),
        installed_build(php, "5.6.40", "php-5.6.40-nts-Win32-VC11-x86", 18),
        installed_build(php, "", "xampp", 212),
        installed_build(
            ComponentKind::Apache,
            "2.4.71",
            "httpd-2.4.71-250101-win64-VS18",
            64,
        ),
        installed_build(ComponentKind::Nginx, "1.30.8", "nginx-1.30.8", 4),
        installed_build(ComponentKind::Mysql, "8.4.11", "mysql-8.4.11-winx64", 260),
        installed_build(ComponentKind::Mysql, "8.0.46", "mysql-8.0.46-winx64", 250),
        installed_build(
            ComponentKind::Redis,
            "8.10.1",
            "Redis-8.10.1-Windows-x64-cygwin",
            6,
        ),
        installed_build(ComponentKind::Node, "24.11.0", "node-v24.11.0-win-x64", 88),
        installed_build(ComponentKind::Node, "22.21.1", "node-v22.21.1-win-x64", 84),
        installed_build(ComponentKind::Bun, "1.3.2", "bun-windows-x64-1.3.2", 110),
        installed_build(ComponentKind::Mailpit, "1.27.10", "mailpit-1.27.10", 22),
        installed_build(ComponentKind::Composer, "2.8.12", "composer-2.8.12", 3),
        installed_build(ComponentKind::Adminer, "5.4.1", "adminer-5.4.1", 1),
        installed_build(ComponentKind::Adminer, "5.3.0", "adminer-5.3.0", 1),
    ];
    for build in &mut builds {
        let users: &[&str] = match build.folder_name.as_str() {
            "php-8.4.15-nts-Win32-vs17-x64" => &["shop-api"],
            "php84-custom-pecl" => &["crm-laravel"],
            "php-8.3.14-nts-Win32-vs17-x64" => &["joomla-demo", "blog-wp"],
            "php-8.2.29-nts-Win32-vs17-x64" => &["wp-test"],
            "php-7.4.33-nts-Win32-vc15-x64" => &["legacy-site"],
            "httpd-2.4.71-250101-win64-VS18" => &["joomla-demo", "blog-wp", "legacy-site"],
            "nginx-1.30.8" => &["shop-api", "wp-test", "crm-laravel"],
            "node-v24.11.0-win-x64" => &["docs-vite"],
            "node-v22.21.1-win-x64" => &["shop-next"],
            "bun-windows-x64-1.3.2" => &["api-bun", "landing-nuxt"],
            _ => &[],
        };
        build.used_by_projects = users.iter().map(|name| (*name).to_owned()).collect();
        match build.folder_name.as_str() {
            "php84-custom-pecl" => {
                build.added_by_hand = true;
                build.xdebug = Some("3.4.7".to_owned());
            }
            "php-8.4.16-nts-Win32-vs17-x64"
            | "php-8.4.15-nts-Win32-vs17-x64"
            | "php-8.3.14-nts-Win32-vs17-x64" => build.xdebug = Some("3.4.7".to_owned()),
            "php-5.6.40-nts-Win32-VC11-x86" => {
                build.id = None;
                build.build = "NTS x86".to_owned();
                build.health = Health::CantRun {
                    dll: "msvcr110.dll".to_owned(),
                    runtime: VcRuntime::Vc2012,
                    arch: Arch::X86,
                };
            }
            "xampp" => {
                build.id = None;
                build.build = String::new();
                build.health = Health::NotRecognised {
                    reason: "no php-cgi.exe inside".to_owned(),
                };
            }
            "mysql-8.4.11-winx64" => build.used_by_instances = vec!["mysql-8.4".to_owned()],
            "mysql-8.0.46-winx64" => build.used_by_instances = vec!["mysql-8.0".to_owned()],
            "Redis-8.10.1-Windows-x64-cygwin" => build.used_by_instances = vec!["redis".to_owned()],
            "nginx-1.30.8" => build.used_by_proxy = true,
            _ => {}
        }
    }
    for view in &mut snapshot.projects {
        let folder_name = match view.name() {
            "shop-api" => "php-8.4.15-nts-Win32-vs17-x64",
            "crm-laravel" => "php84-custom-pecl",
            "joomla-demo" | "blog-wp" => "php-8.3.14-nts-Win32-vs17-x64",
            "wp-test" => "php-8.2.29-nts-Win32-vs17-x64",
            "legacy-site" => "php-7.4.33-nts-Win32-vc15-x64",
            _ => continue,
        };
        let id = builds
            .iter()
            .find(|build| build.folder_name == folder_name)
            .and_then(|build| build.id.clone());
        if let (Runtime::Php(php), Some(id)) = (&mut view.project.runtime, id) {
            php.php = id;
        }
        view.project.xdebug = view.name() == "joomla-demo";
    }
    snapshot.components.installed = builds;
    snapshot.components.bin = PathBuf::from("D:\\PenDevo\\data\\bin");
    let mut catalog = vec![
        release(ComponentKind::Php, "8.5.13", "NTS x64", 36, false),
        release(ComponentKind::Php, "8.4.16", "NTS x64", 34, false),
        release(ComponentKind::Php, "8.4.15", "NTS x64", 32, false),
        release(ComponentKind::Php, "8.3.14", "NTS x64", 31, false),
        release(ComponentKind::Php, "8.2.29", "NTS x64", 29, false),
        release(ComponentKind::Php, "8.1.33", "NTS x64", 28, false),
        release(ComponentKind::Php, "8.0.30", "NTS x64", 27, false),
        release(ComponentKind::Php, "7.4.33", "NTS x64", 25, false),
        release(ComponentKind::Apache, "2.4.71", "VS18 x64", 12, false),
        release(ComponentKind::Nginx, "1.30.8", "stable", 2, false),
        release(ComponentKind::Nginx, "1.31.10", "mainline", 2, false),
        release(ComponentKind::Mysql, "8.4.11", "x64", 260, true),
        release(ComponentKind::Mysql, "8.0.46", "x64", 250, false),
        release(ComponentKind::Redis, "8.10.1", "x64", 6, false),
        release(ComponentKind::Node, "24.11.0", "x64", 33, true),
        release(ComponentKind::Bun, "1.3.2", "x64", 40, false),
        release(ComponentKind::Mailpit, "1.27.10", "x64", 12, false),
        release(ComponentKind::Composer, "2.8.12", "phar", 3, false),
        release(ComponentKind::CaBundle, "2026-11-05", "pem", 1, false),
    ];
    for entry in &mut catalog {
        match (entry.kind, entry.version.as_str()) {
            (ComponentKind::Php, "8.0.30") | (ComponentKind::Php, "7.4.33") => {
                entry.end_of_life = true;
            }
            (ComponentKind::Php, "8.2.29") => {
                entry.urls = vec![
                    "https://windows.php.net/downloads/releases/php-8.2.29-nts-Win32-vs16-x64.zip"
                        .to_owned(),
                ];
            }
            (ComponentKind::Mysql, "8.0.46") => entry.note = Some("last 8.0 release".to_owned()),
            (ComponentKind::Bun, _) => entry.note = Some("latest release".to_owned()),
            (ComponentKind::Composer, _) => entry.note = Some("latest stable".to_owned()),
            _ => {}
        }
    }
    snapshot.components.catalog = catalog;
    snapshot.components.checked_at = Some((now - (2 * 60 + 48) * 60_000) / 1000);
}

/// The Settings screen: the defaults the design shows.
///
/// * `snapshot` - the snapshot to change.
fn settings_page(snapshot: &mut Snapshot) {
    snapshot.auto_terminal = "PowerShell 7.5".to_owned();
    let php = build_id(snapshot, ComponentKind::Php, "8.3.14");
    let apache = build_id(snapshot, ComponentKind::Apache, "2.4.71");
    let nginx = build_id(snapshot, ComponentKind::Nginx, "1.30.8");
    let node = build_id(snapshot, ComponentKind::Node, "24.11.0");
    let defaults = &mut snapshot.settings.defaults;
    defaults.php = Some(php);
    defaults.apache = Some(apache);
    defaults.nginx = Some(nginx.clone());
    defaults.node = Some(node);
    snapshot.settings.proxy.nginx = Some(nginx);
}

/// A database of the Databases screens.
///
/// * `name` - its name.
/// * `megabytes` - its size.
/// * `last_backup_ms` - when it was last backed up.
fn database(name: &str, megabytes: u64, last_backup_ms: Option<u64>) -> DatabaseInfo {
    DatabaseInfo {
        name: name.to_owned(),
        size_bytes: megabytes * 1_000_000,
        last_backup_ms,
    }
}

/// A log file whose buffer holds the given lines, one second apart from `start_ms`.
///
/// * `path` - the file.
/// * `size` - its size in bytes.
/// * `start_ms` - the time of the first line.
/// * `lines` - each line as spans of text and an ANSI colour.
fn log_file(path: PathBuf, size: u64, start_ms: u64, lines: &[&[(&str, Option<u8>)]]) -> LogFile {
    let mut buffer = LogBuffer::default();
    for (index, spans) in lines.iter().enumerate() {
        let spans = spans
            .iter()
            .map(|(text, color)| Span {
                text: (*text).to_owned(),
                style: Style {
                    foreground: color.map(Color::Indexed),
                    ..Style::default()
                },
            })
            .collect();
        buffer.push(LogLine {
            time_ms: start_ms + index as u64 * 1000,
            source: Arc::from("fixture"),
            line: StyledLine { spans },
        });
    }
    LogFile {
        label: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path,
        size,
        rotated: Vec::new(),
        buffer: Arc::new(Mutex::new(buffer)),
    }
}

/// A log file whose lines are each one span in one colour, at the given times.
///
/// * `path` - the file.
/// * `lines` - (time, text, colour) of each line.
fn timed_log(path: PathBuf, lines: &[(u64, &str, Option<u8>)]) -> LogFile {
    let mut file = log_file(path, 40_000, 0, &[]);
    let mut buffer = LogBuffer::default();
    for (time, text, color) in lines {
        buffer.push(LogLine {
            time_ms: *time,
            source: Arc::from("fixture"),
            line: StyledLine::plain(
                text,
                Style {
                    foreground: color.map(Color::Indexed),
                    ..Style::default()
                },
            ),
        });
    }
    file.buffer = Arc::new(Mutex::new(buffer));
    file
}

/// 1.3c, 1.3d: shop-next crashed on a MySQL connection to ::1.
fn shop_next_logs(view: &mut ProjectView, logs: &std::path::Path, now: u64) {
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
                           127.0.0.1 in the project's .env (Databases › Copy .env gives the right lines)."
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
fn shop_api_logs(view: &mut ProjectView, logs: &std::path::Path, now: u64) {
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
fn docs_vite_terminal(view: &mut ProjectView, logs: &std::path::Path, now: u64) {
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

/// 1.1b: shop-next reinstalls its dependencies after a Node 22 → 24 change.
fn node_starting(snapshot: &mut Snapshot, now: u64) {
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
fn http_wait(snapshot: &mut Snapshot, screen: &str, now: u64) {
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
fn terminal_hot(snapshot: &mut Snapshot) {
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
fn blank_states(snapshot: &mut Snapshot, now: u64) {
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
fn first_run(snapshot: &mut Snapshot, now: u64) {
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
    snapshot.footer = Some(Notice {
        id: 4,
        level: NoticeLevel::Info,
        text: format!(
            "Welcome to PenDevo · data in {}, projects in {}",
            snapshot.folders.data.display(),
            snapshot.folders.projects.display()
        ),
        at_ms: now,
        action: None,
    });
}

/// 0.1: the first start, before the Web proxy's Nginx is installed; 0.1b while it downloads
/// ("0.1b-cancelling" after its Cancel was clicked).
///
/// * `snapshot` - the 1.1h snapshot to change.
/// * `screen` - "0.1", "0.1b", "0.1b-cancelling" or "0.1c".
fn no_proxy_yet(snapshot: &mut Snapshot, screen: &str) {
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

/// Returns an installed build for the fixtures: recognised, runs, installed by PenDevo, unused.
///
/// * `kind` - the component.
/// * `version` - the version found.
/// * `folder_name` - the folder under `bin\<component>`.
/// * `megabytes` - the size on disk.
pub(crate) fn installed_build(
    kind: ComponentKind,
    version: &str,
    folder_name: &str,
    megabytes: u64,
) -> InstalledComponent {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in folder_name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let build = if kind == ComponentKind::Php {
        "NTS x64"
    } else {
        "x64"
    };
    InstalledComponent {
        kind,
        id: Some(format!("{}-{hash:08x}", kind.folder_name())),
        folder_name: folder_name.to_owned(),
        folder: PathBuf::from(format!(
            "D:\\PenDevo\\data\\bin\\{}\\{folder_name}",
            kind.folder_name()
        )),
        version: version.to_owned(),
        build: build.to_owned(),
        added_by_hand: false,
        health: Health::Ready,
        folder_name_says: None,
        xdebug: None,
        php_extensions: Vec::new(),
        pecl_offers: Vec::new(),
        corepack: kind == ComponentKind::Node && pendevo_core::node::release_has_corepack(version),
        size_bytes: megabytes * 1024 * 1024,
        used_by_projects: Vec::new(),
        used_by_instances: Vec::new(),
        used_by_proxy: false,
        used_by_adminer: false,
        on_terminal_path: false,
    }
}

/// Adds two Git builds for the Git tab: the newest, on the Terminal PATH, and one of an older
/// line that is past its end of life, with their catalog entries.
///
/// * `snapshot` - the snapshot to change.
fn git_builds(snapshot: &mut Snapshot) {
    let mut newest = installed_build(ComponentKind::Git, "2.56.1.2", "Git-2.56.1.2-64-bit", 347);
    newest.on_terminal_path = true;
    let older = installed_build(ComponentKind::Git, "2.55.0.5", "Git-2.55.0.5-64-bit", 318);
    snapshot.components.installed.push(newest);
    snapshot.components.installed.push(older);
    let mut line = release(ComponentKind::Git, "2.55.0.5", "64-bit", 117, false);
    line.end_of_life = true;
    line.archived = true;
    snapshot.components.catalog.push(release(
        ComponentKind::Git,
        "2.56.1.2",
        "64-bit",
        208,
        false,
    ));
    snapshot.components.catalog.push(line);
}

/// Returns installed builds with the folder names their downloads unpack to, 30 MB each, for
/// screens that only need builds to pick from.
///
/// * `list` - the components and versions.
fn simple_builds(list: &[(ComponentKind, &str)]) -> Vec<InstalledComponent> {
    let mut builds = Vec::new();
    for (kind, version) in list {
        builds.push(installed_build(
            *kind,
            version,
            &download_folder_name(*kind, version),
            30,
        ));
    }
    builds
}

/// Returns the folder name a component's download unpacks to, such as
/// `php-8.4.15-nts-Win32-vs17-x64` or `node-v24.11.0-win-x64`.
///
/// * `kind` - the component.
/// * `version` - the version.
///
/// Returns the folder name.
fn download_folder_name(kind: ComponentKind, version: &str) -> String {
    match kind {
        ComponentKind::Php => format!("php-{version}-nts-Win32-vs17-x64"),
        ComponentKind::Apache => format!("httpd-{version}-250207-win64-VS17"),
        ComponentKind::Node => format!("node-v{version}-win-x64"),
        ComponentKind::Bun => format!("bun-v{version}-windows-x64"),
        ComponentKind::Mysql | ComponentKind::Mariadb => {
            format!("{}-{version}-winx64", kind.folder_name())
        }
        ComponentKind::Postgresql => format!("postgresql-{version}-windows-x64"),
        ComponentKind::Mongodb => format!("mongodb-win32-x86_64-windows-{version}"),
        _ => format!("{}-{version}", kind.folder_name()),
    }
}

/// Pins the MySQL instances to installed builds, so lists that name an instance's build
/// folder (the closing view) show one: mysql-8.4 runs `mysql-8.4.11-winx64`, mysql-8.0 runs
/// `mysql-8.0.46-winx64`.
///
/// * `snapshot` - the snapshot to change.
fn pin_mysql_instances_to_builds(snapshot: &mut Snapshot) {
    let pins = [("mysql-8.4", "8.4.11"), ("mysql-8.0", "8.0.46")];
    for (name, version) in pins {
        if snapshot
            .components
            .build(ComponentKind::Mysql, version)
            .is_none()
        {
            let folder_name = download_folder_name(ComponentKind::Mysql, version);
            let build = installed_build(ComponentKind::Mysql, version, &folder_name, 260);
            snapshot.components.installed.push(build);
        }
        let id = build_id(snapshot, ComponentKind::Mysql, version);
        for view in &mut snapshot.instances {
            if view.instance.name == name {
                view.instance.version = id.clone();
            }
        }
    }
}

/// Returns the build id of an installed build, as Settings saves it (design updates T).
///
/// * `snapshot` - the installed builds.
/// * `kind` - the component.
/// * `version` - the build's version.
///
/// Returns the id, or the version when no such build is installed.
fn build_id(snapshot: &Snapshot, kind: ComponentKind, version: &str) -> String {
    snapshot
        .components
        .build(kind, version)
        .and_then(|build| build.id.clone())
        .unwrap_or_else(|| version.to_owned())
}

fn release(kind: ComponentKind, version: &str, build: &str, megabytes: u64, lts: bool) -> Release {
    Release {
        kind,
        version: version.to_owned(),
        build: build.to_owned(),
        urls: Vec::new(),
        sha256: None,
        sha256_source: None,
        sha1: None,
        archived: false,
        arch: Default::default(),
        size: Some(megabytes * 1_000_000),
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts,
        end_of_life: false,
        note: None,
    }
}

/// Adds the newest patch of every Node.js major from 10 up for 3.3d, as a Check for new
/// versions finds them on 2026-12-03: 22, 24 and 26 are listed, the others are archived and
/// past their end of life.
///
/// * `snapshot` - the snapshot to change.
fn node_majors(snapshot: &mut Snapshot) {
    for entry in &mut snapshot.components.catalog {
        if entry.kind == ComponentKind::Node {
            entry.build = "win x64".to_owned();
        }
    }
    let majors: [(&str, Option<&str>); 17] = [
        ("26.14.0", Some("Lithium")),
        ("25.9.0", None),
        ("24.23.0", Some("Krypton")),
        ("23.11.1", None),
        ("22.23.5", Some("Jod")),
        ("21.7.3", None),
        ("20.20.2", Some("Iron")),
        ("19.9.0", None),
        ("18.20.8", Some("Hydrogen")),
        ("17.9.1", None),
        ("16.20.2", Some("Gallium")),
        ("15.14.0", None),
        ("14.21.3", Some("Fermium")),
        ("13.14.0", None),
        ("12.22.12", Some("Erbium")),
        ("11.15.0", None),
        ("10.24.1", Some("Dubnium")),
    ];
    for (version, code_name) in majors {
        let listed = ["26.", "24.", "22."]
            .iter()
            .any(|major| version.starts_with(major));
        let mut entry = release(
            ComponentKind::Node,
            version,
            "win x64",
            30,
            code_name.is_some(),
        );
        entry.note = code_name.map(|name| name.to_owned());
        entry.archived = !listed;
        entry.end_of_life = !listed;
        entry.urls = vec![format!(
            "https://nodejs.org/dist/v{version}/node-v{version}-win-x64.zip"
        )];
        snapshot.components.catalog.push(entry);
    }
}

/// Fills in Check for new versions (roadmap 22.8a): for 3.2c a check that has read 5 of its
/// 14 sources, for 3.2d one that has ended with MariaDB's source out of reach.
///
/// * `snapshot` - the snapshot to fill in.
/// * `running` - the check still runs (3.2c).
fn version_check(snapshot: &mut Snapshot, running: bool) {
    use pendevo_core::api::{SourceCheck, SourceState, VersionCheck};
    use pendevo_core::catalog::refresh::REFRESHED_KINDS;
    let done = |new: &[&str], newest: &str, millis: u64| SourceState::Done {
        new_versions: new.iter().map(|version| (*version).to_owned()).collect(),
        newest: Some(newest.to_owned()),
        millis,
    };
    let mut results: Vec<(ComponentKind, SourceState)> = vec![
        (ComponentKind::Php, done(&[], "8.5.13", 820)),
        (ComponentKind::Redis, done(&[], "8.4.0", 640)),
        (
            ComponentKind::Node,
            done(&["24.12.0", "22.21.1"], "25.2.1", 1240),
        ),
        (ComponentKind::Mailpit, done(&["1.28.1"], "1.28.1", 700)),
        (ComponentKind::Composer, done(&[], "2.9.2", 930)),
    ];
    if !running {
        results.extend([
            (ComponentKind::Bun, done(&["1.3.4"], "1.3.4", 1610)),
            (ComponentKind::Adminer, done(&[], "5.4.1", 590)),
            (ComponentKind::Cloudflared, done(&[], "2025.11.1", 610)),
            (ComponentKind::Mongosh, done(&[], "2.5.10", 650)),
            (ComponentKind::Git, done(&[], "2.52.0", 1020)),
            (ComponentKind::Meilisearch, done(&[], "1.28.2", 990)),
            (ComponentKind::Mongodb, done(&[], "8.2.2", 1430)),
            (ComponentKind::MongodbTools, done(&[], "100.13.0", 1380)),
            (
                ComponentKind::Mariadb,
                SourceState::Failed {
                    reason: "Cannot download https://downloads.mariadb.org/rest-api/mariadb/: \
                             the server sent nothing for 30 seconds. Check the internet \
                             connection and try again."
                        .to_owned(),
                    offline: true,
                    millis: 30_000,
                },
            ),
        ]);
    }
    let mut sources: Vec<SourceCheck> = results
        .into_iter()
        .map(|(kind, state)| SourceCheck {
            kind,
            run: 1,
            state,
        })
        .collect();
    for kind in REFRESHED_KINDS {
        if !sources.iter().any(|source| source.kind == kind) {
            sources.push(SourceCheck {
                kind,
                run: 1,
                state: SourceState::Checking,
            });
        }
    }
    snapshot.components.check = VersionCheck {
        run: 1,
        running: if running {
            REFRESHED_KINDS.to_vec()
        } else {
            Vec::new()
        },
        sources,
    };
    snapshot.components.refreshing = running;
    if running {
        snapshot.tasks.push(Task {
            id: 70,
            kind: TaskKind::RefreshCatalog,
            step: "Checking for new versions".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        });
    }
}

/// Adds the archived PHP builds of Install component: 8.5.8 to 8.5.12 for 3.3 and 3.3c (with
/// 8.5.12 downloading), and the PHP 5.6 builds with only a SHA-1 for 3.3b. The PC has every
/// Visual C++ runtime but 2012 x86.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - "3.3", "3.3b", "3.3c", "3.3c-cancelling" or "3.3d"; other screens get
///   nothing.
fn install_releases(snapshot: &mut Snapshot, screen: &str) {
    if screen == "3.3d" {
        node_majors(snapshot);
        return;
    }
    if !matches!(screen, "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling") {
        return;
    }
    if screen.starts_with("3.3c") {
        snapshot.tasks.push(Task {
            id: 8,
            kind: TaskKind::Install {
                kind: ComponentKind::Php,
                version: "8.5.12".to_owned(),
                arch: pendevo_core::builds::Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 15_100_000,
            total_bytes: Some(36_000_000),
            state: TaskState::Running,
        });
    }
    let mut runtimes = Vec::new();
    for runtime in VcRuntime::ALL {
        runtimes.push((runtime, Arch::X64));
        if runtime != VcRuntime::Vc2012 {
            runtimes.push((runtime, Arch::X86));
        }
    }
    snapshot.components.vc_runtimes = runtimes;
    let base = "https://windows.php.net/downloads/releases/archives";
    for patch in (8..=12).rev() {
        let version = format!("8.5.{patch}");
        let mut entry = release(ComponentKind::Php, &version, "NTS x64", 36, false);
        entry.archived = true;
        entry.urls = vec![format!("{base}/php-{version}-nts-Win32-vs17-x64.zip")];
        snapshot.components.catalog.push(entry);
    }
    let old: [(&str, Arch, Option<&str>); 4] = [
        ("5.6.40", Arch::X86, Some("recommended for 5.x")),
        ("5.6.40", Arch::X64, Some("experimental x64 build")),
        ("5.6.39", Arch::X86, None),
        ("5.6.38", Arch::X86, None),
    ];
    for (version, arch, note) in old {
        let mut entry = release(
            ComponentKind::Php,
            version,
            &format!("NTS {} · VC11", arch.label()),
            19,
            false,
        );
        entry.archived = true;
        entry.end_of_life = true;
        entry.arch = arch;
        entry.sha1 = Some("0".repeat(40));
        entry.note = note.map(|text| text.to_owned());
        entry.urls = vec![format!(
            "{base}/php-{version}-nts-Win32-VC11-{}.zip",
            arch.label()
        )];
        snapshot.components.catalog.push(entry);
    }
}

/// Marks the test Cloudflare account connected (Settings › Sharing, 1.8).
///
/// * `snapshot` - the snapshot to change.
fn connect_cloudflare(snapshot: &mut Snapshot) {
    snapshot.cloudflare = pendevo_core::api::CloudflareView {
        connected: true,
        tunnel: Some("pendevo-desktop".to_owned()),
        domain: Some("example.com".to_owned()),
        ..pendevo_core::api::CloudflareView::default()
    };
}

/// Sets up the share screens: 1.8 (own domain, Laravel with Vite running), 1.8b (quick link,
/// WordPress with a fixed address) and 1.1i (shop-api shared).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
fn share_screens(snapshot: &mut Snapshot, screen: &str) {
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
            ("1.1i", "shop-api") => {
                view.share = Some(pendevo_core::api::ShareView {
                    request: pendevo_core::api::ShareRequest::Named {
                        hostname: "shop-api.example.com".to_owned(),
                    },
                    state: pendevo_core::api::ShareState::Live,
                    url: Some("https://shop-api.example.com".to_owned()),
                    log: PathBuf::from(r"D:\PenDevo\data\logs\share\named-tunnel.log"),
                });
            }
            _ => {}
        }
    }
}

/// Screen 5.1: the PenDevo command off, PHP 8.4.15 chosen but XAMPP's PHP wins on the system
/// PATH, Composer, Node.js and MariaDB from PenDevo, Bun not found, PostgreSQL from its own
/// installer. 5.1h has the PenDevo command on; 5.1n has no `pendevo-cli.exe`.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - 5.1, 5.1g, 5.1h or 5.1n.
fn terminal_path_page(snapshot: &mut Snapshot, screen: &str) {
    let folder = snapshot.folders.paths().terminal_path();
    let root = snapshot.folders.paths().root().to_path_buf();
    let command_on = screen == "5.1h";
    let command = PendevoCommandView {
        on: command_on,
        cli_found: screen != "5.1n",
        cli: root.join("pendevo-cli.exe"),
        found: command_on.then(|| FoundCommand {
            file: folder.join(r"pendevo\pendevo.exe"),
            folder: folder.join("pendevo"),
            winner: PathWinner::PenDevo,
        }),
    };
    let choice = |id: &str, kind: ComponentKind, version: &str, folder_name: &str| PathChoice {
        id: id.to_owned(),
        kind,
        version: version.to_owned(),
        folder_name: folder_name.to_owned(),
        build: if kind == ComponentKind::Php {
            "NTS x64".to_owned()
        } else {
            "x64".to_owned()
        },
    };
    let pendevo = |file: PathBuf| {
        let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
        Some(FoundCommand {
            file,
            folder,
            winner: PathWinner::PenDevo,
        })
    };
    let slot = |slot: PathSlot,
                chosen: Option<&str>,
                choices: Vec<PathChoice>,
                found: Option<FoundCommand>| PathSlotView {
        slot,
        chosen: chosen.map(str::to_owned),
        choices,
        found,
        own_php_ini: false,
        commands: slot.commands_of(true),
    };
    snapshot.terminal_path = TerminalPathView {
        slots: vec![
            slot(
                PathSlot::Php,
                Some("php-8415a1c2"),
                vec![
                    choice(
                        "php-8415a1c2",
                        ComponentKind::Php,
                        "8.4.15",
                        "php-8.4.15-nts-Win32-vs17-x64",
                    ),
                    choice(
                        "php-8328b7d0",
                        ComponentKind::Php,
                        "8.3.28",
                        "php-8.3.28-nts-Win32-vs16-x64",
                    ),
                ],
                Some(FoundCommand {
                    file: PathBuf::from(r"C:\xampp\php\php.exe"),
                    folder: PathBuf::from(r"C:\xampp\php"),
                    winner: PathWinner::System,
                }),
            ),
            slot(
                PathSlot::Composer,
                Some("composer-29e4f001"),
                vec![choice(
                    "composer-29e4f001",
                    ComponentKind::Composer,
                    "2.9.2",
                    "composer-2.9.2",
                )],
                pendevo(folder.join(r"shims\composer.cmd")),
            ),
            slot(
                PathSlot::Node,
                Some("node-24c3d2e1"),
                vec![
                    choice(
                        "node-24c3d2e1",
                        ComponentKind::Node,
                        "24.23.0",
                        "node-v24.23.0-win-x64",
                    ),
                    choice(
                        "node-22a0b1c4",
                        ComponentKind::Node,
                        "22.21.1",
                        "node-v22.21.1-win-x64",
                    ),
                ],
                pendevo(folder.join(r"node\node.exe")),
            ),
            slot(
                PathSlot::Bun,
                None,
                vec![choice(
                    "bun-13f0e2a9",
                    ComponentKind::Bun,
                    "1.3.4",
                    "bun-windows-x64",
                )],
                None,
            ),
            slot(
                PathSlot::Mysql,
                Some("mariadb-12d4c7b3"),
                vec![
                    choice(
                        "mariadb-12d4c7b3",
                        ComponentKind::Mariadb,
                        "12.3.1",
                        "mariadb-12.3.1-winx64",
                    ),
                    choice(
                        "mysql-84b2a6e0",
                        ComponentKind::Mysql,
                        "8.4.7",
                        "mysql-8.4.7-winx64",
                    ),
                ],
                pendevo(folder.join(r"mysql\mysql.exe")),
            ),
            slot(
                PathSlot::Postgresql,
                None,
                Vec::new(),
                Some(FoundCommand {
                    file: PathBuf::from(r"C:\Program Files\PostgreSQL\17\bin\psql.exe"),
                    folder: PathBuf::from(r"C:\Program Files\PostgreSQL\17\bin"),
                    winner: PathWinner::System,
                }),
            ),
            slot(PathSlot::Redis, None, Vec::new(), None),
            slot(PathSlot::Cloudflared, None, Vec::new(), None),
            slot(
                PathSlot::Git,
                Some("git-2561a2b7"),
                vec![
                    choice(
                        "git-2561a2b7",
                        ComponentKind::Git,
                        "2.56.1.2",
                        "Git-2.56.1.2-64-bit",
                    ),
                    choice(
                        "git-2550c5d1",
                        ComponentKind::Git,
                        "2.55.0.5",
                        "Git-2.55.0.5-64-bit",
                    ),
                ],
                pendevo(folder.join(r"git\git.exe")),
            ),
        ],
        first_on_user_path: true,
        busy: false,
        folder,
        command,
    };
}

/// Returns the window size of a screen in points: 1600 × 900 for the maximised screen,
/// otherwise the default window size.
///
/// * `screen` - the screen number.
pub fn screen_size(screen: &str) -> [f32; 2] {
    if screen == "1.1f" {
        [1600.0, 900.0]
    } else if screen == "1.3h" || screen == "1.3h-switch" {
        // The PHP tab down to the Extensions card.
        [1100.0, 1250.0]
    } else if screen == "2.1x" {
        // Down to the connection box with its Adminer download line.
        [1100.0, 760.0]
    } else if screen == "5.1g" {
        // Terminal PATH down to its last row, Git.
        [1100.0, 900.0]
    } else if screen == "2.1mb" {
        [1100.0, 700.0]
    } else if screen == "2.1s" {
        [1100.0, 820.0]
    } else if screen == "2.1sb" {
        [1100.0, 1000.0]
    } else if screen == "2.1bk" {
        // The whole instance page down to the connection box, with the Backups card.
        [1100.0, 1340.0]
    } else if screen == "1.4c" || screen == "1.4e" {
        // New project in a taller window: the whole form fits.
        [1100.0, 940.0]
    } else if screen == "1.4f" {
        [1100.0, 900.0]
    } else if screen == "1.4g" {
        [1100.0, 980.0]
    } else if screen == "2.8d" {
        // Instance config with the band: the whole dialog fits.
        [1100.0, 760.0]
    } else if screen == "1.3j" {
        // The Runtime tab down to the second Connection details block.
        [1100.0, 1080.0]
    } else if screen == "1.3js" {
        // Its Start with chips take two lines, so the Meilisearch block needs more room.
        [1100.0, 1140.0]
    } else if screen == "1.1m" {
        [1100.0, 720.0]
    } else if screen == "4.1f" {
        // Settings › General down to the Updates group with the release notes.
        [1100.0, 1000.0]
    } else if screen == "4.1g" || screen == "4.1h" || screen == "4.1i" {
        // Settings › General down to the Updates group.
        [1100.0, 780.0]
    } else if screen == "suffix" {
        // Tall enough to show the WordPress choice at the bottom of the Change the domain
        // suffix confirmation.
        [1100.0, 900.0]
    } else {
        crate::WINDOW_SIZE
    }
}

/// Returns what the engine reports while it loads, for the Loading screens; `None` for the
/// other screens.
///
/// * `screen` - the screen number.
fn loading(screen: &str) -> Option<StartProgress> {
    match screen {
        // Reading 12 projects: one stage of eleven done.
        "1.1j" => Some(StartProgress {
            stage: StartStage::Projects,
            furthest: StartStage::Projects,
            projects: Some(12),
            ..StartProgress::default()
        }),
        // The bin scan: six stages done and 5 of 14 build folders.
        "1.1k" => Some(StartProgress {
            stage: StartStage::BinScan,
            furthest: StartStage::BinScan,
            projects: Some(12),
            databases: Some(3),
            folders: Some((5, 14)),
            failed: None,
        }),
        _ => None,
    }
}

/// Puts the UI in the state a screen shows: the page, an open dialog or popup.
///
/// * `screen` - the screen number.
/// * `state` - the UI state to change.
pub fn set_up(screen: &str, state: &mut UiState) {
    if screen == "1.1" || screen == "1.1p" {
        // The design shows the row under the pointer; a preview has no pointer.
        state.projects.preview_hover = ProjectId::new("docs-vite").ok();
    }
    let view = &mut state.projects.view;
    match screen {
        "1.1c" => {
            view.status = StatusTab::Running;
            view.runtime = vec![RuntimeFilter::Php];
        }
        "1.1d" => {
            view.runtime = vec![RuntimeFilter::Php];
            state.projects.filter_open = true;
        }
        "1.1e" => {
            view.runtime = vec![
                RuntimeFilter::PhpVersion("8.4".to_owned()),
                RuntimeFilter::PhpVersion("8.3".to_owned()),
                RuntimeFilter::Bun,
            ];
            view.web_server = vec![WebServerKind::Nginx];
            view.template = vec![
                Template::Laravel,
                Template::WordPress,
                Template::Nuxt,
                Template::Existing,
                Template::Joomla,
                Template::Vite,
            ];
        }
        // Sorted by name, the starting row would be below the fold.
        "1.1b" | "1.1m" | "1.1o" => view.sort = ProjectSort::LastStarted,
        "closing"
        | "closing-long"
        | "closing-starting"
        | "closing-initializing"
        | "closing-tasks"
        | "closing-cloudflare" => {
            state.closing = true;
        }
        "closing-limit" => {
            // The closing began longer ago than the limit: Close anyway shows.
            state.closing = true;
            state.closing_started = std::time::Instant::now()
                .checked_sub(crate::ui::closing::LIMIT + std::time::Duration::from_secs(1));
        }
        "1.2" => state.projects.menu = Some(id("joomla-demo")),
        "1.2b" => {
            // The row nearest the bottom of the visible list (sorted by name).
            state.projects.menu = Some(id("shop-api"));
            state.projects.preview_hover = Some(id("shop-api"));
        }
        _ => {}
    }
    if screen != "1.1" {
        state.projects.view_loaded = true;
    }
    if screen.starts_with("1.3") {
        set_up_project_page(screen, state);
    }
    match screen {
        "1.4" => {
            let mut form = new_project::Form::new(Template::Joomla);
            form.name = "joomla-demo-2".to_owned();
            form.name_edited = true;
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.4c" | "1.4d" | "1.4ds" | "1.4e" => {
            let mut form = new_project::Form::new(Template::Joomla);
            form.name = "joomla-demo-2".to_owned();
            form.name_edited = true;
            if screen == "1.4d" {
                form.start_with = vec!["mysql-8.4".to_owned(), "redis-8.10".to_owned()];
                form.start_with_edited = true;
            }
            if screen == "1.4ds" {
                form.start_with = vec!["mysql-8.4".to_owned(), "meilisearch-1.59".to_owned()];
                form.start_with_edited = true;
            }
            form.start_with_open = screen != "1.4c";
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.4f" | "1.4g" => {
            let (template, name) = if screen == "1.4f" {
                (Template::Laravel, "crm-app")
            } else {
                (Template::Blank, "api-php")
            };
            let mut form = new_project::Form::new(template);
            form.name = name.to_owned();
            form.name_edited = true;
            form.php = build_id(&snapshot(screen), ComponentKind::Php, "8.4.15");
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.1n" => {
            // Running only, so shop-api's open row is above the fold.
            state.projects.preview_terminal_tip = Some(id("joomla-demo"));
            state.projects.view.status = StatusTab::Running;
        }
        "1.4b" => {
            let mut form = new_project::Form::new(Template::Blank);
            form.name = "landing".to_owned();
            form.name_edited = true;
            form.runtime = new_project::RuntimeKind::Node;
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.5" => state.dialog = Some(Dialog::OnStart(id("joomla-demo"))),
        _ if screen.starts_with("2.") => set_up_databases(screen, state),
        "3.1" => state.navigate(Page::Services),
        "3.1b" => {
            state.navigate(Page::Services);
            state.mailpit_build_open = true;
        }
        "3.2" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Php);
        }
        "3.2a" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Adminer);
        }
        "3.2g" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Git);
        }
        "3.2c" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Php);
        }
        "3.2d" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Mariadb);
        }
        "4.1" | "4.1f" | "4.1g" | "4.1h" | "4.1i" => state.navigate(Page::Settings),
        "4.2" | "4.2b" | "4.2c" | "4.2d" => {
            state.navigate(Page::Settings);
            state.dialog = Some(Dialog::Update("0.3.0".to_owned()));
        }
        "4.1b" => {
            // An unsaved edit on New projects: memory_limit 512M changed to 1G.
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::NewProjects;
            let snapshot = snapshot("4.1b");
            let mut form = settings::Form::from_settings(&snapshot.settings, &snapshot);
            form.memory_limit = "1G".to_owned();
            state.settings.form = Some(form);
        }
        "4.1e" => {
            // 4.1b's unsaved edit, and two settings changed outside the page meanwhile.
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::NewProjects;
            let snapshot = snapshot("4.1e");
            let mut opened = snapshot.settings.clone();
            opened.defaults.php = Some(build_id(&snapshot, ComponentKind::Php, "8.3.14"));
            opened.defaults.web_server = WebServerKind::Apache;
            let mut form = settings::Form::from_settings(&opened, &snapshot);
            form.memory_limit = "1G".to_owned();
            state.settings.form = Some(form);
            state.settings.baseline = Some(opened);
        }
        "4.1c" | "https" | "sharing" | "dns" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
        }
        "4.1d" => {
            // A field typed wrong on Web and domains while Ports and network is open.
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::PortsAndNetwork;
            let snapshot = snapshot("4.1d");
            let mut form = settings::Form::from_settings(&snapshot.settings, &snapshot);
            form.https_port = form.proxy_port.clone();
            state.settings.form = Some(form);
        }
        "5.1" | "5.1g" | "5.1h" | "5.1n" => state.navigate(Page::TerminalPath),
        "1.8" => state.dialog = Some(Dialog::ShareProject(id("shop-api"))),
        "1.8b" => state.dialog = Some(Dialog::ShareProject(id("blog-wp"))),
        "share-setup" => state.dialog = Some(Dialog::ShareProject(id("blog-wp"))),
        "1.1i" => {
            // Running only, so shop-api's open row is above the fold.
            state.projects.open_rows.insert(id("shop-api"), true);
            state.projects.view.status = StatusTab::Running;
        }
        "orphans" => {
            state.navigate(Page::Settings);
            state.dialog = Some(Dialog::Orphans);
        }
        "quit" | "quit-long" => {
            state.dialog = Some(Dialog::ConfirmQuit);
            state.tray_available = true;
        }
        "suffix" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
            let mut settings = snapshot("suffix").settings;
            settings.proxy.domain_suffix = "test".to_owned();
            state.dialog = Some(Dialog::ChangeSuffix(Box::new(settings)));
        }
        "0.1c" => state.proxy_quit_warning = true,
        // Not a design screen: 0.1b after Cancel was clicked (design updates U).
        "0.1b-cancelling" => state.cancelling.remember(3),
        "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Php);
            state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Php)));
            let mut form = install_component::Form::new(ComponentKind::Php);
            if screen == "3.3" {
                form.search = "8.5".to_owned();
            } else if screen.starts_with("3.3c") {
                form.search = "8.5".to_owned();
                form.picked = Some(("8.5.12".to_owned(), Arch::X64));
            } else {
                form.search = "5.6".to_owned();
                form.picked = Some(("5.6.40".to_owned(), Arch::X86));
            }
            state.dialogs.install_component = Some(form);
            if screen == "3.3c-cancelling" {
                // Not a design screen: 3.3c after Cancel was clicked (design updates U).
                state.cancelling.remember(8);
            }
        }
        "3.3d" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Node);
            state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Node)));
            state.dialogs.install_component =
                Some(install_component::Form::new(ComponentKind::Node));
        }
        "3.4" => {
            state.navigate(Page::Services);
            state.dialog = Some(Dialog::ServiceLog(ServiceLog::Proxy));
        }
        "1.6" => state.dialog = Some(Dialog::DeleteProject(id("joomla-demo"))),
        "1.7" => state.dialog = Some(Dialog::DuplicateProject(id("shop-api"))),
        _ => {}
    }
    if screen == "1.1o" {
        for name in ["shop-next", "landing-nuxt"] {
            state.projects.open_rows.insert(id(name), true);
        }
    }
    if screen == "1.1m" {
        for name in ["wp-test", "blog-wp"] {
            state.projects.open_rows.insert(id(name), true);
        }
    }
    if screen == "1.1f" {
        for name in ["joomla-demo", "shop-api"] {
            state.projects.open_rows.insert(id(name), true);
        }
    }
}

/// Opens the project page of a 1.3 screen and makes the unsaved edits it shows.
///
/// * `screen` - the screen number.
/// * `state` - the UI state to change.
fn set_up_project_page(screen: &str, state: &mut UiState) {
    let (name, tab) = match screen {
        "1.3" | "1.3k" | "1.3x" | "1.3h" | "1.3h-switch" => ("joomla-demo", ProjectTab::Php),
        "1.3l" | "1.3m" => ("shop-next", ProjectTab::Logs),
        "1.3b" => ("joomla-demo", ProjectTab::Runtime),
        "1.3c" => ("shop-next", ProjectTab::Runtime),
        "1.3d" => ("shop-next", ProjectTab::Logs),
        "1.3e" => ("shop-api", ProjectTab::Logs),
        "1.3f" => ("docs-vite", ProjectTab::Behaviour),
        "1.3i" => ("legacy-site", ProjectTab::Runtime),
        "1.3j" | "1.3js" => ("joomla-demo", ProjectTab::Runtime),
        _ => ("docs-vite", ProjectTab::Logs),
    };
    state.navigate(Page::Project(id(name), tab));
    let snapshot = snapshot(screen);
    let Some(view) = snapshot.projects.iter().find(|view| view.name() == name) else {
        return;
    };
    // 1.3k: the page was opened before the pendevo command changed the project.
    let mut opened = view.clone();
    if screen == "1.3k" {
        if let Runtime::Php(runtime) = &mut opened.project.runtime {
            runtime.php = "8.3.28".to_owned();
        }
        opened.project.php.memory_limit = Some("512M".to_owned());
    }
    state.project.sync(&opened, &snapshot.components);
    let Some(draft) = state.project.draft.as_mut() else {
        return;
    };
    match screen {
        "1.3" | "1.3k" => {
            draft.php.upload_max_filesize = Some("256M".to_owned());
            draft.php.max_input_vars = Some(5000);
            draft.php.date_timezone = Some("Asia/Ho_Chi_Minh".to_owned());
        }
        "1.3b" => {
            if let Runtime::Php(php) = &mut draft.runtime {
                php.web_server = WebServer {
                    kind: WebServerKind::Nginx,
                    version: "1.30.8".to_owned(),
                };
            }
        }
        "1.3c" => {
            if let Runtime::Js(js) = &mut draft.runtime {
                js.version = "24.11.0".to_owned();
            }
        }
        "1.3f" => draft.behaviour.run_in = RunIn::TerminalWindow,
        // Not a design screen: the PHP tab after PHP 7.4 was picked in Runtime, unsaved.
        "1.3h-switch" => {
            draft.php.extensions.insert("redis".to_owned(), true);
            if let Runtime::Php(php) = &mut draft.runtime {
                php.php = "7.4.33".to_owned();
            }
        }
        "1.3h" => {
            draft.php.upload_max_filesize = Some("256M".to_owned());
            draft.php.max_input_vars = Some(5000);
            draft.php.date_timezone = Some("Asia/Ho_Chi_Minh".to_owned());
            draft.php.extensions.insert("redis".to_owned(), true);
            draft.php.extensions.insert("ftp".to_owned(), false);
        }
        _ => {}
    }
    if screen == "1.3k" {
        // The real project changed while the PHP tab has unsaved edits: the band lists it.
        state.project.sync(view, &snapshot.components);
    }
}

/// The time the fixtures are drawn at: 30 November 2026, 12:00 UTC. The UI clock is frozen
/// to it, so "2 minutes ago" and "38 s" never change between runs.
pub const NOW_MS: u64 = 1_796_040_000_000;

fn now_ms() -> u64 {
    crate::ui::format::freeze_clock(NOW_MS);
    NOW_MS
}

#[expect(
    clippy::expect_used,
    reason = "fixture names are constants that are known to be valid"
)]
fn id(name: &str) -> ProjectId {
    ProjectId::new(name).expect("fixture names are valid")
}

/// A project with the settings every fixture shares.
fn project(name: &str, template: Template, runtime: Runtime) -> Project {
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name: id(name),
        folder: PathBuf::from(format!(r"D:\PenDevo\www\{name}")),
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template,
        runtime,
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment: Default::default(),
        commands: Commands::default(),
        proxy_read_timeout_secs: 60,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    }
}

fn php(
    version: &str,
    server: WebServerKind,
    server_version: &str,
    port: u16,
    fastcgi: u16,
) -> Runtime {
    Runtime::Php(PhpRuntime {
        php: version.to_owned(),
        web_server: WebServer {
            kind: server,
            version: server_version.to_owned(),
        },
        backend_port: Port(port),
        fastcgi_port: Port(fastcgi),
        workers: 4,
        node: None,
    })
}

fn js(engine: JsEngine, version: &str, port: u16) -> Runtime {
    Runtime::Js(JsRuntime {
        engine,
        version: version.to_owned(),
        app_port: Port(port),
    })
}

fn environment(pairs: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn command(name: &str, command: &str) -> ProcessCommand {
    ProcessCommand {
        name: name.to_owned(),
        command: command.to_owned(),
        auto_restart: true,
    }
}

/// A view of a project with no processes and nothing to report.
fn view(project: Project, status: ProjectStatus) -> ProjectView {
    let log_folder = Paths::at(Path::new(r"D:\PenDevo")).project_logs(project.name.as_str());
    ProjectView {
        waiting_for: None,
        failed_link: None,
        http: Default::default(),
        project,
        status,
        processes: Vec::new(),
        error: None,
        progress: None,
        suggestion: None,
        terminal_process: None,
        warning: None,
        local_url: None,
        last_started_ms: None,
        busy: false,
        log_folder,
        framework: None,
        folder_info: Default::default(),
        newer_installed: Vec::new(),
        has_htaccess: false,
        share: None,
        missing_builds: Vec::new(),
        vite_hot: false,
    }
}

fn process(
    key: &str,
    label: &str,
    kind: ProcessKind,
    state: ProcessState,
    port: Option<u16>,
) -> ProcessView {
    ProcessView {
        key: key.to_owned(),
        label: label.to_owned(),
        prefix: key.to_owned(),
        kind,
        state,
        port: port.map(Port),
        pid: None,
        workers: None,
        restarts_used: 0,
        started_ms: None,
        terminal_window: None,
        logs: Vec::new(),
        hint: None,
    }
}

fn running(key: &str, label: &str, kind: ProcessKind, port: Option<u16>) -> ProcessView {
    process(key, label, kind, ProcessState::Running, port)
}

fn php_processes(server: &str, php: &str, port: u16, fastcgi: u16) -> Vec<ProcessView> {
    let mut fastcgi_view = running(
        "php-cgi",
        &format!("php-cgi {php}"),
        ProcessKind::FastCgi,
        Some(fastcgi),
    );
    fastcgi_view.workers = Some(4);
    fastcgi_view.prefix = "php".to_owned();
    vec![
        running(server, server, ProcessKind::WebServer, Some(port)),
        fastcgi_view,
    ]
}

fn projects(now: u64) -> Vec<ProjectView> {
    let mut list = Vec::new();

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
    list.push(joomla);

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
    list.push(shop_next);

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
    list.push(shop_api);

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
    list.push(docs_vite);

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
    list.push(api_bun);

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

fn instance(name: &str, engine: Engine, version: &str, port: u16) -> Instance {
    Instance {
        pinned_build: None,
        name: name.to_owned(),
        engine,
        version: version.to_owned(),
        port: Port(port),
        start_on_open: false,
        initialized: true,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    }
}

fn instance_view(instance: Instance, state: ProcessState, started_ms: Option<u64>) -> InstanceView {
    let override_name = match instance.engine {
        Engine::Redis => "redis.override.conf",
        Engine::Postgresql => "postgresql.override.conf",
        Engine::Mongodb => "mongod.override.yaml",
        Engine::Meilisearch => "meilisearch.override.toml",
        Engine::Mysql | Engine::Mariadb => "my.override.ini",
    };
    let override_file = std::path::PathBuf::from(format!(
        "D:\\PenDevo\\data\\etc\\instances\\{}\\{override_name}",
        instance.name
    ));
    let status = InstanceStatus::from_parts(None, &state);
    let connection = pendevo_core::api::ConnectionDetails::for_instance(&instance, &[]);
    let backups_folder =
        std::path::PathBuf::from(format!("D:\\PenDevo\\data\\backups\\{}", instance.name));
    InstanceView {
        connection,
        linked_by: Vec::new(),
        instance,
        state,
        pid: None,
        disk_bytes: None,
        databases: Vec::new(),
        creating: Vec::new(),
        dropping: Vec::new(),
        busy: None,
        status,
        logs: Vec::new(),
        backups: Vec::new(),
        backups_read: true,
        backups_folder,
        started_ms,
        override_file,
        indexes: Vec::new(),
    }
}

fn instances(now: u64) -> Vec<InstanceView> {
    vec![
        instance_view(
            instance("mysql-8.4", Engine::Mysql, "8.4.7", 3307),
            ProcessState::Running,
            Some(now - 3_600_000),
        ),
        instance_view(
            instance("mysql-8.0", Engine::Mysql, "8.0.44", 3308),
            ProcessState::Stopped,
            None,
        ),
        instance_view(
            instance("redis", Engine::Redis, "8.10.0", 6379),
            ProcessState::Stopped,
            None,
        ),
    ]
}

/// Toasts of every level for the "toasts" preview.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the clock in milliseconds.
fn toasts(snapshot: &mut Snapshot, now: u64) {
    let samples = [
        (
            NoticeLevel::Success,
            "shop-api started on https://shop-api.localhost.",
        ),
        (NoticeLevel::Info, "Diagnostics copied to the clipboard."),
        (
            NoticeLevel::Warning,
            "Terminals that are already open keep the old versions. Open a new terminal to use PHP 8.4.",
        ),
        (
            NoticeLevel::Error,
            "MySQL 8.4 stopped unexpectedly (exit code 1). Check its log, then restart it.",
        ),
    ];
    for (index, (level, text)) in samples.into_iter().enumerate() {
        let crash_action = if level == NoticeLevel::Error {
            Some(NoticeAction::Instance("mysql-8.4".to_owned()))
        } else {
            None
        };
        snapshot.notices.push(Notice {
            id: 10 + index as u64,
            level,
            text: text.to_owned(),
            at_ms: now,
            action: crash_action,
        });
    }
}
