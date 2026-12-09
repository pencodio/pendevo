// 4.1cf: Disconnect Cloudflare, the confirmation from Settings › Web and domains › Sharing.

//! Disconnect Cloudflare (design updates BR, roadmap 42.6): says which shares on the user's
//! domain end and that PenDevo's tunnel is deleted from the Cloudflare account, then sends
//! [`Command::DisconnectCloudflare`]. Quick links are not touched.

use eframe::egui::{self, Rect};
use pendevo_core::api::{Command, CoreHandle, ShareRequest, Snapshot};

use crate::app::UiState;
use crate::ui::dialogs::{self, Part};
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

/// Width of the dialog.
const WIDTH: f32 = 480.0;

/// Draws the confirmation.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state.
/// * `snapshot` - the Cloudflare account and the shared projects.
/// * `core` - for sending Disconnect.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
) {
    let cloudflare = &snapshot.cloudflare;
    // Nothing to disconnect any more (done elsewhere, or a Disconnect runs).
    if !cloudflare.connected || cloudflare.task.is_some() {
        dialogs::close(state);
        return;
    }
    let theme = theme();
    let tunnel = cloudflare.tunnel.clone().unwrap_or_default();
    let shares = named_shares(snapshot);
    let shares_line = shares_line(&shares);
    let mut disconnect = false;
    let mut cancel = false;
    let closed = dialogs::frame(
        ctx,
        page,
        "disconnect-cloudflare",
        "Disconnect Cloudflare",
        WIDTH,
        &mut (),
        |ui, _| {
            let mut intro = vec![
                ("This deletes the tunnel ", Part::Plain),
                (tunnel.as_str(), Part::Code),
                (" from your Cloudflare account", Part::Plain),
            ];
            if let Some(domain) = &cloudflare.domain {
                intro.push((" and stops sharing on ", Part::Plain));
                intro.push((domain.as_str(), Part::Code));
            }
            intro.push((".", Part::Plain));
            dialogs::paragraph(ui, &intro, 13.0, theme.ink, theme.ink);
            ui.add_space(12.0);
            dialogs::paragraph(
                ui,
                &[(shares_line.as_str(), Part::Plain)],
                13.0,
                theme.ink,
                theme.ink,
            );
            ui.add_space(12.0);
            pen::wrapped(
                ui,
                "Quick links keep working. To share on your domain again, click Connect Cloudflare and log in.",
                theme.body(12.0),
                theme.muted,
            );
        },
        |ui, _| {
            if ui
                .add(PenButton::new("Disconnect").kind(ButtonKind::Danger))
                .clicked()
            {
                disconnect = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    if disconnect {
        core.send(Command::DisconnectCloudflare);
    }
    if disconnect || cancel || closed {
        dialogs::close(state);
    }
}

/// Returns the projects shared on the user's domain now, by name.
///
/// * `snapshot` - the projects.
fn named_shares(snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .projects
        .iter()
        .filter(|view| {
            view.share
                .as_ref()
                .is_some_and(|share| matches!(share.request, ShareRequest::Named { .. }))
        })
        .map(|view| view.name().to_owned())
        .collect()
}

/// Returns the line about the shares that end: "No project is shared on your domain now.",
/// "shop stops being shared." or "shop and blog stop being shared."
///
/// * `shares` - the projects shared on the domain.
fn shares_line(shares: &[String]) -> String {
    match shares.split_last() {
        None => "No project is shared on your domain now.".to_owned(),
        Some((only, [])) => format!("{only} stops being shared."),
        Some((last, rest)) => format!("{} and {last} stop being shared.", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shares_line_names_the_projects() {
        assert_eq!(shares_line(&[]), "No project is shared on your domain now.");
        assert_eq!(
            shares_line(&["shop".to_owned()]),
            "shop stops being shared."
        );
        assert_eq!(
            shares_line(&["shop".to_owned(), "blog".to_owned(), "api".to_owned()]),
            "shop, blog and api stop being shared."
        );
    }
}
