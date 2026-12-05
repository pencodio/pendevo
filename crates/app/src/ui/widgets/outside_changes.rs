// 1.3k, 2.8d, 4.1e: the band for settings changed outside an open edit.

//! The band at the top of a page or dialog with unsaved edits when its settings were changed
//! somewhere else (the pendevo command, the tray, another page): each changed setting with
//! its old and new value, then Keep my edits and Load the new values (roadmap 22.12).

use eframe::egui::{Margin, Ui};

use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Below this width the buttons go under the list of changes instead of on its right.
const NARROW: f32 = 640.0;

/// One setting changed outside the open edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideChange {
    /// The setting's name, with its tab first where the page has tabs ("PHP › memory_limit").
    pub setting: String,
    /// The value when the page or dialog was opened.
    pub old: String,
    /// The value it has now.
    pub new: String,
}

impl OutsideChange {
    /// Makes a change from its three texts.
    ///
    /// * `setting` - the setting's name.
    /// * `old` - the value when the edit began.
    /// * `new` - the value now.
    ///
    /// Returns the change.
    #[cfg_attr(
        not(any(test, feature = "design-preview")),
        expect(
            dead_code,
            reason = "only the design previews make changes until step 22.12 lists real ones"
        )
    )]
    pub fn new(setting: &str, old: &str, new: &str) -> OutsideChange {
        OutsideChange {
            setting: setting.to_owned(),
            old: old.to_owned(),
            new: new.to_owned(),
        }
    }
}

/// What the user picked in the band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The band goes; Save then writes the edited version.
    KeepMyEdits,
    /// Every setting is read again and the unsaved edits are dropped.
    LoadTheNewValues,
}

/// Draws the band. Nothing is drawn when there are no changes.
///
/// * `ui` - where to draw; the band takes the whole width.
/// * `changes` - the settings changed outside, in the order the page shows them.
///
/// Returns the button the user clicked, if any.
pub fn show(ui: &mut Ui, changes: &[OutsideChange]) -> Option<Choice> {
    if changes.is_empty() {
        return None;
    }
    let mut choice = None;
    let narrow = ui.available_width() < NARROW;
    pen::warn_box(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if narrow {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                lines(ui, changes);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    choice = buttons(ui, false);
                });
            });
        } else {
            pen::text_and_buttons(
                ui,
                |ui| choice = buttons(ui, true),
                |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        lines(ui, changes);
                    });
                },
            );
        }
    });
    choice
}

/// Draws the title and one line per changed setting.
///
/// * `ui` - a top-down ui.
/// * `changes` - the changes.
fn lines(ui: &mut Ui, changes: &[OutsideChange]) {
    let theme = theme();
    pen::text(
        ui,
        "Changed elsewhere while you were editing",
        theme.bold(13.0),
        theme.warn_text,
    );
    ui.add_space(4.0);
    for change in changes {
        ui.add_space(2.0);
        let setting = format!("{}   ", change.setting);
        let values = format!("{} → {}", change.old, change.new);
        pen::spans(
            ui,
            &[
                (setting.as_str(), theme.body(12.0), theme.warn_text),
                (values.as_str(), theme.mono(12.0), theme.warn_text),
            ],
        );
    }
}

/// Adds the two buttons, Keep my edits first.
///
/// * `ui` - the button row.
/// * `right_to_left` - the row is laid out from the right, so the buttons are added in
///   reverse.
///
/// Returns the button clicked, if any.
fn buttons(ui: &mut Ui, right_to_left: bool) -> Option<Choice> {
    let order = if right_to_left {
        [Choice::LoadTheNewValues, Choice::KeepMyEdits]
    } else {
        [Choice::KeepMyEdits, Choice::LoadTheNewValues]
    };
    let mut picked = None;
    for choice in order {
        let label = match choice {
            Choice::KeepMyEdits => "Keep my edits",
            Choice::LoadTheNewValues => "Load the new values",
        };
        if ui
            .add(PenButton::new(label).size(ButtonSize::Small))
            .clicked()
        {
            picked = Some(choice);
        }
    }
    picked
}
