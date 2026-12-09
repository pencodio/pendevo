// 4.1c, 4.1d: the Ports and network tab of Settings, and the Sharing group of Web and domains.

//! The Ports and network tab of the Settings page (spec: 4.1d): the port ranges and the HTTP
//! proxy for downloads; and the Sharing group of Web and domains (milestone 14): Install
//! cloudflared, and Connect or Disconnect Cloudflare.

use eframe::egui::Ui;
use pendevo_core::api::{
    CloudflareTask, CloudflareView, Command, CoreHandle, OpenTarget, Snapshot, TaskKind, TaskState,
};
use pendevo_core::catalog::ComponentKind;

use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::Cancelling;

use super::form::Form;
use super::layout::{FIELD_WIDTH, field_row, group, setting_row, text_field};

/// Draws Ports and network (4.1d): group Port ranges and group Network.
///
/// * `ui` - the tab.
/// * `form` - the draft.
pub(super) fn ports_and_network_tab(ui: &mut Ui, form: &mut Form) {
    group(ui, "Port ranges (first port tried)", |ui| {
        port_ranges(ui, form);
    });
    group(ui, "Network", |ui| {
        let proxy = &mut form.download_proxy;
        let hint = [("Leave it empty to connect directly.", false)];
        setting_row(ui, "HTTP proxy for downloads", &hint, |ui| {
            text_field(ui, "HTTP proxy for downloads", proxy, FIELD_WIDTH, true);
        });
    });
}

/// Draws the port ranges: the first port tried for each kind of service, in four columns.
///
/// * `ui` - the group.
/// * `form` - the draft.
fn port_ranges(ui: &mut Ui, form: &mut Form) {
    let (web, node, fastcgi, mysql) = (
        &mut form.web,
        &mut form.node,
        &mut form.fastcgi,
        &mut form.mysql,
    );
    field_row(
        ui,
        4,
        vec![
            (
                "Project web servers",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "Project web servers", web, width, false)
                }),
            ),
            (
                "Node apps",
                Box::new(|ui: &mut Ui, width: f32| text_field(ui, "Node apps", node, width, false)),
            ),
            (
                "PHP FastCGI",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "PHP FastCGI", fastcgi, width, false)
                }),
            ),
            (
                "MySQL and MariaDB",
                Box::new(|ui: &mut Ui, width: f32| text_field(ui, "MySQL", mysql, width, false)),
            ),
        ],
    );
    ui.add_space(10.0);
    let (postgresql, mongodb, redis, meilisearch) = (
        &mut form.postgresql,
        &mut form.mongodb,
        &mut form.redis,
        &mut form.meilisearch,
    );
    field_row(
        ui,
        4,
        vec![
            (
                "PostgreSQL",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "PostgreSQL", postgresql, width, false)
                }),
            ),
            (
                "MongoDB",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "MongoDB", mongodb, width, false)
                }),
            ),
            (
                "Redis",
                Box::new(|ui: &mut Ui, width: f32| text_field(ui, "Redis", redis, width, false)),
            ),
            (
                "Meilisearch",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "Meilisearch", meilisearch, width, false)
                }),
            ),
        ],
    );
    ui.add_space(10.0);
    let mailpit = &mut form.mailpit;
    field_row(
        ui,
        4,
        vec![(
            "Mailpit SMTP / inbox",
            Box::new(|ui: &mut Ui, width: f32| {
                text_field(ui, "Mailpit SMTP / inbox", mailpit, width, false)
            }),
        )],
    );
}

/// The task step of Connect Cloudflare while it waits for the login (the core's text).
const CONNECT_LOGIN_STEP: &str = "Waiting for the login";

/// What the Sharing group changes besides commands.
pub(super) struct SharingGroup {
    /// The domain typed when Cloudflare did not say which one was picked.
    pub(super) domain: String,
    /// Install cloudflared was clicked.
    pub(super) install: bool,
    /// Disconnect was clicked: it asks first (roadmap 42.6).
    pub(super) disconnect: bool,
    /// The tasks whose Cancel was clicked, for Cancel of Connect Cloudflare.
    pub(super) cancelling: Cancelling,
}

/// Draws Sharing: what sharing does, and Connect or Disconnect Cloudflare for the user's own
/// domain (milestone 14).
///
/// * `ui` - the group.
/// * `snapshot` - the Cloudflare account and the installed components.
/// * `core` - for Connect, Cancel, Disconnect and the typed domain.
/// * `card` - the typed domain and the Install click.
pub(super) fn sharing(
    ui: &mut Ui,
    snapshot: &Snapshot,
    core: &CoreHandle,
    card: &mut SharingGroup,
) {
    let theme = theme();
    let cloudflare = &snapshot.cloudflare;
    pen::wrapped(
        ui,
        "Share in a project's ··· menu puts it on the internet through cloudflared. A quick link needs no account. Connect Cloudflare to share on your own domain: log in, pick the domain, and PenDevo creates one tunnel for this computer.",
        theme.body(12.0),
        theme.muted,
    );
    ui.add_space(10.0);
    let has_cloudflared = snapshot
        .components
        .installed
        .iter()
        .any(|component| component.kind == ComponentKind::Cloudflared && component.is_usable());
    if !has_cloudflared && !cloudflare.connected {
        install_row(ui, card);
        return;
    }
    match cloudflare.task {
        Some(CloudflareTask::Connecting) => {
            connecting_row(ui, snapshot, core, card);
            return;
        }
        Some(CloudflareTask::Disconnecting) => {
            pen::text(
                ui,
                "Disconnecting: stopping the shares on your domain and deleting the tunnel…",
                theme.body(13.0),
                theme.ink2,
            );
            return;
        }
        None => {}
    }
    if !cloudflare.connected {
        connect_row(ui, core);
        return;
    }
    connected(ui, cloudflare, core, card);
}

/// Draws "Sharing needs cloudflared." with Install cloudflared.
///
/// * `ui` - the group.
/// * `card` - set to Install when the button was clicked.
fn install_row(ui: &mut Ui, card: &mut SharingGroup) {
    let theme = theme();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        pen::text(
            ui,
            "Sharing needs cloudflared.",
            theme.body(13.0),
            theme.ink2,
        );
        if ui.add(PenButton::primary("Install cloudflared")).clicked() {
            card.install = true;
        }
    });
}

/// Draws Connect Cloudflare while it runs: the step it is on, Open the login page and Cancel.
///
/// * `ui` - the group.
/// * `snapshot` - the Cloudflare login page and the running tasks.
/// * `core` - for Open the login page and Cancel.
/// * `card` - the tasks whose Cancel was clicked.
fn connecting_row(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, card: &mut SharingGroup) {
    let theme = theme();
    let cloudflare = &snapshot.cloudflare;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.state == TaskState::Running && task.kind == TaskKind::ConnectCloudflare);
    // After the login, the line names the step Connect is on.
    let text = match task {
        Some(task) if task.step != CONNECT_LOGIN_STEP => format!("{}…", task.step),
        _ => "Waiting for you to log in and pick a domain in the browser…".to_owned(),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        pen::text(ui, &text, theme.body(13.0), theme.ink2);
        if let Some(url) = &cloudflare.login_url
            && ui.add(PenButton::new("Open the login page")).clicked()
        {
            core.send(Command::Open(OpenTarget::Url(url.clone())));
        }
        let asked = task.is_some_and(|task| card.cancelling.is_asked(task.id));
        let button = if asked {
            PenButton::new("Cancelling…").enabled(false)
        } else {
            PenButton::new("Cancel").enabled(task.is_some())
        };
        if ui.add(button).clicked()
            && let Some(task) = task
        {
            card.cancelling.ask(core, task.id);
        }
    });
}

/// Draws "Not connected." with Connect Cloudflare.
///
/// * `ui` - the group.
/// * `core` - for Connect Cloudflare.
fn connect_row(ui: &mut Ui, core: &CoreHandle) {
    let theme = theme();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        pen::text(ui, "Not connected.", theme.body(13.0), theme.ink2);
        if ui.add(PenButton::primary("Connect Cloudflare")).clicked() {
            core.send(Command::ConnectCloudflare);
        }
    });
}

/// Draws the connected tunnel and its domain with Disconnect, and a field for the domain when
/// Cloudflare did not say which one was picked.
///
/// * `ui` - the group.
/// * `cloudflare` - the Cloudflare account.
/// * `core` - for Disconnect and the typed domain.
/// * `card` - the typed domain.
fn connected(ui: &mut Ui, cloudflare: &CloudflareView, core: &CoreHandle, card: &mut SharingGroup) {
    let theme = theme();
    let tunnel = cloudflare.tunnel.clone().unwrap_or_default();
    pen::text_and_buttons(
        ui,
        |ui| {
            if ui.add(PenButton::new("Disconnect")).clicked() {
                card.disconnect = true;
            }
        },
        |ui| match &cloudflare.domain {
            Some(domain) => {
                pen::spans(
                    ui,
                    &[
                        ("Connected: tunnel ", theme.body(13.0), theme.ok),
                        (tunnel.as_str(), theme.mono(12.0), theme.ok),
                        (" on ", theme.body(13.0), theme.ok),
                        (domain.as_str(), theme.mono(12.0), theme.ok),
                        (".", theme.body(13.0), theme.ok),
                    ],
                );
            }
            None => {
                pen::spans(
                    ui,
                    &[
                        ("Connected: tunnel ", theme.body(13.0), theme.ok),
                        (tunnel.as_str(), theme.mono(12.0), theme.ok),
                        (
                            ". Cloudflare did not say which domain you picked; type it below.",
                            theme.body(13.0),
                            theme.ok,
                        ),
                    ],
                );
            }
        },
    );
    if cloudflare.domain.is_none() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            text_field(ui, "Domain", &mut card.domain, 240.0, true);
            let ready = !card.domain.trim().is_empty();
            if ui
                .add(PenButton::new("Save domain").enabled(ready))
                .clicked()
            {
                core.send(Command::SetCloudflareDomain(card.domain.trim().to_owned()));
                card.domain.clear();
            }
        });
    }
}
