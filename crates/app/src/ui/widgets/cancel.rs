// 0.1b, 1.1h, 1.3h, 2.1, 3.2, 3.3c: Cancel on a task's progress, and Cancelling… after it.

//! Cancel on a running background task (design updates U). Once clicked, the link turns into a greyed
//! "Cancelling…" that cannot be clicked, until the snapshot shows the task has ended.

use std::collections::HashSet;

use eframe::egui::{self, Response, Sense, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot, TaskState};

use crate::ui::pen;
use crate::ui::theme::theme;

/// The tasks whose Cancel was clicked and that have not ended yet.
#[derive(Debug, Clone, Default)]
pub struct Cancelling {
    asked: HashSet<u64>,
}

impl Cancelling {
    /// Asks the core to cancel a task and remembers that it was asked.
    ///
    /// * `core` - for sending the command.
    /// * `task` - the task id.
    pub fn ask(&mut self, core: &CoreHandle, task: u64) {
        core.send(Command::CancelTask(task));
        self.remember(task);
    }

    /// Remembers that a task was asked to cancel, without sending anything.
    ///
    /// * `task` - the task id.
    pub fn remember(&mut self, task: u64) {
        self.asked.insert(task);
    }

    /// Returns whether Cancel was clicked for a task that still runs.
    ///
    /// * `task` - the task id.
    pub fn is_asked(&self, task: u64) -> bool {
        self.asked.contains(&task)
    }

    /// Forgets the tasks that have ended or left the snapshot.
    ///
    /// * `snapshot` - the core's latest snapshot.
    pub fn forget_ended(&mut self, snapshot: &Snapshot) {
        self.asked.retain(|id| {
            snapshot
                .tasks
                .iter()
                .any(|task| task.id == *id && task.state == TaskState::Running)
        });
    }
}

/// Draws the blue Cancel link of a running task, or the greyed "Cancelling…" once it was
/// clicked.
///
/// * `ui` - where to draw.
/// * `cancelling` - the tasks already asked to cancel.
/// * `core` - for sending the cancel.
/// * `task` - the task id.
/// * `size` - the font size.
///
/// Returns the response of the link or the greyed text.
pub fn link(
    ui: &mut Ui,
    cancelling: &mut Cancelling,
    core: &CoreHandle,
    task: u64,
    size: f32,
) -> Response {
    if cancelling.is_asked(task) {
        return greyed(ui, size);
    }
    let response = pen::link(ui, "Cancel", size);
    if response.clicked() {
        cancelling.ask(core, task);
    }
    response
}

/// Draws "Cancelling…" in the disabled colour; it cannot be clicked.
///
/// * `ui` - where to draw.
/// * `size` - the font size.
///
/// Returns the response of the text.
fn greyed(ui: &mut Ui, size: f32) -> Response {
    let theme = theme();
    let text = "Cancelling…";
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(size), theme.disabled);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, false, text));
    ui.painter().galley(rect.min, galley, theme.disabled);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use pendevo_core::api::{Task, TaskKind};
    use pendevo_core::catalog::ComponentKind;

    fn task(id: u64, state: TaskState) -> Task {
        Task {
            id,
            kind: TaskKind::Install {
                kind: ComponentKind::Nginx,
                version: "1.30.8".to_owned(),
                arch: pendevo_core::builds::Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state,
        }
    }

    #[test]
    fn a_task_is_forgotten_once_it_ends_or_leaves_the_snapshot() {
        let mut cancelling = Cancelling::default();
        cancelling.remember(1);
        cancelling.remember(2);
        cancelling.remember(3);
        let snapshot = Snapshot {
            tasks: vec![task(1, TaskState::Running), task(2, TaskState::Cancelled)],
            ..Snapshot::default()
        };
        cancelling.forget_ended(&snapshot);
        assert!(cancelling.is_asked(1));
        assert!(!cancelling.is_asked(2));
        assert!(!cancelling.is_asked(3));
    }
}
