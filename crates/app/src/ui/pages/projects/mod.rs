// 1.1 to 1.1k: the Projects screen.

//! The Projects screen: header, Services strip, toolbar, the project list and its footer
//! (spec: MVP features → Filter, search and sort; UI rules 15 and 16).

pub mod filter;
pub mod first_run;
pub mod list;
pub mod loading;
pub mod open_link;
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
    /// PenDevo is opening, so its first full snapshot decides which rows stay closed (see
    /// [`ProjectsState::note_snapshot`]). Set when the app's window is created (see
    /// [`ProjectsState::note_opening`]) or when a loading snapshot is seen; the design previews
    /// and tests that start from a full snapshot leave it off, so their rows open as before.
    pub opening: bool,
    /// The first full snapshot after loading has been looked at.
    pub opened: bool,
    /// Projects that did not start with PenDevo but would open by themselves when it opened,
    /// with the status and warning they had then. Their rows stay closed until that changes.
    pub closed_at_open: HashMap<ProjectId, (ProjectStatus, bool)>,
    /// The Filter popup is open.
    pub filter_open: bool,
    /// The popup of a shared project's Copy link, while it is open (1.1r).
    pub share_qr: Option<crate::ui::widgets::share_qr::OpenShareQr>,
    /// The project whose ··· menu is open.
    pub menu: Option<ProjectId>,
    /// A row drawn as hovered without a pointer (design preview only).
    pub preview_hover: Option<ProjectId>,
    /// The row whose terminal icon shows its tooltip without a pointer (design preview only).
    pub preview_terminal_tip: Option<ProjectId>,
    /// The row whose needs-a-look mark shows its tooltip without a pointer (design preview
    /// only).
    pub preview_problem_tip: Option<ProjectId>,
    /// The row whose New tag shows its tooltip without a pointer (design preview only).
    pub preview_new_tip: Option<ProjectId>,
    /// The project whose Start, Restart (Crashed) or Open (Starting row) shows as hovered with
    /// its tooltip, in its row or its page header (design preview only, 1.1v, 1.1x, 1.1y,
    /// 1.3r, 1.3u).
    pub preview_start_tip: Option<ProjectId>,
    /// The project whose domain shows as a hovered link with its tooltip, in its row or its
    /// page header (design preview only, 1.1w, 1.3s, 1.3t).
    pub preview_domain_tip: Option<ProjectId>,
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
        core.send(Command::SaveSettings(pendevo_core::api::Save::new(
            settings,
            Some(snapshot.settings.clone()),
        )));
    }

    /// Notes that PenDevo is opening: the first snapshot the window reads decides which rows
    /// stay closed, even when the engine already published its full snapshot before that frame
    /// (a fast start shows no loading snapshot at all).
    pub fn note_opening(&mut self) {
        self.opening = true;
    }

    /// Looks at each snapshot to find the moment PenDevo has opened. When the first full
    /// snapshot follows the loading ones, only the rows of projects that start with PenDevo
    /// (Starting, or Crashed because that start failed) may open by themselves; every other
    /// row stays closed, even with a warning or Not set up, until its state changes.
    ///
    /// * `snapshot` - the core's latest snapshot.
    pub fn note_snapshot(&mut self, snapshot: &Snapshot) {
        if snapshot.loading.is_some() {
            self.opening = true;
            return;
        }
        if !self.opening || self.opened {
            return;
        }
        self.opened = true;
        for project in &snapshot.projects {
            let started_with_pendevo = matches!(
                project.status,
                ProjectStatus::Starting | ProjectStatus::Crashed
            );
            if !started_with_pendevo && opens_by_itself(project) {
                self.closed_at_open
                    .insert(project.project.name.clone(), opening_state(project));
            }
        }
    }

    /// Returns whether a row is open. A row that opens by itself, for example while its
    /// project starts, is remembered as open, so it does not close again once the project runs.
    ///
    /// * `project` - the project.
    pub fn is_open(&mut self, project: &ProjectView) -> bool {
        if let Some(open) = self.open_rows.get(&project.project.name) {
            return *open;
        }
        if let Some(state) = self.closed_at_open.get(&project.project.name) {
            if *state == opening_state(project) {
                return false;
            }
            self.closed_at_open.remove(&project.project.name);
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

/// Returns the status and whether there is a warning, the state that makes a row open by
/// itself.
///
/// * `project` - the project.
fn opening_state(project: &ProjectView) -> (ProjectStatus, bool) {
    (project.status, project.warning.is_some())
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

#[cfg(test)]
mod tests {
    use super::*;
    use pendevo_core::api::{ProjectWarning, StartProgress};
    use pendevo_core::ports::Port;

    /// Returns a full snapshot with three of the fixture projects, set to the given statuses.
    ///
    /// * `statuses` - the status of each project, in order.
    ///
    /// Returns the snapshot.
    fn snapshot(statuses: &[ProjectStatus]) -> Snapshot {
        let mut snapshot = crate::dev::fixtures::snapshot("1.1");
        snapshot.projects.truncate(statuses.len());
        assert_eq!(
            snapshot.projects.len(),
            statuses.len(),
            "enough fixture projects"
        );
        for (project, status) in snapshot.projects.iter_mut().zip(statuses) {
            project.status = *status;
            project.warning = None;
            project.error = None;
        }
        snapshot
    }

    /// Returns a loading snapshot, as the engine publishes before its first full one.
    fn loading() -> Snapshot {
        Snapshot {
            loading: Some(StartProgress::default()),
            ..Snapshot::default()
        }
    }

    /// Opens PenDevo: a loading snapshot, then the given full one.
    ///
    /// * `first` - the first full snapshot.
    ///
    /// Returns the state after it.
    fn open_with(first: &Snapshot) -> ProjectsState {
        let mut state = ProjectsState::default();
        state.note_snapshot(&loading());
        state.note_snapshot(first);
        state
    }

    #[test]
    fn a_project_not_started_with_pendevo_stays_closed_at_open() {
        let mut first = snapshot(&[ProjectStatus::InTerminal, ProjectStatus::NotSetUp]);
        first.projects[0].warning = Some(ProjectWarning::WrongPort {
            listening: Port(5173),
            expected: Port(3005),
        });
        let mut state = open_with(&first);
        for project in &first.projects {
            assert!(!state.is_open(project), "{} opened", project.name());
        }
        // Later snapshots with the same state keep them closed.
        state.note_snapshot(&first);
        for project in &first.projects {
            assert!(!state.is_open(project), "{} opened later", project.name());
        }
    }

    #[test]
    fn a_project_that_starts_with_pendevo_opens_and_stays_open() {
        let mut current = snapshot(&[ProjectStatus::Starting, ProjectStatus::Stopped]);
        let mut state = open_with(&current);
        assert!(state.is_open(&current.projects[0]));
        assert!(!state.is_open(&current.projects[1]));
        current.projects[0].status = ProjectStatus::Running;
        state.note_snapshot(&current);
        assert!(
            state.is_open(&current.projects[0]),
            "it stays open once it runs"
        );
    }

    #[test]
    fn a_project_that_crashes_after_opening_opens() {
        let mut current = snapshot(&[ProjectStatus::Running, ProjectStatus::NotSetUp]);
        let mut state = open_with(&current);
        assert!(!state.is_open(&current.projects[0]));
        assert!(!state.is_open(&current.projects[1]));
        current.projects[0].status = ProjectStatus::Crashed;
        state.note_snapshot(&current);
        assert!(
            state.is_open(&current.projects[0]),
            "a crash after opening opens the row"
        );
        assert!(!state.is_open(&current.projects[1]));
    }

    #[test]
    fn a_held_project_opens_once_its_state_changes() {
        let mut current = snapshot(&[ProjectStatus::NotSetUp]);
        let mut state = open_with(&current);
        assert!(!state.is_open(&current.projects[0]));
        current.projects[0].status = ProjectStatus::Starting;
        assert!(
            state.is_open(&current.projects[0]),
            "a start after opening opens the row"
        );
    }

    /// Opens PenDevo after a fast start: the first snapshot the window reads is already full.
    ///
    /// * `first` - the first full snapshot.
    ///
    /// Returns the state after it.
    fn open_fast_with(first: &Snapshot) -> ProjectsState {
        let mut state = ProjectsState::default();
        state.note_opening();
        state.note_snapshot(first);
        state
    }

    #[test]
    fn after_a_fast_start_a_project_not_started_with_pendevo_stays_closed() {
        let mut first = snapshot(&[
            ProjectStatus::NotSetUp,
            ProjectStatus::InTerminal,
            ProjectStatus::Running,
        ]);
        first.projects[2].warning = Some(ProjectWarning::WrongPort {
            listening: Port(5173),
            expected: Port(3005),
        });
        let mut state = open_fast_with(&first);
        for project in &first.projects {
            assert!(!state.is_open(project), "{} opened", project.name());
        }
        state.note_snapshot(&first);
        for project in &first.projects {
            assert!(!state.is_open(project), "{} opened later", project.name());
        }
    }

    #[test]
    fn after_a_fast_start_a_project_that_starts_with_pendevo_opens() {
        let mut current = snapshot(&[
            ProjectStatus::Starting,
            ProjectStatus::Crashed,
            ProjectStatus::NotSetUp,
        ]);
        let mut state = open_fast_with(&current);
        assert!(state.is_open(&current.projects[0]), "a start opens its row");
        assert!(
            state.is_open(&current.projects[1]),
            "a failed start opens its row"
        );
        assert!(!state.is_open(&current.projects[2]));
        current.projects[0].status = ProjectStatus::Running;
        state.note_snapshot(&current);
        assert!(
            state.is_open(&current.projects[0]),
            "it stays open once it runs"
        );
    }

    #[test]
    fn after_a_fast_start_a_later_change_opens_the_row() {
        let mut current = snapshot(&[ProjectStatus::NotSetUp, ProjectStatus::Running]);
        let mut state = open_fast_with(&current);
        assert!(!state.is_open(&current.projects[0]));
        assert!(!state.is_open(&current.projects[1]));
        current.projects[0].status = ProjectStatus::Starting;
        current.projects[1].status = ProjectStatus::Crashed;
        state.note_snapshot(&current);
        assert!(state.is_open(&current.projects[0]), "a later start opens");
        assert!(state.is_open(&current.projects[1]), "a later crash opens");
    }

    #[test]
    fn a_loading_snapshot_after_a_fast_start_changes_nothing() {
        let current = snapshot(&[ProjectStatus::NotSetUp]);
        let mut state = ProjectsState::default();
        state.note_opening();
        state.note_snapshot(&loading());
        state.note_snapshot(&current);
        assert!(!state.is_open(&current.projects[0]));
    }

    #[test]
    fn without_a_loading_snapshot_rows_open_as_before() {
        let current = snapshot(&[ProjectStatus::NotSetUp]);
        let mut state = ProjectsState::default();
        state.note_snapshot(&current);
        assert!(state.is_open(&current.projects[0]));
    }
}
