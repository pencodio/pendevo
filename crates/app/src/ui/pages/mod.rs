// 1.1 to 5.1: picks the page to draw.

//! The pages right of the sidebar.

pub mod components;
pub mod databases;
pub mod project;
pub mod projects;
pub mod services;
pub mod settings;
pub mod terminal_path;

use eframe::egui::Ui;
use pendevo_core::api::{CoreHandle, Snapshot};

use crate::app::{Page, UiState};

/// Draws the current page.
///
/// * `ui` - the central panel's ui.
/// * `state` - the UI state.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    // A menu left open on Databases does not come back with the page.
    if !matches!(state.page, Page::Databases) {
        state.databases.close_menus();
    }
    match &state.page {
        Page::Projects => projects::list::show(ui, state, snapshot, core),
        Page::Project(name, tab) => {
            let (name, tab) = (name.clone(), *tab);
            project::show(ui, state, snapshot, core, &name, tab);
        }
        Page::Databases => databases::show(ui, state, snapshot, core),
        Page::Services => services::show(ui, state, snapshot, core),
        Page::Components => components::show(ui, state, snapshot, core),
        Page::Settings => settings::show(ui, state, snapshot, core),
        Page::TerminalPath => terminal_path::show(ui, snapshot, core),
    }
}
