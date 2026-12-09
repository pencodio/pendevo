//! Fixtures of the Settings screens (4.x), the update check and Terminal PATH (5.1).

use std::path::{Path, PathBuf};

use pendevo_core::api::{
    FoundCommand, PathChoice, PathSlotView, PathWinner, PendevoCommandView, TerminalPathView,
};
use pendevo_core::api::{Leftover, Snapshot, Task, TaskKind, TaskState};
use pendevo_core::api::{RolledBack, UpdateFailure, UpdateInstall, UpdateStage};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::ports::Port;
use pendevo_core::settings::WebServerKind;
use pendevo_core::terminal_path::PathSlot;
use pendevo_core::update::check::{AvailableUpdate, CheckError};
use pendevo_core::update::manifest::ReleaseManifest;

use super::builders::build_id;
use super::components::components;

/// The Settings screen: the defaults the design shows.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn settings_page(snapshot: &mut Snapshot) {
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

/// Settings with the custom suffix .test saved: project domains on .test, the DNS server
/// running and the Windows rule not set up yet.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn custom_suffix(snapshot: &mut Snapshot) {
    snapshot.settings.proxy.domain_suffix = "test".to_owned();
    for view in &mut snapshot.projects {
        if let Some(moved) =
            pendevo_core::domains::project_with_suffix(&view.project, "localhost", "test")
        {
            view.project = moved;
        }
    }
    snapshot.dns = pendevo_core::api::DnsView {
        running: true,
        error: None,
        rule: pendevo_core::nrpt::RuleState::Missing,
        rule_busy: false,
    };
}

/// The update check on every screen: PenDevo 0.2.0, checked today at 09:00, and what the
/// update screens (1.1p, 1.1q, 4.1f to 4.1i, 4.2 to 4.2e) show.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' time.
pub(super) fn update_check(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let update = &mut snapshot.update;
    update.current = "0.2.0".to_owned();
    update.last_check_ms = Some(now - 3 * 3_600_000);
    match screen {
        "1.1p" | "4.1f" | "4.2" => update.available = Some(newer_release()),
        // Released 12 May 2026: on the fixtures' 30 Nov 2026 it is over six months old.
        "1.1q" => update.release_date = Some("2026-05-12".to_owned()),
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

/// The newer release the update screens offer.
///
/// Returns the release.
pub(super) fn newer_release() -> AvailableUpdate {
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

/// Marks the test Cloudflare account connected (Settings › Sharing, 1.8).
///
/// * `snapshot` - the snapshot to change.
pub(super) fn connect_cloudflare(snapshot: &mut Snapshot) {
    snapshot.cloudflare = pendevo_core::api::CloudflareView {
        connected: true,
        tunnel: Some("pendevo-desktop".to_owned()),
        domain: Some("example.com".to_owned()),
        ..pendevo_core::api::CloudflareView::default()
    };
}

/// Screen 5.1: the PenDevo command off, PHP 8.4.15 chosen but XAMPP's PHP wins on the system
/// PATH, Composer, Node.js and MariaDB from PenDevo, Bun not found, PostgreSQL from its own
/// installer. 5.1h has the PenDevo command on; 5.1n has no `pendevo-cli.exe`.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - 5.1, 5.1g, 5.1h, 5.1n, 5.1p or 5.1q.
pub(super) fn terminal_path_page(snapshot: &mut Snapshot, screen: &str) {
    let folder = snapshot.folders.paths().terminal_path();
    let root = snapshot.folders.paths().root().to_path_buf();
    let command_on = matches!(screen, "5.1h" | "5.1p" | "5.1q");
    let command = PendevoCommandView {
        on: command_on,
        cli_found: screen != "5.1n",
        cli: root.join("pendevo-cli.exe"),
        found: command_on.then(|| FoundCommand {
            file: folder.join(r"pendevo\pendevo.exe"),
            folder: folder.join("pendevo"),
            winner: PathWinner::PenDevo,
        }),
        // 5.1p: another Windows account holds the command's pipe; 5.1q: another PenDevo of
        // the same user (design updates BI.2).
        pipe: match screen {
            "5.1p" => pendevo_core::api::CommandPipeState::OtherAccount {
                account: Some(r"DESKTOP-7Q2\guest".to_owned()),
            },
            "5.1q" => pendevo_core::api::CommandPipeState::OtherPenDevo {
                program: Some(PathBuf::from(r"E:\Tools\PenDevo\pendevo.exe")),
            },
            _ => pendevo_core::api::CommandPipeState::Serving,
        },
    };
    snapshot.terminal_path = TerminalPathView {
        slots: terminal_path_slots(&folder),
        first_on_user_path: true,
        busy: false,
        folder,
        command,
    };
}

/// Returns the rows of the Terminal PATH page, PHP to Git.
///
/// * `folder` - the Terminal PATH folder.
///
/// Returns one row per slot.
fn terminal_path_slots(folder: &Path) -> Vec<PathSlotView> {
    vec![
        path_slot(
            PathSlot::Php,
            Some("php-8415a1c2"),
            vec![
                path_choice(
                    "php-8415a1c2",
                    ComponentKind::Php,
                    "8.4.15",
                    "php-8.4.15-nts-Win32-vs17-x64",
                ),
                path_choice(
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
        path_slot(
            PathSlot::Composer,
            Some("composer-29e4f001"),
            vec![path_choice(
                "composer-29e4f001",
                ComponentKind::Composer,
                "2.9.2",
                "composer-2.9.2",
            )],
            found_in_pendevo(folder.join(r"shims\composer.cmd")),
        ),
        path_slot(
            PathSlot::Node,
            Some("node-24c3d2e1"),
            vec![
                path_choice(
                    "node-24c3d2e1",
                    ComponentKind::Node,
                    "24.23.0",
                    "node-v24.23.0-win-x64",
                ),
                path_choice(
                    "node-22a0b1c4",
                    ComponentKind::Node,
                    "22.21.1",
                    "node-v22.21.1-win-x64",
                ),
            ],
            found_in_pendevo(folder.join(r"node\node.exe")),
        ),
        path_slot(
            PathSlot::Bun,
            None,
            vec![path_choice(
                "bun-13f0e2a9",
                ComponentKind::Bun,
                "1.3.4",
                "bun-windows-x64",
            )],
            None,
        ),
        path_slot(
            PathSlot::Mysql,
            Some("mariadb-12d4c7b3"),
            vec![
                path_choice(
                    "mariadb-12d4c7b3",
                    ComponentKind::Mariadb,
                    "12.3.1",
                    "mariadb-12.3.1-winx64",
                ),
                path_choice(
                    "mysql-84b2a6e0",
                    ComponentKind::Mysql,
                    "8.4.7",
                    "mysql-8.4.7-winx64",
                ),
            ],
            found_in_pendevo(folder.join(r"mysql\mysql.exe")),
        ),
        path_slot(
            PathSlot::Postgresql,
            None,
            Vec::new(),
            Some(FoundCommand {
                file: PathBuf::from(r"C:\Program Files\PostgreSQL\17\bin\psql.exe"),
                folder: PathBuf::from(r"C:\Program Files\PostgreSQL\17\bin"),
                winner: PathWinner::System,
            }),
        ),
        path_slot(PathSlot::Redis, None, Vec::new(), None),
        path_slot(PathSlot::Cloudflared, None, Vec::new(), None),
        path_slot(
            PathSlot::Git,
            Some("git-2561a2b7"),
            vec![
                path_choice(
                    "git-2561a2b7",
                    ComponentKind::Git,
                    "2.56.1.2",
                    "Git-2.56.1.2-64-bit",
                ),
                path_choice(
                    "git-2550c5d1",
                    ComponentKind::Git,
                    "2.55.0.5",
                    "Git-2.55.0.5-64-bit",
                ),
            ],
            found_in_pendevo(folder.join(r"git\git.exe")),
        ),
    ]
}

/// Returns a build a Terminal PATH row offers.
///
/// * `id` - the build id.
/// * `kind` - the component.
/// * `version` - the version.
/// * `folder_name` - the folder under `bin\<component>`.
///
/// Returns the choice.
fn path_choice(id: &str, kind: ComponentKind, version: &str, folder_name: &str) -> PathChoice {
    PathChoice {
        id: id.to_owned(),
        kind,
        version: version.to_owned(),
        folder_name: folder_name.to_owned(),
        build: if kind == ComponentKind::Php {
            "NTS x64".to_owned()
        } else {
            "x64".to_owned()
        },
    }
}

/// Returns a command a terminal finds in PenDevo's Terminal PATH folder.
///
/// * `file` - the program or shim.
///
/// Returns what the terminal finds.
fn found_in_pendevo(file: PathBuf) -> Option<FoundCommand> {
    let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
    Some(FoundCommand {
        file,
        folder,
        winner: PathWinner::PenDevo,
    })
}

/// Returns a row of the Terminal PATH page.
///
/// * `slot` - the slot.
/// * `chosen` - the build id chosen for it, if any.
/// * `choices` - the builds it offers.
/// * `found` - what a terminal finds for its command.
///
/// Returns the row.
fn path_slot(
    slot: PathSlot,
    chosen: Option<&str>,
    choices: Vec<PathChoice>,
    found: Option<FoundCommand>,
) -> PathSlotView {
    PathSlotView {
        slot,
        chosen: chosen.map(str::to_owned),
        choices,
        found,
        own_php_ini: false,
        commands: slot.commands_of(true),
    }
}

/// The Settings screens: the Components fixtures and the defaults of the Settings page, and
/// what each screen adds. "sharing" is not a design screen: Web and domains down to the
/// Sharing group; "https", "dns", "suffix" and "orphans" are not either (local HTTPS on, the
/// custom suffix, a WordPress address from the database, processes left behind).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn settings_screens(snapshot: &mut Snapshot, screen: &str, now: u64) {
    components(snapshot, now);
    settings_page(snapshot);
    match screen {
        "4.1" | "4.1b" | "4.1c" | "4.1d" | "4.1e" | "sharing" => {
            if screen == "4.1e" {
                // Changed elsewhere while the page had an unsaved edit (see set_up).
                snapshot.settings.defaults.php =
                    Some(build_id(snapshot, ComponentKind::Php, "8.4.15"));
                snapshot.settings.defaults.web_server = WebServerKind::Nginx;
            }
            connect_cloudflare(snapshot);
        }
        "4.4" => {
            // Not a design screen: Disconnect Cloudflare asks first (design updates BR), with
            // shop-api shared on the domain.
            connect_cloudflare(snapshot);
            for view in &mut snapshot.projects {
                if view.name() == "shop-api" {
                    view.share = Some(super::projects::live_share());
                }
            }
        }
        "https" => {
            // Not a design screen: Settings with local HTTPS on (design updates M).
            snapshot.https = pendevo_core::api::HttpsView {
                state: pendevo_core::certs::TrustState::Trusted,
                port: Port(443),
                busy: false,
                renewing: false,
                ca_file: PathBuf::from(r"D:\PenDevo\data\certs\ca.pem"),
                valid_until: None,
                limits: Some(vec!["localhost".to_owned()]),
            };
        }
        "4.1j" | "4.1k" | "4.3" | "4.1m" | "4.1n" | "4.1o" => {
            // Local HTTPS on with the CA's last day and Renew (design updates AX). The fixtures'
            // clock is 30 Nov 2026 12:00, so 4.1k's CA has 76 days left. 4.1m: a CA made
            // before the name limits on .test (design updates BH.2); 4.1n: a three-year CA,
            // with ".dev" typed in the Domain suffix (set up in the UI state).
            connect_cloudflare(snapshot);
            let valid_until = match screen {
                // 14 Feb 2027 12:00 UTC.
                "4.1k" => 1_802_606_400,
                // 6 Dec 2029 12:00 UTC.
                "4.1n" => 1_891_252_800,
                // 8 Dec 2029 12:00 UTC.
                "4.1o" => 1_891_425_600,
                // 6 Dec 2036 12:00 UTC.
                _ => 2_112_177_600,
            };
            let limits = if screen == "4.1m" {
                custom_suffix(snapshot);
                snapshot.dns.rule = pendevo_core::nrpt::RuleState::Active;
                None
            } else if screen == "4.1o" {
                // DNS for .test not set up: Set up and Remove only (design updates BI.3).
                custom_suffix(snapshot);
                Some(vec!["localhost".to_owned(), "test".to_owned()])
            } else {
                Some(vec!["localhost".to_owned()])
            };
            snapshot.https = pendevo_core::api::HttpsView {
                state: pendevo_core::certs::TrustState::Trusted,
                port: Port(443),
                busy: false,
                renewing: false,
                ca_file: PathBuf::from(r"D:\PenDevo\data\certs\ca.pem"),
                valid_until: Some(valid_until),
                limits,
            };
        }
        "4.1w" => {
            // Not a design screen: the folder warnings on General (design updates BW), with
            // the projects folder in a OneDrive Documents folder.
            let projects = PathBuf::from(r"C:\Users\Ann\OneDrive\Documents\PenDevo Projects");
            snapshot.settings.projects_folder = Some(projects.clone());
            snapshot.folders.projects = projects;
            snapshot.folders.warnings = pendevo_core::folder_warnings::folder_warnings(
                &snapshot.folders.data,
                &snapshot.folders.projects,
                &[],
            );
        }
        "dns" => custom_suffix(snapshot),
        "suffix" => wordpress_address_from_database(snapshot),
        "orphans" => orphans(snapshot),
        _ => {}
    }
}

/// A WordPress project whose address comes from the database, for the suffix change.
///
/// * `snapshot` - the snapshot to change.
fn wordpress_address_from_database(snapshot: &mut Snapshot) {
    for view in &mut snapshot.projects {
        if view.name() == "wp-test" || view.name() == "blog-wp" {
            view.folder_info.wordpress = Some(pendevo_core::wordpress::SiteAddress::Fixed {
                read_only: view.name() == "blog-wp",
            });
        }
    }
}

/// Processes PenDevo started that run on with no project or instance.
///
/// * `snapshot` - the snapshot to change.
fn orphans(snapshot: &mut Snapshot) {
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
