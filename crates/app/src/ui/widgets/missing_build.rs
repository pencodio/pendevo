// 1.1l, 1.3i: a project whose build is missing.

//! A project whose PHP, web server, Node.js or Bun build is not in `bin` (design updates
//! D.4): the words that name it ("PHP 8.4.15 missing") and the Install button that takes the
//! place of Start.

use eframe::egui::Ui;
use pendevo_core::api::{
    Command, CoreHandle, MissingBuild, ProjectStatus, ProjectView, Snapshot, TaskKind, TaskState,
};

use crate::ui::pen::{ButtonKind, ButtonSize, PenButton};

/// Returns the builds a stopped or crashed project pins that are missing; none for a project
/// in any other state.
///
/// * `project` - the project.
pub fn missing_builds(project: &ProjectView) -> Vec<MissingBuild> {
    match project.status {
        ProjectStatus::Stopped | ProjectStatus::Crashed => project.missing_builds.clone(),
        _ => Vec::new(),
    }
}

/// Returns the words for the missing builds: "PHP 8.4.15 missing", with "+1" when more than
/// one is missing.
///
/// * `missing` - the missing builds, at least one.
pub fn missing_text(missing: &[MissingBuild]) -> String {
    let Some(first) = missing.first() else {
        return String::new();
    };
    if missing.len() > 1 {
        format!("{} missing +{}", first.label(), missing.len() - 1)
    } else {
        format!("{} missing", first.label())
    }
}

/// Returns whether one of the missing builds is downloading now.
///
/// * `missing` - the missing builds.
/// * `snapshot` - the tasks.
fn installing(missing: &[MissingBuild], snapshot: &Snapshot) -> bool {
    snapshot.tasks.iter().any(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Install { kind, version, .. }
                if missing.iter().any(|build| build.kind == *kind && build.version == *version))
    })
}

/// Draws Install in place of Start: it installs the missing builds again. It is greyed, with a
/// hint, when the catalog does not have one of the versions, and reads "Installing…" while a
/// download runs.
///
/// * `ui` - the action row (right to left).
/// * `project` - the project.
/// * `missing` - its missing builds, at least one.
/// * `snapshot` - the tasks.
/// * `core` - for sending the command.
/// * `row` - the small button of a project row, else the page header's primary button.
pub fn install_button(
    ui: &mut Ui,
    project: &ProjectView,
    missing: &[MissingBuild],
    snapshot: &Snapshot,
    core: &CoreHandle,
    row: bool,
) {
    let busy = installing(missing, snapshot);
    let not_in_catalog = missing.iter().find(|build| !build.in_catalog);
    let label = if busy { "Installing…" } else { "Install" };
    let mut button =
        PenButton::new(label).enabled(!project.busy && !busy && not_in_catalog.is_none());
    button = if row {
        button
            .size(ButtonSize::Row)
            .kind(ButtonKind::PrimaryOutline)
    } else {
        button.kind(ButtonKind::Primary)
    };
    let response = ui.add(button);
    if response.clicked() {
        core.send(Command::InstallMissingBuilds(project.project.name.clone()));
    }
    if let Some(build) = not_in_catalog {
        let kind = build.kind.display_name();
        let text = if build.version.is_empty() {
            format!(
                "The version of this {kind} build is not known. Install a {kind} build in Components, then choose it on the Runtime tab."
            )
        } else {
            format!(
                "{} is not in the catalog. Install another {kind} build in Components, then choose it on the Runtime tab.",
                build.label()
            )
        };
        response.on_disabled_hover_text(text);
    } else if !busy {
        let names: Vec<String> = missing.iter().map(MissingBuild::label).collect();
        response.on_hover_text(format!("Downloads {} again.", names.join(" and ")));
    }
}
