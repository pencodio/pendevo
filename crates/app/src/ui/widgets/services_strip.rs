// 1.1, 1.1h: the Services strip above the project list.

//! One chip per database instance, the Web proxy and Mailpit, with a status dot and port, and
//! a Manage link to the Services page.

use eframe::egui::{self, Margin, Ui};
use pendevo_core::api::{ProcessState, SharedService, Snapshot};

use crate::app::{Page, UiState};
use crate::ui::format::{engine_name, short_version};
use crate::ui::pen;
use crate::ui::theme::theme;

/// One chip of the strip.
struct StripChip {
    text: String,
    state: ProcessState,
    page: Page,
}

/// Draws the strip.
///
/// * `ui` - where to draw.
/// * `state` - the UI state; a click on a chip opens a page.
/// * `snapshot` - the core's snapshot.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot) {
    let theme = theme();
    let mut chips = Vec::new();
    for instance in &snapshot.instances {
        let name = format!(
            "{} {}",
            engine_name(instance.instance.engine),
            short_version(&instance.instance.version, 2)
        );
        chips.push(StripChip {
            text: format!(
                "{name} · {}",
                state_text(&instance.state, Some(instance.instance.port.0))
            ),
            state: instance.state.clone(),
            page: Page::Databases,
        });
    }
    let proxy_installed = snapshot.proxy.version.is_some();
    chips.push(shared_chip(
        "Web proxy",
        &snapshot.proxy,
        snapshot.proxy.port.map(|port| port.0),
    ));
    if snapshot.mailpit.version.is_some() || proxy_installed {
        chips.push(shared_chip(
            "Mailpit",
            &snapshot.mailpit,
            snapshot.mailpit.ui_port.map(|port| port.0),
        ));
    }
    // Running services first, then the stopped ones, each group in its own order.
    chips.sort_by_key(|chip| !chip.state.is_up());

    pen::card(Margin::symmetric(14, 10))
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                pen::text(ui, "Services", theme.body(13.0), theme.muted);
                ui.add_space(4.0);
                if !proxy_installed && snapshot.instances.is_empty() {
                    pen::chip_with_dot(ui, Some(theme.disabled), "Web proxy · not installed");
                    pen::text(
                        ui,
                        "Nothing is installed yet.",
                        theme.body(12.0),
                        theme.muted,
                    );
                } else {
                    for chip in &chips {
                        let color = state_color(&chip.state);
                        let response = pen::chip_with_dot(ui, Some(color), &chip.text)
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if response.clicked() {
                            state.navigate(chip.page.clone());
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pen::link(ui, "Manage", 12.0).clicked() {
                        state.navigate(Page::Services);
                    }
                });
            });
        });
}

fn shared_chip(name: &str, service: &SharedService, port: Option<u16>) -> StripChip {
    let text = if service.version.is_none() {
        format!("{name} · not installed")
    } else {
        format!("{name} · {}", state_text(&service.state, port))
    };
    StripChip {
        text,
        state: service.state.clone(),
        page: Page::Services,
    }
}

/// Returns ":3307" for a running service, otherwise its state in words.
fn state_text(state: &ProcessState, port: Option<u16>) -> String {
    match state {
        ProcessState::Running => match port {
            Some(port) => format!(":{port}"),
            None => "running".to_owned(),
        },
        ProcessState::Starting => "starting".to_owned(),
        ProcessState::Stopping => "stopping".to_owned(),
        ProcessState::Crashed { .. } | ProcessState::Failed { .. } => "crashed".to_owned(),
        _ => "stopped".to_owned(),
    }
}

/// Returns the dot colour of a service state.
///
/// * `state` - the state.
pub fn state_color(state: &ProcessState) -> egui::Color32 {
    let theme = theme();
    match state {
        ProcessState::Running => theme.ok,
        ProcessState::Starting => theme.primary,
        ProcessState::Stopping => theme.warn,
        ProcessState::Crashed { .. } | ProcessState::Failed { .. } => theme.error_dot,
        _ => theme.disabled,
    }
}
