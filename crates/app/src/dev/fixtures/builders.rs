//! Small builders the fixtures share: projects, runtimes, processes, instances, databases,
//! log files, installed builds and catalog releases.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pendevo_core::api::{
    DatabaseInfo, InstalledComponent, InstanceStatus, InstanceView, LogFile, ProcessKind,
    ProcessState, ProcessView, ProjectStatus, ProjectView, Snapshot,
};
use pendevo_core::builds::detect::Health;
use pendevo_core::catalog::{ArchiveKind, ComponentKind, Release};
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::logs::clean::{Color, Span, Style, StyledLine};
use pendevo_core::logs::tail::{LogBuffer, LogLine};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::project::{
    Behaviour, Commands, JsEngine, JsRuntime, NodeOptions, PhpOverrides, PhpRuntime,
    ProcessCommand, Project, ProjectId, Runtime, Template, WebServer,
};
use pendevo_core::settings::WebServerKind;

/// Returns the id of a sample project.
///
/// * `name` - a valid project name.
///
/// Returns the id.
#[expect(
    clippy::expect_used,
    reason = "fixture names are constants that are known to be valid"
)]
pub(super) fn id(name: &str) -> ProjectId {
    ProjectId::new(name).expect("fixture names are valid")
}

/// Returns a project with the settings every fixture shares.
///
/// * `name` - its name; its folder and domain follow from it.
/// * `template` - its template.
/// * `runtime` - its runtime.
///
/// Returns the project.
pub(super) fn project(name: &str, template: Template, runtime: Runtime) -> Project {
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name: id(name),
        folder: PathBuf::from(format!(r"D:\PenDevo\www\{name}")),
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template,
        runtime,
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment: Default::default(),
        commands: Commands::default(),
        proxy_read_timeout_secs: 60,
        url_rewriting: Default::default(),
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
        parked: None,
    }
}

/// Returns a PHP runtime with four FastCGI workers.
///
/// * `version` - the PHP version or build id.
/// * `server` - the web server.
/// * `server_version` - the web server's version.
/// * `port` - the web server's port.
/// * `fastcgi` - the FastCGI port.
///
/// Returns the runtime.
pub(super) fn php(
    version: &str,
    server: WebServerKind,
    server_version: &str,
    port: u16,
    fastcgi: u16,
) -> Runtime {
    Runtime::Php(PhpRuntime {
        php: version.to_owned(),
        web_server: WebServer {
            kind: server,
            version: server_version.to_owned(),
        },
        backend_port: Port(port),
        fastcgi_port: Port(fastcgi),
        workers: 4,
        node: None,
    })
}

/// Returns a JavaScript runtime.
///
/// * `engine` - Node.js or Bun.
/// * `version` - its version.
/// * `port` - the app's port.
///
/// Returns the runtime.
pub(super) fn js(engine: JsEngine, version: &str, port: u16) -> Runtime {
    Runtime::Js(JsRuntime {
        engine,
        version: version.to_owned(),
        app_port: Port(port),
    })
}

/// Returns a project's environment variables.
///
/// * `pairs` - each name and value.
///
/// Returns them by name.
pub(super) fn environment(pairs: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// Returns a project process command that restarts by itself.
///
/// * `name` - the process name.
/// * `command` - the command line.
///
/// Returns the command.
pub(super) fn command(name: &str, command: &str) -> ProcessCommand {
    ProcessCommand {
        name: name.to_owned(),
        command: command.to_owned(),
        auto_restart: true,
    }
}

/// Returns a view of a project with no processes and nothing to report.
///
/// * `project` - the project.
/// * `status` - its status.
///
/// Returns the view.
pub(super) fn view(project: Project, status: ProjectStatus) -> ProjectView {
    let log_folder = Paths::at(Path::new(r"D:\PenDevo")).project_logs(project.name.as_str());
    ProjectView {
        waiting_for: None,
        failed_link: None,
        http: Default::default(),
        problems: Vec::new(),
        code_removal: None,
        live: None,
        project,
        status,
        processes: Vec::new(),
        error: None,
        progress: None,
        suggestion: None,
        terminal_process: None,
        warning: None,
        local_url: None,
        last_started_ms: None,
        busy: false,
        log_folder,
        framework: None,
        folder_info: Default::default(),
        newer_installed: Vec::new(),
        has_htaccess: false,
        url_rewriting: None,
        share: None,
        missing_builds: Vec::new(),
        vite_hot: false,
    }
}

/// Returns a project process with no logs, pid or restarts.
///
/// * `key` - its key, also its log prefix.
/// * `label` - what its row says.
/// * `kind` - its kind.
/// * `state` - its state.
/// * `port` - the port it listens on, if any.
///
/// Returns the process.
pub(super) fn process(
    key: &str,
    label: &str,
    kind: ProcessKind,
    state: ProcessState,
    port: Option<u16>,
) -> ProcessView {
    ProcessView {
        key: key.to_owned(),
        label: label.to_owned(),
        prefix: key.to_owned(),
        kind,
        state,
        port: port.map(Port),
        last_port: None,
        pid: None,
        workers: None,
        restarts_used: 0,
        started_ms: None,
        terminal_window: None,
        logs: Vec::new(),
        hint: None,
    }
}

/// Returns a running project process.
///
/// * `key` - its key, also its log prefix.
/// * `label` - what its row says.
/// * `kind` - its kind.
/// * `port` - the port it listens on, if any.
///
/// Returns the process.
pub(super) fn running(key: &str, label: &str, kind: ProcessKind, port: Option<u16>) -> ProcessView {
    process(key, label, kind, ProcessState::Running, port)
}

/// Returns the web server and php-cgi processes of a running PHP project.
///
/// * `server` - the web server's key and label.
/// * `php` - the PHP version php-cgi's label shows.
/// * `port` - the web server's port.
/// * `fastcgi` - the FastCGI port.
///
/// Returns the two processes.
pub(super) fn php_processes(server: &str, php: &str, port: u16, fastcgi: u16) -> Vec<ProcessView> {
    let mut fastcgi_view = running(
        "php-cgi",
        &format!("php-cgi {php}"),
        ProcessKind::FastCgi,
        Some(fastcgi),
    );
    fastcgi_view.workers = Some(4);
    fastcgi_view.prefix = "php".to_owned();
    vec![
        running(server, server, ProcessKind::WebServer, Some(port)),
        fastcgi_view,
    ]
}

/// Returns a database instance that has been set up, with no users.
///
/// * `name` - its name.
/// * `engine` - its engine.
/// * `version` - its version or build id.
/// * `port` - its port.
///
/// Returns the instance.
pub(super) fn instance(name: &str, engine: Engine, version: &str, port: u16) -> Instance {
    Instance {
        pinned_build: None,
        name: name.to_owned(),
        engine,
        version: version.to_owned(),
        port: Port(port),
        start_on_open: false,
        initialized: true,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    }
}

/// Returns a view of an instance, with its override file, backups folder and connection
/// details.
///
/// * `instance` - the instance.
/// * `state` - its process state.
/// * `started_ms` - when it started, if it runs.
///
/// Returns the view.
pub(super) fn instance_view(
    instance: Instance,
    state: ProcessState,
    started_ms: Option<u64>,
) -> InstanceView {
    let override_name = match instance.engine {
        Engine::Redis => "redis.override.conf",
        Engine::Postgresql => "postgresql.override.conf",
        Engine::Mongodb => "mongod.override.yaml",
        Engine::Meilisearch => "meilisearch.override.toml",
        Engine::Mysql | Engine::Mariadb => "my.override.ini",
    };
    let override_file = std::path::PathBuf::from(format!(
        "D:\\PenDevo\\data\\etc\\instances\\{}\\{override_name}",
        instance.name
    ));
    let status = InstanceStatus::from_parts(None, &state);
    let connection = pendevo_core::api::ConnectionDetails::for_instance(&instance, &[]);
    let backups_folder =
        std::path::PathBuf::from(format!("D:\\PenDevo\\data\\backups\\{}", instance.name));
    InstanceView {
        connection,
        linked_by: Vec::new(),
        instance,
        state,
        pid: None,
        disk_bytes: None,
        databases: Vec::new(),
        creating: Vec::new(),
        dropping: Vec::new(),
        busy: None,
        queued: false,
        status,
        logs: Vec::new(),
        backups: Vec::new(),
        backups_read: true,
        backups_folder,
        started_ms,
        override_file,
        indexes: Vec::new(),
        search_key: None,
        start_line: None,
        start_error: None,
    }
}

/// A database of the Databases screens.
///
/// * `name` - its name.
/// * `megabytes` - its size.
/// * `last_backup_ms` - when it was last backed up.
///
/// Returns the database.
pub(super) fn database(name: &str, megabytes: u64, last_backup_ms: Option<u64>) -> DatabaseInfo {
    DatabaseInfo {
        name: name.to_owned(),
        size_bytes: megabytes * 1_000_000,
        last_backup_ms,
    }
}

/// A log file whose buffer holds the given lines, one second apart from `start_ms`.
///
/// * `path` - the file.
/// * `size` - its size in bytes.
/// * `start_ms` - the time of the first line.
/// * `lines` - each line as spans of text and an ANSI colour.
///
/// Returns the log file.
pub(super) fn log_file(
    path: PathBuf,
    size: u64,
    start_ms: u64,
    lines: &[&[(&str, Option<u8>)]],
) -> LogFile {
    let mut buffer = LogBuffer::default();
    for (index, spans) in lines.iter().enumerate() {
        let spans = spans
            .iter()
            .map(|(text, color)| Span {
                text: (*text).to_owned(),
                style: Style {
                    foreground: color.map(Color::Indexed),
                    ..Style::default()
                },
            })
            .collect();
        buffer.push(LogLine {
            time_ms: start_ms + index as u64 * 1000,
            source: Arc::from("fixture"),
            line: StyledLine { spans },
        });
    }
    LogFile {
        label: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path,
        size,
        rotated: Vec::new(),
        buffer: Arc::new(Mutex::new(buffer)),
    }
}

/// A log file whose lines are each one span in one colour, at the given times.
///
/// * `path` - the file.
/// * `lines` - (time, text, colour) of each line.
///
/// Returns the log file.
pub(super) fn timed_log(path: PathBuf, lines: &[(u64, &str, Option<u8>)]) -> LogFile {
    let mut file = log_file(path, 40_000, 0, &[]);
    let mut buffer = LogBuffer::default();
    for (time, text, color) in lines {
        buffer.push(LogLine {
            time_ms: *time,
            source: Arc::from("fixture"),
            line: StyledLine::plain(
                text,
                Style {
                    foreground: color.map(Color::Indexed),
                    ..Style::default()
                },
            ),
        });
    }
    file.buffer = Arc::new(Mutex::new(buffer));
    file
}

/// Returns an installed build for the fixtures: recognised, runs, installed by PenDevo, unused.
///
/// * `kind` - the component.
/// * `version` - the version found.
/// * `folder_name` - the folder under `bin\<component>`.
/// * `megabytes` - the size on disk.
pub(crate) fn installed_build(
    kind: ComponentKind,
    version: &str,
    folder_name: &str,
    megabytes: u64,
) -> InstalledComponent {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in folder_name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let build = if kind == ComponentKind::Php {
        "NTS x64"
    } else {
        "x64"
    };
    InstalledComponent {
        kind,
        id: Some(format!("{}-{hash:08x}", kind.folder_name())),
        folder_name: folder_name.to_owned(),
        folder: PathBuf::from(format!(
            "D:\\PenDevo\\data\\bin\\{}\\{folder_name}",
            kind.folder_name()
        )),
        version: version.to_owned(),
        build: build.to_owned(),
        added_by_hand: false,
        health: Health::Ready,
        folder_name_says: None,
        xdebug: None,
        php_extensions: Vec::new(),
        pecl_offers: Vec::new(),
        corepack: kind == ComponentKind::Node && pendevo_core::node::release_has_corepack(version),
        size_bytes: megabytes * 1024 * 1024,
        used_by_projects: Vec::new(),
        used_by_instances: Vec::new(),
        used_by_proxy: false,
        used_by_adminer: false,
        on_terminal_path: false,
    }
}

/// Returns installed builds with the folder names their downloads unpack to, 30 MB each, for
/// screens that only need builds to pick from.
///
/// * `list` - the components and versions.
pub(super) fn simple_builds(list: &[(ComponentKind, &str)]) -> Vec<InstalledComponent> {
    let mut builds = Vec::new();
    for (kind, version) in list {
        builds.push(installed_build(
            *kind,
            version,
            &download_folder_name(*kind, version),
            30,
        ));
    }
    builds
}

/// Returns the folder name a component's download unpacks to, such as
/// `php-8.4.15-nts-Win32-vs17-x64` or `node-v24.11.0-win-x64`.
///
/// * `kind` - the component.
/// * `version` - the version.
///
/// Returns the folder name.
pub(super) fn download_folder_name(kind: ComponentKind, version: &str) -> String {
    match kind {
        ComponentKind::Php => format!("php-{version}-nts-Win32-vs17-x64"),
        ComponentKind::Apache => format!("httpd-{version}-250207-win64-VS17"),
        ComponentKind::Node => format!("node-v{version}-win-x64"),
        ComponentKind::Bun => format!("bun-v{version}-windows-x64"),
        ComponentKind::Mysql | ComponentKind::Mariadb => {
            format!("{}-{version}-winx64", kind.folder_name())
        }
        ComponentKind::Postgresql => format!("postgresql-{version}-windows-x64"),
        ComponentKind::Mongodb => format!("mongodb-win32-x86_64-windows-{version}"),
        _ => format!("{}-{version}", kind.folder_name()),
    }
}

/// Returns the build id of an installed build, as Settings saves it (design updates T).
///
/// * `snapshot` - the installed builds.
/// * `kind` - the component.
/// * `version` - the build's version.
///
/// Returns the id, or the version when no such build is installed.
pub(super) fn build_id(snapshot: &Snapshot, kind: ComponentKind, version: &str) -> String {
    snapshot
        .components
        .build(kind, version)
        .and_then(|build| build.id.clone())
        .unwrap_or_else(|| version.to_owned())
}

/// Returns a catalog release with no download address or checksum.
///
/// * `kind` - the component.
/// * `version` - the version.
/// * `build` - the build label.
/// * `megabytes` - the download size.
/// * `lts` - whether it is a long-term support release.
///
/// Returns the release.
pub(super) fn release(
    kind: ComponentKind,
    version: &str,
    build: &str,
    megabytes: u64,
    lts: bool,
) -> Release {
    Release {
        kind,
        version: version.to_owned(),
        build: build.to_owned(),
        urls: Vec::new(),
        sha256: None,
        sha256_source: None,
        sha1: None,
        archived: false,
        arch: Default::default(),
        size: Some(megabytes * 1_000_000),
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts,
        end_of_life_mark: false,
        support_until: None,
        note: None,
    }
}
