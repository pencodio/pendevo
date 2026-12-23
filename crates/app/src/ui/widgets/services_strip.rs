// 1.1, 1.1h: the Services strip above the project list.

//! One chip per database instance (by its name), the Web proxy and Mailpit, with a status dot
//! and port, and a Manage link to the Services page.

use eframe::egui::{self, Margin, Ui};
use pendevo_core::api::{InstanceStatus, ProcessState, SharedService, Snapshot};

use crate::app::{Page, UiState};
use crate::ui::format::{instance_label, instance_status_text};
use crate::ui::pen;
use crate::ui::theme::theme;

/// The width an instance's name is cut to when the chips do not all fit.
const CUT_NAME_WIDTH: f32 = 160.0;

/// One chip of the strip.
struct StripChip {
    /// The instance's or service's name, cut when the strip is full.
    name: String,
    status: String,
    /// An instance's full name and its engine and version, for the tooltip.
    instance: Option<(String, String)>,
    state: ProcessState,
    page: Page,
}

impl StripChip {
    /// Returns the chip's text, "shop-db · :3307".
    fn text(&self) -> String {
        format!("{} · {}", self.name, self.status)
    }

    fn accessible_name(&self) -> String {
        match &self.instance {
            Some((full_name, _)) => format!("{full_name} · {}", self.status),
            None => self.text(),
        }
    }

    /// Returns the tooltip of an instance's chip: its engine and version, after its full
    /// name when the chip shows it cut. The Web proxy and Mailpit have none.
    fn tooltip(&self) -> Option<String> {
        self.instance.as_ref().map(|(full_name, engine)| {
            if *full_name == self.name {
                engine.clone()
            } else {
                format!("{full_name} · {engine}")
            }
        })
    }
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
        // The instance's own status words (Initializing, Starting...), as on the Databases
        // page; a running one shows its port.
        let status = match instance.status {
            InstanceStatus::Running => format!(":{}", instance.instance.port.0),
            // While it comes up, the time spent: "starting 2:31" (design updates AZ).
            _ => instance_status_text(ui, instance, " ").to_lowercase(),
        };
        let name = instance.instance.name.clone();
        chips.push(StripChip {
            instance: Some((
                name.clone(),
                instance_label(&instance.instance, &snapshot.components),
            )),
            name,
            status,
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
                    // Chips that do not fit before Manage are counted in a "+N more" chip,
                    // so the strip never makes the page wider than the window.
                    let manage_width = 60.0;
                    let more_width = 80.0;
                    let mut room = ui.available_width() - manage_width;
                    let all_width: f32 = chips
                        .iter()
                        .map(|chip| chip_width(ui, &chip.text()) + 10.0)
                        .sum();
                    if all_width > room {
                        for chip in chips.iter_mut().filter(|chip| chip.instance.is_some()) {
                            chip.name = cut_to_width(ui, &chip.name, CUT_NAME_WIDTH);
                        }
                    }
                    let mut shown = 0;
                    for (index, chip) in chips.iter().enumerate() {
                        let width = chip_width(ui, &chip.text()) + 10.0;
                        let is_last = index + 1 == chips.len();
                        let needed = if is_last { width } else { width + more_width };
                        if needed > room {
                            break;
                        }
                        room -= width;
                        shown += 1;
                    }
                    for chip in &chips[..shown] {
                        let color = state_color(&chip.state);
                        let accessible_name = chip.accessible_name();
                        let mut response = pen::chip_with_dot(ui, Some(color), &chip.text())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &accessible_name)
                        });
                        if let Some(tooltip) = chip.tooltip() {
                            response = response.on_hover_text(tooltip);
                        }
                        if response.clicked() {
                            state.navigate(chip.page.clone());
                        }
                    }
                    let hidden = chips.len() - shown;
                    if hidden > 0 {
                        let response = pen::chip(ui, &format!("+{hidden} more"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if response.clicked() {
                            state.navigate(Page::Services);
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

/// Returns the width a chip with a status dot takes, as `pen::chip_with_dot` draws it.
///
/// * `ui` - for measuring the text.
/// * `text` - the label.
fn chip_width(ui: &Ui, text: &str) -> f32 {
    (text_width(ui, text) + 16.0 + 14.0).round()
}

/// Returns the width of a text in the font of the chips.
///
/// * `ui` - for measuring the text.
/// * `text` - the text.
fn text_width(ui: &Ui, text: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme().body(12.0), theme().ink2);
    galley.size().x
}

/// Returns a name that fits a width, cut with "…" when it is longer.
///
/// * `ui` - for measuring the text.
/// * `name` - the name.
/// * `width` - the most the result may take.
fn cut_to_width(ui: &Ui, name: &str, width: f32) -> String {
    if text_width(ui, name) <= width {
        return name.to_owned();
    }
    let mut kept = name.to_owned();
    while kept.pop().is_some() {
        let cut = format!("{kept}…");
        if text_width(ui, &cut) <= width {
            return cut;
        }
    }
    "…".to_owned()
}

/// Returns the chip of a shared service: its name with its state, or "not installed".
///
/// * `name` - the service's name, such as "Mailpit".
/// * `service` - the service's state and version.
/// * `port` - the port shown while it runs.
fn shared_chip(name: &str, service: &SharedService, port: Option<u16>) -> StripChip {
    let status = if service.version.is_none() {
        "not installed".to_owned()
    } else {
        state_text(&service.state, port)
    };
    StripChip {
        name: name.to_owned(),
        status,
        instance: None,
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
        ProcessState::Starting | ProcessState::Waiting { .. } => theme.primary,
        ProcessState::Stopping => theme.warn,
        ProcessState::Crashed { .. } | ProcessState::Failed { .. } => theme.error_dot,
        _ => theme.disabled,
    }
}
