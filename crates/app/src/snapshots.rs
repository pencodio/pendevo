//! `egui_kittest` snapshot tests: each design screen drawn from the fixtures (spec: Testing
//! strategy → UI). A theme or layout change that alters a screen fails its test; run with
//! `UPDATE_SNAPSHOTS=1` to accept the new pictures in `tests/snapshots`.

use std::sync::{Arc, RwLock};

use eframe::egui;
use egui_kittest::Harness;
use pendevo_core::api::CoreHandle;

use crate::app::{PenDevoApp, set_up_context};
use crate::dev::fixtures;

/// Builds a harness that draws one screen at its design size, one pixel per point.
///
/// * `screen` - the screen number.
fn harness(screen: &str) -> Harness<'static, PenDevoApp> {
    let snapshot = Arc::new(fixtures::snapshot(screen));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(snapshot)));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up(screen, &mut app.state);
    let size = fixtures::screen_size(screen);
    Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_pixels_per_point(1.0)
        .wgpu()
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app)
}

/// Sets up fonts and theme like the app, without animations, so popups are drawn in full.
///
/// * `context` - the harness's context.
fn set_up_test_context(context: &egui::Context) {
    set_up_context(context);
    context.all_styles_mut(|style| style.animation_time = 0.0);
}

/// Draws a screen until it settles and compares it with its snapshot.
///
/// * `screen` - the screen number.
fn check(screen: &str) {
    let mut harness = harness(screen);
    harness.run_steps(4);
    harness.snapshot(screen);
}

#[test]
fn screen_0_1_install_proxy() {
    check("0.1");
}

#[test]
fn screen_0_1b_install_proxy_downloading() {
    check("0.1b");
}

/// Install Nginx in Install the Web proxy (0.1) sends the install marked as the proxy's, so the
/// Web proxy starts once it is done; it never sends a plain Install.
#[test]
fn install_in_install_the_web_proxy_marks_the_install_for_the_proxy() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let snapshot = fixtures::snapshot("0.1");
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("0.1", &mut app.state);
    let size = fixtures::screen_size("0.1");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label_contains("Install Nginx").click();
    harness.run_steps(2);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::InstallProxy { .. })),
        "Install Nginx did not send InstallProxy"
    );
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::Install { .. })),
        "Install Nginx sent a plain Install"
    );
}

/// Cancel in Install the Web proxy (0.1b) reaches the core as a Cancel of the Nginx install.
#[test]
fn cancel_in_install_the_web_proxy_cancels_the_download() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, TaskKind};

    let snapshot = fixtures::snapshot("0.1b");
    let task = snapshot
        .tasks
        .iter()
        .find(|task| matches!(task.kind, TaskKind::Install { .. }))
        .map(|task| task.id)
        .unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("0.1b", &mut app.state);
    let size = fixtures::screen_size("0.1b");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(id) if id == task));
    assert!(cancelled, "Cancel did not send CancelTask({task})");
    // Until the task ends, the link reads Cancelling… and cannot be clicked again.
    assert!(harness.query_by_label("Cancel").is_none());
    harness.get_by_label("Cancelling…");
}

/// Cancel of Connect Cloudflare (Settings › Sharing) cancels its task and turns into a
/// greyed Cancelling… until the task ends, like the Cancel of every other task.
#[test]
fn cancel_of_connect_cloudflare_waits_for_the_core() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{CloudflareTask, Command, Task, TaskKind, TaskState};

    let connect = |state: TaskState| Task {
        id: 950,
        kind: TaskKind::ConnectCloudflare,
        step: "Waiting for the login".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state,
    };
    let base = fixtures::snapshot("sharing");
    let with = |task: Task, connecting: bool| {
        let mut snapshot = base.clone();
        snapshot.cloudflare = pendevo_core::api::CloudflareView::default();
        snapshot
            .components
            .installed
            .push(fixtures::installed_build(
                pendevo_core::catalog::ComponentKind::Cloudflared,
                "2026.11.2",
                "cloudflared-2026.11.2",
                53,
            ));
        if connecting {
            snapshot.cloudflare.task = Some(CloudflareTask::Connecting);
        }
        snapshot.tasks.push(task);
        Arc::new(snapshot)
    };
    let shared = Arc::new(RwLock::new(with(connect(TaskState::Running), true)));
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("sharing", &mut app.state);
    let size = fixtures::screen_size("sharing");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(950)));
    assert!(cancelled, "Cancel did not send CancelTask(950)");
    harness.get_by_label("Cancelling…");
    assert!(harness.query_by_label("Cancel").is_none());

    // The task ends: Connect Cloudflare is offered again.
    *shared.write().unwrap() = with(connect(TaskState::Cancelled), false);
    harness.run_steps(2);
    assert!(harness.query_by_label("Cancelling…").is_none());
    harness.get_by_label("Connect Cloudflare");
}

/// Not a design screen: 0.1b after Cancel was clicked.
#[test]
fn screen_0_1b_install_proxy_cancelling() {
    check("0.1b-cancelling");
}

/// Cancel in Import into a database (2.7) stops the import and keeps the dialog open, with a
/// greyed Cancelling… until the import has ended.
#[test]
fn cancel_in_import_keeps_the_dialog_with_cancelling() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let snapshot = fixtures::snapshot("2.7");
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("2.7", &mut app.state);
    let size = fixtures::screen_size("2.7");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(7)));
    assert!(cancelled, "Cancel did not send CancelTask(7)");
    harness.get_by_label("Cancelling…");
    assert!(harness.query_by_label("Cancel").is_none());
}

/// While an import drops the tables (the point of no return), Import into a database (2.7)
/// shows "Dropping… cannot be cancelled" and no Cancel; ✕ closes the dialog without a cancel.
#[test]
fn import_shows_no_cancel_while_it_drops_the_tables() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, DROPPING_STEP, TaskKind};

    let mut snapshot = fixtures::snapshot("2.7");
    for task in &mut snapshot.tasks {
        if matches!(task.kind, TaskKind::Import { .. }) {
            task.step = DROPPING_STEP.to_owned();
        }
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("2.7", &mut app.state);
    let size = fixtures::screen_size("2.7");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label_contains(DROPPING_STEP);
    assert!(harness.query_by_label("Cancel").is_none());
    assert!(harness.query_by_label("Cancelling…").is_none());
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(_)));
    assert!(!cancelled, "a cancel was sent");
}

/// Import into a database (2.7) follows only the import its own click started: an earlier
/// import of the same database is not read as it, Import stays disabled until the core takes
/// the command, and a refused import shows why.
#[test]
fn import_follows_only_the_import_it_started() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, Task, TaskKind, TaskState};

    let import = |id: u64, state: TaskState| Task {
        id,
        kind: TaskKind::Import {
            instance: "mysql-8.4".to_owned(),
            database: "shop".to_owned(),
            file: "shop-live-2026-11-28.sql.gz".to_owned(),
            collation_changes: Vec::new(),
        },
        step: format!("Step of import {id}"),
        done_bytes: 0,
        total_bytes: None,
        state,
    };
    let mut base = fixtures::snapshot("2.7");
    base.tasks
        .retain(|task| !matches!(task.kind, TaskKind::Import { .. }));
    let with_tasks = |tasks: Vec<Task>| {
        let mut snapshot = base.clone();
        snapshot.tasks.extend(tasks);
        Arc::new(snapshot)
    };
    let shared = Arc::new(RwLock::new(with_tasks(vec![import(
        7,
        TaskState::Cancelled,
    )])));
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("2.7", &mut app.state);
    let size = fixtures::screen_size("2.7");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    let set = |tasks: Vec<Task>| {
        *shared.write().unwrap() = with_tasks(tasks);
    };
    let imports_sent = |receiver: &std::sync::mpsc::Receiver<Command>| {
        receiver
            .try_iter()
            .filter(|command| matches!(command, Command::ImportDatabase { .. }))
            .count()
    };
    harness.run_steps(2);

    // The followed import was cancelled: Import can be clicked again.
    harness.get_by_label_contains("Step of import 7");
    click_import(&mut harness);
    assert_eq!(imports_sent(&receiver), 1);

    // The core has not taken it yet: the old cancelled import is not shown as this one, and
    // Import is disabled.
    assert!(
        harness
            .query_by_label_contains("Step of import 7")
            .is_none()
    );
    click_import(&mut harness);
    assert_eq!(imports_sent(&receiver), 0, "Import was sent twice");

    // The core refuses it: the dialog shows why, and Import works again.
    set(vec![
        import(7, TaskState::Cancelled),
        import(
            8,
            TaskState::Failed {
                message: "Start mysql-8.4 first, then try again.".to_owned(),
            },
        ),
    ]);
    harness.run_steps(2);
    harness.get_by_label_contains("Start mysql-8.4 first");
    click_import(&mut harness);
    assert_eq!(imports_sent(&receiver), 1);
}

/// Cancel in Import into a database (2.7) clicked before the core has taken the command is
/// remembered: the dialog shows Cancelling… and the import is cancelled once its task appears.
#[test]
fn cancel_before_the_import_appears_cancels_it_once_it_does() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, Task, TaskKind, TaskState};

    let import = |id: u64| Task {
        id,
        kind: TaskKind::Import {
            instance: "mysql-8.4".to_owned(),
            database: "shop".to_owned(),
            file: "shop-live-2026-11-28.sql.gz".to_owned(),
            collation_changes: Vec::new(),
        },
        step: "Backing up first".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state: TaskState::Running,
    };
    let mut base = fixtures::snapshot("2.7");
    base.tasks
        .retain(|task| !matches!(task.kind, TaskKind::Import { .. }));
    let with_tasks = |tasks: Vec<Task>| {
        let mut snapshot = base.clone();
        snapshot.tasks.extend(tasks);
        Arc::new(snapshot)
    };
    let shared = Arc::new(RwLock::new(with_tasks(Vec::new())));
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("2.7", &mut app.state);
    let size = fixtures::screen_size("2.7");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);

    // The core has not taken the command yet: Cancel is remembered, the dialog stays open.
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    harness.get_by_label("Cancelling…");
    let sent_early = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(_)));
    assert!(!sent_early, "a cancel was sent before the task existed");

    // The task appears: it is cancelled at once.
    *shared.write().unwrap() = with_tasks(vec![import(9)]);
    harness.run_steps(2);
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(9)));
    assert!(cancelled, "the import was not cancelled once it appeared");
    harness.get_by_label("Cancelling…");
}

/// While a backup of the picked database runs, Import into a database (2.7) keeps Import
/// disabled and says why.
#[test]
fn import_waits_for_a_backup_of_the_same_database() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, Task, TaskKind, TaskState};

    let mut snapshot = fixtures::snapshot("2.7");
    snapshot
        .tasks
        .retain(|task| !matches!(task.kind, TaskKind::Import { .. }));
    snapshot.tasks.push(Task {
        id: 9,
        kind: TaskKind::Backup {
            instance: "mysql-8.4".to_owned(),
            database: "shop".to_owned(),
        },
        step: "Dumping".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state: TaskState::Running,
    });
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("2.7", &mut app.state);
    if let Some(form) = app.state.dialogs.import_database.as_mut() {
        form.following = None;
    }
    let size = fixtures::screen_size("2.7");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label_contains("shop is being backed up.");
    click_import(&mut harness);
    let sent = receiver
        .try_iter()
        .any(|command| matches!(command, Command::ImportDatabase { .. }));
    assert!(!sent, "Import was sent during the backup");
}

/// Cancel in New project (1.4) keeps a greyed Cancelling… until the core reports the
/// creation cancelled, and a create of the same name after it is followed, not mistaken for
/// the cancelled one.
#[test]
fn cancel_in_new_project_waits_for_the_core() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, Task, TaskKind, TaskState};

    let name = "joomla-demo-2";
    let creation = |id: u64, state: TaskState| Task {
        id,
        kind: TaskKind::CreateProject {
            name: name.to_owned(),
        },
        step: "Downloading Joomla".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state,
    };
    let base = fixtures::snapshot("1.4");
    let with_tasks = |tasks: Vec<Task>| {
        let mut snapshot = base.clone();
        snapshot.tasks.extend(tasks);
        Arc::new(snapshot)
    };
    let shared = Arc::new(RwLock::new(with_tasks(vec![creation(
        900,
        TaskState::Running,
    )])));
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.4", &mut app.state);
    if let Some(form) = app.state.dialogs.new_project.as_mut() {
        form.creating = Some(name.to_owned());
        form.creating_after = 899;
    }
    let size = fixtures::screen_size("1.4");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    let set = |tasks: Vec<Task>| {
        *shared.write().unwrap() = with_tasks(tasks);
    };
    harness.run_steps(2);
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(900)));
    assert!(cancelled, "Cancel did not send CancelTask(900)");

    // The core still works on it: the button stays greyed.
    harness.run_steps(4);
    harness.get_by_label("Cancelling…");
    assert!(harness.query_by_label("Cancel").is_none());

    // The core reports the end: the form can be used again.
    set(vec![creation(900, TaskState::Cancelled)]);
    harness.run_steps(2);
    assert!(harness.query_by_label("Cancelling…").is_none());
    harness.get_by_label("Cancelled.");

    // Create again: until the core takes the command, the old cancelled task is not read
    // as the new create.
    harness.get_by_label("Create project").click();
    harness.run_steps(2);
    let sent = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CreateProject(_)));
    assert!(sent, "Create project did not send CreateProject");
    harness.get_by_label("Creating…");
    assert!(harness.query_by_label("Cancelled.").is_none());

    // The new create runs and can be cancelled in turn.
    set(vec![
        creation(900, TaskState::Cancelled),
        creation(901, TaskState::Running),
    ]);
    harness.run_steps(2);
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(901)));
    assert!(cancelled, "Cancel did not send CancelTask(901)");
    harness.get_by_label("Cancelling…");
}

/// New project (1.4) whose task left the snapshot before the dialog read how it ended (8 s
/// after the end, with the window not drawn): with no project saved, the create counts as
/// ended, so Create works again and Cancel closes the dialog.
#[test]
fn new_project_is_usable_again_when_its_task_left_the_snapshot() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, Task, TaskKind, TaskState};

    let name = "joomla-demo-2";
    let base = fixtures::snapshot("1.4");
    let mut running = base.clone();
    running.tasks.push(Task {
        id: 900,
        kind: TaskKind::CreateProject {
            name: name.to_owned(),
        },
        step: "Downloading Joomla".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state: TaskState::Running,
    });
    let shared = Arc::new(RwLock::new(Arc::new(running)));
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.4", &mut app.state);
    if let Some(form) = app.state.dialogs.new_project.as_mut() {
        form.creating = Some(name.to_owned());
        form.creating_after = 899;
    }
    let size = fixtures::screen_size("1.4");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label_contains("Downloading Joomla");

    // The task is gone and no project was saved.
    *shared.write().unwrap() = Arc::new(base);
    harness.run_steps(2);
    assert!(harness.query_by_label("Creating…").is_none());
    harness.get_by_label("Create project").click();
    harness.run_steps(2);
    let sent = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CreateProject(_)));
    assert!(sent, "Create project did not send CreateProject");

    // Until the core takes the new command, the create is not read as ended.
    harness.run_steps(2);
    harness.get_by_label("Creating…");
}

/// Import into a database (2.7) whose import task left the snapshot is no longer followed:
/// Import works again instead of staying disabled.
#[test]
fn import_is_usable_again_when_its_task_left_the_snapshot() {
    use pendevo_core::api::{Command, TaskKind};

    let running = fixtures::snapshot("2.7");
    let mut gone = running.clone();
    gone.tasks
        .retain(|task| !matches!(task.kind, TaskKind::Import { .. }));
    let shared = Arc::new(RwLock::new(Arc::new(running)));
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("2.7", &mut app.state);
    let size = fixtures::screen_size("2.7");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    *shared.write().unwrap() = Arc::new(gone);
    harness.run_steps(2);
    click_import(&mut harness);
    let sent = receiver
        .try_iter()
        .any(|command| matches!(command, Command::ImportDatabase { .. }));
    assert!(sent, "Import did not send ImportDatabase");
}

#[test]
fn screen_0_1c_install_proxy_quit() {
    check("0.1c");
}

#[test]
fn screen_1_1_projects() {
    check("1.1");
}

#[test]
fn screen_1_1b_projects_starting() {
    check("1.1b");
}

#[test]
fn screen_1_1c_projects_filtered() {
    check("1.1c");
}

#[test]
fn screen_1_1d_projects_filter_popup() {
    check("1.1d");
}

#[test]
fn screen_1_1e_projects_many_filters() {
    check("1.1e");
}

#[test]
fn screen_1_1f_projects_maximised() {
    check("1.1f");
}

/// Not a design screen: the user guide's front-page picture, most projects running.
#[test]
fn screen_1_1fh_projects_hero() {
    check("1.1fh");
}

#[test]
fn screen_1_1g_projects_blank_states() {
    check("1.1g");
}

#[test]
fn screen_1_1h_projects_first_run() {
    check("1.1h");
}

#[test]
fn screen_1_1i_projects_shared() {
    check("1.1i");
}

#[test]
fn screen_1_1r_projects_share_qr() {
    check("1.1r");
}

#[test]
fn screen_1_1s_projects_share_not_reachable() {
    check("1.1s");
}

/// The bar of a share whose link did not reach the project: Check again and New link send
/// their commands, and Copy link still opens the QR code popup (36.14).
#[test]
fn check_again_and_new_link_send_their_commands() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("1.1s", fixtures::snapshot("1.1s"));
    harness.run_steps(2);
    harness.get_by_label("Check again").click();
    harness.run_steps(2);
    harness.get_by_label("New link").click();
    harness.run_steps(2);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::CheckShare(id) if id.as_str() == "shop-api")),
        "{commands:?}"
    );
    assert!(
        commands.iter().any(
            |command| matches!(command, Command::NewShareLink(id) if id.as_str() == "shop-api")
        ),
        "{commands:?}"
    );
    harness.get_by_label("Copy link").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Link copied").is_some());
}

/// A share on the user's own domain has no New link (its hostname stays), and while Check
/// again runs its button says Checking… and does nothing.
#[test]
fn a_named_share_has_no_new_link_and_check_again_waits() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, ShareRequest, ShareState};

    let mut snapshot = fixtures::snapshot("1.1s");
    for project in &mut snapshot.projects {
        if let Some(share) = &mut project.share {
            share.request = ShareRequest::Named {
                hostname: "shop-api.example.com".to_owned(),
            };
            if let ShareState::NotReachable { checking, .. } = &mut share.state {
                *checking = true;
            }
        }
    }
    let (mut harness, receiver) = harness_with_commands("1.1s", snapshot);
    harness.run_steps(2);
    assert!(harness.query_by_label("New link").is_none());
    harness.get_by_label("Checking…").click();
    harness.run_steps(2);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::CheckShare(_))),
        "{commands:?}"
    );
}

/// Copy link in the blue bar of a shared project copies the address and opens the popup with
/// its QR code; Esc closes it.
#[test]
fn copy_link_opens_the_qr_code_popup_and_esc_closes_it() {
    use egui_kittest::kittest::Queryable;

    let (mut harness, _receiver) = harness_with_commands("1.1i", fixtures::snapshot("1.1i"));
    harness.run_steps(2);
    assert!(harness.query_by_label("Link copied").is_none());
    harness.get_by_label("Copy link").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Link copied").is_some());
    assert_eq!(
        harness
            .state()
            .state
            .projects
            .share_qr
            .as_ref()
            .map(|open| open.url.as_str()),
        Some("https://shop-api.example.com")
    );
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert!(harness.query_by_label("Link copied").is_none());
    assert!(harness.state().state.projects.share_qr.is_none());
}

/// The QR code popup closes when the share ends, and does not come back when the project is
/// shared again (a quick link then has another address).
#[test]
fn the_qr_code_popup_closes_when_the_share_ends() {
    use egui_kittest::kittest::Queryable;

    let snapshot = Arc::new(fixtures::snapshot("1.1r"));
    let shared = Arc::new(RwLock::new(Arc::clone(&snapshot)));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.1r", &mut app.state);
    let size = fixtures::screen_size("1.1r");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    assert!(harness.query_by_label("Link copied").is_some());

    let mut ended = (*snapshot).clone();
    for project in &mut ended.projects {
        project.share = None;
    }
    *shared.write().unwrap() = Arc::new(ended);
    harness.run_steps(3);
    assert!(harness.query_by_label("Link copied").is_none());
    assert!(harness.state().state.projects.share_qr.is_none());

    *shared.write().unwrap() = snapshot;
    harness.run_steps(3);
    assert!(harness.query_by_label("Link copied").is_none());
}

#[test]
fn screen_1_1j_projects_loading() {
    check("1.1j");
}

#[test]
fn screen_1_1k_projects_loading_bin() {
    check("1.1k");
}

#[test]
fn screen_1_1l_projects_missing_build() {
    check("1.1l");
}

/// Clicks the sidebar's Settings item.
///
/// * `harness` - the harness.
fn click_settings_in_the_sidebar(harness: &mut Harness<'static, PenDevoApp>) {
    let position = egui::pos2(80.0, 290.0);
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(position));
    harness.run_steps(1);
    for pressed in [true, false] {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(1);
    }
}

#[test]
fn while_loading_the_sidebar_and_shortcuts_do_nothing() {
    let mut loaded = harness("1.1");
    loaded.run_steps(2);
    click_settings_in_the_sidebar(&mut loaded);
    assert_eq!(loaded.state().state.page, crate::app::Page::Settings);

    let mut harness = harness("1.1k");
    harness.run_steps(2);
    click_settings_in_the_sidebar(&mut harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
    harness.run_steps(2);
    assert_eq!(harness.state().state.page, crate::app::Page::Projects);
    assert_eq!(harness.state().state.dialog, None);
}

#[test]
fn screen_1_1o_projects_http_wait() {
    check("1.1o");
}

#[test]
fn screen_1_3k_project_changed_outside() {
    check("1.3k");
}

#[test]
fn screen_1_3l_project_http_wait() {
    check("1.3l");
}

#[test]
fn screen_1_3m_project_no_http_answer() {
    check("1.3m");
}

#[test]
fn screen_1_1v_projects_start_opens_page() {
    check("1.1v");
}

#[test]
fn screen_1_1w_projects_domain_link() {
    check("1.1w");
}

#[test]
fn screen_1_1x_projects_starting_open() {
    check("1.1x");
}

#[test]
fn screen_1_1y_projects_restart_opens() {
    check("1.1y");
}

#[test]
fn screen_1_3u_project_restart_opens() {
    check("1.3u");
}

#[test]
fn screen_1_3r_project_start_opens_page() {
    check("1.3r");
}

#[test]
fn screen_1_3s_project_domain_link() {
    check("1.3s");
}

#[test]
fn screen_1_3t_project_long_name() {
    check("1.3t");
}

#[test]
fn screen_2_8d_instance_config_changed_outside() {
    check("2.8d");
}

#[test]
fn screen_4_1e_settings_changed_outside() {
    check("4.1e");
}

#[test]
fn screen_1_2_project_menu() {
    check("1.2");
}

#[test]
fn screen_1_2b_project_menu_upward() {
    check("1.2b");
}

#[test]
fn screen_1_3_project_php() {
    check("1.3");
}

#[test]
fn screen_1_3b_project_runtime() {
    check("1.3b");
}

#[test]
fn screen_1_3c_project_runtime_node() {
    check("1.3c");
}

#[test]
fn screen_1_3d_project_logs() {
    check("1.3d");
}

#[test]
fn screen_1_3e_project_logs_all() {
    check("1.3e");
}

#[test]
fn screen_1_3er_project_logs_high_rate() {
    check("1.3er");
}

#[test]
fn screen_1_3n_project_shared() {
    check("1.3n");
}

#[test]
fn screen_1_1t_projects_needs_a_look() {
    check("1.1t");
}

/// Projects found in a parked folder show the New tag; the tooltip of api-2 says why it got
/// a number (1.1u).
#[test]
fn screen_1_1u_projects_parked_new() {
    check("1.1u");
}

#[test]
fn screen_1_3o_project_needs_a_look() {
    check("1.3o");
}

#[test]
fn screen_1_3p_project_needs_a_look_dialog() {
    check("1.3p");
}

#[test]
fn screen_1_3pb_project_needs_a_look_dialog_note() {
    check("1.3pb");
}

#[test]
fn screen_1_3q_project_proxy_url_rewriting() {
    check("1.3q");
}

#[test]
fn screen_1_3qb_project_proxy_url_rewriting_changed() {
    check("1.3qb");
}

#[test]
fn screen_1_3qc_project_proxy_apache() {
    check("1.3qc");
}

/// A project with only notes gets the grey "Good to know" band (design updates BA.6).
#[test]
fn screen_1_3_good_to_know() {
    check("1.3-good-to-know");
}

/// The dialog of a project with only notes is titled "<project> · Good to know" (design
/// updates BA.4 and BA.6).
#[test]
fn screen_1_3_good_to_know_dialog() {
    check("1.3-good-to-know-dialog");
}

/// Builds a harness for a screen without a snapshot comparison, for clicking.
///
/// * `screen` - the screen number.
fn clicking_harness(screen: &str) -> Harness<'static, PenDevoApp> {
    let snapshot = Arc::new(fixtures::snapshot(screen));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(snapshot)));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up(screen, &mut app.state);
    app.state.projects.preview_problem_tip = None;
    let size = fixtures::screen_size(screen);
    Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app)
}

/// Move to Recycle Bin (1.6b) keeps the dialog open while the folder moves; when the Recycle
/// Bin refuses, the dialog turns in place into Delete permanently with the typed name (1.6c).
#[test]
fn a_refused_move_turns_the_delete_dialog_into_delete_permanently() {
    use crate::app::Dialog;
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, DeleteOutcome, DeleteResult};
    use pendevo_core::project::ProjectId;

    let shared = Arc::new(RwLock::new(Arc::new(fixtures::snapshot("1.6b"))));
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::clone(&shared));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.6b", &mut app.state);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 640.0))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Move to Recycle Bin").click();
    harness.run_steps(2);
    let done = receiver
        .try_iter()
        .find_map(|command| match command {
            Command::DeleteProject {
                permanent: false,
                done,
                ..
            } => done,
            _ => None,
        })
        .expect("Move to Recycle Bin sends a Delete that reports back");
    let invoice = ProjectId::new("invoice-app").unwrap();
    assert_eq!(
        harness.state().state.dialog,
        Some(Dialog::DeleteProject(invoice.clone())),
        "the dialog stays open while the folder moves"
    );

    // The core reports the refusal and the project's view says why.
    let reason = "the Recycle Bin cannot take it".to_owned();
    if let Ok(mut slot) = shared.write() {
        *slot = Arc::new(fixtures::snapshot("1.6c"));
    }
    done.send(DeleteOutcome {
        project: "invoice-app".to_owned(),
        folder: std::path::PathBuf::from(r"D:\PenDevo\www\invoice-app"),
        result: DeleteResult::RecycleBinRefused(reason),
        linked: Vec::new(),
        message: String::new(),
    })
    .unwrap();
    harness.run_steps(3);
    assert_eq!(
        harness.state().state.dialog,
        Some(Dialog::DeleteProject(invoice))
    );
    harness.get_by_label("Delete permanently");
    harness.get_by_label("Project name to confirm");
}

/// Remove from PenDevo (1.6d) sends the Delete and closes at once: no folder moves.
#[test]
fn remove_from_pendevo_closes_the_dialog_at_once() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let snapshot = fixtures::snapshot("1.6d");
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.6d", &mut app.state);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 640.0))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Remove from PenDevo").click();
    harness.run_steps(2);
    let sent = receiver.try_iter().any(|command| {
        matches!(
            command,
            Command::DeleteProject {
                permanent: false,
                done: None,
                ..
            }
        )
    });
    assert!(sent, "Remove from PenDevo sends the Delete");
    assert_eq!(harness.state().state.dialog, None);
}

/// Clicking the needs-a-look mark of a row opens the project page with the dialog open
/// (1.1t).
#[test]
fn the_needs_a_look_mark_opens_the_page_with_the_dialog() {
    use crate::app::{Dialog, Page};
    use egui_kittest::kittest::Queryable;
    use pendevo_core::project::ProjectId;

    let mut harness = clicking_harness("1.1t");
    harness.run_steps(2);
    harness.get_by_label("crm-laravel needs a look").click();
    harness.run_steps(2);
    let crm = ProjectId::new("crm-laravel").unwrap();
    let state = &harness.state().state;
    assert!(matches!(&state.page, Page::Project(id, _) if *id == crm));
    assert_eq!(state.dialog, Some(Dialog::ProjectProblems(crm)));
}

/// Details on the band opens the dialog, and Close closes it (1.3o, 1.3p).
#[test]
fn details_opens_the_needs_a_look_dialog_and_close_closes_it() {
    use crate::app::Dialog;
    use egui_kittest::kittest::Queryable;
    use pendevo_core::project::ProjectId;

    let mut harness = clicking_harness("1.3o");
    harness.run_steps(2);
    assert_eq!(harness.state().state.dialog, None);
    harness.get_by_label("Details").click();
    harness.run_steps(2);
    let crm = ProjectId::new("crm-laravel").unwrap();
    assert_eq!(
        harness.state().state.dialog,
        Some(Dialog::ProjectProblems(crm))
    );
    // The ✕ in the title bar is named Close too; the footer's Close comes last.
    harness
        .query_all_by_label("Close")
        .last()
        .expect("the footer's Close")
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().state.dialog, None);
}

/// The header of a project started from a terminal has the terminal icon left of Stop…, and
/// the icon opens the terminal (roadmap 36.18).
#[test]
fn the_header_of_a_project_in_a_terminal_has_the_terminal_icon() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, ProjectStatus, TerminalProcess};
    use pendevo_core::ports::Port;

    let mut snapshot = fixtures::snapshot("1.3d");
    for project in &mut snapshot.projects {
        if project.name() == "shop-next" {
            project.status = ProjectStatus::InTerminal;
            project.terminal_process = Some(TerminalProcess {
                image: "node.exe".to_owned(),
                pid: 18240,
                port: Port(3001),
            });
        }
    }
    let (mut harness, receiver) = harness_with_commands("1.3d", snapshot);
    harness.run_steps(4);
    harness.snapshot("1.3-in-terminal");
    harness.get_by_label("Open terminal for shop-next").click();
    harness.run_steps(2);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands.iter().any(
            |command| matches!(command, Command::OpenTerminal(id) if id.as_str() == "shop-next")
        ),
        "{commands:?}"
    );
}

/// The project page header has the terminal icon in every status, right after the status's
/// buttons; on a stopped project it opens the terminal (roadmap 36.19).
#[test]
fn the_header_has_the_terminal_icon_in_every_status() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, ProjectStatus};

    let statuses = [
        (ProjectStatus::Stopped, "1.3-stopped"),
        (ProjectStatus::Crashed, "1.3-crashed"),
        (ProjectStatus::Starting, "1.3-starting"),
        (ProjectStatus::NotSetUp, "1.3-not-set-up"),
    ];
    let mut results = egui_kittest::SnapshotResults::default();
    for (status, name) in statuses {
        let mut snapshot = fixtures::snapshot("1.3d");
        for project in &mut snapshot.projects {
            if project.name() == "shop-next" {
                project.status = status;
            }
        }
        let (mut harness, receiver) = harness_with_commands("1.3d", snapshot);
        harness.run_steps(4);
        harness.snapshot(name);
        results.extend_harness(&mut harness);
        if status == ProjectStatus::Stopped {
            harness.get_by_label("Open terminal for shop-next").click();
            harness.run_steps(2);
            let commands: Vec<Command> = receiver.try_iter().collect();
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    Command::OpenTerminal(id) if id.as_str() == "shop-next"
                )),
                "{commands:?}"
            );
        }
    }
    results.unwrap();
}

/// A stopped row's terminal icon opens the terminal, and a project with a missing build has
/// no terminal icon in its row or its page header (roadmap 36.19).
#[test]
fn the_terminal_icon_of_a_stopped_row_and_none_with_a_missing_build() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("1.1", fixtures::snapshot("1.1"));
    harness.run_steps(2);
    harness.get_by_label("Open terminal for blog-wp").click();
    harness.run_steps(2);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands.iter().any(
            |command| matches!(command, Command::OpenTerminal(id) if id.as_str() == "blog-wp")
        ),
        "{commands:?}"
    );

    let (mut harness, _receiver) = harness_with_commands("1.1l", fixtures::snapshot("1.1l"));
    harness.run_steps(2);
    assert!(
        harness
            .query_by_label("Open terminal for legacy-site")
            .is_none()
    );
    assert!(
        harness
            .query_by_label("Open terminal for blog-wp")
            .is_none()
    );
    assert!(
        harness
            .query_by_label("Open terminal for crm-laravel")
            .is_some()
    );

    let (mut harness, _receiver) = harness_with_commands("1.3i", fixtures::snapshot("1.3i"));
    harness.run_steps(4);
    assert!(
        harness
            .query_by_label("Open terminal for legacy-site")
            .is_none()
    );
}

/// While a project is shared, its share button in the project page header and in its row
/// does nothing: no Stop sharing and no Share project dialog (roadmap 36.18).
#[test]
fn the_share_button_of_a_shared_project_does_nothing() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    for screen in ["1.3n", "1.1i"] {
        let (mut harness, receiver) = harness_with_commands(screen, fixtures::snapshot(screen));
        harness.run_steps(2);
        harness.get_by_label("Share shop-api").click();
        harness.run_steps(2);
        let commands: Vec<Command> = receiver.try_iter().collect();
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, Command::StopShare(_))),
            "{screen}: {commands:?}"
        );
        assert_eq!(harness.state().state.dialog, None, "{screen}");
        // Stop sharing in the blue bar still stops it.
        harness.get_by_label("Stop sharing").click();
        harness.run_steps(2);
        let commands: Vec<Command> = receiver.try_iter().collect();
        assert!(
            commands.iter().any(
                |command| matches!(command, Command::StopShare(id) if id.as_str() == "shop-api")
            ),
            "{screen}: {commands:?}"
        );
    }
}

#[test]
fn screen_1_3f_project_behaviour() {
    check("1.3f");
}

/// Live reload of a WordPress project, watching and connected (design updates BX 4).
#[test]
fn screen_1_3v_project_live_reload() {
    check("1.3v");
}

/// Live reload just switched on (unsaved) with the page cache hint (design updates BX 4, 6).
#[test]
fn screen_1_3vb_project_live_reload_on() {
    check("1.3vb");
}

#[test]
fn screen_1_3g_project_logs_terminal() {
    check("1.3g");
}

#[test]
fn screen_1_3i_project_runtime_missing_build() {
    check("1.3i");
}

#[test]
fn screen_1_4_new_project() {
    check("1.4");
}

#[test]
fn screen_1_4b_new_project_blank() {
    check("1.4b");
}

#[test]
fn screen_1_4c_new_project_start_with() {
    check("1.4c");
}

#[test]
fn screen_1_4d_new_project_start_with_open() {
    check("1.4d");
}

#[test]
fn screen_1_4e_new_project_start_with_empty() {
    check("1.4e");
}

#[test]
fn screen_1_4f_new_project_laravel() {
    check("1.4f");
}

#[test]
fn screen_1_4g_new_project_blank_php() {
    check("1.4g");
}

#[test]
fn screen_1_4wp_new_project_wordpress() {
    check("1.4wp");
}

#[test]
fn screen_1_4nx_new_project_nextjs() {
    check("1.4nx");
}

#[test]
fn screen_1_4nu_new_project_nuxt() {
    check("1.4nu");
}

#[test]
fn screen_1_4vi_new_project_vite() {
    check("1.4vi");
}

#[test]
fn screen_1_4ex_new_project_existing_folder() {
    check("1.4ex");
}

#[test]
fn screen_2_1n_databases_no_instances() {
    check("2.1n");
}

#[test]
fn screen_2_1du_delete_user() {
    check("2.1du");
}

#[test]
fn screen_2_6r_root_password() {
    check("2.6r");
}

#[test]
fn screen_tray_menu() {
    check("tray");
}

#[test]
fn screen_1_3j_project_runtime_start_with() {
    check("1.3j");
}

/// 1.3j with a linked Meilisearch instance whose master key is on (design updates AO.10).
#[test]
fn screen_1_3js_project_runtime_start_with_meilisearch() {
    check("1.3js");
}

/// 1.4d with a Meilisearch group in the open list (design updates AO.10).
#[test]
fn screen_1_4ds_new_project_start_with_meilisearch() {
    check("1.4ds");
}

#[test]
fn screen_1_1m_projects_start_with() {
    check("1.1m");
}

#[test]
fn screen_1_1n_projects_terminal_hot() {
    check("1.1n");
}

/// The terminal icon of a running row opens the project's terminal, and Remove public/hot
/// asks the core to delete the stale file (1.1n).
#[test]
fn terminal_icon_and_remove_public_hot_reach_the_core() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;
    use pendevo_core::project::ProjectId;

    let snapshot = fixtures::snapshot("1.1n");
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.1n", &mut app.state);
    app.state.projects.preview_terminal_tip = None;
    let size = fixtures::screen_size("1.1n");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Open terminal for api-bun").click();
    harness.run_steps(2);
    harness.get_by_label("Remove public/hot").click();
    harness.run_steps(2);
    let commands: Vec<Command> = receiver.try_iter().collect();
    let api_bun = ProjectId::new("api-bun").unwrap();
    let shop_api = ProjectId::new("shop-api").unwrap();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::OpenTerminal(id) if *id == api_bun)),
        "the terminal icon did not send OpenTerminal"
    );
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::RemoveViteHot(id) if *id == shop_api)),
        "Remove public/hot did not send RemoveViteHot"
    );
}

#[test]
fn screen_2_9_remove_instance() {
    check("2.9");
}

/// Drop database makes no backup (roadmap 42.6a): the button is Drop, and it drops only once
/// the database's name is typed.
#[test]
fn screen_2_1dd_drop_database() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    check("2.1dd");
    let drops = |receiver: &std::sync::mpsc::Receiver<Command>| {
        receiver
            .try_iter()
            .filter(|command| matches!(command, Command::DropDatabase { .. }))
            .count()
    };
    let (mut harness, receiver) = harness_with_commands("2.1dd", fixtures::snapshot("2.1dd"));
    harness.run_steps(2);
    assert!(harness.query_by_label("Back up and drop").is_none());
    harness.get_by_label("Drop").click();
    harness.run_steps(2);
    assert_eq!(drops(&receiver), 0, "dropped without the typed name");
    harness.state_mut().state.dialogs.delete_typed = "shop".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Drop").click();
    harness.run_steps(2);
    assert_eq!(drops(&receiver), 1);
}

/// Remove instance removes only once the instance's name is typed, as Drop database asks
/// (roadmap 42.6); Cancel forgets what was typed.
#[test]
fn remove_instance_needs_the_typed_name() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let removes = |receiver: &std::sync::mpsc::Receiver<Command>| {
        receiver
            .try_iter()
            .filter(|command| matches!(command, Command::RemoveInstance { .. }))
            .count()
    };
    let (mut harness, receiver) = harness_with_commands("2.9", fixtures::snapshot("2.9"));
    harness.run_steps(2);
    harness.get_by_label("Stop and delete").click();
    harness.run_steps(2);
    assert_eq!(removes(&receiver), 0, "removed without the typed name");
    harness.state_mut().state.dialogs.delete_typed = "mysql-8.4".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Stop and delete").click();
    harness.run_steps(2);
    assert_eq!(removes(&receiver), 1);
    assert!(harness.state().state.dialogs.delete_typed.is_empty());
    assert_eq!(harness.state().state.dialog, None);
}

/// Disconnect in Settings › Sharing asks first (roadmap 42.6): Cancel sends nothing,
/// Disconnect in the dialog sends it.
#[test]
fn disconnect_cloudflare_asks_first() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let disconnects = |receiver: &std::sync::mpsc::Receiver<Command>| {
        receiver
            .try_iter()
            .filter(|command| matches!(command, Command::DisconnectCloudflare))
            .count()
    };
    let (mut harness, receiver) = harness_with_commands("sharing", fixtures::snapshot("sharing"));
    harness.run_steps(2);
    harness.get_by_label("Disconnect").click();
    harness.run_steps(2);
    assert_eq!(disconnects(&receiver), 0, "Disconnect did not ask first");
    assert_eq!(
        harness.state().state.dialog,
        Some(crate::app::Dialog::DisconnectCloudflare)
    );
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    assert_eq!(harness.state().state.dialog, None);
    assert_eq!(disconnects(&receiver), 0);

    let (mut harness, receiver) = harness_with_commands("4.4", fixtures::snapshot("4.4"));
    harness.run_steps(2);
    // The dialog's button is the last "Disconnect": the page's own is under the dim.
    let buttons: Vec<_> = harness.get_all_by_label("Disconnect").collect();
    buttons.last().unwrap().click();
    harness.run_steps(2);
    assert_eq!(disconnects(&receiver), 1);
    assert_eq!(harness.state().state.dialog, None);
}

#[test]
fn screen_4_4_disconnect_cloudflare_confirm() {
    check("4.4");
}

#[test]
fn screen_1_5_on_start_commands() {
    check("1.5");
}

#[test]
fn screen_1_6b_delete_project_parked() {
    check("1.6b");
}

#[test]
fn screen_1_6c_delete_project_permanent() {
    check("1.6c");
}

#[test]
fn screen_1_6d_remove_project() {
    check("1.6d");
}

#[test]
fn screen_4_1l_settings_parked_folders() {
    check("4.1l");
}

#[test]
fn screen_4_1w_settings_folder_warnings() {
    check("4.1w");
}

#[test]
fn screen_1_7_duplicate_project() {
    check("1.7");
}

#[test]
fn screen_1_8_share_project() {
    check("1.8");
}

#[test]
fn screen_1_8b_share_project_quick() {
    check("1.8b");
}

#[test]
fn screen_1_3h_project_php_extensions() {
    check("1.3h");
}

#[test]
fn screen_2_1_databases() {
    check("2.1");
}

#[test]
fn screen_2_1x_databases_adminer_downloading() {
    check("2.1x");
}

#[test]
fn screen_2_2_add_instance() {
    check("2.2");
}

#[test]
fn screen_2_3_create_database() {
    check("2.3");
}

#[test]
fn screen_2_4_create_user() {
    check("2.4");
}

#[test]
fn screen_2_4p_create_user_postgresql() {
    check("2.4p");
}

#[test]
fn screen_2_4pa_create_user_postgresql_all() {
    check("2.4pa");
}

#[test]
fn screen_2_5_edit_access() {
    check("2.5");
}

#[test]
fn screen_2_5p_edit_access_postgresql() {
    check("2.5p");
}

#[test]
fn screen_2_6_reset_password() {
    check("2.6");
}

#[test]
fn screen_2_7_import_database() {
    check("2.7");
}

#[test]
fn screen_2_8_instance_config() {
    check("2.8");
}

#[test]
fn screen_2_8b_instance_config_redis() {
    check("2.8b");
}

#[test]
fn screen_2_1p_databases_postgresql() {
    check("2.1p");
}

#[test]
fn screen_2_1m_databases_mongodb() {
    check("2.1m");
}

#[test]
fn screen_2_1mb_databases_mongodb_auth() {
    check("2.1mb");
}

#[test]
fn screen_2_2m_add_instance_mongodb() {
    check("2.2m");
}

#[test]
fn screen_2_8m_instance_config_mongodb() {
    check("2.8m");
}

#[test]
fn screen_2_1s_databases_meilisearch() {
    check("2.1s");
}

#[test]
fn screen_2_1sb_databases_meilisearch_key() {
    check("2.1sb");
}

/// The open Start with list stays within 280 px and 8 px under the dialog's title bar
/// (design updates AP.6).
#[test]
fn the_start_with_list_keeps_to_its_height_limit() {
    use egui_kittest::kittest::Queryable;

    let (mut harness, _receiver) = harness_with_commands("1.4ds", fixtures::snapshot("1.4ds"));
    harness.run_steps(4);
    // The list's border and padding are above its first group title (25 px) and line.
    let first = harness.get_by_label("mysql-8.4").rect();
    let top = first.top() - 25.0 - 4.0 - 1.0;
    // The list opens above the field, so its Databases link is the highest one.
    let bottom = harness
        .query_all_by_label("Databases")
        .map(|link| link.rect().bottom())
        .fold(f32::INFINITY, f32::min);
    // The title bar ends 18 px under the ✕ button, at the divider.
    let title_bar = harness.get_by_label("Close").rect().bottom() + 18.0;
    assert!(bottom - top <= 280.5, "{top} to {bottom}");
    assert!(top >= title_bar + 7.5, "{top} under {title_bar}");
}

#[test]
fn screen_2_1g_databases_many() {
    check("2.1g");
}

#[test]
fn screen_2_1gf_databases_filtered() {
    check("2.1gf");
}

/// A long start: the tag shows the time spent and the line under the title the server's last
/// log line; Stop works (design updates AZ).
#[test]
fn screen_2_1t_databases_slow_start() {
    check("2.1t");
}

/// The connection strip under the header of a MySQL instance (design updates BD, BZ.3).
#[test]
fn screen_2_1c_databases_connection_strip() {
    check("2.1c");
}

/// Twelve databases scrolled down: the strip stays in view, with Adminer downloading on its
/// second line and Install HeidiSQL (design updates BD).
#[test]
fn screen_2_1cb_databases_connection_strip_scrolled() {
    check("2.1cb");
}

/// The strip of MongoDB without Compass: Get Compass with its tooltip (design updates BD).
#[test]
fn screen_2_1cm_databases_connection_strip_mongodb() {
    check("2.1cm");
}

/// The strip of Redis with a password: Copy Address and Copy password (design updates BD,
/// BZ.3).
#[test]
fn screen_2_1cr_databases_connection_strip_redis() {
    check("2.1cr");
}

/// The strip of Meilisearch with the master key on: Copy key and the Copy .env tooltip
/// (design updates BD).
#[test]
fn screen_2_1cs_databases_connection_strip_meilisearch() {
    check("2.1cs");
}

/// The strip of Meilisearch with the master key off: the Master key off chip and its tooltip
/// (design updates BD).
#[test]
fn screen_2_1ct_databases_connection_strip_meilisearch_nokey() {
    check("2.1ct");
}

/// The strip of Meilisearch with the master key on: the Copy key menu open with Master key
/// and Search key, and the one-time key-on toast with Copy .env (design updates BG).
#[test]
fn screen_2_1cu_databases_meilisearch_search_key() {
    check("2.1cu");
}

/// The list by instance name with the version under it, and the strip with only the address
/// (design updates BZ).
#[test]
fn screen_2_1i_databases_instance_names() {
    check("2.1i");
}

/// Ten instances by name, a long one cut, with its tooltip (design updates BZ).
#[test]
fn screen_2_1ig_databases_instance_names_many() {
    check("2.1ig");
}

/// The Copy menu of a database row open (design updates BZ.4).
#[test]
fn screen_2_1id_databases_row_copy_menu() {
    check("2.1id");
}

/// The strip of Redis with a password: Copy Address and Copy password (design updates BZ.3).
#[test]
fn screen_2_1ir_databases_instance_names_redis() {
    check("2.1ir");
}

/// The row menu of the lowest database opens above its button, inside the window; opening
/// another row's menu closes it, and choosing an item closes the menu (design updates BZ.4).
#[test]
fn the_row_copy_menu_opens_upward_without_room_below_and_only_one_is_open() {
    use egui_kittest::kittest::Queryable;

    let (mut harness, _receiver) = harness_with_commands("2.1cb", fixtures::snapshot("2.1cb"));
    harness.run_steps(4);
    harness.get_by_label("Copy wp_multisite").click();
    harness.run_steps(4);
    let button = harness.get_by_label("Copy wp_multisite").rect();
    let lowest_item = harness.get_by_label("User").rect();
    assert!(
        lowest_item.bottom() <= button.top(),
        "{lowest_item:?} {button:?}"
    );

    harness.get_by_label("Copy magento").click();
    harness.run_steps(4);
    assert_eq!(harness.query_all_by_label("Database name").count(), 1);
    let button = harness.get_by_label("Copy magento").rect();
    let first_item = harness.get_by_label(".env lines").rect();
    assert!(
        first_item.top() >= button.bottom(),
        "{first_item:?} {button:?}"
    );

    harness.get_by_label("Database name").click();
    harness.run_steps(4);
    assert!(harness.query_by_label("Database name").is_none());
}

/// A running MariaDB instance's name shows whole beside its buttons at 1100 points; only a
/// name that does not fit is cut, and it ends before the buttons.
#[test]
fn the_page_title_is_cut_only_when_the_instance_name_does_not_fit() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{InstanceStatus, ProcessState};

    for (name, fits) in [("mariadb-11.8", true), ("old-customer-website-copy", false)] {
        let mut snapshot = fixtures::snapshot("2.1g");
        for view in &mut snapshot.instances {
            if view.instance.name == "mariadb-11.8" {
                view.instance.name = name.to_owned();
                view.state = ProcessState::Running;
                view.status = InstanceStatus::Running;
            }
        }
        let (mut harness, _receiver) = harness_with_commands("2.1g", snapshot);
        harness.state_mut().state.databases.selected = Some(name.to_owned());
        harness.run_steps(4);
        let natural = harness.ctx.fonts_mut(|fonts| {
            let font = crate::ui::theme::theme().bold(20.0);
            let text = name.to_owned();
            fonts
                .layout_no_wrap(text, font, egui::Color32::BLACK)
                .size()
                .x
        });
        // The list's line has the same name, so the title is the one right of the list.
        let title = harness
            .query_all_by_label(name)
            .map(|node| node.rect())
            .find(|rect| rect.left() > 410.0)
            .expect("the page has a title");
        let buttons_left = harness.get_by_label("Root password").rect().left();
        assert_eq!(title.width() >= natural - 1.0, fits, "{name}: {title:?}");
        assert!(title.right() < buttons_left, "{name}: {title:?}");
    }
}

/// A menu left open is closed after leaving the page and after selecting another instance,
/// for a database row and for Copy key.
#[test]
fn copy_menus_do_not_come_back_after_leaving_the_page_or_the_instance() {
    use egui_kittest::kittest::Queryable;

    for (screen, menu_item) in [("2.1id", "Database name"), ("2.1cu", "Search key")] {
        let (mut harness, _receiver) = harness_with_commands(screen, fixtures::snapshot(screen));
        harness.run_steps(4);
        harness.get_by_label(menu_item);
        harness
            .state_mut()
            .state
            .navigate(crate::app::Page::Projects);
        harness.run_steps(4);
        harness
            .state_mut()
            .state
            .navigate(crate::app::Page::Databases);
        harness.run_steps(4);
        assert!(harness.query_by_label(menu_item).is_none(), "{screen}");
    }

    for (screen, menu_item, instance, other) in [
        ("2.1id", "Database name", "shop-db", "mysql-8.0"),
        ("2.1cu", "Search key", "meilisearch-1.59", "mysql-8.0"),
    ] {
        let (mut harness, _receiver) = harness_with_commands(screen, fixtures::snapshot(screen));
        harness.run_steps(4);
        harness.get_by_label(menu_item);
        harness.state_mut().state.databases.selected = Some(other.to_owned());
        harness.run_steps(4);
        harness.state_mut().state.databases.selected = Some(instance.to_owned());
        harness.run_steps(4);
        assert!(harness.query_by_label(menu_item).is_none(), "{screen}");
    }
}

/// Dialogs and Used by on Components name an instance by its own name, not by its engine and
/// version (design updates BZ.6): here MySQL 8.4 is called shop-db. Their text is painted
/// without accessibility nodes, so pictures check it.
#[test]
fn an_instance_is_named_by_its_own_name() {
    use pendevo_core::api::Snapshot;
    use pendevo_core::catalog::ComponentKind;

    use crate::app::Dialog;
    use crate::ui::dialogs::service_log::ServiceLog;
    use crate::ui::dialogs::{create_database, reset_password};

    fn renamed(screen: &str) -> Snapshot {
        let mut snapshot = fixtures::snapshot(screen);
        for view in &mut snapshot.instances {
            if view.instance.name == "mysql-8.4" {
                view.instance.name = "shop-db".to_owned();
            }
        }
        for view in &mut snapshot.projects {
            for name in &mut view.project.start_with {
                if name == "mysql-8.4" {
                    *name = "shop-db".to_owned();
                }
            }
        }
        for build in &mut snapshot.components.installed {
            for name in &mut build.used_by_instances {
                if name == "mysql-8.4" {
                    *name = "shop-db".to_owned();
                }
            }
        }
        snapshot
    }

    let name = "shop-db".to_owned();
    let cases = [
        (
            "2.1",
            Some(Dialog::CreateDatabase(name.clone())),
            "create-database",
        ),
        (
            "2.1",
            Some(Dialog::InstanceConfig(name.clone())),
            "instance-config",
        ),
        (
            "2.1",
            Some(Dialog::RootPassword(name.clone())),
            "root-password",
        ),
        (
            "2.1",
            Some(Dialog::ServiceLog(ServiceLog::Instance(name.clone()))),
            "service-log",
        ),
        (
            "2.1",
            Some(Dialog::ImportDatabase(name, None)),
            "import-database",
        ),
        ("1.6b", None, "delete-project"),
        ("quit", None, "quit"),
        ("3.2", None, "components"),
        ("1.1", None, "services-strip"),
    ];
    let mut results = egui_kittest::SnapshotResults::new();
    for (screen, dialog, picture) in cases {
        let size = fixtures::screen_size(screen);
        let core = CoreHandle::new(
            std::sync::mpsc::channel().0,
            Arc::new(RwLock::new(Arc::new(renamed(screen)))),
        );
        let mut app = PenDevoApp::from_core(core);
        fixtures::set_up(screen, &mut app.state);
        if dialog.is_some() {
            app.state.dialog = dialog;
        }
        // These two dialogs otherwise make up a new random password for every picture.
        let mut database_form = create_database::Form::new("shop-db");
        database_form.password = "fixed-password".to_owned();
        app.state.dialogs.create_database = Some(database_form);
        let mut password_form = reset_password::Form::new("shop-db", None);
        password_form.password = "fixed-password".to_owned();
        app.state.dialogs.reset_password = Some(password_form);
        if picture == "components" {
            app.state.components.tab = Some(ComponentKind::Mysql);
        }
        let mut harness = Harness::builder()
            .with_size(egui::vec2(size[0], size[1]))
            .with_pixels_per_point(1.0)
            .wgpu()
            .with_context_setup(set_up_test_context)
            .build_eframe(move |_creation_context| app);
        harness.run_steps(4);
        harness.snapshot(format!("shop-db.{picture}"));
        results.extend(harness.take_snapshot_results());
    }
}

/// An instance name too long for the Instance column of Import into a database is cut to
/// the column and shown in full on hover.
#[test]
fn a_long_instance_name_is_cut_to_the_column_of_import_database() {
    use egui_kittest::kittest::Queryable;

    use crate::app::Dialog;

    let name = "shop-mmmmmmmmmmwwwwwwwwwwmmmmmmmmmmwwwww".to_owned();
    let mut snapshot = fixtures::snapshot("2.1");
    for view in &mut snapshot.instances {
        if view.instance.name == "mysql-8.4" {
            view.instance.name = name.clone();
        }
    }
    let (mut harness, _receiver) = harness_with_commands("2.1", snapshot);
    // Away from Databases, whose page title would be a second label with the name.
    harness
        .state_mut()
        .state
        .navigate(crate::app::Page::Projects);
    harness.state_mut().state.dialog = Some(Dialog::ImportDatabase(name.clone(), None));
    harness.run_steps(4);
    let shown = harness.get_by_label(&name);
    assert!(shown.rect().width() <= 270.0, "{}", shown.rect().width());
    shown.hover();
    harness.run_steps(8);
    assert_eq!(harness.query_all_by_label(&name).count(), 2);
}

/// A click on a group header folds the group and saves the folded groups; a click on an
/// engine chip shows only that engine's group, and a second click goes back to All (design
/// updates AP.2, AP.3).
#[test]
fn groups_fold_and_the_engine_filter_narrows_the_list() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;
    use pendevo_core::databases::instance::Engine;

    let (mut harness, receiver) = harness_with_commands("2.1g", fixtures::snapshot("2.1g"));
    harness.run_steps(2);
    harness.get_by_label("mysql-8.0");
    harness.get_by_label("MYSQL 3").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("mysql-8.0").is_none());
    let saved: Vec<Vec<Engine>> = receiver
        .try_iter()
        .filter_map(|command| match command {
            Command::SaveSettings(settings) => Some(settings.value.databases_folded),
            _ => None,
        })
        .collect();
    assert_eq!(saved, vec![vec![Engine::Mongodb, Engine::Mysql]]);

    harness.get_by_label("Redis 2").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("MYSQL 3").is_none());
    harness.get_by_label("CACHE 2");
    harness.get_by_label("redis-7.4");
    harness.get_by_label("Redis 2").click();
    harness.run_steps(2);
    harness.get_by_label("MYSQL 3");
}

#[test]
fn screen_2_2s_add_instance_meilisearch() {
    check("2.2s");
}

#[test]
fn screen_2_8s_instance_config_meilisearch() {
    check("2.8s");
}

#[test]
fn screen_2_8c_instance_config_postgresql() {
    check("2.8c");
}

#[test]
fn screen_2_1bk_databases_backups() {
    check("2.1bk");
}

#[test]
fn screen_2_1bkf_databases_backups_filtered() {
    check("2.1bkf");
}

#[test]
fn screen_2_7b_import_database_restore() {
    check("2.7b");
}

#[test]
fn screen_2_7bg_import_database_restore_gone() {
    check("2.7bg");
}

#[test]
fn screen_2_7br_import_database_restore_confirm() {
    check("2.7br");
}

/// Import warns about a running project that starts with the instance, as `pendevo db
/// import` does (roadmap 42.7).
#[test]
fn screen_2_7rp_import_database_running_project() {
    check("2.7rp");
}

/// Restore with Drop all tables unticked asks first too (roadmap 42.6): Back up and restore
/// sends it, without dropping the tables.
#[test]
fn a_restore_asks_first_also_without_dropping_the_tables() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("2.7b", fixtures::snapshot("2.7b"));
    harness.run_steps(2);
    harness.get_by_label("Drop all tables first").click();
    harness.run_steps(2);
    harness.get_by_label("Import").click();
    harness.run_steps(4);
    let sent = |receiver: &std::sync::mpsc::Receiver<Command>| -> Vec<Command> {
        receiver
            .try_iter()
            .filter(|command| matches!(command, Command::ImportDatabase { .. }))
            .collect()
    };
    assert!(sent(&receiver).is_empty(), "the restore did not ask first");
    harness.get_by_label("Back up and restore").click();
    harness.run_steps(2);
    let commands = sent(&receiver);
    assert!(
        matches!(
            commands.as_slice(),
            [Command::ImportDatabase {
                drop_tables: false,
                ..
            }]
        ),
        "the restore was not sent once: {commands:?}"
    );
}

#[test]
fn screen_2_7c_import_database_confirm_drop() {
    check("2.7c");
}

#[test]
fn screen_2_7d_import_database_confirm_drop_no_backup() {
    check("2.7d");
}

#[test]
fn screen_2_7e_import_database_import_as() {
    check("2.7e");
}

#[test]
fn screen_2_7f_import_database_no_user() {
    check("2.7f");
}

/// Import runs as the user picked in Import as (2.7e); with no user, Import sends nothing and
/// + Create user opens Create user with the database ticked (2.7f, design updates BE).
#[test]
fn import_runs_as_the_picked_user_or_asks_for_one() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("2.7e", fixtures::snapshot("2.7e"));
    harness.run_steps(2);
    click_import(&mut harness);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands.iter().any(|command| matches!(
            command,
            Command::ImportDatabase { database, user: Some(user), .. }
                if database == "shop" && user == "shop_user"
        )),
        "{commands:?}"
    );

    let (mut harness, receiver) = harness_with_commands("2.7f", fixtures::snapshot("2.7f"));
    harness.run_steps(2);
    harness.get_by_label("Import").click();
    harness.run_steps(2);
    assert!(
        !receiver
            .try_iter()
            .any(|command| matches!(command, Command::ImportDatabase { .. }))
    );
    // The Users card behind the dialog has one too; the dialog's is drawn last.
    harness
        .get_all_by_label("+ Create user")
        .last()
        .unwrap()
        .click();
    harness.run_steps(2);
    let state = &harness.state().state;
    let create = state
        .dialogs
        .create_user
        .as_ref()
        .expect("Create user opened");
    assert_eq!(create.ticks.databases, ["shop"]);
    assert!(state.dialogs.import_database.is_some(), "Import was kept");
}

/// Builds a harness for a screen from a given snapshot and returns it with the commands the
/// screen sends.
///
/// * `screen` - the screen number.
/// * `snapshot` - the snapshot to draw.
fn harness_with_commands(
    screen: &str,
    snapshot: pendevo_core::api::Snapshot,
) -> (
    Harness<'static, PenDevoApp>,
    std::sync::mpsc::Receiver<pendevo_core::api::Command>,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up(screen, &mut app.state);
    let size = fixtures::screen_size(screen);
    let harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    (harness, receiver)
}

/// Clicks Import in Import into a database and, when the drop option makes it ask first
/// (design updates AM), Drop tables and import.
///
/// * `harness` - the app with the dialog open.
fn click_import(harness: &mut Harness<'static, PenDevoApp>) {
    use egui_kittest::kittest::Queryable;

    harness.get_by_label("Import").click();
    // The red box grows the dialog; let it settle before the confirm button is clicked.
    harness.run_steps(4);
    if let Some(confirm) = harness.query_by_label("Drop tables and import") {
        confirm.click();
        harness.run_steps(2);
    }
}

/// Import with Drop all tables ticked asks first (design updates AM): Go back and changing an
/// option return to Import without sending anything; Drop tables and import starts it.
#[test]
fn import_that_drops_the_tables_asks_first() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    fn imports(receiver: &std::sync::mpsc::Receiver<Command>) -> Vec<Command> {
        receiver
            .try_iter()
            .filter(|command| matches!(command, Command::ImportDatabase { .. }))
            .collect()
    }

    let (mut harness, receiver) = harness_with_commands("2.7c", fixtures::snapshot("2.7c"));
    harness.run_steps(2);
    harness.get_by_label("Drop tables and import");
    harness.get_by_label("Go back").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Drop tables and import").is_none());
    assert!(imports(&receiver).is_empty(), "Go back started the import");

    harness.get_by_label("Import").click();
    harness.run_steps(2);
    assert!(imports(&receiver).is_empty(), "Import did not ask first");
    harness.get_by_label("Back up first").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Drop tables and import").is_none());

    harness.get_by_label("Import").click();
    harness.run_steps(2);
    harness.get_by_label("Drop tables and import").click();
    harness.run_steps(2);
    let sent = imports(&receiver);
    assert!(
        matches!(
            sent.as_slice(),
            [Command::ImportDatabase {
                backup_first: false,
                drop_tables: true,
                ..
            }]
        ),
        "the import was not sent once: {sent:?}"
    );
}

/// The Backup button of a database whose backup runs asks in its row before it cancels: Keep
/// going closes the question, Cancel backup sends the cancel (design updates AL).
#[test]
fn a_running_backup_asks_before_it_is_cancelled() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("2.1bk", fixtures::snapshot("2.1bk"));
    harness.run_steps(2);
    harness.get_by_label("Cancel the backup of shop").click();
    harness.run_steps(2);
    harness.get_by_label("Keep going").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Keep going").is_none());
    assert!(
        !receiver
            .try_iter()
            .any(|command| matches!(command, Command::CancelTask(_))),
        "Keep going cancelled the backup"
    );

    harness.get_by_label("Cancel the backup of shop").click();
    harness.run_steps(2);
    harness.get_by_label("Cancel backup").click();
    harness.run_steps(2);
    assert!(
        receiver
            .try_iter()
            .any(|command| matches!(command, Command::CancelTask(12)))
    );
    assert!(harness.query_by_label("Keep going").is_none());
}

/// The instance page asks for its backup folder once, and only while it has not been read
/// (design updates AJ).
#[test]
fn the_instance_page_reads_its_backups_once() {
    use pendevo_core::api::Command;

    let mut snapshot = fixtures::snapshot("2.1");
    for view in &mut snapshot.instances {
        view.backups_read = false;
        view.backups.clear();
    }
    let (mut harness, receiver) = harness_with_commands("2.1", snapshot);
    harness.run_steps(4);
    let asked: Vec<Command> = receiver
        .try_iter()
        .filter(|command| matches!(command, Command::ReadBackups(_)))
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(matches!(&asked[0], Command::ReadBackups(name) if name == "mysql-8.4"));
}

/// Clicking a date in the Backup column filters the Backups card to that database; the chip
/// takes the filter away.
#[test]
fn a_backup_date_filters_the_backups_card() {
    use egui_kittest::kittest::Queryable;

    let (mut harness, _receiver) = harness_with_commands("2.1bk", fixtures::snapshot("2.1bk"));
    harness.run_steps(2);
    harness.get_by_label("Nov 28").click();
    harness.run_steps(2);
    // Two backups of old_test: no Show all.
    assert!(harness.query_by_label_contains("Show all").is_none());
    harness.get_by_label("old_test ×").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("old_test ×").is_none());
    harness.get_by_label("Show all (12)");
}

/// Delete on the Backups card asks first and then sends the deletion of that one file;
/// Restore opens Import with that backup as the source.
#[test]
fn delete_asks_first_and_restore_opens_import_with_the_backup() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, ImportSource, TaskKind};

    // Without the running backup of shop, whose Restore and Delete wait for it.
    let mut snapshot = fixtures::snapshot("2.1bk");
    snapshot
        .tasks
        .retain(|task| !matches!(task.kind, TaskKind::Backup { .. }));
    let (mut harness, receiver) = harness_with_commands("2.1bk", snapshot);
    harness.run_steps(2);
    let file = "blog_test-2026-11-23-1012-before-drop.sql.gz";
    harness.get_by_label(&format!("Delete {file}")).click();
    harness.run_steps(2);
    let deleted: Vec<Command> = receiver.try_iter().collect();
    assert!(
        deleted.iter().any(|command| matches!(command,
            Command::DeleteBackup { instance, path }
                if instance == "mysql-8.4" && path.ends_with(file))),
        "{deleted:?}"
    );
    harness.get_by_label("Show all (12)").click();
    harness.run_steps(2);
    harness.get_by_label("Show the newest 10").click();
    harness.run_steps(2);
    let restore = harness.get_all_by_label("Restore").next().unwrap();
    restore.click();
    harness.run_steps(2);
    click_import(&mut harness);
    let imported = receiver.try_iter().any(|command| {
        matches!(command, Command::ImportDatabase { instance, database, source: ImportSource::Backup(path), .. }
            if instance == "mysql-8.4" && database == "shop"
                && path.ends_with("shop-2026-11-29-1012-manual.sql.gz"))
    });
    assert!(imported, "Restore did not import that backup");
}

/// The toast of a backup has Show in folder, which selects the new file in Explorer.
#[test]
fn the_backup_toast_shows_the_file_in_its_folder() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, OpenTarget};

    // Without backups on the card, the toast has the only Show in folder.
    let mut snapshot = fixtures::snapshot("2.1bkf");
    for view in &mut snapshot.instances {
        view.backups.clear();
    }
    let (mut harness, receiver) = harness_with_commands("2.1bkf", snapshot);
    harness.run_steps(2);
    harness.get_by_label("Show in folder").click();
    harness.run_steps(2);
    let opened = receiver.try_iter().any(|command| {
        matches!(command, Command::Open(OpenTarget::ShowInFolder(path))
            if path.ends_with("shop-2026-11-29-1012-manual.sql.gz"))
    });
    assert!(opened, "Show in folder did not open the backup");
}

#[test]
fn screen_3_1_services() {
    check("3.1");
}

#[test]
fn screen_3_1b_services_mailpit_build() {
    check("3.1b");
}

/// Picking a build in Mailpit's Build list saves it in the settings and sends nothing that
/// restarts Mailpit; Newest installed saves no build (design updates AP.5).
#[test]
fn a_mailpit_build_is_saved_without_a_restart() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let snapshot = fixtures::snapshot("3.1b");
    let older = snapshot
        .components
        .installed
        .iter()
        .find(|build| build.folder_name == "mailpit-1.26.2")
        .and_then(|build| build.id.clone());
    assert!(older.is_some());
    let (mut harness, receiver) = harness_with_commands("3.1b", snapshot);
    harness.run_steps(2);
    harness.get_by_label("mailpit-1.26.2").click();
    harness.run_steps(2);
    let sent: Vec<Command> = receiver.try_iter().collect();
    let saved: Vec<Option<String>> = sent
        .iter()
        .filter_map(|command| match command {
            Command::SaveSettings(settings) => Some(settings.value.mailpit_build.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(saved, vec![older]);
    assert!(
        !sent.iter().any(|command| matches!(
            command,
            Command::RestartMailpit | Command::StartMailpit | Command::StopMailpit
        )),
        "{sent:?}"
    );
    assert!(
        harness.query_by_label("Newest installed").is_none(),
        "the list closed"
    );
}

/// Restore on a listed file that is not a Meilisearch dump asks nothing: the page sends the
/// refusal, and no red box opens (design updates AP.7).
#[test]
fn a_file_that_is_not_a_dump_is_refused_before_the_red_box() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("2.1s", fixtures::snapshot("2.1s"));
    harness.run_steps(2);
    harness
        .get_by_label("Restore dump-2026-11-29-1012-manual.dump")
        .click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Replace all data").is_none());
    assert!(
        receiver.try_iter().any(|command| matches!(
            &command,
            Command::RefuseDump(path) if path.ends_with("dump-2026-11-29-1012-manual.dump")
        )),
        "the refusal was not sent"
    );
}

#[test]
fn screen_3_2_components() {
    check("3.2");
}

#[test]
fn screen_3_2c_components_checking() {
    check("3.2c");
}

#[test]
fn screen_3_2d_components_check_failed() {
    check("3.2d");
}

/// Not a design screen: the Git tab of Components (roadmap milestone 31).
#[test]
fn components_git_tab() {
    check("3.2g");
}

#[test]
fn screen_3_3_install_component() {
    check("3.3");
}

#[test]
fn screen_3_3b_install_component_old_build() {
    check("3.3b");
}

#[test]
fn screen_3_3c_install_component_installing() {
    check("3.3c");
}

#[test]
fn screen_3_3d_install_component_node_older_versions() {
    check("3.3d");
}

/// Not a design screen: 3.3c after Cancel was clicked.
#[test]
fn screen_3_3c_install_component_cancelling() {
    check("3.3c-cancelling");
}

#[test]
fn screen_3_4_service_log() {
    check("3.4");
}

#[test]
fn screen_4_1_settings() {
    check("4.1");
}

#[test]
fn screen_4_1f_settings_update_available() {
    check("4.1f");
}

#[test]
fn screen_4_1g_settings_checking_updates() {
    check("4.1g");
}

#[test]
fn screen_4_1h_settings_up_to_date() {
    check("4.1h");
}

#[test]
fn screen_4_1i_settings_update_check_failed() {
    check("4.1i");
}

#[test]
fn screen_1_1p_projects_update_available() {
    check("1.1p");
}

#[test]
fn screen_1_1q_projects_old_build() {
    check("1.1q");
}

/// The old build notice (1.1q) against the fixtures' clock (30 Nov 2026): none five months
/// after the release day, shown after seven, gone while Hide for 30 days runs, within 30 days
/// of a check that found the newest release and while a newer release is known, and its
/// buttons: the close button hides it until the next start, Hide for 30 days and Check for
/// updates reach the core, and Check for updates opens Settings › General.
#[test]
fn the_old_build_notice_shows_after_six_months_and_hides() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let with_release = |date: &str, hidden_until_ms: Option<u64>| {
        let mut snapshot = fixtures::snapshot("1.1q");
        snapshot.update.release_date = Some(date.to_owned());
        snapshot.update.old_notice_hidden_until_ms = hidden_until_ms;
        snapshot
    };
    // Five months: no notice.
    let (mut harness, _receiver) = harness_with_commands("1.1q", with_release("2026-06-30", None));
    harness.run_steps(2);
    assert!(harness.query_by_label("Hide for 30 days").is_none());
    // A build without a release day: no notice.
    let mut snapshot = fixtures::snapshot("1.1q");
    snapshot.update.release_date = None;
    let (mut harness, _receiver) = harness_with_commands("1.1q", snapshot);
    harness.run_steps(2);
    assert!(harness.query_by_label("Hide for 30 days").is_none());
    // Hidden for 30 days, ten days ago: no notice.
    let hidden = Some(fixtures::NOW_MS + 20 * 24 * 3_600_000);
    let (mut harness, _receiver) =
        harness_with_commands("1.1q", with_release("2026-04-30", hidden));
    harness.run_steps(2);
    assert!(harness.query_by_label("Hide for 30 days").is_none());
    // A check found this PenDevo to be the newest ten days ago: nothing to update to.
    let mut snapshot = with_release("2026-04-30", None);
    snapshot.update.up_to_date_checked_ms = Some(fixtures::NOW_MS - 10 * 24 * 3_600_000);
    let (mut harness, _receiver) = harness_with_commands("1.1q", snapshot);
    harness.run_steps(2);
    assert!(harness.query_by_label("Hide for 30 days").is_none());
    // That check was 31 days ago: the notice is back.
    let mut snapshot = with_release("2026-04-30", None);
    snapshot.update.up_to_date_checked_ms = Some(fixtures::NOW_MS - 31 * 24 * 3_600_000);
    let (mut harness, _receiver) = harness_with_commands("1.1q", snapshot);
    harness.run_steps(2);
    assert!(harness.query_by_label("Hide for 30 days").is_some());
    // A newer release is known: the update UI shows it, so no notice.
    let mut snapshot = with_release("2026-04-30", None);
    snapshot.update.available = fixtures::snapshot("1.1p").update.available;
    assert!(snapshot.update.available.is_some());
    let (mut harness, _receiver) = harness_with_commands("1.1q", snapshot);
    harness.run_steps(2);
    assert!(harness.query_by_label("Hide for 30 days").is_none());
    // Hidden for 30 days that are over: the notice is back.
    let over = Some(fixtures::NOW_MS - 1);
    let (mut harness, _receiver) = harness_with_commands("1.1q", with_release("2026-04-30", over));
    harness.run_steps(2);
    assert!(harness.query_by_label("Hide for 30 days").is_some());

    // Seven months: the notice, and its buttons.
    let (mut harness, receiver) = harness_with_commands("1.1q", with_release("2026-04-30", None));
    harness.run_steps(2);
    harness.get_by_label("Hide for 30 days").click();
    harness.run_steps(2);
    harness
        .get_by_label("Hide until PenDevo starts again")
        .click();
    harness.run_steps(2);
    assert!(harness.state().state.old_notice_hidden);
    assert!(harness.query_by_label("Hide for 30 days").is_none());
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::HideOldBuildNotice)),
        "{commands:?}"
    );

    let (mut harness, receiver) = harness_with_commands("1.1q", with_release("2026-04-30", None));
    harness.run_steps(2);
    harness.get_by_label("Check for updates").click();
    harness.run_steps(3);
    assert_eq!(harness.state().state.page, crate::app::Page::Settings);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::CheckForUpdates)),
        "{commands:?}"
    );
}

#[test]
fn screen_4_2_update_confirm() {
    check("4.2");
}

#[test]
fn screen_4_2b_update_downloading() {
    check("4.2b");
}

#[test]
fn screen_4_2c_update_hash_mismatch() {
    check("4.2c");
}

#[test]
fn screen_4_2d_update_download_failed() {
    check("4.2d");
}

#[test]
fn screen_4_2e_update_rolled_back() {
    check("4.2e");
}

/// Skip this version and Update and restart reach the core, and Update available in the
/// sidebar opens Settings › General.
#[test]
fn skip_and_update_reach_the_core_and_the_sidebar_opens_settings() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("1.1p", fixtures::snapshot("1.1p"));
    harness.get_by_label("Update available").click();
    harness.run_steps(3);
    assert_eq!(harness.state().state.page, crate::app::Page::Settings);
    harness.get_by_label("Skip this version").click();
    harness.run_steps(2);
    harness.get_by_label("Update and restart").click();
    harness.run_steps(3);
    assert_eq!(
        harness.state().state.dialog,
        Some(crate::app::Dialog::Update("0.3.0".to_owned()))
    );
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::SkipUpdate(version) if version == "0.3.0")),
        "{commands:?}"
    );
}

#[test]
fn screen_4_1b_settings_new_projects() {
    check("4.1b");
}

#[test]
fn screen_4_1c_settings_web_and_domains() {
    check("4.1c");
}

#[test]
fn screen_4_1d_settings_ports_and_network() {
    check("4.1d");
}

#[test]
fn screen_4_1j_settings_https_valid_until() {
    check("4.1j");
}

#[test]
fn screen_4_1k_settings_https_ends_soon() {
    check("4.1k");
}

#[test]
fn screen_4_3_renew_https_confirm() {
    check("4.3");
}

#[test]
fn screen_4_1m_settings_https_renew_once() {
    check("4.1m");
}

#[test]
fn screen_4_1n_settings_suffix_refused() {
    check("4.1n");
}

/// A refused suffix greys out Save and says why under the field (design updates BH.5).
#[test]
fn a_refused_suffix_greys_out_save() {
    use egui_kittest::kittest::Queryable;

    let snapshot = fixtures::snapshot("4.1n");
    let (mut harness, receiver) = harness_with_commands("4.1n", snapshot.clone());
    harness.run_steps(3);
    // The line is painted in place of the hint (see the 4.1n snapshot).
    let form = harness.state().state.settings.form.clone().unwrap();
    let (line, refused) = form.suffix_line(&snapshot).unwrap();
    assert!(refused && line.starts_with(".dev is a real top-level domain"));
    harness.get_by_label("Save").click();
    harness.run_steps(3);
    assert!(receiver.try_iter().next().is_none(), "nothing is saved");
    assert_eq!(harness.state().state.dialog, None);
}

/// Change suffix while local HTTPS is on says that a new CA is made, then saves and runs the
/// Renew flow after the move (design updates BH.4); with HTTPS off it only saves.
#[test]
fn change_suffix_with_https_on_renews_the_ca_after_the_move() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let mut snapshot = fixtures::snapshot("suffix");
    snapshot.https = fixtures::snapshot("4.1j").https;
    let (mut harness, receiver) = harness_with_commands("suffix", snapshot);
    harness.run_steps(3);
    assert!(
        harness
            .query_by_label_contains("Local HTTPS: PenDevo makes a new CA for .test.")
            .is_some()
    );
    harness.get_by_label("Change suffix").click();
    harness.run_steps(3);
    let commands: Vec<Command> = receiver.try_iter().collect();
    let save = commands
        .iter()
        .position(|command| matches!(command, Command::SaveSettings(_)))
        .unwrap();
    let renew = commands
        .iter()
        .position(|command| matches!(command, Command::RenewHttps))
        .unwrap();
    assert!(save < renew, "the move comes first");

    let (mut harness, receiver) = harness_with_commands("suffix", fixtures::snapshot("suffix"));
    harness.run_steps(3);
    assert!(
        harness
            .query_by_label_contains("Local HTTPS: PenDevo makes")
            .is_none()
    );
    harness.get_by_label("Change suffix").click();
    harness.run_steps(3);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::SaveSettings(_)))
    );
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::RenewHttps))
    );
}

/// Renew on the amber line of a CA made before the name limits (4.1m) opens dialog 4.3.
#[test]
fn renew_once_opens_the_renew_dialog() {
    use egui_kittest::kittest::Queryable;

    let (mut harness, _receiver) = harness_with_commands("4.1m", fixtures::snapshot("4.1m"));
    harness.run_steps(3);
    assert!(
        harness
            .query_by_label_contains("This CA can sign the name of any website.")
            .is_some()
    );
    harness.get_by_label("Renew").click();
    harness.run_steps(3);
    assert_eq!(
        harness.state().state.dialog,
        Some(crate::app::Dialog::RenewHttps)
    );
}

/// Open Settings on the renew-once toast opens Settings › Web and domains (design updates
/// BH.2).
#[test]
fn open_settings_of_the_renew_once_toast() {
    use crate::app::UiState;
    use crate::ui::notifications::{ToastAction, act};
    use crate::ui::pages::settings::SettingsTab;
    use pendevo_core::api::NoticeAction;

    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(
        sender,
        Arc::new(RwLock::new(
            Arc::new(pendevo_core::api::Snapshot::default()),
        )),
    );
    let mut state = UiState::default();
    act(
        ToastAction::ViewLog(NoticeAction::OpenHttpsSettings),
        &mut state,
        &core,
    );
    assert_eq!(state.page, crate::app::Page::Settings);
    assert_eq!(state.settings.tab, SettingsTab::WebAndDomains);
}

/// Renew in Settings opens its confirmation, and Renew there reaches the core.
#[test]
fn renew_asks_first_then_reaches_the_core() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let (mut harness, receiver) = harness_with_commands("4.1j", fixtures::snapshot("4.1j"));
    harness.get_by_label("Renew").click();
    harness.run_steps(3);
    assert_eq!(
        harness.state().state.dialog,
        Some(crate::app::Dialog::RenewHttps)
    );
    assert!(
        !receiver
            .try_iter()
            .any(|command| matches!(command, Command::RenewHttps))
    );
    // The page's Renew stays under the dialog; the dialog's button is drawn last.
    harness.get_all_by_label("Renew").last().unwrap().click();
    harness.run_steps(3);
    assert_eq!(harness.state().state.dialog, None);
    assert!(
        receiver
            .try_iter()
            .any(|command| matches!(command, Command::RenewHttps))
    );
}

#[test]
fn screen_5_1_terminal_path() {
    check("5.1");
}

#[test]
fn screen_5_1h_terminal_path_command_on() {
    check("5.1h");
}

#[test]
fn screen_5_1p_terminal_path_pipe_taken() {
    check("5.1p");
}

#[test]
fn screen_5_1q_terminal_path_other_pendevo() {
    check("5.1q");
}

/// The page asks the engine to try the pipe again when it opens, and Try again asks again
/// (design updates BI.2).
#[test]
fn try_again_and_opening_the_page_retry_the_pipe() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::Command;

    let count = |receiver: &std::sync::mpsc::Receiver<Command>| {
        receiver
            .try_iter()
            .filter(|command| matches!(command, Command::RetryCommandPipe))
            .count()
    };
    for screen in ["5.1p", "5.1q"] {
        let (mut harness, receiver) = harness_with_commands(screen, fixtures::snapshot(screen));
        harness.run_steps(3);
        assert_eq!(count(&receiver), 1, "{screen}: on opening");
        harness.get_by_label("Try again").click();
        harness.run_steps(2);
        assert_eq!(count(&receiver), 1, "{screen}: Try again");
    }
    // While this PenDevo serves the pipe, nothing is retried.
    let (mut harness, receiver) = harness_with_commands("5.1h", fixtures::snapshot("5.1h"));
    harness.run_steps(3);
    assert_eq!(count(&receiver), 0);
}

#[test]
fn screen_4_1o_settings_dns_rule_by_hand() {
    check("4.1o");
}

/// Not a design screen: the PenDevo command row without `pendevo-cli.exe` (roadmap 22.4).
#[test]
fn terminal_path_without_the_cli() {
    check("5.1n");
}

/// Not a design screen: 5.1 in a taller window, down to the Git row (roadmap milestone 31).
#[test]
fn terminal_path_down_to_git() {
    check("5.1g");
}

#[test]
fn settings_with_local_https_on() {
    check("https");
}

#[test]
fn toasts_of_every_level() {
    check("toasts");
}

#[test]
fn services_left_from_the_last_session() {
    check("leftovers");
}

#[test]
fn clean_up_orphans() {
    check("orphans");
}

#[test]
fn quit_while_services_run() {
    check("quit");
}

#[test]
fn custom_suffix_dns_rule() {
    check("dns");
}

#[test]
fn change_the_domain_suffix() {
    check("suffix");
}

#[test]
fn closing_stopping_services() {
    check("closing");
}

#[test]
fn closing_waits_for_databases_that_still_start() {
    check("closing-starting");
}

#[test]
fn closing_waits_for_a_data_folder_that_is_being_made() {
    check("closing-initializing");
}

/// Closing during a download and a new project lists both tasks as cancelling.
#[test]
fn closing_lists_the_tasks_it_cancels() {
    check("closing-tasks");
}

/// The closing waits for a Cloudflare Disconnect that still deletes the tunnel.
#[test]
fn closing_waits_for_a_cloudflare_disconnect() {
    check("closing-cloudflare");
}

/// After the time limit the closing view offers Close anyway.
#[test]
fn closing_offers_close_anyway_after_the_limit() {
    check("closing-limit");
}

/// Close anyway, offered after the limit, closes the window without waiting.
#[test]
fn close_anyway_closes_without_waiting() {
    use egui_kittest::kittest::Queryable;

    let mut harness = harness("closing-limit");
    harness.run_steps(2);
    harness.get_by_label("Close anyway").click();
    harness.run_steps(2);
    assert!(harness.state().state.close_anyway);
}

/// Close PenDevo in the Install the Web proxy warning (0.1c) goes through the closing view,
/// which cancels the download and waits for it, instead of quitting at once.
#[test]
fn close_pendevo_during_the_proxy_download_goes_through_the_closing_view() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, TaskState};

    let mut snapshot = fixtures::snapshot("0.1b");
    for task in &mut snapshot.tasks {
        task.state = TaskState::Running;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("0.1c", &mut app.state);
    let size = fixtures::screen_size("0.1c");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Close PenDevo").click();
    harness.run_steps(3);
    let commands: Vec<Command> = receiver.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::StopAllForExit))
    );
    assert!(harness.state().state.closing);
    harness.get_by_label_contains(": cancelling…");
}

/// Closing the window during the Web proxy download (0.1b) asks Quit PenDevo? over it, so
/// the window's ✕ always answers; Stop all and quit then starts the closing.
#[test]
fn quit_pendevo_shows_over_the_proxy_download() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::TaskState;

    let mut snapshot = fixtures::snapshot("0.1b");
    for task in &mut snapshot.tasks {
        task.state = TaskState::Running;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("0.1b", &mut app.state);
    crate::ui::dialogs::open_over(&mut app.state, crate::app::Dialog::ConfirmQuit);
    let size = fixtures::screen_size("0.1b");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Quit PenDevo?");
    harness.get_by_label("Stop all and quit").click();
    harness.run_steps(2);
    assert!(harness.state().state.closing);
    let stop = receiver
        .try_iter()
        .any(|command| matches!(command, pendevo_core::api::Command::StopAllForExit));
    assert!(stop, "Stop all and quit did not start the closing");
}

/// Cancel in Quit PenDevo?, asked while New project creates a project, brings New project
/// back with its form, so the create stays in view with its Cancel.
#[test]
fn cancel_in_quit_pendevo_brings_back_the_open_dialog() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Task, TaskKind, TaskState};

    let name = "joomla-demo-2";
    let mut snapshot = fixtures::snapshot("1.4");
    snapshot.tasks.push(Task {
        id: 900,
        kind: TaskKind::CreateProject {
            name: name.to_owned(),
        },
        step: "Downloading Joomla".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state: TaskState::Running,
    });
    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.4", &mut app.state);
    if let Some(form) = app.state.dialogs.new_project.as_mut() {
        form.creating = Some(name.to_owned());
        form.creating_after = 899;
    }
    crate::ui::dialogs::open_over(&mut app.state, crate::app::Dialog::ConfirmQuit);
    let size = fixtures::screen_size("1.4");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Quit PenDevo?");
    harness.get_by_label("Cancel").click();
    harness.run_steps(4);
    let state = &harness.state().state;
    assert_eq!(state.dialog, Some(crate::app::Dialog::NewProject));
    assert!(state.dialog_below.is_none());
    let creating = state
        .dialogs
        .new_project
        .as_ref()
        .and_then(|form| form.creating.clone());
    assert_eq!(creating.as_deref(), Some(name));
    harness.get_by_label_contains("Downloading Joomla");
}

/// A toast's View log opens the service log over the open dialog, which comes back with
/// what was typed in it when the log closes.
#[test]
fn view_log_of_a_toast_keeps_the_open_dialog() {
    use crate::app::{Dialog, UiState};
    use crate::ui::dialogs::service_log::ServiceLog;
    use crate::ui::notifications::{ToastAction, act};
    use pendevo_core::api::NoticeAction;
    use pendevo_core::project::ProjectId;

    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(
        sender,
        Arc::new(RwLock::new(
            Arc::new(pendevo_core::api::Snapshot::default()),
        )),
    );
    let mut state = UiState::default();
    let delete = Dialog::DeleteProject(ProjectId::new("shop").unwrap());
    state.dialog = Some(delete.clone());
    state.dialogs.delete_typed = "sho".to_owned();
    act(ToastAction::ViewLog(NoticeAction::Proxy), &mut state, &core);
    assert_eq!(state.dialog, Some(Dialog::ServiceLog(ServiceLog::Proxy)));
    act(
        ToastAction::ViewLog(NoticeAction::Mailpit),
        &mut state,
        &core,
    );
    assert_eq!(state.dialog, Some(Dialog::ServiceLog(ServiceLog::Mailpit)));
    crate::ui::dialogs::close(&mut state);
    assert_eq!(state.dialog, Some(delete));
    assert_eq!(state.dialogs.delete_typed, "sho");
    crate::ui::dialogs::close(&mut state);
    assert_eq!(state.dialog, None);
    assert!(state.dialogs.delete_typed.is_empty());
}

/// Cancel of Check for updates (Settings › General › Updates) turns into a greyed Cancelling… until
/// the check ends.
#[test]
fn cancel_of_check_for_updates_turns_into_cancelling() {
    use egui_kittest::kittest::Queryable;
    use pendevo_core::api::{Command, Task, TaskKind, TaskState};

    let mut snapshot = fixtures::snapshot("4.1h");
    snapshot.tasks.push(Task {
        id: 950,
        kind: TaskKind::CheckForUpdates,
        step: String::new(),
        done_bytes: 0,
        total_bytes: None,
        state: TaskState::Running,
    });
    let (sender, receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("4.1h", &mut app.state);
    let size = fixtures::screen_size("4.1h");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(2);
    harness.get_by_label("Checking for updates…");
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    let cancelled = receiver
        .try_iter()
        .any(|command| matches!(command, Command::CancelTask(950)));
    assert!(cancelled, "Cancel did not send CancelTask(950)");
    harness.run_steps(2);
    harness.get_by_label("Cancelling…");
    assert!(harness.query_by_label("Cancel").is_none());
}

#[test]
fn a_starting_database_shows_in_the_services_strip() {
    check("strip-starting");
}

/// Returns a screen's snapshot with MySQL 8.4 under another name.
///
/// * `screen` - the screen number.
/// * `name` - the new name.
fn with_mysql_named(screen: &str, name: &str) -> pendevo_core::api::Snapshot {
    let mut snapshot = fixtures::snapshot(screen);
    for view in &mut snapshot.instances {
        if view.instance.name == "mysql-8.4" {
            view.instance.name = name.to_owned();
        }
    }
    snapshot
}

/// A chip of the Services strip names the instance by its own name; its tooltip gives the
/// engine and version (design updates BZ.7).
#[test]
fn a_services_strip_chip_names_the_instance_and_its_tooltip_the_version() {
    use egui_kittest::kittest::Queryable;

    let (mut harness, _receiver) = harness_with_commands("1.1", with_mysql_named("1.1", "shop-db"));
    harness.run_steps(4);
    assert!(harness.query_by_label("MySQL 8.4 · :3307").is_none());
    assert!(harness.query_by_label("MySQL 8.4").is_none());
    harness.get_by_label("shop-db · :3307").hover();
    harness.run_steps(8);
    harness.get_by_label("MySQL 8.4");
}

/// A 40-character instance name is cut in the Services strip, so the Web proxy chip and
/// Manage stay.
#[test]
fn a_long_instance_name_is_cut_in_the_services_strip() {
    use egui_kittest::kittest::Queryable;

    let name = "shop-mmmmmmmmmmwwwwwwwwwwmmmmmmmmmmwwwww";
    let size = fixtures::screen_size("1.1");
    let snapshot = with_mysql_named("1.1", name);
    let core = CoreHandle::new(
        std::sync::mpsc::channel().0,
        Arc::new(RwLock::new(Arc::new(snapshot))),
    );
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.1", &mut app.state);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size[0], size[1]))
        .with_pixels_per_point(1.0)
        .wgpu()
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(4);
    let chip_name = format!("{name} · :3307");
    let chip = harness.get_by_label(&chip_name);
    assert!(chip.rect().width() <= 230.0, "{}", chip.rect().width());
    assert!(harness.get_by_label("Web proxy · :80").rect().right() < size[0]);
    assert!(harness.get_by_label("Manage").rect().right() < size[0]);
    harness.snapshot("strip.long-name");
    harness.get_by_label(&chip_name).hover();
    harness.run_steps(8);
    harness.get_by_label(&format!("{name} · MySQL 8.4"));
}

#[test]
fn a_long_instance_name_shows_in_full_when_all_chips_of_the_services_strip_fit() {
    use egui_kittest::kittest::Queryable;

    let name = "shop-mmmmmmmmmmwwwwwwwwwwmmmmmmmmmmwwwww";
    let size = fixtures::screen_size("1.1");
    let snapshot = with_mysql_named("1.1", name);
    let core = CoreHandle::new(
        std::sync::mpsc::channel().0,
        Arc::new(RwLock::new(Arc::new(snapshot))),
    );
    let mut app = PenDevoApp::from_core(core);
    fixtures::set_up("1.1", &mut app.state);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(2000.0, size[1]))
        .with_pixels_per_point(1.0)
        .wgpu()
        .with_context_setup(set_up_test_context)
        .build_eframe(move |_creation_context| app);
    harness.run_steps(4);
    let chip_name = format!("{name} · :3307");
    let chip = harness.get_by_label(&chip_name);
    assert!(chip.rect().width() > 230.0, "{}", chip.rect().width());
    chip.hover();
    harness.run_steps(8);
    harness.get_by_label("MySQL 8.4");
}

#[test]
fn ctrl_l_opens_the_logs_tab_and_esc_goes_back() {
    let mut harness = harness("1.3");
    harness.run_steps(2);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::L);
    harness.run_steps(2);
    assert!(matches!(
        harness.state().state.page,
        crate::app::Page::Project(_, crate::app::ProjectTab::Logs)
    ));
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert_eq!(harness.state().state.page, crate::app::Page::Projects);
}

#[test]
fn ctrl_n_opens_new_project_and_esc_closes_it() {
    let mut harness = harness("1.1");
    harness.run_steps(2);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
    harness.run_steps(2);
    assert_eq!(
        harness.state().state.dialog,
        Some(crate::app::Dialog::NewProject)
    );
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert_eq!(harness.state().state.dialog, None);
    assert_eq!(harness.state().state.page, crate::app::Page::Projects);
}
