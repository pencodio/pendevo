//! Starting and stopping a project (spec: "Project commands", "Start sequence of a Node or Bun
//! project", "Stop in reverse start order").
//!
//! A PHP project runs php-cgi, then its web server, then its own processes (queue workers
//! and the like). A Node or Bun project runs its processes; the first one is the dev server
//! whose port must answer. Dependency installs run before any of them.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::catalog::ComponentKind;
use crate::catalog::install::{component_dir, is_installed};
use crate::logs::clean::{LineCleaner, local_url};
use crate::logs::rotate::{Rotation, rotate_if_over};
use crate::paths::Paths;
use crate::platform::windows::CommandLine;
use crate::ports::Port;
use crate::power::Clock;
use crate::process::group::ServiceGroup;
use crate::process::state::{ServiceState, StateKind};
use crate::process::supervisor::{Service, ServiceSpec, ServiceStatus, TerminalRun};
use crate::project::{InstallStep, JsEngine, JsRuntime, PhpRuntime, Project, RunIn, Runtime};
use crate::runtime::env::Environment;
use crate::runtime::oneshot::{self, OneShot, cmd_arguments, cmd_exe, write_heading};
use crate::runtime::slow_start::SERVER_START_LIMIT;
use crate::runtime::terminal::{WindowRun, pick_shell, window_arguments};
use crate::runtime::{RunError, write_dns_preload};
use crate::services::php_cgi::{one_process_per_worker, worker_ports};
use crate::services::{Installed, ProjectFolders, slashed, write_php_project};
use crate::settings::{Settings, WebServerKind};

/// php-cgi and the web servers open their port in about a second (spec: php-cgi about 10 s),
/// but while their process is alive they may take up to this long on a slow hard disk
/// (roadmap milestone 40); a process that ends fails at once.
const SERVER_START_TIMEOUT: Duration = SERVER_START_LIMIT;

/// A dependency install may take this long.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// One process of a running project.
pub struct ProjectService {
    /// Shown in the UI: "php-cgi 8.4.28", "nginx 1.30.8", "app", "queue".
    pub name: String,
    /// The process, or for PHP 5.6 and 7.0 one php-cgi per worker.
    pub service: Arc<ServiceGroup>,
    /// Files the process reads when it starts (`php.ini`, the web server's config, the
    /// script of a terminal window). A change to one restarts it after a save.
    inputs: Vec<PathBuf>,
}

/// The contents of the files the processes read at start, by path; `None` for a file that
/// cannot be read. See [`ProjectRunner::read_inputs`].
pub type InputContents = HashMap<PathBuf, Option<Vec<u8>>>;

impl std::fmt::Debug for ProjectService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProjectService")
            .field("name", &self.name)
            .field("status", &self.service.status())
            .finish()
    }
}

/// A dependency install that the next start runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedInstall {
    /// Shown as "Step 1 of 2: npm install".
    pub label: String,
    /// The command line, run through `cmd.exe`.
    pub line: String,
    /// The folder is cleared first (a reinstall after a Node major or engine change).
    pub remove_node_modules: bool,
    /// An npm install: PenDevo writes its own marker in `node_modules` when it succeeds, as
    /// npm 6 (Node 10 to 14) writes no `node_modules/.package-lock.json`.
    pub writes_npm_marker: bool,
    /// Composer leaves `installed.json` untouched when it has nothing to install, so without a
    /// new date the file stays older than `composer.lock` and every start installs again.
    pub refreshes_installed_json: bool,
    /// The tool was not found on the commands' PATH, so the line keeps its bare name and
    /// `cmd.exe` is told not to look in the project folder for it (security review L6).
    pub tool_not_found: bool,
}

/// The variable that stops `cmd.exe` from looking in the current folder for a program named
/// without a path (security review L6).
const NO_CURRENT_FOLDER: &str = "NoDefaultCurrentDirectoryInExePath";

/// The tools whose `<tool> run <script>` lines are ticked `package.json` scripts.
const SCRIPT_RUNNERS: [&str; 4] = ["npm", "pnpm", "yarn", "bun"];

/// Returns the names of the `scripts` of a folder's `package.json`.
///
/// * `folder` - the project folder.
fn package_scripts(folder: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(folder.join("package.json")) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    match parsed.get("scripts").and_then(serde_json::Value::as_object) {
        Some(scripts) => scripts.keys().cloned().collect(),
        None => Vec::new(),
    }
}

/// Tells which tool runs a ticked `package.json` script: a line `<tool> run <script>` (with
/// flags after it) where the tool is npm, pnpm, yarn or Bun and the script is in
/// `package.json`, as the On start dialog reads ticked scripts. A Custom process the user
/// typed is anything else and runs as written (design updates BI.5).
///
/// * `line` - the process's command.
/// * `scripts` - the scripts of `package.json`.
///
/// Returns the tool, or `None` for a Custom process.
pub fn script_runner<'a>(line: &'a str, scripts: &[String]) -> Option<&'a str> {
    let mut words = line.split(' ');
    let tool = words.next()?;
    if !SCRIPT_RUNNERS.contains(&tool) || words.next() != Some("run") {
        return None;
    }
    let script = words.next()?;
    scripts.iter().any(|name| name == script).then_some(tool)
}

/// Puts a tool's full path in place of its bare name at the start of a line.
///
/// * `line` - such as `npm install`; it starts with `tool` and a space or ends there.
/// * `tool` - the bare name.
/// * `program` - the tool's full path.
///
/// Returns the line with the path quoted, such as `"D:\...\npm.cmd" install`.
pub fn with_full_tool(line: &str, tool: &str, program: &Path) -> String {
    let rest = line.strip_prefix(tool).unwrap_or(line);
    format!("\"{}\"{rest}", program.display())
}

/// What a start is doing, for the progress line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartStep {
    Installing {
        step: usize,
        total: usize,
        label: String,
    },
    Starting {
        name: String,
    },
}

/// What a finished start reports.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartOutcome {
    /// A reinstall ran, so the project's "needs reinstall" mark can be cleared.
    pub reinstalled: bool,
}

/// The processes of one project, ready to start. Built anew for each start from the saved
/// project, so config and commands always match the settings.
#[derive(Debug)]
pub struct ProjectRunner {
    project: Project,
    paths: Paths,
    folders: ProjectFolders,
    environment: Environment,
    installs: Vec<PlannedInstall>,
    services: Vec<ProjectService>,
    /// Log files the log watcher rotates while the project runs.
    watched: Vec<(PathBuf, WatchKind)>,
    /// The domain suffix without its dot (Settings › Web and domains), for the Node DNS preload.
    domain_suffix: String,
}

/// How a project log is rotated while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchKind {
    CopyTruncate,
    /// Written by the project's Nginx; rotate by rename and `nginx -s reopen`.
    NginxReopen,
}

impl ProjectRunner {
    /// Writes the project's config and prepares its processes. Nothing is started.
    ///
    /// * `paths` - the app folders.
    /// * `settings` - the app settings.
    /// * `project` - the saved project.
    /// * `clock` - the clock for start timeouts.
    ///
    /// Returns the runner, or why the project cannot start (a missing component, a config
    /// that cannot be written, no start command).
    pub fn prepare(
        paths: &Paths,
        settings: &Settings,
        project: &Project,
        clock: Arc<dyn Clock>,
    ) -> Result<ProjectRunner, RunError> {
        for (kind, version) in project.components() {
            if !is_installed(&paths.bin(), kind, &version) {
                return Err(RunError::MissingComponent { kind, version });
            }
        }
        let folders = ProjectFolders::of(paths, &project.name);
        create_folder(&folders.logs)?;
        let limit = u64::from(settings.max_log_size_mb) * 1024 * 1024;
        let mut runner = ProjectRunner {
            project: project.clone(),
            paths: paths.clone(),
            folders,
            environment: Environment::from_system(),
            installs: Vec::new(),
            services: Vec::new(),
            watched: Vec::new(),
            domain_suffix: settings.proxy.domain_suffix.clone(),
        };
        match &project.runtime {
            Runtime::Php(php) => runner.prepare_php(settings, php, &clock)?,
            Runtime::Js(js) => runner.prepare_js(settings, js, &clock)?,
        }
        runner.plan_installs()?;
        // Spec: "On every start a file over the limit is also rotated."
        if let Ok(entries) = std::fs::read_dir(&runner.folders.logs) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_current_log = path.extension().is_some_and(|extension| extension == "log")
                    && !is_rotated_name(&path);
                if is_current_log {
                    let _ = rotate_if_over(&path, limit);
                }
            }
        }
        Ok(runner)
    }

    /// Builds php-cgi, the web server and the project's own processes.
    fn prepare_php(
        &mut self,
        settings: &Settings,
        php: &PhpRuntime,
        clock: &Arc<dyn Clock>,
    ) -> Result<(), RunError> {
        let project = self.project.clone();
        let installed = Installed::scan(&self.paths, &project)?;
        write_php_project(&self.paths, &project, settings, &installed)?;
        let etc = self.folders.etc.clone();
        let logs = self.folders.logs.clone();
        let run = self.folders.run.clone();

        // The environment of php-cgi and of the project's PHP commands.
        self.php_environment(php, &installed)?;

        let php_ini = etc.join("php.ini");
        let cgi_log = logs.join("php-console.log");
        self.watched
            .push((cgi_log.clone(), WatchKind::CopyTruncate));
        self.watched
            .push((logs.join("php-error.log"), WatchKind::CopyTruncate));
        let cgi_spec = |port: Port, children: Option<u16>| {
            let mut cgi_environment = self.environment.clone();
            match children {
                Some(children) => cgi_environment.set("PHP_FCGI_CHILDREN", children.to_string()),
                None => cgi_environment.remove("PHP_FCGI_CHILDREN"),
            }
            cgi_environment.set("PHP_FCGI_MAX_REQUESTS", "0");
            ServiceSpec {
                name: format!("php-cgi {} ({})", installed.php_version, project.name),
                program: installed.php_dir.join("php-cgi.exe"),
                command_line: arguments(&[
                    "-b",
                    &format!("127.0.0.1:{port}"),
                    "-c",
                    &php_ini.to_string_lossy(),
                ]),
                working_dir: project.folder.clone(),
                environment: cgi_environment.to_list(),
                log_file: cgi_log.clone(),
                ports: vec![port],
                ipv6_optional: false,
                ready_port: Some(port),
                start_timeout: SERVER_START_TIMEOUT,
                auto_restart: true,
                slow_start: false,
                graceful_stop: None,
                terminal: None,
            }
        };
        let cgi_name = format!("php-cgi {}", installed.php_version);
        if one_process_per_worker(&installed.php_version) {
            // PHP 5.6 and 7.0 ignore PHP_FCGI_CHILDREN on Windows: one php-cgi per worker,
            // each on its own port of the block, all in one Logs source.
            let mut members = Vec::new();
            for port in worker_ports(php, &installed.php_version) {
                let mut spec = cgi_spec(port, None);
                spec.name = format!(
                    "php-cgi {} ({}) :{port}",
                    installed.php_version, project.name
                );
                members.push((spec, format!("php-cgi :{port}")));
            }
            if let Some(group) = ServiceGroup::of_workers(members, clock) {
                self.services.push(ProjectService {
                    name: cgi_name,
                    service: group,
                    inputs: vec![php_ini.clone()],
                });
            }
        } else {
            let cgi = cgi_spec(php.fastcgi_port, Some(php.workers.max(1)));
            self.push_service(cgi_name, cgi, vec![php_ini.clone()], clock);
        }

        let mut server_environment = Environment::from_system();
        let server = match php.web_server.kind {
            WebServerKind::Apache => {
                let bin = installed.web_server_dir.join("bin");
                server_environment.prepend_path(std::slice::from_ref(&bin));
                ServiceSpec {
                    name: format!("apache {} ({})", installed.web_server_version, project.name),
                    program: bin.join("httpd.exe"),
                    // One process (-X): Apache's own child process has no console, so the
                    // rotatelogs.exe it starts would each open a visible console window.
                    // PenDevo never restarts Apache gracefully, so the child adds nothing.
                    command_line: arguments(&["-X", "-f", &slashed(&etc.join("httpd.conf"))]),
                    working_dir: installed.web_server_dir.clone(),
                    environment: server_environment.to_list(),
                    log_file: logs.join("apache-console.log"),
                    ports: vec![php.backend_port],
                    ipv6_optional: false,
                    ready_port: Some(php.backend_port),
                    start_timeout: SERVER_START_TIMEOUT,
                    // A web server keeps no data, so it restarts after a crash like php-cgi.
                    auto_restart: true,
                    slow_start: false,
                    graceful_stop: None,
                    terminal: None,
                }
            }
            WebServerKind::Nginx => {
                server_environment.prepend_path(std::slice::from_ref(&installed.web_server_dir));
                self.watched
                    .push((logs.join("access.log"), WatchKind::NginxReopen));
                self.watched
                    .push((logs.join("error.log"), WatchKind::NginxReopen));
                ServiceSpec {
                    name: format!("nginx {} ({})", installed.web_server_version, project.name),
                    program: installed.web_server_dir.join("nginx.exe"),
                    command_line: arguments(&nginx_arguments(
                        &run,
                        &etc.join("nginx.conf"),
                        &logs.join("error.log"),
                        &[],
                    )),
                    working_dir: run.clone(),
                    environment: server_environment.to_list(),
                    log_file: logs.join("nginx-console.log"),
                    ports: vec![php.backend_port],
                    ipv6_optional: false,
                    ready_port: Some(php.backend_port),
                    start_timeout: SERVER_START_TIMEOUT,
                    // A web server keeps no data, so it restarts after a crash like php-cgi.
                    auto_restart: true,
                    slow_start: false,
                    graceful_stop: None,
                    terminal: None,
                }
            }
        };
        let server_name = match php.web_server.kind {
            WebServerKind::Apache => format!("apache {}", installed.web_server_version),
            WebServerKind::Nginx => format!("nginx {}", installed.web_server_version),
        };
        let server_inputs = files_in(&etc, &php_ini);
        self.push_service(server_name, server, server_inputs, clock);
        self.prepare_processes(settings, php.backend_port, None, clock)?;
        Ok(())
    }

    /// Builds the processes of a Node or Bun project.
    fn prepare_js(
        &mut self,
        settings: &Settings,
        js: &JsRuntime,
        clock: &Arc<dyn Clock>,
    ) -> Result<(), RunError> {
        if self.project.commands.processes.is_empty() {
            return Err(RunError::NotSetUp {
                project: self.project.name.to_string(),
            });
        }
        let project = self.project.clone();
        self.js_environment(js)?;
        let timeout = Duration::from_secs(u64::from(project.node.start_timeout_secs.max(1)));
        self.prepare_processes(settings, js.app_port, Some((js.app_port, timeout)), clock)?;
        Ok(())
    }

    /// Builds the environment of a PHP project's commands: its PHP first on `PATH`, `PHPRC`,
    /// `PORT`, its Node.js when it has one, and the Environment tab.
    ///
    /// * `php` - the project's runtime.
    /// * `installed` - the PHP and web server folders.
    fn php_environment(&mut self, php: &PhpRuntime, installed: &Installed) -> Result<(), RunError> {
        self.environment
            .prepend_path(std::slice::from_ref(&installed.php_dir));
        // imagick finds the ImageMagick libraries on PATH and its coders through MAGICK_HOME.
        let imagemagick = crate::catalog::pecl::imagick_dir(&installed.php_dir);
        if imagemagick.is_dir() {
            self.environment
                .prepend_path(std::slice::from_ref(&imagemagick));
            self.environment
                .set("MAGICK_HOME", imagemagick.as_os_str().to_owned());
        }
        self.environment
            .set("PHPRC", self.folders.etc.as_os_str().to_owned());
        self.environment.set("PORT", php.backend_port.to_string());
        if let Some(node) = &php.node {
            self.add_node(node)?;
        }
        self.add_local_ca();
        let variables = self.project.environment.clone();
        self.environment.extend(&variables);
        Ok(())
    }

    /// Builds the environment of a Node or Bun project's commands: its runtime first on
    /// `PATH`, `PORT`, `HOST`, `BROWSER`, `FORCE_COLOR` and the Environment tab.
    ///
    /// * `js` - the project's runtime.
    fn js_environment(&mut self, js: &JsRuntime) -> Result<(), RunError> {
        match js.engine {
            JsEngine::Node => self.add_node(&js.version)?,
            JsEngine::Bun => {
                let bun_dir = component_dir(&self.paths.bin(), ComponentKind::Bun, &js.version);
                // A Bun project runs on Bun only: tools started through a `node` shebang
                // (vite, next) find this `node.exe`, which is Bun, before any Node.js on
                // the user's PATH.
                let shim_dir = bun_node_shim(&self.paths.run(), &bun_dir)?;
                self.environment.prepend_path(&[shim_dir, bun_dir]);
            }
        }
        self.environment.set("PORT", js.app_port.to_string());
        self.environment.set("HOST", "127.0.0.1");
        self.environment.set("BROWSER", "none");
        self.environment.set("FORCE_COLOR", "1");
        // Vite (also inside Nuxt) answers only localhost names unless told about others.
        let allowed_hosts = vite_allowed_hosts(&self.project);
        if !allowed_hosts.is_empty() {
            self.environment.set(
                "__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS",
                allowed_hosts.as_str(),
            );
        }
        self.add_local_ca();
        // The project's own variables come last, so they can change any of the above.
        let variables = self.project.environment.clone();
        self.environment.extend(&variables);
        Ok(())
    }

    /// Returns the environment of a terminal opened for a project (Open terminal here and the
    /// activate scripts): the same as its processes get, plus a `composer` command for PHP
    /// projects and the newest installed Git (its `cmd` folder; Git is not pinned per
    /// project). Writes the project's `php.ini` and the Composer shim; starts nothing.
    ///
    /// * `paths` - the app folders.
    /// * `settings` - the app settings.
    /// * `project` - the saved project.
    ///
    /// Returns the environment, or why it cannot be built (a missing component).
    pub fn terminal_environment(
        paths: &Paths,
        settings: &Settings,
        project: &Project,
    ) -> Result<Environment, RunError> {
        for (kind, version) in project.components() {
            if !is_installed(&paths.bin(), kind, &version) {
                return Err(RunError::MissingComponent { kind, version });
            }
        }
        let mut runner = ProjectRunner {
            project: project.clone(),
            paths: paths.clone(),
            folders: ProjectFolders::of(paths, &project.name),
            environment: Environment::from_system(),
            installs: Vec::new(),
            services: Vec::new(),
            watched: Vec::new(),
            domain_suffix: settings.proxy.domain_suffix.clone(),
        };
        match &project.runtime {
            Runtime::Php(php) => {
                let installed = Installed::scan(paths, project)?;
                write_php_project(paths, project, settings, &installed)?;
                runner.php_environment(php, &installed)?;
                if let Some((php_exe, composer_arguments)) = composer_command(paths, project) {
                    let shim_folder = runner.folders.run.join("bin");
                    create_folder(&shim_folder)?;
                    let shim = shim_folder.join("composer.cmd");
                    let mut text = format!("@\"{}\"", php_exe.display());
                    for argument in &composer_arguments {
                        text.push_str(&format!(" \"{}\"", argument.to_string_lossy()));
                    }
                    text.push_str(" %*\r\n");
                    std::fs::write(&shim, text).map_err(|source| RunError::Io {
                        action: "write",
                        path: shim.clone(),
                        source,
                    })?;
                    runner.environment.prepend_path(&[shim_folder]);
                }
            }
            Runtime::Js(js) => runner.js_environment(js)?,
        }
        if let Some(git) = newest(&paths.bin(), ComponentKind::Git) {
            runner.environment.prepend_path(&[git.join("cmd")]);
        }
        Ok(runner.environment)
    }

    /// Sets `NODE_EXTRA_CA_CERTS` to the PenDevo CA while local HTTPS is set up and `ca.pem`
    /// matches the CA key (see [`crate::certs::node_extra_ca`]), so Node and
    /// Bun can fetch from another project over HTTPS.
    fn add_local_ca(&mut self) {
        if let Some(file) = crate::certs::node_extra_ca(&self.paths) {
            self.environment
                .set("NODE_EXTRA_CA_CERTS", file.as_os_str().to_owned());
        }
    }

    /// Puts a Node.js version first on `PATH` with its own global folder, and sets
    /// `NODE_OPTIONS` (the DNS preload in front of the project's own options).
    ///
    /// * `version` - the exact Node.js version.
    fn add_node(&mut self, version: &str) -> Result<(), RunError> {
        let node_dir = component_dir(&self.paths.bin(), ComponentKind::Node, version);
        let global = node_dir.join("global");
        create_folder(&global)?;
        self.environment.prepend_path(&[node_dir, global.clone()]);
        self.environment
            .set("NPM_CONFIG_PREFIX", global.as_os_str());
        let mut node_options = String::new();
        if self.project.node.resolve_localhost {
            let preload = write_dns_preload(&self.paths)?;
            // Node reads NODE_OPTIONS like a shell line: a backslash inside the quotes is
            // an escape, so the path is given with forward slashes.
            node_options = format!("--require \"{}\"", slashed(&preload));
            // The preload answers these suffixes itself: .localhost and the custom one.
            self.environment.set(
                "PENDEVO_DNS_SUFFIXES",
                dns_suffixes(&self.domain_suffix).as_str(),
            );
        }
        let own = self.project.node.node_options.trim();
        if !own.is_empty() {
            if !node_options.is_empty() {
                node_options.push(' ');
            }
            node_options.push_str(own);
        }
        if !node_options.is_empty() {
            self.environment.set("NODE_OPTIONS", node_options);
        }
        Ok(())
    }

    /// Builds one service per long-running command. In the Terminal window mode each runs in
    /// its own console window, without a log file and without automatic restarts.
    ///
    /// * `settings` - the app settings, for the terminal shell.
    /// * `port` - the value of `{port}`.
    /// * `dev_server` - for Node and Bun: the port the first command must open, and how long
    ///   it may take.
    fn prepare_processes(
        &mut self,
        settings: &Settings,
        port: Port,
        dev_server: Option<(Port, Duration)>,
        clock: &Arc<dyn Clock>,
    ) -> Result<(), RunError> {
        let project = self.project.clone();
        let in_window = project.behaviour.run_in == RunIn::TerminalWindow;
        let shell = if in_window {
            create_folder(&self.folders.run)?;
            Some(pick_shell(settings.terminal).0)
        } else {
            None
        };
        let scripts = package_scripts(&project.folder);
        for (index, command) in project.commands.processes.iter().enumerate() {
            let is_dev_server = index == 0 && dev_server.is_some();
            let log_name = if is_dev_server {
                "app".to_owned()
            } else {
                safe_file_name(&command.name)
            };
            let mut line = command.command.replace("{port}", &port.to_string());
            // A ticked package.json script runs its tool by the full path; a Custom process
            // runs as the user typed it (design updates BI.5).
            let mut environment = self.environment.clone();
            if let Some(tool) = script_runner(&line, &scripts) {
                match self.find_tool(tool) {
                    Some(program) => line = with_full_tool(&line, tool, &program),
                    None => environment.set(NO_CURRENT_FOLDER, "1"),
                }
            }
            let (ports, ready_port, start_timeout) = match dev_server {
                Some((app_port, timeout)) if is_dev_server => {
                    (vec![app_port], Some(app_port), timeout)
                }
                _ => (Vec::new(), None, SERVER_START_TIMEOUT),
            };
            // PHP commands read the project's php.ini through PHPRC.
            let mut inputs = Vec::new();
            if matches!(project.runtime, Runtime::Php(_)) {
                inputs.push(self.folders.etc.join("php.ini"));
            }
            let mut spec = ServiceSpec {
                name: format!("{} ({})", command.name, project.name),
                program: cmd_exe(),
                command_line: cmd_arguments(&line),
                working_dir: project.folder.clone(),
                environment: environment.to_list(),
                log_file: self.folders.logs.join(format!("{log_name}.log")),
                ports,
                ipv6_optional: false,
                ready_port,
                start_timeout,
                auto_restart: command.auto_restart || project.behaviour.restart_on_crash,
                slow_start: false,
                graceful_stop: None,
                terminal: None,
            };
            match &shell {
                Some(shell) => {
                    let title = format!("PenDevo · {} · {}", project.name, command.name);
                    let exit_file = self.folders.run.join(format!("{log_name}.exit"));
                    let script_file = self.folders.run.join(format!("{log_name}-window.cmd"));
                    let run = WindowRun {
                        title: &title,
                        line: &line,
                        folder: &project.folder,
                        exit_file: &exit_file,
                        keep_open: project.behaviour.keep_window_open,
                    };
                    spec.command_line =
                        window_arguments(shell, &run, &script_file).map_err(|source| {
                            RunError::Io {
                                action: "write",
                                path: script_file.clone(),
                                source,
                            }
                        })?;
                    spec.program = shell.program.clone();
                    spec.auto_restart = false;
                    inputs.push(script_file);
                    spec.terminal = Some(TerminalRun {
                        exit_file,
                        keep_open: project.behaviour.keep_window_open,
                        title,
                        shell: shell.label().to_owned(),
                    });
                }
                None => {
                    self.watched
                        .push((spec.log_file.clone(), WatchKind::CopyTruncate));
                }
            }
            self.push_service(command.name.clone(), spec, inputs, clock);
        }
        Ok(())
    }

    /// Adds a process to start.
    ///
    /// * `name` - shown in the UI.
    /// * `spec` - how to run it.
    /// * `inputs` - files it reads when it starts.
    /// * `clock` - the clock for start timeouts.
    fn push_service(
        &mut self,
        name: String,
        spec: ServiceSpec,
        inputs: Vec<PathBuf>,
        clock: &Arc<dyn Clock>,
    ) {
        self.services.push(ProjectService {
            name,
            service: ServiceGroup::single(Service::new(spec, Arc::clone(clock))),
            inputs,
        });
    }

    /// Reads the files the processes read when they start. Call it on the running runner
    /// before a new one is prepared, which rewrites them, and pass the result to
    /// [`ProjectRunner::take_over`].
    pub fn read_inputs(&self) -> InputContents {
        let mut contents = InputContents::new();
        for part in &self.services {
            for path in &part.inputs {
                contents.insert(path.clone(), std::fs::read(path).ok());
            }
        }
        contents
    }

    /// Takes over the running processes of `old` that a saved change does not affect, so
    /// only the others restart (spec: "saving restarts only that project's affected
    /// processes"). A process is affected when its command, environment, ports or one of
    /// the files it reads at start changed.
    ///
    /// * `old` - the runner the project runs with now.
    /// * `before` - `old.read_inputs()`, read before this runner was prepared.
    ///
    /// Returns the positions of the processes that must restart (empty when nothing that
    /// runs changed), or `None` when the project must restart as a whole: installs are
    /// due, processes were added, removed or renamed, or one of them is not running.
    pub fn take_over(&mut self, old: &ProjectRunner, before: &InputContents) -> Option<Vec<usize>> {
        if !self.installs.is_empty() || self.services.len() != old.services.len() {
            return None;
        }
        for (new_part, old_part) in self.services.iter().zip(&old.services) {
            if new_part.name != old_part.name {
                return None;
            }
            if old_part.service.status().state.kind() != StateKind::Running {
                return None;
            }
        }
        let mut positions = Vec::new();
        for (position, old_part) in old.services.iter().enumerate() {
            let new_part = &self.services[position];
            let spec_changed = !new_part.service.runs_the_same_as(&old_part.service);
            let mut input_changed = false;
            for path in &new_part.inputs {
                let now = std::fs::read(path).ok();
                let was = before.get(path).cloned().flatten();
                if now != was {
                    input_changed = true;
                }
            }
            if spec_changed || input_changed {
                positions.push(position);
            } else {
                self.services[position].service = Arc::clone(&old_part.service);
            }
        }
        Some(positions)
    }

    /// Stops the old processes at `positions` and starts this runner's processes in their
    /// place. The web server stops before php-cgi and starts after it.
    ///
    /// * `old` - the old processes at `positions`, in the same order.
    /// * `positions` - from [`ProjectRunner::take_over`], in ascending order.
    ///
    /// Returns the first process that did not start, as an error.
    pub fn restart_parts(
        &self,
        old: &[Arc<ServiceGroup>],
        positions: &[usize],
    ) -> Result<(), RunError> {
        for service in old.iter().rev() {
            let _ = service.stop();
        }
        for position in positions {
            let Some(part) = self.services.get(*position) else {
                continue;
            };
            let status = part.service.start().map_err(RunError::Illegal)?;
            if status.state.kind() != StateKind::Running {
                return Err(service_failed(
                    &part.name,
                    &status,
                    &part.service.spec().log_file,
                ));
            }
        }
        Ok(())
    }

    /// Decides which installs the next start runs (spec: "install step when needed").
    fn plan_installs(&mut self) -> Result<(), RunError> {
        let project = &self.project;
        let folder = &project.folder;
        let mut installs = Vec::new();
        for step in &project.commands.install {
            match step {
                InstallStep::Composer => {
                    if !matches!(project.runtime, Runtime::Php(_)) {
                        continue;
                    }
                    if !folder.join("composer.json").is_file()
                        || !is_stale(
                            &composer_installed_json(folder),
                            &[folder.join("composer.lock")],
                        )
                    {
                        continue;
                    }
                    installs.push(PlannedInstall {
                        label: "composer install".to_owned(),
                        line: self.composer_line("install --no-interaction")?,
                        remove_node_modules: false,
                        writes_npm_marker: false,
                        refreshes_installed_json: true,
                        tool_not_found: false,
                    });
                }
                InstallStep::Node | InstallStep::Bun => {
                    // A package.json without dependencies leaves npm and Bun nothing to
                    // write, so the install would run again at every start.
                    if !folder.join("package.json").is_file() || !has_node_dependencies(folder) {
                        continue;
                    }
                    let reinstall = project.needs_reinstall;
                    let (marker, lockfile) = node_install_marker(folder);
                    if !reinstall && !is_stale(&marker, &[lockfile]) {
                        continue;
                    }
                    let is_bun = *step == InstallStep::Bun
                        || matches!(&project.runtime, Runtime::Js(js) if js.engine == JsEngine::Bun);
                    let label = install_command(folder, is_bun, reinstall);
                    // The tool by its full path, so a npm.cmd in the project folder never
                    // runs in its place (design updates BI.5).
                    let tool = label.split(' ').next().unwrap_or_default();
                    let program = self.find_tool(tool);
                    let line = match &program {
                        Some(program) => with_full_tool(&label, tool, program),
                        None => label.clone(),
                    };
                    installs.push(PlannedInstall {
                        writes_npm_marker: label.starts_with("npm "),
                        refreshes_installed_json: false,
                        label,
                        line,
                        remove_node_modules: reinstall,
                        tool_not_found: program.is_none(),
                    });
                }
            }
        }
        self.installs = installs;
        Ok(())
    }

    /// Returns a `cmd.exe` line that runs the project's `php.exe` with its `php.ini`.
    ///
    /// * `arguments` - PHP's arguments, such as `artisan migrate`.
    pub fn php_line(&self, arguments: &str) -> Result<String, RunError> {
        let Runtime::Php(php) = &self.project.runtime else {
            return Err(RunError::MissingComponent {
                kind: ComponentKind::Php,
                version: "any".to_owned(),
            });
        };
        let php_exe =
            component_dir(&self.paths.bin(), ComponentKind::Php, &php.php).join("php.exe");
        Ok(format!(
            "\"{}\" -c \"{}\" {arguments}",
            php_exe.display(),
            self.folders.etc.join("php.ini").display()
        ))
    }

    /// Finds a tool as the project's commands find it on their PATH, where PenDevo's folders
    /// come first, but never in the project folder (security review L6).
    ///
    /// * `tool` - the bare name, such as `npm`.
    ///
    /// Returns the program, such as `<data>\bin\node\...\npm.cmd`, or `None` when no folder on
    /// PATH has it.
    pub fn find_tool(&self, tool: &str) -> Option<PathBuf> {
        let path = self.environment.get("PATH")?.to_string_lossy().into_owned();
        let folders: Vec<String> = crate::path_variable::split(&path)
            .into_iter()
            .filter(|folder| Path::new(folder).is_absolute())
            .collect();
        let pathext = self
            .environment
            .get("PATHEXT")
            .map(|value| value.to_string_lossy().into_owned());
        let extensions = crate::path_variable::extensions(pathext.as_deref());
        crate::path_variable::find_command(&[], &folders, tool, &extensions, Path::is_file)
            .map(|found| found.file)
    }

    /// Returns a `cmd.exe` line that runs Composer on the project's PHP and `php.ini`.
    ///
    /// * `arguments` - Composer's arguments, such as `install --no-interaction`.
    pub fn composer_line(&self, arguments: &str) -> Result<String, RunError> {
        let composer = newest(&self.paths.bin(), ComponentKind::Composer).ok_or(
            RunError::MissingComponent {
                kind: ComponentKind::Composer,
                version: "any".to_owned(),
            },
        )?;
        self.php_line(&format!(
            "\"{}\" {arguments}",
            composer.join("composer.phar").display()
        ))
    }

    /// Runs one command to its end in the project folder with the project's environment, its
    /// output appended to a log in the project's log folder. Used to create a project from a
    /// template (`composer create-project`, `create-next-app`, ...).
    ///
    /// * `label` - the heading written to the log.
    /// * `line` - the command line, run through `cmd.exe`.
    /// * `log_name` - the log file name, such as `create.log`.
    /// * `timeout` - how long it may run.
    /// * `cancel` - set to `true` to stop it.
    ///
    /// Returns nothing when the command exited with 0.
    pub fn run_once(
        &self,
        label: &str,
        line: &str,
        log_name: &str,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<(), RunError> {
        let log = self.folders.logs.join(log_name);
        write_heading(&log, label);
        let command = OneShot {
            program: cmd_exe(),
            command_line: cmd_arguments(line),
            working_dir: self.project.folder.clone(),
            environment: self.environment.to_list(),
            log_file: log.clone(),
            timeout,
        };
        let code = oneshot::run(&command, Some(cancel))?;
        if code != 0 {
            return Err(RunError::InstallFailed {
                step: label.to_owned(),
                code,
                log,
            });
        }
        Ok(())
    }

    /// Returns the installs the next start runs.
    pub fn planned_installs(&self) -> &[PlannedInstall] {
        &self.installs
    }

    /// Returns the project's processes in start order.
    pub fn services(&self) -> &[ProjectService] {
        &self.services
    }

    /// Returns the log files to rotate while the project runs.
    pub fn watched_logs(&self) -> &[(PathBuf, WatchKind)] {
        &self.watched
    }

    /// Returns how a watched log is rotated, with the reopen call for Nginx files.
    ///
    /// * `kind` - from [`ProjectRunner::watched_logs`].
    pub fn rotation_for(&self, kind: &WatchKind) -> Rotation {
        match kind {
            WatchKind::CopyTruncate => Rotation::CopyTruncate,
            WatchKind::NginxReopen => {
                let Runtime::Php(php) = &self.project.runtime else {
                    return Rotation::CopyTruncate;
                };
                let nginx = component_dir(
                    &self.paths.bin(),
                    ComponentKind::Nginx,
                    &php.web_server.version,
                );
                let config = self.folders.etc.join("nginx.conf");
                let error_log = self.folders.logs.join("error.log");
                let run = self.folders.run.clone();
                let log_file = self.folders.logs.join("nginx-console.log");
                Rotation::RenameThenReopen(Arc::new(move || {
                    let command = OneShot {
                        program: nginx.join("nginx.exe"),
                        command_line: arguments(&nginx_arguments(
                            &run,
                            &config,
                            &error_log,
                            &["-s", "reopen"],
                        )),
                        working_dir: run.clone(),
                        environment: Environment::from_system().to_list(),
                        log_file: log_file.clone(),
                        timeout: Duration::from_secs(30),
                    };
                    let _ = oneshot::run(&command, None);
                }))
            }
        }
    }

    /// Runs the installs, then starts every process in order and waits until each is
    /// Running. When one fails, the ones already started are stopped again.
    ///
    /// * `progress` - told about each step.
    /// * `cancel` - set to `true` to stop a running install.
    ///
    /// Returns what happened, or the step that failed.
    pub fn start(
        &self,
        progress: &mut dyn FnMut(StartStep),
        cancel: &AtomicBool,
    ) -> Result<StartOutcome, RunError> {
        let mut outcome = StartOutcome::default();
        let install_log = self.folders.logs.join("install.log");
        let total = self.installs.len() + usize::from(!self.services.is_empty());
        for (index, install) in self.installs.iter().enumerate() {
            progress(StartStep::Installing {
                step: index + 1,
                total,
                label: install.label.clone(),
            });
            if install.remove_node_modules {
                let node_modules = self.project.folder.join("node_modules");
                if node_modules.exists()
                    && let Err(source) = std::fs::remove_dir_all(&node_modules)
                {
                    return Err(RunError::Io {
                        action: "remove",
                        path: node_modules,
                        source,
                    });
                }
                outcome.reinstalled = true;
            }
            write_heading(&install_log, &install.label);
            let mut environment = self.environment.clone();
            if install.tool_not_found {
                environment.set(NO_CURRENT_FOLDER, "1");
            }
            let command = OneShot {
                program: cmd_exe(),
                command_line: cmd_arguments(&install.line),
                working_dir: self.project.folder.clone(),
                environment: environment.to_list(),
                log_file: install_log.clone(),
                timeout: INSTALL_TIMEOUT,
            };
            let code = oneshot::run(&command, Some(cancel))?;
            if code != 0 {
                return Err(RunError::InstallFailed {
                    step: install.label.clone(),
                    code,
                    log: install_log,
                });
            }
            if install.writes_npm_marker {
                write_npm_marker(&self.project.folder);
            }
            if install.refreshes_installed_json {
                refresh_installed_json(&self.project.folder);
            }
        }
        let mut started: Vec<&ProjectService> = Vec::new();
        for part in &self.services {
            progress(StartStep::Starting {
                name: part.name.clone(),
            });
            let status = match part.service.start() {
                Ok(status) => status,
                Err(illegal) => {
                    stop_all(&started);
                    return Err(RunError::Illegal(illegal));
                }
            };
            if status.state.kind() != StateKind::Running {
                stop_all(&started);
                return Err(service_failed(
                    &part.name,
                    &status,
                    &part.service.spec().log_file,
                ));
            }
            started.push(part);
        }
        Ok(outcome)
    }

    /// Stops every process and waits until all have exited and their ports are free. A PHP
    /// project stops its web server, then php-cgi, then its own processes, so no request
    /// hits a half-stopped stack (spec: "Stop in reverse start order").
    pub fn stop(&self) {
        let mut order: Vec<&ProjectService> = Vec::new();
        if matches!(self.project.runtime, Runtime::Php(_)) && self.services.len() >= 2 {
            order.push(&self.services[1]);
            order.push(&self.services[0]);
            for part in self.services[2..].iter().rev() {
                order.push(part);
            }
        } else {
            for part in self.services.iter().rev() {
                order.push(part);
            }
        }
        for part in order {
            let _ = part.service.stop();
        }
    }

    /// Returns the state of each process, in start order.
    pub fn statuses(&self) -> Vec<(String, ServiceStatus)> {
        let mut list = Vec::new();
        for part in &self.services {
            list.push((part.name.clone(), part.service.status()));
        }
        list
    }

    /// Finds the "Local: http://..." URL the dev server printed (Node and Bun projects).
    pub fn local_url(&self) -> Option<String> {
        let first = self.services.first()?;
        let log = &first.service.spec().log_file;
        let bytes = read_end(log, 64 * 1024);
        let mut cleaner = LineCleaner::new();
        let mut found = None;
        for line in cleaner.feed(&bytes) {
            if let Some(url) = local_url(&line.text()) {
                found = Some(url);
            }
        }
        found
    }
}

/// Stops services in reverse order.
fn stop_all(services: &[&ProjectService]) {
    for part in services.iter().rev() {
        let _ = part.service.stop();
    }
}

/// Builds the error for a service that did not reach Running.
fn service_failed(name: &str, status: &ServiceStatus, log_file: &Path) -> RunError {
    let mut reason = status.state.kind().to_string();
    let mut log_tail = Vec::new();
    if let ServiceState::Crashed {
        reason: crash,
        exit_code,
        log_tail: tail,
        ..
    } = &status.state
    {
        reason = crash.to_string();
        if let Some(code) = exit_code {
            reason.push_str(&format!(" (exit code {code})"));
        }
        log_tail = tail.clone();
    }
    RunError::ServiceFailed {
        service: name.to_owned(),
        reason,
        log: log_file.to_path_buf(),
        log_tail,
    }
}

/// Returns the clean-install or install command for the lockfile in a folder (spec:
/// "the lockfile's clean install").
///
/// * `folder` - the project folder.
/// * `is_bun` - the project runs on Bun.
/// * `clean` - a reinstall: use the lockfile as it is.
pub fn install_command(folder: &Path, is_bun: bool, clean: bool) -> String {
    let has = |name: &str| folder.join(name).is_file();
    if is_bun {
        return if clean {
            "bun install --frozen-lockfile"
        } else {
            "bun install"
        }
        .to_owned();
    }
    let command = if has("pnpm-lock.yaml") {
        if clean {
            "pnpm install --frozen-lockfile"
        } else {
            "pnpm install"
        }
    } else if has("yarn.lock") {
        if clean {
            "yarn install --immutable"
        } else {
            "yarn install"
        }
    } else if clean && has("package-lock.json") {
        "npm ci"
    } else {
        "npm install"
    };
    command.to_owned()
}

/// The arguments that point Nginx at its prefix folder, config and error log. The error log
/// is also given with `-e`, so Nginx never needs a `logs` folder inside its prefix.
///
/// * `prefix` - `run\projects\<project>` (or `run\proxy`): PID file and temporary files.
/// * `config` - the `nginx.conf` to use.
/// * `error_log` - the error log named in that config.
/// * `extra` - more arguments, such as `-s reload`.
pub fn nginx_arguments(
    prefix: &Path,
    config: &Path,
    error_log: &Path,
    extra: &[&str],
) -> Vec<String> {
    let mut list = vec![
        "-p".to_owned(),
        format!("{}/", slashed(prefix)),
        "-c".to_owned(),
        slashed(config),
        "-e".to_owned(),
        slashed(error_log),
    ];
    for argument in extra {
        list.push((*argument).to_owned());
    }
    list
}

/// Writes a running PHP project's `nginx.conf` again and tells its Nginx to reload it
/// (`nginx -s reload`): Nginx starts new workers on the new config and lets the old ones
/// finish their requests. php-cgi keeps running. Used when the project's URL rewriting
/// changes while it runs (roadmap 37.7).
///
/// * `folders` - the project's folders.
/// * `nginx_dir` - the folder of the project's Nginx build.
/// * `text` - the new `nginx.conf`.
///
/// Returns why the file could not be written or Nginx did not reload.
pub fn reload_project_nginx(
    folders: &ProjectFolders,
    nginx_dir: &Path,
    text: &str,
) -> Result<(), String> {
    std::fs::create_dir_all(&folders.etc)
        .map_err(|error| format!("Cannot make {}: {error}", folders.etc.display()))?;
    let config = folders.etc.join("nginx.conf");
    std::fs::write(&config, text)
        .map_err(|error| format!("Cannot write {}: {error}", config.display()))?;
    let log_file = folders.logs.join("nginx-console.log");
    let command = OneShot {
        program: nginx_dir.join("nginx.exe"),
        command_line: arguments(&nginx_arguments(
            &folders.run,
            &config,
            &folders.logs.join("error.log"),
            &["-s", "reload"],
        )),
        working_dir: folders.run.clone(),
        environment: Environment::from_system().to_list(),
        log_file,
        timeout: Duration::from_secs(30),
    };
    match oneshot::run(&command, None) {
        Ok(0) => Ok(()),
        Ok(code) => Err(format!(
            "nginx -s reload ended with code {code}; see nginx-console.log."
        )),
        Err(error) => Err(error.to_string()),
    }
}

/// Turns strings into C-runtime quoted arguments.
pub fn arguments<S: AsRef<str>>(list: &[S]) -> CommandLine {
    let mut arguments = Vec::new();
    for argument in list {
        arguments.push(std::ffi::OsString::from(argument.as_ref()));
    }
    CommandLine::Arguments(arguments)
}

/// Returns the file a package manager writes into `node_modules` after an install, and the
/// lockfile it is compared with (spec: "`npm install` when `node_modules/` is missing or
/// `package-lock.json` is newer than `node_modules/.package-lock.json`"). npm 6 writes no
/// `.package-lock.json`, so PenDevo's own marker from [`write_npm_marker`] stands in for it.
///
/// * `folder` - the project folder.
fn node_install_marker(folder: &Path) -> (PathBuf, PathBuf) {
    let node_modules = folder.join("node_modules");
    let pairs = [
        ("pnpm-lock.yaml", ".modules.yaml"),
        ("yarn.lock", ".yarn-state.yml"),
        ("bun.lock", ".bun-tag"),
        ("bun.lockb", ".bun-tag"),
    ];
    for (lockfile, marker) in pairs {
        if folder.join(lockfile).is_file() {
            let marker_path = node_modules.join(marker);
            // Not every version writes a marker; the folder itself then stands in for it.
            if marker_path.exists() {
                return (marker_path, folder.join(lockfile));
            }
            return (node_modules, folder.join(lockfile));
        }
    }
    // npm 7 and newer write .package-lock.json; npm 6 writes nothing, so PenDevo's own
    // marker stands in for it. Without either, the install runs.
    let npm_marker = node_modules.join(".package-lock.json");
    let own_marker = node_modules.join(NPM_MARKER);
    if !npm_marker.exists() && own_marker.exists() {
        return (own_marker, folder.join("package-lock.json"));
    }
    (npm_marker, folder.join("package-lock.json"))
}

/// Returns whether a project's `package.json` names anything to install: dependencies of any
/// kind or workspaces. A file that cannot be read or parsed counts as having some, so the
/// package manager reports the problem.
///
/// * `folder` - the project folder.
fn has_node_dependencies(folder: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(folder.join("package.json")) else {
        return true;
    };
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    let fields = [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
        "bundleDependencies",
        "bundledDependencies",
        "workspaces",
    ];
    fields.iter().any(|field| match parsed.get(field) {
        Some(serde_json::Value::Object(map)) => !map.is_empty(),
        Some(serde_json::Value::Array(list)) => !list.is_empty(),
        Some(serde_json::Value::Null) | None => false,
        Some(_) => true,
    })
}

/// The file PenDevo writes in `node_modules` after a successful npm install.
const NPM_MARKER: &str = ".pendevo-npm-install";

/// Writes PenDevo's npm install marker, when the install left a `node_modules` folder. A
/// marker that cannot be written only means the next start installs again.
///
/// * `folder` - the project folder.
pub(crate) fn write_npm_marker(folder: &Path) {
    let node_modules = folder.join("node_modules");
    if node_modules.is_dir() {
        let _ = std::fs::write(
            node_modules.join(NPM_MARKER),
            "Written by PenDevo after npm install.\n",
        );
    }
}

/// Returns the Composer vendor folder: `config.vendor-dir` of `composer.json` (Joomla uses
/// `libraries/vendor`), else `vendor`.
///
/// * `folder` - the project folder.
pub fn composer_vendor_dir(folder: &Path) -> PathBuf {
    let text = std::fs::read_to_string(folder.join("composer.json")).unwrap_or_default();
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    match parsed
        .pointer("/config/vendor-dir")
        .and_then(serde_json::Value::as_str)
    {
        Some(vendor) if !vendor.trim().is_empty() => folder.join(vendor.trim()),
        _ => folder.join("vendor"),
    }
}

fn composer_installed_json(folder: &Path) -> PathBuf {
    composer_vendor_dir(folder)
        .join("composer")
        .join("installed.json")
}

fn refresh_installed_json(folder: &Path) {
    let opened = std::fs::OpenOptions::new()
        .write(true)
        .open(composer_installed_json(folder));
    if let Ok(file) = opened {
        // A date that cannot be set only means the next start installs again.
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}

/// Returns whether an install is needed: its marker is missing, or one of the sources was
/// changed after it.
///
/// * `marker` - what the last install wrote or refreshed.
/// * `sources` - files the install reads; missing ones are ignored.
fn is_stale(marker: &Path, sources: &[PathBuf]) -> bool {
    let Ok(marker_time) = std::fs::metadata(marker).and_then(|metadata| metadata.modified()) else {
        return true;
    };
    for source in sources {
        if let Ok(source_time) = std::fs::metadata(source).and_then(|metadata| metadata.modified())
            && source_time > marker_time
        {
            return true;
        }
    }
    false
}

/// Lists the files of a folder, without one of them.
///
/// * `folder` - the folder, for example the project's `etc`.
/// * `except` - a file to leave out.
fn files_in(folder: &Path, except: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path != except {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Returns how a PHP project's terminal runs Composer: the project's `php.exe` with its
/// `php.ini` and the newest installed `composer.phar` (its `composer` command and
/// `pendevo composer`).
///
/// * `paths` - the app folders.
/// * `project` - the project.
///
/// Returns the program and the arguments that come before Composer's own, or `None` for a
/// project without PHP or when no Composer is installed.
pub fn composer_command(paths: &Paths, project: &Project) -> Option<(PathBuf, Vec<OsString>)> {
    let Runtime::Php(php) = &project.runtime else {
        return None;
    };
    let composer = newest(&paths.bin(), ComponentKind::Composer)?;
    let php_exe = component_dir(&paths.bin(), ComponentKind::Php, &php.php).join("php.exe");
    let php_ini = ProjectFolders::of(paths, &project.name).etc.join("php.ini");
    let arguments = vec![
        OsString::from("-c"),
        php_ini.into_os_string(),
        composer.join("composer.phar").into_os_string(),
    ];
    Some((php_exe, arguments))
}

/// Returns the folder of the newest usable build of a component.
fn newest(bin: &Path, kind: ComponentKind) -> Option<PathBuf> {
    crate::builds::newest_build(bin, kind).map(|build| build.folder)
}

/// Keeps letters, digits, `-` and `_` of a process name for its log file name.
pub fn safe_file_name(name: &str) -> String {
    let mut cleaned = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
            cleaned.push(character.to_ascii_lowercase());
        } else {
            cleaned.push('-');
        }
    }
    if cleaned.is_empty() {
        cleaned.push_str("process");
    }
    cleaned
}

/// Returns whether a file name is an old rotated log (`app.1.log`).
fn is_rotated_name(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    match stem.rsplit_once('.') {
        Some((_, number)) => {
            !number.is_empty() && number.chars().all(|character| character.is_ascii_digit())
        }
        None => false,
    }
}

/// Reads at most the last `count` bytes of a file.
fn read_end(path: &Path, count: u64) -> Vec<u8> {
    use std::io::{Read, Seek, SeekFrom};
    let mut bytes = Vec::new();
    if let Ok(mut file) = std::fs::File::open(path) {
        let length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
        if file
            .seek(SeekFrom::Start(length.saturating_sub(count)))
            .is_ok()
        {
            let _ = file.read_to_end(&mut bytes);
        }
    }
    bytes
}

/// Makes a `node.exe` that is the project's Bun, so commands that call `node` run on Bun
/// (Bun acts as Node.js when started under that name). The file is a hard link to
/// `bun.exe`, or a copy when a link cannot be made, in `<run>\bun-node\<bun folder>`.
///
/// * `run` - PenDevo's run folder.
/// * `bun_dir` - the folder of the Bun build that holds `bun.exe`.
///
/// Returns the folder that holds `node.exe`, to put first on `PATH`.
fn bun_node_shim(run: &Path, bun_dir: &Path) -> Result<PathBuf, RunError> {
    let bun = bun_dir.join("bun.exe");
    let build_name = bun_dir.file_name().unwrap_or_default();
    let folder = run.join("bun-node").join(build_name);
    let shim = folder.join("node.exe");
    let io_error = |action: &'static str, path: &Path, source: std::io::Error| RunError::Io {
        action,
        path: path.to_path_buf(),
        source,
    };
    let bun_size = std::fs::metadata(&bun)
        .map_err(|source| io_error("read", &bun, source))?
        .len();
    let shim_size = std::fs::metadata(&shim).map(|metadata| metadata.len()).ok();
    if shim_size == Some(bun_size) {
        return Ok(folder);
    }
    create_folder(&folder)?;
    if shim_size.is_some() {
        std::fs::remove_file(&shim).map_err(|source| io_error("replace", &shim, source))?;
    }
    if std::fs::hard_link(&bun, &shim).is_err() {
        std::fs::copy(&bun, &shim).map_err(|source| io_error("copy", &shim, source))?;
    }
    Ok(folder)
}

/// Creates a folder and its parents.
///
/// * `folder` - the folder.
///
/// Returns the error when it cannot be created.
fn create_folder(folder: &Path) -> Result<(), RunError> {
    std::fs::create_dir_all(folder).map_err(|source| RunError::Io {
        action: "create",
        path: folder.to_path_buf(),
        source,
    })
}

/// The value of `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS`: the project's domain and aliases that
/// do not end in `.localhost` (Vite allows those by itself), separated by commas.
///
/// * `project` - the project.
///
/// Returns an empty string when every name ends in `.localhost`.
pub fn vite_allowed_hosts(project: &Project) -> String {
    let mut hosts: Vec<&str> = Vec::new();
    for name in std::iter::once(&project.domain).chain(project.aliases.iter()) {
        if crate::domains::localhost_twin(name).is_some() && !hosts.contains(&name.as_str()) {
            hosts.push(name.as_str());
        }
    }
    hosts.join(",")
}

/// The value of `PENDEVO_DNS_SUFFIXES` for the Node DNS preload: `localhost`, then the custom
/// suffix when there is one, separated by commas.
///
/// * `suffix` - the domain suffix without its dot.
pub fn dns_suffixes(suffix: &str) -> String {
    if suffix == crate::domains::DEFAULT_SUFFIX {
        crate::domains::DEFAULT_SUFFIX.to_owned()
    } else {
        format!("{},{suffix}", crate::domains::DEFAULT_SUFFIX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vite_is_told_only_the_names_that_do_not_end_in_localhost() {
        let mut project = crate::project::tests::php_project("shop", 1, 2);
        project.domain = "shop.localhost".to_owned();
        assert_eq!(vite_allowed_hosts(&project), "");
        project.domain = "shop.test".to_owned();
        project.aliases = vec![
            "www.shop.test".to_owned(),
            "old.localhost".to_owned(),
            "shop.test".to_owned(),
        ];
        assert_eq!(vite_allowed_hosts(&project), "shop.test,www.shop.test");
    }

    #[test]
    fn a_bun_project_gets_a_node_that_is_its_bun() {
        let root = std::env::temp_dir().join(format!("pendevo-bun-node-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bun_dir = root.join("bin").join("bun").join("bun-windows-x64-1.4.5");
        std::fs::create_dir_all(&bun_dir).unwrap();
        std::fs::write(bun_dir.join("bun.exe"), b"bun 1.4.5").unwrap();
        let run = root.join("run");

        let folder = bun_node_shim(&run, &bun_dir).unwrap();
        assert_eq!(folder, run.join("bun-node").join("bun-windows-x64-1.4.5"));
        assert_eq!(
            std::fs::read(folder.join("node.exe")).unwrap(),
            b"bun 1.4.5"
        );

        // A changed bun.exe replaces the old node.exe; an unchanged one keeps it.
        std::fs::remove_file(bun_dir.join("bun.exe")).unwrap();
        std::fs::write(bun_dir.join("bun.exe"), b"bun 1.4.5 fixed").unwrap();
        bun_node_shim(&run, &bun_dir).unwrap();
        assert_eq!(
            std::fs::read(folder.join("node.exe")).unwrap(),
            b"bun 1.4.5 fixed"
        );
        bun_node_shim(&run, &bun_dir).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ticked_scripts_are_told_from_custom_processes() {
        let scripts = vec!["dev".to_owned(), "build".to_owned()];
        assert_eq!(script_runner("npm run dev", &scripts), Some("npm"));
        assert_eq!(
            script_runner("npm run dev -- --port 3000", &scripts),
            Some("npm")
        );
        assert_eq!(script_runner("bun run build", &scripts), Some("bun"));
        assert_eq!(script_runner("pnpm run dev", &scripts), Some("pnpm"));
        // Custom processes: not a script of package.json, another program, or a bare name.
        assert_eq!(script_runner("npm run worker", &scripts), None);
        assert_eq!(script_runner("npm install", &scripts), None);
        assert_eq!(script_runner("start-worker.bat", &scripts), None);
        assert_eq!(script_runner("node server.js", &scripts), None);
        assert_eq!(
            with_full_tool("npm run dev -- -p 3000", "npm", Path::new(r"D:\n\npm.cmd")),
            r#""D:\n\npm.cmd" run dev -- -p 3000"#
        );
        assert_eq!(
            with_full_tool("bun install", "bun", Path::new(r"D:\b\bun.exe")),
            r#""D:\b\bun.exe" install"#
        );
    }

    /// A Node project whose folder holds its own `npm.cmd`: the install step and the ticked
    /// script run PenDevo's npm by its full path, a Custom process runs as typed.
    #[test]
    fn install_steps_and_ticked_scripts_run_tools_by_full_path() {
        use crate::project::{ProcessCommand, tests::php_project};

        let root = std::env::temp_dir().join(format!("pendevo-full-tool-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root.join("app"));
        let node = crate::builds::resolve::fake_build(
            &paths.bin(),
            ComponentKind::Node,
            "node-v24.22.3-win-x64",
            "24.22.3",
        );
        std::fs::write(node.folder.join("npm.cmd"), "@rem PenDevo's npm").unwrap();
        let folder = root.join("site");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("package.json"),
            r#"{"scripts":{"dev":"vite"},"dependencies":{"vite":"^7"}}"#,
        )
        .unwrap();
        std::fs::write(folder.join("npm.cmd"), "@rem planted").unwrap();
        let mut project = php_project("site", 1, 2);
        project.folder = folder;
        project.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        project.commands.install = vec![InstallStep::Node];
        let process = |name: &str, command: &str| ProcessCommand {
            name: name.to_owned(),
            command: command.to_owned(),
            auto_restart: false,
        };
        project.commands.processes = vec![
            process("app", "npm run dev -- --port {port}"),
            process("worker", "start-worker.bat"),
            process("other", "npm run worker"),
        ];
        let clock: Arc<dyn Clock> = Arc::new(crate::power::SleepAwareClock::new());
        let runner = ProjectRunner::prepare(&paths, &Settings::default(), &project, clock).unwrap();

        let npm = node.folder.join("npm.cmd");
        let installs = runner.planned_installs();
        assert_eq!(installs.len(), 1);
        assert_eq!(installs[0].label, "npm install");
        assert_eq!(installs[0].line, format!("\"{}\" install", npm.display()));
        assert!(installs[0].writes_npm_marker);
        assert!(!installs[0].tool_not_found);

        let line_of = |index: usize| -> String {
            match &runner.services()[index].service.spec().command_line {
                CommandLine::Raw(raw) => raw.to_string_lossy().into_owned(),
                CommandLine::Arguments(arguments) => arguments
                    .iter()
                    .map(|argument| argument.to_string_lossy().into_owned())
                    .collect::<Vec<String>>()
                    .join(" "),
            }
        };
        assert!(
            line_of(0).contains(&format!("\"{}\" run dev -- --port 3000", npm.display())),
            "{}",
            line_of(0)
        );
        // Custom processes are unchanged: cmd still finds start-worker.bat in the folder.
        assert!(
            line_of(1).contains("\"start-worker.bat\""),
            "{}",
            line_of(1)
        );
        assert!(line_of(2).contains("\"npm run worker\""), "{}", line_of(2));
        // npm was found, so no process got an environment of its own.
        let environment =
            |index: usize| runner.services()[index].service.spec().environment.clone();
        assert_eq!(environment(0), environment(1));
        assert_eq!(environment(1), environment(2));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_install_command_follows_the_lockfile() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-install-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(install_command(&folder, false, false), "npm install");
        assert_eq!(install_command(&folder, false, true), "npm install");
        std::fs::write(folder.join("package-lock.json"), "{}").unwrap();
        assert_eq!(install_command(&folder, false, true), "npm ci");
        std::fs::write(folder.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(
            install_command(&folder, false, true),
            "pnpm install --frozen-lockfile"
        );
        assert_eq!(
            install_command(&folder, true, true),
            "bun install --frozen-lockfile"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_install_is_needed_when_missing_or_older_than_the_lockfile() {
        let folder = std::env::temp_dir().join(format!("pendevo-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("node_modules")).unwrap();
        let (marker, lockfile) = node_install_marker(&folder);
        assert!(is_stale(&marker, std::slice::from_ref(&lockfile)));
        std::fs::write(&lockfile, "{}").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&marker, "{}").unwrap();
        assert!(!is_stale(&marker, std::slice::from_ref(&lockfile)));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&lockfile, "{ }").unwrap();
        assert!(is_stale(&marker, &[lockfile]));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_package_json_without_dependencies_needs_no_install() {
        let folder = std::env::temp_dir().join(format!("pendevo-no-deps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let package = folder.join("package.json");
        for (text, expected) in [
            (
                r#"{"name": "app", "scripts": {"dev": "node server.js"}}"#,
                false,
            ),
            (r#"{"dependencies": {}, "devDependencies": {}}"#, false),
            (r#"{"dependencies": {"express": "^4.0.0"}}"#, true),
            (r#"{"devDependencies": {"vite": "^7.0.0"}}"#, true),
            (r#"{"workspaces": ["packages/*"]}"#, true),
            ("not json", true),
        ] {
            std::fs::write(&package, text).unwrap();
            assert_eq!(has_node_dependencies(&folder), expected, "{text}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(has_node_dependencies(&folder));
    }

    #[test]
    fn an_npm_6_install_is_remembered_by_pendevo_marker() {
        let folder = std::env::temp_dir().join(format!("pendevo-npm6-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("node_modules")).unwrap();
        std::fs::write(folder.join("package-lock.json"), "{}").unwrap();
        let (marker, lockfile) = node_install_marker(&folder);
        assert!(is_stale(&marker, std::slice::from_ref(&lockfile)));
        // npm 6 left no .package-lock.json; PenDevo's marker counts instead.
        std::thread::sleep(Duration::from_millis(20));
        write_npm_marker(&folder);
        let (marker, lockfile) = node_install_marker(&folder);
        assert_eq!(marker, folder.join("node_modules").join(NPM_MARKER));
        assert!(!is_stale(&marker, std::slice::from_ref(&lockfile)));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&lockfile, "{ }").unwrap();
        assert!(is_stale(&marker, std::slice::from_ref(&lockfile)));
        // npm 7's own file wins when both are there.
        std::fs::write(folder.join("node_modules").join(".package-lock.json"), "{}").unwrap();
        let (marker, _) = node_install_marker(&folder);
        assert_eq!(
            marker,
            folder.join("node_modules").join(".package-lock.json")
        );
        // No node_modules: nothing is written.
        std::fs::remove_dir_all(folder.join("node_modules")).unwrap();
        write_npm_marker(&folder);
        assert!(!folder.join("node_modules").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    struct ComposerProject {
        root: PathBuf,
        paths: Paths,
        project: Project,
        installed_json: PathBuf,
        lockfile: PathBuf,
    }

    impl ComposerProject {
        fn with_lock_newer_than_installed_json(test_name: &str, vendor_dir: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "pendevo-composer-{test_name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let paths = Paths::at(&root.join("app"));
            for (kind, folder_name, version) in [
                (ComponentKind::Php, "php-8.4.28", "8.4.28"),
                (ComponentKind::Nginx, "nginx-1.30.8", "1.30.8"),
                (ComponentKind::Composer, "composer-2.9.0", "2.9.0"),
            ] {
                crate::builds::resolve::fake_build(&paths.bin(), kind, folder_name, version);
            }
            let folder = root.join("site");
            let installed_json = folder
                .join(vendor_dir)
                .join("composer")
                .join("installed.json");
            std::fs::create_dir_all(installed_json.parent().unwrap()).unwrap();
            std::fs::write(
                folder.join("composer.json"),
                format!(r#"{{"config":{{"vendor-dir":"{vendor_dir}"}}}}"#),
            )
            .unwrap();
            let lockfile = folder.join("composer.lock");
            std::fs::write(&lockfile, "{}").unwrap();
            std::fs::write(&installed_json, INSTALLED_JSON).unwrap();
            let mut project = crate::project::tests::php_project("site", 1, 2);
            project.folder = folder;
            project.commands.install = vec![InstallStep::Composer];
            let composer_project = ComposerProject {
                root,
                paths,
                project,
                installed_json,
                lockfile,
            };
            let now = std::time::SystemTime::now();
            set_modified(
                &composer_project.installed_json,
                now - Duration::from_secs(3 * 3600),
            );
            set_modified(&composer_project.lockfile, now - Duration::from_secs(3600));
            composer_project
        }

        fn prepare(&self) -> ProjectRunner {
            let clock: Arc<dyn Clock> = Arc::new(crate::power::SleepAwareClock::new());
            ProjectRunner::prepare(&self.paths, &Settings::default(), &self.project, clock).unwrap()
        }

        fn start_with_composer_replaced_by(
            &self,
            line: &str,
            cancel: bool,
        ) -> Result<StartOutcome, RunError> {
            let mut runner = self.prepare();
            assert_eq!(runner.installs.len(), 1);
            runner.installs[0].line = line.to_owned();
            runner.services.clear();
            runner.start(&mut |_| {}, &AtomicBool::new(cancel))
        }

        fn next_start_runs_composer(&self) -> bool {
            self.prepare()
                .planned_installs()
                .iter()
                .any(|install| install.label == "composer install")
        }
    }

    impl Drop for ComposerProject {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const INSTALLED_JSON: &str = r#"{"packages":[]}"#;

    fn set_modified(file: &Path, time: std::time::SystemTime) {
        std::fs::OpenOptions::new()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    #[test]
    fn composer_does_not_run_again_when_it_had_nothing_to_install() {
        for (test_name, vendor_dir) in [
            ("nothing", "vendor"),
            ("nothing-custom", "libraries/vendor"),
        ] {
            let site = ComposerProject::with_lock_newer_than_installed_json(test_name, vendor_dir);
            site.start_with_composer_replaced_by("exit /b 0", false)
                .unwrap();
            assert!(!site.next_start_runs_composer(), "{vendor_dir}");
            assert_eq!(
                std::fs::read_to_string(&site.installed_json).unwrap(),
                INSTALLED_JSON
            );
        }
    }

    #[test]
    fn composer_runs_again_after_it_failed() {
        let site = ComposerProject::with_lock_newer_than_installed_json("failed", "vendor");
        let result = site.start_with_composer_replaced_by("exit /b 2", false);
        assert!(matches!(
            result,
            Err(RunError::InstallFailed { code: 2, .. })
        ));
        assert!(site.next_start_runs_composer());
    }

    #[test]
    fn composer_runs_again_after_it_was_cancelled() {
        let site = ComposerProject::with_lock_newer_than_installed_json("cancelled", "vendor");
        let result = site.start_with_composer_replaced_by("ping -n 30 127.0.0.1", true);
        assert!(result.is_err());
        assert!(site.next_start_runs_composer());
    }

    #[test]
    fn composer_runs_again_when_the_lock_changes_after_an_install() {
        let site = ComposerProject::with_lock_newer_than_installed_json("lock-changed", "vendor");
        site.start_with_composer_replaced_by("exit /b 0", false)
            .unwrap();
        assert!(!site.next_start_runs_composer());
        set_modified(
            &site.lockfile,
            std::time::SystemTime::now() + Duration::from_secs(60),
        );
        assert!(site.next_start_runs_composer());
    }

    #[test]
    fn a_missing_installed_json_is_not_created_so_composer_runs_again() {
        let site = ComposerProject::with_lock_newer_than_installed_json("missing", "vendor");
        std::fs::remove_file(&site.installed_json).unwrap();
        site.start_with_composer_replaced_by("exit /b 0", false)
            .unwrap();
        assert!(!site.installed_json.exists());
        assert!(site.next_start_runs_composer());
    }

    #[test]
    fn rotated_log_names_are_recognised() {
        assert!(is_rotated_name(Path::new("app.1.log")));
        assert!(!is_rotated_name(Path::new("app.log")));
        assert!(!is_rotated_name(Path::new("php-error.log")));
        assert_eq!(safe_file_name("Queue Worker"), "queue-worker");
    }

    #[test]
    fn nginx_gets_its_prefix_and_config() {
        let list = nginx_arguments(
            Path::new("D:\\PenDevo\\data\\run\\projects\\shop"),
            Path::new("D:\\PenDevo\\data\\etc\\projects\\shop\\nginx.conf"),
            Path::new("D:\\PenDevo\\data\\logs\\projects\\shop\\error.log"),
            &["-s", "reload"],
        );
        assert_eq!(
            list,
            vec![
                "-p",
                "D:/PenDevo/data/run/projects/shop/",
                "-c",
                "D:/PenDevo/data/etc/projects/shop/nginx.conf",
                "-e",
                "D:/PenDevo/data/logs/projects/shop/error.log",
                "-s",
                "reload"
            ]
        );
    }
}
