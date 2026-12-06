// 1.4, 1.4b, 1.4f, 1.4g: the On start line and the notes of New project.

//! The lower part of New project (spec: 1.4 and 1.4b): the On start summary with Edit, the
//! line on mail and databases, and the grey note that says what the template does.

use eframe::egui::{self, Stroke, Ui, text::LayoutJob};
use pendevo_core::api::Snapshot;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::project::{Commands, InstallStep, JsEngine, Template};
use pendevo_core::templates::{node_minimum, scaffold_line};

use crate::ui::dialogs::{self, Part};
use crate::ui::format;
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;

use super::Actions;
use super::form::{Form, RuntimeKind};
use super::runtime::leaves_out_old_node;

/// Draws the On start summary line with Edit.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `actions` - Edit.
pub(super) fn on_start_line(ui: &mut Ui, form: &Form, actions: &mut Actions) {
    let theme = theme();
    let commands = form.shown_commands();
    let js = form.runtime != RuntimeKind::Php;
    egui::Frame::new()
        .stroke(Stroke::new(theme.stroke_line, theme.line))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            pen::text_and_buttons(
                ui,
                |ui| {
                    let edit = PenButton::new("Edit").size(ButtonSize::Small);
                    if ui
                        .add(edit)
                        .accessible_name("Edit on start commands")
                        .clicked()
                    {
                        actions.edit_commands = true;
                    }
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    pen::text(ui, "On start", theme.body(13.0), theme.ink);
                    let job = summary(commands.as_ref(), js, ui.available_width() - 4.0);
                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                    ui.label(galley);
                },
            );
        });
}

/// Returns the On start summary on one line, cut with "…": the install steps and processes,
/// for example "`composer install` if composer.json exists · no extra processes".
///
/// * `commands` - the commands; `None` when they come from the folder.
/// * `js` - the project runs Node.js or Bun.
/// * `width` - the room for the line.
fn summary(commands: Option<&Commands>, js: bool, width: f32) -> LayoutJob {
    let theme = theme();
    let plain = egui::TextFormat::simple(theme.body(13.0), theme.muted);
    let code = egui::TextFormat::simple(theme.mono(13.0), theme.ink);
    let mut job = LayoutJob::default();
    match commands {
        None => job.append(
            "Read from the folder when the project is created",
            0.0,
            plain,
        ),
        Some(commands) if js && commands.processes.is_empty() => job.append(
            "Nothing yet · PenDevo suggests one when package.json appears",
            0.0,
            plain,
        ),
        Some(commands) => {
            // One step says when it runs; several are only named (1.4f).
            let single = commands.install.len() == 1;
            for (index, step) in commands.install.iter().enumerate() {
                if index > 0 {
                    job.append(", ", 0.0, plain.clone());
                }
                let (command, file) = match step {
                    InstallStep::Composer => ("composer install", "composer.json"),
                    InstallStep::Node => ("npm install", "package.json"),
                    InstallStep::Bun => ("bun install", "package.json"),
                };
                job.append(command, 0.0, code.clone());
                if single {
                    job.append(&format!(" if {file} exists"), 0.0, plain.clone());
                }
            }
            if !commands.install.is_empty() {
                job.append(" · ", 0.0, plain.clone());
            }
            match commands.processes.split_first() {
                None => job.append("no extra processes", 0.0, plain),
                Some((first, rest)) => {
                    job.append("runs ", 0.0, plain.clone());
                    job.append(&first.command, 0.0, code);
                    if !rest.is_empty() {
                        job.append(&format!(" and {} more", rest.len()), 0.0, plain);
                    }
                }
            }
        }
    }
    job.wrap.max_width = width.max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job
}

/// Draws the muted line under On start (1.4): where mail from PHP goes, and where databases
/// are made. Node.js and Bun projects get only the second sentence.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - Mailpit's port.
/// * `actions` - the Databases link.
pub(super) fn services_note(ui: &mut Ui, form: &Form, snapshot: &Snapshot, actions: &mut Actions) {
    let theme = theme();
    let small = theme.body(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if form.runtime == RuntimeKind::Php {
            let mail_port = snapshot
                .mailpit
                .port
                .unwrap_or(snapshot.settings.ports.mailpit_smtp);
            pen::text(
                ui,
                "Mail from PHP goes to Mailpit (",
                small.clone(),
                theme.muted,
            );
            pen::text(ui, format!(":{mail_port}"), theme.mono(12.0), theme.muted);
            pen::text(ui, "). ", small.clone(), theme.muted);
        }
        pen::text(ui, "Create databases in ", small.clone(), theme.muted);
        if pen::link(ui, "Databases", 12.0).clicked() {
            actions.open_databases = true;
        }
        pen::text(ui, ".", small, theme.muted);
    });
}

/// Draws the grey note that says what the template does.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - the domain suffix, and the Node.js builds the template leaves out.
pub(super) fn template_note(ui: &mut Ui, form: &Form, snapshot: &Snapshot) {
    let theme = theme();
    let texts = NoteTexts::new(form, snapshot);
    let mut parts = template_parts(form, &texts);
    let reason = old_node_reason(form, snapshot);
    if !reason.is_empty() {
        parts.push((reason.as_str(), Part::Plain));
    }
    egui::Frame::new()
        .fill(theme.subtle)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            dialogs::paragraph(ui, &parts, 12.0, theme.ink2, theme.ink2);
        });
}

/// The texts of the template note that are built from the form.
struct NoteTexts {
    /// The project's full domain, such as `shop.localhost`.
    domain: String,
    /// The start of the Blank Node.js or Bun note.
    intro: String,
    /// The first setup command the Blank Node.js or Bun note suggests.
    create_one: &'static str,
    /// The second setup command the Blank Node.js or Bun note suggests.
    create_two: &'static str,
    /// The command PenDevo runs for Next.js, Nuxt and Vite.
    scaffold: String,
    /// The start of the Blank PHP note.
    blank_php_intro: String,
    /// The end of the Blank PHP note, naming the web server.
    blank_php_end: String,
    /// The start of the Laravel note, naming the PHP.
    laravel_intro: String,
}

impl NoteTexts {
    /// Builds the texts from the form.
    ///
    /// * `form` - the form.
    /// * `snapshot` - the domain suffix and the versions of the picked builds.
    fn new(form: &Form, snapshot: &Snapshot) -> NoteTexts {
        let suffix = &snapshot.settings.proxy.domain_suffix;
        let domain = format!("{}.{suffix}", form.domain);
        let engine = form.engine();
        let engine_name = format!(
            "{} {}",
            format::engine_full_name(engine),
            format::short_version(form.js_version(), 1)
        );
        let (create_one, create_two) = if engine == JsEngine::Bun {
            ("bun create astro@latest .", "bun create hono@latest .")
        } else {
            ("npm create astro@latest .", "npm create hono@latest .")
        };
        let intro = format!(
            "PenDevo creates an empty folder and opens a terminal with {engine_name} on PATH. Run any setup tool there, for example "
        );
        let scaffold = scaffold_line(form.template, engine, form.vite).unwrap_or_default();
        let php_name = format!(
            "PHP {}",
            format::short_version(
                &snapshot
                    .components
                    .version_of(ComponentKind::Php, &form.php),
                2
            )
        );
        let php_node_name = form.php_node_pin().map(|pin| {
            format!(
                "Node.js {}",
                format::short_version(
                    &snapshot.components.version_of(ComponentKind::Node, &pin),
                    1
                )
            )
        });
        let blank_php_intro = format!(
            "PenDevo creates an empty folder and opens a terminal with {} on PATH. Run any setup tool there, for example ",
            blank_php_tools(&php_name, php_node_name.as_deref())
        );
        let blank_php_end = format!(
            " {} serves the folder as soon as the project starts; nothing is written into it.",
            format::web_server_name(form.web_server)
        );
        let laravel_intro = format!(
            "Composer installs the newest Laravel that runs on {php_name} (needs Composer 2). "
        );
        NoteTexts {
            domain,
            intro,
            create_one,
            create_two,
            scaffold,
            blank_php_intro,
            blank_php_end,
            laravel_intro,
        }
    }
}

/// Returns the parts of the template note, before the line on old Node.js builds.
///
/// * `form` - the form.
/// * `texts` - the texts built from the form.
fn template_parts<'a>(form: &Form, texts: &'a NoteTexts) -> Vec<(&'a str, Part)> {
    match form.template {
        Template::Blank if form.runtime != RuntimeKind::Php => vec![
            (texts.intro.as_str(), Part::Plain),
            (texts.create_one, Part::Code),
            (" or ", Part::Plain),
            (texts.create_two, Part::Code),
            (" The project shows ", Part::Plain),
            ("Not set up yet", Part::Bold),
            (" until it has a start command.", Part::Plain),
        ],
        Template::Blank => vec![
            (texts.blank_php_intro.as_str(), Part::Plain),
            (
                "composer create-project laravel/laravel:^10.0 .",
                Part::Code,
            ),
            (texts.blank_php_end.as_str(), Part::Plain),
        ],
        Template::Joomla => vec![
            (
                "The latest Joomla full package is downloaded from GitHub. After the project starts, open ",
                Part::Plain,
            ),
            (texts.domain.as_str(), Part::Code),
            (" to finish the Joomla installer.", Part::Plain),
        ],
        Template::WordPress => vec![
            (
                "The latest WordPress is downloaded from wordpress.org. After the project starts, open ",
                Part::Plain,
            ),
            (texts.domain.as_str(), Part::Code),
            (" to finish the WordPress installer.", Part::Plain),
        ],
        Template::Laravel => vec![
            (texts.laravel_intro.as_str(), Part::Plain),
            ("npm install", Part::Code),
            (" and ", Part::Plain),
            ("npm run build", Part::Code),
            (
                " run once when the project is created. For Vite's hot reload, run ",
                Part::Plain,
            ),
            ("npm run dev", Part::Code),
            (
                " in a terminal (the terminal icon on the project's row).",
                Part::Plain,
            ),
        ],
        Template::NextJs | Template::Nuxt | Template::Vite => vec![
            ("PenDevo runs ", Part::Plain),
            (texts.scaffold.as_str(), Part::Code),
            (
                " in the empty folder. The first start installs the packages.",
                Part::Plain,
            ),
        ],
        Template::Existing => vec![(
            "PenDevo uses the files already in the folder and changes nothing in them. Its composer.json and package.json fill in the On start commands.",
            Part::Plain,
        )],
    }
}

/// Returns the line that says why Node.js builds older than the template needs are not
/// offered; empty when none is left out.
///
/// * `form` - the form.
/// * `snapshot` - the Node.js builds and releases.
fn old_node_reason(form: &Form, snapshot: &Snapshot) -> String {
    match node_minimum(form.template) {
        Some(minimum)
            if (form.template == Template::Laravel || form.runtime == RuntimeKind::Node)
                && leaves_out_old_node(snapshot, minimum) =>
        {
            let who = match form.template {
                Template::Laravel | Template::Vite => "Vite",
                other => format::template_name(other),
            };
            format!(
                " {who} needs Node.js {}; older builds are not offered.",
                minimum.text
            )
        }
        _ => String::new(),
    }
}

/// Returns what the terminal of a Blank PHP project has on PATH, for its note (1.4g): "PHP 8.4
/// and Composer", or "PHP 8.4, Composer and Node.js 24" with a Node.js chosen.
///
/// * `php_name` - the PHP, such as "PHP 8.4".
/// * `node_name` - the chosen Node.js, such as "Node.js 24"; `None` for None.
fn blank_php_tools(php_name: &str, node_name: Option<&str>) -> String {
    match node_name {
        Some(node_name) => format!("{php_name}, Composer and {node_name}"),
        None => format!("{php_name} and Composer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_php_note_names_the_chosen_node() {
        assert_eq!(blank_php_tools("PHP 8.4", None), "PHP 8.4 and Composer");
        assert_eq!(
            blank_php_tools("PHP 8.4", Some("Node.js 24")),
            "PHP 8.4, Composer and Node.js 24"
        );
    }
}
