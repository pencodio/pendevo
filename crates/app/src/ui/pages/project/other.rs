// General, Node, Environment and Proxy tabs of the project page (no design screens).

//! The smaller settings tabs (spec: Project settings): General, Node, Environment and Proxy.
//! They use the same card and rows as the Runtime tab.

use std::collections::BTreeMap;

use eframe::egui::{self, Ui};
use pendevo_core::api::ProjectView;
use pendevo_core::project::Runtime;
use pendevo_core::templates::choices;

use crate::app::UiState;
use crate::ui::pages::project::form::{self, RUNTIME_ROW, RowStatus};
use crate::ui::pages::project::{changes, is_changed};
use crate::ui::pen;
use crate::ui::theme::theme;

/// Returns "changed · Undo" for a field with an unsaved change.
///
/// * `changed` - whether the field changed.
fn status(changed: bool) -> RowStatus {
    if changed {
        RowStatus::Changed("Undo")
    } else {
        RowStatus::None
    }
}

/// Draws the General tab: name, folder, web root, domain and aliases.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
/// * `suffix` - the domain suffix set in Settings, without its dot.
pub fn general(ui: &mut Ui, state: &mut UiState, view: &ProjectView, suffix: &str) {
    form::title(
        ui,
        "General",
        "Where the project lives and the addresses it answers on.",
    );
    let page = &mut state.project;
    let (Some(saved), Some(draft)) = (page.saved.clone(), page.draft.as_mut()) else {
        return;
    };
    let fields = &mut page.fields;
    let keep_wordpress_address = &mut page.keep_wordpress_address;
    let current = changes(&saved, draft);
    let mut undo: Option<&'static str> = None;
    form::card(ui, |ui| {
        form::row(ui, RUNTIME_ROW, true, "Name", RowStatus::None, |ui| {
            form::fixed_value(ui, view.name(), 260.0);
            form::note(
                ui,
                "The name is also the folder of its logs and settings, so it does not change.",
            );
        });
        form::row(ui, RUNTIME_ROW, false, "Folder", RowStatus::None, |ui| {
            let folder = view.project.folder.display().to_string();
            form::fixed_value(ui, &folder, 360.0);
            form::note(ui, "PenDevo never deletes this folder.");
        });
        if form::row(
            ui,
            RUNTIME_ROW,
            false,
            "Web root",
            status(is_changed(&current, "web_root")),
            |ui| {
                let text = fields
                    .entry("web_root")
                    .or_insert_with(|| draft.web_root.clone());
                if form::text_field(ui, "Web root", text, 200.0, true, false).changed() {
                    draft.web_root = text.trim().trim_matches(['/', '\\']).to_owned();
                }
                form::note(
                    ui,
                    "The served folder inside the project folder, such as public for Laravel. Empty serves the folder itself.",
                );
            },
        ) {
            undo = Some("web_root");
        }
        if form::row(
            ui,
            RUNTIME_ROW,
            false,
            "Domain",
            status(is_changed(&current, "domain")),
            |ui| {
                let text = fields
                    .entry("domain")
                    .or_insert_with(|| domain_name(&draft.domain, suffix));
                let changed = ui
                    .horizontal(|ui| {
                        let response = form::text_field(ui, "Domain", text, 200.0, true, false);
                        let theme = theme();
                        ui.label(
                            egui::RichText::new(format!(".{suffix}"))
                                .font(theme.mono(13.0))
                                .color(theme.muted),
                        );
                        response.changed()
                    })
                    .inner;
                if changed {
                    draft.domain = match choices::full_domain(text, suffix) {
                        Ok(domain) => domain,
                        // A name that is not allowed is kept as typed, so Save says what is
                        // wrong with it.
                        Err(_) => typed_domain(text, suffix),
                    };
                }
                form::note(
                    ui,
                    "Type only the name. The suffix is set in Settings › Web and domains and is the same for every project.",
                );
                if super::wordpress_address_offered(view, &saved, draft) {
                    wordpress_address_choice(ui, view, keep_wordpress_address);
                }
            },
        ) {
            undo = Some("domain");
        }
        if form::row(
            ui,
            RUNTIME_ROW,
            false,
            "Aliases",
            status(is_changed(&current, "aliases")),
            |ui| {
                let text = fields
                    .entry("aliases")
                    .or_insert_with(|| draft.aliases.join(", "));
                if form::text_field(ui, "Aliases", text, 360.0, true, false).changed() {
                    draft.aliases = text
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|alias| !alias.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
                form::note(ui, "Other names for the same project, separated by commas.");
            },
        ) {
            undo = Some("aliases");
        }
    });
    match undo {
        Some("web_root") => draft.web_root = saved.web_root.clone(),
        Some("domain") => draft.domain = saved.domain.clone(),
        Some("aliases") => draft.aliases = saved.aliases.clone(),
        _ => return,
    }
    if let Some(field) = undo {
        fields.remove(field);
    }
}

/// Draws the choice to add the site address settings to `wp-config.php` when the domain of a
/// WordPress project changes; otherwise WordPress redirects to its old address.
///
/// * `ui` - the Domain row.
/// * `view` - the project, with what its folder holds.
/// * `keep` - true when the user unticked the choice.
fn wordpress_address_choice(ui: &mut Ui, view: &ProjectView, keep: &mut bool) {
    let theme = theme();
    ui.add_space(8.0);
    let mut add = !*keep;
    pen::checkbox(
        ui,
        &mut add,
        "Add the site address settings to wp-config.php, so WordPress does not redirect to the old domain",
        true,
    );
    *keep = !add;
    let read_only = matches!(
        view.folder_info.wordpress,
        Some(pendevo_core::wordpress::SiteAddress::Fixed { read_only: true })
    );
    let note = if read_only {
        "wp-config.php is read-only: PenDevo makes it writable for the change and read-only again after. A copy is kept until the change is written."
    } else {
        "A copy is kept until the change is written."
    };
    pen::wrapped(ui, note, theme.body(12.0), theme.muted);
}

/// Returns the part of a domain shown in the Domain field: the domain without the suffix set
/// in Settings, or the whole domain when it ends in another suffix.
///
/// * `domain` - the project's domain, such as `shop.test`.
/// * `suffix` - the suffix set in Settings, without its dot.
fn domain_name(domain: &str, suffix: &str) -> String {
    let ending = format!(".{suffix}");
    match domain.strip_suffix(&ending) {
        Some(name) => name.to_owned(),
        None => domain.to_owned(),
    }
}

/// Returns the domain kept for a name in the Domain field that is not allowed: the name with
/// the suffix set in Settings after it. A typed suffix is not added twice.
///
/// * `typed` - the text of the Domain field.
/// * `suffix` - the suffix set in Settings, without its dot.
fn typed_domain(typed: &str, suffix: &str) -> String {
    let name = typed.trim().to_lowercase();
    let ending = format!(".{suffix}");
    if name.ends_with(&ending) {
        name
    } else {
        format!("{name}{ending}")
    }
}

/// Draws the Node tab: start timeout, `NODE_OPTIONS` and *.localhost resolving.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
/// * `view` - the project.
pub fn node(ui: &mut Ui, state: &mut UiState, view: &ProjectView) {
    form::title(
        ui,
        "Node",
        "How PenDevo starts the project's Node.js processes.",
    );
    let page = &mut state.project;
    let (Some(saved), Some(draft)) = (page.saved.clone(), page.draft.as_mut()) else {
        return;
    };
    let fields = &mut page.fields;
    let runs_node = match &view.project.runtime {
        Runtime::Js(_) => true,
        Runtime::Php(php) => php.node.is_some(),
    };
    if !runs_node {
        form::note(
            ui,
            "This project runs no Node.js commands. Pick a Node.js version in the Runtime tab first.",
        );
        return;
    }
    let options = &mut draft.node;
    let changed = saved.node != *options;
    let mut undo = false;
    form::card(ui, |ui| {
        if form::row(
            ui,
            RUNTIME_ROW,
            true,
            "Start timeout",
            status(changed),
            |ui| {
                ui.horizontal(|ui| {
                    let theme = theme();
                    let text = fields
                        .entry("start_timeout")
                        .or_insert_with(|| options.start_timeout_secs.to_string());
                    if form::text_field(ui, "Start timeout", text, 110.0, true, false).changed()
                        && let Ok(seconds) = text.trim().parse()
                    {
                        options.start_timeout_secs = seconds;
                    }
                    pen::text(ui, "seconds", theme.body(12.0), theme.muted);
                });
                form::note(
                    ui,
                    "How long to wait for the port to answer before the start fails. A first Next.js compile can be slow.",
                );
            },
        ) {
            undo = true;
        }
        form::row(
            ui,
            RUNTIME_ROW,
            false,
            "NODE_OPTIONS",
            RowStatus::None,
            |ui| {
                let text = fields
                    .entry("node_options")
                    .or_insert_with(|| options.node_options.clone());
                if form::text_field(ui, "NODE_OPTIONS", text, 360.0, true, false).changed() {
                    options.node_options = text.clone();
                }
                form::note(ui, "PenDevo puts its own preload in front of these.");
            },
        );
        form::row(
            ui,
            RUNTIME_ROW,
            false,
            "*.localhost",
            RowStatus::None,
            |ui| {
                pen::checkbox(
                    ui,
                    &mut options.resolve_localhost,
                    "Resolve *.localhost (and the custom suffix) to 127.0.0.1 inside the project's Node processes",
                    true,
                );
            },
        );
    });
    if undo {
        *options = saved.node;
        fields.remove("start_timeout");
        fields.remove("node_options");
    }
}

/// Draws the Environment tab: KEY=value lines passed to every process.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
pub fn environment(ui: &mut Ui, state: &mut UiState) {
    let theme = theme();
    form::title(
        ui,
        "Environment",
        "Variables passed to every process of the project, one KEY=value per line.",
    );
    let page = &mut state.project;
    let Some(draft) = page.draft.as_mut() else {
        return;
    };
    let text = page
        .fields
        .entry("environment")
        .or_insert_with(|| environment_text(&draft.environment));
    form::card(ui, |ui| {
        egui::Frame::new()
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                let editor = egui::TextEdit::multiline(text)
                    .font(theme.mono(13.0))
                    .text_color(theme.ink)
                    .desired_rows(8)
                    .desired_width(f32::INFINITY)
                    .hint_text("APP_ENV=local");
                if ui.add(editor).accessible_name("Environment").changed() {
                    draft.environment = parse_environment(text);
                }
            });
    });
    form::note(
        ui,
        "The app's own .env file is left to the framework; these come on top of it.",
    );
}

/// Returns the variables as KEY=value lines.
///
/// * `environment` - the variables.
fn environment_text(environment: &BTreeMap<String, String>) -> String {
    let mut text = String::new();
    for (key, value) in environment {
        text.push_str(key);
        text.push('=');
        text.push_str(value);
        text.push('\n');
    }
    text
}

/// Reads KEY=value lines; lines without a key are skipped.
///
/// * `text` - the lines.
fn parse_environment(text: &str) -> BTreeMap<String, String> {
    let mut environment = BTreeMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || key.starts_with('#') {
            continue;
        }
        environment.insert(key.to_owned(), value.trim().to_owned());
    }
    environment
}

/// Draws the Proxy tab: `proxy_read_timeout` for this project.
///
/// * `ui` - the tab's scroll area.
/// * `state` - the UI state with the draft.
pub fn proxy(ui: &mut Ui, state: &mut UiState) {
    let theme = theme();
    form::title(ui, "Proxy", "How the Web proxy talks to this project.");
    let page = &mut state.project;
    let (Some(saved), Some(draft)) = (page.saved.clone(), page.draft.as_mut()) else {
        return;
    };
    let fields = &mut page.fields;
    let changed = saved.proxy_read_timeout_secs != draft.proxy_read_timeout_secs;
    let mut undo = false;
    form::card(ui, |ui| {
        if form::row(
            ui,
            RUNTIME_ROW,
            true,
            "Read timeout",
            status(changed),
            |ui| {
                ui.horizontal(|ui| {
                    let text = fields
                        .entry("proxy_read_timeout")
                        .or_insert_with(|| draft.proxy_read_timeout_secs.to_string());
                    if form::text_field(ui, "Read timeout", text, 110.0, true, false).changed()
                        && let Ok(seconds) = text.trim().parse()
                    {
                        draft.proxy_read_timeout_secs = seconds;
                    }
                    pen::text(ui, "seconds", theme.body(12.0), theme.muted);
                });
                form::note_with_code(
                    ui,
                    &[
                        ("proxy_read_timeout", true),
                        (" for this project's route. The default is 300 s.", false),
                    ],
                );
            },
        ) {
            undo = true;
        }
    });
    if undo {
        draft.proxy_read_timeout_secs = saved.proxy_read_timeout_secs;
        fields.remove("proxy_read_timeout");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_lines_round_trip() {
        let parsed = parse_environment("APP_ENV=local\n# comment=x\n\nDEBUG = 1\nnot a pair\n");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed["DEBUG"], "1");
        assert_eq!(environment_text(&parsed), "APP_ENV=local\nDEBUG=1\n");
    }
}
