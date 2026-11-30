// 1.1 to 4.1: picks the page to draw.

//! The pages right of the sidebar.

pub mod databases;
pub mod project;
pub mod projects;

use eframe::egui::{self, Margin, Ui};
use pendevo_core::api::{CoreHandle, Snapshot};

use crate::app::{Page, UiState};
use crate::ui::theme::theme;

/// Draws the current page.
///
/// * `ui` - the central panel's ui.
/// * `state` - the UI state.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let title = match &state.page {
        Page::Projects => {
            projects::list::show(ui, state, snapshot, core);
            return;
        }
        Page::Project(name, tab) => {
            let (name, tab) = (name.clone(), *tab);
            project::show(ui, state, snapshot, core, &name, tab);
            return;
        }
        Page::Databases => {
            databases::show(ui, state, snapshot, core);
            return;
        }
        Page::Services => "Services".to_owned(),
        Page::Components => "Components".to_owned(),
        Page::Settings => "Settings".to_owned(),
    };
    // Pages not built yet show their title only.
    let theme = theme();
    egui::Frame::new()
        .inner_margin(Margin {
            left: 32,
            right: 32,
            top: 24,
            bottom: 16,
        })
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(title)
                    .font(theme.hand(32.0))
                    .color(theme.ink),
            );
        });
}
