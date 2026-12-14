//! The differences between two versions of the same settings (roadmap 22.12): a project, the
//! app's Settings, or one database instance. The app lists them in the band of a page or
//! dialog whose settings were changed somewhere else while it had unsaved edits, and
//! `pendevo config` lists what it changed. Each difference names the setting as the page shows
//! it, with its tab first where the page has tabs ("PHP › memory_limit").

use std::collections::BTreeSet;

use crate::api::Components;
use crate::catalog::ComponentKind;
use crate::databases::config::{InstanceConfig, Persistence};
use crate::databases::instance::{Engine, Instance};
use crate::project::{JsEngine, Project, RunIn, Runtime};
use crate::settings::{CloseAction, Settings, TerminalChoice, WebServerKind};

/// One setting whose value differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingChange {
    /// The setting's name, with its tab first where the page has tabs ("PHP › memory_limit").
    pub setting: String,
    /// The value in the first version.
    pub old: String,
    /// The value in the second version.
    pub new: String,
}

impl SettingChange {
    /// Makes a change from its three texts.
    ///
    /// * `setting` - the setting's name.
    /// * `old` - the value before.
    /// * `new` - the value after.
    ///
    /// Returns the change.
    pub fn new(setting: &str, old: &str, new: &str) -> SettingChange {
        SettingChange {
            setting: setting.to_owned(),
            old: old.to_owned(),
            new: new.to_owned(),
        }
    }
}

impl std::fmt::Display for SettingChange {
    /// Writes "Runtime › PHP: 8.3.28 → 8.4.15", as `pendevo config` lists it.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {} → {}", self.setting, self.old, self.new)
    }
}

/// Collects the differences in the order they are added.
struct List {
    changes: Vec<SettingChange>,
}

impl List {
    /// Returns an empty list.
    fn new() -> List {
        List {
            changes: Vec::new(),
        }
    }

    /// Adds a difference when the two texts are not the same.
    ///
    /// * `setting` - the setting's name.
    /// * `old` - the old value as shown.
    /// * `new` - the new value as shown.
    fn add(&mut self, setting: &str, old: String, new: String) {
        if old != new {
            self.changes.push(SettingChange {
                setting: setting.to_owned(),
                old,
                new,
            });
        }
    }
}

/// Returns "on" or "off".
fn on_off(value: bool) -> String {
    if value { "on" } else { "off" }.to_owned()
}

/// Returns the text, or the word for an empty one.
///
/// * `text` - the value.
/// * `empty` - what an empty value means, such as "none".
fn or_word(text: &str, empty: &str) -> String {
    if text.trim().is_empty() {
        empty.to_owned()
    } else {
        text.to_owned()
    }
}

/// Returns a value a project may leave to the app's default.
///
/// * `value` - the project's own value; `None` uses the default.
fn own_or_default<T: ToString>(value: &Option<T>) -> String {
    match value {
        Some(value) => value.to_string(),
        None => "default".to_owned(),
    }
}

/// Returns the version a pinned build runs, or "none".
///
/// * `components` - the installed builds.
/// * `kind` - the component.
/// * `pin` - the build id (or an older version), if any.
/// * `none` - the word for no build, such as "newest".
fn build_word(
    components: &Components,
    kind: ComponentKind,
    pin: Option<&str>,
    none: &str,
) -> String {
    match pin {
        Some(pin) if !pin.is_empty() => components.version_of(kind, pin),
        _ => none.to_owned(),
    }
}

/// Returns the name of a web server.
fn server_word(kind: WebServerKind) -> &'static str {
    match kind {
        WebServerKind::Apache => "Apache",
        WebServerKind::Nginx => "Nginx",
    }
}

/// Lists the differences between two versions of a project, in the order of the project
/// page's tabs. Xdebug (switched at once, never through Save) and PenDevo's own marks are
/// left out.
///
/// * `old` - the project before.
/// * `new` - the project after.
/// * `components` - the installed builds, to name a pinned build by its version.
///
/// Returns the differences; empty when the settings are the same.
pub fn project_changes(
    old: &Project,
    new: &Project,
    components: &Components,
) -> Vec<SettingChange> {
    let mut list = List::new();
    list.add(
        "General › Web root",
        or_word(&old.web_root, "the folder"),
        or_word(&new.web_root, "the folder"),
    );
    list.add("General › Domain", old.domain.clone(), new.domain.clone());
    list.add(
        "General › Aliases",
        or_word(&old.aliases.join(", "), "none"),
        or_word(&new.aliases.join(", "), "none"),
    );
    match (&old.runtime, &new.runtime) {
        (Runtime::Php(before), Runtime::Php(after)) => {
            list.add(
                "Runtime › PHP",
                components.version_of(ComponentKind::Php, &before.php),
                components.version_of(ComponentKind::Php, &after.php),
            );
            list.add(
                "Runtime › Web server",
                format!(
                    "{} {}",
                    server_word(before.web_server.kind),
                    components.version_of(
                        before.web_server.kind.component(),
                        &before.web_server.version
                    )
                ),
                format!(
                    "{} {}",
                    server_word(after.web_server.kind),
                    components
                        .version_of(after.web_server.kind.component(), &after.web_server.version)
                ),
            );
            list.add(
                "Runtime › Node.js",
                build_word(
                    components,
                    ComponentKind::Node,
                    before.node.as_deref(),
                    "none",
                ),
                build_word(
                    components,
                    ComponentKind::Node,
                    after.node.as_deref(),
                    "none",
                ),
            );
            list.add(
                "Runtime › Port",
                before.backend_port.to_string(),
                after.backend_port.to_string(),
            );
            list.add(
                "Runtime › FastCGI port",
                before.fastcgi_port.to_string(),
                after.fastcgi_port.to_string(),
            );
            list.add(
                "Runtime › Workers",
                before.workers.to_string(),
                after.workers.to_string(),
            );
        }
        (Runtime::Js(before), Runtime::Js(after)) => {
            list.add(
                "Runtime › Runtime",
                js_word(components, before.engine, &before.version),
                js_word(components, after.engine, &after.version),
            );
            list.add(
                "Runtime › Port",
                before.app_port.to_string(),
                after.app_port.to_string(),
            );
        }
        (before, after) => list.add(
            "Runtime › Runtime",
            runtime_word(components, before),
            runtime_word(components, after),
        ),
    }
    list.add(
        "Runtime › Install commands",
        install_words(&old.commands.install),
        install_words(&new.commands.install),
    );
    list.add(
        "Runtime › Processes",
        process_words(&old.commands.processes),
        process_words(&new.commands.processes),
    );
    list.add(
        "Runtime › Start with",
        or_word(&old.start_with.join(", "), "nothing"),
        or_word(&new.start_with.join(", "), "nothing"),
    );
    let (before, after) = (&old.php, &new.php);
    list.add(
        "PHP › memory_limit",
        own_or_default(&before.memory_limit),
        own_or_default(&after.memory_limit),
    );
    list.add(
        "PHP › upload_max_filesize",
        own_or_default(&before.upload_max_filesize),
        own_or_default(&after.upload_max_filesize),
    );
    list.add(
        "PHP › max_execution_time",
        own_or_default(&before.max_execution_time),
        own_or_default(&after.max_execution_time),
    );
    list.add(
        "PHP › max_input_vars",
        own_or_default(&before.max_input_vars),
        own_or_default(&after.max_input_vars),
    );
    list.add(
        "PHP › display_errors",
        own_or_default(&before.display_errors.map(on_off)),
        own_or_default(&after.display_errors.map(on_off)),
    );
    list.add(
        "PHP › date.timezone",
        own_or_default(&before.date_timezone),
        own_or_default(&after.date_timezone),
    );
    let mut names: BTreeSet<&String> = before.extensions.keys().collect();
    names.extend(after.extensions.keys());
    for name in names {
        let word = |value: Option<&bool>| match value {
            Some(on) => on_off(*on),
            None => "default".to_owned(),
        };
        list.add(
            &format!("PHP › extension {name}"),
            word(before.extensions.get(name)),
            word(after.extensions.get(name)),
        );
    }
    list.add(
        "Node › Start timeout",
        format!("{} s", old.node.start_timeout_secs),
        format!("{} s", new.node.start_timeout_secs),
    );
    list.add(
        "Node › NODE_OPTIONS",
        or_word(&old.node.node_options, "none"),
        or_word(&new.node.node_options, "none"),
    );
    list.add(
        "Node › Resolve .localhost names",
        on_off(old.node.resolve_localhost),
        on_off(new.node.resolve_localhost),
    );
    let mut keys: BTreeSet<&String> = old.environment.keys().collect();
    keys.extend(new.environment.keys());
    for key in keys {
        let word = |value: Option<&String>| match value {
            Some(value) => value.clone(),
            None => "not set".to_owned(),
        };
        list.add(
            &format!("Environment › {key}"),
            word(old.environment.get(key)),
            word(new.environment.get(key)),
        );
    }
    list.add(
        "Proxy › Read timeout",
        format!("{} s", old.proxy_read_timeout_secs),
        format!("{} s", new.proxy_read_timeout_secs),
    );
    list.add(
        "Proxy › URL rewriting",
        old.url_rewriting.label().to_owned(),
        new.url_rewriting.label().to_owned(),
    );
    let (before, after) = (&old.behaviour, &new.behaviour);
    list.add(
        "Behaviour › Live reload",
        on_off(before.live_reload),
        on_off(after.live_reload),
    );
    list.add(
        "Behaviour › No live reload on these paths",
        or_word(&before.live_skip_paths.join(", "), "none"),
        or_word(&after.live_skip_paths.join(", "), "none"),
    );
    list.add(
        "Behaviour › Run in",
        run_in_word(before.run_in),
        run_in_word(after.run_in),
    );
    list.add(
        "Behaviour › Keep the window open",
        on_off(before.keep_window_open),
        on_off(after.keep_window_open),
    );
    list.add(
        "Behaviour › Restart on crash",
        on_off(before.restart_on_crash),
        on_off(after.restart_on_crash),
    );
    list.add(
        "Behaviour › Start when PenDevo opens",
        on_off(before.start_on_open),
        on_off(after.start_on_open),
    );
    list.changes
}

/// Returns "Node.js 22.12.0" or "Bun 1.3.2".
fn js_word(components: &Components, engine: JsEngine, pin: &str) -> String {
    let kind = match engine {
        JsEngine::Node => ComponentKind::Node,
        JsEngine::Bun => ComponentKind::Bun,
    };
    format!(
        "{} {}",
        kind.display_name(),
        components.version_of(kind, pin)
    )
}

/// Returns a runtime as one text, for a project that moved between PHP and Node.js or Bun.
fn runtime_word(components: &Components, runtime: &Runtime) -> String {
    match runtime {
        Runtime::Php(php) => format!(
            "PHP {}",
            components.version_of(ComponentKind::Php, &php.php)
        ),
        Runtime::Js(js) => js_word(components, js.engine, &js.version),
    }
}

/// Returns the install steps as one text.
fn install_words(steps: &[crate::project::InstallStep]) -> String {
    let mut words = Vec::new();
    for step in steps {
        words.push(match step {
            crate::project::InstallStep::Composer => "composer install",
            crate::project::InstallStep::Node => "node packages",
            crate::project::InstallStep::Bun => "bun install",
        });
    }
    or_word(&words.join(", "), "none")
}

/// Returns the processes as one text: "app: npm run dev, queue: php artisan queue:work".
fn process_words(processes: &[crate::project::ProcessCommand]) -> String {
    let mut words = Vec::new();
    for process in processes {
        let mut word = format!("{}: {}", process.name, process.command);
        if process.auto_restart {
            word.push_str(" (restarts)");
        }
        words.push(word);
    }
    or_word(&words.join(", "), "none")
}

/// Returns where a project's processes run.
fn run_in_word(run_in: RunIn) -> String {
    match run_in {
        RunIn::Logs => "PenDevo's Logs",
        RunIn::TerminalWindow => "a terminal window",
    }
    .to_owned()
}

/// Lists the differences between two versions of the app's settings, in the order of the
/// Settings page's tabs. What other pages keep in the settings file and the Settings page
/// never holds back (the Projects screen's filters, the folded Databases groups, the
/// Terminal PATH, the pendevo command and the Mailpit build) is left out.
///
/// * `old` - the settings before.
/// * `new` - the settings after.
/// * `components` - the installed builds, to name a pinned build by its version.
///
/// Returns the differences; empty when the settings are the same.
pub fn settings_changes(
    old: &Settings,
    new: &Settings,
    components: &Components,
) -> Vec<SettingChange> {
    let mut list = List::new();
    let folder = |folder: &Option<std::path::PathBuf>| match folder {
        Some(path) => path.display().to_string(),
        None => "default".to_owned(),
    };
    list.add(
        "General › Projects folder",
        folder(&old.projects_folder),
        folder(&new.projects_folder),
    );
    list.add(
        "General › Park the projects folder",
        on_off(old.park_projects_folder),
        on_off(new.park_projects_folder),
    );
    let parked = |folders: &[std::path::PathBuf]| {
        if folders.is_empty() {
            "none".to_owned()
        } else {
            let names: Vec<String> = folders
                .iter()
                .map(|folder| folder.display().to_string())
                .collect();
            names.join(", ")
        }
    };
    list.add(
        "General › Parked folders",
        parked(&old.parked_folders),
        parked(&new.parked_folders),
    );
    list.add(
        "General › Restart projects that were running",
        on_off(old.restart_running_projects),
        on_off(new.restart_running_projects),
    );
    list.add(
        "General › When the window is closed",
        close_word(old.close_action),
        close_word(new.close_action),
    );
    list.add(
        "General › Check for updates once a day",
        on_off(old.check_for_updates_daily),
        on_off(new.check_for_updates_daily),
    );
    list.add(
        "General › Terminal",
        terminal_word(old.terminal),
        terminal_word(new.terminal),
    );
    list.add(
        "General › Editor",
        or_word(&old.editor, "Windows default"),
        or_word(&new.editor, "Windows default"),
    );
    list.add(
        "General › Max log size",
        format!("{} MB", old.max_log_size_mb),
        format!("{} MB", new.max_log_size_mb),
    );
    let (before, after) = (&old.defaults, &new.defaults);
    let builds = [
        (
            "New projects › PHP",
            ComponentKind::Php,
            &before.php,
            &after.php,
        ),
        (
            "New projects › Node.js",
            ComponentKind::Node,
            &before.node,
            &after.node,
        ),
        (
            "New projects › Apache",
            ComponentKind::Apache,
            &before.apache,
            &after.apache,
        ),
        (
            "New projects › Nginx",
            ComponentKind::Nginx,
            &before.nginx,
            &after.nginx,
        ),
        (
            "New projects › Bun",
            ComponentKind::Bun,
            &before.bun,
            &after.bun,
        ),
    ];
    for (setting, kind, before_pin, after_pin) in builds {
        list.add(
            setting,
            build_word(components, kind, before_pin.as_deref(), "newest"),
            build_word(components, kind, after_pin.as_deref(), "newest"),
        );
        if setting == "New projects › PHP" {
            list.add(
                "New projects › Web server",
                server_word(before.web_server).to_owned(),
                server_word(after.web_server).to_owned(),
            );
        }
    }
    let (before, after) = (&old.php, &new.php);
    list.add(
        "New projects › memory_limit",
        before.memory_limit.clone(),
        after.memory_limit.clone(),
    );
    list.add(
        "New projects › upload_max_filesize",
        before.upload_max_filesize.clone(),
        after.upload_max_filesize.clone(),
    );
    list.add(
        "New projects › post_max_size",
        before.post_max_size.clone(),
        after.post_max_size.clone(),
    );
    list.add(
        "New projects › max_execution_time",
        before.max_execution_time.to_string(),
        after.max_execution_time.to_string(),
    );
    list.add(
        "New projects › max_input_vars",
        before.max_input_vars.to_string(),
        after.max_input_vars.to_string(),
    );
    list.add(
        "New projects › display_errors",
        on_off(before.display_errors),
        on_off(after.display_errors),
    );
    list.add(
        "New projects › date.timezone",
        before.date_timezone.clone(),
        after.date_timezone.clone(),
    );
    let (before, after) = (&old.proxy, &new.proxy);
    list.add(
        "Web and domains › Web proxy port",
        before.port.to_string(),
        after.port.to_string(),
    );
    list.add(
        "Web and domains › Proxy Nginx",
        build_word(
            components,
            ComponentKind::Nginx,
            before.nginx.as_deref(),
            "newest",
        ),
        build_word(
            components,
            ComponentKind::Nginx,
            after.nginx.as_deref(),
            "newest",
        ),
    );
    list.add(
        "Web and domains › Domain suffix",
        format!(".{}", before.domain_suffix),
        format!(".{}", after.domain_suffix),
    );
    list.add(
        "Web and domains › HTTPS port",
        before.https_port.to_string(),
        after.https_port.to_string(),
    );
    list.add(
        "Services › Web proxy starts with PenDevo",
        on_off(before.start_on_open),
        on_off(after.start_on_open),
    );
    list.add(
        "Services › Mailpit starts with PenDevo",
        on_off(old.mailpit_start_on_open),
        on_off(new.mailpit_start_on_open),
    );
    let (before, after) = (&old.ports, &new.ports);
    let ports = [
        (
            "Ports and network › Project web servers",
            before.web,
            after.web,
        ),
        ("Ports and network › Node apps", before.node, after.node),
        (
            "Ports and network › PHP FastCGI",
            before.fastcgi,
            after.fastcgi,
        ),
        (
            "Ports and network › MySQL and MariaDB",
            before.mysql,
            after.mysql,
        ),
        (
            "Ports and network › PostgreSQL",
            before.postgresql,
            after.postgresql,
        ),
        ("Ports and network › MongoDB", before.mongodb, after.mongodb),
        ("Ports and network › Redis", before.redis, after.redis),
        (
            "Ports and network › Meilisearch",
            before.meilisearch,
            after.meilisearch,
        ),
    ];
    for (setting, before_port, after_port) in ports {
        list.add(setting, before_port.to_string(), after_port.to_string());
    }
    list.add(
        "Ports and network › Mailpit SMTP / inbox",
        format!("{} / {}", before.mailpit_smtp, before.mailpit_ui),
        format!("{} / {}", after.mailpit_smtp, after.mailpit_ui),
    );
    list.add(
        "Ports and network › HTTP proxy for downloads",
        or_word(&old.download_proxy, "none"),
        or_word(&new.download_proxy, "none"),
    );
    list.changes
}

/// Returns the word for what closing the window does.
fn close_word(action: CloseAction) -> String {
    match action {
        CloseAction::Ask => "Ask",
        CloseAction::KeepInTray => "Keep running in the tray",
        CloseAction::Quit => "Quit",
    }
    .to_owned()
}

/// Returns the word for the terminal choice.
fn terminal_word(choice: TerminalChoice) -> String {
    match choice {
        TerminalChoice::Auto => "Auto",
        TerminalChoice::Pwsh => "PowerShell 7",
        TerminalChoice::WindowsPowershell => "Windows PowerShell",
        TerminalChoice::Cmd => "Command Prompt",
    }
    .to_owned()
}

/// Lists the differences between two versions of a database instance's Instance config: its
/// build and the options of its engine, named as the dialog names them. A password is never
/// shown, only whether one is set.
///
/// * `old` - the instance before.
/// * `new` - the instance after.
/// * `components` - the installed builds, to name a build by its version.
///
/// Returns the differences; empty when the options are the same.
pub fn instance_changes(
    old: &Instance,
    new: &Instance,
    components: &Components,
) -> Vec<SettingChange> {
    let mut list = List::new();
    let kind = new.engine.component();
    list.add(
        "Build",
        components.version_of(kind, &old.version),
        components.version_of(kind, &new.version),
    );
    config_changes(&mut list, new.engine, &old.config, &new.config);
    list.changes
}

/// Adds the differences of the options one engine uses.
///
/// * `list` - where they go.
/// * `engine` - the instance's engine.
/// * `old` - the options before.
/// * `new` - the options after.
fn config_changes(list: &mut List, engine: Engine, old: &InstanceConfig, new: &InstanceConfig) {
    match engine {
        Engine::Mysql | Engine::Mariadb => {
            list.add(
                "innodb_buffer_pool_size",
                old.innodb_buffer_pool_size.clone(),
                new.innodb_buffer_pool_size.clone(),
            );
            list.add(
                "max_allowed_packet",
                old.max_allowed_packet.clone(),
                new.max_allowed_packet.clone(),
            );
            list.add(
                "max_connections",
                old.max_connections.to_string(),
                new.max_connections.to_string(),
            );
            list.add(
                "sql_mode",
                or_word(&old.sql_mode, "server default"),
                or_word(&new.sql_mode, "server default"),
            );
        }
        Engine::Redis => {
            list.add("maxmemory", old.maxmemory.clone(), new.maxmemory.clone());
            list.add(
                "maxmemory-policy",
                old.maxmemory_policy.clone(),
                new.maxmemory_policy.clone(),
            );
            list.add(
                "Persistence",
                persistence_word(old.persistence),
                persistence_word(new.persistence),
            );
            let password = |config: &InstanceConfig| {
                if config.password.is_some() {
                    "set"
                } else {
                    "none"
                }
                .to_owned()
            };
            let (before, after) = (password(old), password(new));
            if before == after && old.password != new.password {
                list.add("Password", "set".to_owned(), "set (a new one)".to_owned());
            } else {
                list.add("Password", before, after);
            }
        }
        Engine::Postgresql => {
            list.add(
                "shared_buffers",
                old.shared_buffers.clone(),
                new.shared_buffers.clone(),
            );
            list.add("work_mem", old.work_mem.clone(), new.work_mem.clone());
            list.add(
                "max_connections",
                old.pg_max_connections.to_string(),
                new.pg_max_connections.to_string(),
            );
            list.add(
                "log_min_duration_statement",
                old.log_min_duration_statement.to_string(),
                new.log_min_duration_statement.to_string(),
            );
        }
        Engine::Mongodb => {
            list.add("Authentication", on_off(old.auth), on_off(new.auth));
            list.add(
                "cacheSizeGB",
                or_word(&old.cache_size_gb, "MongoDB picks"),
                or_word(&new.cache_size_gb, "MongoDB picks"),
            );
            list.add(
                "maxIncomingConnections",
                old.max_incoming_connections.to_string(),
                new.max_incoming_connections.to_string(),
            );
            list.add(
                "slowOpThresholdMs",
                old.slow_op_threshold_ms.to_string(),
                new.slow_op_threshold_ms.to_string(),
            );
        }
        Engine::Meilisearch => {
            list.add("Master key", on_off(old.master_key), on_off(new.master_key));
            list.add(
                "max_indexing_memory",
                or_word(&old.max_indexing_memory, "two thirds of the RAM"),
                or_word(&new.max_indexing_memory, "two thirds of the RAM"),
            );
            list.add(
                "max_indexing_threads",
                or_word(&old.max_indexing_threads, "half the cores"),
                or_word(&new.max_indexing_threads, "half the cores"),
            );
        }
    }
}

/// Returns the word for a Redis persistence choice.
fn persistence_word(persistence: Persistence) -> String {
    persistence.label().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::php_project;

    #[test]
    fn the_same_project_has_no_changes() {
        let project = php_project("shop", 8080, 9100);
        assert!(project_changes(&project, &project.clone(), &Components::default()).is_empty());
    }

    #[test]
    fn project_changes_name_the_tab_and_both_values() {
        let old = php_project("shop", 8080, 9100);
        let mut new = old.clone();
        new.php.memory_limit = Some("1G".to_owned());
        new.domain = "shop2.localhost".to_owned();
        new.behaviour.start_on_open = !old.behaviour.start_on_open;
        new.behaviour.live_reload = !old.behaviour.live_reload;
        new.behaviour.live_skip_paths = vec!["/wp-admin".to_owned(), "/wp-login.php".to_owned()];
        new.php.extensions.insert("intl".to_owned(), true);
        new.xdebug = !old.xdebug;
        new.needs_reinstall = !old.needs_reinstall;
        new.url_rewriting = crate::project::UrlRewriting::FilesOnly;
        let changes = project_changes(&old, &new, &Components::default());
        let settings: Vec<&str> = changes
            .iter()
            .map(|change| change.setting.as_str())
            .collect();
        assert_eq!(
            settings,
            [
                "General › Domain",
                "PHP › memory_limit",
                "PHP › extension intl",
                "Proxy › URL rewriting",
                "Behaviour › Live reload",
                "Behaviour › No live reload on these paths",
                "Behaviour › Start when PenDevo opens",
            ],
            "Xdebug and the reinstall mark are not settings of the page"
        );
        assert_eq!(
            changes[1],
            SettingChange::new("PHP › memory_limit", "default", "1G")
        );
        assert_eq!(
            changes[2],
            SettingChange::new("PHP › extension intl", "default", "on")
        );
        assert_eq!(changes[1].to_string(), "PHP › memory_limit: default → 1G");
        assert_eq!(
            changes[5],
            SettingChange::new(
                "Behaviour › No live reload on these paths",
                "none",
                "/wp-admin, /wp-login.php"
            )
        );
    }

    #[test]
    fn a_new_php_build_is_named_by_its_version() {
        let old = php_project("shop", 8080, 9100);
        let mut new = old.clone();
        if let Runtime::Php(php) = &mut new.runtime {
            php.php = "8.4.15".to_owned();
            php.backend_port = crate::ports::Port(8090);
        }
        let changes = project_changes(&old, &new, &Components::default());
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert_eq!(changes[0].setting, "Runtime › PHP");
        assert_eq!(changes[0].new, "8.4.15");
        assert_eq!(
            changes[1],
            SettingChange::new("Runtime › Port", "8080", "8090")
        );
    }

    #[test]
    fn settings_changes_leave_out_what_other_pages_keep() {
        let old = Settings::default();
        let mut new = old.clone();
        new.defaults.web_server = WebServerKind::Nginx;
        new.php.memory_limit = "1G".to_owned();
        new.pendevo_command = true;
        new.projects_view.sort = crate::settings::ProjectSort::Status;
        new.databases_folded.push(Engine::Redis);
        new.mailpit_build = Some("mailpit-1.29.0".to_owned());
        new.ports.mailpit_ui = crate::ports::Port(8026);
        let changes = settings_changes(&old, &new, &Components::default());
        assert_eq!(
            changes,
            [
                SettingChange::new("New projects › Web server", "Apache", "Nginx"),
                SettingChange::new("New projects › memory_limit", "512M", "1G"),
                SettingChange::new(
                    "Ports and network › Mailpit SMTP / inbox",
                    "1025 / 8025",
                    "1025 / 8026"
                ),
            ]
        );
        assert!(settings_changes(&old, &old.clone(), &Components::default()).is_empty());
    }

    #[test]
    fn instance_changes_list_only_the_engine_options_and_hide_passwords() {
        let old = Instance {
            pinned_build: None,
            name: "redis-a".to_owned(),
            engine: Engine::Redis,
            version: "8.2.1".to_owned(),
            port: crate::ports::Port(6380),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: InstanceConfig::default(),
        };
        let mut new = old.clone();
        new.config.maxmemory = "256M".to_owned();
        // A MySQL option is not one Redis uses.
        new.config.max_connections = 500;
        new.config.password =
            Some(crate::databases::secret::Secret::protect("secret-one").unwrap());
        let changes = instance_changes(&old, &new, &Components::default());
        assert_eq!(
            changes,
            [
                SettingChange::new("maxmemory", "0", "256M"),
                SettingChange::new("Password", "none", "set"),
            ]
        );
        let mut newer = new.clone();
        newer.config.password =
            Some(crate::databases::secret::Secret::protect("secret-two").unwrap());
        newer.version = "8.2.2".to_owned();
        let changes = instance_changes(&new, &newer, &Components::default());
        assert_eq!(
            changes,
            [
                SettingChange::new("Build", "8.2.1", "8.2.2"),
                SettingChange::new("Password", "set", "set (a new one)"),
            ]
        );
    }
}
