//! App settings in `<data>\settings.json` (spec: "Settings screen", screen 4.1).
//!
//! Every field has a default, so an older or partial file still loads; unknown fields are
//! ignored. The file is written through a temporary file so a crash never leaves half of it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ports::Port;
use crate::project::Template;
use crate::terminal_path::PathSlot;

/// Name of the settings file in `<data>`.
pub const SETTINGS_FILE: &str = "settings.json";

/// The web server a PHP project runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebServerKind {
    Apache,
    Nginx,
}

/// How terminals are opened (Settings → General → Terminal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TerminalChoice {
    /// PowerShell 7, then Windows PowerShell, then cmd.
    #[default]
    Auto,
    Pwsh,
    WindowsPowershell,
    Cmd,
}

/// All app settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema: u32,
    /// Where new projects are created. `None` means `<root>\www`.
    pub projects_folder: Option<PathBuf>,
    pub terminal: TerminalChoice,
    pub restart_running_projects: bool,
    pub defaults: NewProjectDefaults,
    pub proxy: ProxySettings,
    pub ports: PortRanges,
    pub php: PhpSettings,
    /// HTTP proxy for downloads, empty to connect directly.
    pub download_proxy: String,
    /// A log file over this size is rotated (Settings → Network and logs).
    pub max_log_size_mb: u32,
    /// Program for Open in editor and Open file; empty uses the Windows default.
    pub editor: String,
    /// Start Mailpit when PenDevo opens (Services → Mailpit → Start on open).
    pub mailpit_start_on_open: bool,
    /// Status tab, filters and sort of the Projects screen, restored on the next launch.
    pub projects_view: ProjectsView,
    /// What closing the window does (Settings › General).
    pub close_action: CloseAction,
    /// The build each Terminal PATH slot points at (a build id); a slot that is not here is None.
    pub terminal_path: BTreeMap<PathSlot, String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            schema: 1,
            projects_folder: None,
            terminal: TerminalChoice::Auto,
            restart_running_projects: false,
            defaults: NewProjectDefaults::default(),
            proxy: ProxySettings::default(),
            ports: PortRanges::default(),
            php: PhpSettings::default(),
            download_proxy: String::new(),
            max_log_size_mb: 20,
            editor: String::new(),
            mailpit_start_on_open: true,
            projects_view: ProjectsView::default(),
            close_action: CloseAction::default(),
            terminal_path: BTreeMap::new(),
        }
    }
}

/// What closing PenDevo's window does (Settings › General › When the window is closed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    /// Ask in Quit PenDevo? when projects or services still run.
    #[default]
    Ask,
    /// Hide the window; PenDevo and everything it runs stay up, reachable from the tray icon.
    KeepInTray,
    /// Stop everything and quit without asking.
    Quit,
}

/// The status tab of the Projects screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StatusTab {
    #[default]
    All,
    Running,
    Crashed,
    Stopped,
}

/// One Runtime choice of the Projects filter.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeFilter {
    /// Any PHP version.
    Php,
    /// One PHP version, as shown in the runtime chip ("8.4").
    PhpVersion(String),
    Node,
    Bun,
}

/// How the project list is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSort {
    #[default]
    Name,
    /// Crashed first, then running, starting, stopped.
    Status,
    /// The most recently started first.
    LastStarted,
}

/// What the Projects screen shows: status tab, filter choices and sort.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectsView {
    pub status: StatusTab,
    pub runtime: Vec<RuntimeFilter>,
    pub web_server: Vec<WebServerKind>,
    pub template: Vec<Template>,
    pub sort: ProjectSort,
}

impl ProjectsView {
    /// Returns how many filter choices are ticked (the Filter button's badge).
    pub fn filter_count(&self) -> usize {
        self.runtime.len() + self.web_server.len() + self.template.len()
    }
}

/// Defaults for new projects. `None` means the newest installed stable version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewProjectDefaults {
    pub php: Option<String>,
    pub web_server: WebServerKind,
    pub apache: Option<String>,
    pub nginx: Option<String>,
    pub node: Option<String>,
    pub bun: Option<String>,
}

impl Default for NewProjectDefaults {
    fn default() -> NewProjectDefaults {
        NewProjectDefaults {
            php: None,
            web_server: WebServerKind::Apache,
            apache: None,
            nginx: None,
            node: None,
            bun: None,
        }
    }
}

/// The Web proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxySettings {
    pub port: Port,
    /// The proxy's own Nginx version; `None` means the newest installed stable one.
    pub nginx: Option<String>,
    pub start_on_open: bool,
    /// The domain suffix of projects without its dot: `localhost` (the default) or one served
    /// by PenDevo's DNS server, such as `test` (milestone 10).
    pub domain_suffix: String,
    /// The HTTPS port of the proxy while local HTTPS is set up (roadmap milestone 12).
    pub https_port: Port,
}

impl Default for ProxySettings {
    fn default() -> ProxySettings {
        ProxySettings {
            port: Port(80),
            nginx: None,
            start_on_open: true,
            domain_suffix: crate::domains::DEFAULT_SUFFIX.to_owned(),
            https_port: Port(443),
        }
    }
}

/// The first port tried for each kind of service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortRanges {
    pub web: Port,
    pub node: Port,
    pub fastcgi: Port,
    pub mysql: Port,
    pub redis: Port,
    /// The first port of new PostgreSQL instances.
    pub postgresql: Port,
    pub mailpit_smtp: Port,
    pub mailpit_ui: Port,
}

impl Default for PortRanges {
    fn default() -> PortRanges {
        PortRanges {
            web: Port(8080),
            node: Port(3000),
            fastcgi: Port(9100),
            mysql: Port(3307),
            redis: Port(6380),
            postgresql: Port(5433),
            mailpit_smtp: Port(1025),
            mailpit_ui: Port(8025),
        }
    }
}

/// PHP defaults that projects can override (Settings → PHP defaults).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhpSettings {
    pub memory_limit: String,
    pub upload_max_filesize: String,
    pub post_max_size: String,
    /// Seconds; 0 means no limit.
    pub max_execution_time: u32,
    pub max_input_vars: u32,
    pub display_errors: bool,
    pub date_timezone: String,
}

impl Default for PhpSettings {
    fn default() -> PhpSettings {
        PhpSettings {
            memory_limit: "512M".to_owned(),
            upload_max_filesize: "128M".to_owned(),
            post_max_size: "128M".to_owned(),
            max_execution_time: 300,
            max_input_vars: 1000,
            display_errors: true,
            date_timezone: "UTC".to_owned(),
        }
    }
}

/// Settings that could not be read or saved.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(
        "{path} is not valid: {message}. Fix the file, or delete it to go back to the defaults."
    )]
    Parse { path: PathBuf, message: String },
    #[error("Cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("Cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl Settings {
    /// Loads `<data>\settings.json`, or the defaults when the file does not exist.
    ///
    /// * `data_dir` - `<data>`.
    ///
    /// Returns the settings.
    pub fn load(data_dir: &Path) -> Result<Settings, SettingsError> {
        let path = data_dir.join(SETTINGS_FILE);
        let mut settings: Settings = read_json(&path)?.unwrap_or_default();
        // A suffix edited by hand into something unsafe falls back to .localhost.
        match crate::domains::normalize_suffix(&settings.proxy.domain_suffix) {
            Ok(suffix) => settings.proxy.domain_suffix = suffix,
            Err(_) => settings.proxy.domain_suffix = crate::domains::DEFAULT_SUFFIX.to_owned(),
        }
        Ok(settings)
    }

    /// Saves the settings to `<data>\settings.json`.
    ///
    /// * `data_dir` - `<data>`.
    ///
    /// Returns an error naming the file when it could not be written.
    pub fn save(&self, data_dir: &Path) -> Result<(), SettingsError> {
        write_json(&data_dir.join(SETTINGS_FILE), self)
    }
}

/// Reads a JSON file that may not exist.
///
/// * `path` - the file.
///
/// Returns `None` when the file does not exist.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, SettingsError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(SettingsError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    match serde_json::from_str(&text) {
        Ok(value) => Ok(Some(value)),
        Err(error) => Err(SettingsError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        }),
    }
}

/// Writes a value as pretty JSON through a temporary file, creating the folder if needed.
///
/// * `path` - the file.
/// * `value` - what to write.
///
/// Returns an error naming the file when it could not be written.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), SettingsError> {
    let text = match serde_json::to_string_pretty(value) {
        Ok(text) => text,
        Err(error) => {
            return Err(SettingsError::Write {
                path: path.to_path_buf(),
                source: std::io::Error::other(error),
            });
        }
    };
    if let Some(parent) = path.parent()
        && let Err(source) = std::fs::create_dir_all(parent)
    {
        return Err(SettingsError::Write {
            path: parent.to_path_buf(),
            source,
        });
    }
    let temporary = path.with_extension("json.tmp");
    if let Err(source) = std::fs::write(&temporary, text) {
        return Err(SettingsError::Write {
            path: temporary,
            source,
        });
    }
    if let Err(source) = std::fs::rename(&temporary, path) {
        return Err(SettingsError::Write {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("pendevo-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn defaults_match_the_settings_screen() {
        let settings = Settings::default();
        assert_eq!(settings.proxy.port, Port(80));
        assert_eq!(settings.ports.web, Port(8080));
        assert_eq!(settings.ports.fastcgi, Port(9100));
        assert_eq!(settings.ports.mysql, Port(3307));
        assert_eq!(settings.php.memory_limit, "512M");
        assert_eq!(settings.php.max_execution_time, 300);
        assert_eq!(settings.max_log_size_mb, 20);
    }

    #[test]
    fn a_missing_file_gives_the_defaults_and_saving_round_trips() {
        let folder = temp_dir("round-trip");
        assert_eq!(Settings::load(&folder).unwrap(), Settings::default());
        let mut settings = Settings::default();
        settings.ports.web = Port(8800);
        settings.php.date_timezone = "Asia/Ho_Chi_Minh".to_owned();
        settings.save(&folder).unwrap();
        assert_eq!(Settings::load(&folder).unwrap(), settings);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_partial_file_fills_in_defaults_and_a_broken_one_is_named() {
        let folder = temp_dir("partial");
        std::fs::write(
            folder.join(SETTINGS_FILE),
            r#"{"ports": {"web": 9000}, "unknown": 1}"#,
        )
        .unwrap();
        let settings = Settings::load(&folder).unwrap();
        assert_eq!(settings.ports.web, Port(9000));
        assert_eq!(settings.ports.node, Port(3000));

        std::fs::write(folder.join(SETTINGS_FILE), "{").unwrap();
        let error = Settings::load(&folder).unwrap_err().to_string();
        assert!(error.contains(SETTINGS_FILE), "{error}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
