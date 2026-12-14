// 1.3f, 1.3v, 1.3vb: the Behaviour tab of the project page (1.3v and 1.3vb: the Live reload row).

//! The Behaviour tab (spec: Project settings → Behaviour and Run in a terminal window): where
//! app processes run, the terminal window, what happens after a crash and when PenDevo opens.

use eframe::egui::{self, CornerRadius, Margin, Ui};
use pendevo_core::api::{
    Command, CoreHandle, LiveHint, LiveState, LiveView, ProjectView, Snapshot, WatchScriptOffer,
};
use pendevo_core::project::{ProjectId, RunIn};

use crate::app::UiState;
use crate::ui::pages::project::form::{self, BEHAVIOUR_ROW, RowStatus};
use crate::ui::pages::project::{changes, is_changed};
use crate::ui::pen::{self, DotStyle, Segment};
use crate::ui::theme::theme;

/// Draws the Behaviour tab.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `snapshot` - for the terminal from Settings.
/// * `core` - receives the command of the watch script bar.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    view: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let theme = theme();
    // Only a PHP project has a live view, and so the Live reload row (design updates BX 4).
    let subtitle = if view.live.is_some() {
        "Live reload, how the app processes run and when the project starts."
    } else {
        "How the app processes run and when the project starts."
    };
    form::title(ui, "Behaviour", subtitle);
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
    let status_of_any = |names: &[&str]| {
        if names.iter().any(|name| is_changed(&current, name)) {
            RowStatus::Changed("Undo")
        } else {
            RowStatus::None
        }
    };
    let behaviour = &mut draft.behaviour;
    let fields = &mut page.fields;
    let app_name = view
        .framework
        .clone()
        .unwrap_or_else(|| "Dev server".to_owned());
    let mut undo: Option<&'static str> = None;
    form::card(ui, |ui| {
        if let Some(live) = &view.live
            && form::row(
                ui,
                BEHAVIOUR_ROW,
                true,
                "Live reload",
                status_of_any(&["live_reload", "live_skip_paths"]),
                |ui| {
                    let skip_text = fields
                        .entry("live_skip_paths")
                        .or_insert_with(|| behaviour.live_skip_paths.join(", "));
                    live_reload_content(
                        ui,
                        &mut behaviour.live_reload,
                        (&mut behaviour.live_skip_paths, skip_text),
                        saved.behaviour.live_reload,
                        live,
                        &view.project.name,
                        core,
                    )
                },
            )
        {
            undo = Some("live_reload");
        }
        if form::row(
            ui,
            BEHAVIOUR_ROW,
            view.live.is_none(),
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
        Some("live_reload") => {
            behaviour.live_reload = old.live_reload;
            behaviour.live_skip_paths = old.live_skip_paths.clone();
            fields.remove("live_skip_paths");
        }
        _ => {}
    }
}

/// The colour of the dot before the status line of the Live reload row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveDot {
    /// A page is connected: the folder is watched and changes reach it.
    Green,
    /// Nothing wrong, nothing happening yet.
    Grey,
    /// The Web proxy is not running, so pages get no live reload.
    Amber,
}

/// Returns the status line under the Live reload switch (design updates BX 4): what the saved
/// setting does now, or what saving will do while the switch differs from the saved setting.
///
/// * `saved_on` - the saved setting.
/// * `draft_on` - the switch as it is now.
/// * `live` - the live view of the project.
///
/// Returns the dot and the text, or `None` when there is no line.
fn status_line(saved_on: bool, draft_on: bool, live: &LiveView) -> Option<(LiveDot, &'static str)> {
    if saved_on != draft_on {
        return if draft_on {
            Some((LiveDot::Grey, "Starts watching the folder when you save"))
        } else {
            None
        };
    }
    if !saved_on {
        return None;
    }
    match live.state {
        LiveState::Off => None,
        LiveState::Waiting => Some((LiveDot::Grey, "Starts when the project runs")),
        LiveState::NoProxy => Some((
            LiveDot::Amber,
            "The Web proxy is not running, so pages get no live reload",
        )),
        LiveState::Watching => {
            if live.is_connected() {
                Some((
                    LiveDot::Green,
                    "Watching the folder · connected to a browser",
                ))
            } else {
                Some((LiveDot::Grey, "Watching the folder · no page open yet"))
            }
        }
    }
}

/// Draws the middle column of the Live reload row: the switch, the status line, the note and
/// the hint boxes.
///
/// * `ui` - the row's middle column.
/// * `switch_on` - the switch in the draft, changed by a click.
/// * `skip_paths` - the skipped paths in the draft and the text being typed for them.
/// * `saved_on` - the saved setting.
/// * `live` - the live view of the project.
/// * `project` - the project, for the watch script bar.
/// * `core` - receives the command of the watch script bar.
fn live_reload_content(
    ui: &mut Ui,
    switch_on: &mut bool,
    skip_paths: (&mut Vec<String>, &mut String),
    saved_on: bool,
    live: &LiveView,
    project: &ProjectId,
    core: &CoreHandle,
) {
    let theme = theme();
    // The lines of this row are as high as their content, not as high as a control.
    ui.spacing_mut().interact_size.y = 16.0;
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if pen::switch(ui, *switch_on, true, "Live reload").clicked() {
            *switch_on = !*switch_on;
        }
        pen::text(
            ui,
            "Reload the open pages when files change",
            theme.body(13.0),
            theme.ink,
        );
    });
    if let Some((dot, text)) = status_line(saved_on, *switch_on, live) {
        let color = match dot {
            LiveDot::Green => theme.ok,
            LiveDot::Grey => theme.disabled,
            LiveDot::Amber => theme.warn,
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            pen::status_dot(ui, 8.0, color, DotStyle::Filled);
            pen::text(ui, text, theme.body(12.0), theme.ink2);
        });
    }
    form::note_with_code(
        ui,
        &[
            ("A changed ", false),
            (".css", true),
            (" file swaps in without a reload; a changed ", false),
            (".php", true),
            (", ", false),
            (".js", true),
            (", ", false),
            (".twig", true),
            (", ", false),
            (".html", true),
            (" or ", false),
            (".ini", true),
            (
                " file reloads the page. Only on this project's own domains, never through a share.",
                false,
            ),
        ],
    );
    if *switch_on {
        skip_paths_field(ui, skip_paths.0, skip_paths.1);
        if let Some(offer) = &live.watch_script {
            watch_script_bar(ui, offer, project, core);
        }
        for hint in &live.hints {
            live_hint_box(ui, hint);
        }
    }
}

/// Splits the text of the skipped paths field on commas: each entry trimmed, empty ones dropped.
/// The core checks the entries when the project is saved.
///
/// * `text` - what was typed.
///
/// Returns the entries in order.
fn split_skip_paths(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Draws the "No live reload on these paths" label, its input and its hint (1.3v, 1.3vb).
///
/// * `ui` - the row's middle column.
/// * `paths` - the skipped paths in the draft, set from `text` when it is edited.
/// * `text` - the text of the input.
fn skip_paths_field(ui: &mut Ui, paths: &mut Vec<String>, text: &mut String) {
    let theme = theme();
    ui.add_space(2.0);
    pen::text(
        ui,
        "No live reload on these paths",
        theme.body(13.0),
        theme.ink,
    );
    let width = ui.available_width();
    if form::text_field(
        ui,
        "No live reload on these paths",
        text,
        width,
        true,
        false,
    )
    .changed()
    {
        *paths = split_skip_paths(text);
    }
    form::note_with_code(
        ui,
        &[
            (
                "Pages whose path starts with one of these get no live reload, so an admin page never \
                 reloads while you fill in a form. Separate with commas; add your own admin path, such as ",
                false,
            ),
            ("/admin", true),
            (".", false),
        ],
    );
}

/// Returns the text of the blue watch script bar (design updates BX 5) as (text, mono) pieces.
///
/// * `offer` - the watch script found in `package.json`.
/// * `project` - the project's name.
fn watch_bar_parts(offer: &WatchScriptOffer, project: &str) -> Vec<(String, bool)> {
    let mut parts = vec![
        (
            format!("package.json has a {} script. Add ", offer.script),
            false,
        ),
        (offer.command.clone(), true),
        (
            format!(" to On start, so your CSS is built while {project} runs."),
            false,
        ),
    ];
    if !offer.has_node {
        parts.push((
            " Pick a Node.js version on the Runtime tab first.".to_owned(),
            false,
        ));
    }
    parts
}

/// Draws the blue watch script bar of the Live reload row (1.3v): what `package.json` offers
/// and, when the project has a Node.js version, the button that adds it to On start.
///
/// * `ui` - the row's middle column.
/// * `offer` - the watch script found in `package.json`.
/// * `project` - the project.
/// * `core` - receives the command of the button.
fn watch_script_bar(ui: &mut Ui, offer: &WatchScriptOffer, project: &ProjectId, core: &CoreHandle) {
    let theme = theme();
    let parts = watch_bar_parts(offer, project.as_str());
    let spans: Vec<(&str, egui::FontId, egui::Color32)> = parts
        .iter()
        .map(|(text, mono)| {
            let font = if *mono {
                theme.mono(12.0)
            } else {
                theme.body(12.0)
            };
            (text.as_str(), font, theme.primary_dark)
        })
        .collect();
    let mut add = false;
    egui::Frame::new()
        .fill(theme.primary_tint)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let label = if offer.has_node {
                Some("Add to On start")
            } else {
                None
            };
            add = pen::text_beside_button(ui, &spans, label);
        });
    if add {
        core.send(Command::AddWatchScript(project.clone()));
    }
}

/// Draws one amber hint box of the Live reload row (1.3vb): the bold title, then its text with
/// folder names in mono.
///
/// * `ui` - where to draw.
/// * `hint` - the hint.
fn live_hint_box(ui: &mut Ui, hint: &LiveHint) {
    let parts: Vec<(&str, bool)> = hint
        .text
        .iter()
        .map(|piece| (piece.text.as_str(), piece.code))
        .collect();
    form::warning(ui, hint.title.as_str(), &parts);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A live view in a state, with some pages connected.
    fn view_of(state: LiveState, connected: usize) -> LiveView {
        LiveView {
            state,
            connected,
            hints: Vec::new(),
            watch_script: None,
        }
    }

    #[test]
    fn the_skipped_paths_text_is_split_on_commas() {
        assert_eq!(
            split_skip_paths(" /wp-admin ,/wp-login.php,, "),
            ["/wp-admin", "/wp-login.php"]
        );
        assert!(split_skip_paths("  ").is_empty());
    }

    #[test]
    fn the_watch_bar_names_the_script_the_command_and_the_project() {
        let offer = WatchScriptOffer {
            script: "dev".to_owned(),
            command: "pnpm dev".to_owned(),
            has_node: true,
        };
        let parts = watch_bar_parts(&offer, "blog-wp");
        let text: String = parts.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(
            text,
            "package.json has a dev script. Add pnpm dev to On start, so your CSS is built while \
             blog-wp runs."
        );
        let code: Vec<&str> = parts
            .iter()
            .filter(|(_, mono)| *mono)
            .map(|(text, _)| text.as_str())
            .collect();
        assert_eq!(code, ["pnpm dev"]);
    }

    #[test]
    fn a_project_without_node_is_told_to_pick_a_version_first() {
        let offer = WatchScriptOffer {
            script: "watch".to_owned(),
            command: "npm run watch".to_owned(),
            has_node: false,
        };
        let text: String = watch_bar_parts(&offer, "blog-wp")
            .iter()
            .map(|(text, _)| text.as_str())
            .collect();
        assert!(
            text.ends_with("while blog-wp runs. Pick a Node.js version on the Runtime tab first.")
        );
    }

    #[test]
    fn the_saved_setting_picks_the_status_line() {
        let cases = [
            (
                LiveState::Watching,
                1,
                Some((
                    LiveDot::Green,
                    "Watching the folder · connected to a browser",
                )),
            ),
            (
                LiveState::Watching,
                0,
                Some((LiveDot::Grey, "Watching the folder · no page open yet")),
            ),
            (
                LiveState::Waiting,
                0,
                Some((LiveDot::Grey, "Starts when the project runs")),
            ),
            (
                LiveState::NoProxy,
                0,
                Some((
                    LiveDot::Amber,
                    "The Web proxy is not running, so pages get no live reload",
                )),
            ),
        ];
        for (state, connected, expected) in cases {
            assert_eq!(
                status_line(true, true, &view_of(state, connected)),
                expected,
                "{state:?}"
            );
        }
    }

    #[test]
    fn off_and_saved_has_no_status_line() {
        assert_eq!(status_line(false, false, &view_of(LiveState::Off, 0)), None);
    }

    #[test]
    fn a_switch_that_differs_from_the_saved_setting_says_what_saving_does() {
        assert_eq!(
            status_line(false, true, &view_of(LiveState::Off, 0)),
            Some((LiveDot::Grey, "Starts watching the folder when you save"))
        );
        // Switched off but not saved: nothing, even while pages are connected.
        assert_eq!(
            status_line(true, false, &view_of(LiveState::Watching, 2)),
            None
        );
    }
}
