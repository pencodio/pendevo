// 4.1, 4.1b, 4.1c, 4.1d, 4.1e, 4.1f, 4.1g, 4.1h, 4.1i: Settings in four tabs, with Updates in General.

//! The Settings page (spec: 4.1; design updates V): four tabs under the title (General, New
//! projects, Web and domains, Ports and network), each with its groups. Changes are kept in one
//! draft for all tabs until Save; Reset drops the draft. A tab with unsaved edits shows a dot
//! after its name, red when one of its fields is typed wrong.

use std::path::PathBuf;

use eframe::egui::{
    self, Align, CornerRadius, Layout, Margin, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{
    CloudflareTask, Command, CoreHandle, OpenTarget, Snapshot, TaskKind, TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::certs::TrustState;
use pendevo_core::nrpt::RuleState;
use pendevo_core::ports::Port;
use pendevo_core::setting_changes::settings_changes;
use pendevo_core::settings::{CloseAction, Settings, TerminalChoice, WebServerKind};

use crate::app::{Dialog, UiState};
use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, ButtonKind, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};
use crate::ui::widgets::outside_changes::{self, Choice, OutsideChange};

/// Forms keep at most this width (spec: UI rules 14).
const MAX_WIDTH: f32 = 1000.0;

/// Space between fields that sit side by side with their label above.
const FIELD_GAP: f32 = 16.0;

/// The width of the label column of a setting row.
const LABEL_WIDTH: f32 = 180.0;

/// The widest field of a setting row.
const FIELD_WIDTH: f32 = 300.0;

/// Space between the columns of a setting row.
const COLUMN_GAP: f32 = 16.0;

/// Space between setting rows.
const ROW_GAP: f32 = 8.0;

/// The height of a field.
const FIELD_HEIGHT: f32 = 30.0;

/// The height of the tab row, from the top of a tab's text box to the line under the row.
const TAB_ROW_HEIGHT: f32 = 33.0;

/// The widest the error message beside Reset gets before it wraps.
const MESSAGE_WIDTH: f32 = 280.0;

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

/// A tab of the Settings page (design updates V).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    /// Folders, closing, terminal, editor and logs (4.1).
    #[default]
    General,
    /// The default builds and the PHP defaults (4.1b).
    NewProjects,
    /// The Web proxy, the domain suffix and its DNS rule, local HTTPS and Sharing (4.1c).
    WebAndDomains,
    /// The port ranges and the HTTP proxy for downloads (4.1d).
    PortsAndNetwork,
}

impl SettingsTab {
    /// Every tab, in the order of the tab row.
    pub const ALL: [SettingsTab; 4] = [
        SettingsTab::General,
        SettingsTab::NewProjects,
        SettingsTab::WebAndDomains,
        SettingsTab::PortsAndNetwork,
    ];

    /// Returns the tab's name, as the tab row and the error message show it.
    pub fn name(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::NewProjects => "New projects",
            SettingsTab::WebAndDomains => "Web and domains",
            SettingsTab::PortsAndNetwork => "Ports and network",
        }
    }
}

/// What the tab row shows after a tab's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMark {
    /// Nothing: the tab's fields are as saved.
    None,
    /// A blue dot: a field of the tab is changed and not saved yet.
    Changed,
    /// A red dot: a field of the tab is typed wrong, so Save is greyed out.
    Wrong,
}

/// A field typed wrong: the tab it is on and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub tab: SettingsTab,
    pub message: String,
}

impl FieldError {
    /// Returns the message shown left of Reset, naming the tab first, for example "Web and
    /// domains: the HTTPS port must differ from the Web proxy port."
    pub fn text(&self) -> String {
        format!("{}: {}", self.tab.name(), self.message)
    }
}

/// What the Settings page remembers while PenDevo runs.
#[derive(Debug, Clone, Default)]
pub struct SettingsState {
    /// The draft; `None` until the page is first drawn, and after Save or Reset.
    pub form: Option<Form>,
    /// The open tab; General after a restart.
    pub tab: SettingsTab,
    /// The user unticked "Add the site address settings" in the Change the domain suffix
    /// confirmation.
    pub keep_wordpress_address: bool,
    /// The domain typed in Sharing when Cloudflare did not say which one was picked.
    pub cloudflare_domain: String,
    /// Settings changed outside the page while the draft has unsaved edits (4.1e).
    pub outside_changes: Vec<OutsideChange>,
    /// The settings as they were when the draft was filled, after the page's own Save, after
    /// Keep my edits and after Load the new values; a change of the real settings is a change
    /// made elsewhere (roadmap 22.12).
    pub baseline: Option<Settings>,
    /// The page's own Save is on its way to the engine: the settings before it, and when it
    /// was sent (egui time, seconds). Until the snapshot moves away from them, a difference
    /// is not a change made elsewhere.
    pub pending_save: Option<(Settings, f64)>,
    /// The sidebar's Update available was clicked: General scrolls to its Updates group on
    /// the next frame.
    pub reveal_updates: bool,
}

/// How long the page waits for its own Save to show in the snapshot before it looks for
/// changes made elsewhere again.
const SAVE_WAIT_SECS: f64 = 5.0;

impl SettingsState {
    /// Starts the draft over from settings the page has just sent to the engine with Save.
    ///
    /// * `settings` - the settings sent.
    /// * `snapshot` - the snapshot before the save, for the folders.
    /// * `now` - egui's clock, in seconds.
    pub fn saved_by_page(&mut self, settings: &Settings, snapshot: &Snapshot, now: f64) {
        self.form = Some(Form::from_settings(settings, snapshot));
        self.baseline = Some(settings.clone());
        self.pending_save = Some((snapshot.settings.clone(), now));
        self.outside_changes.clear();
    }

    /// Compares the real settings with the page's starting copy: with no unsaved edits the
    /// draft simply takes the new values; with unsaved edits the band lists what changed
    /// elsewhere.
    ///
    /// * `form` - the draft.
    /// * `snapshot` - the real settings.
    /// * `now` - egui's clock, in seconds.
    fn follow_real_settings(&mut self, form: &mut Form, snapshot: &Snapshot, now: f64) {
        let current = &snapshot.settings;
        let components = &snapshot.components;
        if let Some((before, sent)) = &self.pending_save {
            let landed = !settings_changes(before, current, components).is_empty();
            if !landed && now - sent < SAVE_WAIT_SECS {
                return;
            }
            self.pending_save = None;
        }
        let Some(baseline) = &self.baseline else {
            self.baseline = Some(current.clone());
            return;
        };
        let changes = settings_changes(baseline, current, components);
        if changes.is_empty() {
            self.baseline = Some(current.clone());
            self.outside_changes.clear();
            return;
        }
        if form.has_edits(baseline, snapshot) {
            self.outside_changes = changes;
        } else {
            *form = Form::from_settings(current, snapshot);
            self.baseline = Some(current.clone());
            self.outside_changes.clear();
        }
    }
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
    pub mongodb: String,
    pub redis: String,
    pub meilisearch: String,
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
            mongodb: settings.ports.mongodb.0.to_string(),
            redis: settings.ports.redis.0.to_string(),
            meilisearch: settings.ports.meilisearch.0.to_string(),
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
    /// Returns the settings, or what is wrong: the first wrong field of each tab, in the order
    /// of the tab row.
    pub fn build(&self, snapshot: &Snapshot) -> Result<Settings, Vec<FieldError>> {
        let mut settings = self.settings.clone();
        // Other pages change these while the draft is open; the draft never holds them back.
        settings.terminal_path = snapshot.settings.terminal_path.clone();
        settings.pendevo_command = snapshot.settings.pendevo_command;
        settings.projects_view = snapshot.settings.projects_view.clone();
        settings.databases_folded = snapshot.settings.databases_folded.clone();
        settings.mailpit_build = snapshot.settings.mailpit_build.clone();
        let results = [
            (
                SettingsTab::General,
                self.apply_general(&mut settings, snapshot),
            ),
            (
                SettingsTab::NewProjects,
                self.apply_new_projects(&mut settings),
            ),
            (
                SettingsTab::WebAndDomains,
                self.apply_web_and_domains(&mut settings),
            ),
            (
                SettingsTab::PortsAndNetwork,
                self.apply_ports_and_network(&mut settings),
            ),
        ];
        let errors: Vec<FieldError> = results
            .into_iter()
            .filter_map(|(tab, result)| result.err().map(|message| FieldError { tab, message }))
            .collect();
        if errors.is_empty() {
            Ok(settings)
        } else {
            Err(errors)
        }
    }

    /// Puts the typed fields of General into the settings.
    ///
    /// * `settings` - the settings to change.
    /// * `snapshot` - the folders, for the default projects folder.
    ///
    /// Returns what is wrong with the first wrong field.
    fn apply_general(&self, settings: &mut Settings, snapshot: &Snapshot) -> Result<(), String> {
        let folder = self.projects_folder.trim();
        settings.projects_folder =
            if folder.is_empty() || std::path::Path::new(folder) == snapshot.folders.projects {
                None
            } else {
                Some(PathBuf::from(folder))
            };
        settings.editor = self.editor.trim().to_owned();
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
        Ok(())
    }

    /// Puts the typed fields of New projects (the PHP defaults) into the settings.
    ///
    /// * `settings` - the settings to change.
    ///
    /// Returns what is wrong with the first wrong field.
    fn apply_new_projects(&self, settings: &mut Settings) -> Result<(), String> {
        settings.php.memory_limit = size("memory_limit", &self.memory_limit)?;
        settings.php.upload_max_filesize = size("upload_max_filesize", &self.upload_max_filesize)?;
        settings.php.max_execution_time = self.max_execution_time.trim().parse().map_err(|_| {
            "max_execution_time is a number of seconds (0 for no limit).".to_owned()
        })?;
        settings.php.date_timezone = self.date_timezone.trim().to_owned();
        if settings.php.date_timezone.is_empty() {
            return Err("date.timezone is empty; UTC is a safe choice.".to_owned());
        }
        Ok(())
    }

    /// Puts the typed fields of Web and domains into the settings.
    ///
    /// * `settings` - the settings to change.
    ///
    /// Returns what is wrong with the first wrong field.
    fn apply_web_and_domains(&self, settings: &mut Settings) -> Result<(), String> {
        settings.proxy.port = port("Web proxy port", &self.proxy_port)?;
        settings.proxy.https_port = port("HTTPS port", &self.https_port)?;
        if settings.proxy.https_port == settings.proxy.port {
            return Err("the HTTPS port must differ from the Web proxy port.".to_owned());
        }
        settings.proxy.domain_suffix =
            pendevo_core::domains::normalize_suffix(&self.domain_suffix)?;
        Ok(())
    }

    /// Puts the typed fields of Ports and network into the settings.
    ///
    /// * `settings` - the settings to change.
    ///
    /// Returns what is wrong with the first wrong field.
    fn apply_ports_and_network(&self, settings: &mut Settings) -> Result<(), String> {
        settings.ports.web = port("Project web servers", &self.web)?;
        settings.ports.node = port("Node apps", &self.node)?;
        settings.ports.fastcgi = port("PHP FastCGI", &self.fastcgi)?;
        settings.ports.mysql = port("MySQL", &self.mysql)?;
        settings.ports.postgresql = port("PostgreSQL", &self.postgresql)?;
        settings.ports.mongodb = port("MongoDB", &self.mongodb)?;
        settings.ports.redis = port("Redis", &self.redis)?;
        settings.ports.meilisearch = port("Meilisearch", &self.meilisearch)?;
        let Some((smtp, inbox)) = self.mailpit.split_once('/') else {
            return Err(
                "Mailpit needs two ports: SMTP / inbox, for example 1025 / 8025.".to_owned(),
            );
        };
        settings.ports.mailpit_smtp = port("Mailpit SMTP", smtp)?;
        settings.ports.mailpit_ui = port("Mailpit inbox", inbox)?;
        settings.download_proxy = self.download_proxy.trim().to_owned();
        Ok(())
    }

    /// Returns whether the draft differs from settings: a typed field, or a value the page
    /// shows.
    ///
    /// * `settings` - the settings the draft started from.
    /// * `snapshot` - the folders and installed builds.
    pub fn has_edits(&self, settings: &Settings, snapshot: &Snapshot) -> bool {
        let start = Form::from_settings(settings, snapshot);
        if SettingsTab::ALL
            .iter()
            .any(|tab| self.tab_changed(&start, *tab))
        {
            return true;
        }
        match self.build(snapshot) {
            Ok(built) => !settings_changes(settings, &built, &snapshot.components).is_empty(),
            Err(_) => true,
        }
    }

    /// Returns whether a field of a tab differs from the saved settings. Typed fields are
    /// compared without the spaces around them.
    ///
    /// * `saved` - the draft filled from the saved settings.
    /// * `tab` - the tab.
    pub fn tab_changed(&self, saved: &Form, tab: SettingsTab) -> bool {
        let typed = |mine: &str, theirs: &str| mine.trim() != theirs.trim();
        let (draft, old) = (&self.settings, &saved.settings);
        match tab {
            SettingsTab::General => {
                typed(&self.projects_folder, &saved.projects_folder)
                    || draft.restart_running_projects != old.restart_running_projects
                    || draft.check_for_updates_daily != old.check_for_updates_daily
                    || draft.close_action != old.close_action
                    || draft.terminal != old.terminal
                    || typed(&self.editor, &saved.editor)
                    || typed(&self.max_log_size, &saved.max_log_size)
            }
            SettingsTab::NewProjects => {
                draft.defaults != old.defaults
                    || draft.php != old.php
                    || typed(&self.memory_limit, &saved.memory_limit)
                    || typed(&self.upload_max_filesize, &saved.upload_max_filesize)
                    || typed(&self.max_execution_time, &saved.max_execution_time)
                    || typed(&self.date_timezone, &saved.date_timezone)
            }
            SettingsTab::WebAndDomains => {
                draft.proxy != old.proxy
                    || typed(&self.proxy_port, &saved.proxy_port)
                    || typed(&self.https_port, &saved.https_port)
                    || typed(&self.domain_suffix, &saved.domain_suffix)
            }
            SettingsTab::PortsAndNetwork => {
                typed(&self.web, &saved.web)
                    || typed(&self.node, &saved.node)
                    || typed(&self.fastcgi, &saved.fastcgi)
                    || typed(&self.mysql, &saved.mysql)
                    || typed(&self.postgresql, &saved.postgresql)
                    || typed(&self.mongodb, &saved.mongodb)
                    || typed(&self.redis, &saved.redis)
                    || typed(&self.meilisearch, &saved.meilisearch)
                    || typed(&self.mailpit, &saved.mailpit)
                    || typed(&self.download_proxy, &saved.download_proxy)
            }
        }
    }
}

/// Returns what the tab row shows after a tab's name.
///
/// * `form` - the draft.
/// * `saved` - the draft filled from the saved settings.
/// * `errors` - the fields typed wrong.
/// * `tab` - the tab.
pub fn tab_mark(form: &Form, saved: &Form, errors: &[FieldError], tab: SettingsTab) -> TabMark {
    if errors.iter().any(|error| error.tab == tab) {
        TabMark::Wrong
    } else if form.tab_changed(saved, tab) {
        TabMark::Changed
    } else {
        TabMark::None
    }
}

/// Returns the error message shown left of Reset: the open tab's own error first, else the
/// first one.
///
/// * `errors` - the fields typed wrong.
/// * `open` - the open tab.
pub fn error_message(errors: &[FieldError], open: SettingsTab) -> Option<String> {
    errors
        .iter()
        .find(|error| error.tab == open)
        .or_else(|| errors.first())
        .map(FieldError::text)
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
/// * `state` - the UI state with the draft and the open tab.
/// * `snapshot` - the saved settings, folders and installed versions.
/// * `core` - for Save and the links.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let theme = theme();
    let save_shortcut = state.save_shortcut;
    let now = ui.input(|input| input.time);
    let mut form = match state.settings.form.take() {
        Some(form) => form,
        None => {
            state.settings.baseline = Some(snapshot.settings.clone());
            state.settings.outside_changes.clear();
            Form::from_settings(&snapshot.settings, snapshot)
        }
    };
    state
        .settings
        .follow_real_settings(&mut form, snapshot, now);
    let baseline = state
        .settings
        .baseline
        .clone()
        .unwrap_or_else(|| snapshot.settings.clone());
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
    let errors: &[FieldError] = match &built {
        Ok(_) => &[],
        Err(errors) => errors,
    };
    let saved = Form::from_settings(&baseline, snapshot);
    let marks = SettingsTab::ALL.map(|tab| tab_mark(&form, &saved, errors, tab));
    let changed = match &built {
        Ok(settings) => {
            !settings_changes(&baseline, settings, &snapshot.components).is_empty()
                || marks.iter().any(|mark| *mark != TabMark::None)
        }
        Err(_) => true,
    };
    let message = error_message(errors, state.settings.tab);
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
            if let Some(message) = &message {
                error_text(ui, message);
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
    if !state.settings.outside_changes.is_empty() {
        match outside_changes::show(ui, &state.settings.outside_changes) {
            Some(Choice::KeepMyEdits) => {
                // The draft stays; Save writes it over what changed elsewhere.
                state.settings.outside_changes.clear();
                state.settings.baseline = Some(snapshot.settings.clone());
            }
            Some(Choice::LoadTheNewValues) => {
                state.settings.outside_changes.clear();
                reset = true;
            }
            None => {}
        }
        ui.add_space(12.0);
    }
    tab_row(ui, &mut state.settings.tab, &marks);
    ui.add_space(14.0);
    let tab = state.settings.tab;
    let mut orphans_clicked = false;
    let mut update_clicked: Option<String> = None;
    let reveal_updates = std::mem::take(&mut state.settings.reveal_updates);
    let mut sharing_state = SharingGroup {
        domain: std::mem::take(&mut state.settings.cloudflare_domain),
        install: false,
        cancelling: std::mem::take(&mut state.cancelling),
    };
    ScrollArea::vertical()
        .id_salt(("settings", tab.name()))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 12.0);
            ui.set_width(rect.width());
            match tab {
                SettingsTab::General => {
                    let links = Links {
                        orphans: &mut orphans_clicked,
                        cancelling: &mut sharing_state.cancelling,
                        update: &mut update_clicked,
                        reveal_updates,
                    };
                    general_tab(ui, &mut form, snapshot, core, links)
                }
                SettingsTab::NewProjects => new_projects_tab(ui, &mut form, snapshot),
                SettingsTab::WebAndDomains => {
                    web_and_domains_tab(ui, &mut form, snapshot, core, &mut sharing_state)
                }
                SettingsTab::PortsAndNetwork => ports_and_network_tab(ui, &mut form),
            }
            ui.add_space(8.0);
        });
    state.settings.cloudflare_domain = sharing_state.domain;
    state.cancelling = sharing_state.cancelling;
    if orphans_clicked {
        state.dialog = Some(Dialog::Orphans);
    }
    if let Some(version) = update_clicked {
        state.dialog = Some(Dialog::Update(version));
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
        core.send(Command::SaveSettings(Box::new(settings.clone())));
        state.settings.saved_by_page(&settings, snapshot, now);
        return;
    }
    if reset {
        // The draft is filled again from the real settings, which become the new starting copy.
        state.settings.form = None;
        state.settings.outside_changes.clear();
        return;
    }
    state.settings.form = Some(form);
}

/// Draws the error message left of Reset, right-aligned and wrapped at [`MESSAGE_WIDTH`].
///
/// * `ui` - the header's right-to-left button row.
/// * `message` - the message.
fn error_text(ui: &mut Ui, message: &str) {
    let theme = theme();
    let mut job = egui::text::LayoutJob::single_section(
        message.to_owned(),
        egui::TextFormat::simple(theme.body(12.0), theme.error_text),
    );
    job.wrap.max_width = MESSAGE_WIDTH;
    job.halign = Align::RIGHT;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    // Right-aligned text is laid out to end at the position it is painted at.
    ui.painter()
        .galley(rect.right_top(), galley, theme.error_text);
}

/// Draws the tab row: each tab's name with its dot, the open tab underlined, and a line under
/// the row (drawn like the log tabs of 3.4).
///
/// * `ui` - the page.
/// * `open` - the open tab; a click changes it.
/// * `marks` - what each tab shows after its name, in the order of [`SettingsTab::ALL`].
fn tab_row(ui: &mut Ui, open: &mut SettingsTab, marks: &[TabMark; 4]) {
    let theme = theme();
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, TAB_ROW_HEIGHT), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(row.left(), row.bottom() - 0.5),
            Pos2::new(row.right(), row.bottom() - 0.5),
        ],
        theme.line_stroke(),
    );
    let padding = 14.0;
    let dot_gap = 6.0;
    let dot_size = 7.0;
    let mut left = row.left();
    for (tab, mark) in SettingsTab::ALL.iter().zip(marks) {
        let picked = *tab == *open;
        let (font, colour) = if picked {
            (theme.bold(13.0), theme.ink)
        } else {
            (theme.body(13.0), theme.muted)
        };
        let galley =
            ui.fonts_mut(|fonts| fonts.layout_no_wrap(tab.name().to_owned(), font, colour));
        let dot_room = if *mark == TabMark::None {
            0.0
        } else {
            dot_gap + dot_size
        };
        let tab_width = padding + galley.size().x + dot_room + padding;
        let tab_rect = Rect::from_min_max(
            Pos2::new(left, row.top()),
            Pos2::new(left + tab_width, row.bottom()),
        );
        let response = ui
            .interact(
                tab_rect,
                ui.scope_id().with(("settings-tab", tab.name())),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let response = response.accessible_name(tab.name());
        if response.clicked() {
            *open = *tab;
        }
        let text_top = row.top() + 7.0;
        let text_colour = if !picked && response.hovered() {
            theme.ink
        } else {
            colour
        };
        let text_size = galley.size();
        ui.painter()
            .galley(Pos2::new(left + padding, text_top), galley, text_colour);
        let dot_colour = match mark {
            TabMark::None => None,
            TabMark::Changed => Some(theme.primary),
            TabMark::Wrong => Some(theme.error_dot),
        };
        if let Some(dot_colour) = dot_colour {
            let center = Pos2::new(
                left + padding + text_size.x + dot_gap + dot_size / 2.0,
                text_top + text_size.y / 2.0,
            );
            ui.painter()
                .circle_filled(center, dot_size / 2.0, dot_colour);
        }
        if picked {
            ui.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(tab_rect.left(), row.bottom() - 2.0),
                    Pos2::new(tab_rect.right(), row.bottom()),
                ),
                CornerRadius::ZERO,
                theme.primary,
            );
        }
        left += tab_width + 4.0;
    }
}

/// Draws a group of a tab: a white box with a small heading.
///
/// * `ui` - the tab.
/// * `title` - the heading.
/// * `content` - draws what is under the heading.
///
/// Returns the box's response, so a caller can scroll to it.
fn group(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) -> egui::Response {
    let theme = theme();
    let padding = Margin {
        left: 16,
        right: 16,
        top: 12,
        bottom: 14,
    };
    pen::card(padding)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            pen::text(ui, title, theme.bold(14.0), theme.ink);
            ui.add_space(10.0);
            content(ui);
        })
        .response
}

/// Draws setting rows one under the other, [`ROW_GAP`] apart.
///
/// * `ui` - the group.
/// * `rows` - draws the rows.
fn rows(ui: &mut Ui, rows: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, ROW_GAP);
        rows(ui);
    });
}

/// A grey hint beside a field: (text, mono) parts.
type Hint<'a> = &'a [(&'a str, bool)];

/// Draws one setting row: the label on the left, the field, and a grey hint on the right, all
/// centred on the row.
///
/// * `ui` - the group.
/// * `label` - the label.
/// * `hint` - the hint; empty for none.
/// * `field` - draws the field, at most [`FIELD_WIDTH`] wide and [`FIELD_HEIGHT`] tall.
fn setting_row(ui: &mut Ui, label: &str, hint: Hint<'_>, field: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let width = ui.available_width();
    let field_left = LABEL_WIDTH + COLUMN_GAP;
    let hint_left = field_left + FIELD_WIDTH + COLUMN_GAP;
    let hint_width = (width - hint_left).max(80.0);
    let hint_galley = if hint.is_empty() {
        None
    } else {
        let mut job = egui::text::LayoutJob::default();
        for (text, mono) in hint {
            let font = if *mono {
                theme.mono(12.0)
            } else {
                theme.body(12.0)
            };
            job.append(text, 0.0, egui::TextFormat::simple(font, theme.muted));
        }
        job.wrap.max_width = hint_width;
        Some(ui.fonts_mut(|fonts| fonts.layout_job(job)))
    };
    let mut label_job = egui::text::LayoutJob::single_section(
        label.to_owned(),
        egui::TextFormat::simple(theme.body(13.0), theme.ink2),
    );
    label_job.wrap.max_width = LABEL_WIDTH;
    let label_galley = ui.fonts_mut(|fonts| fonts.layout_job(label_job));
    let height = [
        FIELD_HEIGHT,
        label_galley.size().y,
        hint_galley.as_ref().map_or(0.0, |galley| galley.size().y),
    ]
    .into_iter()
    .fold(0.0, f32::max);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let middle = rect.center().y;
    ui.painter().galley(
        Pos2::new(rect.left(), middle - label_galley.size().y / 2.0),
        label_galley,
        theme.ink2,
    );
    if let Some(galley) = hint_galley {
        ui.painter().galley(
            Pos2::new(rect.left() + hint_left, middle - galley.size().y / 2.0),
            galley,
            theme.muted,
        );
    }
    let field_rect = Rect::from_min_size(
        Pos2::new(rect.left() + field_left, middle - FIELD_HEIGHT / 2.0),
        Vec2::new(FIELD_WIDTH, FIELD_HEIGHT),
    );
    let mut field_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field(&mut field_ui);
}

/// Draws something that starts under the fields of the setting rows and runs to the right
/// edge, such as a checkbox or a warning.
///
/// * `ui` - the group.
/// * `content` - draws it.
fn row_without_label(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(LABEL_WIDTH + COLUMN_GAP);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), FIELD_HEIGHT),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_height(FIELD_HEIGHT);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_height(FIELD_HEIGHT);
                    content(ui);
                });
            },
        );
    });
}

/// One field of a row: its label, and what draws it at a given width.
type Field<'a> = (&'a str, Box<dyn FnOnce(&mut Ui, f32) + 'a>);

/// Draws fields side by side, each with its label above it (for short values such as the
/// PHP defaults and the port ranges).
///
/// * `ui` - the group.
/// * `columns` - how many columns the group's width is split into.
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

/// The choices of a build dropdown (design updates T): "Newest" first, then each usable build by
/// its folder name, and the saved build when it was removed.
struct BuildChoices {
    /// What each choice saves: `None` for the newest, else a build id.
    pins: Vec<Option<String>>,
    /// What each choice shows.
    choices: Vec<form::BuildChoice>,
    /// The picked choice.
    index: usize,
}

impl BuildChoices {
    /// Lists the choices and finds the picked one.
    ///
    /// * `value` - the picked build id; `None` for the newest. A version saved by an older
    ///   PenDevo picks the build it resolves to.
    /// * `snapshot` - the installed builds.
    /// * `kind` - the component.
    fn new(value: Option<&str>, snapshot: &Snapshot, kind: ComponentKind) -> BuildChoices {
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
            .and_then(|saved| components.build(kind, saved))
            .filter(|build| build.is_usable());
        let index = match (value, saved_build) {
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
        BuildChoices {
            pins,
            choices,
            index,
        }
    }

    /// Returns the grey text beside the dropdown: the picked build's version and build, such
    /// as "8.3.14 · NTS x64"; empty for Newest.
    fn hint(&self) -> String {
        if self.index == 0 {
            return String::new();
        }
        self.choices
            .get(self.index)
            .map(|choice| choice.detail.clone())
            .unwrap_or_default()
    }
}

/// Draws a setting row with a build dropdown and the picked build's version beside it. A pick
/// saves the build id.
///
/// * `ui` - the group.
/// * `label` - the row's label.
/// * `name` - the dropdown's name for screen readers.
/// * `value` - the picked build id; `None` for the newest. A version saved by an older
///   PenDevo stays as it is until another build is picked.
/// * `snapshot` - the installed builds.
/// * `kind` - the component.
fn build_row(
    ui: &mut Ui,
    label: &str,
    name: &str,
    value: &mut Option<String>,
    snapshot: &Snapshot,
    kind: ComponentKind,
) {
    let mut list = BuildChoices::new(value.as_deref(), snapshot, kind);
    let hint = list.hint();
    setting_row(ui, label, &[(hint.as_str(), false)], |ui| {
        if form::build_select(
            ui,
            name,
            &mut list.index,
            &list.choices,
            FIELD_WIDTH,
            FIELD_HEIGHT,
        ) && let Some(pin) = list.pins.get(list.index)
        {
            *value = pin.clone();
        }
    });
}
/// Draws General (4.1): group General (folders, restart, closing, terminal), group Editor and
/// logs with the links to PenDevo's log, diagnostics and Clean up orphans, and group Updates
/// (4.1f to 4.1i).
///
/// * `ui` - the tab.
/// * `form` - the draft.
/// * `snapshot` - the folders and what Auto found.
/// * `core` - for the links.
/// * `links` - what the links under Editor and logs change.
fn general_tab(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, core: &CoreHandle, links: Links) {
    let theme = theme();
    group(ui, "General", |ui| {
        rows(ui, |ui| {
            let data = snapshot.folders.data.display().to_string();
            setting_row(ui, "Data folder", &[], |ui| {
                form::fixed_value(ui, &data, FIELD_WIDTH);
            });
            let projects_hint = [
                ("Default: next to ", false),
                ("pendevo.exe", true),
                (
                    ", created on first start if missing. Moving the data folder comes with a later version; a new projects folder applies to new projects.",
                    false,
                ),
            ];
            let projects_folder = &mut form.projects_folder;
            setting_row(ui, "Projects folder", &projects_hint, |ui| {
                text_field(ui, "Projects folder", projects_folder, FIELD_WIDTH, true);
            });
            for warning in &snapshot.folders.warnings {
                row_without_label(ui, |ui| {
                    pen::wrapped(ui, warning.as_str(), theme.body(12.0), theme.warn_text);
                });
            }
            let settings = &mut form.settings;
            let mut restart = settings.restart_running_projects;
            row_without_label(ui, |ui| {
                pen::checkbox(
                    ui,
                    &mut restart,
                    egui::RichText::new("Restart projects that were running when PenDevo closed")
                        .font(theme.body(13.0))
                        .color(theme.ink),
                    true,
                );
            });
            settings.restart_running_projects = restart;
            let mut close_action = CLOSE_ACTIONS
                .iter()
                .position(|(choice, _)| *choice == settings.close_action)
                .unwrap_or(0);
            let tray_hint = [(
                "In the tray, projects and services keep running; click the tray icon to open PenDevo, or right-click it to quit.",
                false,
            )];
            setting_row(ui, "When the window is closed", &tray_hint, |ui| {
                let choices: Vec<String> = CLOSE_ACTIONS
                    .iter()
                    .map(|(_, name)| (*name).to_owned())
                    .collect();
                form::select(
                    ui,
                    "When the window is closed",
                    &mut close_action,
                    &choices,
                    FIELD_WIDTH,
                );
            });
            settings.close_action = CLOSE_ACTIONS[close_action].0;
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
            setting_row(ui, "Terminal", &[(auto.as_str(), false)], |ui| {
                let choices: Vec<String> = TERMINALS
                    .iter()
                    .map(|(_, name)| (*name).to_owned())
                    .collect();
                form::select(ui, "Terminal", &mut terminal, &choices, FIELD_WIDTH);
            });
            settings.terminal = TERMINALS[terminal].0;
        });
    });
    group(ui, "Editor and logs", |ui| {
        rows(ui, |ui| {
            let editor = &mut form.editor;
            let editor_hint = [(
                "Opens project folders (Open in editor) and log files; leave it empty to use Windows defaults.",
                false,
            )];
            setting_row(ui, "Editor for code and logs", &editor_hint, |ui| {
                text_field(ui, "Editor for code and logs", editor, FIELD_WIDTH, false);
            });
            let size = &mut form.max_log_size;
            let size_hint = [(
                "A log over the limit is rotated while it runs (two old files kept).",
                false,
            )];
            setting_row(ui, "Max size of one log file (MB)", &size_hint, |ui| {
                text_field(ui, "Max size of one log file", size, 90.0, false);
            });
        });
        ui.add_space(10.0);
        links_row(ui, snapshot, core, links.orphans);
    });
    let response = group(ui, "Updates", |ui| {
        updates_group(ui, form, snapshot, core, links.cancelling, links.update);
    });
    if links.reveal_updates {
        response.scroll_to_me(Some(Align::Min));
    }
}

/// What the links of General and its Updates group change in the UI state.
struct Links<'a> {
    /// Set when Clean up orphans was clicked; the caller opens the dialog.
    orphans: &'a mut bool,
    /// The tasks whose Cancel was clicked, for the running Check for updates.
    cancelling: &'a mut Cancelling,
    /// Set to the version when Update and restart was clicked; the caller opens the dialog.
    update: &'a mut Option<String>,
    /// Scroll to the Updates group (the sidebar's Update available was clicked).
    reveal_updates: bool,
}

/// Draws the links under Editor and logs.
///
/// * `ui` - the group.
/// * `snapshot` - the data folder.
/// * `core` - for the links.
/// * `orphans` - set when Clean up orphans was clicked.
fn links_row(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, orphans: &mut bool) {
    let theme = theme();
    let paths = snapshot.folders.paths();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if pen::link(ui, "Open PenDevo log", 12.0).clicked() {
            core.send(Command::Open(OpenTarget::InEditor(paths.app_log())));
        }
        pen::text(ui, " · ", theme.body(12.0), theme.muted);
        if pen::link(ui, "Show logs folder", 12.0).clicked() {
            core.send(Command::Open(OpenTarget::Folder(paths.logs())));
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
        if pen::link(ui, "Clean up orphans", 12.0).clicked() {
            core.send(Command::FindOrphans);
            *orphans = true;
        }
    });
}

/// Draws the Updates group (4.1f to 4.1i): the installed version with Check for updates and
/// what the last check found, the daily check switch, and a newer release with its notes,
/// Update and restart and Skip this version.
///
/// * `ui` - the group.
/// * `form` - the draft, for the daily check switch.
/// * `snapshot` - the update check's results and the running tasks.
/// * `core` - for Check for updates, Skip this version and the release page.
/// * `cancelling` - the tasks whose Cancel was clicked.
/// * `update` - set to the version when Update and restart was clicked.
fn updates_group(
    ui: &mut Ui,
    form: &mut Form,
    snapshot: &Snapshot,
    core: &CoreHandle,
    cancelling: &mut Cancelling,
    update: &mut Option<String>,
) {
    let theme = theme();
    let view = &snapshot.update;
    let checking = snapshot
        .tasks
        .iter()
        .find(|task| task.state == TaskState::Running && task.kind == TaskKind::CheckForUpdates);
    rows(ui, |ui| {
        status_row(
            ui,
            "Installed version",
            |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                pen::text(
                    ui,
                    format!("PenDevo {}", view.current),
                    theme.body(13.0),
                    theme.ink,
                );
                let button = PenButton::new("Check for updates").enabled(checking.is_none());
                if ui.add(button).clicked() {
                    core.send(Command::CheckForUpdates);
                }
            },
            |ui| match checking {
                Some(task) => {
                    let size = Vec2::new(ui.available_width(), FIELD_HEIGHT);
                    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        pen::spinner(ui, 12.0, theme.muted);
                        pen::text(ui, "Checking for updates…", theme.body(12.0), theme.muted);
                        cancel::link(ui, cancelling, core, task.id, 12.0);
                    });
                }
                None => {
                    let (text, colour) = update_status(view);
                    centred_text(ui, &text, colour);
                }
            },
        );
        let mut daily = form.settings.check_for_updates_daily;
        row_without_label(ui, |ui| {
            pen::checkbox(
                ui,
                &mut daily,
                egui::RichText::new("Check for updates once a day")
                    .font(theme.body(13.0))
                    .color(theme.ink),
                true,
            );
            pen::text(
                ui,
                "   Nothing is downloaded until you click Update and restart.",
                theme.body(12.0),
                theme.muted,
            );
        });
        form.settings.check_for_updates_daily = daily;
    });
    if let Some(release) = &view.available {
        ui.add_space(12.0);
        release_box(ui, release, core, update);
    }
}

/// Returns the line beside Check for updates when no check runs: what the last check found,
/// and its colour.
///
/// * `view` - the update check's results.
fn update_status(view: &pendevo_core::api::UpdateView) -> (String, egui::Color32) {
    let theme = theme();
    if let Some(error) = &view.error {
        return (
            format!("Cannot check for updates: {error}"),
            theme.error_text,
        );
    }
    let Some(checked) = view.last_check_ms else {
        return ("Not checked yet.".to_owned(), theme.muted);
    };
    let when = format::day_and_time(checked, format::now_ms());
    match &view.available {
        Some(release) => (
            format!("Checked {when}: PenDevo {} is available.", release.version),
            theme.muted,
        ),
        None => (
            format!("Checked {when}: this is the newest version."),
            theme.muted,
        ),
    }
}

/// Draws grey or red 12 pt text that wraps, centred on a field's height when it takes one line.
///
/// * `ui` - the right column of a status row.
/// * `text` - the text.
/// * `colour` - its colour.
fn centred_text(ui: &mut Ui, text: &str, colour: egui::Color32) {
    let theme = theme();
    let width = ui.available_width();
    let galley =
        ui.fonts_mut(|fonts| fonts.layout(text.to_owned(), theme.body(12.0), colour, width));
    let top = ((FIELD_HEIGHT - galley.size().y) / 2.0).max(0.0);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(width, galley.size().y + top * 2.0),
        Sense::hover(),
    );
    ui.painter()
        .galley(Pos2::new(rect.left(), rect.top() + top), galley, colour);
}

/// Draws a setting row whose right column is drawn by the caller and may wrap: the label and
/// the field stay centred on the first line.
///
/// * `ui` - the group.
/// * `label` - the label.
/// * `field` - draws the field, at most [`FIELD_WIDTH`] wide.
/// * `status` - draws the right column.
fn status_row(ui: &mut Ui, label: &str, field: impl FnOnce(&mut Ui), status: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let width = ui.available_width();
    let top_left = ui.cursor().min;
    let field_left = LABEL_WIDTH + COLUMN_GAP;
    let status_left = field_left + FIELD_WIDTH + COLUMN_GAP;
    let status_rect = Rect::from_min_size(
        Pos2::new(top_left.x + status_left, top_left.y),
        Vec2::new((width - status_left).max(80.0), FIELD_HEIGHT),
    );
    let mut status_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(status_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    status(&mut status_ui);
    let height = status_ui.min_rect().height().max(FIELD_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let middle = rect.top() + FIELD_HEIGHT / 2.0;
    let galley =
        ui.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), theme.body(13.0), theme.ink2));
    ui.painter().galley(
        Pos2::new(rect.left(), middle - galley.size().y / 2.0),
        galley,
        theme.ink2,
    );
    let field_rect = Rect::from_min_size(
        Pos2::new(rect.left() + field_left, rect.top()),
        Vec2::new(FIELD_WIDTH, FIELD_HEIGHT),
    );
    let mut field_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field(&mut field_ui);
}

/// Draws the newer release in a blue box (4.1f): its version, date and size, the release
/// notes, Update and restart, Skip this version and the release page.
///
/// * `ui` - the group.
/// * `release` - the newer release.
/// * `core` - for Skip this version and the release page.
/// * `update` - set to the version when Update and restart was clicked.
fn release_box(
    ui: &mut Ui,
    release: &pendevo_core::update::check::AvailableUpdate,
    core: &CoreHandle,
    update: &mut Option<String>,
) {
    let theme = theme();
    egui::Frame::new()
        .fill(theme.primary_tint)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 12,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut details = Vec::new();
            if !release.published.is_empty() {
                details.push(format!(
                    "Published {}",
                    format::release_date(&release.published)
                ));
            }
            details.push(format::file_size(release.manifest.size));
            pen::text_and_buttons(
                ui,
                |ui| {
                    pen::text(ui, details.join(" · "), theme.body(12.0), theme.muted);
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    pen::text(
                        ui,
                        egui_phosphor::regular::ARROW_CIRCLE_UP,
                        theme.body(18.0),
                        theme.primary,
                    );
                    pen::text(
                        ui,
                        format!("PenDevo {} is available", release.version),
                        theme.bold(14.0),
                        theme.ink,
                    );
                },
            );
            ui.add_space(10.0);
            crate::ui::widgets::release_notes::show(ui, &release.notes, 150.0);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(PenButton::primary("Update and restart")).clicked() {
                    *update = Some(release.version.clone());
                }
                if ui.add(PenButton::new("Skip this version")).clicked() {
                    core.send(Command::SkipUpdate(release.version.clone()));
                }
                ui.add_space(8.0);
                if pen::link(ui, "Release page", 13.0).clicked() {
                    core.send(Command::Open(OpenTarget::Url(release.page.clone())));
                }
            });
        });
}

/// Draws New projects (4.1b): group Default builds and group PHP defaults.
///
/// * `ui` - the tab.
/// * `form` - the draft.
/// * `snapshot` - the installed builds.
fn new_projects_tab(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot) {
    let defaults = &mut form.settings.defaults;
    group(ui, "Default builds", |ui| {
        rows(ui, |ui| {
            build_row(
                ui,
                "PHP",
                "Default PHP",
                &mut defaults.php,
                snapshot,
                ComponentKind::Php,
            );
            let mut server = if defaults.web_server == WebServerKind::Nginx {
                1
            } else {
                0
            };
            setting_row(ui, "Web server", &[], |ui| {
                let choices = ["Apache".to_owned(), "Nginx".to_owned()];
                form::select(ui, "Default web server", &mut server, &choices, 160.0);
            });
            defaults.web_server = if server == 1 {
                WebServerKind::Nginx
            } else {
                WebServerKind::Apache
            };
            build_row(
                ui,
                "Node.js",
                "Default Node.js",
                &mut defaults.node,
                snapshot,
                ComponentKind::Node,
            );
            build_row(
                ui,
                "Apache version",
                "Default Apache",
                &mut defaults.apache,
                snapshot,
                ComponentKind::Apache,
            );
            build_row(
                ui,
                "Nginx version",
                "Default Nginx",
                &mut defaults.nginx,
                snapshot,
                ComponentKind::Nginx,
            );
            build_row(
                ui,
                "Bun",
                "Default Bun",
                &mut defaults.bun,
                snapshot,
                ComponentKind::Bun,
            );
        });
    });
    group(ui, "PHP defaults (each project can override)", |ui| {
        php_defaults(ui, form);
    });
}

/// Draws the PHP defaults: three columns with the label above each field.
///
/// * `ui` - the group.
/// * `form` - the draft.
fn php_defaults(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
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
    ui.add_space(10.0);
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

/// Draws Web and domains (4.1c): group Web proxy and domains (with the DNS part under the
/// suffix while a custom suffix is saved), group Local HTTPS and group Sharing.
///
/// * `ui` - the tab.
/// * `form` - the draft.
/// * `snapshot` - the installed Nginx builds, the DNS, HTTPS and Cloudflare state.
/// * `core` - for Set up, Remove, Connect and Disconnect.
/// * `sharing_state` - the typed Cloudflare domain and the Install click.
fn web_and_domains_tab(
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

/// Draws Ports and network (4.1d): group Port ranges and group Network.
///
/// * `ui` - the tab.
/// * `form` - the draft.
fn ports_and_network_tab(ui: &mut Ui, form: &mut Form) {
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

/// The task step of Connect Cloudflare while it waits for the login (the core's text).
const CONNECT_LOGIN_STEP: &str = "Waiting for the login";

/// What the Sharing group changes besides commands.
struct SharingGroup {
    /// The domain typed when Cloudflare did not say which one was picked.
    domain: String,
    /// Install cloudflared was clicked.
    install: bool,
    /// The tasks whose Cancel was clicked, for Cancel of Connect Cloudflare.
    cancelling: Cancelling,
}

/// Draws Sharing: what sharing does, and Connect or Disconnect Cloudflare for the user's own
/// domain (milestone 14).
///
/// * `ui` - the group.
/// * `snapshot` - the Cloudflare account and the installed components.
/// * `core` - for Connect, Cancel, Disconnect and the typed domain.
/// * `card` - the typed domain and the Install click.
fn sharing(ui: &mut Ui, snapshot: &Snapshot, core: &CoreHandle, card: &mut SharingGroup) {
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
            let task = snapshot.tasks.iter().find(|task| {
                task.state == TaskState::Running && task.kind == TaskKind::ConnectCloudflare
            });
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A draft of the default settings, and the same draft as saved.
    fn drafts() -> (Form, Form, Snapshot) {
        let snapshot = Snapshot::default();
        let saved = Form::from_settings(&snapshot.settings, &snapshot);
        (saved.clone(), saved, snapshot)
    }

    /// Returns the mark of every tab, in the order of the tab row.
    fn marks(form: &Form, saved: &Form, snapshot: &Snapshot) -> [TabMark; 4] {
        let errors = form.build(snapshot).err().unwrap_or_default();
        SettingsTab::ALL.map(|tab| tab_mark(form, saved, &errors, tab))
    }

    #[test]
    fn no_tab_has_a_dot_while_nothing_is_changed() {
        let (form, saved, snapshot) = drafts();
        assert_eq!(marks(&form, &saved, &snapshot), [TabMark::None; 4]);
    }

    #[test]
    fn a_changed_field_puts_a_dot_on_its_own_tab_only() {
        let (mut form, saved, snapshot) = drafts();
        form.memory_limit = "1G".to_owned();
        assert_eq!(
            marks(&form, &saved, &snapshot),
            [
                TabMark::None,
                TabMark::Changed,
                TabMark::None,
                TabMark::None
            ]
        );
        let (mut form, saved, snapshot) = drafts();
        form.settings.close_action = CloseAction::Quit;
        form.redis = "6390".to_owned();
        assert_eq!(
            marks(&form, &saved, &snapshot),
            [
                TabMark::Changed,
                TabMark::None,
                TabMark::None,
                TabMark::Changed
            ]
        );
        let (mut form, saved, snapshot) = drafts();
        form.settings.proxy.nginx = Some("nginx-1.30.8".to_owned());
        assert_eq!(marks(&form, &saved, &snapshot)[2], TabMark::Changed);
    }

    #[test]
    fn spaces_around_a_typed_value_are_no_change() {
        let (mut form, saved, snapshot) = drafts();
        form.proxy_port = format!(" {} ", saved.proxy_port);
        assert_eq!(marks(&form, &saved, &snapshot), [TabMark::None; 4]);
    }

    #[test]
    fn a_wrong_field_turns_its_tab_dot_red() {
        let (mut form, saved, snapshot) = drafts();
        form.https_port = form.proxy_port.clone();
        form.memory_limit = "1G".to_owned();
        assert_eq!(
            marks(&form, &saved, &snapshot),
            [
                TabMark::None,
                TabMark::Changed,
                TabMark::Wrong,
                TabMark::None
            ]
        );
        let (mut form, saved, snapshot) = drafts();
        form.max_log_size = "none".to_owned();
        form.mailpit = "1025".to_owned();
        assert_eq!(
            marks(&form, &saved, &snapshot),
            [TabMark::Wrong, TabMark::None, TabMark::None, TabMark::Wrong]
        );
    }

    #[test]
    fn the_error_message_names_the_tab() {
        let (mut form, _saved, snapshot) = drafts();
        form.https_port = form.proxy_port.clone();
        let errors = form.build(&snapshot).unwrap_err();
        assert_eq!(
            error_message(&errors, SettingsTab::PortsAndNetwork).as_deref(),
            Some("Web and domains: the HTTPS port must differ from the Web proxy port.")
        );
        form.memory_limit = "lots".to_owned();
        let errors = form.build(&snapshot).unwrap_err();
        assert_eq!(
            error_message(&errors, SettingsTab::General).as_deref(),
            Some("New projects: memory_limit is a size such as 512M or 1G.")
        );
        assert_eq!(
            error_message(&errors, SettingsTab::WebAndDomains).as_deref(),
            Some("Web and domains: the HTTPS port must differ from the Web proxy port.")
        );
    }

    #[test]
    fn settings_open_on_general() {
        assert_eq!(SettingsState::default().tab, SettingsTab::General);
    }
}

#[cfg(test)]
mod outside_change_tests {
    use super::*;

    /// The Settings page state with a draft of the fixtures' settings, and their snapshot.
    fn opened() -> (SettingsState, Form, Snapshot) {
        let snapshot = crate::dev::fixtures::snapshot("4.1");
        let state = SettingsState {
            baseline: Some(snapshot.settings.clone()),
            ..SettingsState::default()
        };
        let form = Form::from_settings(&snapshot.settings, &snapshot);
        (state, form, snapshot)
    }

    #[test]
    fn without_edits_the_page_just_shows_the_new_values() {
        let (mut state, mut form, mut snapshot) = opened();
        snapshot.settings.php.memory_limit = "1G".to_owned();
        state.follow_real_settings(&mut form, &snapshot, 1.0);
        assert!(state.outside_changes.is_empty());
        assert_eq!(form.memory_limit, "1G");
        assert_eq!(state.baseline.as_ref(), Some(&snapshot.settings));
    }

    #[test]
    fn with_edits_the_band_lists_the_change() {
        let (mut state, mut form, mut snapshot) = opened();
        form.max_execution_time = "60".to_owned();
        snapshot.settings.defaults.web_server = WebServerKind::Nginx;
        state.follow_real_settings(&mut form, &snapshot, 1.0);
        assert_eq!(
            state.outside_changes,
            [OutsideChange::new(
                "New projects › Web server",
                "Apache",
                "Nginx"
            )]
        );
        assert_eq!(form.max_execution_time, "60", "the edit stays");
    }

    #[test]
    fn a_change_another_page_keeps_in_the_settings_file_is_not_shown() {
        let (mut state, mut form, mut snapshot) = opened();
        form.max_execution_time = "60".to_owned();
        snapshot.settings.pendevo_command = !snapshot.settings.pendevo_command;
        state.follow_real_settings(&mut form, &snapshot, 1.0);
        assert!(state.outside_changes.is_empty());
    }

    #[test]
    fn the_page_s_own_save_is_not_a_change_made_elsewhere() {
        let (mut state, _, mut snapshot) = opened();
        let mut saved = snapshot.settings.clone();
        saved.php.memory_limit = "2G".to_owned();
        state.saved_by_page(&saved, &snapshot, 1.0);
        let mut form = state.form.take().unwrap();
        // The snapshot has not caught up yet: nothing to show.
        state.follow_real_settings(&mut form, &snapshot, 1.5);
        assert!(state.outside_changes.is_empty());
        assert_eq!(form.memory_limit, "2G");
        // Now it has.
        snapshot.settings = saved;
        form.max_execution_time = "60".to_owned();
        state.follow_real_settings(&mut form, &snapshot, 2.0);
        assert!(state.outside_changes.is_empty());
        assert!(state.pending_save.is_none());
    }
}
