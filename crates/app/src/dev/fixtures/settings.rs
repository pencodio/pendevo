//! Fixtures of the Settings screens (4.x), the update check and Terminal PATH (5.1).

use std::path::{Path, PathBuf};

use pendevo_core::api::{
    FoundCommand, PathChoice, PathSlotView, PathWinner, PendevoCommandView, TerminalPathView,
};
use pendevo_core::api::{RolledBack, UpdateFailure, UpdateInstall, UpdateStage};
use pendevo_core::api::{Snapshot, Task, TaskKind, TaskState};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::terminal_path::PathSlot;
use pendevo_core::update::check::{AvailableUpdate, CheckError};
use pendevo_core::update::manifest::ReleaseManifest;

use super::builders::build_id;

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
pub(super) fn custom_suffix(snapshot: &mut Snapshot) {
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

/// The update check on every screen: PenDevo 0.2.0, checked today at 09:00, and what the
/// update screens (1.1p, 4.1f to 4.1i, 4.2 to 4.2e) show.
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
/// * `screen` - 5.1, 5.1g, 5.1h or 5.1n.
pub(super) fn terminal_path_page(snapshot: &mut Snapshot, screen: &str) {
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
