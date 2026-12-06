// 4.1c: the Web and domains tab of Settings: Web proxy and domains with the DNS rule, and Local HTTPS.

//! The Web and domains tab of the Settings page (spec: 4.1c): the Web proxy and the domain
//! suffix, the DNS server and Windows rule of a custom suffix, local HTTPS, and the Sharing
//! group (drawn by [`super::network`]).

use eframe::egui::{self, Align, Color32, Layout, Ui, Vec2};
use pendevo_core::api::{Command, CoreHandle, DnsView, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::certs::TrustState;
use pendevo_core::nrpt::RuleState;

use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

use super::form::Form;
use super::layout::{build_row, group, rows, setting_row, text_field};
use super::network::{SharingGroup, sharing};

/// Draws Web and domains (4.1c): group Web proxy and domains (with the DNS part under the
/// suffix while a custom suffix is saved), group Local HTTPS and group Sharing.
///
/// * `ui` - the tab.
/// * `form` - the draft.
/// * `snapshot` - the installed Nginx builds, the DNS, HTTPS and Cloudflare state.
/// * `core` - for Set up, Remove, Connect and Disconnect.
/// * `sharing_state` - the typed Cloudflare domain and the Install click.
pub(super) fn web_and_domains_tab(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    sharing_state: &mut SharingGroup,
) {
    group(ui, "Web proxy and domains", |ui| {
        rows(ui, |ui| {
            let proxy_port = &mut form.proxy_port;
            setting_row(ui, "Web proxy port", &[], |ui| {
                text_field(ui, "Web proxy port", proxy_port, 90.0, false);
            });
            build_row(
                ui,
                "Proxy Nginx",
                "Proxy Nginx",
                &mut form.settings.proxy.nginx,
                snapshot,
                ComponentKind::Nginx,
            );
            let suffix_hint = [(
                "Changing it moves every project to the new suffix. A suffix other than .localhost also shows its DNS rule here.",
                false,
            )];
            let domain_suffix = &mut form.domain_suffix;
            setting_row(ui, "Domain suffix", &suffix_hint, |ui| {
                text_field(ui, "Domain suffix", domain_suffix, 160.0, false);
            });
        });
        if snapshot.settings.proxy.domain_suffix != pendevo_core::domains::DEFAULT_SUFFIX {
            ui.add_space(14.0);
            dns_rule(ui, snapshot, core);
        }
    });
    group(ui, "Local HTTPS", |ui| {
        local_https(ui, form, snapshot, core);
    });
    group(ui, "Sharing", |ui| {
        sharing(ui, snapshot, core, sharing_state);
    });
}

/// Draws local HTTPS: its state, the HTTPS port, and Set up HTTPS / Remove (roadmap
/// milestone 12; design updates M).
///
/// * `ui` - the group.
/// * `form` - the draft, for the HTTPS port.
/// * `snapshot` - the HTTPS state.
/// * `core` - for Set up and Remove.
fn local_https(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let https = &snapshot.https;
    let suffix = &snapshot.settings.proxy.domain_suffix;
    let (text, colour) = match https.state {
        TrustState::None => (
            "Off. Set up HTTPS makes a PenDevo CA for this data folder and asks Windows to trust it; projects then open at https:// too."
                .to_owned(),
            theme.muted,
        ),
        TrustState::Made => (
            "Windows does not trust the PenDevo CA, so browsers warn. Set up HTTPS asks again."
                .to_owned(),
            theme.error_text,
        ),
        TrustState::Trusted => (
            format!(
                "On: projects open at {} and still answer on http://.",
                https.url(&format!("<name>.{suffix}"), snapshot.settings.proxy.port)
            ),
            theme.ok,
        ),
    };
    pen::wrapped(ui, &text, theme.body(12.0), colour);
    ui.add_space(8.0);
    let https_port = &mut form.https_port;
    let row = Vec2::new(ui.available_width(), 32.0);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        pen::text(ui, "HTTPS port", theme.body(12.0), theme.ink2);
        text_field(ui, "HTTPS port", https_port, 64.0, false);
        let busy = https.busy;
        let needs_setup = https.state != TrustState::Trusted;
        let setup = PenButton::new("Set up HTTPS")
            .kind(if needs_setup {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            })
            .enabled(!busy && needs_setup);
        if ui.add(setup).clicked() {
            core.send(Command::SetUpHttps);
        }
        if ui
            .add(PenButton::new("Remove").enabled(!busy && https.state != TrustState::None))
            .clicked()
        {
            core.send(Command::RemoveHttps);
        }
    });
    if https.busy {
        ui.add_space(6.0);
        pen::text(
            ui,
            "Waiting for the Windows Security Warning dialog…",
            theme.body(12.0),
            theme.muted,
        );
    }
}

/// Draws the custom suffix's DNS server and Windows rule: their state, Set up / Remove, and the
/// command for running it by hand (spec: "Custom domain suffix").
///
/// * `ui` - the group.
/// * `snapshot` - the DNS state.
/// * `core` - for Set up and Remove.
fn dns_rule(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let dns = &snapshot.dns;
    let suffix = &snapshot.settings.proxy.domain_suffix;
    pen::text(
        ui,
        format!("DNS for .{suffix}"),
        theme.bold(13.0),
        theme.ink,
    );
    ui.add_space(6.0);
    let (server_text, server_colour) = server_state(dns);
    pen::text(ui, &server_text, theme.body(12.0), server_colour);
    ui.add_space(4.0);
    let (rule_text, rule_colour, rule_there) = rule_state(dns, suffix);
    pen::text(ui, &rule_text, theme.body(12.0), rule_colour);
    ui.add_space(8.0);
    dns_buttons(ui, dns, rule_there, core);
    ui.add_space(8.0);
    dns_command(ui, dns);
}

/// Returns the line about PenDevo's DNS server, and its colour.
///
/// * `dns` - the DNS state.
fn server_state(dns: &DnsView) -> (String, Color32) {
    let theme = theme();
    match (&dns.error, dns.running) {
        (Some(error), _) => (error.clone(), theme.error_text),
        (None, true) => (
            "PenDevo's DNS server answers on 127.0.0.1:53.".to_owned(),
            theme.ink2,
        ),
        (None, false) => (
            "PenDevo's DNS server is not running.".to_owned(),
            theme.muted,
        ),
    }
}

/// Returns the line about the Windows rule, its colour, and whether a rule is there to remove.
///
/// * `dns` - the DNS state.
/// * `suffix` - the domain suffix, without its dot.
fn rule_state(dns: &DnsView, suffix: &str) -> (String, Color32, bool) {
    let theme = theme();
    match &dns.rule {
        RuleState::Active => (
            format!("Windows rule: set up. Browsers and tools find *.{suffix}."),
            theme.ok,
            true,
        ),
        RuleState::Missing => (
            format!("Windows rule: missing. *.{suffix} does not resolve until it is set up."),
            theme.error_text,
            false,
        ),
        RuleState::Outdated { names } => (
            format!(
                "Windows rule: set up for {} — set it up again for .{suffix}.",
                names.join(", ")
            ),
            theme.error_text,
            true,
        ),
        RuleState::Unknown => (
            "Windows rule: could not be read.".to_owned(),
            theme.muted,
            false,
        ),
    }
}

/// Draws Set up and Remove with the note beside them.
///
/// * `ui` - the group.
/// * `dns` - the DNS state.
/// * `rule_there` - a rule is set up, so Remove is enabled.
/// * `core` - for Set up and Remove.
fn dns_buttons(ui: &mut Ui, dns: &DnsView, rule_there: bool, core: &CoreHandle) {
    let theme = theme();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let busy = dns.rule_busy;
        let needs_setup = dns.rule != RuleState::Active;
        let setup = PenButton::new("Set up")
            .kind(if needs_setup {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            })
            .enabled(!busy && needs_setup);
        if ui.add(setup).clicked() {
            core.send(Command::SetUpDnsRule);
        }
        if ui
            .add(PenButton::new("Remove").enabled(!busy && rule_there))
            .clicked()
        {
            core.send(Command::RemoveDnsRule);
        }
        let note = if busy {
            "Waiting for the Windows prompt…"
        } else {
            "One Windows prompt."
        };
        pen::text(ui, note, theme.body(12.0), theme.muted);
    });
}

/// Draws the command for setting the rule up by hand, with Copy.
///
/// * `ui` - the group.
/// * `dns` - the DNS state, with the command.
fn dns_command(ui: &mut Ui, dns: &DnsView) {
    let theme = theme();
    pen::text(
        ui,
        "Or run it in Command Prompt (cmd) opened as administrator:",
        theme.body(12.0),
        theme.ink2,
    );
    ui.add_space(4.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let copy_width = 64.0;
        let text_width = ui.available_width() - copy_width - 8.0;
        ui.allocate_ui_with_layout(
            Vec2::new(text_width, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(text_width);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&dns.setup_command)
                            .font(theme.mono(11.0))
                            .color(theme.ink),
                    )
                    .wrap(),
                );
            },
        );
        if ui
            .add(PenButton::new("Copy").min_width(copy_width))
            .clicked()
        {
            ui.ctx().copy_text(dns.setup_command.clone());
        }
    });
}
