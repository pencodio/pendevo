// 4.2, 4.2b, 4.2c, 4.2d, 4.2e: Update PenDevo, its progress and errors, and the notice after a rollback.

//! Update PenDevo (roadmap 27, decision 4): the confirmation lists what is stopped before the
//! update and started again after the restart (4.2); while it runs, the dialog shows the steps
//! and the download (4.2b); a download that does not match the release manifest (4.2c) or that
//! failed (4.2d) changes nothing. When the new version did not start, the next launch goes
//! back on its own and says why (4.2e).

use eframe::egui::{self, CornerRadius, Margin, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, ProjectStatus, RolledBack, Snapshot, TaskState, UpdateFailure,
    UpdateInstall, UpdateStage,
};
use pendevo_core::update::check::AvailableUpdate;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Width of the dialogs.
const WIDTH: f32 = 520.0;

/// Returns what an update stops and starts again after the restart: the Web proxy, running
/// projects, database instances, Mailpit, and the tasks it cancels.
///
/// * `snapshot` - the latest snapshot.
///
/// Returns one line per item, in the order of the lists.
pub fn stopped_items(snapshot: &Snapshot) -> Vec<String> {
    let mut items = Vec::new();
    if snapshot.proxy.state.is_up() {
        match snapshot.proxy.port {
            Some(port) => items.push(format!("Web proxy · :{}", port.0)),
            None => items.push("Web proxy".to_owned()),
        }
    }
    for view in &snapshot.projects {
        let runs = matches!(
            view.status,
            ProjectStatus::Starting | ProjectStatus::Running | ProjectStatus::Stopping
        );
        if runs {
            items.push(view.project.name.to_string());
        }
    }
    for view in &snapshot.instances {
        if view.state.is_up() {
            items.push(format!(
                "{} · :{}",
                format::instance_label(&view.instance, &snapshot.components),
                view.instance.port.0
            ));
        }
    }
    if snapshot.mailpit.state.is_up() {
        items.push("Mailpit".to_owned());
    }
    for task in &snapshot.tasks {
        if task.state == TaskState::Running {
            items.push(format!(
                "{} · cancelled, not started again",
                format::task_title(&task.kind)
            ));
        }
    }
    items
}

/// Draws Update PenDevo for a version: the confirmation, the progress, or the failure.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the latest snapshot.
/// * `core` - for the update and Cancel.
/// * `version` - the version the user chose.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    version: &str,
) {
    let view = &snapshot.update;
    let install = view
        .install
        .as_ref()
        .filter(|install| install.version == version);
    match install {
        Some(install) => match &install.stage {
            UpdateStage::Failed(failure) => {
                show_failure(ctx, page, state, core, install, failure);
            }
            _ => show_progress(ctx, page, state, snapshot, core, install),
        },
        None => {
            let release = view
                .available
                .as_ref()
                .filter(|release| release.version == version);
            match release {
                Some(release) => show_confirm(ctx, page, state, snapshot, core, release),
                // Skipped or gone in the meantime: nothing to confirm.
                None => dialogs::close(state),
            }
        }
    }
}

/// Draws the confirmation (4.2).
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - for what runs now.
/// * `core` - for the update.
/// * `release` - the newer release.
fn show_confirm(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    release: &AvailableUpdate,
) {
    let theme = theme();
    let items = stopped_items(snapshot);
    let current = snapshot.update.current.clone();
    let mut confirmed = false;
    let mut cancelled = false;
    let title = format!("Update to PenDevo {}", release.version);
    let closed = dialogs::frame(
        ctx,
        page,
        "update-confirm",
        &title,
        WIDTH,
        &mut (),
        |ui, ()| {
            let size = format::file_size(release.manifest.size);
            dialogs::paragraph(
                ui,
                &[
                    ("PenDevo downloads ", Part::Plain),
                    (release.manifest.file.as_str(), Part::Code),
                    (
                        &format!(
                            " ({size}) and checks its SHA-256. Then it stops what runs, replaces its files and restarts."
                        ),
                        Part::Plain,
                    ),
                ],
                13.0,
                theme.ink,
                theme.ink,
            );
            ui.add_space(14.0);
            if items.is_empty() {
                pen::wrapped(
                    ui,
                    "Nothing runs now, so nothing is stopped.",
                    theme.body(13.0),
                    theme.ink2,
                );
            } else {
                pen::text(
                    ui,
                    "Stopped now, started again after the restart",
                    theme.bold(13.0),
                    theme.ink,
                );
                ui.add_space(6.0);
                pen::subtle_box(Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for item in &items {
                        pen::text(ui, format!("•  {item}"), theme.body(12.0), theme.ink2);
                    }
                });
            }
            ui.add_space(14.0);
            pen::wrapped(
                ui,
                format!(
                    "If PenDevo {} does not start, the next launch goes back to {current} by itself.",
                    release.version
                ),
                theme.body(12.0),
                theme.muted,
            );
        },
        |ui, ()| {
            if ui.add(PenButton::primary("Update and restart")).clicked() {
                confirmed = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancelled = true;
            }
        },
    );
    if confirmed {
        // The dialog stays: it shows the update's progress next (4.2b).
        core.send(Command::InstallUpdate(release.version.clone()));
    } else if cancelled || closed {
        dialogs::close(state);
    }
}

/// The steps of an update, as the progress lists them.
const STEPS: [&str; 4] = [
    "Download",
    "Check the size and SHA-256 against the release manifest",
    "Stop projects, databases and services",
    "Replace PenDevo's files and restart",
];

/// Returns which step runs: 0 to 3.
///
/// * `stage` - the update's stage.
fn step_of(stage: &UpdateStage) -> usize {
    match stage {
        UpdateStage::Downloading { .. } | UpdateStage::Failed(_) => 0,
        UpdateStage::Checking => 1,
        UpdateStage::Stopping => 2,
        UpdateStage::Restarting => 3,
    }
}

/// Draws the progress (4.2b): the four steps, the download's bar, and Cancel while it
/// downloads.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - for the file name.
/// * `core` - for Cancel.
/// * `install` - the update that runs.
fn show_progress(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    install: &UpdateInstall,
) {
    let theme = theme();
    let current = step_of(&install.stage);
    let file = snapshot
        .update
        .available
        .as_ref()
        .map(|release| release.manifest.file.clone())
        .unwrap_or_else(|| format!("pendevo-{}-windows-x64.zip", install.version));
    let mut cancelling = std::mem::take(&mut state.cancelling);
    let title = format!("Updating to PenDevo {}", install.version);
    let closed = dialogs::frame(
        ctx,
        page,
        "update-progress",
        &title,
        WIDTH,
        &mut cancelling,
        |ui, _| {
            ui.spacing_mut().item_spacing.y = 10.0;
            for (index, step) in STEPS.iter().enumerate() {
                let label = if index == 0 {
                    format!("{step} {file}")
                } else {
                    (*step).to_owned()
                };
                step_line(ui, &label, index.cmp(&current));
                if index == 0
                    && let UpdateStage::Downloading { done, total, .. } = install.stage
                {
                    download_bar(ui, done, total);
                }
            }
            ui.add_space(4.0);
            pen::wrapped(
                ui,
                "Nothing is changed until the download has passed the check.",
                theme.body(12.0),
                theme.muted,
            );
        },
        |ui, cancelling| {
            if let UpdateStage::Downloading { task, .. } = install.stage {
                let asked = cancelling.is_asked(task);
                let label = if asked { "Cancelling…" } else { "Cancel" };
                if ui.add(PenButton::new(label).enabled(!asked)).clicked() {
                    cancelling.ask(core, task);
                }
            }
        },
    );
    state.cancelling = cancelling;
    if closed {
        // The update goes on; the dialog only hides.
        dialogs::close(state);
    }
}

/// Draws one step of the progress: a tick when done, a spinner while it runs, a grey circle
/// before it.
///
/// * `ui` - the dialog body.
/// * `text` - the step.
/// * `order` - the step compared with the one that runs.
fn step_line(ui: &mut Ui, text: &str, order: std::cmp::Ordering) {
    let theme = theme();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        let (colour, font) = match order {
            std::cmp::Ordering::Less => {
                paint_glyph(ui, rect, icon::CHECK_CIRCLE, theme.ok);
                (theme.ink2, theme.body(13.0))
            }
            std::cmp::Ordering::Equal => {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                pen::spinner(&mut child, 14.0, theme.primary);
                (theme.ink, theme.bold(13.0))
            }
            std::cmp::Ordering::Greater => {
                paint_glyph(ui, rect, icon::CIRCLE, theme.disabled);
                (theme.muted, theme.body(13.0))
            }
        };
        pen::text(ui, text, font, colour);
    });
}

/// Paints a Phosphor glyph centred in a square.
///
/// * `ui` - where to paint.
/// * `rect` - the square.
/// * `glyph` - the glyph.
/// * `colour` - its colour.
fn paint_glyph(ui: &Ui, rect: Rect, glyph: &str, colour: egui::Color32) {
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        theme().body(16.0),
        colour,
    );
}

/// Draws the download's bar under its step: the bar, then "7.2 MB of 18.4 MB".
///
/// * `ui` - the dialog body.
/// * `done` - bytes downloaded.
/// * `total` - the zip's size.
fn download_bar(ui: &mut Ui, done: u64, total: u64) {
    let theme = theme();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.add_space(26.0);
        let (bar, _) = ui.allocate_exact_size(Vec2::new(240.0, 6.0), Sense::hover());
        #[expect(
            clippy::cast_precision_loss,
            reason = "a download's share only needs to be close enough to draw a bar"
        )]
        let fraction = if total == 0 {
            0.0
        } else {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        };
        ui.painter()
            .rect_filled(bar, CornerRadius::same(3), theme.chip);
        let mut filled = bar;
        filled.set_width(bar.width() * fraction);
        ui.painter()
            .rect_filled(filled, CornerRadius::same(3), theme.primary);
        pen::text(
            ui,
            format!(
                "{} of {}",
                format::file_size(done),
                format::file_size(total)
            ),
            theme.body(12.0),
            theme.muted,
        );
    });
}

/// Draws a failed update (4.2c, 4.2d): what went wrong, that nothing was changed, Try again
/// and Close.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `core` - for Try again.
/// * `install` - the update that failed.
/// * `failure` - how it failed.
fn show_failure(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    core: &CoreHandle,
    install: &UpdateInstall,
    failure: &UpdateFailure,
) {
    let theme = theme();
    let mut again = false;
    let mut close = false;
    let title = format!("PenDevo {} was not installed", install.version);
    let closed = dialogs::frame(
        ctx,
        page,
        "update-failed",
        &title,
        WIDTH,
        &mut (),
        |ui, ()| {
            pen::error_box(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                match failure {
                    UpdateFailure::Mismatch { expected, found } => {
                        pen::text(
                            ui,
                            "The download does not match the release manifest",
                            theme.bold(13.0),
                            theme.error_text,
                        );
                        pen::wrapped(
                            ui,
                            "It may have been damaged on the way, or changed. It was deleted.",
                            theme.body(12.0),
                            theme.error_text,
                        );
                        ui.add_space(2.0);
                        pen::wrapped(
                            ui,
                            format!("Expected  {expected}"),
                            theme.mono(11.0),
                            theme.error_text,
                        );
                        pen::wrapped(
                            ui,
                            format!("Found      {found}"),
                            theme.mono(11.0),
                            theme.error_text,
                        );
                    }
                    UpdateFailure::Download(reason) => {
                        pen::text(
                            ui,
                            "The download failed",
                            theme.bold(13.0),
                            theme.error_text,
                        );
                        pen::wrapped(ui, reason.as_str(), theme.body(12.0), theme.error_text);
                    }
                    UpdateFailure::CannotInstall(reason) => {
                        pen::text(
                            ui,
                            "PenDevo cannot replace its files",
                            theme.bold(13.0),
                            theme.error_text,
                        );
                        pen::wrapped(ui, reason.as_str(), theme.body(12.0), theme.error_text);
                    }
                }
            });
            ui.add_space(14.0);
            pen::wrapped(
                ui,
                "Nothing was changed: PenDevo and everything it runs stay as they are.",
                theme.body(13.0),
                theme.ink2,
            );
        },
        |ui, ()| {
            if ui.add(PenButton::primary("Try again")).clicked() {
                again = true;
            }
            if ui.add(PenButton::new("Close")).clicked() {
                close = true;
            }
        },
    );
    if again {
        core.send(Command::InstallUpdate(install.version.clone()));
    }
    if close || closed {
        core.send(Command::DismissUpdateFailure);
        dialogs::close(state);
    }
}

/// Draws the notice after a rollback (4.2e): the new version did not start, PenDevo went back,
/// why, and Skip this version.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state; OK and Skip mark the notice as answered for the session.
/// * `core` - for Skip this version.
/// * `rolled_back` - what happened.
pub fn show_rolled_back(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    core: &CoreHandle,
    rolled_back: &RolledBack,
) {
    let theme = theme();
    let mut ok = false;
    let mut skip = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "update-rolled-back",
        "The update did not start",
        WIDTH,
        &mut (),
        |ui, ()| {
            dialogs::paragraph(
                ui,
                &[
                    ("PenDevo ", Part::Plain),
                    (rolled_back.failed.as_str(), Part::Bold),
                    (" did not start, so PenDevo went back to ", Part::Plain),
                    (rolled_back.restored.as_str(), Part::Bold),
                    (
                        " by itself. Projects, databases and settings were not changed, and what ran before the update was started again.",
                        Part::Plain,
                    ),
                ],
                13.0,
                theme.ink,
                theme.ink,
            );
            ui.add_space(14.0);
            pen::text(ui, "Why", theme.bold(13.0), theme.ink);
            ui.add_space(6.0);
            pen::subtle_box(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                pen::wrapped(
                    ui,
                    rolled_back.reason.as_str(),
                    theme.mono(12.0),
                    theme.ink2,
                );
            });
            ui.add_space(14.0);
            pen::wrapped(
                ui,
                format!(
                    "The next check offers {} again, unless you skip it.",
                    rolled_back.failed
                ),
                theme.body(12.0),
                theme.muted,
            );
        },
        |ui, ()| {
            if ui.add(PenButton::primary("OK")).clicked() {
                ok = true;
            }
            if ui.add(PenButton::new("Skip this version")).clicked() {
                skip = true;
            }
        },
    );
    if skip {
        core.send(Command::SkipUpdate(rolled_back.failed.clone()));
    }
    if ok || skip || closed {
        state.rollback_answered = true;
        dialogs::close(state);
    }
}
