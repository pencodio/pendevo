// 0.1, 0.1b, 0.1c: Install the Web proxy, asked at start.

//! The question PenDevo asks when no Nginx build is installed (design updates U): every
//! project is opened through the Web proxy, so the app cannot be used without it. The dialog
//! installs the newest Nginx in the catalog, or closes PenDevo after a warning.

use eframe::egui::{self, CornerRadius, Frame, Margin, Stroke, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot, Task, TaskKind, TaskState};
use pendevo_core::catalog::install::install_folder_name;
use pendevo_core::catalog::{ComponentKind, Release};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::format::megabytes;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// Width of the dialog.
const WIDTH: f32 = 520.0;

/// Returns whether the dialog must show: no Nginx build the Web proxy can run on.
///
/// * `snapshot` - the core's snapshot.
pub fn is_needed(snapshot: &Snapshot) -> bool {
    snapshot.proxy.version.is_none()
}

/// Draws Install the Web proxy, or the warning after Quit PenDevo.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state: which of the two is shown, and quitting.
/// * `snapshot` - the catalog and the tasks.
/// * `core` - for the install and Cancel.
pub fn show(
    ctx: &egui::Context,
    page: egui::Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let release = snapshot
        .components
        .releases(ComponentKind::Nginx)
        .first()
        .map(|release| (*release).clone());
    let task = nginx_task(snapshot);
    dialogs::dim_page(ctx, page);
    if state.proxy_quit_warning {
        show_warning(ctx, page, state, task, core);
    } else {
        show_question(ctx, page, state, release.as_ref(), task, core);
    }
}

/// Returns the latest install of an Nginx build, if any.
///
/// * `snapshot` - the tasks.
fn nginx_task(snapshot: &Snapshot) -> Option<&Task> {
    snapshot.tasks.iter().rev().find(|task| {
        matches!(
            &task.kind,
            TaskKind::Install {
                kind: ComponentKind::Nginx,
                ..
            }
        )
    })
}

/// Draws the question (0.1) and the download (0.1b).
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `release` - the newest Nginx in the catalog, if the catalog has one.
/// * `task` - the latest Nginx install, if any.
/// * `core` - for the install and Cancel.
fn show_question(
    ctx: &egui::Context,
    page: egui::Rect,
    state: &mut UiState,
    release: Option<&Release>,
    task: Option<&Task>,
    core: &CoreHandle,
) {
    let theme = theme();
    let running = task.is_some_and(|task| task.state == TaskState::Running);
    let failure = match task.map(|task| &task.state) {
        Some(TaskState::Failed { message }) => Some(message.clone()),
        _ => None,
    };
    let mut install = false;
    let mut quit = false;
    dialogs::fixed_frame(
        ctx,
        page,
        "install-proxy",
        "Install the Web proxy",
        WIDTH,
        &mut (),
        |ui, _| {
            dialogs::paragraph(
                ui,
                &[
                    ("PenDevo opens every project at ", Part::Plain),
                    ("http://<name>.localhost", Part::Code),
                    (
                        " through its Web proxy, Nginx. Projects cannot be opened without it.",
                        Part::Plain,
                    ),
                ],
                13.0,
                theme.ink2,
                theme.ink,
            );
            ui.add_space(12.0);
            match release {
                Some(release) => nginx_row(
                    ui,
                    release,
                    task.filter(|_| running),
                    &mut state.cancelling,
                    core,
                ),
                None => {
                    pen::wrapped(
                        ui,
                        "The version list has no Nginx. Check that this PC is online, then open PenDevo again.",
                        theme.body(13.0),
                        theme.error_text,
                    );
                }
            }
            if let Some(message) = &failure {
                ui.add_space(12.0);
                pen::error_box(Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    pen::wrapped(ui, message, theme.body(12.0), theme.error_text);
                });
            }
        },
        |ui, _| {
            if let Some(release) = release {
                let label = if running {
                    "Installing…".to_owned()
                } else if failure.is_some() {
                    "Retry".to_owned()
                } else {
                    format!("Install Nginx {}", release.version)
                };
                if ui
                    .add(PenButton::primary(label).enabled(!running))
                    .clicked()
                {
                    install = true;
                }
            }
            if ui.add(PenButton::new("Quit PenDevo")).clicked() {
                quit = true;
            }
        },
    );
    if install && let Some(release) = release {
        core.send(Command::Install {
            kind: release.kind,
            version: release.version.clone(),
            arch: release.arch,
        });
    }
    if quit {
        state.proxy_quit_warning = true;
    }
}

/// Draws the Nginx row: name, version, where it goes, and the size or the progress.
///
/// * `ui` - the dialog body.
/// * `release` - the Nginx release.
/// * `task` - the running install, if any.
/// * `cancelling` - the tasks already asked to cancel.
/// * `core` - for Cancel.
fn nginx_row(
    ui: &mut Ui,
    release: &Release,
    task: Option<&Task>,
    cancelling: &mut Cancelling,
    core: &CoreHandle,
) {
    let theme = theme();
    Frame::new()
        .stroke(Stroke::new(theme.stroke_line, theme.line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Tall enough for the folder line to wrap beside the progress, so both sides
            // stay centred on the row.
            let height = if task.is_some() { 56.0 } else { 40.0 };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), height),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    match task {
                        Some(task) => progress(ui, task, cancelling, core),
                        None => {
                            let size = release.size.map(megabytes).unwrap_or_default();
                            pen::text(ui, size, theme.body(12.0), theme.muted);
                        }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                pen::text(ui, "Nginx", theme.bold(13.0), theme.ink);
                                pen::text(ui, &release.version, theme.mono(12.0), theme.ink2);
                            });
                            let folder = format!("bin\\nginx\\{}", install_folder_name(release));
                            dialogs::paragraph(
                                ui,
                                &[
                                    ("From nginx.org into ", Part::Plain),
                                    (folder.as_str(), Part::Code),
                                ],
                                12.0,
                                theme.muted,
                                theme.muted,
                            );
                        });
                    });
                },
            );
        });
}

/// Draws the step, the percent, a bar and Cancel (or Cancelling…), right to left.
///
/// * `ui` - the right side of the row.
/// * `task` - the running install.
/// * `cancelling` - the tasks already asked to cancel.
/// * `core` - for Cancel.
fn progress(ui: &mut Ui, task: &Task, cancelling: &mut Cancelling, core: &CoreHandle) {
    let theme = theme();
    cancel::link(ui, cancelling, core, task.id, 12.0);
    let (bar, _) = ui.allocate_exact_size(egui::vec2(80.0, 6.0), egui::Sense::hover());
    let fraction = task.fraction().unwrap_or(0.0).clamp(0.0, 1.0);
    ui.painter()
        .rect_filled(bar, CornerRadius::same(3), theme.chip);
    let mut done = bar;
    done.set_width(bar.width() * fraction);
    ui.painter()
        .rect_filled(done, CornerRadius::same(3), theme.primary);
    let step = if task.step.is_empty() {
        "Downloading"
    } else {
        task.step.as_str()
    };
    pen::text(
        ui,
        format!("{step} {}%", crate::ui::format::percent(fraction)),
        theme.body(12.0),
        theme.muted,
    );
}

/// Draws the warning after Quit PenDevo (0.1c): Go back, or Close PenDevo.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `task` - the latest Nginx install, cancelled when PenDevo closes.
/// * `core` - for Cancel.
fn show_warning(
    ctx: &egui::Context,
    page: egui::Rect,
    state: &mut UiState,
    task: Option<&Task>,
    core: &CoreHandle,
) {
    let theme = theme();
    let mut back = false;
    let mut close = false;
    dialogs::fixed_frame(
        ctx,
        page,
        "install-proxy-quit",
        "PenDevo needs the Web proxy",
        WIDTH,
        &mut (),
        |ui, _| {
            pen::error_box(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                pen::wrapped(
                    ui,
                    "Every project is opened through the Web proxy, so PenDevo cannot work without it. PenDevo closes now; open it again when you want to install Nginx.",
                    theme.body(13.0),
                    theme.error_text,
                );
            });
        },
        |ui, _| {
            if ui
                .add(PenButton::new("Close PenDevo").kind(ButtonKind::Danger))
                .clicked()
            {
                close = true;
            }
            if ui.add(PenButton::new("Go back")).clicked() {
                back = true;
            }
        },
    );
    if back {
        state.proxy_quit_warning = false;
    }
    if close {
        if let Some(task) = task
            && task.state == TaskState::Running
        {
            state.cancelling.ask(core, task.id);
        }
        state.quit_confirmed = true;
    }
}
