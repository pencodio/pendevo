// The Quit PenDevo question when projects or services still run (no design screen; design
// updates R).

//! Asked when the window is closed while projects or services other than the Web proxy run
//! and Settings › General › When the window is closed is Ask each time. Stop all and quit
//! stops them (MySQL gracefully) and then closes PenDevo; Keep running in tray hides the
//! window and leaves everything running; Cancel keeps the window open. "Don't ask again"
//! saves the choice as the setting. With nothing running PenDevo closes at once.

use eframe::egui::{self, Rect};
use pendevo_core::api::{CloudflareTask, Command, CoreHandle, ProjectStatus, Snapshot, TaskState};
use pendevo_core::settings::CloseAction;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// The height the dialog needs around the list: title, text, buttons and margins.
const LIST_ROOM: f32 = 260.0;
/// The list always shows at least this much, about four lines.
const LIST_MIN_HEIGHT: f32 = 80.0;
/// A taller list scrolls.
const LIST_MAX_HEIGHT: f32 = 240.0;

/// What the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Stop everything and close PenDevo.
    Quit,
    /// Hide the window and keep everything running in the tray.
    Tray,
    /// Keep PenDevo open.
    Stay,
}

/// Saves the answer as the setting when "Don't ask again" is ticked.
///
/// * `state` - the UI state with the tick and the Settings draft.
/// * `snapshot` - the saved settings.
/// * `core` - for saving.
/// * `action` - what the answer stands for.
pub fn remember(state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle, action: CloseAction) {
    if !state.quit_dont_ask {
        return;
    }
    state.quit_dont_ask = false;
    let mut settings = snapshot.settings.clone();
    settings.close_action = action;
    core.send(Command::SaveSettings(Box::new(settings)));
    // An open Settings draft would otherwise put the old choice back on its next Save.
    if let Some(form) = &mut state.settings.form {
        form.settings.close_action = action;
    }
}

/// Returns what closing PenDevo would stop: running projects first, then database
/// instances, Mailpit and the running tasks, which closing cancels. The Web proxy is left out:
/// it stops with PenDevo without asking.
///
/// * `snapshot` - the latest snapshot.
///
/// Returns one line per project, service or task, for example "shop-api", "MySQL 8.4 · :3307"
/// or "Installing MySQL 8.4.13 · cancelled on quit".
pub fn running_items(snapshot: &Snapshot) -> Vec<String> {
    let mut items = Vec::new();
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
                "{} · cancelled on quit",
                format::task_title(&task.kind)
            ));
        }
    }
    if let Some(line) = https_line(snapshot) {
        items.push(line);
    }
    if let Some(line) = cloudflare_line(snapshot) {
        items.push(line);
    }
    items
}

/// Returns the line of a Cloudflare Disconnect that still deletes the tunnel, which the
/// closing waits for: "Disconnecting Cloudflare: deleting the tunnel…".
///
/// * `snapshot` - the latest snapshot.
///
/// Returns the line, or `None` when no Disconnect runs.
pub fn cloudflare_line(snapshot: &Snapshot) -> Option<String> {
    if snapshot.cloudflare.task != Some(CloudflareTask::Disconnecting) {
        return None;
    }
    Some("Disconnecting Cloudflare: deleting the tunnel…".to_owned())
}

/// Returns the line of a Set up or Remove HTTPS that waits for Windows' trust dialog, which
/// the closing waits for: "Setting up HTTPS: waiting for Windows…".
///
/// * `snapshot` - the latest snapshot.
///
/// Returns the line, or `None` when neither runs.
pub fn https_line(snapshot: &Snapshot) -> Option<String> {
    if !snapshot.https.busy {
        return None;
    }
    // Set up only runs while Windows does not trust the CA yet; Remove usually runs on a
    // trusted one.
    let action = if snapshot.https.is_on() {
        "Removing HTTPS"
    } else {
        "Setting up HTTPS"
    };
    Some(format!("{action}: waiting for Windows…"))
}

/// Draws the question.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the latest snapshot with what still runs.
///
/// Returns the answer once the user gave one; closing the dialog counts as Stay.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
) -> Option<Answer> {
    let theme = theme();
    let items = running_items(snapshot);
    if items.is_empty() {
        // Everything stopped while the question was open: nothing is left to ask about.
        dialogs::close(state);
        return Some(Answer::Quit);
    }
    let mut answer = None;
    let tray = state.tray_available;
    let mut dont_ask = state.quit_dont_ask;
    let text = if tray {
        "These are still running. Quitting stops them first; MySQL may take a few seconds to \
         shut down. In the tray they keep running."
    } else {
        "These are still running. Quitting stops them first; MySQL may take a few seconds to \
         shut down."
    };
    let closed = dialogs::frame(
        ctx,
        page,
        "confirm-quit",
        "Quit PenDevo?",
        540.0,
        &mut dont_ask,
        |ui, dont_ask| {
            dialogs::paragraph(ui, &[(text, Part::Plain)], 13.0, theme.ink, theme.ink);
            ui.add_space(8.0);
            // A long list scrolls, so the dialog and its buttons stay inside the window.
            let list_height = (page.height() - LIST_ROOM).clamp(LIST_MIN_HEIGHT, LIST_MAX_HEIGHT);
            egui::ScrollArea::vertical()
                .id_salt("confirm-quit-list")
                .max_height(list_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for item in &items {
                        dialogs::paragraph(
                            ui,
                            &[(item.as_str(), Part::Bold)],
                            13.0,
                            theme.ink2,
                            theme.ink,
                        );
                    }
                });
            if tray {
                ui.add_space(10.0);
                pen::checkbox(
                    ui,
                    dont_ask,
                    egui::RichText::new("Don't ask again (change it in Settings › General)")
                        .font(theme.body(13.0))
                        .color(theme.ink),
                    true,
                );
            }
        },
        |ui, _| {
            if ui
                .add(PenButton::new("Stop all and quit").kind(ButtonKind::Danger))
                .clicked()
            {
                answer = Some(Answer::Quit);
            }
            if tray && ui.add(PenButton::new("Keep running in tray")).clicked() {
                answer = Some(Answer::Tray);
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                answer = Some(Answer::Stay);
            }
        },
    );
    state.quit_dont_ask = dont_ask;
    if closed && answer.is_none() {
        answer = Some(Answer::Stay);
    }
    if answer.is_some() {
        dialogs::close(state);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use pendevo_core::api::{Task, TaskKind};

    /// A running task (an install, a new project) counts as running, so closing asks first
    /// instead of quitting at once; a task that has ended does not.
    #[test]
    fn a_running_task_counts_as_running_and_an_ended_one_does_not() {
        let task = |id: u64, state: TaskState| Task {
            id,
            kind: TaskKind::CreateProject {
                name: "shop".to_owned(),
            },
            step: String::new(),
            done_bytes: 0,
            total_bytes: None,
            state,
        };
        let mut snapshot = Snapshot {
            tasks: vec![task(1, TaskState::Cancelled)],
            ..Snapshot::default()
        };
        assert!(running_items(&snapshot).is_empty());
        snapshot.tasks.push(task(2, TaskState::Running));
        assert_eq!(
            running_items(&snapshot),
            vec!["Creating project shop · cancelled on quit".to_owned()]
        );
    }

    /// Set up HTTPS waiting for Windows counts as running, so closing shows the closing view
    /// (which waits for it) instead of closing the window at once.
    #[test]
    fn set_up_https_counts_as_running() {
        let mut snapshot = Snapshot::default();
        assert!(running_items(&snapshot).is_empty());
        snapshot.https.busy = true;
        assert_eq!(
            running_items(&snapshot),
            vec!["Setting up HTTPS: waiting for Windows…".to_owned()]
        );
    }

    /// A Cloudflare Disconnect that still deletes the tunnel counts as running, so closing
    /// shows the closing view (which waits for it); Connect is a task and is listed as one.
    #[test]
    fn a_cloudflare_disconnect_counts_as_running() {
        let mut snapshot = Snapshot::default();
        snapshot.cloudflare.task = Some(CloudflareTask::Connecting);
        assert!(running_items(&snapshot).is_empty());
        snapshot.cloudflare.task = Some(CloudflareTask::Disconnecting);
        assert_eq!(
            running_items(&snapshot),
            vec!["Disconnecting Cloudflare: deleting the tunnel…".to_owned()]
        );
    }
}
