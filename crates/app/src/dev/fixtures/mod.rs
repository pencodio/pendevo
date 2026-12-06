//! The sample data of the design screens as a fake [`Snapshot`] (spec: Design files and the
//! preview loop). Ten projects: shop-next crashed; shop-api with nginx, php-cgi 8.4, npm run
//! dev, queue:work, schedule:work and reverb:start; docs-vite and api-bun running; MySQL 8.4
//! running, MySQL 8.0 and Redis stopped; Web proxy and Mailpit running.
//!
//! This is the only place where the designs' example data may appear.

mod app_wide;
mod builders;
mod components;
mod databases;
mod project_page;
mod projects;
mod services;
mod settings;
mod ui_state;

use std::path::PathBuf;

use pendevo_core::api::{
    Closing, Folders, InstanceStatus, Leftover, Notice, NoticeLevel, ProcessState, ProjectStatus,
    SharedService, Snapshot, StartProgress, StartStage, StillStarting, Task, TaskKind, TaskState,
};
use pendevo_core::builds::Arch;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::ports::Port;
use pendevo_core::settings::{Settings, WebServerKind};

use app_wide::toasts;
use builders::build_id;
use components::{components, git_builds, install_releases, version_check};
use databases::{databases, instances, linked_instances, pin_mysql_instances_to_builds};
use project_page::{missing_builds, project_page};
use projects::{
    blank_states, dialogs, first_run, http_wait, no_proxy_yet, node_starting, projects,
    projects_start_with, share_screens, terminal_hot,
};
use services::services;
use settings::{
    connect_cloudflare, custom_suffix, settings_page, terminal_path_page, update_check,
};

#[cfg(test)]
pub(crate) use builders::installed_build;
pub use ui_state::set_up;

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
pub(super) fn loading(screen: &str) -> Option<StartProgress> {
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

/// The time the fixtures are drawn at: 30 November 2026, 12:00 UTC. The UI clock is frozen
/// to it, so "2 minutes ago" and "38 s" never change between runs.
pub const NOW_MS: u64 = 1_796_040_000_000;

fn now_ms() -> u64 {
    crate::ui::format::freeze_clock(NOW_MS);
    NOW_MS
}
