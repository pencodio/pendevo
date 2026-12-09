// 1.5: On start commands.

//! On start commands (spec: 1.5 and "On start commands"): the install steps that run before a
//! start, the `package.json` scripts that run while the project is on, and custom processes.
//! The same dialog edits a project's commands and, from New project → Edit, the commands of a
//! project that is not created yet.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Galley, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
    text::LayoutJob,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{Command, CoreHandle, FolderInfo, ProjectStatus, Snapshot};
use pendevo_core::project::{Commands, InstallStep, JsEngine, ProcessCommand, ProjectId, Runtime};
use pendevo_core::templates::detect::PackageManager;

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 640.0;

/// Height of a checkbox row.
const ROW_HEIGHT: f32 = 36.0;

/// Width of the name column.
const NAME_WIDTH: f32 = 120.0;

/// Whose commands the dialog edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Project(ProjectId),
    /// The project in the New project form.
    NewProject,
}

/// The runtime the commands are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// PHP; `with_node` when the project also has a Node.js version.
    Php {
        with_node: bool,
    },
    Node,
    Bun,
}

impl Engine {
    /// Returns the engine of a project's runtime.
    ///
    /// * `runtime` - the runtime.
    pub fn of(runtime: &Runtime) -> Engine {
        match runtime {
            Runtime::Php(php) => Engine::Php {
                with_node: php.node.is_some(),
            },
            Runtime::Js(js) => match js.engine {
                JsEngine::Node => Engine::Node,
                JsEngine::Bun => Engine::Bun,
            },
        }
    }
}

/// An install step with its checkbox.
#[derive(Debug, Clone)]
struct InstallRow {
    step: InstallStep,
    ticked: bool,
}

/// A `package.json` script with its checkbox.
#[derive(Debug, Clone)]
struct ScriptRow {
    name: String,
    /// The script's text in `package.json`.
    text: String,
    ticked: bool,
    /// What runs when it is ticked: the saved command (which may add flags), or
    /// `npm run <name>`.
    command: String,
    auto_restart: bool,
}

/// A process that is not a `package.json` script.
#[derive(Debug, Clone)]
struct CustomRow {
    name: String,
    command: String,
    auto_restart: bool,
}

/// The dialog's form.
#[derive(Debug, Clone)]
pub struct Form {
    pub target: Target,
    install: Vec<InstallRow>,
    scripts: Vec<ScriptRow>,
    custom: Vec<CustomRow>,
    /// How a ticked script runs: "npm run", "pnpm run", "yarn run" or "bun run".
    runner: String,
    /// The package manager's name for the install row ("npm").
    manager: &'static str,
    /// The lockfile the Node install step watches.
    lockfile: String,
}

/// What the user did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The dialog stays open.
    Open,
    Save(Commands),
    Cancel,
}

impl Form {
    /// Fills the form from saved commands and what the folder holds.
    ///
    /// * `target` - whose commands these are.
    /// * `commands` - the commands as saved (or the template's defaults).
    /// * `info` - what the project folder holds.
    /// * `engine` - the project's runtime.
    pub fn new(target: Target, commands: &Commands, info: &FolderInfo, engine: Engine) -> Form {
        let manager = match engine {
            Engine::Bun => PackageManager::Bun,
            _ => info.package_manager.unwrap_or(PackageManager::Npm),
        };
        let (manager_name, default_lockfile) = match manager {
            PackageManager::Npm => ("npm", "package-lock.json"),
            PackageManager::Pnpm => ("pnpm", "pnpm-lock.yaml"),
            PackageManager::Yarn => ("yarn", "yarn.lock"),
            PackageManager::Bun => ("bun", "bun.lock"),
        };
        let runner = format!("{manager_name} run");

        let mut install = Vec::new();
        let has = |step: InstallStep| commands.install.contains(&step);
        let is_php = matches!(engine, Engine::Php { .. });
        if is_php || info.has_composer_json || has(InstallStep::Composer) {
            install.push(InstallStep::Composer);
        }
        let wants_node = match engine {
            Engine::Node => true,
            Engine::Php { with_node } => with_node || info.has_package_json,
            Engine::Bun => false,
        };
        if wants_node || has(InstallStep::Node) {
            install.push(InstallStep::Node);
        }
        if engine == Engine::Bun || has(InstallStep::Bun) {
            install.push(InstallStep::Bun);
        }
        let install = install
            .into_iter()
            .map(|step| InstallRow {
                step,
                ticked: has(step),
            })
            .collect();

        // Each saved process either is one of the scripts or stays a custom process.
        let mut left: Vec<&ProcessCommand> = commands.processes.iter().collect();
        let mut scripts = Vec::new();
        for (name, text) in &info.scripts {
            let plain = format!("{runner} {name}");
            let with_flags = format!("{plain} ");
            let found = left.iter().position(|process| {
                process.command == plain || process.command.starts_with(&with_flags)
            });
            let row = match found {
                Some(index) => {
                    let process = left.remove(index);
                    ScriptRow {
                        name: name.clone(),
                        text: text.clone(),
                        ticked: true,
                        command: process.command.clone(),
                        auto_restart: process.auto_restart,
                    }
                }
                None => ScriptRow {
                    name: name.clone(),
                    text: text.clone(),
                    ticked: false,
                    command: plain,
                    auto_restart: false,
                },
            };
            scripts.push(row);
        }
        let custom = left
            .into_iter()
            .map(|process| CustomRow {
                name: process.name.clone(),
                command: process.command.clone(),
                auto_restart: process.auto_restart,
            })
            .collect();
        Form {
            target,
            install,
            scripts,
            custom,
            runner,
            manager: manager_name,
            lockfile: info
                .lockfile
                .clone()
                .unwrap_or_else(|| default_lockfile.to_owned()),
        }
    }

    /// Returns the commands as ticked and typed.
    pub fn commands(&self) -> Commands {
        let install = self
            .install
            .iter()
            .filter(|row| row.ticked)
            .map(|row| row.step)
            .collect();
        let mut processes = Vec::new();
        for script in self.scripts.iter().filter(|script| script.ticked) {
            processes.push(ProcessCommand {
                name: script.name.clone(),
                command: script.command.clone(),
                auto_restart: script.auto_restart,
            });
        }
        for (index, custom) in self.custom.iter().enumerate() {
            let command = custom.command.trim();
            if command.is_empty() {
                continue;
            }
            let name = custom.name.trim();
            let name = if name.is_empty() {
                format!("process-{}", index + 1)
            } else {
                name.to_owned()
            };
            processes.push(ProcessCommand {
                name,
                command: command.to_owned(),
                auto_restart: custom.auto_restart,
            });
        }
        Commands { install, processes }
    }

    /// Returns the name, command and watched lockfile shown for an install step.
    ///
    /// * `step` - the step.
    fn install_labels(&self, step: InstallStep) -> (&str, String, &str) {
        match step {
            InstallStep::Composer => ("composer", "composer install".to_owned(), "composer.lock"),
            InstallStep::Node => (
                self.manager,
                format!("{} install", self.manager),
                self.lockfile.as_str(),
            ),
            InstallStep::Bun => ("bun", "bun install".to_owned(), "bun.lock"),
        }
    }
}

/// Draws On start commands for a saved project and saves on Save.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the latest snapshot.
/// * `core` - for sending the save.
/// * `id` - the project.
pub fn show_for_project(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    id: &ProjectId,
) {
    let Some(view) = snapshot
        .projects
        .iter()
        .find(|view| &view.project.name == id)
    else {
        dialogs::close(state);
        return;
    };
    let target = Target::Project(id.clone());
    let mut form = match state.dialogs.on_start.take() {
        Some(form) if form.target == target => form,
        _ => {
            // Edit on a suggestion opens the dialog with the suggested command in it.
            let mut commands = view.project.commands.clone();
            if view.status == ProjectStatus::NotSetUp
                && commands.processes.is_empty()
                && let Some(suggestion) = &view.suggestion
            {
                commands.processes.push(ProcessCommand {
                    name: "dev".to_owned(),
                    command: suggestion.command.clone(),
                    auto_restart: false,
                });
            }
            Form::new(
                target,
                &commands,
                &view.folder_info,
                Engine::of(&view.project.runtime),
            )
        }
    };
    let running = matches!(
        view.status,
        ProjectStatus::Running | ProjectStatus::Starting | ProjectStatus::Crashed
    );
    let note = if running {
        "Saving restarts the project's processes. New project → Edit opens this same dialog."
    } else {
        "Used from the next start. New project → Edit opens this same dialog."
    };
    let title = format!("On start commands · {}", view.name());
    let outcome = draw(
        ctx,
        page,
        &mut form,
        &title,
        &view.project.folder,
        &view.folder_info,
        note,
    );
    match outcome {
        Outcome::Open => state.dialogs.on_start = Some(form),
        Outcome::Save(commands) => {
            let mut project = view.project.clone();
            project.commands = commands;
            core.send(Command::SaveProject(pendevo_core::api::Save::new(
                project,
                Some(view.project.clone()),
            )));
            dialogs::close(state);
        }
        Outcome::Cancel => dialogs::close(state),
    }
}

/// Draws the dialog.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `form` - the form.
/// * `title` - the title with the project name.
/// * `folder` - the project folder.
/// * `info` - what the folder holds.
/// * `note` - the footer note.
///
/// Returns what the user did.
pub fn draw(
    ctx: &egui::Context,
    page: Rect,
    form: &mut Form,
    title: &str,
    folder: &Path,
    info: &FolderInfo,
    note: &str,
) -> Outcome {
    let theme = theme();
    let mut outcome = Outcome::Open;
    let closed = dialogs::frame(
        ctx,
        page,
        "on-start",
        title,
        WIDTH,
        form,
        |ui, form| body(ui, form, folder, info),
        |ui, form| {
            if ui.add(PenButton::primary("Save")).clicked() {
                outcome = Outcome::Save(form.commands());
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                outcome = Outcome::Cancel;
            }
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                pen::wrapped(ui, note, theme.body(12.0), theme.muted);
            });
        },
    );
    if closed && outcome == Outcome::Open {
        outcome = Outcome::Cancel;
    }
    outcome
}

/// Draws the folder line, the install steps, the processes and + Custom process.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `folder` - the project folder.
/// * `info` - what the folder holds.
fn body(ui: &mut Ui, form: &mut Form, folder: &Path, info: &FolderInfo) {
    let theme = theme();
    let folder_text = folder.display().to_string();
    let mut parts = vec![("Folder ", Part::Plain), (folder_text.as_str(), Part::Code)];
    match (info.has_composer_json, info.has_package_json) {
        (true, true) => parts.extend([
            (" · found ", Part::Plain),
            ("composer.json", Part::Code),
            (" and ", Part::Plain),
            ("package.json", Part::Code),
        ]),
        (true, false) => parts.extend([(" · found ", Part::Plain), ("composer.json", Part::Code)]),
        (false, true) => parts.extend([(" · found ", Part::Plain), ("package.json", Part::Code)]),
        (false, false) => parts.push((" · no composer.json or package.json yet", Part::Plain)),
    }
    egui::Frame::new()
        .fill(theme.paper)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            dialogs::paragraph(ui, &parts, 12.0, theme.ink2, theme.ink);
        });
    ui.add_space(14.0);

    pen::text(ui, "Install before start", theme.body(13.0), theme.ink);
    ui.add_space(6.0);
    let header = [(
        "Runs only when vendor/ or node_modules/ is missing, or the lockfile changed since the last install",
        Part::Plain,
    )];
    list(ui, &header, |ui| {
        if form.install.is_empty() {
            empty_row(ui, "Nothing to install for this runtime.");
        }
        for index in 0..form.install.len() {
            let (name, command, lockfile) = form.install_labels(form.install[index].step);
            let (name, lockfile) = (name.to_owned(), lockfile.to_owned());
            let mut ticked = form.install[index].ticked;
            if check_row(ui, &mut ticked, &name, &command, &lockfile) {
                form.install[index].ticked = ticked;
            }
        }
    });
    ui.add_space(14.0);

    pen::text(ui, "Processes", theme.body(13.0), theme.ink);
    ui.add_space(6.0);
    let runner_example = format!("{} <name>", form.runner);
    let header = [
        (
            "Scripts from package.json · ticked ones run as ",
            Part::Plain,
        ),
        (runner_example.as_str(), Part::Code),
        (" while the project is on", Part::Plain),
    ];
    let mut remove: Option<usize> = None;
    list(ui, &header, |ui| {
        if form.scripts.is_empty() && form.custom.is_empty() {
            empty_row(ui, "No package.json scripts yet.");
        }
        for script in form.scripts.iter_mut() {
            let note = if script.name == "build" {
                "runs once, usually not needed"
            } else {
                ""
            };
            let mut ticked = script.ticked;
            if check_row(ui, &mut ticked, &script.name, &script.text, note) {
                script.ticked = ticked;
            }
        }
        for (index, custom) in form.custom.iter_mut().enumerate() {
            if custom_row(ui, index, custom) {
                remove = Some(index);
            }
        }
    });
    if let Some(index) = remove {
        form.custom.remove(index);
    }
    ui.add_space(14.0);

    pen::text_and_buttons(
        ui,
        |ui| {
            let button = PenButton::new("+ Custom process").size(ButtonSize::Row);
            if ui.add(button).clicked() {
                form.custom.push(CustomRow {
                    name: String::new(),
                    command: String::new(),
                    auto_restart: false,
                });
            }
        },
        |ui| {
            dialogs::paragraph(
                ui,
                &[
                    ("Need something not in package.json, like ", Part::Plain),
                    ("php artisan queue:work", Part::Code),
                    ("?", Part::Plain),
                ],
                12.0,
                theme.muted,
                theme.muted,
            );
        },
    );
}

/// Draws a bordered list with a grey header line, then its rows.
///
/// * `ui` - where to draw.
/// * `header` - the header text.
/// * `rows` - draws the rows.
fn list(ui: &mut Ui, header: &[(&str, Part)], rows: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let width = ui.available_width();
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    egui::Frame::new()
        .fill(theme.subtle)
        .corner_radius(CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        })
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            dialogs::paragraph(ui, header, 12.0, theme.muted, theme.muted);
        });
    rows(ui);
    let bottom = ui.cursor().top();
    ui.painter().rect_stroke(
        Rect::from_min_max(Pos2::new(left, top), Pos2::new(left + width, bottom)),
        CornerRadius::same(8),
        Stroke::new(theme.stroke_line, theme.line),
        StrokeKind::Inside,
    );
}

/// Draws a row with only a grey note.
///
/// * `ui` - the list.
/// * `text` - the note.
fn empty_row(ui: &mut Ui, text: &str) {
    let theme = theme();
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::hover());
    top_line(ui, rect);
    ui.painter().text(
        Pos2::new(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        theme.body(12.0),
        theme.muted,
    );
}

/// Draws a row with a checkbox, a name, a command and a note on the right. A click anywhere
/// on the row toggles it.
///
/// * `ui` - the list.
/// * `ticked` - the checkbox.
/// * `name` - the name, in mono.
/// * `command` - the command, in grey mono, cut with "…" when too long.
/// * `note` - the grey note on the right; empty for none.
///
/// Returns whether the checkbox changed.
fn check_row(ui: &mut Ui, ticked: &mut bool, name: &str, command: &str, note: &str) -> bool {
    let theme = theme();
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::click());
    let response = response.accessible_name(name);
    let changed = response.clicked();
    if changed {
        *ticked = !*ticked;
    }
    top_line(ui, rect);
    let painter = ui.painter();
    let box_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 12.0 + 7.0, rect.center().y),
        Vec2::splat(14.0),
    );
    pen::paint_checkbox(painter, box_rect, *ticked, true);
    let name_left = box_rect.right() + 10.0;
    painter.text(
        Pos2::new(name_left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        theme.mono(13.0),
        theme.ink,
    );
    let mut right = rect.right() - 12.0;
    if !note.is_empty() {
        let note_rect = painter.text(
            Pos2::new(right, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            note,
            theme.body(12.0),
            theme.muted,
        );
        right = note_rect.left() - 10.0;
    }
    let command_left = name_left + NAME_WIDTH + 10.0;
    let galley = single_line(
        ui,
        command,
        theme.mono(12.0),
        theme.muted,
        right - command_left,
    );
    ui.painter().galley(
        Pos2::new(command_left, rect.center().y - galley.size().y / 2.0),
        galley,
        theme.muted,
    );
    changed
}

/// Draws a custom process: its name and command as fields, and a remove button.
///
/// * `ui` - the list.
/// * `index` - the row's number, for field ids.
/// * `row` - the process.
///
/// Returns whether remove was clicked.
fn custom_row(ui: &mut Ui, index: usize, row: &mut CustomRow) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
    top_line(ui, rect);
    let mut removed = false;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("custom-process", index))
            .max_rect(rect.shrink2(Vec2::new(12.0, 6.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 10.0;
    dialogs::input(
        &mut child,
        "Process name",
        &mut row.name,
        NAME_WIDTH + 24.0,
        true,
        "name",
    );
    let command_width = child.available_width() - 36.0;
    dialogs::input(
        &mut child,
        "Process command",
        &mut row.command,
        command_width,
        true,
        "php artisan queue:work",
    );
    let button = PenButton::new("")
        .icon(icon::TRASH)
        .size(ButtonSize::Small)
        .min_width(26.0);
    if child
        .add(button)
        .accessible_name("Remove process")
        .clicked()
    {
        removed = true;
    }
    removed
}

/// Paints the line at the top of a list row.
///
/// * `ui` - the list.
/// * `rect` - the row.
fn top_line(ui: &Ui, rect: Rect) {
    let theme = theme();
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(theme.stroke_line, theme.divider),
    );
}

/// Lays out text on one line, cut with "…" when it is wider than `width`.
///
/// * `ui` - for the fonts.
/// * `text` - the text.
/// * `font` - the font.
/// * `color` - the colour.
/// * `width` - the room.
fn single_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, width.max(10.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_processes_tick_their_scripts() {
        let info = FolderInfo {
            has_package_json: true,
            scripts: vec![
                ("dev".to_owned(), "vite".to_owned()),
                ("build".to_owned(), "vite build".to_owned()),
            ],
            ..FolderInfo::default()
        };
        let commands = Commands {
            install: vec![InstallStep::Node],
            processes: vec![
                ProcessCommand {
                    name: "dev".to_owned(),
                    command: "npm run dev -- --port {port}".to_owned(),
                    auto_restart: false,
                },
                ProcessCommand {
                    name: "queue".to_owned(),
                    command: "php artisan queue:work".to_owned(),
                    auto_restart: true,
                },
            ],
        };
        let form = Form::new(Target::NewProject, &commands, &info, Engine::Node);
        assert!(form.scripts[0].ticked);
        assert!(!form.scripts[1].ticked);
        assert_eq!(form.custom.len(), 1);
        // Nothing is lost or changed by opening and saving.
        assert_eq!(form.commands(), commands);
    }
}
