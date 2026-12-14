//! Projects: one `<data>\projects\<name>\project.json` each (spec: "Projects screen and project
//! form", "Project menu and Project settings", "Runtime versions and switching").
//!
//! A project saves exact versions and its own ports. Ports are chosen once, when the project
//! is created, and never shared with another project or a database instance.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::ComponentKind;
use crate::domains;
use crate::paths::Paths;
use crate::ports::{NoFreePort, Port, allocate};
use crate::settings::{PortRanges, SettingsError, WebServerKind, write_json};

/// Name of the project file inside `<data>\projects\<name>`.
pub const PROJECT_FILE: &str = "project.json";

/// Names that are taken by PenDevo's own folders and routes (`logs\proxy`,
/// `adminer.localhost`) or that Windows does not allow as folder names.
const RESERVED_NAMES: [&str; 28] = [
    "proxy",
    "pendevo",
    "adminer",
    "mailpit",
    "con",
    "prn",
    "aux",
    "nul",
    "com1",
    "com2",
    "com3",
    "com4",
    "com5",
    "com6",
    "com7",
    "com8",
    "com9",
    "lpt1",
    "lpt2",
    "lpt3",
    "lpt4",
    "lpt5",
    "lpt6",
    "lpt7",
    "lpt8",
    "lpt9",
    "lib",
    "localhost",
];

/// The longest name allowed. Short names keep paths under Windows' 260-character limit.
const MAX_NAME_LENGTH: usize = 40;

/// Checks a project or instance name. The name becomes a folder name (`etc\<name>`,
/// `logs\<name>`) and the default domain, so it uses only `a-z`, `0-9` and `-`.
///
/// * `name` - the name to check.
///
/// Returns a message for the user when the name is not allowed.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("The name is empty.".to_owned());
    }
    if name.len() > MAX_NAME_LENGTH {
        return Err(format!(
            "The name is longer than {MAX_NAME_LENGTH} characters."
        ));
    }
    if !name.chars().all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
    }) {
        return Err("Use only lowercase letters a-z, digits and '-'.".to_owned());
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Err("The name cannot start or end with '-'.".to_owned());
    }
    if RESERVED_NAMES.contains(&name) {
        return Err(format!(
            "\"{name}\" is used by PenDevo itself; pick another name."
        ));
    }
    Ok(())
}

/// A project's name, which is also its folder name under `projects`, `etc` and `logs`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProjectId(String);

impl ProjectId {
    /// Creates a project id after checking the name.
    ///
    /// * `name` - the project name.
    ///
    /// Returns the id, or the reason the name is not allowed.
    pub fn new(name: &str) -> Result<ProjectId, String> {
        validate_name(name)?;
        Ok(ProjectId(name.to_owned()))
    }

    /// Returns the name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ProjectId {
    type Error = String;

    fn try_from(name: String) -> Result<ProjectId, String> {
        ProjectId::new(&name)
    }
}

impl From<ProjectId> for String {
    fn from(id: ProjectId) -> String {
        id.0
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// Checks a domain or alias: one or more labels of `a-z`, `0-9` and `-`, then a suffix that
/// [`domains::check_saved_suffix`] allows (`.localhost`, `.test` and the like).
///
/// * `domain` - the domain to check.
///
/// Returns a message for the user when the domain is not allowed.
pub fn validate_domain(domain: &str) -> Result<(), String> {
    let Some((host, suffix)) = domains::split_suffix(domain) else {
        return Err(format!(
            "{domain} needs a suffix, for example {domain}.{}.",
            domains::DEFAULT_SUFFIX
        ));
    };
    if host.is_empty() {
        return Err(format!("Add a name in front of .{suffix}."));
    }
    match domains::check_saved_suffix(suffix) {
        Ok(tidy) if tidy == suffix => {}
        Ok(_) => {
            return Err(format!(
                "{domain}: use lowercase letters a-z, digits and '-' between the dots."
            ));
        }
        Err(message) => return Err(format!("{domain}: {message}")),
    }
    for label in host.split('.') {
        let valid_characters = label.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        });
        if label.is_empty()
            || label.len() > 63
            || !valid_characters
            || label.starts_with('-')
            || label.ends_with('-')
        {
            return Err(format!(
                "{domain}: use lowercase letters a-z, digits and '-' between the dots."
            ));
        }
    }
    if host == "adminer" {
        return Err(format!("{domain} is used by PenDevo's Adminer."));
    }
    Ok(())
}

/// Checks that a domain or alias ends in the suffix set in Settings or in `.localhost`, the
/// only names that reach PenDevo and get a certificate (security review L3).
///
/// * `domain` - the domain or alias.
/// * `suffix` - the suffix set in Settings, without its dot.
///
/// Returns a message for the user when the name ends in anything else.
pub fn check_domain_ending(domain: &str, suffix: &str) -> Result<(), String> {
    let own_ending = format!(".{suffix}");
    let localhost_ending = format!(".{}", domains::DEFAULT_SUFFIX);
    if domain.ends_with(&own_ending) || domain.ends_with(&localhost_ending) {
        return Ok(());
    }
    if suffix == domains::DEFAULT_SUFFIX {
        return Err(format!(
            "{domain} must end in .localhost: other names never reach PenDevo and get no certificate."
        ));
    }
    Err(format!(
        "{domain} must end in .{suffix} or .localhost: other names never reach PenDevo and get no certificate."
    ))
}

/// Checks one path prefix of "No live reload on these paths" (design updates BX 12) before
/// it is saved and written into the proxy route: it starts with `/` and has only letters
/// a-z and A-Z, digits and `/ - _ . ~`, with no empty or `..` part.
///
/// * `path` - the prefix, such as `/wp-admin`.
///
/// Returns a message for the user when the prefix is not allowed.
pub fn validate_live_skip_path(path: &str) -> Result<(), String> {
    if !path.starts_with('/') {
        return Err(format!(
            "\"{path}\" is not a path: a path with no live reload starts with /, for example /admin."
        ));
    }
    let allowed = path.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '/' | '-' | '_' | '.' | '~')
    });
    if !allowed {
        return Err(format!(
            "\"{path}\": a path with no live reload has only letters, digits and / - _ . ~ in it."
        ));
    }
    if path.contains("//") || path.split('/').any(|part| part == "..") {
        return Err(format!(
            "\"{path}\": a path with no live reload has no empty or .. part."
        ));
    }
    if path.len() > MAX_LIVE_SKIP_PATH_LENGTH {
        return Err(format!(
            "\"{path}\": a path with no live reload is at most {MAX_LIVE_SKIP_PATH_LENGTH} characters long."
        ));
    }
    Ok(())
}

/// The longest prefix [`validate_live_skip_path`] allows.
const MAX_LIVE_SKIP_PATH_LENGTH: usize = 200;

/// Checks the domain and aliases a project gains: each must end in the suffix set in Settings
/// or in `.localhost` ([`check_domain_ending`]). Names the saved project already had are not
/// checked, so a project saved before this rule keeps working and can still be edited.
///
/// * `saved` - the project as saved, or `None` for a new project.
/// * `project` - the new or edited project.
/// * `suffix` - the suffix set in Settings, without its dot.
///
/// Returns a message for the user for the first name that breaks the rule.
pub fn check_new_domains(
    saved: Option<&Project>,
    project: &Project,
    suffix: &str,
) -> Result<(), String> {
    let had = |name: &String| match saved {
        Some(saved) => saved.domain == *name || saved.aliases.contains(name),
        None => false,
    };
    for name in std::iter::once(&project.domain).chain(project.aliases.iter()) {
        if !had(name) {
            check_domain_ending(name, suffix)?;
        }
    }
    Ok(())
}

/// Which template created the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    Blank,
    Joomla,
    #[serde(rename = "wordpress")]
    WordPress,
    Laravel,
    #[serde(rename = "nextjs")]
    NextJs,
    Nuxt,
    Vite,
    Existing,
}

/// How the project's Nginx answers a URL that is not a file or folder (roadmap 37.7). Apache
/// reads the project's `.htaccess` instead and ignores this setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UrlRewriting {
    /// Follows the folder: Send to index.php when it looks like a PHP framework or CMS, or
    /// when the web root's `.htaccess` sends to `index.php`, or when it was made from the
    /// Laravel, WordPress or Joomla template; Files only otherwise.
    #[default]
    Auto,
    /// Sends every URL that is not a file or folder to `index.php` (the front controller).
    FrontController,
    /// Serves files only; a URL that is not a file or folder gives 404.
    FilesOnly,
}

impl UrlRewriting {
    /// Returns the setting as the project page names it: "Auto", "Send to index.php" or
    /// "Files only".
    pub fn label(self) -> &'static str {
        match self {
            UrlRewriting::Auto => "Auto",
            UrlRewriting::FrontController => "Send to index.php",
            UrlRewriting::FilesOnly => "Files only",
        }
    }

    /// Returns the setting as `pendevo config --url-rewriting` takes it and `--json` writes
    /// it: `auto`, `front-controller` or `files-only`.
    pub fn word(self) -> &'static str {
        match self {
            UrlRewriting::Auto => "auto",
            UrlRewriting::FrontController => "front-controller",
            UrlRewriting::FilesOnly => "files-only",
        }
    }

    /// Reads a setting as typed on the command line: `auto`, `front-controller` (or
    /// `index-php`) or `files-only`, in any case.
    ///
    /// * `typed` - the value.
    ///
    /// Returns the setting, or `None` for any other word.
    pub fn parse(typed: &str) -> Option<UrlRewriting> {
        match typed.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(UrlRewriting::Auto),
            "front-controller" | "index-php" => Some(UrlRewriting::FrontController),
            "files-only" => Some(UrlRewriting::FilesOnly),
            _ => None,
        }
    }
}

/// A web server and its exact version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebServer {
    pub kind: WebServerKind,
    pub version: String,
}

/// The runtime of a PHP project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhpRuntime {
    /// Exact PHP version, run from `bin\php\<version>`.
    pub php: String,
    pub web_server: WebServer,
    /// The project's own web server listens here; the Web proxy forwards the domain to it.
    pub backend_port: Port,
    /// The first php-cgi port. `workers` consecutive ports are reserved from here.
    pub fastcgi_port: Port,
    /// PHP workers (`PHP_FCGI_CHILDREN`), at least 1.
    pub workers: u16,
    /// Exact Node.js version for the project's npm commands (Laravel's Vite), or `None`
    /// when the project runs no Node command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// Node.js or Bun.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsEngine {
    Node,
    Bun,
}

impl JsEngine {
    /// Returns the component that provides this runtime.
    ///
    /// Returns Node.js or Bun.
    pub fn component(self) -> ComponentKind {
        match self {
            JsEngine::Node => ComponentKind::Node,
            JsEngine::Bun => ComponentKind::Bun,
        }
    }
}

/// The runtime of a Node.js or Bun project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsRuntime {
    pub engine: JsEngine,
    /// Exact version, run from `bin\node\<version>` or `bin\bun\<version>`.
    pub version: String,
    /// The dev server's port (`PORT` and `{port}`).
    pub app_port: Port,
}

/// What a project runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Runtime {
    Php(PhpRuntime),
    Js(JsRuntime),
}

/// PHP settings this project changes. `None` follows Settings → PHP defaults.
/// `post_max_size` is not here: it is derived from `upload_max_filesize`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhpOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_limit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_max_filesize: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_execution_time: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_input_vars: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_errors: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_timezone: Option<String>,
    /// Extensions this project turns on or off, by name (`ext\php_<name>.dll`). One that is not
    /// here follows the default: PenDevo's usual list is on, every other extension is off.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, bool>,
}

/// The Node tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeOptions {
    /// How long to wait for the port to answer before the start fails.
    pub start_timeout_secs: u32,
    /// The user's own `NODE_OPTIONS`; PenDevo's preload goes in front of it.
    pub node_options: String,
    /// Resolve `*.localhost` to 127.0.0.1 inside the project's Node processes.
    pub resolve_localhost: bool,
}

impl Default for NodeOptions {
    fn default() -> NodeOptions {
        NodeOptions {
            start_timeout_secs: 120,
            node_options: String::new(),
            resolve_localhost: true,
        }
    }
}

/// A dependency install that runs before start when needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallStep {
    /// `composer install` when `composer.json` exists.
    Composer,
    /// The Node package manager picked from the lockfile (npm, pnpm or yarn).
    Node,
    /// `bun install`.
    Bun,
}

/// A long-running process of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessCommand {
    /// Short name shown in the Logs tab ("vite", "queue").
    pub name: String,
    /// The command; `{port}` is replaced with the project's port at each start.
    pub command: String,
    #[serde(default)]
    pub auto_restart: bool,
}

/// The On start commands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Commands {
    pub install: Vec<InstallStep>,
    pub processes: Vec<ProcessCommand>,
}

/// Where app processes run (Behaviour tab).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunIn {
    #[default]
    Logs,
    TerminalWindow,
}

/// The Behaviour tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Behaviour {
    pub run_in: RunIn,
    pub keep_window_open: bool,
    /// Restart app processes after a crash (not available in Terminal window mode).
    pub restart_on_crash: bool,
    pub start_on_open: bool,
    /// Live reload (design updates BX): the open pages of a running PHP project update when
    /// its files change. Off for projects saved before milestone 43; a new project gets
    /// [`crate::templates::choices::default_live_reload`].
    pub live_reload: bool,
    /// The URL path prefixes whose pages get no live reload script (design updates BX 12),
    /// such as `/wp-admin`. A project file saved without the list loads with its template's
    /// default ([`crate::templates::choices::default_live_skip_paths`], filled by
    /// [`load_all`]); a saved empty list stays empty. Each entry passes
    /// [`validate_live_skip_path`].
    pub live_skip_paths: Vec<String>,
}

impl Default for Behaviour {
    fn default() -> Behaviour {
        Behaviour {
            run_in: RunIn::Logs,
            keep_window_open: true,
            restart_on_crash: false,
            start_on_open: false,
            live_reload: false,
            live_skip_paths: Vec::new(),
        }
    }
}

/// One project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default = "schema_one")]
    pub schema: u32,
    pub name: ProjectId,
    /// The code folder. PenDevo never deletes it.
    pub folder: PathBuf,
    /// The served folder, relative to `folder` ("public" for Laravel, "" for the folder itself).
    #[serde(default)]
    pub web_root: String,
    pub domain: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub template: Template,
    pub runtime: Runtime,
    #[serde(default)]
    pub php: PhpOverrides,
    #[serde(default)]
    pub node: NodeOptions,
    /// Environment variables passed to every process of the project.
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub commands: Commands,
    /// `proxy_read_timeout` for this project's route.
    #[serde(default = "default_proxy_timeout")]
    pub proxy_read_timeout_secs: u32,
    /// How the project's Nginx answers a URL that is not a file (roadmap 37.7). Project
    /// files from before 37.7 load as Auto.
    #[serde(default)]
    pub url_rewriting: UrlRewriting,
    #[serde(default)]
    pub behaviour: Behaviour,
    /// The database instances started before this project, by instance name (design updates
    /// AE). Stopping the project never stops them; a name with no instance is skipped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start_with: Vec<String>,
    #[serde(default)]
    pub xdebug: bool,
    /// Set when the Node major version or the engine changed: the next start reinstalls.
    #[serde(default)]
    pub needs_reinstall: bool,
    /// The version and folder name of each build the project pins, by build id, so a build
    /// whose folder is gone can still be named and installed again. Filled at each scan of
    /// `bin`; a project saved by an older PenDevo gets it at its first scan.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pinned_builds: BTreeMap<String, crate::builds::PinnedBuild>,
    /// Set when PenDevo registered the project from a parked folder (roadmap 39); `None` for
    /// a project the owner made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parked: Option<ParkedOrigin>,
}

/// Where a project found in a parked folder came from, and what the owner did with it since
/// (roadmap 39).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParkedOrigin {
    /// The parked folder the project folder is a direct subfolder of.
    pub folder: PathBuf,
    /// The owner changed the project since it was registered: a setting, the start command
    /// or a linked database. A changed project stays when its folder is deleted; one that
    /// was never changed goes away with it.
    #[serde(default)]
    pub changed: bool,
    /// The owner opened the project page, started the project or changed it; until then the
    /// project's row shows New.
    #[serde(default)]
    pub opened: bool,
    /// Set when the folder's own name or its domain was taken, so the project got a number
    /// (`api-2`): what was taken and by whom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named: Option<NameTaken>,
}

/// Why a project found in a parked folder is not named after its folder as it is: the name
/// or its domain was taken by another project (roadmap 39).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameTaken {
    /// The name (`api`) or domain (`api.localhost`) that was taken.
    pub taken: String,
    /// Who has it: the code folder of the project with that name (`D:\PenDevo\www\api`),
    /// or the name of the project with that domain, `shop (alias)` for an alias.
    pub by: String,
}

impl ParkedOrigin {
    /// Returns why the project is not named after its folder, as a sentence for the owner:
    /// "Named api-2: api is used by D:\PenDevo\www\api" or "Named api-2: api.localhost is
    /// used by shop (alias)".
    ///
    /// * `name` - the project's name.
    ///
    /// Returns the sentence, or `None` when the project has its folder's name.
    pub fn naming_note(&self, name: &str) -> Option<String> {
        self.named
            .as_ref()
            .map(|named| format!("Named {name}: {} is used by {}", named.taken, named.by))
    }
}

/// Returns the schema version of a project file that does not name one: 1.
fn schema_one() -> u32 {
    1
}

/// Returns the proxy timeout, in seconds, of a project file that does not name one: 300.
fn default_proxy_timeout() -> u32 {
    300
}

impl Project {
    /// Returns whether the project was found in a parked folder and its page was never
    /// opened: its row shows New (roadmap 39).
    pub fn is_new(&self) -> bool {
        self.parked.as_ref().is_some_and(|origin| !origin.opened)
    }

    /// Returns whether a copy of the project that an edit was based on is still the project
    /// PenDevo holds (roadmap 42.4). What PenDevo keeps up itself is left out: the builds it
    /// remembers, the reinstall mark and the parked origin.
    ///
    /// * `based_on` - the copy the edit started from.
    pub fn same_base(&self, based_on: &Project) -> bool {
        let mut base = based_on.clone();
        base.pinned_builds = self.pinned_builds.clone();
        base.needs_reinstall = self.needs_reinstall;
        base.parked = self.parked.clone();
        base == *self
    }

    /// Notes that the owner changed a project found in a parked folder, so it stays when its
    /// folder is deleted and its row no longer shows New (roadmap 39). Other projects are
    /// left as they are.
    pub fn mark_changed_by_owner(&mut self) {
        if let Some(origin) = self.parked.as_mut() {
            origin.changed = true;
            origin.opened = true;
        }
    }

    /// Returns the served folder.
    pub fn web_root_path(&self) -> PathBuf {
        if self.web_root.is_empty() {
            self.folder.clone()
        } else {
            self.folder.join(&self.web_root)
        }
    }

    /// Returns the port the Web proxy forwards the domain to: the web server's or the app's.
    pub fn backend_port(&self) -> Port {
        match &self.runtime {
            Runtime::Php(php) => php.backend_port,
            Runtime::Js(js) => js.app_port,
        }
    }

    /// Returns every port this project reserves, the whole php-cgi block included.
    pub fn ports(&self) -> Vec<Port> {
        let mut ports = Vec::new();
        match &self.runtime {
            Runtime::Php(php) => {
                ports.push(php.backend_port);
                for offset in 0..php.workers.max(1) {
                    if let Some(port) = php.fastcgi_port.0.checked_add(offset) {
                        ports.push(Port(port));
                    }
                }
            }
            Runtime::Js(js) => ports.push(js.app_port),
        }
        ports
    }

    /// Returns the components and exact versions this project runs on.
    pub fn components(&self) -> Vec<(ComponentKind, String)> {
        let mut list = Vec::new();
        match &self.runtime {
            Runtime::Php(php) => {
                list.push((ComponentKind::Php, php.php.clone()));
                let kind = match php.web_server.kind {
                    WebServerKind::Apache => ComponentKind::Apache,
                    WebServerKind::Nginx => ComponentKind::Nginx,
                };
                list.push((kind, php.web_server.version.clone()));
                if let Some(node) = &php.node {
                    list.push((ComponentKind::Node, node.clone()));
                }
            }
            Runtime::Js(js) => {
                let kind = match js.engine {
                    JsEngine::Node => ComponentKind::Node,
                    JsEngine::Bun => ComponentKind::Bun,
                };
                list.push((kind, js.version.clone()));
            }
        }
        list
    }

    /// Returns a copy of the project whose pins are the versions of the builds they name,
    /// for text shown to the user ("php-cgi 8.4.15" rather than the build id).
    ///
    /// * `bin` - `<data>\\bin`.
    pub fn with_versions(&self, bin: &std::path::Path) -> Project {
        let mut copy = self.clone();
        copy.repin(&mut |kind, pin| {
            if let Some(build) = crate::builds::resolve(bin, kind, pin) {
                return Some(build.manifest.version);
            }
            match self.pinned_builds.get(pin) {
                Some(pinned) if !pinned.version.is_empty() => Some(pinned.version.clone()),
                _ => Some(pin.to_owned()),
            }
        });
        copy
    }

    /// Updates what the project remembers of the builds it pins (version and folder name)
    /// and forgets builds it no longer pins.
    ///
    /// * `describe` - given a component and a pin, returns what is known of its build now,
    ///   or `None` to keep what was remembered.
    ///
    /// Returns whether anything changed.
    pub fn remember_builds(
        &mut self,
        describe: &mut dyn FnMut(ComponentKind, &str) -> Option<crate::builds::PinnedBuild>,
    ) -> bool {
        let mut changed = false;
        let pins = self.components();
        for (kind, pin) in &pins {
            let Some(known) = describe(*kind, pin) else {
                continue;
            };
            if self.pinned_builds.get(pin) != Some(&known) {
                self.pinned_builds.insert(pin.clone(), known);
                changed = true;
            }
        }
        let before = self.pinned_builds.len();
        self.pinned_builds
            .retain(|id, _| pins.iter().any(|(_, pin)| pin == id));
        changed || self.pinned_builds.len() != before
    }

    /// Rewrites the component pins of the project, for example from an old version pin
    /// ("8.4.15") to the id of the build it resolves to.
    ///
    /// * `new_pin` - given a component and its current pin, returns the new pin, or `None`
    ///   to keep it.
    ///
    /// Returns whether any pin changed.
    pub fn repin(
        &mut self,
        new_pin: &mut dyn FnMut(ComponentKind, &str) -> Option<String>,
    ) -> bool {
        let mut changed = false;
        let mut apply = |kind: ComponentKind, pin: &mut String| {
            if let Some(new) = new_pin(kind, pin)
                && new != *pin
            {
                *pin = new;
                changed = true;
            }
        };
        match &mut self.runtime {
            Runtime::Php(php) => {
                apply(ComponentKind::Php, &mut php.php);
                let kind = match php.web_server.kind {
                    WebServerKind::Apache => ComponentKind::Apache,
                    WebServerKind::Nginx => ComponentKind::Nginx,
                };
                apply(kind, &mut php.web_server.version);
                if let Some(node) = &mut php.node {
                    apply(ComponentKind::Node, node);
                }
            }
            Runtime::Js(js) => {
                let kind = match js.engine {
                    JsEngine::Node => ComponentKind::Node,
                    JsEngine::Bun => ComponentKind::Bun,
                };
                apply(kind, &mut js.version);
            }
        }
        changed
    }

    /// Checks the project on its own: name, domain, aliases and ports.
    ///
    /// Returns a message for the user for the first problem found.
    pub fn validate(&self) -> Result<(), String> {
        validate_domain(&self.domain)?;
        for alias in &self.aliases {
            validate_domain(alias)?;
        }
        if self.web_root.contains("..") || Path::new(&self.web_root).is_absolute() {
            return Err(format!(
                "The web root {} must be a folder inside the project.",
                self.web_root
            ));
        }
        let ports = self.ports();
        for (index, port) in ports.iter().enumerate() {
            if port.0 == 0 {
                return Err("Port 0 is not a valid port.".to_owned());
            }
            if ports[..index].contains(port) {
                return Err(format!("Port {port} is used twice in this project."));
            }
        }
        if let Runtime::Php(php) = &self.runtime
            && php.workers == 0
        {
            return Err("A PHP project needs at least one PHP worker.".to_owned());
        }
        for path in &self.behaviour.live_skip_paths {
            validate_live_skip_path(path)?;
        }
        Ok(())
    }
}

/// A project that clashes with another project or a database instance.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConflictError {
    #[error("{0}")]
    Invalid(String),
    #[error("The name {name} is already used by {other}.")]
    NameTaken { name: String, other: String },
    #[error("{domain} is already used by {other}.")]
    DomainTaken { domain: String, other: String },
    /// A domain whose `.localhost` twin another project answers on (roadmap 41.6).
    #[error(
        "{domain} clashes with {theirs} of {other}: the proxy answers both on {shared}, so \
         only one project could get it. Pick another name."
    )]
    TwinTaken {
        domain: String,
        theirs: String,
        shared: String,
        other: String,
    },
    #[error("Port {port} is already reserved by {other}. Use Reassign ports.")]
    PortTaken { port: Port, other: String },
}

/// Something else that reserves a name or ports: another project, a database instance, the
/// Web proxy or Mailpit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reservation {
    /// Shown in messages ("project shop-api", "instance mysql-8.4").
    pub owner: String,
    /// The folder name it uses under `logs` and `etc`, when it has one.
    pub name: Option<String>,
    pub domains: Vec<String>,
    pub ports: Vec<Port>,
}

impl Reservation {
    /// Describes what a project reserves.
    ///
    /// * `project` - the project.
    pub fn of_project(project: &Project) -> Reservation {
        let mut domains = vec![project.domain.clone()];
        domains.extend(project.aliases.iter().cloned());
        Reservation {
            owner: format!("project {}", project.name),
            name: Some(project.name.as_str().to_owned()),
            domains,
            ports: project.ports(),
        }
    }
}

/// Checks that a project does not share its name, domains or ports with anything else. A
/// domain also clashes with another project's name when both answer on the same `.localhost`
/// twin (`shop.test` and `shop.localhost`); a clash of that kind the saved project already
/// had is let through, so projects saved before this rule load and can still be edited.
///
/// * `project` - the new or changed project.
/// * `saved` - the project as saved, when it is being changed; `None` for a new one.
/// * `others` - everything else (the project itself left out).
///
/// Returns the first conflict.
pub fn check_conflicts(
    project: &Project,
    saved: Option<&Project>,
    others: &[Reservation],
) -> Result<(), ConflictError> {
    if let Err(message) = project.validate() {
        return Err(ConflictError::Invalid(message));
    }
    let mine = Reservation::of_project(project);
    let answered_before = match saved {
        Some(saved) => domains::names_with_twins(&Reservation::of_project(saved).domains),
        None => Vec::new(),
    };
    for other in others {
        if other.name.as_deref() == Some(project.name.as_str()) {
            return Err(ConflictError::NameTaken {
                name: project.name.to_string(),
                other: other.owner.clone(),
            });
        }
        for domain in &mine.domains {
            if other.domains.contains(domain) {
                return Err(ConflictError::DomainTaken {
                    domain: domain.clone(),
                    other: other.owner.clone(),
                });
            }
            for theirs in &other.domains {
                if let Some(shared) = domains::shared_name(domain, theirs)
                    && !answered_before.contains(&shared)
                {
                    return Err(ConflictError::TwinTaken {
                        domain: domain.clone(),
                        theirs: theirs.clone(),
                        shared,
                        other: other.owner.clone(),
                    });
                }
            }
        }
        for port in &mine.ports {
            if other.ports.contains(port) {
                return Err(ConflictError::PortTaken {
                    port: *port,
                    other: other.owner.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Collects every port reserved by `others`.
///
/// * `others` - the reservations.
pub fn reserved_ports(others: &[Reservation]) -> Vec<Port> {
    let mut ports = Vec::new();
    for other in others {
        ports.extend(other.ports.iter().copied());
    }
    ports
}

/// A port of a project, by what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortRole {
    /// The web server of a PHP project.
    Backend,
    /// The php-cgi block of a PHP project.
    FastCgi,
    /// The dev server of a Node or Bun project.
    App,
}

/// A port that Reassign ports changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortChange {
    pub role: PortRole,
    pub old: Port,
    pub new: Port,
}

/// Picks the ports of a new PHP project.
///
/// * `workers` - the PHP worker count (size of the php-cgi block).
/// * `ranges` - the first ports from Settings.
/// * `reserved` - every port saved anywhere.
/// * `is_free` - the bind check.
///
/// Returns the backend port and the first php-cgi port.
pub fn new_php_ports(
    workers: u16,
    ranges: &PortRanges,
    reserved: &[Port],
    is_free: &dyn Fn(Port) -> bool,
) -> Result<(Port, Port), NoFreePort> {
    let backend = allocate(ranges.web, 1, reserved, is_free)?;
    let mut reserved_now = reserved.to_vec();
    reserved_now.push(backend);
    let fastcgi = allocate(ranges.fastcgi, workers, &reserved_now, is_free)?;
    Ok((backend, fastcgi))
}

/// Picks the app port of a new Node or Bun project.
///
/// * `ranges` - the first ports from Settings.
/// * `reserved` - every port saved anywhere.
/// * `is_free` - the bind check.
pub fn new_app_port(
    ranges: &PortRanges,
    reserved: &[Port],
    is_free: &dyn Fn(Port) -> bool,
) -> Result<Port, NoFreePort> {
    allocate(ranges.node, 1, reserved, is_free)
}

/// Gives a project new ports for every role whose port is busy right now, or for the roles
/// asked for (spec: "Reassign port" and "Reassign ports"). The caller saves the project and
/// regenerates its config and proxy route.
///
/// * `project` - the project to change.
/// * `force` - roles that get a new port even when theirs is free.
/// * `ranges` - the first ports from Settings.
/// * `reserved` - ports reserved by everything else.
/// * `is_free` - the bind check.
///
/// Returns what changed (empty when nothing was busy).
pub fn reassign_ports(
    project: &mut Project,
    force: &[PortRole],
    ranges: &PortRanges,
    reserved: &[Port],
    is_free: &dyn Fn(Port) -> bool,
) -> Result<Vec<PortChange>, NoFreePort> {
    let mut changes = Vec::new();
    // The project's own current ports stay reserved, so a new port never lands on one of them.
    let mut taken = reserved.to_vec();
    taken.extend(project.ports());
    match &mut project.runtime {
        Runtime::Php(php) => {
            if force.contains(&PortRole::Backend) || !is_free(php.backend_port) {
                let new = allocate(ranges.web, 1, &taken, is_free)?;
                taken.push(new);
                changes.push(PortChange {
                    role: PortRole::Backend,
                    old: php.backend_port,
                    new,
                });
                php.backend_port = new;
            }
            let mut block_busy = false;
            for offset in 0..php.workers.max(1) {
                let port = php.fastcgi_port.0.saturating_add(offset);
                if !is_free(Port(port)) {
                    block_busy = true;
                }
            }
            if force.contains(&PortRole::FastCgi) || block_busy {
                let new = allocate(ranges.fastcgi, php.workers, &taken, is_free)?;
                changes.push(PortChange {
                    role: PortRole::FastCgi,
                    old: php.fastcgi_port,
                    new,
                });
                php.fastcgi_port = new;
            }
        }
        Runtime::Js(js) => {
            if force.contains(&PortRole::App) || !is_free(js.app_port) {
                let new = allocate(ranges.node, 1, &taken, is_free)?;
                changes.push(PortChange {
                    role: PortRole::App,
                    old: js.app_port,
                    new,
                });
                js.app_port = new;
            }
        }
    }
    Ok(changes)
}

/// What Duplicate with another version changes in the copy (design updates A).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateChanges {
    /// The new name.
    pub name: String,
    /// The full domain, with its suffix.
    pub domain: String,
    /// The PHP build id, or the Node.js or Bun version.
    pub version: String,
    /// The web server of a PHP project; ignored for Node.js and Bun.
    pub web_server: Option<WebServer>,
    /// The dependency installs that stay on.
    pub keep_install: Vec<InstallStep>,
    /// The names of the processes that stay on.
    pub keep_processes: Vec<String>,
}

/// Builds the copy of a project that runs on another version: same code folder, settings
/// and environment, a new name and domain, new ports, and only the On start commands the
/// user kept. The caller checks it against the other projects and saves it.
///
/// * `source` - the project to copy.
/// * `changes` - what the dialog changed.
/// * `ranges` - the first ports from Settings.
/// * `reserved` - every port saved anywhere, the source's included.
/// * `is_free` - the bind check.
///
/// Returns the copy, or the reason it cannot be made.
pub fn duplicate(
    source: &Project,
    changes: &DuplicateChanges,
    ranges: &PortRanges,
    reserved: &[Port],
    is_free: &dyn Fn(Port) -> bool,
) -> Result<Project, String> {
    let mut copy = source.clone();
    copy.name = ProjectId::new(changes.name.trim())?;
    copy.domain = changes.domain.trim().to_owned();
    // The aliases belong to the source; two projects cannot answer the same names.
    copy.aliases = Vec::new();
    match &mut copy.runtime {
        Runtime::Php(php) => {
            php.php = changes.version.clone();
            if let Some(web_server) = &changes.web_server {
                php.web_server = web_server.clone();
            }
        }
        Runtime::Js(js) => js.version = changes.version.clone(),
    }
    copy.commands
        .install
        .retain(|step| changes.keep_install.contains(step));
    copy.commands
        .processes
        .retain(|process| changes.keep_processes.contains(&process.name));
    // The copy shares the folder, so it never reinstalls on its own and does not start with
    // the app beside the source.
    copy.needs_reinstall = false;
    copy.behaviour.start_on_open = false;
    // The owner made the copy: it is not a parked project and stays if the folder goes.
    copy.parked = None;
    let mut taken = reserved.to_vec();
    taken.extend(source.ports());
    reassign_ports(
        &mut copy,
        &[PortRole::Backend, PortRole::FastCgi, PortRole::App],
        ranges,
        &taken,
        is_free,
    )
    .map_err(|error| error.to_string())?;
    Ok(copy)
}

/// Returns the projects that run a component version, for blocking Remove in Components.
///
/// * `projects` - every project.
/// * `kind` - the component.
/// * `version` - the version about to be removed.
pub fn projects_using(projects: &[Project], kind: ComponentKind, version: &str) -> Vec<ProjectId> {
    let mut users = Vec::new();
    for project in projects {
        for (used_kind, used_version) in project.components() {
            if used_kind == kind && used_version == version {
                users.push(project.name.clone());
            }
        }
    }
    users
}

/// Returns `<data>\projects\<name>`.
///
/// * `data_dir` - `<data>`.
/// * `name` - the project.
pub fn project_dir(data_dir: &Path, name: &ProjectId) -> PathBuf {
    data_dir.join("projects").join(name.as_str())
}

/// A project file that could not be loaded. The other projects still load.
#[derive(Debug)]
pub struct BrokenProject {
    pub path: PathBuf,
    pub message: String,
}

/// Loads every project from `<data>\projects`, sorted by name.
///
/// * `data_dir` - `<data>`.
///
/// Returns the projects and the files that could not be read.
pub fn load_all(data_dir: &Path) -> (Vec<Project>, Vec<BrokenProject>) {
    let mut projects = Vec::new();
    let mut broken = Vec::new();
    let Ok(entries) = std::fs::read_dir(data_dir.join("projects")) else {
        return (projects, broken);
    };
    for entry in entries.flatten() {
        let path = entry.path().join(PROJECT_FILE);
        if !path.is_file() {
            continue;
        }
        match read_project(&path) {
            Ok(Some(project)) => {
                // The folder name is the project's identity; a renamed folder is not trusted.
                if entry.file_name().to_str() == Some(project.name.as_str()) {
                    projects.push(project);
                } else {
                    broken.push(BrokenProject {
                        path,
                        message: format!(
                            "the folder name does not match the project name {}",
                            project.name
                        ),
                    });
                }
            }
            Ok(None) => {}
            Err(error) => broken.push(BrokenProject {
                path,
                message: error.to_string(),
            }),
        }
    }
    projects.sort_by(|first, second| first.name.cmp(&second.name));
    (projects, broken)
}

/// Reads one project file. A file saved before milestone 44 has no `live_skip_paths` and
/// gets its template's default (design updates BX 12), so an older WordPress or Joomla
/// project leaves its admin pages alone; a saved list, empty or not, is kept.
///
/// * `path` - the `project.json`.
///
/// Returns the project, `None` when the file does not exist, or why it could not be read.
fn read_project(path: &Path) -> Result<Option<Project>, SettingsError> {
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
    match project_from_text(&text) {
        Ok(project) => Ok(Some(project)),
        Err(error) => Err(SettingsError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        }),
    }
}

/// Whether a project file names `behaviour.live_skip_paths`; the rest of the file is ignored.
#[derive(Deserialize)]
struct SavedSkipPaths {
    #[serde(default)]
    behaviour: Option<SavedBehaviourSkipPaths>,
}

/// The `behaviour` part of [`SavedSkipPaths`].
#[derive(Deserialize)]
struct SavedBehaviourSkipPaths {
    #[serde(default)]
    live_skip_paths: Option<serde::de::IgnoredAny>,
}

/// Parses the text of a project file and fills a missing `live_skip_paths` with the
/// template's default (design updates BX 12).
///
/// * `text` - the file's JSON.
///
/// Returns the project, or the JSON error.
fn project_from_text(text: &str) -> Result<Project, serde_json::Error> {
    let mut project: Project = serde_json::from_str(text)?;
    let saved: SavedSkipPaths = serde_json::from_str(text)?;
    let has_list = saved
        .behaviour
        .is_some_and(|behaviour| behaviour.live_skip_paths.is_some());
    if !has_list {
        project.behaviour.live_skip_paths =
            crate::templates::choices::default_live_skip_paths(project.template);
    }
    Ok(project)
}

/// Saves a project to `<data>\projects\<name>\project.json`.
///
/// * `data_dir` - `<data>`.
/// * `project` - the project; checked with [`Project::validate`] first.
pub fn save(data_dir: &Path, project: &Project) -> Result<(), SettingsError> {
    if let Err(message) = project.validate() {
        return Err(SettingsError::Parse {
            path: project_dir(data_dir, &project.name).join(PROJECT_FILE),
            message,
        });
    }
    write_json(
        &project_dir(data_dir, &project.name).join(PROJECT_FILE),
        project,
    )
}

/// Deletes what PenDevo keeps for a project: its settings folder, generated config, logs,
/// runtime files and proxy route. The code folder and all databases are kept (spec: 1.6
/// Delete project). The caller stops the project first.
///
/// * `paths` - the app folders.
/// * `name` - the project.
///
/// Returns the first error; the remaining items are still attempted.
pub fn delete_files(paths: &Paths, name: &ProjectId) -> std::io::Result<()> {
    let folders = [
        project_dir(paths.data(), name),
        paths.project_etc(name.as_str()),
        paths.project_logs(name.as_str()),
        paths.project_run(name.as_str()),
    ];
    let mut first_error = None;
    for folder in folders {
        match std::fs::remove_dir_all(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    let route = paths.proxy().join("sites").join(format!("{name}.conf"));
    match std::fs::remove_file(&route) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PHP project for tests.
    pub(crate) fn php_project(name: &str, backend: u16, fastcgi: u16) -> Project {
        Project {
            start_with: Vec::new(),
            pinned_builds: Default::default(),
            schema: 1,
            name: ProjectId::new(name).unwrap(),
            folder: PathBuf::from(format!("D:\\PenDevo\\www\\{name}")),
            web_root: String::new(),
            domain: format!("{name}.localhost"),
            aliases: Vec::new(),
            template: Template::Blank,
            runtime: Runtime::Php(PhpRuntime {
                php: "8.4.28".to_owned(),
                web_server: WebServer {
                    kind: WebServerKind::Nginx,
                    version: "1.30.8".to_owned(),
                },
                backend_port: Port(backend),
                fastcgi_port: Port(fastcgi),
                workers: 4,
                node: None,
            }),
            php: PhpOverrides::default(),
            node: NodeOptions::default(),
            environment: BTreeMap::new(),
            commands: Commands::default(),
            proxy_read_timeout_secs: 300,
            url_rewriting: Default::default(),
            behaviour: Behaviour::default(),
            xdebug: false,
            needs_reinstall: false,
            parked: None,
        }
    }

    fn node_project(name: &str, port: u16) -> Project {
        let mut project = php_project(name, 1, 2);
        project.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(port),
        });
        project
    }

    #[test]
    fn a_duplicate_shares_the_folder_and_gets_new_ports() {
        let mut source = php_project("shop-api", 8081, 9104);
        source.aliases = vec!["api.shop.localhost".to_owned()];
        source.behaviour.start_on_open = true;
        source.commands.install = vec![InstallStep::Composer, InstallStep::Node];
        source.commands.processes = vec![
            ProcessCommand {
                name: "vite".to_owned(),
                command: "npm run dev".to_owned(),
                auto_restart: false,
            },
            ProcessCommand {
                name: "queue".to_owned(),
                command: "php artisan queue:work".to_owned(),
                auto_restart: false,
            },
        ];
        let changes = DuplicateChanges {
            name: "shop-api-8416".to_owned(),
            domain: "shop-api-8416.localhost".to_owned(),
            version: "php-a1b2c3d4".to_owned(),
            web_server: None,
            keep_install: Vec::new(),
            keep_processes: vec!["queue".to_owned()],
        };
        let reserved = [Port(8080), Port(9100), Port(9101), Port(9102), Port(9103)];
        let copy = duplicate(
            &source,
            &changes,
            &PortRanges::default(),
            &reserved,
            &|_| true,
        )
        .unwrap();
        assert_eq!(copy.folder, source.folder);
        assert_eq!(copy.name.as_str(), "shop-api-8416");
        assert!(copy.aliases.is_empty());
        assert!(!copy.behaviour.start_on_open);
        assert!(copy.commands.install.is_empty());
        assert_eq!(copy.commands.processes.len(), 1);
        let Runtime::Php(php) = &copy.runtime else {
            panic!("still a PHP project");
        };
        assert_eq!(php.php, "php-a1b2c3d4");
        assert_eq!(php.web_server.kind, WebServerKind::Nginx);
        assert_eq!(php.backend_port, Port(8082));
        assert_eq!(php.fastcgi_port, Port(9108));
        for port in copy.ports() {
            assert!(!source.ports().contains(&port), "{port} is the source's");
        }
    }

    #[test]
    fn names_follow_the_folder_rules() {
        assert!(ProjectId::new("shop-api").is_ok());
        assert!(ProjectId::new("a1").is_ok());
        for bad in [
            "",
            "Shop",
            "shop_api",
            "-shop",
            "shop-",
            "con",
            "proxy",
            "a b",
            "shop.api",
            &"x".repeat(41),
        ] {
            assert!(ProjectId::new(bad).is_err(), "{bad:?} should be rejected");
        }
        let parsed: Result<ProjectId, _> = serde_json::from_str("\"../evil\"");
        assert!(parsed.is_err(), "a bad name in project.json is rejected");
    }

    #[test]
    fn domains_end_in_an_allowed_suffix() {
        assert!(validate_domain("shop.localhost").is_ok());
        assert!(validate_domain("api.shop.localhost").is_ok());
        assert!(validate_domain("shop.test").is_ok());
        assert!(validate_domain("shop.home.arpa").is_ok());
        assert!(validate_domain("shop.local").is_ok());
        // A suffix saved before the reserved list (design updates BH.6) keeps working.
        assert!(validate_domain("shop.pendevo").is_ok());
        for bad in [
            "shop.dev",
            "shop.com",
            "shop.Test",
            "adminer.test",
            ".localhost",
            "Shop.localhost",
            "shop..localhost",
            "-a.localhost",
            "adminer.localhost",
            "localhost",
        ] {
            assert!(validate_domain(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn a_domain_must_end_in_the_suffix_or_localhost() {
        assert!(check_domain_ending("shop.test", "test").is_ok());
        assert!(check_domain_ending("api.shop.test", "test").is_ok());
        assert!(check_domain_ending("shop.localhost", "test").is_ok());
        assert!(check_domain_ending("shop.home.arpa", "home.arpa").is_ok());
        assert!(check_domain_ending("shop.localhost", "localhost").is_ok());
        let error = check_domain_ending("shop.example", "test").unwrap_err();
        assert_eq!(
            error,
            "shop.example must end in .test or .localhost: other names never reach PenDevo and get no certificate."
        );
        let error = check_domain_ending("shop.test", "localhost").unwrap_err();
        assert!(
            error.starts_with("shop.test must end in .localhost:"),
            "{error}"
        );
        // "mytest" does not end in ".test".
        assert!(check_domain_ending("shop.mytest", "test").is_err());
    }

    #[test]
    fn only_names_the_project_gains_must_end_in_the_suffix() {
        let mut saved = php_project("shop", 8080, 9100);
        saved.domain = "shop.example".to_owned();
        saved.aliases = vec!["old.internal".to_owned()];
        // A project saved before the rule still passes when its names do not change.
        assert!(check_new_domains(Some(&saved), &saved, "test").is_ok());

        let mut edited = saved.clone();
        edited.aliases.push("new.test".to_owned());
        edited.aliases.push("api.localhost".to_owned());
        assert!(check_new_domains(Some(&saved), &edited, "test").is_ok());

        edited.aliases.push("api.internal".to_owned());
        let error = check_new_domains(Some(&saved), &edited, "test").unwrap_err();
        assert!(
            error.starts_with("api.internal must end in .test"),
            "{error}"
        );

        let mut moved = saved.clone();
        moved.domain = "shop.local".to_owned();
        assert!(check_new_domains(Some(&saved), &moved, "test").is_err());

        // A new project has nothing saved: every name is checked.
        assert!(check_new_domains(None, &saved, "test").is_err());
        let mut fresh = php_project("shop", 8080, 9100);
        fresh.domain = "shop.test".to_owned();
        fresh.aliases = vec!["www.shop.localhost".to_owned()];
        assert!(check_new_domains(None, &fresh, "test").is_ok());
    }

    #[test]
    fn a_php_project_reserves_its_whole_fastcgi_block() {
        let project = php_project("shop", 8080, 9100);
        assert_eq!(
            project.ports(),
            vec![Port(8080), Port(9100), Port(9101), Port(9102), Port(9103)]
        );
    }

    #[test]
    fn the_project_file_round_trips() {
        let mut project = php_project("shop", 8080, 9100);
        project.php.memory_limit = Some("1G".to_owned());
        project
            .environment
            .insert("APP_ENV".to_owned(), "local".to_owned());
        project.commands.processes.push(ProcessCommand {
            name: "vite".to_owned(),
            command: "npm run dev -- --port {port}".to_owned(),
            auto_restart: false,
        });
        let text = serde_json::to_string_pretty(&project).unwrap();
        assert!(text.contains("\"kind\": \"php\""), "{text}");
        let back: Project = serde_json::from_str(&text).unwrap();
        assert_eq!(back, project);
    }

    /// Design updates BX 2: a project saved before milestone 43 has no `live_reload` and
    /// loads with it off; a saved switch comes back on.
    #[test]
    fn live_reload_loads_off_from_older_project_files() {
        let mut project = php_project("shop", 8080, 9100);
        project.behaviour.start_on_open = true;
        let mut value = serde_json::to_value(&project).unwrap();
        let behaviour = value
            .get_mut("behaviour")
            .and_then(serde_json::Value::as_object_mut)
            .unwrap();
        assert!(behaviour.remove("live_reload").is_some());
        let older: Project = serde_json::from_value(value).unwrap();
        assert!(!older.behaviour.live_reload);
        assert!(older.behaviour.start_on_open);

        project.behaviour.live_reload = true;
        let text = serde_json::to_string(&project).unwrap();
        let back: Project = serde_json::from_str(&text).unwrap();
        assert!(back.behaviour.live_reload);
    }

    /// Design updates BX 12: a project file saved before milestone 44 has no
    /// `live_skip_paths` and loads with its template's default, so an older WordPress or
    /// Joomla project leaves its admin pages alone; a saved list, also an empty one, is kept.
    #[test]
    fn live_skip_paths_load_with_the_template_default_only_when_missing() {
        let without_list = |template: Template| -> String {
            let mut project = php_project("blog", 8080, 9100);
            project.template = template;
            let mut value = serde_json::to_value(&project).unwrap();
            let behaviour = value
                .get_mut("behaviour")
                .and_then(serde_json::Value::as_object_mut)
                .unwrap();
            assert!(behaviour.remove("live_skip_paths").is_some());
            serde_json::to_string(&value).unwrap()
        };
        let wordpress = project_from_text(&without_list(Template::WordPress)).unwrap();
        assert_eq!(
            wordpress.behaviour.live_skip_paths,
            ["/wp-admin", "/wp-login.php"]
        );
        let joomla = project_from_text(&without_list(Template::Joomla)).unwrap();
        assert_eq!(joomla.behaviour.live_skip_paths, ["/administrator"]);
        let laravel = project_from_text(&without_list(Template::Laravel)).unwrap();
        assert!(laravel.behaviour.live_skip_paths.is_empty());

        // A saved empty list stays empty, a saved list comes back as it was.
        let mut emptied = php_project("blog", 8080, 9100);
        emptied.template = Template::WordPress;
        let text = serde_json::to_string(&emptied).unwrap();
        assert!(text.contains("\"live_skip_paths\":[]"), "{text}");
        assert!(
            project_from_text(&text)
                .unwrap()
                .behaviour
                .live_skip_paths
                .is_empty()
        );
        emptied.behaviour.live_skip_paths = vec!["/admin".to_owned()];
        let text = serde_json::to_string(&emptied).unwrap();
        assert_eq!(
            project_from_text(&text).unwrap().behaviour.live_skip_paths,
            ["/admin"]
        );

        // Through `load_all`, as PenDevo reads its projects at start.
        let data =
            std::env::temp_dir().join(format!("pendevo-live-skip-load-{}", std::process::id()));
        let folder = data.join("projects").join("blog");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(PROJECT_FILE), without_list(Template::WordPress)).unwrap();
        let (loaded, broken) = load_all(&data);
        let _ = std::fs::remove_dir_all(&data);
        assert!(broken.is_empty(), "{broken:?}");
        assert_eq!(
            loaded[0].behaviour.live_skip_paths,
            ["/wp-admin", "/wp-login.php"]
        );
    }

    /// Design updates BX 12: a prefix is written into the proxy route, so only a plain path
    /// is saved; anything else is refused with a message.
    #[test]
    fn live_skip_paths_are_checked_before_they_are_saved() {
        for path in ["/", "/admin", "/wp-login.php", "/a/b_c-d.e~f/", "/Admin2"] {
            assert_eq!(validate_live_skip_path(path), Ok(()), "{path}");
        }
        for path in [
            "",
            "admin",
            " /admin",
            "/my admin",
            "/admin;",
            "/admin'",
            "/admin\"",
            "/admin{",
            "/admin}",
            "/admin$",
            "/admin\\x",
            "/admin?x=1",
            "/admin#x",
            "/admin,/x",
            "/adm(in)",
            "/caf\u{e9}",
            "//admin",
            "/a/../b",
            "/admin\n",
        ] {
            assert!(validate_live_skip_path(path).is_err(), "{path:?}");
        }
        assert!(validate_live_skip_path(&format!("/{}", "a".repeat(200))).is_err());

        let mut project = php_project("blog", 8080, 9100);
        project.behaviour.live_skip_paths = vec!["/wp-admin".to_owned(), "/x;".to_owned()];
        let message = project.validate().unwrap_err();
        assert!(message.contains("\"/x;\""), "{message}");
    }

    #[test]
    fn conflicts_name_the_other_owner() {
        let existing = php_project("shop", 8080, 9100);
        let others = vec![
            Reservation::of_project(&existing),
            Reservation {
                owner: "instance mysql-8-4".to_owned(),
                name: Some("mysql-8-4".to_owned()),
                domains: Vec::new(),
                ports: vec![Port(3307)],
            },
        ];
        let same_name = php_project("shop", 8090, 9200);
        assert!(matches!(
            check_conflicts(&same_name, None, &others),
            Err(ConflictError::NameTaken { .. })
        ));

        let mut same_domain = php_project("blog", 8090, 9200);
        same_domain.aliases.push("shop.localhost".to_owned());
        assert!(matches!(
            check_conflicts(&same_domain, None, &others),
            Err(ConflictError::DomainTaken { .. })
        ));

        let overlapping = php_project("blog", 8090, 9102);
        let error = check_conflicts(&overlapping, None, &others).unwrap_err();
        assert_eq!(
            error,
            ConflictError::PortTaken {
                port: Port(9102),
                other: "project shop".to_owned()
            }
        );

        let instance_port = node_project("app", 3307);
        assert!(error_mentions(
            check_conflicts(&instance_port, None, &others),
            "mysql-8-4"
        ));

        let fine = php_project("blog", 8081, 9104);
        assert!(check_conflicts(&fine, None, &others).is_ok());
    }

    /// `shop.test` and `shop.localhost` both answer on `shop.localhost`, so two projects
    /// cannot have them; a clash saved before this rule still saves (roadmap 41.6).
    #[test]
    fn localhost_twins_clash() {
        let existing = php_project("shop", 8080, 9100);
        assert_eq!(existing.domain, "shop.localhost");
        let others = vec![Reservation::of_project(&existing)];
        let mut twin = php_project("shop-test", 8090, 9200);
        twin.domain = "shop.test".to_owned();
        let error = check_conflicts(&twin, None, &others).unwrap_err();
        assert_eq!(
            error,
            ConflictError::TwinTaken {
                domain: "shop.test".to_owned(),
                theirs: "shop.localhost".to_owned(),
                shared: "shop.localhost".to_owned(),
                other: "project shop".to_owned(),
            }
        );
        // Already saved with the clash: an edit that keeps the name is let through, a new
        // alias with a clash is not.
        let mut edited = twin.clone();
        edited.web_root = "public".to_owned();
        assert!(check_conflicts(&edited, Some(&twin), &others).is_ok());
        edited.aliases.push("api.shop.localhost".to_owned());
        assert!(check_conflicts(&edited, Some(&twin), &others).is_ok());
        let mut other_alias = existing;
        other_alias.aliases.push("api.shop.test".to_owned());
        let others = vec![Reservation::of_project(&other_alias)];
        assert!(matches!(
            check_conflicts(&edited, Some(&twin), &others),
            Err(ConflictError::TwinTaken { .. })
        ));
    }

    fn error_mentions(result: Result<(), ConflictError>, text: &str) -> bool {
        match result {
            Ok(()) => false,
            Err(error) => error.to_string().contains(text),
        }
    }

    #[test]
    fn new_ports_skip_every_reserved_port() {
        let ranges = PortRanges::default();
        let reserved = vec![Port(8080), Port(9100), Port(9101), Port(9102), Port(9103)];
        let free = |_: Port| true;
        let (backend, fastcgi) = new_php_ports(4, &ranges, &reserved, &free).unwrap();
        assert_eq!(backend, Port(8081));
        assert_eq!(fastcgi, Port(9104));
        assert_eq!(
            new_app_port(&ranges, &[Port(3000)], &free).unwrap(),
            Port(3001)
        );
    }

    #[test]
    fn reassign_replaces_only_busy_ports() {
        let ranges = PortRanges::default();
        let mut project = php_project("shop", 8080, 9100);
        let reserved = vec![Port(8081)];
        // Something outside PenDevo took 8080; the php-cgi block is free.
        let is_free = |port: Port| port != Port(8080);
        let changes = reassign_ports(&mut project, &[], &ranges, &reserved, &is_free).unwrap();
        assert_eq!(
            changes,
            vec![PortChange {
                role: PortRole::Backend,
                old: Port(8080),
                new: Port(8082)
            }]
        );
        assert_eq!(project.backend_port(), Port(8082));
        assert!(check_conflicts(&project, None, &[]).is_ok());

        let nothing = reassign_ports(&mut project, &[], &ranges, &reserved, &|_| true).unwrap();
        assert!(nothing.is_empty());
    }

    #[test]
    fn reassign_moves_a_fastcgi_block_when_one_worker_port_is_busy() {
        let ranges = PortRanges::default();
        let mut project = php_project("shop", 8080, 9100);
        let is_free = |port: Port| port != Port(9102);
        let changes = reassign_ports(&mut project, &[], &ranges, &[], &is_free).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].role, PortRole::FastCgi);
        // 9100-9103 are the project's own old ports and 9102 is busy, so the block starts at 9104.
        assert_eq!(changes[0].new, Port(9104));
    }

    #[test]
    fn forced_reassign_of_a_node_project() {
        let ranges = PortRanges::default();
        let mut project = node_project("app", 3000);
        let changes = reassign_ports(
            &mut project,
            &[PortRole::App],
            &ranges,
            &[Port(3001)],
            &|_| true,
        )
        .unwrap();
        assert_eq!(
            changes,
            vec![PortChange {
                role: PortRole::App,
                old: Port(3000),
                new: Port(3002)
            }]
        );
    }

    #[test]
    fn components_in_use_block_removal() {
        let projects = vec![php_project("shop", 8080, 9100), node_project("app", 3000)];
        assert_eq!(
            projects_using(&projects, ComponentKind::Php, "8.4.28").len(),
            1
        );
        assert_eq!(
            projects_using(&projects, ComponentKind::Nginx, "1.30.8")[0].as_str(),
            "shop"
        );
        assert_eq!(
            projects_using(&projects, ComponentKind::Node, "24.22.3")[0].as_str(),
            "app"
        );
        assert!(projects_using(&projects, ComponentKind::Php, "8.3.37").is_empty());
    }

    #[test]
    fn save_load_and_delete() {
        let root = std::env::temp_dir().join(format!("pendevo-projects-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let data = paths.data().to_path_buf();
        let project = php_project("shop", 8080, 9100);
        save(&data, &project).unwrap();
        for folder in [
            paths.project_etc("shop"),
            paths.project_logs("shop"),
            paths.project_run("shop"),
            paths.instance_etc("shop"),
            paths.proxy().join("sites"),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(paths.proxy().join("sites").join("shop.conf"), "server {}").unwrap();
        std::fs::create_dir_all(data.join("projects").join("broken")).unwrap();
        std::fs::write(data.join("projects").join("broken").join(PROJECT_FILE), "{").unwrap();

        let (projects, broken) = load_all(&data);
        assert_eq!(projects, vec![project.clone()]);
        assert_eq!(broken.len(), 1);

        delete_files(&paths, &project.name).unwrap();
        assert!(!project_dir(&data, &project.name).exists());
        assert!(!paths.project_etc("shop").exists());
        assert!(!paths.project_logs("shop").exists());
        assert!(!paths.project_run("shop").exists());
        assert!(
            paths.instance_etc("shop").is_dir(),
            "an instance with the same name keeps its config"
        );
        assert!(!paths.proxy().join("sites").join("shop.conf").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
