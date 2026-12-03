// 1.8, 1.8b: Share project.

//! Share project (milestone 14): the warning that a shared project is public, the choice
//! between a quick link and the user's own domain, the hostname, and the hints for projects
//! that would look broken to visitors (Laravel with Vite's dev server, WordPress with a fixed
//! address).

use eframe::egui::{self, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use pendevo_core::api::{Command, CoreHandle, ProjectStatus, ProjectView, ShareRequest, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::project::ProjectId;
use pendevo_core::wordpress::SiteAddress;

use crate::app::{Dialog, Page, UiState};
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 520.0;

/// What the user picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    /// Share on the user's own domain instead of a quick link.
    pub own_domain: bool,
    /// The hostname for the own domain.
    pub hostname: String,
}

impl Form {
    /// Returns the form a project's dialog opens with: the own domain when Cloudflare is
    /// connected, at the hostname used last time or `<project>.<domain>`.
    ///
    /// * `snapshot` - the Cloudflare account.
    /// * `project` - the project name.
    pub fn new(snapshot: &Snapshot, project: &str) -> Form {
        let cloudflare = &snapshot.cloudflare;
        let mut hostname = String::new();
        if let Some(remembered) = cloudflare.hostnames.get(project) {
            hostname = remembered.clone();
        } else if let Some(domain) = &cloudflare.domain {
            hostname = format!("{project}.{domain}");
        }
        Form {
            own_domain: cloudflare.connected,
            hostname,
        }
    }
}

/// Draws Share project.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the latest snapshot.
/// * `core` - for sending the share.
/// * `id` - the project.
pub fn show(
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
    let mut form = match state.dialogs.share_project.take() {
        Some(form) => form,
        None => Form::new(snapshot, view.name()),
    };
    let has_cloudflared = snapshot
        .components
        .installed
        .iter()
        .any(|component| component.kind == ComponentKind::Cloudflared && component.is_usable());
    let running = view.status == ProjectStatus::Running;
    let mut share = false;
    let mut cancel = false;
    let mut actions = Actions::default();
    let title = format!("Share {}", view.name());
    let closed = dialogs::frame(
        ctx,
        page,
        "share-project",
        &title,
        WIDTH,
        &mut form,
        |ui, form| {
            body(
                ui,
                view,
                snapshot,
                form,
                running,
                has_cloudflared,
                &mut actions,
            )
        },
        |ui, form| {
            let ready = running
                && has_cloudflared
                && (!form.own_domain || !form.hostname.trim().is_empty());
            if ui.add(PenButton::primary("Share").enabled(ready)).clicked() {
                share = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if share {
        let request = if form.own_domain {
            ShareRequest::Named {
                hostname: form.hostname.trim().to_owned(),
            }
        } else {
            ShareRequest::Quick
        };
        core.send(Command::StartShare {
            project: id.clone(),
            request,
        });
    }
    if actions.add_site_address {
        core.send(Command::AddWordPressSiteAddress(vec![id.clone()]));
    }
    if actions.open_settings {
        dialogs::close(state);
        state.navigate(Page::Settings);
        return;
    }
    if actions.install_cloudflared {
        dialogs::close(state);
        state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Cloudflared)));
        return;
    }
    if share || cancel || closed {
        dialogs::close(state);
        return;
    }
    state.dialogs.share_project = Some(form);
}

/// Buttons in the body that act after the dialog is drawn.
#[derive(Debug, Default)]
struct Actions {
    add_site_address: bool,
    open_settings: bool,
    install_cloudflared: bool,
}

/// Draws the warning, the address choice and the project's hints.
///
/// * `ui` - the dialog body.
/// * `view` - the project.
/// * `snapshot` - the Cloudflare account.
/// * `form` - the choice and the hostname.
/// * `running` - whether the project runs.
/// * `has_cloudflared` - whether cloudflared is installed.
/// * `actions` - set by the buttons in the body.
fn body(
    ui: &mut Ui,
    view: &ProjectView,
    snapshot: &Snapshot,
    form: &mut Form,
    running: bool,
    has_cloudflared: bool,
    actions: &mut Actions,
) {
    let theme = theme();
    let name = view.name();
    hint_box(ui, |ui| {
        dialogs::paragraph(
            ui,
            &[
                ("Public on the internet.", Part::Bold),
                (
                    " While it is shared, anyone with the link can open ",
                    Part::Plain,
                ),
                (name, Part::Bold),
                (
                    " from anywhere: its pages, forms and admin. Share only what you would show in public, and stop sharing when you are done.",
                    Part::Plain,
                ),
            ],
            12.0,
            theme.warn_text,
            theme.warn_text,
        );
    });
    ui.add_space(14.0);
    pen::text(ui, "Address", theme.body(13.0), theme.ink);
    ui.add_space(10.0);
    let quick_hint = [
        ("A random ", Part::Plain),
        ("https://….trycloudflare.com", Part::Code),
        (
            " address, no account. It changes every time you share.",
            Part::Plain,
        ),
    ];
    if choice(ui, !form.own_domain, true, "Quick link", &quick_hint) {
        form.own_domain = false;
    }
    ui.add_space(10.0);
    let cloudflare = &snapshot.cloudflare;
    if cloudflare.connected {
        let domain = cloudflare
            .domain
            .clone()
            .unwrap_or_else(|| "your domain".to_owned());
        let hint = [
            ("On ", Part::Plain),
            (domain.as_str(), Part::Code),
            (
                " through your Cloudflare account. The address stays the same next time.",
                Part::Plain,
            ),
        ];
        if choice(ui, form.own_domain, true, "Your domain", &hint) {
            form.own_domain = true;
        }
        if form.own_domain {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(23.0);
                let width = ui.available_width();
                dialogs::input(ui, "Hostname", &mut form.hostname, width, true, "");
            });
        }
    } else {
        let hint = [(
            "Connect Cloudflare in Settings › Web and domains to share on your own domain.",
            Part::Plain,
        )];
        choice(ui, false, false, "Your domain", &hint);
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(23.0);
            if pen::link(ui, "Open Settings", 12.0).clicked() {
                actions.open_settings = true;
            }
        });
    }
    if view.vite_hot {
        ui.add_space(14.0);
        hint_box(ui, |ui| {
            dialogs::paragraph(
                ui,
                &[
                    ("Vite's dev server is running (", Part::Plain),
                    ("public/hot", Part::Code),
                    ("), so visitors get no CSS or JS. Run ", Part::Plain),
                    ("npm run build", Part::Code),
                    (" and stop Vite before sharing.", Part::Plain),
                ],
                12.0,
                theme.warn_text,
                theme.warn_text,
            );
        });
    }
    if let Some(SiteAddress::Fixed { .. }) = view.folder_info.wordpress {
        ui.add_space(14.0);
        let local = format!("{name}.{}", snapshot.settings.proxy.domain_suffix);
        hint_box(ui, |ui| {
            dialogs::paragraph(
                ui,
                &[
                    (
                        "This WordPress site keeps its address in the database, so its links and redirects point to ",
                        Part::Plain,
                    ),
                    (local.as_str(), Part::Code),
                    (
                        " and visitors cannot follow them. Add the site address settings to ",
                        Part::Plain,
                    ),
                    ("wp-config.php", Part::Code),
                    (" so it follows the address it is opened at.", Part::Plain),
                ],
                12.0,
                theme.warn_text,
                theme.warn_text,
            );
            ui.add_space(8.0);
            let button = PenButton::new("Add the site address settings").size(ButtonSize::Small);
            if ui.add(button).clicked() {
                actions.add_site_address = true;
            }
        });
    }
    if !has_cloudflared {
        ui.add_space(14.0);
        hint_box(ui, |ui| {
            dialogs::paragraph(
                ui,
                &[
                    ("Sharing needs ", Part::Plain),
                    ("cloudflared", Part::Code),
                    (
                        ", Cloudflare's tunnel program. It is not installed yet.",
                        Part::Plain,
                    ),
                ],
                12.0,
                theme.warn_text,
                theme.warn_text,
            );
            ui.add_space(8.0);
            let button = PenButton::new("Install cloudflared").size(ButtonSize::Small);
            if ui.add(button).clicked() {
                actions.install_cloudflared = true;
            }
        });
    } else if !running {
        ui.add_space(14.0);
        hint_box(ui, |ui| {
            dialogs::paragraph(
                ui,
                &[
                    ("Start ", Part::Plain),
                    (name, Part::Bold),
                    (" before sharing it.", Part::Plain),
                ],
                12.0,
                theme.warn_text,
                theme.warn_text,
            );
        });
    }
}

/// Draws an amber box across the body.
///
/// * `ui` - the dialog body.
/// * `content` - draws the inside.
fn hint_box(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    pen::warn_box(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        content(ui);
    });
}

/// Draws a radio choice with a grey line under its label.
///
/// * `ui` - the dialog body.
/// * `selected` - whether it is picked.
/// * `enabled` - whether it can be picked.
/// * `label` - the choice.
/// * `hint` - the line under it.
///
/// Returns whether it was clicked.
fn choice(ui: &mut Ui, selected: bool, enabled: bool, label: &str, hint: &[(&str, Part)]) -> bool {
    let theme = theme();
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    let (label_color, hint_color) = if enabled {
        (theme.ink, theme.muted)
    } else {
        (theme.disabled, theme.disabled)
    };
    let mut column = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(
                Pos2::new(left + 23.0, top),
                Vec2::new(ui.available_width() - 23.0, f32::INFINITY),
            ))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    column.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    pen::text(&mut column, label, theme.body(13.0), label_color);
    dialogs::paragraph(&mut column, hint, 12.0, hint_color, hint_color);
    let bottom = column.min_rect().bottom();
    let area = Rect::from_min_max(
        Pos2::new(left, top),
        Pos2::new(ui.max_rect().right(), bottom),
    );
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.allocate_rect(area, sense);
    let center = Pos2::new(left + 7.0, top + 10.0);
    let painter = ui.painter();
    if selected {
        painter.circle(center, 6.25, theme.surface, Stroke::new(1.5, theme.primary));
        painter.circle_filled(center, 3.0, theme.primary);
    } else {
        let ring = if enabled { theme.control } else { theme.hatch };
        painter.circle(center, 6.25, theme.surface, Stroke::new(1.5, ring));
    }
    if enabled {
        response
            .clone()
            .on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}
