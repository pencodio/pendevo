// 4.1c, 4.1j, 4.1k, 4.1m, 4.1n, 4.1o: the Web and domains tab of Settings: Web proxy and domains with the DNS rule (a refused suffix, 4.1n; the by-hand reg.exe lines, 4.1o), and Local HTTPS (with the CA's last day and Renew, 4.1j; under 90 days a warning, 4.1k; a CA without name limits to renew once, 4.1m).

//! The Web and domains tab of the Settings page (spec: 4.1c): the Web proxy and the domain
//! suffix, the DNS server and Windows rule of a custom suffix, local HTTPS, and the Sharing
//! group (drawn by [`super::network`]).

use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, Ui, Vec2};
use pendevo_core::api::{Command, CoreHandle, DnsView, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::certs::TrustState;
use pendevo_core::nrpt::RuleState;

use crate::app::Dialog;
use crate::ui::format;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;

use super::form::Form;
use super::layout::{
    build_row, group, refused_text_field, rows, setting_row, setting_row_with_colour, text_field,
};
use super::network::{SharingGroup, sharing};

/// Draws Web and domains (4.1c): group Web proxy and domains (with the DNS part under the
/// suffix while a custom suffix is saved), group Local HTTPS and group Sharing.
///
/// * `ui` - the tab.
/// * `form` - the draft.
/// * `snapshot` - the installed Nginx builds, the DNS, HTTPS and Cloudflare state.
/// * `core` - for Set up, Remove, Connect and Disconnect.
/// * `sharing_state` - the typed Cloudflare domain and the Install click.
/// * `dialog` - set to Renew the PenDevo CA (4.3) when Renew is clicked.
pub(super) fn web_and_domains_tab(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    sharing_state: &mut SharingGroup,
    dialog: &mut Option<Dialog>,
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
            suffix_row(ui, form, snapshot);
        });
        if snapshot.settings.proxy.domain_suffix != pendevo_core::domains::DEFAULT_SUFFIX {
            ui.add_space(14.0);
            dns_rule(ui, snapshot, core);
        }
    });
    group(ui, "Local HTTPS", |ui| {
        local_https(ui, form, snapshot, core, dialog);
    });
    group(ui, "Sharing", |ui| {
        sharing(ui, snapshot, core, sharing_state);
    });
}

/// Draws the Domain suffix row: the grey hint, or in its place the red line of a refused
/// suffix with a red border (4.1n), or the amber line of a suffix saved before the reserved
/// list (design updates BH.5, BH.6).
///
/// * `ui` - the group's rows.
/// * `form` - the draft.
/// * `snapshot` - the saved suffix.
fn suffix_row(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let theme = theme();
    let line = form.suffix_line(snapshot);
    let (hint, colour, refused) = match &line {
        Some((text, true)) => (text.as_str(), theme.error_text, true),
        Some((text, false)) => (text.as_str(), theme.warn_text, false),
        None => (
            "Changing it moves every project to the new suffix. A suffix other than .localhost also shows its DNS rule here.",
            theme.muted,
            false,
        ),
    };
    let hint_parts = [(hint, false)];
    let domain_suffix = &mut form.domain_suffix;
    setting_row_with_colour(ui, "Domain suffix", &hint_parts, colour, |ui| {
        if refused {
            refused_text_field(ui, "Domain suffix", domain_suffix, 160.0);
        } else {
            text_field(ui, "Domain suffix", domain_suffix, 160.0, false);
        }
    });
}

/// Draws local HTTPS: its state, the HTTPS port, and Set up HTTPS / Remove (roadmap
/// milestone 12; design updates M).
///
/// * `ui` - the group.
/// * `form` - the draft, for the HTTPS port.
/// * `snapshot` - the HTTPS state.
/// * `core` - for Set up and Remove.
/// * `dialog` - set to Renew the PenDevo CA when Renew is clicked.
fn local_https(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    dialog: &mut Option<Dialog>,
) {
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
        TrustState::Mismatch => (
            pendevo_core::certs::MISMATCH_TEXT.to_owned(),
            theme.error_text,
        ),
    };
    pen::wrapped(ui, &text, theme.body(12.0), colour);
    if https.is_on()
        && let Some(valid_until) = https.valid_until
    {
        ui.add_space(8.0);
        authority_row(ui, https, suffix, valid_until, dialog);
    }
    ui.add_space(8.0);
    let https_port = &mut form.https_port;
    let row = Vec2::new(ui.available_width(), 32.0);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        pen::text(ui, "HTTPS port", theme.body(12.0), theme.ink2);
        text_field(ui, "HTTPS port", https_port, 64.0, false);
        let busy = https.busy;
        // CA files that do not match are removed first (design updates BH.7).
        let can_set_up = https.state != TrustState::Trusted && https.state != TrustState::Mismatch;
        let setup = PenButton::new("Set up HTTPS")
            .kind(if can_set_up {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            })
            .enabled(!busy && can_set_up);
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

/// Draws the CA's last day with Renew (4.1j); under 90 days left the line is a warning (4.1k).
/// A CA that does not sign names under the suffix, or one made before the name limits (4.1m),
/// gets an amber line in its place (design updates BH.2, BH.4).
///
/// * `ui` - the group.
/// * `https` - the HTTPS state.
/// * `suffix` - the saved domain suffix, without its dot.
/// * `valid_until` - the CA's last moment, Unix seconds.
/// * `dialog` - set to Renew the PenDevo CA when Renew is clicked.
fn authority_row(
    ui: &mut Ui,
    https: &pendevo_core::api::HttpsView,
    suffix: &str,
    valid_until: i64,
    dialog: &mut Option<Dialog>,
) {
    let theme = theme();
    let now = i64::try_from(format::now_ms() / 1000).unwrap_or(i64::MAX);
    let day = pendevo_core::certs::day_text(valid_until);
    let (text, warning) = if !https.covers(suffix) {
        (pendevo_core::certs::suffix_not_covered_text(suffix), true)
    } else if https.limits.is_none() {
        (pendevo_core::certs::renew_once_text(suffix), true)
    } else if https.ends_soon(now) {
        (
            authority_warning(&day, https.days_left(now).unwrap_or(0)),
            true,
        )
    } else {
        (format!("Valid until {day}"), false)
    };
    let colour = if warning { theme.warn_text } else { theme.ink2 };
    let renew = PenButton::new("Renew")
        .kind(if warning {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        })
        .enabled(!https.busy);
    let row = Vec2::new(ui.available_width(), 32.0);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if ui.add(renew).clicked() {
            *dialog = Some(Dialog::RenewHttps);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            pen::wrapped(ui, &text, theme.body(12.0), colour);
        });
    });
}

/// Returns the warning shown when the CA has fewer than 90 days left.
///
/// * `day` - the CA's last day, as "14 Feb 2027".
/// * `days` - the whole days left.
fn authority_warning(day: &str, days: i64) -> String {
    let when = match days {
        days if days < 0 => {
            return format!("Ended on {day}. Renew it now: browsers warn on every project.");
        }
        0 => format!("Valid until {day}, which is today"),
        1 => format!("Valid until {day}, 1 day from now"),
        days => format!("Valid until {day}, {days} days from now"),
    };
    format!("{when}. Renew it before then, or browsers warn on every project.")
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
        "Or paste these lines into Command Prompt (cmd) opened as administrator; each line runs in turn:",
        theme.body(12.0),
        theme.ink2,
    );
    ui.add_space(6.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let copy_width = 64.0;
        let text_width = ui.available_width() - copy_width - 8.0;
        ui.allocate_ui_with_layout(
            Vec2::new(text_width, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(text_width);
                // Design updates BI.3: one line per step in a grey inset.
                Frame::new()
                    .fill(theme.subtle)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // Long registry keys break anywhere, as in the design.
                        let mut job = egui::text::LayoutJob::single_section(
                            dns.setup_command.clone(),
                            egui::TextFormat::simple(theme.mono(11.0), theme.ink),
                        );
                        job.wrap.break_anywhere = true;
                        ui.add(egui::Label::new(job).wrap());
                    });
            },
        );
        if ui
            .add(PenButton::new("Copy").min_width(copy_width))
            .clicked()
        {
            // A line break after the last line, so a paste runs them all.
            ui.ctx()
                .copy_text(pendevo_core::nrpt::by_hand_copy(&dns.setup_command));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::authority_warning;

    #[test]
    fn the_warning_counts_the_days_left() {
        assert_eq!(
            authority_warning("14 Feb 2027", 76),
            "Valid until 14 Feb 2027, 76 days from now. Renew it before then, or browsers warn on every project."
        );
        assert!(authority_warning("14 Feb 2027", 1).contains(", 1 day from now."));
        assert!(authority_warning("14 Feb 2027", 0).contains(", which is today."));
        assert_eq!(
            authority_warning("14 Feb 2027", -3),
            "Ended on 14 Feb 2027. Renew it now: browsers warn on every project."
        );
    }
}
