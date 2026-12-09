// 4.1, 4.1b, 4.1c, 4.1d, 4.1e, 4.1n: the Settings draft, its checks and the tab marks.

//! The draft of the Settings page (spec: 4.1; design updates V): the settings with the typed
//! fields kept as text, the checks that turn it into settings, the dot each tab shows, and how
//! the draft follows settings changed elsewhere.

use std::path::PathBuf;

use pendevo_core::api::{Command, CoreHandle, Save, Snapshot};
use pendevo_core::domains::check_suffix;
use pendevo_core::ports::Port;
use pendevo_core::setting_changes::settings_changes;
use pendevo_core::settings::Settings;

use crate::ui::widgets::outside_changes::OutsideChange;

use super::{SettingsTab, TabMark};

/// A field typed wrong: the tab it is on and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub tab: SettingsTab,
    pub message: String,
    /// The field shows the message itself, in red under it (the Domain suffix, design
    /// updates BH.5), so the message beside Reset leaves it out while its tab is open.
    pub beside_field: bool,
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
    /// The page's own Save is on its way to the engine; until its outcome comes, a difference
    /// is not a change made elsewhere.
    pub pending_save: Option<PendingSave>,
    /// The sidebar's Update available was clicked: General scrolls to its Updates group on
    /// the next frame.
    pub reveal_updates: bool,
    /// Why the folder picked with Parked folders › Add folder cannot be parked (4.1l).
    pub parked_error: Option<String>,
}

/// The page's own Save on its way to the engine (roadmap 42.4).
#[derive(Debug, Clone)]
pub struct PendingSave {
    /// The save's request id, under which the engine keeps its outcome.
    pub request: u64,
    /// The starting copy the save was based on; a refused save makes it the starting copy
    /// again, so the edits stay unsaved instead of being reset.
    pub based_on: Settings,
    /// When it was sent (egui time, seconds).
    pub sent: f64,
}

/// How long the page waits for the outcome of its own Save before it stops waiting (an
/// outcome the engine no longer keeps); the edits are kept either way.
const SAVE_WAIT_SECS: f64 = 30.0;

impl SettingsState {
    /// Saves the settings as Save does: based on the page's starting copy, so the engine
    /// refuses the save when the settings changed elsewhere meanwhile, and the draft starts
    /// over from what was sent.
    ///
    /// * `core` - for sending the save.
    /// * `settings` - the settings to save.
    /// * `snapshot` - the snapshot before the save, for the folders.
    /// * `now` - egui's clock, in seconds.
    pub fn save(&mut self, core: &CoreHandle, settings: &Settings, snapshot: &Snapshot, now: f64) {
        let based_on = self
            .baseline
            .clone()
            .unwrap_or_else(|| snapshot.settings.clone());
        let save = Save::new(settings.clone(), Some(based_on.clone()));
        let request = save.request;
        core.send(Command::SaveSettings(save));
        self.saved_by_page(settings, snapshot, request, based_on, now);
    }

    /// Starts the draft over from settings the page has just sent to the engine with Save.
    ///
    /// * `settings` - the settings sent.
    /// * `snapshot` - the snapshot before the save, for the folders.
    /// * `request` - the save's request id.
    /// * `based_on` - the starting copy the save was based on.
    /// * `now` - egui's clock, in seconds.
    fn saved_by_page(
        &mut self,
        settings: &Settings,
        snapshot: &Snapshot,
        request: u64,
        based_on: Settings,
        now: f64,
    ) {
        self.form = Some(Form::from_settings(settings, snapshot));
        self.baseline = Some(settings.clone());
        self.pending_save = Some(PendingSave {
            request,
            based_on,
            sent: now,
        });
        self.outside_changes.clear();
    }

    /// Compares the real settings with the page's starting copy: with no unsaved edits the
    /// draft simply takes the new values; with unsaved edits the band lists what changed
    /// elsewhere. A Save the engine refused leaves its edits unsaved in the draft.
    ///
    /// * `form` - the draft.
    /// * `snapshot` - the real settings and the outcomes of the saves.
    /// * `now` - egui's clock, in seconds.
    pub(super) fn follow_real_settings(&mut self, form: &mut Form, snapshot: &Snapshot, now: f64) {
        let current = &snapshot.settings;
        let components = &snapshot.components;
        if let Some(pending) = &self.pending_save {
            match snapshot.save_outcome(pending.request) {
                Some(outcome) if outcome.saved => {}
                Some(_) => self.baseline = Some(pending.based_on.clone()),
                None if now - pending.sent < SAVE_WAIT_SECS => return,
                // No outcome any more: the save landed when the settings are what was sent.
                None => {
                    let landed = self
                        .baseline
                        .as_ref()
                        .is_some_and(|sent| settings_changes(sent, current, components).is_empty());
                    if !landed {
                        self.baseline = Some(pending.based_on.clone());
                    }
                }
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
                SettingsTab::PortsAndNetwork,
                self.apply_ports_and_network(&mut settings),
            ),
        ];
        let mut errors: Vec<FieldError> = Vec::new();
        for (tab, result) in results {
            if let Err(message) = result {
                errors.push(FieldError {
                    tab,
                    message,
                    beside_field: false,
                });
            }
        }
        let saved_suffix = &snapshot.settings.proxy.domain_suffix;
        let web = match self.apply_web_and_domains(&mut settings) {
            Err(message) => Some(FieldError {
                tab: SettingsTab::WebAndDomains,
                message,
                beside_field: false,
            }),
            Ok(()) => match check_suffix(&self.domain_suffix, saved_suffix) {
                Ok(suffix) => {
                    settings.proxy.domain_suffix = suffix;
                    None
                }
                Err(message) => Some(FieldError {
                    tab: SettingsTab::WebAndDomains,
                    message,
                    beside_field: true,
                }),
            },
        };
        if let Some(error) = web {
            // In the order of the tab row: after General and New projects.
            let at = errors
                .iter()
                .position(|error| error.tab == SettingsTab::PortsAndNetwork)
                .unwrap_or(errors.len());
            errors.insert(at, error);
        }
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
        Ok(())
    }

    /// Returns the line that takes the place of the Domain suffix's grey hint (design updates
    /// BH.5, BH.6): red when the typed suffix is refused, amber when it is a suffix saved
    /// before the reserved list, which keeps working.
    ///
    /// * `snapshot` - the saved suffix.
    ///
    /// Returns the line and whether it is a refusal, or `None` for a reserved suffix.
    pub fn suffix_line(&self, snapshot: &Snapshot) -> Option<(String, bool)> {
        match check_suffix(&self.domain_suffix, &snapshot.settings.proxy.domain_suffix) {
            Ok(suffix) => pendevo_core::domains::suffix_warning(&suffix).map(|line| (line, false)),
            Err(message) => Some((message, true)),
        }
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
                    || draft.park_projects_folder != old.park_projects_folder
                    || draft.parked_folders != old.parked_folders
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
    let mut shown = Vec::new();
    for error in errors {
        // The open tab draws this one under its field.
        if !(error.beside_field && error.tab == open) {
            shown.push(error);
        }
    }
    shown
        .iter()
        .find(|error| error.tab == open)
        .or_else(|| shown.first())
        .map(|error| error.text())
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

#[cfg(test)]
mod tests {
    use super::*;

    use pendevo_core::settings::CloseAction;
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
    fn a_suffix_outside_the_reserved_list_is_refused_under_its_field() {
        let (mut form, saved, mut snapshot) = drafts();
        assert_eq!(form.suffix_line(&snapshot), None);
        form.domain_suffix = ".dev".to_owned();
        let (line, refused) = form.suffix_line(&snapshot).unwrap();
        assert!(refused);
        assert!(
            line.starts_with(".dev is a real top-level domain"),
            "{line}"
        );
        let errors = form.build(&snapshot).unwrap_err();
        assert_eq!(marks(&form, &saved, &snapshot)[2], TabMark::Wrong);
        // The line under the field says it; the message beside Reset only on other tabs.
        assert_eq!(error_message(&errors, SettingsTab::WebAndDomains), None);
        assert!(
            error_message(&errors, SettingsTab::General)
                .unwrap()
                .starts_with("Web and domains: .dev is a real")
        );
        form.domain_suffix = ".pendevo".to_owned();
        assert!(
            form.suffix_line(&snapshot)
                .unwrap()
                .0
                .starts_with(".pendevo is not kept for local use.")
        );
        form.domain_suffix = ".home.arpa".to_owned();
        assert_eq!(form.suffix_line(&snapshot), None);
        assert_eq!(
            form.build(&snapshot).unwrap().proxy.domain_suffix,
            "home.arpa"
        );

        // A suffix saved before the list keeps working: amber line, Save allowed.
        snapshot.settings.proxy.domain_suffix = "pendevo".to_owned();
        form.domain_suffix = ".pendevo".to_owned();
        let (line, refused) = form.suffix_line(&snapshot).unwrap();
        assert!(!refused);
        assert!(line.contains("not kept for local use"), "{line}");
        assert_eq!(
            form.build(&snapshot).unwrap().proxy.domain_suffix,
            "pendevo"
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
    use pendevo_core::settings::WebServerKind;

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
        let before = snapshot.settings.clone();
        state.saved_by_page(&saved, &snapshot, 7, before, 1.0);
        let mut form = state.form.take().unwrap();
        // The snapshot has not caught up yet: nothing to show.
        state.follow_real_settings(&mut form, &snapshot, 1.5);
        assert!(state.outside_changes.is_empty());
        assert_eq!(form.memory_limit, "2G");
        // Now it has.
        snapshot.settings = saved;
        snapshot.saves.push(pendevo_core::api::SaveOutcome {
            request: 7,
            saved: true,
            message: "Settings saved.".to_owned(),
        });
        form.max_execution_time = "60".to_owned();
        state.follow_real_settings(&mut form, &snapshot, 2.0);
        assert!(state.outside_changes.is_empty());
        assert!(state.pending_save.is_none());
    }

    /// A Save the engine refuses (the settings changed elsewhere meanwhile) keeps its edits,
    /// long after the old 5 s wait, and the band lists the other change (roadmap 42.4).
    #[test]
    fn a_refused_save_keeps_its_edits() {
        let (mut state, _, mut snapshot) = opened();
        let before = snapshot.settings.clone();
        let mut sent = before.clone();
        sent.php.memory_limit = "2G".to_owned();
        state.saved_by_page(&sent, &snapshot, 9, before, 1.0);
        let mut form = state.form.take().unwrap();
        snapshot.settings.defaults.web_server = WebServerKind::Nginx;
        snapshot.saves.push(pendevo_core::api::SaveOutcome {
            request: 9,
            saved: false,
            message: "The settings changed elsewhere".to_owned(),
        });
        state.follow_real_settings(&mut form, &snapshot, 60.0);
        assert!(state.pending_save.is_none());
        assert_eq!(form.memory_limit, "2G", "the edit stays");
        assert!(form.has_edits(state.baseline.as_ref().unwrap(), &snapshot));
        assert_eq!(
            state.outside_changes,
            [OutsideChange::new(
                "New projects › Web server",
                "Apache",
                "Nginx"
            )]
        );
    }
}
