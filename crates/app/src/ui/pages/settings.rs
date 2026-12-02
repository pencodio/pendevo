// 4.1: Settings.

//! The Settings page (spec: 4.1): General, New project defaults, Web proxy and port ranges,
//! PHP defaults, Database instances, Network and logs, and Sharing. Changes are kept in a draft until
//! Save; Reset drops the draft.

use std::path::PathBuf;

use eframe::egui::{self, Align, Layout, Margin, Pos2, Rect, ScrollArea, Ui, UiBuilder, Vec2};
use pendevo_core::api::{CloudflareTask, Command, CoreHandle, OpenTarget, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::certs::TrustState;
use pendevo_core::nrpt::RuleState;
use pendevo_core::ports::Port;
use pendevo_core::settings::{CloseAction, Settings, TerminalChoice, WebServerKind};

use crate::app::{Dialog, UiState};
use crate::ui::dialogs;
use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::card_row;

/// Forms keep at most this width (spec: UI rules 14).
const MAX_WIDTH: f32 = 1000.0;

/// Space between fields in a card row.
const FIELD_GAP: f32 = 12.0;

/// The choices of When the window is closed, in the order of [`CloseAction`].
const CLOSE_ACTIONS: [(CloseAction, &str); 3] = [
    (CloseAction::Ask, "Ask each time"),
    (CloseAction::KeepInTray, "Keep running in the tray"),
    (CloseAction::Quit, "Stop everything and quit"),
];

/// The choices of Terminal, in the order of [`TerminalChoice`].
const TERMINALS: [(TerminalChoice, &str); 4] = [
    (TerminalChoice::Auto, "Auto (pwsh 7 → PowerShell → cmd)"),
    (TerminalChoice::Pwsh, "PowerShell 7 (pwsh)"),
    (TerminalChoice::WindowsPowershell, "Windows PowerShell"),
    (TerminalChoice::Cmd, "cmd"),
];

/// What the Settings page remembers.
#[derive(Debug, Clone, Default)]
pub struct SettingsState {
    /// The draft; `None` until the page is first drawn, and after Save or Reset.
    pub form: Option<Form>,
    /// The user unticked "Add the site address settings" in the Change the domain suffix
    /// confirmation.
    pub keep_wordpress_address: bool,
    /// The domain typed in Sharing when Cloudflare did not say which one was picked.
    pub cloudflare_domain: String,
}

/// The draft: the settings, with the typed fields kept as text so a half-typed number is not
/// lost.
#[derive(Debug, Clone)]
pub struct Form {
    pub settings: Settings,
    pub projects_folder: String,
    pub proxy_port: String,
    pub https_port: String,
    pub web: String,
    pub node: String,
    pub fastcgi: String,
    pub mysql: String,
    pub postgresql: String,
    pub redis: String,
    /// "1025 / 8025".
    pub mailpit: String,
    pub memory_limit: String,
    pub upload_max_filesize: String,
    pub max_execution_time: String,
    pub date_timezone: String,
    /// The domain suffix as typed, such as ".test".
    pub domain_suffix: String,
    pub download_proxy: String,
    pub max_log_size: String,
    pub editor: String,
}

impl Form {
    /// Fills the draft from saved settings.
    ///
    /// * `settings` - the saved settings.
    /// * `snapshot` - the folders, for the default projects folder.
    pub fn from_settings(settings: &Settings, snapshot: &Snapshot) -> Form {
        let projects_folder = settings
            .projects_folder
            .clone()
            .unwrap_or_else(|| snapshot.folders.projects.clone());
        Form {
            settings: settings.clone(),
            projects_folder: projects_folder.display().to_string(),
            proxy_port: settings.proxy.port.0.to_string(),
            https_port: settings.proxy.https_port.0.to_string(),
            web: settings.ports.web.0.to_string(),
            node: settings.ports.node.0.to_string(),
            fastcgi: settings.ports.fastcgi.0.to_string(),
            mysql: settings.ports.mysql.0.to_string(),
            postgresql: settings.ports.postgresql.0.to_string(),
            redis: settings.ports.redis.0.to_string(),
            mailpit: format!(
                "{} / {}",
                settings.ports.mailpit_smtp.0, settings.ports.mailpit_ui.0
            ),
            memory_limit: settings.php.memory_limit.clone(),
            upload_max_filesize: settings.php.upload_max_filesize.clone(),
            max_execution_time: settings.php.max_execution_time.to_string(),
            date_timezone: settings.php.date_timezone.clone(),
            domain_suffix: format!(".{}", settings.proxy.domain_suffix),
            download_proxy: settings.download_proxy.clone(),
            max_log_size: settings.max_log_size_mb.to_string(),
            editor: settings.editor.clone(),
        }
    }

    /// Turns the draft into settings.
    ///
    /// * `snapshot` - the folders, for the default projects folder.
    ///
    /// Returns the settings, or what is wrong with a field.
    pub fn build(&self, snapshot: &Snapshot) -> Result<Settings, String> {
        let mut settings = self.settings.clone();
        // Other pages change these while the draft is open; the draft never holds them back.
        settings.terminal_path = snapshot.settings.terminal_path.clone();
        settings.projects_view = snapshot.settings.projects_view.clone();
        let folder = self.projects_folder.trim();
        settings.projects_folder =
            if folder.is_empty() || std::path::Path::new(folder) == snapshot.folders.projects {
                None
            } else {
                Some(PathBuf::from(folder))
            };
        settings.proxy.port = port("Web proxy port", &self.proxy_port)?;
        settings.proxy.https_port = port("HTTPS port", &self.https_port)?;
        if settings.proxy.https_port == settings.proxy.port {
            return Err("The HTTPS port must differ from the Web proxy port.".to_owned());
        }
        settings.proxy.domain_suffix =
            pendevo_core::domains::normalize_suffix(&self.domain_suffix)?;
        settings.ports.web = port("Project web servers", &self.web)?;
        settings.ports.node = port("Node apps", &self.node)?;
        settings.ports.fastcgi = port("PHP FastCGI", &self.fastcgi)?;
        settings.ports.mysql = port("MySQL", &self.mysql)?;
        settings.ports.postgresql = port("PostgreSQL", &self.postgresql)?;
        settings.ports.redis = port("Redis", &self.redis)?;
        let Some((smtp, inbox)) = self.mailpit.split_once('/') else {
            return Err(
                "Mailpit needs two ports: SMTP / inbox, for example 1025 / 8025.".to_owned(),
            );
        };
        settings.ports.mailpit_smtp = port("Mailpit SMTP", smtp)?;
        settings.ports.mailpit_ui = port("Mailpit inbox", inbox)?;
        settings.php.memory_limit = size("memory_limit", &self.memory_limit)?;
        settings.php.upload_max_filesize = size("upload_max_filesize", &self.upload_max_filesize)?;
        settings.php.max_execution_time = self.max_execution_time.trim().parse().map_err(|_| {
            "max_execution_time is a number of seconds (0 for no limit).".to_owned()
        })?;
        settings.php.date_timezone = self.date_timezone.trim().to_owned();
        if settings.php.date_timezone.is_empty() {
            return Err("date.timezone is empty; UTC is a safe choice.".to_owned());
        }
        settings.download_proxy = self.download_proxy.trim().to_owned();
        settings.max_log_size_mb = match self
            .max_log_size
            .trim()
            .trim_end_matches("MB")
            .trim()
            .parse()
        {
            Ok(megabytes) if megabytes > 0 => megabytes,
            _ => return Err("Max size of one log file is a number of MB, at least 1.".to_owned()),
        };
        settings.editor = self.editor.trim().to_owned();
        Ok(settings)
    }
}

/// Reads a port field.
///
/// * `name` - the field's name, for the message.
/// * `text` - what was typed.
fn port(name: &str, text: &str) -> Result<Port, String> {
    match text.trim().parse::<u16>() {
        Ok(number) if number > 0 => Ok(Port(number)),
        _ => Err(format!("{name} is not a port (1 to 65535).")),
    }
}

/// Reads a size such as "512M" or "1G".
///
/// * `name` - the field's name, for the message.
/// * `text` - what was typed.
fn size(name: &str, text: &str) -> Result<String, String> {
    let text = text.trim();
    let digits = text.trim_end_matches(['K', 'M', 'G', 'k', 'm', 'g']);
    if text.is_empty()
        || digits.is_empty()
        || !digits.chars().all(|character| character.is_ascii_digit())
    {
        return Err(format!("{name} is a size such as 512M or 1G."));
    }
    Ok(text.to_uppercase())
}

/// Draws the Settings page.
///
/// * `ui` - the central panel.
/// * `state` - the UI state with the draft.
/// * `snapshot` - the saved settings, folders and installed versions.
/// * `core` - for Save and the links.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let save_shortcut = state.save_shortcut;
    let mut form = state
        .settings
        .form
        .take()
        .unwrap_or_else(|| Form::from_settings(&snapshot.settings, snapshot));
    let full = ui.max_rect();
    let right = (full.left() + 32.0 + MAX_WIDTH).min(full.right() - 32.0);
    let rect = Rect::from_min_max(
        Pos2::new(full.left() + 32.0, full.top() + 24.0),
        Pos2::new(right, full.bottom()),
    );
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut page;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let built = form.build(snapshot);
    let changed = match &built {
        Ok(settings) => settings != &snapshot.settings,
        Err(_) => true,
    };
    let mut save = false;
    let mut reset = false;
    pen::text_and_buttons(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let can_save = changed && built.is_ok();
            let clicked = ui
                .add(PenButton::primary("Save").enabled(can_save))
                .clicked();
            if clicked || (save_shortcut && can_save) {
                save = true;
            }
            if ui.add(PenButton::new("Reset").enabled(changed)).clicked() {
                reset = true;
            }
            if let Err(problem) = &built {
                pen::text(ui, problem.as_str(), theme.body(12.0), theme.error_text);
            }
        },
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                pen::text(ui, "Settings", theme.bold(24.0), theme.ink);
                pen::text(
                    ui,
                    "Apply to the whole app. Project settings live in each project.",
                    theme.body(13.0),
                    theme.muted,
                );
            });
        },
    );
    ui.add_space(14.0);
    let mut orphans_clicked = false;
    let mut sharing_state = SharingCard {
        domain: std::mem::take(&mut state.settings.cloudflare_domain),
        install: false,
    };
    ScrollArea::vertical()
        .id_salt("settings")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(rect.width());
            let padding = Margin::symmetric(16, 14);
            card_row::pair(
                ui,
                "settings-0",
                padding,
                &mut form,
                |ui, form| general(ui, form, snapshot),
                |ui, form| defaults(ui, form, snapshot),
            );
            ui.add_space(card_row::GAP);
            card_row::pair_with_stack(
                ui,
                "settings-1",
                padding,
                &mut form,
                |ui, form| proxy_and_domains(ui, form, snapshot, core),
                php_defaults,
                port_ranges,
            );
            ui.add_space(card_row::GAP);
            card_row::single(ui, padding, &mut form, |ui, form| {
                network_and_logs(ui, form, snapshot, core, &mut orphans_clicked)
            });
            ui.add_space(card_row::GAP);
            card_row::single(ui, padding, &mut sharing_state, |ui, sharing_state| {
                sharing(ui, snapshot, core, sharing_state)
            });
            ui.add_space(24.0);
        });
    state.settings.cloudflare_domain = sharing_state.domain;
    if orphans_clicked {
        state.dialog = Some(Dialog::Orphans);
    }
    if sharing_state.install {
        state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Cloudflared)));
    }
    if save && let Ok(settings) = built {
        if settings.proxy.domain_suffix != snapshot.settings.proxy.domain_suffix {
            // The confirmation lists the renamed domains, then saves.
            state.dialog = Some(Dialog::ChangeSuffix(Box::new(settings)));
            state.settings.keep_wordpress_address = false;
            state.settings.form = Some(form);
            return;
        }
        // The engine applies the save a moment later; until then the snapshot still holds the
        // old settings, so the draft starts from what was just saved, not from the snapshot.
        let saved = Form::from_settings(&settings, snapshot);
        core.send(Command::SaveSettings(Box::new(settings)));
        state.settings.form = Some(saved);
        return;
    }
    if reset {
        state.settings.form = None;
        return;
    }
    state.settings.form = Some(form);
}

/// Draws a card title.
///
/// * `ui` - the card.
/// * `title` - the title.
fn card_title(ui: &mut Ui, title: &str) {
    let theme = theme();
    pen::text(ui, title, theme.bold(17.0), theme.ink);
    ui.add_space(8.0);
}

/// One field of a row: its label, and what draws it at a given width.
type Field<'a> = (&'a str, Box<dyn FnOnce(&mut Ui, f32) + 'a>);

/// Draws fields side by side, each with its label above it.
///
/// * `ui` - the card.
/// * `columns` - how many columns the card's width is split into.
/// * `fields` - each field's label and content.
fn field_row(ui: &mut Ui, columns: usize, fields: Vec<Field<'_>>) {
    let width = ui.available_width();
    let column = ((width - FIELD_GAP * (columns as f32 - 1.0)) / columns as f32).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = FIELD_GAP;
        for (label, content) in fields {
            ui.allocate_ui_with_layout(
                Vec2::new(column, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.set_width(column);
                    if !label.is_empty() {
                        pen::text(ui, label, theme().body(12.0), theme().ink2);
                        ui.add_space(4.0);
                    }
                    content(ui, column);
                },
            );
        }
    });
    ui.add_space(10.0);
}

/// Draws a text field.
///
/// * `ui` - the field's column.
/// * `name` - its name for screen readers.
/// * `text` - its text.
/// * `width` - its width.
/// * `mono` - whether it holds a path or a value.
fn text_field(ui: &mut Ui, name: &str, text: &mut String, width: f32, mono: bool) {
    form::text_field(ui, name, text, width, mono, false);
}

/// Draws a dropdown of builds (design updates T): "Newest" first, then each usable build by
/// its folder name. A pick saves the build id.
///
/// * `ui` - the field's column.
/// * `name` - its name for screen readers.
/// * `value` - the picked build id; `None` for the newest. A version saved by an older
///   PenDevo picks the build it resolves to, and stays as it is until another build is picked.
/// * `snapshot` - the installed builds.
/// * `kind` - the component.
/// * `width` - its width.
fn build_select(
    ui: &mut Ui,
    name: &str,
    value: &mut Option<String>,
    snapshot: &Snapshot,
    kind: ComponentKind,
    width: f32,
) {
    let components = &snapshot.components;
    let builds = components.usable_builds(kind);
    let mut pins: Vec<Option<String>> = vec![None];
    let mut newest = form::BuildChoice::plain("Newest");
    if let Some(first) = builds.first() {
        newest = newest.with_note(&first.folder_name);
    }
    let mut choices = vec![newest];
    for build in &builds {
        pins.push(Some(format::build_pin(build)));
        choices.push(form::BuildChoice::of_build(build));
    }
    let saved_build = value
        .as_deref()
        .and_then(|saved| components.build(kind, saved))
        .filter(|build| build.is_usable());
    let mut index = match (value.as_deref(), saved_build) {
        (None, _) => 0,
        (Some(_), Some(found)) => builds
            .iter()
            .position(|build| std::ptr::eq(*build, found))
            .map_or(0, |position| position + 1),
        (Some(saved), None) => {
            // The build was removed: Newest is used until another one is picked.
            pins.push(Some(saved.to_owned()));
            choices.push(
                form::BuildChoice::nothing(&components.version_of(kind, saved))
                    .with_note("missing, the newest is used"),
            );
            pins.len() - 1
        }
    };
    if form::build_select(ui, name, &mut index, &choices, width, 30.0)
        && let Some(pin) = pins.get(index)
    {
        *value = pin.clone();
    }
}

/// Draws General: folders, restart, terminal.
///
/// * `ui` - the card.
/// * `form` - the draft.
/// * `snapshot` - the folders and what Auto found.
fn general(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let theme = theme();
    card_title(ui, "General");
    let data = snapshot.folders.data.display().to_string();
    let projects_folder = &mut form.projects_folder;
    // One folder per row: paths are long, and half a row cuts most of them.
    field_row(
        ui,
        1,
        vec![(
            "Data folder",
            Box::new(|ui: &mut Ui, width: f32| {
                form::fixed_value(ui, &data, width);
            }),
        )],
    );
    field_row(
        ui,
        1,
        vec![(
            "Projects folder",
            Box::new(|ui: &mut Ui, width: f32| {
                text_field(ui, "Projects folder", projects_folder, width, true);
            }),
        )],
    );
    dialogs::paragraph(
        ui,
        &[
            ("Default: next to ", dialogs::Part::Plain),
            ("pendevo.exe", dialogs::Part::Code),
            (
                ", created on first start if missing. Moving the data folder comes with a later version; a new projects folder applies to new projects.",
                dialogs::Part::Plain,
            ),
        ],
        12.0,
        theme.muted,
        theme.ink2,
    );
    for warning in &snapshot.folders.warnings {
        ui.add_space(6.0);
        pen::wrapped(ui, warning.as_str(), theme.body(12.0), theme.warn_text);
    }
    ui.add_space(12.0);
    let settings = &mut form.settings;
    let mut restart = settings.restart_running_projects;
    // One setting per row, like the folders above.
    pen::checkbox(
        ui,
        &mut restart,
        egui::RichText::new("Restart projects that were running when PenDevo closed")
            .font(theme.body(13.0))
            .color(theme.ink),
        true,
    );
    ui.add_space(12.0);
    settings.restart_running_projects = restart;
    let mut close_action = CLOSE_ACTIONS
        .iter()
        .position(|(choice, _)| *choice == settings.close_action)
        .unwrap_or(0);
    field_row(
        ui,
        1,
        vec![(
            "When the window is closed",
            Box::new(|ui: &mut Ui, width: f32| {
                let choices: Vec<String> = CLOSE_ACTIONS
                    .iter()
                    .map(|(_, name)| (*name).to_owned())
                    .collect();
                form::select(
                    ui,
                    "When the window is closed",
                    &mut close_action,
                    &choices,
                    width,
                );
                ui.add_space(6.0);
                pen::wrapped(
                    ui,
                    "In the tray, projects and services keep running; click the tray icon to open \
                     PenDevo, or right-click it to quit.",
                    theme.body(12.0),
                    theme.muted,
                );
            }),
        )],
    );
    settings.close_action = CLOSE_ACTIONS[close_action].0;
    ui.add_space(12.0);
    let mut terminal = TERMINALS
        .iter()
        .position(|(choice, _)| *choice == settings.terminal)
        .unwrap_or(0);
    let auto = format!(
        "Used by Open terminal here. Auto found {}.",
        if snapshot.auto_terminal.is_empty() {
            "nothing yet"
        } else {
            snapshot.auto_terminal.as_str()
        }
    );
    field_row(
        ui,
        1,
        vec![(
            "Terminal",
            Box::new(|ui: &mut Ui, width: f32| {
                let choices: Vec<String> = TERMINALS
                    .iter()
                    .map(|(_, name)| (*name).to_owned())
                    .collect();
                form::select(ui, "Terminal", &mut terminal, &choices, width);
                ui.add_space(6.0);
                pen::wrapped(ui, auto.as_str(), theme.body(12.0), theme.muted);
            }),
        )],
    );
    settings.terminal = TERMINALS[terminal].0;
}

/// Draws New project defaults.
///
/// * `ui` - the card.
/// * `form` - the draft.
/// * `snapshot` - the installed versions.
fn defaults(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    card_title(ui, "New project defaults");
    let defaults = &mut form.settings.defaults;
    let mut server = if defaults.web_server == WebServerKind::Nginx {
        1
    } else {
        0
    };
    let (php, node) = (&mut defaults.php, &mut defaults.node);
    field_row(
        ui,
        3,
        vec![
            (
                "PHP",
                Box::new(|ui: &mut Ui, width: f32| {
                    build_select(ui, "Default PHP", php, snapshot, ComponentKind::Php, width)
                }),
            ),
            (
                "Web server",
                Box::new(|ui: &mut Ui, width: f32| {
                    let choices = ["Apache".to_owned(), "Nginx".to_owned()];
                    form::select(ui, "Default web server", &mut server, &choices, width);
                }),
            ),
            (
                "Node.js",
                Box::new(|ui: &mut Ui, width: f32| {
                    build_select(
                        ui,
                        "Default Node.js",
                        node,
                        snapshot,
                        ComponentKind::Node,
                        width,
                    )
                }),
            ),
        ],
    );
    defaults.web_server = if server == 1 {
        WebServerKind::Nginx
    } else {
        WebServerKind::Apache
    };
    let (apache, nginx, bun) = (&mut defaults.apache, &mut defaults.nginx, &mut defaults.bun);
    field_row(
        ui,
        3,
        vec![
            (
                "Apache version",
                Box::new(|ui: &mut Ui, width: f32| {
                    build_select(
                        ui,
                        "Default Apache",
                        apache,
                        snapshot,
                        ComponentKind::Apache,
                        width,
                    )
                }),
            ),
            (
                "Nginx version",
                Box::new(|ui: &mut Ui, width: f32| {
                    build_select(
                        ui,
                        "Default Nginx",
                        nginx,
                        snapshot,
                        ComponentKind::Nginx,
                        width,
                    )
                }),
            ),
            (
                "Bun",
                Box::new(|ui: &mut Ui, width: f32| {
                    build_select(ui, "Default Bun", bun, snapshot, ComponentKind::Bun, width)
                }),
            ),
        ],
    );
}

/// Draws the Web proxy and domains card: the proxy port and Nginx, the domain suffix with the
/// DNS rule right under it while a custom suffix is saved, and local HTTPS.
///
/// * `ui` - the card.
/// * `form` - the draft.
/// * `snapshot` - the installed Nginx versions, the DNS and HTTPS state.
/// * `core` - for Set up and Remove.
fn proxy_and_domains(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, core: &CoreHandle) {
    card_title(ui, "Web proxy and domains");
    let proxy_nginx = &mut form.settings.proxy.nginx;
    let proxy_port = &mut form.proxy_port;
    field_row(
        ui,
        3,
        vec![
            (
                "Web proxy port",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "Web proxy port", proxy_port, width, false)
                }),
            ),
            (
                "Proxy Nginx",
                Box::new(|ui: &mut Ui, width: f32| {
                    build_select(
                        ui,
                        "Proxy Nginx",
                        proxy_nginx,
                        snapshot,
                        ComponentKind::Nginx,
                        width,
                    )
                }),
            ),
        ],
    );
    let domain_suffix = &mut form.domain_suffix;
    field_row(
        ui,
        3,
        vec![(
            "Domain suffix",
            Box::new(|ui: &mut Ui, width: f32| {
                text_field(ui, "Domain suffix", domain_suffix, width, true)
            }),
        )],
    );
    if snapshot.settings.proxy.domain_suffix != pendevo_core::domains::DEFAULT_SUFFIX {
        dns_rule(ui, snapshot, core);
        ui.add_space(12.0);
    }
    local_https(ui, form, snapshot, core);
}

/// Draws the port ranges: the first port tried for each kind of service.
///
/// * `ui` - the card.
/// * `form` - the draft.
fn port_ranges(ui: &mut Ui, form: &mut Form) {
    card_title(ui, "Port ranges (first port tried)");
    let (web, node, fastcgi) = (&mut form.web, &mut form.node, &mut form.fastcgi);
    field_row(
        ui,
        3,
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
        ],
    );
    let (mysql, postgresql, redis) = (&mut form.mysql, &mut form.postgresql, &mut form.redis);
    field_row(
        ui,
        3,
        vec![
            (
                "MySQL and MariaDB",
                Box::new(|ui: &mut Ui, width: f32| text_field(ui, "MySQL", mysql, width, false)),
            ),
            (
                "PostgreSQL",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "PostgreSQL", postgresql, width, false)
                }),
            ),
            (
                "Redis",
                Box::new(|ui: &mut Ui, width: f32| text_field(ui, "Redis", redis, width, false)),
            ),
        ],
    );
    let mailpit = &mut form.mailpit;
    field_row(
        ui,
        3,
        vec![(
            "Mailpit SMTP / inbox",
            Box::new(|ui: &mut Ui, width: f32| {
                text_field(ui, "Mailpit SMTP / inbox", mailpit, width, false)
            }),
        )],
    );
}

/// Draws local HTTPS: its state, the HTTPS port, and Set up HTTPS / Remove (roadmap
/// milestone 12; design updates M).
///
/// * `ui` - the card.
/// * `form` - the draft, for the HTTPS port.
/// * `snapshot` - the HTTPS state.
/// * `core` - for Set up and Remove.
fn local_https(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let https = &snapshot.https;
    pen::text(ui, "Local HTTPS", theme.bold(13.0), theme.ink);
    ui.add_space(6.0);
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
    ui.horizontal(|ui| {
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
            .add(PenButton::new("Remove").enabled(!busy && https.is_on()))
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
/// * `ui` - the card.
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
    let (server_text, server_colour) = match (&dns.error, dns.running) {
        (Some(error), _) => (error.clone(), theme.error_text),
        (None, true) => (
            "PenDevo's DNS server answers on 127.0.0.1:53.".to_owned(),
            theme.ink2,
        ),
        (None, false) => (
            "PenDevo's DNS server is not running.".to_owned(),
            theme.muted,
        ),
    };
    pen::text(ui, &server_text, theme.body(12.0), server_colour);
    ui.add_space(4.0);
    let (rule_text, rule_colour, rule_there) = match &dns.rule {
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
    };
    pen::text(ui, &rule_text, theme.body(12.0), rule_colour);
    ui.add_space(8.0);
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
    ui.add_space(8.0);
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

/// Draws PHP defaults.
///
/// * `ui` - the card.
/// * `form` - the draft.
fn php_defaults(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    card_title(ui, "PHP defaults (each project can override)");
    let (memory, upload, time) = (
        &mut form.memory_limit,
        &mut form.upload_max_filesize,
        &mut form.max_execution_time,
    );
    field_row(
        ui,
        3,
        vec![
            (
                "memory_limit",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "memory_limit", memory, width, true)
                }),
            ),
            (
                "upload_max_filesize",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "upload_max_filesize", upload, width, true)
                }),
            ),
            (
                "max_execution_time",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "max_execution_time", time, width, true)
                }),
            ),
        ],
    );
    let timezone = &mut form.date_timezone;
    let display_errors = &mut form.settings.php.display_errors;
    field_row(
        ui,
        3,
        vec![
            (
                "date.timezone",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "date.timezone", timezone, width, true)
                }),
            ),
            (
                "",
                Box::new(|ui: &mut Ui, _width: f32| {
                    ui.add_space(24.0);
                    pen::checkbox(
                        ui,
                        display_errors,
                        egui::RichText::new("display_errors")
                            .font(theme.body(13.0))
                            .color(theme.ink),
                        true,
                    );
                }),
            ),
        ],
    );
}

/// What the Sharing card changes besides commands.
struct SharingCard {
    /// The domain typed when Cloudflare did not say which one was picked.
    domain: String,
    /// Install cloudflared was clicked.
    install: bool,
}

/// Draws Sharing: what sharing does, and Connect or Disconnect Cloudflare for the user's own
/// domain (milestone 14).
///
/// * `ui` - the card.
/// * `snapshot` - the Cloudflare account and the installed components.
/// * `core` - for Connect, Cancel, Disconnect and the typed domain.
/// * `card` - the typed domain and the Install click.
fn sharing(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, card: &mut SharingCard) {
    let theme = theme();
    let cloudflare = &snapshot.cloudflare;
    card_title(ui, "Sharing");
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
        return;
    }
    match cloudflare.task {
        Some(CloudflareTask::Connecting) => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                pen::text(
                    ui,
                    "Waiting for you to log in and pick a domain in the browser…",
                    theme.body(13.0),
                    theme.ink2,
                );
                if let Some(url) = &cloudflare.login_url
                    && ui.add(PenButton::new("Open the login page")).clicked()
                {
                    core.send(Command::Open(OpenTarget::Url(url.clone())));
                }
                if ui.add(PenButton::new("Cancel")).clicked() {
                    core.send(Command::CancelCloudflareConnect);
                }
            });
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
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            pen::text(ui, "Not connected.", theme.body(13.0), theme.ink2);
            if ui.add(PenButton::primary("Connect Cloudflare")).clicked() {
                core.send(Command::ConnectCloudflare);
            }
        });
        return;
    }
    let tunnel = cloudflare.tunnel.clone().unwrap_or_default();
    pen::text_and_buttons(
        ui,
        |ui| {
            if ui.add(PenButton::new("Disconnect")).clicked() {
                core.send(Command::DisconnectCloudflare);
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

/// Draws Network and logs, with the links to PenDevo's log, diagnostics, updates and Clean
/// up orphans.
///
/// * `ui` - the card.
/// * `form` - the draft.
/// * `snapshot` - the data folder.
/// * `core` - for the links.
/// * `orphans` - set when Clean up orphans was clicked; the caller opens the dialog.
fn network_and_logs(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    orphans: &mut bool,
) {
    let theme = theme();
    card_title(ui, "Network and logs");
    let (proxy, size) = (&mut form.download_proxy, &mut form.max_log_size);
    field_row(
        ui,
        2,
        vec![
            (
                "HTTP proxy for downloads",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "HTTP proxy for downloads", proxy, width, true);
                }),
            ),
            (
                "Max size of one log file (MB)",
                Box::new(|ui: &mut Ui, width: f32| {
                    text_field(ui, "Max size of one log file", size, width, false)
                }),
            ),
        ],
    );
    let editor = &mut form.editor;
    field_row(
        ui,
        1,
        vec![(
            "Editor for code and logs",
            Box::new(|ui: &mut Ui, width: f32| {
                text_field(ui, "Editor for code and logs", editor, width, true);
            }),
        )],
    );
    pen::wrapped(
        ui,
        "A log over the limit is rotated while it runs (two old files kept). The editor opens project folders (Open in editor) and log files; leave it empty to use Windows defaults. Leave the proxy empty to connect directly.",
        theme.body(12.0),
        theme.muted,
    );
    ui.add_space(10.0);
    let paths = snapshot.folders.paths();
    let logs = paths.logs();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if pen::link(ui, "Open PenDevo log", 12.0).clicked() {
            core.send(Command::Open(OpenTarget::InEditor(paths.app_log())));
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Show logs folder", 12.0).clicked() {
            core.send(Command::Open(OpenTarget::Folder(logs.clone())));
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Copy diagnostics", 12.0).clicked() {
            let native = ui
                .ctx()
                .input(|input| input.viewport().native_pixels_per_point);
            let scaling_percent = native.map(crate::ui::format::percent);
            core.send(Command::CopyDiagnostics { scaling_percent });
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Check for updates", 12.0).clicked() {
            core.send(Command::CheckForUpdates);
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Clean up orphans", 12.0).clicked() {
            core.send(Command::FindOrphans);
            *orphans = true;
        }
    });
}
