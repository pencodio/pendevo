// 1.1 to 1.1k: the Projects screen.

//! The Projects screen: header, Services strip, toolbar, the project list and its footer
//! (spec: MVP features → Filter, search and sort; UI rules 15 and 16).

pub mod filter;
pub mod first_run;
pub mod list;
pub mod loading;
pub mod row;

use std::collections::HashMap;

use pendevo_core::api::{Command, CoreHandle, ProjectStatus, ProjectView, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::project::ProjectId;
use pendevo_core::settings::ProjectsView;

/// What the Projects screen remembers for the session.
#[derive(Debug, Clone, Default)]
pub struct ProjectsState {
    /// The search box.
    pub search: String,
    /// Status tab, filters and sort; loaded from the settings on the first frame.
    pub view: ProjectsView,
    pub view_loaded: bool,
    /// Rows the user opened (`true`) or closed (`false`), and rows that opened by themselves
    /// (see [`opens_by_itself`]), which then stay open until the user closes them.
    pub open_rows: HashMap<ProjectId, bool>,
    /// The Filter popup is open.
    pub filter_open: bool,
    /// The project whose ··· menu is open.
    pub menu: Option<ProjectId>,
    /// A row drawn as hovered without a pointer (design preview only).
    pub preview_hover: Option<ProjectId>,
    /// Components the user ticked in Install the basics.
    pub basics_ticked: Vec<ComponentKind>,
    /// Rows of Install the basics whose download was cancelled (`true`) or failed (`false`)
    /// in this session. They keep the box, with Retry, until the user retries or dismisses it.
    pub basics_unfinished: Vec<(ComponentKind, bool)>,
    /// Install the basics was shown on the last frame of the Projects screen.
    pub basics_shown: bool,
    /// The cancelled or failed downloads whose rows the user dismissed: they no longer keep
    /// the box, even while their task is still in the snapshot.
    pub basics_dismissed: Vec<u64>,
}

impl ProjectsState {
    /// Loads the saved status, filters and sort once.
    ///
    /// * `snapshot` - the core's snapshot with the settings.
    pub fn load(&mut self, snapshot: &Snapshot) {
        if !self.view_loaded {
            self.view = snapshot.settings.projects_view.clone();
            self.view_loaded = true;
        }
    }

    /// Saves the status, filters and sort in the settings.
    ///
    /// * `snapshot` - the core's snapshot with the current settings.
    /// * `core` - for sending the command.
    pub fn save(&self, snapshot: &Snapshot, core: &CoreHandle) {
        let mut settings = snapshot.settings.clone();
        settings.projects_view = self.view.clone();
        core.send(Command::SaveSettings(Box::new(settings)));
    }

    /// Returns whether a row is open. A row that opens by itself, for example while its
    /// project starts, is remembered as open, so it does not close again once the project runs.
    ///
    /// * `project` - the project.
    pub fn is_open(&mut self, project: &ProjectView) -> bool {
        if let Some(open) = self.open_rows.get(&project.project.name) {
            return *open;
        }
        if opens_by_itself(project) {
            self.open_rows.insert(project.project.name.clone(), true);
            return true;
        }
        false
    }
}

/// Returns whether a row opens without a click: Crashed, Starting, Not set up, Running in
/// terminal, or any row with a warning.
///
/// * `project` - the project.
pub fn opens_by_itself(project: &ProjectView) -> bool {
    matches!(
        project.status,
        ProjectStatus::Crashed
            | ProjectStatus::Starting
            | ProjectStatus::NotSetUp
            | ProjectStatus::InTerminal
    ) || project.warning.is_some()
}

/// Returns whether a row has anything to show below it (and so a chevron).
///
/// * `project` - the project.
pub fn has_details(project: &ProjectView) -> bool {
    !project.processes.is_empty()
        || project.error.is_some()
        || project.progress.is_some()
        || project.suggestion.is_some()
        || project.warning.is_some()
        || project.terminal_process.is_some()
        || project.share.is_some()
        || project.status == ProjectStatus::NotSetUp
}
