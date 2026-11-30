// 1.3f: the Behaviour tab of the project page.

//! The Behaviour tab (spec: Project settings → Behaviour and Run in a terminal window): where
//! app processes run, the terminal window, what happens after a crash and when PenDevo opens.

use eframe::egui::Ui;
use pendevo_core::api::{ProjectView, Snapshot};
use pendevo_core::project::RunIn;

use crate::app::UiState;
use crate::ui::pages::project::form::{self, BEHAVIOUR_ROW, RowStatus};
use crate::ui::pages::project::{changes, is_changed};
use crate::ui::pen::{self, Segment};
use crate::ui::theme::theme;

/// Draws the Behaviour tab.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `snapshot` - for the terminal from Settings.
pub fn show(ui: &mut Ui, state: &mut UiState, view: &ProjectView, snapshot: &Snapshot) {
    let theme = theme();
    form::title(
        ui,
        "Behaviour",
        "How the app processes run and when the project starts.",
    );
    let page = &mut state.project;
    let (Some(saved), Some(draft)) = (page.saved.clone(), page.draft.as_mut()) else {
        return;
    };
    let current = changes(&saved, draft);
    let status_of = |field: &str| {
        if is_changed(&current, field) {
            RowStatus::Changed("Undo")
        } else {
            RowStatus::None
        }
    };
    let behaviour = &mut draft.behaviour;
    let app_name = view
        .framework
        .clone()
        .unwrap_or_else(|| "Dev server".to_owned());
    let mut undo: Option<&'static str> = None;
    form::card(ui, |ui| {
        if form::row(
            ui,
            BEHAVIOUR_ROW,
            true,
            "Run app processes in",
            status_of("run_in"),
            |ui| {
                let mut index = match behaviour.run_in {
                    RunIn::Logs => 0,
                    RunIn::TerminalWindow => 1,
                };
                let segments = [
                    Segment::new("PenDevo (logs)"),
                    Segment::new("Terminal window"),
                ];
                if pen::segmented(ui, &mut index, &segments, 30.0, 13.0) {
                    behaviour.run_in = if index == 0 {
                        RunIn::Logs
                    } else {
                        RunIn::TerminalWindow
                    };
                    if behaviour.run_in == RunIn::TerminalWindow {
                        behaviour.restart_on_crash = false;
                    }
                }
                if behaviour.run_in == RunIn::TerminalWindow {
                    let shortcuts = format!("A real terminal: {app_name} shortcuts (");
                    form::note_with_code(
                        ui,
                        &[
                            (shortcuts.as_str(), false),
                            ("r", true),
                            (", ", false),
                            ("o", true),
                            (", ", false),
                            ("h", true),
                            (
                                "), prompts and Ctrl+C work. PenDevo still starts, stops and watches the process, \
                             but keeps no log of it. Install steps still run in PenDevo first. Web servers \
                             and php-cgi always run in the background.",
                                false,
                            ),
                        ],
                    );
                } else {
                    form::note(
                        ui,
                        "PenDevo keeps the output in the Logs tab and can restart the process after a crash.",
                    );
                }
            },
        ) {
            undo = Some("run_in");
        }
        if form::row(
            ui,
            BEHAVIOUR_ROW,
            false,
            "Window",
            status_of("keep_window_open"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    pen::chip(ui, &snapshot.auto_terminal);
                    pen::text(
                        ui,
                        "from Settings → Terminal",
                        theme.body(12.0),
                        theme.muted,
                    );
                });
                let enabled = behaviour.run_in == RunIn::TerminalWindow;
                pen::checkbox(
                    ui,
                    &mut behaviour.keep_window_open,
                    "Keep the window open after the app exits, so the error stays readable",
                    enabled,
                );
            },
        ) {
            undo = Some("keep_window_open");
        }
        let terminal_now = behaviour.run_in == RunIn::TerminalWindow;
        if form::row(
            ui,
            BEHAVIOUR_ROW,
            false,
            "After a crash",
            status_of("restart_on_crash"),
            |ui| {
                pen::checkbox(
                    ui,
                    &mut behaviour.restart_on_crash,
                    "Restart automatically",
                    !terminal_now,
                );
                if terminal_now {
                    form::note(
                        ui,
                        "Not available in Terminal window mode: the window stays open on the error instead.",
                    );
                } else {
                    form::note(
                        ui,
                        "At most 3 restarts a minute; after that the app stays crashed and waits for you.",
                    );
                }
            },
        ) {
            undo = Some("restart_on_crash");
        }
        if form::row(
            ui,
            BEHAVIOUR_ROW,
            false,
            "When PenDevo opens",
            status_of("start_on_open"),
            |ui| {
                pen::checkbox(ui, &mut behaviour.start_on_open, "Start this project", true);
                if terminal_now {
                    form::note(ui, "In Terminal window mode this opens its window too.");
                }
            },
        ) {
            undo = Some("start_on_open");
        }
    });
    let old = &saved.behaviour;
    match undo {
        Some("run_in") => {
            behaviour.run_in = old.run_in;
            behaviour.restart_on_crash = old.restart_on_crash;
        }
        Some("keep_window_open") => behaviour.keep_window_open = old.keep_window_open,
        Some("restart_on_crash") => behaviour.restart_on_crash = old.restart_on_crash,
        Some("start_on_open") => behaviour.start_on_open = old.start_on_open,
        _ => {}
    }
}
