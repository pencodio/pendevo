// 4.1: Settings, the confirmation of a new domain suffix (milestone 10, no design screen).

//! Change the domain suffix: lists the project domains and aliases that move to the new
//! suffix before Settings are saved (spec: "Custom domain suffix").

use eframe::egui::{self, Margin, Rect, Ui};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::domains::{DEFAULT_SUFFIX, project_with_suffix};
use pendevo_core::project::ProjectId;
use pendevo_core::settings::Settings;
use pendevo_core::wordpress::SiteAddress;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 520.0;

/// Draws the confirmation.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state; the Settings draft is dropped after the save.
/// * `snapshot` - the projects and the saved suffix.
/// * `core` - for sending the save.
/// * `settings` - the settings to save, with the new suffix.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    settings: &Settings,
) {
    let old = snapshot.settings.proxy.domain_suffix.clone();
    let new = settings.proxy.domain_suffix.clone();
    let moves = renames(snapshot, &old, &new);
    let wordpress = wordpress_projects(snapshot, &old, &new);
    let mut add_address = !state.settings.keep_wordpress_address;
    let mut confirm = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "change-suffix",
        "Change the domain suffix",
        WIDTH,
        &mut add_address,
        |ui, add_address| {
            body(ui, &old, &new, &moves);
            if !wordpress.is_empty() {
                wordpress_choice(ui, &wordpress, add_address);
            }
        },
        |ui, _| {
            let button = PenButton::new("Change suffix").kind(ButtonKind::Primary);
            if ui.add(button).clicked() {
                confirm = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    state.settings.keep_wordpress_address = !add_address;
    if confirm {
        core.send(Command::SaveSettings(Box::new(settings.clone())));
        if add_address && !wordpress.is_empty() {
            let names = wordpress.iter().map(|(name, _)| name.clone()).collect();
            core.send(Command::AddWordPressSiteAddress(names));
        }
        // The draft starts from what was just saved; the snapshot catches up a moment later.
        state.settings.form = Some(crate::ui::pages::settings::Form::from_settings(
            settings, snapshot,
        ));
    }
    if confirm || cancel || closed {
        dialogs::close(state);
    }
}

/// Returns the WordPress projects whose domain moves and that take their address from the
/// database, so they would redirect to the old domain.
///
/// * `snapshot` - the projects.
/// * `old` - the saved suffix.
/// * `new` - the new suffix.
///
/// Returns each project's name and whether its `wp-config.php` is read-only.
pub fn wordpress_projects(snapshot: &Snapshot, old: &str, new: &str) -> Vec<(ProjectId, bool)> {
    let mut list = Vec::new();
    for view in &snapshot.projects {
        let Some(SiteAddress::Fixed { read_only }) = view.folder_info.wordpress else {
            continue;
        };
        let Some(moved) = project_with_suffix(&view.project, old, new) else {
            continue;
        };
        if moved.domain != view.project.domain {
            list.push((view.project.name.clone(), read_only));
        }
    }
    list
}

/// Draws the choice to add the site address settings to the `wp-config.php` of WordPress
/// projects.
///
/// * `ui` - the dialog body.
/// * `projects` - the WordPress projects and whether their file is read-only.
/// * `add` - the choice.
fn wordpress_choice(ui: &mut Ui, projects: &[(ProjectId, bool)], add: &mut bool) {
    let theme = theme();
    let mut names = Vec::new();
    let mut read_only = Vec::new();
    for (name, locked) in projects {
        names.push(name.as_str());
        if *locked {
            read_only.push(name.as_str());
        }
    }
    ui.add_space(12.0);
    dialogs::paragraph(
        ui,
        &[(
            format!(
                "WordPress keeps its address in the database and redirects to the old domain: {}.",
                names.join(", ")
            )
            .as_str(),
            Part::Plain,
        )],
        12.0,
        theme.ink,
        theme.ink,
    );
    ui.add_space(8.0);
    pen::checkbox(
        ui,
        add,
        "Add the site address settings to their wp-config.php",
        true,
    );
    let mut note =
        "Each file is copied first; the copy is deleted once the change is written.".to_owned();
    if !read_only.is_empty() {
        note.push_str(&format!(
            " Read-only: {}. PenDevo makes the file writable for the change and read-only again after.",
            read_only.join(", ")
        ));
    }
    ui.add_space(4.0);
    pen::wrapped(ui, &note, theme.body(12.0), theme.muted);
}

/// Returns each name that changes, as "old → new" pairs.
///
/// * `snapshot` - the projects.
/// * `old` - the saved suffix.
/// * `new` - the new suffix.
pub fn renames(snapshot: &Snapshot, old: &str, new: &str) -> Vec<(String, String)> {
    let mut list = Vec::new();
    for view in &snapshot.projects {
        let Some(moved) = project_with_suffix(&view.project, old, new) else {
            continue;
        };
        if moved.domain != view.project.domain {
            list.push((view.project.domain.clone(), moved.domain.clone()));
        }
        for (before, after) in view.project.aliases.iter().zip(moved.aliases.iter()) {
            if before != after {
                list.push((before.clone(), after.clone()));
            }
        }
    }
    list
}

/// Draws the explanation and the list of renamed names.
///
/// * `ui` - the dialog body.
/// * `old` - the saved suffix.
/// * `new` - the new suffix.
/// * `moves` - the renamed names.
fn body(ui: &mut Ui, old: &str, new: &str, moves: &[(String, String)]) {
    let theme = theme();
    let old_ending = format!(".{old}");
    let new_ending = format!(".{new}");
    dialogs::paragraph(
        ui,
        &[
            ("Project domains move from ", Part::Plain),
            (old_ending.as_str(), Part::Code),
            (" to ", Part::Plain),
            (new_ending.as_str(), Part::Code),
            (
                ". Running projects keep running; the proxy reloads its routes, and the .localhost names keep working.",
                Part::Plain,
            ),
        ],
        13.0,
        theme.ink,
        theme.ink,
    );
    ui.add_space(12.0);
    let lines: Vec<String> = if moves.is_empty() {
        vec![format!("No project uses {old_ending} names.")]
    } else {
        moves
            .iter()
            .map(|(before, after)| format!("{before}  →  {after}"))
            .collect()
    };
    egui::Frame::new()
        .fill(theme.paper)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for line in &lines {
                    dialogs::paragraph(
                        ui,
                        &[(line.as_str(), Part::Code)],
                        12.0,
                        theme.ink,
                        theme.ink,
                    );
                }
            });
        });
    if new != DEFAULT_SUFFIX {
        ui.add_space(12.0);
        dialogs::paragraph(
            ui,
            &[
                ("Browsers find ", Part::Plain),
                (new_ending.as_str(), Part::Code),
                (
                    " names once Windows' DNS rule is set up: Settings › Web and domains › Set up (one Windows prompt).",
                    Part::Plain,
                ),
            ],
            12.0,
            theme.ink2,
            theme.ink2,
        );
    }
}
