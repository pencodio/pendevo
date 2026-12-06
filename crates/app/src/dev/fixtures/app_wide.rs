//! Fixtures of the screens that cover the whole window: toasts, left-over processes, closing
//! and quit.

use std::path::PathBuf;

use pendevo_core::api::{
    Closing, InstanceStatus, Leftover, Notice, NoticeAction, NoticeLevel, ProcessState,
    ProjectStatus, Snapshot, StillStarting, Task, TaskKind, TaskState,
};
use pendevo_core::builds::Arch;
use pendevo_core::catalog::ComponentKind;

use super::databases::pin_mysql_instances_to_builds;

/// Toasts of every level for the "toasts" preview.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the clock in milliseconds.
pub(super) fn toasts(snapshot: &mut Snapshot, now: u64) {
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

/// The left-over processes screen: three PenDevo processes still running from a run that
/// ended without closing them.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn leftovers(snapshot: &mut Snapshot) {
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

/// The services strip while MySQL 8.0 is still starting: its chip shows it like a starting
/// project row.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn strip_starting(snapshot: &mut Snapshot, now: u64) {
    let view = &mut snapshot.instances[1];
    view.state = ProcessState::Starting;
    view.busy = Some("Starting".to_owned());
    view.status = InstanceStatus::Starting;
    // Starting for 2:31, shown on its chip (design updates AZ).
    view.started_ms = Some(now - 151_000);
}

/// Quit with thirty more running projects, so the list of running projects is long.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn quit_long(snapshot: &mut Snapshot) {
    let first = snapshot.projects[0].clone();
    for number in 1..=30 {
        let mut view = first.clone();
        view.status = ProjectStatus::Running;
        if let Ok(name) = pendevo_core::project::ProjectId::new(&format!("project-{number}")) {
            view.project.name = name;
        }
        snapshot.projects.push(view);
    }
}

/// The closing screens: what PenDevo still waits for while it closes.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - "closing", "closing-starting", "closing-initializing", "closing-tasks",
///   "closing-limit", "closing-cloudflare" or "closing-long"; other screens get nothing.
pub(super) fn closing_screens(snapshot: &mut Snapshot, screen: &str) {
    match screen {
        "closing" => {
            pin_mysql_instances_to_builds(snapshot);
            snapshot.closing = Some(waiting_for(&["mysql-8.4", "shop-api"]));
        }
        "closing-starting" => {
            pin_mysql_instances_to_builds(snapshot);
            let mut closing = waiting_for(&["mysql-8.4", "mysql-8.0"]);
            closing.still_starting = vec![
                StillStarting {
                    name: "mysql-8.4".to_owned(),
                    initializing: false,
                },
                StillStarting {
                    name: "mysql-8.0".to_owned(),
                    initializing: true,
                },
            ];
            snapshot.closing = Some(closing);
        }
        "closing-initializing" => {
            // A first start still creates the data folder (54 s on a hard disk).
            pin_mysql_instances_to_builds(snapshot);
            let mut closing = waiting_for(&["mysql-8.4", "shop-api"]);
            closing.still_starting = vec![StillStarting {
                name: "mysql-8.4".to_owned(),
                initializing: true,
            }];
            snapshot.closing = Some(closing);
        }
        "closing-tasks" | "closing-limit" => {
            // Closing during a download and a new project: both are cancelled first.
            pin_mysql_instances_to_builds(snapshot);
            snapshot.closing = Some(waiting_for(&["mysql-8.4", "shop-api"]));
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
            pin_mysql_instances_to_builds(snapshot);
            snapshot.closing = Some(waiting_for(&["mysql-8.4", "shop-api"]));
            snapshot.cloudflare.connected = true;
            snapshot.cloudflare.tunnel = Some("pendevo-desktop".to_owned());
            snapshot.cloudflare.task = Some(pendevo_core::api::CloudflareTask::Disconnecting);
        }
        "closing-long" => {
            let mut names = vec!["mysql-8.4".to_owned()];
            for number in 1..=30 {
                names.push(format!("project-{number}"));
            }
            snapshot.closing = Some(Closing {
                waiting_for: names,
                ..Default::default()
            });
        }
        _ => {}
    }
}

/// Returns a closing that waits for the given names and nothing else.
///
/// * `names` - the instances and projects it waits for.
///
/// Returns the closing.
fn waiting_for(names: &[&str]) -> Closing {
    Closing {
        waiting_for: names.iter().map(|name| (*name).to_owned()).collect(),
        ..Default::default()
    }
}
