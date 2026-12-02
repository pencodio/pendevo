// 1.2, 1.2b: the project ··· menu.

//! The ··· menu of a project row: open and copy actions, Share on the internet (or Stop
//! sharing), On start commands, the Start when PenDevo opens checkbox, settings, Duplicate with another version, and Delete. It is an egui
//! popup on the foreground layer, so the list never clips it; it opens below its button and
//! flips above when there is no room (spec: UI rules 18).

use eframe::egui::{
    self, Align2, CornerRadius, Margin, Popup, PopupCloseBehavior, Pos2, RectAlign, Response,
    Sense, Ui, Vec2,
};
use pendevo_core::api::{Command, CoreHandle, OpenTarget, ProjectView, Snapshot};
use pendevo_core::settings::TerminalChoice;

use crate::app::{Dialog, Page, ProjectTab, UiState};
use crate::ui::pen;
use crate::ui::theme::theme;

/// One item of the menu.
enum Item {
    OpenFolder,
    OpenInEditor,
    OpenTerminal,
    CopyActivate,
    CopyUrl,
    CopyInternalUrl,
    OpenByPort,
    ViewLogs,
    Share,
    OnStart,
    StartOnOpen,
    Reinstall,
    Settings,
    Duplicate,
    ReassignPorts,
    Delete,
}

/// Draws the menu of a project when it is open.
///
/// * `button` - the ··· button's response.
/// * `state` - the UI state; `state.projects.menu` says which menu is open.
/// * `project` - the project.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn show(
    button: &Response,
    state: &mut UiState,
    project: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let id = project.project.name.clone();
    let mut open = state.projects.menu.as_ref() == Some(&id);
    if !open {
        return;
    }
    let internal = format!("127.0.0.1:{}", project.project.backend_port());
    let mut picked = None;
    Popup::from_response(button)
        .id(egui::Id::unique(("project-menu", &id)))
        .open_bool(&mut open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(RectAlign::BOTTOM_END)
        .align_alternatives(&[RectAlign::TOP_END])
        .gap(4.0)
        // 290 points of items, the 6-point padding and the border, as in the design.
        .width(304.0)
        .frame(pen::popup_frame(Margin::same(6)))
        .show(|ui| {
            ui.set_width(290.0);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (share_label, share_hint) = match &project.share {
                Some(_) => ("Stop sharing", String::new()),
                None => ("Share on the internet…", "Cloudflare".to_owned()),
            };
            let groups: [&[(Item, &str, String)]; 4] = [
                &[
                    (Item::OpenFolder, "Open folder", "Explorer".to_owned()),
                    (
                        Item::OpenInEditor,
                        "Open in editor",
                        editor_name(&snapshot.settings.editor),
                    ),
                    (
                        Item::OpenTerminal,
                        "Open terminal here",
                        shell_name(snapshot),
                    ),
                    (
                        Item::CopyActivate,
                        "Copy activate command",
                        "any terminal".to_owned(),
                    ),
                ],
                &[
                    (Item::CopyUrl, "Copy URL", project.project.domain.clone()),
                    (Item::CopyInternalUrl, "Copy internal URL", internal.clone()),
                    (Item::OpenByPort, "Open by port", internal.clone()),
                    (Item::ViewLogs, "View logs", String::new()),
                    (Item::Share, share_label, share_hint.clone()),
                ],
                &[
                    (Item::OnStart, "On start commands…", String::new()),
                    (Item::StartOnOpen, "Start when PenDevo opens", String::new()),
                    (Item::Reinstall, "Reinstall dependencies", String::new()),
                    (Item::Settings, "Project settings…", String::new()),
                    (
                        Item::Duplicate,
                        "Duplicate with another version…",
                        "same folder".to_owned(),
                    ),
                    (Item::ReassignPorts, "Reassign ports", String::new()),
                ],
                &[(Item::Delete, "Delete project…", String::new())],
            ];
            for (index, group) in groups.iter().enumerate() {
                if index > 0 {
                    separator(ui);
                }
                for (item, label, hint) in group.iter() {
                    if let Item::StartOnOpen = item {
                        // A checkbox: it saves at once and the menu stays open.
                        let checked = project.project.behaviour.start_on_open;
                        if menu_checkbox(ui, label, checked) {
                            core.send(Command::SetProjectStartOnOpen {
                                project: id.clone(),
                                on: !checked,
                            });
                        }
                        continue;
                    }
                    let danger = matches!(item, Item::Delete);
                    if menu_item(ui, label, hint, danger) {
                        picked = Some(index * 10 + item_index(item));
                    }
                }
            }
        });
    if let Some(code) = picked {
        open = false;
        run(code, state, project, snapshot, core, button.ctx.clone());
    }
    if !open {
        state.projects.menu = None;
    }
}

fn item_index(item: &Item) -> usize {
    match item {
        Item::OpenFolder | Item::CopyUrl | Item::OnStart | Item::Delete => 0,
        Item::OpenInEditor | Item::CopyInternalUrl | Item::Reinstall => 1,
        Item::OpenTerminal | Item::OpenByPort | Item::Settings => 2,
        Item::CopyActivate | Item::ViewLogs | Item::Duplicate => 3,
        Item::ReassignPorts | Item::Share => 4,
        // Not picked through a code: the checkbox acts as it is drawn.
        Item::StartOnOpen => 9,
    }
}

/// Carries out the picked item (group * 10 + position).
fn run(
    code: usize,
    state: &mut UiState,
    project: &ProjectView,
    snapshot: &Snapshot,
    core: &CoreHandle,
    context: egui::Context,
) {
    let id = project.project.name.clone();
    let internal = format!("http://127.0.0.1:{}/", project.project.backend_port());
    match code {
        0 => core.send(Command::Open(OpenTarget::Folder(
            project.project.folder.clone(),
        ))),
        1 => core.send(Command::Open(OpenTarget::InEditor(
            project.project.folder.clone(),
        ))),
        2 => core.send(Command::OpenTerminal(id)),
        3 => {
            core.send(Command::WriteActivateScripts(id.clone()));
            context.copy_text(activate_command(snapshot, project));
        }
        10 => context.copy_text(
            snapshot
                .https
                .url(&project.project.domain, snapshot.settings.proxy.port),
        ),
        11 => context.copy_text(internal),
        12 => core.send(Command::Open(OpenTarget::Url(internal))),
        13 => state.navigate(Page::Project(id, ProjectTab::Logs)),
        14 => {
            if project.share.is_some() {
                core.send(Command::StopShare(id));
            } else {
                state.dialog = Some(Dialog::ShareProject(id));
            }
        }
        20 => state.dialog = Some(Dialog::OnStart(id)),
        21 => core.send(Command::ReinstallDependencies(id)),
        22 => state.navigate(Page::Project(id, ProjectTab::General)),
        23 => state.dialog = Some(Dialog::DuplicateProject(id)),
        24 => core.send(Command::ReassignPorts(id)),
        30 => state.dialog = Some(Dialog::DeleteProject(id)),
        _ => {}
    }
}

/// Returns the line that loads a project's environment in the chosen shell.
///
/// * `snapshot` - the core's snapshot (data folder and terminal setting).
/// * `project` - the project.
pub fn activate_command(snapshot: &Snapshot, project: &ProjectView) -> String {
    let folder = snapshot.folders.data.join("projects").join(project.name());
    let uses_cmd = match snapshot.settings.terminal {
        TerminalChoice::Cmd => true,
        TerminalChoice::Auto => snapshot.auto_terminal.starts_with("cmd"),
        TerminalChoice::Pwsh | TerminalChoice::WindowsPowershell => false,
    };
    if uses_cmd {
        format!("call \"{}\"", folder.join("activate.cmd").display())
    } else {
        format!(". '{}'", folder.join("activate.ps1").display())
    }
}

/// The editor hint: the program's name, "VS Code" for code.exe, or the Windows default.
fn editor_name(editor: &str) -> String {
    if editor.trim().is_empty() {
        return "Windows default".to_owned();
    }
    let stem = std::path::Path::new(editor.trim())
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    if stem.eq_ignore_ascii_case("code") {
        "VS Code".to_owned()
    } else {
        stem
    }
}

/// The shell Open terminal here uses.
fn shell_name(snapshot: &Snapshot) -> String {
    match snapshot.settings.terminal {
        TerminalChoice::Auto => snapshot.auto_terminal.clone(),
        TerminalChoice::Pwsh => "pwsh 7".to_owned(),
        TerminalChoice::WindowsPowershell => "PowerShell 5.1".to_owned(),
        TerminalChoice::Cmd => "cmd".to_owned(),
    }
}

/// One 25-point menu item with a hint on the right. Returns whether it was clicked.
pub fn menu_item(ui: &mut Ui, label: &str, hint: &str, danger: bool) -> bool {
    let theme = theme();
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 25.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(6), theme.chip);
    }
    let color = if danger { theme.error_text } else { theme.ink };
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme.body(13.0),
        color,
    );
    if !hint.is_empty() {
        painter.text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            hint,
            theme.body(11.0),
            theme.disabled,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// One 25-point menu item with a checkbox on the right.
///
/// * `ui` - the menu.
/// * `label` - the text.
/// * `checked` - whether the box is ticked.
///
/// Returns whether it was clicked.
fn menu_checkbox(ui: &mut Ui, label: &str, checked: bool) -> bool {
    let theme = theme();
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 25.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(6), theme.chip);
    }
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme.body(13.0),
        theme.ink,
    );
    let box_rect = egui::Rect::from_center_size(
        Pos2::new(rect.right() - 17.0, rect.center().y),
        Vec2::splat(14.0),
    );
    pen::paint_checkbox(painter, box_rect, checked, true);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn separator(ui: &mut Ui) {
    let theme = theme();
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.chip);
    ui.add_space(4.0);
}
