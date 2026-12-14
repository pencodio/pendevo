//! New projects from templates (spec: "Template defaults", "Blank projects", "Existing
//! folder"; milestone 6): the default On start commands of each template, the project record,
//! and creating the folder (download, scaffolder or nothing) before the project is saved.

pub mod choices;
pub mod cms;
pub mod detect;
pub mod env_file;
pub mod repo;
pub mod requirements;
pub mod versions;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::catalog::download::{DownloadError, Downloader};
use crate::catalog::install::{InstallError, Step};
use crate::paths::Paths;
use crate::ports::{NoFreePort, Port};
use crate::power::Clock;
use crate::project::{
    Behaviour, Commands, InstallStep, JsEngine, JsRuntime, NodeOptions, PhpOverrides, PhpRuntime,
    ProcessCommand, Project, ProjectId, Runtime, Template, WebServer, delete_files, new_app_port,
    new_php_ports, save,
};
use crate::runtime::RunError;
use crate::runtime::oneshot::OneShotError;
use crate::runtime::project::ProjectRunner;
use crate::settings::{PortRanges, Settings, SettingsError};

use detect::{FolderRuntime, detect, suggest_command};
pub use requirements::{NodeMinimum, node_minimum};

/// How long a scaffolder (`composer create-project`, `create-next-app`, ...) may run.
pub const SCAFFOLD_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// The dev command of a new Next.js project on npm. `next dev` ignores `HOST`, so `-H` keeps
/// it on 127.0.0.1 instead of every network interface.
pub const NEXT_DEV_NPM: &str = "npm run dev -- -p {port} -H 127.0.0.1";

/// The dev command of a new Next.js project on Bun.
pub const NEXT_DEV_BUN: &str = "bun run dev -p {port} -H 127.0.0.1";

/// The Next.js dev commands PenDevo wrote before `-H 127.0.0.1`, each with its replacement.
const OLD_NEXT_DEV_COMMANDS: [(&str, &str); 2] = [
    ("npm run dev -- -p {port}", NEXT_DEV_NPM),
    ("bun run dev -p {port}", NEXT_DEV_BUN),
];

/// Moves a Next.js project's dev command to the one that listens on 127.0.0.1 only, when it
/// is still exactly the default an older PenDevo wrote. A command the user changed is left
/// alone.
///
/// * `project` - a loaded project; other templates are left alone.
///
/// Returns whether a command changed, so the caller saves the project.
pub fn upgrade_next_dev_command(project: &mut Project) -> bool {
    if project.template != Template::NextJs {
        return false;
    }
    let mut changed = false;
    for process in &mut project.commands.processes {
        for (old, new) in OLD_NEXT_DEV_COMMANDS {
            if process.command == old {
                process.command = new.to_owned();
                changed = true;
            }
        }
    }
    changed
}

/// The log a scaffolder writes, in the project's log folder.
pub const CREATE_LOG: &str = "create.log";

/// How many times a cancelled create tries to delete the code folder it made.
const CLEAN_UP_ATTEMPTS: u32 = 25;

/// The pause between those tries.
const CLEAN_UP_PAUSE: Duration = Duration::from_millis(200);

/// A template could not create its project. Each message says what to do next.
#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    #[error("{path} is not empty. Use Existing folder to add it as a project.")]
    FolderNotEmpty { path: PathBuf },
    #[error("{path} does not exist. Pick the folder that holds the project.")]
    FolderMissing { path: PathBuf },
    #[error("The {template} template runs on {needs}. Pick a {needs} version.")]
    WrongRuntime {
        template: &'static str,
        needs: &'static str,
    },
    #[error(
        "Laravel needs a Node.js version for Vite. Pick one, or install Node.js in Components."
    )]
    NodeNeeded,
    #[error("Laravel needs Composer 2. Install it in Components.")]
    ComposerTwoNeeded,
    #[error("Cannot read the latest {cms} release: {message}. Try again later.")]
    Release { cms: &'static str, message: String },
    #[error(
        "The download of {url} is damaged (expected checksum {expected}, got {actual}). Try again."
    )]
    Checksum {
        url: String,
        expected: String,
        actual: String,
    },
    #[error("{0}")]
    InvalidName(String),
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error(transparent)]
    Install(#[from] InstallError),
    #[error(transparent)]
    Run(#[from] RunError),
    #[error(transparent)]
    Save(#[from] SettingsError),
    #[error(transparent)]
    Ports(#[from] NoFreePort),
    #[error("Cannot {action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    /// A cancelled create could not delete everything it wrote in the project folder.
    #[error(
        "The create was cancelled, but PenDevo could not delete {left} in {folder}. Empty the folder before you create a project in it again."
    )]
    LeftAfterCancel { folder: PathBuf, left: String },
    /// The scaffolded `package.json` asks for a newer Node.js than the project's (roadmap
    /// milestone 36); the message names the Node.js needed.
    #[error("{message}")]
    NodeTooOld { message: String },
}

impl TemplateError {
    /// Returns whether this is how a cancelled step stops, rather than a failure.
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self,
            TemplateError::Download(DownloadError::Cancelled)
                | TemplateError::Run(RunError::OneShot(OneShotError::Cancelled))
                | TemplateError::LeftAfterCancel { .. }
        ) || matches!(self, TemplateError::Install(error) if error.is_cancelled())
    }
}

/// The Vite template's framework.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViteFlavour {
    #[default]
    React,
    Vue,
}

impl ViteFlavour {
    /// Returns the `create-vite` template name.
    pub fn template_name(self) -> &'static str {
        match self {
            ViteFlavour::React => "react-ts",
            ViteFlavour::Vue => "vue-ts",
        }
    }
}

/// The runtime chosen in the New project form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeChoice {
    Php {
        /// Exact PHP version.
        php: String,
        web_server: WebServer,
        /// Exact Node.js version for npm commands; Laravel needs one.
        node: Option<String>,
        workers: u16,
    },
    Js {
        engine: JsEngine,
        /// Exact Node.js or Bun version.
        version: String,
    },
}

/// What the New project form collected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    pub name: String,
    pub folder: PathBuf,
    /// The full domain, such as `shop.localhost`.
    pub domain: String,
    pub aliases: Vec<String>,
    pub template: Template,
    pub runtime: RuntimeChoice,
}

/// Returns the name shown for a template.
///
/// * `template` - the template.
pub fn template_label(template: Template) -> &'static str {
    match template {
        Template::Blank => "Blank",
        Template::Joomla => "Joomla",
        Template::WordPress => "WordPress",
        Template::Laravel => "Laravel",
        Template::NextJs => "Next.js",
        Template::Nuxt => "Nuxt",
        Template::Vite => "Vite",
        Template::Existing => "Existing folder",
    }
}

/// Returns whether a template needs PHP (`Some(true)`), Node.js or Bun (`Some(false)`), or
/// either (`None`: Blank and Existing folder).
///
/// * `template` - the template.
pub fn needs_php(template: Template) -> Option<bool> {
    match template {
        Template::Joomla | Template::WordPress | Template::Laravel => Some(true),
        Template::NextJs | Template::Nuxt | Template::Vite => Some(false),
        Template::Blank | Template::Existing => None,
    }
}

/// Returns the On start commands and the web root a template starts with (spec: "Template
/// defaults"). For Existing folder the folder is read: its lockfile picks the install step and
/// its `package.json` the suggested start command.
///
/// * `template` - the template.
/// * `runtime` - the project's runtime.
/// * `folder` - the project folder (only read for Existing folder).
///
/// Returns the commands and the web root (`""` for the folder itself).
pub fn default_commands(
    template: Template,
    runtime: &Runtime,
    folder: &Path,
) -> (Commands, String) {
    let engine = match runtime {
        Runtime::Php(_) => None,
        Runtime::Js(js) => Some(js.engine),
    };
    let bun = engine == Some(JsEngine::Bun);
    let js_install = if bun {
        InstallStep::Bun
    } else {
        InstallStep::Node
    };
    let process = |name: &str, command: &str| ProcessCommand {
        name: name.to_owned(),
        command: command.to_owned(),
        auto_restart: false,
    };
    // A PHP project with a Node.js also runs `npm install` when package.json has
    // dependencies (the runner skips it otherwise).
    let php_install = match runtime {
        Runtime::Php(php) if php.node.is_some() => vec![InstallStep::Composer, InstallStep::Node],
        _ => vec![InstallStep::Composer],
    };
    let mut commands = Commands::default();
    let mut web_root = String::new();
    match template {
        Template::Blank | Template::Joomla | Template::WordPress => {
            if engine.is_none() {
                commands.install = php_install;
            } else {
                commands.install = vec![js_install];
            }
        }
        Template::Laravel => {
            // No Vite process: the create builds the assets once into public/build; the
            // user runs `npm run dev` in a terminal for hot reload.
            commands.install = vec![InstallStep::Composer, InstallStep::Node];
            web_root = "public".to_owned();
        }
        Template::NextJs => {
            commands.install = vec![js_install];
            let command = if bun { NEXT_DEV_BUN } else { NEXT_DEV_NPM };
            commands.processes = vec![process("next", command)];
        }
        Template::Nuxt => {
            commands.install = vec![js_install];
            let command = if bun {
                "bunx nuxi dev --port {port} --host 127.0.0.1"
            } else {
                "npx nuxi dev --port {port} --host 127.0.0.1"
            };
            commands.processes = vec![process("nuxt", command)];
        }
        Template::Vite => {
            commands.install = vec![js_install];
            let command = if bun {
                "bun run dev --port {port} --strictPort --host 127.0.0.1"
            } else {
                "npm run dev -- --port {port} --strictPort --host 127.0.0.1"
            };
            commands.processes = vec![process("vite", command)];
        }
        Template::Existing => {
            let detected = detect(folder);
            web_root = detected.web_root.clone();
            match engine {
                None => commands.install = php_install,
                Some(_) => {
                    commands.install = vec![js_install];
                    if let Some(suggestion) = suggest_command(&detected, bun) {
                        commands.processes = vec![process("dev", &suggestion.command)];
                    }
                }
            }
        }
    }
    (commands, web_root)
}

/// Builds the project record of a new project: checks that the template and runtime fit,
/// picks free ports and fills in the template's commands. Nothing is written.
///
/// * `new` - the form.
/// * `ranges` - Settings → Ports.
/// * `reserved` - ports other projects and services already hold.
/// * `is_free` - whether a port can be bound right now.
///
/// Returns the project, ready for [`check_conflicts`](crate::project::check_conflicts) and
/// [`Creator::create`].
pub fn build_project(
    new: &NewProject,
    ranges: &PortRanges,
    reserved: &[Port],
    is_free: &dyn Fn(Port) -> bool,
) -> Result<Project, TemplateError> {
    let name = ProjectId::new(&new.name).map_err(TemplateError::InvalidName)?;
    let is_php = matches!(new.runtime, RuntimeChoice::Php { .. });
    match needs_php(new.template) {
        Some(true) if !is_php => {
            return Err(TemplateError::WrongRuntime {
                template: template_label(new.template),
                needs: "PHP",
            });
        }
        Some(false) if is_php => {
            return Err(TemplateError::WrongRuntime {
                template: template_label(new.template),
                needs: "Node.js or Bun",
            });
        }
        _ => {}
    }
    let runtime = match &new.runtime {
        RuntimeChoice::Php {
            php,
            web_server,
            node,
            workers,
        } => {
            if new.template == Template::Laravel && node.is_none() {
                return Err(TemplateError::NodeNeeded);
            }
            let workers = (*workers).max(1);
            let (backend_port, fastcgi_port) = new_php_ports(workers, ranges, reserved, is_free)?;
            Runtime::Php(PhpRuntime {
                php: php.clone(),
                web_server: web_server.clone(),
                backend_port,
                fastcgi_port,
                workers,
                node: node.clone(),
            })
        }
        RuntimeChoice::Js { engine, version } => Runtime::Js(JsRuntime {
            engine: *engine,
            version: version.clone(),
            app_port: new_app_port(ranges, reserved, is_free)?,
        }),
    };
    let (commands, web_root) = default_commands(new.template, &runtime, &new.folder);
    Ok(Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name,
        folder: new.folder.clone(),
        web_root,
        domain: new.domain.clone(),
        aliases: new.aliases.clone(),
        template: new.template,
        runtime,
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment: Default::default(),
        commands,
        proxy_read_timeout_secs: 300,
        url_rewriting: Default::default(),
        behaviour: Behaviour {
            live_reload: choices::default_live_reload(new.template, is_php),
            live_skip_paths: choices::default_live_skip_paths(new.template),
            ..Behaviour::default()
        },
        xdebug: false,
        needs_reinstall: false,
        parked: None,
    })
}

/// Returns the command that creates a project's files, or `None` for templates that only
/// download (Joomla, WordPress) or create nothing (Blank, Existing folder). Laravel's
/// Composer line is built by the runner, which knows the PHP and Composer paths.
///
/// * `template` - the template.
/// * `engine` - Node.js or Bun.
/// * `vite` - the Vite framework.
pub fn scaffold_line(template: Template, engine: JsEngine, vite: ViteFlavour) -> Option<String> {
    let bun = engine == JsEngine::Bun;
    let line = match template {
        Template::NextJs => {
            let (runner, manager) = if bun {
                ("bunx", "--use-bun")
            } else {
                ("npx --yes", "--use-npm")
            };
            format!(
                "{runner} create-next-app@latest . --yes {manager} --skip-install --disable-git --no-agent-feedback"
            )
        }
        Template::Nuxt => {
            let (runner, manager) = if bun {
                ("bunx", "bun")
            } else {
                ("npx --yes", "npm")
            };
            format!(
                "{runner} nuxi@latest init . --template minimal --packageManager {manager} --no-install --no-gitInit --force"
            )
        }
        Template::Vite => {
            let template_name = vite.template_name();
            if bun {
                format!("bun create vite@latest . --template {template_name} --no-interactive")
            } else {
                format!("npm create vite@latest . -- --template {template_name} --no-interactive")
            }
        }
        _ => return None,
    };
    Some(line)
}

/// A step of [`Creator::create`], for the progress line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateStep {
    /// Finding the latest Joomla or WordPress release.
    Checking,
    /// Downloading, checking or unpacking it.
    Package(Step),
    /// Running a scaffolder; its output goes to `create.log`.
    Running { label: String },
    /// After a Cancel: removing the files this create made.
    RemovingFiles,
}

/// The project folder as a create found it, for the clean-up after a Cancel.
#[derive(Debug, Clone, Default)]
struct FolderAtStart {
    /// This create made the folder.
    made: bool,
    /// The folder existed and was completely empty.
    was_empty: bool,
    /// The parent folders this create made on the way, the deepest first.
    parents_made: Vec<PathBuf>,
}

/// Creates projects. Holds what every creation needs.
pub struct Creator<'a> {
    /// The create's task id; the files it downloads carry it, so two creates never share one.
    pub task: u64,
    pub paths: &'a Paths,
    pub settings: &'a Settings,
    pub downloader: &'a Downloader,
    pub clock: Arc<dyn Clock>,
}

impl Creator<'_> {
    /// Creates a project's files and saves the project. The folder is checked first: Existing
    /// folder needs it to exist; every other template, Blank PHP too, needs a missing or empty
    /// folder. Laravel also needs an installed Composer 2. When a step
    /// fails, nothing is saved and the files already written stay. When it is cancelled,
    /// what PenDevo made for the project in this create is deleted: its settings, generated
    /// config, logs and runtime files, and the code folder when this create made it. A folder
    /// that existed and was completely empty loses what this create wrote inside it, so it is
    /// empty again; a folder that had any file is never touched.
    ///
    /// * `project` - from [`build_project`].
    /// * `vite` - the Vite framework (only read for Vite).
    /// * `progress` - told about each step.
    /// * `cancel` - set to `true` to stop.
    ///
    /// Returns nothing on success, and [`DownloadError::Cancelled`] (inside
    /// [`TemplateError::Download`]) when it was cancelled, or [`TemplateError::LeftAfterCancel`]
    /// when it was cancelled but files it wrote could not be deleted. Any other error is a
    /// failure, even when Cancel was pressed after it.
    pub fn create(
        &self,
        project: &Project,
        vite: ViteFlavour,
        progress: &mut dyn FnMut(CreateStep),
        cancel: &AtomicBool,
    ) -> Result<(), TemplateError> {
        let mut start = FolderAtStart::default();
        let result = self.create_files(project, vite, progress, cancel, &mut start);
        let result = result.and_then(|()| {
            // A Cancel pressed during the last step still saves no project.
            if cancel.load(Ordering::SeqCst) {
                return Err(TemplateError::Download(DownloadError::Cancelled));
            }
            save(self.paths.data(), project)?;
            Ok(())
        });
        match result {
            Ok(()) => Ok(()),
            // The flag is not read here: each step tells a Cancel from a failure by the error
            // it returns, so a Cancel pressed after a failure never turns it into one.
            Err(error) if error.is_cancelled() => {
                progress(CreateStep::RemovingFiles);
                match self.clean_up_cancelled(project, start) {
                    Some(left) => Err(TemplateError::LeftAfterCancel {
                        folder: project.folder.clone(),
                        left,
                    }),
                    None => Err(TemplateError::Download(DownloadError::Cancelled)),
                }
            }
            // A scaffold made for a newer Node.js is removed like a cancelled one, so the
            // project can be created again in the same folder; the create still failed.
            Err(TemplateError::NodeTooOld { message }) => {
                progress(CreateStep::RemovingFiles);
                let message = match self.clean_up_cancelled(project, start) {
                    Some(left) => format!(
                        "{message} PenDevo could not delete {left} in {}. Empty the folder \
                         before you create a project in it again.",
                        project.folder.display()
                    ),
                    None => message,
                };
                Err(TemplateError::NodeTooOld { message })
            }
            Err(error) => Err(error),
        }
    }

    /// Checks the folder and creates the project's files, without saving the project.
    ///
    /// * `project` - the new project.
    /// * `vite` - the Vite framework (only read for Vite).
    /// * `progress` - told about each step.
    /// * `cancel` - set to `true` to stop.
    /// * `start` - set to how the project folder was found.
    ///
    /// Returns nothing on success.
    fn create_files(
        &self,
        project: &Project,
        vite: ViteFlavour,
        progress: &mut dyn FnMut(CreateStep),
        cancel: &AtomicBool,
        start: &mut FolderAtStart,
    ) -> Result<(), TemplateError> {
        let folder = &project.folder;
        if project.template == Template::Laravel && !has_composer_2(&self.paths.bin()) {
            return Err(TemplateError::ComposerTwoNeeded);
        }
        match project.template {
            Template::Existing => {
                if !folder.is_dir() {
                    return Err(TemplateError::FolderMissing {
                        path: folder.clone(),
                    });
                }
            }
            _ => {
                if folder.exists() && !is_empty(folder)? {
                    return Err(TemplateError::FolderNotEmpty {
                        path: folder.clone(),
                    });
                }
                start.was_empty = folder.is_dir();
                create_folder(folder, start)?;
                self.fill(project, vite, progress, cancel)?;
            }
        }
        Ok(())
    }

    /// Deletes what a cancelled create made: the project's settings, generated config, logs
    /// and runtime files; the code folder when this create made it; and everything inside the
    /// code folder when it was completely empty at the start (the folder itself stays); and
    /// the parent folders this create made, when they are empty. A
    /// scaffolder that was just stopped can hold its files for a moment, so the folder is
    /// tried again for a few seconds.
    ///
    /// * `project` - the project being created.
    /// * `start` - how the create found the project folder.
    ///
    /// Returns the names of the entries left in the code folder (such as "vendor, artisan"),
    /// or `None` when everything was deleted.
    fn clean_up_cancelled(&self, project: &Project, start: FolderAtStart) -> Option<String> {
        let left = clean_up_folder(&project.folder, &start, CLEAN_UP_ATTEMPTS, CLEAN_UP_PAUSE);
        let _ = delete_files(self.paths, &project.name);
        left
    }

    /// Downloads or scaffolds the files of a template into its empty folder.
    fn fill(
        &self,
        project: &Project,
        vite: ViteFlavour,
        progress: &mut dyn FnMut(CreateStep),
        cancel: &AtomicBool,
    ) -> Result<(), TemplateError> {
        match project.template {
            Template::Joomla | Template::WordPress => {
                progress(CreateStep::Checking);
                let release = if project.template == Template::Joomla {
                    cms::latest_joomla(self.downloader, cancel)?
                } else {
                    cms::latest_wordpress(self.downloader, cancel)?
                };
                cms::install_release(
                    self.paths,
                    self.downloader,
                    &release,
                    self.task,
                    &project.folder,
                    &mut |step| progress(CreateStep::Package(step)),
                    cancel,
                )?;
                if project.template == Template::WordPress {
                    cms::add_wordpress_site_address(&project.folder)?;
                }
                Ok(())
            }
            Template::Laravel => {
                let runner = self.runner(project)?;
                let line = runner.composer_line(
                    "create-project laravel/laravel . --no-interaction --prefer-dist",
                )?;
                self.run(
                    &runner,
                    "composer create-project laravel/laravel",
                    &line,
                    progress,
                    cancel,
                )?;
                if let Runtime::Php(php) = &project.runtime
                    && let Some(node) = &php.node
                {
                    self.check_engines(project, node)?;
                }
                self.build_laravel_assets(&runner, &project.folder, progress, cancel)
            }
            Template::NextJs | Template::Nuxt | Template::Vite => {
                let Runtime::Js(js) = &project.runtime else {
                    return Err(TemplateError::WrongRuntime {
                        template: template_label(project.template),
                        needs: "Node.js or Bun",
                    });
                };
                let Some(line) = scaffold_line(project.template, js.engine, vite) else {
                    return Ok(());
                };
                let runner = self.runner(project)?;
                let label = line.clone();
                self.run(&runner, &label, &line, progress, cancel)?;
                if js.engine == JsEngine::Node {
                    self.check_engines(project, &js.version)?;
                }
                Ok(())
            }
            // Blank with Node.js or Bun: the empty folder is the whole project.
            Template::Blank | Template::Existing => Ok(()),
        }
    }

    /// Installs a new Laravel project's npm packages and builds its CSS and JS once, so the
    /// page loads them from `public/build` with no Vite process (see [`build_script`]).
    ///
    /// * `runner` - the project's runner, whose environment has its Node.js.
    /// * `folder` - the project folder.
    /// * `progress` - told about each step.
    /// * `cancel` - set to `true` to stop.
    fn build_laravel_assets(
        &self,
        runner: &ProjectRunner,
        folder: &Path,
        progress: &mut dyn FnMut(CreateStep),
        cancel: &AtomicBool,
    ) -> Result<(), TemplateError> {
        if !folder.join("package.json").is_file() {
            return Ok(());
        }
        let install = crate::runtime::project::install_command(folder, false, false);
        self.run(runner, &install, &install, progress, cancel)?;
        if install.starts_with("npm ") {
            crate::runtime::project::write_npm_marker(folder);
        }
        if let Some(script) = build_script(folder) {
            let line = format!("npm run {script}");
            self.run(runner, &line, &line, progress, cancel)?;
        }
        Ok(())
    }

    /// Checks `engines.node` of the `package.json` the scaffolder wrote against the project's
    /// Node.js (see [`requirements::check_scaffolded_engines`]).
    ///
    /// * `project` - the project being created.
    /// * `node_pin` - its Node.js build id or version.
    ///
    /// Returns nothing when the Node.js fits, or [`TemplateError::NodeTooOld`].
    fn check_engines(&self, project: &Project, node_pin: &str) -> Result<(), TemplateError> {
        let version = crate::builds::version_of_pin(
            &self.paths.bin(),
            crate::catalog::ComponentKind::Node,
            node_pin,
        );
        requirements::check_scaffolded_engines(&project.folder, project.template, &version)
            .map_err(|message| TemplateError::NodeTooOld { message })
    }

    /// Prepares the runner whose environment the scaffolder runs in.
    fn runner(&self, project: &Project) -> Result<ProjectRunner, TemplateError> {
        Ok(ProjectRunner::prepare(
            self.paths,
            self.settings,
            project,
            self.clock.clone(),
        )?)
    }

    /// Runs one scaffolder line.
    fn run(
        &self,
        runner: &ProjectRunner,
        label: &str,
        line: &str,
        progress: &mut dyn FnMut(CreateStep),
        cancel: &AtomicBool,
    ) -> Result<(), TemplateError> {
        progress(CreateStep::Running {
            label: label.to_owned(),
        });
        runner.run_once(label, line, CREATE_LOG, SCAFFOLD_TIMEOUT, cancel)?;
        Ok(())
    }
}

/// Creates a folder and its parents, and records in `start` what this call made.
///
/// * `folder` - the folder.
/// * `start` - gets whether this call made the folder, and the parents it made.
fn create_folder(folder: &Path, start: &mut FolderAtStart) -> Result<(), TemplateError> {
    let io_error = |source| TemplateError::Io {
        action: "create",
        path: folder.to_path_buf(),
        source,
    };
    if let Some(parent) = folder.parent() {
        let missing: Vec<PathBuf> = parent
            .ancestors()
            .take_while(|ancestor| !ancestor.as_os_str().is_empty() && !ancestor.exists())
            .map(Path::to_path_buf)
            .collect();
        std::fs::create_dir_all(parent).map_err(io_error)?;
        start.parents_made = missing;
    }
    match std::fs::create_dir(folder) {
        Ok(()) => start.made = true,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && folder.is_dir() => {
            start.made = false;
        }
        Err(error) => return Err(io_error(error)),
    }
    Ok(())
}

/// Deletes the parent folders a cancelled create made, deepest first, as long as they are
/// empty; a parent with anything in it (another project made meanwhile) stays.
///
/// * `parents` - the parents the create made, the deepest first.
fn remove_parents_made(parents: &[PathBuf]) {
    for parent in parents {
        if std::fs::remove_dir(parent).is_err() {
            return;
        }
    }
}

/// Deletes what a cancelled create wrote in the code folder: the folder itself when the create
/// made it, everything inside it when it was completely empty at the start, else nothing.
///
/// * `folder` - the code folder.
/// * `start` - how the create found it.
/// * `attempts` - how many times to try while files are held.
/// * `pause` - the pause between tries.
///
/// Returns the names of the entries left (at most five, then "and N more"), or `None` when
/// nothing is left.
fn clean_up_folder(
    folder: &Path,
    start: &FolderAtStart,
    attempts: u32,
    pause: Duration,
) -> Option<String> {
    if !start.made && !start.was_empty {
        return None;
    }
    for attempt in 0..attempts {
        let removed = if start.made {
            match std::fs::remove_dir_all(folder) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        } else {
            empty_folder(folder)
        };
        if removed.is_ok() {
            if start.made {
                remove_parents_made(&start.parents_made);
            }
            return None;
        }
        if attempt + 1 < attempts {
            std::thread::sleep(pause);
        }
    }
    let mut names: Vec<String> = match std::fs::read_dir(folder) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    if names.is_empty() {
        // Only the folder itself is left (it was made by this create): name it.
        return folder.exists().then(|| "the folder".to_owned());
    }
    names.sort();
    let more = names.len().saturating_sub(5);
    names.truncate(5);
    let mut text = names.join(", ");
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    Some(text)
}

/// Deletes everything inside a folder and keeps the folder. A folder that is gone counts as
/// done.
///
/// * `folder` - the folder.
///
/// Returns the first error; the other entries are still tried.
fn empty_folder(folder: &Path) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut first_error = None;
    for entry in entries {
        let removed = entry.and_then(|entry| {
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                remove_file_even_read_only(&path)
            }
        });
        if let Err(error) = removed
            && error.kind() != std::io::ErrorKind::NotFound
            && first_error.is_none()
        {
            first_error = Some(error);
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Deletes a file, clearing its read-only flag first when the delete is refused.
///
/// * `path` - the file.
fn remove_file_even_read_only(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut permissions = std::fs::metadata(path)?.permissions();
            #[allow(
                clippy::permissions_set_readonly_false,
                reason = "Windows: this only clears the read-only flag"
            )]
            permissions.set_readonly(false);
            std::fs::set_permissions(path, permissions)?;
            std::fs::remove_file(path)
        }
        other => other,
    }
}

/// Returns whether a folder has no entries.
fn is_empty(folder: &Path) -> Result<bool, TemplateError> {
    let mut entries = std::fs::read_dir(folder).map_err(|source| TemplateError::Io {
        action: "read",
        path: folder.to_path_buf(),
        source,
    })?;
    Ok(entries.next().is_none())
}

/// Returns whether an installed Composer 2 (or newer) build exists. Packagist no longer
/// serves Composer 1, so `composer create-project` needs Composer 2.
///
/// * `bin` - `<data>\bin`.
pub fn has_composer_2(bin: &Path) -> bool {
    crate::builds::resolve::list_builds(bin, crate::catalog::ComponentKind::Composer)
        .iter()
        .any(|build| {
            build.main_file_exists()
                && crate::catalog::compare_versions(&build.manifest.version, "2").is_ge()
        })
}

/// Returns the npm script a new Laravel project builds its assets with: `build` (Vite), else
/// `production` (Laravel Mix, Laravel 8), else none. A package.json that cannot be read has
/// no script.
///
/// * `folder` - the project folder.
pub fn build_script(folder: &Path) -> Option<&'static str> {
    let text = std::fs::read_to_string(folder.join("package.json")).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&text).ok()?;
    let scripts = parsed.get("scripts")?.as_object()?;
    ["build", "production"]
        .into_iter()
        .find(|name| scripts.contains_key(*name))
}

/// Returns whether an Existing folder project on PHP should start with a Node.js chosen (the
/// default Node.js of Settings › Defaults) instead of None: the folder has a package.json.
///
/// * `folder` - the project folder.
pub fn php_folder_wants_node(folder: &Path) -> bool {
    folder.join("package.json").is_file()
}

/// Returns the runtime a folder suggests for Existing folder: PHP, Node.js or Bun.
///
/// * `folder` - the project folder.
pub fn suggested_runtime(folder: &Path) -> FolderRuntime {
    detect(folder).runtime
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::settings::WebServerKind;

    fn php_choice(node: Option<&str>) -> RuntimeChoice {
        RuntimeChoice::Php {
            php: "8.4.28".to_owned(),
            web_server: WebServer {
                kind: WebServerKind::Nginx,
                version: "1.30.8".to_owned(),
            },
            node: node.map(str::to_owned),
            workers: 4,
        }
    }

    fn node_choice() -> RuntimeChoice {
        RuntimeChoice::Js {
            engine: JsEngine::Node,
            version: "24.11.1".to_owned(),
        }
    }

    fn new_project(name: &str, template: Template, runtime: RuntimeChoice) -> NewProject {
        NewProject {
            name: name.to_owned(),
            folder: std::env::temp_dir()
                .join(format!("pendevo-template-{name}-{}", std::process::id())),
            domain: format!("{name}.localhost"),
            aliases: Vec::new(),
            template,
            runtime,
        }
    }

    fn build(new: &NewProject) -> Result<Project, TemplateError> {
        build_project(new, &PortRanges::default(), &[], &|_| true)
    }

    #[test]
    fn templates_get_the_spec_defaults() {
        let laravel = build(&new_project(
            "shop",
            Template::Laravel,
            php_choice(Some("24.11.1")),
        ))
        .unwrap();
        assert_eq!(laravel.web_root, "public");
        assert_eq!(
            laravel.commands.install,
            vec![InstallStep::Composer, InstallStep::Node]
        );
        assert!(laravel.commands.processes.is_empty());
        let Runtime::Php(php) = &laravel.runtime else {
            panic!("PHP expected")
        };
        assert_eq!(php.node.as_deref(), Some("24.11.1"));
        assert_eq!(php.backend_port, PortRanges::default().web);

        let next = build(&new_project("web", Template::NextJs, node_choice())).unwrap();
        assert_eq!(next.commands.install, vec![InstallStep::Node]);
        assert_eq!(
            next.commands.processes[0].command,
            "npm run dev -- -p {port} -H 127.0.0.1"
        );
        let bun_next = build(&new_project(
            "web-bun",
            Template::NextJs,
            RuntimeChoice::Js {
                engine: JsEngine::Bun,
                version: "1.3.0".to_owned(),
            },
        ))
        .unwrap();
        assert_eq!(
            bun_next.commands.processes[0].command,
            "bun run dev -p {port} -H 127.0.0.1"
        );

        let vite = build(&new_project("app", Template::Vite, node_choice())).unwrap();
        assert_eq!(
            vite.commands.processes[0].command,
            "npm run dev -- --port {port} --strictPort --host 127.0.0.1"
        );

        let wordpress = build(&new_project("blog", Template::WordPress, php_choice(None))).unwrap();
        assert_eq!(wordpress.commands.install, vec![InstallStep::Composer]);
        assert!(wordpress.commands.processes.is_empty());

        let blank_node = build(&new_project("landing", Template::Blank, node_choice())).unwrap();
        assert!(blank_node.commands.processes.is_empty());
    }

    /// Design updates BX 2: live reload starts on for new WordPress, Joomla, and Blank or
    /// Existing folder projects on PHP; off for Laravel and every Node.js or Bun project.
    #[test]
    fn new_php_projects_get_live_reload_except_laravel() {
        let php_on = [
            Template::WordPress,
            Template::Joomla,
            Template::Blank,
            Template::Existing,
        ];
        for template in php_on {
            let project = build(&new_project("site", template, php_choice(None))).unwrap();
            assert!(project.behaviour.live_reload, "{template:?} on PHP");
        }
        let laravel = build(&new_project(
            "shop",
            Template::Laravel,
            php_choice(Some("24.11.1")),
        ))
        .unwrap();
        assert!(!laravel.behaviour.live_reload);
        for template in [
            Template::Blank,
            Template::Existing,
            Template::NextJs,
            Template::Nuxt,
            Template::Vite,
        ] {
            let project = build(&new_project("web", template, node_choice())).unwrap();
            assert!(!project.behaviour.live_reload, "{template:?} on Node.js");
        }
        // The rest of Behaviour keeps its defaults.
        let blog = build(&new_project("blog", Template::WordPress, php_choice(None))).unwrap();
        assert_eq!(
            Behaviour {
                live_reload: false,
                live_skip_paths: Vec::new(),
                ..blog.behaviour
            },
            Behaviour::default()
        );
    }

    /// Design updates BX 12: a new WordPress project gets no live reload on `/wp-admin` and
    /// `/wp-login.php`, a Joomla project on `/administrator`, every other template none.
    #[test]
    fn new_projects_get_the_admin_paths_without_live_reload() {
        let blog = build(&new_project("blog", Template::WordPress, php_choice(None))).unwrap();
        assert_eq!(
            blog.behaviour.live_skip_paths,
            ["/wp-admin", "/wp-login.php"]
        );
        let site = build(&new_project("site", Template::Joomla, php_choice(None))).unwrap();
        assert_eq!(site.behaviour.live_skip_paths, ["/administrator"]);
        let shop = build(&new_project(
            "shop",
            Template::Laravel,
            php_choice(Some("24.11.1")),
        ))
        .unwrap();
        assert!(shop.behaviour.live_skip_paths.is_empty());
        for template in [Template::Blank, Template::Existing] {
            let project = build(&new_project("web", template, php_choice(None))).unwrap();
            assert!(project.behaviour.live_skip_paths.is_empty(), "{template:?}");
        }
        for path in blog
            .behaviour
            .live_skip_paths
            .iter()
            .chain(&site.behaviour.live_skip_paths)
        {
            assert_eq!(crate::project::validate_live_skip_path(path), Ok(()));
        }
    }

    /// Security review M3: a saved Next.js command that is still the old default gets
    /// `-H 127.0.0.1`; an edited command and other templates are left alone.
    #[test]
    fn old_next_dev_commands_move_to_127_0_0_1_only_when_unchanged() {
        let mut next = build(&new_project("web", Template::NextJs, node_choice())).unwrap();
        next.commands.processes[0].command = "npm run dev -- -p {port}".to_owned();
        assert!(upgrade_next_dev_command(&mut next));
        assert_eq!(
            next.commands.processes[0].command,
            "npm run dev -- -p {port} -H 127.0.0.1"
        );
        // Already moved: nothing to save.
        assert!(!upgrade_next_dev_command(&mut next));

        next.commands.processes[0].command = "bun run dev -p {port}".to_owned();
        assert!(upgrade_next_dev_command(&mut next));
        assert_eq!(
            next.commands.processes[0].command,
            "bun run dev -p {port} -H 127.0.0.1"
        );

        next.commands.processes[0].command = "npm run dev -- -p {port} --turbo".to_owned();
        assert!(!upgrade_next_dev_command(&mut next));
        assert_eq!(
            next.commands.processes[0].command,
            "npm run dev -- -p {port} --turbo"
        );

        let mut vite = build(&new_project("app", Template::Vite, node_choice())).unwrap();
        vite.commands.processes[0].command = "npm run dev -- -p {port}".to_owned();
        assert!(!upgrade_next_dev_command(&mut vite));
    }

    #[test]
    fn php_projects_with_a_node_install_npm_packages_too() {
        for template in [
            Template::Blank,
            Template::Joomla,
            Template::WordPress,
            Template::Existing,
        ] {
            let with_node =
                build(&new_project("site", template, php_choice(Some("24.11.1")))).unwrap();
            assert_eq!(
                with_node.commands.install,
                vec![InstallStep::Composer, InstallStep::Node],
                "{template:?}"
            );
            assert!(with_node.commands.processes.is_empty(), "{template:?}");
            let Runtime::Php(php) = &with_node.runtime else {
                panic!("PHP expected")
            };
            assert_eq!(php.node.as_deref(), Some("24.11.1"));
            let without = build(&new_project("site", template, php_choice(None))).unwrap();
            assert_eq!(without.commands.install, vec![InstallStep::Composer]);
        }
    }

    #[test]
    fn laravel_builds_with_the_script_its_package_json_has() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-build-script-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(build_script(&folder), None);
        let write = |text: &str| std::fs::write(folder.join("package.json"), text).unwrap();
        write(r#"{"scripts": {"dev": "vite", "build": "vite build"}}"#);
        assert_eq!(build_script(&folder), Some("build"));
        write(r#"{"scripts": {"dev": "npm run development", "production": "mix --production"}}"#);
        assert_eq!(build_script(&folder), Some("production"));
        write(r#"{"scripts": {"production": "mix --production", "build": "vite build"}}"#);
        assert_eq!(build_script(&folder), Some("build"));
        write(r#"{"scripts": {"dev": "vite"}}"#);
        assert_eq!(build_script(&folder), None);
        write("not json");
        assert_eq!(build_script(&folder), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn laravel_needs_composer_2() {
        use crate::builds::resolve::fake_build;
        use crate::catalog::ComponentKind;
        let root = std::env::temp_dir().join(format!("pendevo-composer-2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let bin = paths.bin();
        assert!(!has_composer_2(&bin));
        fake_build(&bin, ComponentKind::Composer, "composer-1.10.27", "1.10.27");
        assert!(!has_composer_2(&bin));

        let settings = Settings::default();
        let downloader = Downloader::new();
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(false);
        let mut ignore = |_step: CreateStep| {};
        let mut new = new_project("shop", Template::Laravel, php_choice(Some("24.11.1")));
        new.folder = root.join("www").join("shop");
        let laravel = build(&new).unwrap();
        let result = creator.create(&laravel, ViteFlavour::React, &mut ignore, &cancel);
        assert!(matches!(result, Err(TemplateError::ComposerTwoNeeded)));
        assert_eq!(
            result.unwrap_err().to_string(),
            "Laravel needs Composer 2. Install it in Components."
        );
        // Nothing was made for the project.
        assert!(!new.folder.exists());

        fake_build(&bin, ComponentKind::Composer, "composer-2.9.2", "2.9.2");
        assert!(has_composer_2(&bin));
        let newest = crate::builds::newest_build(&bin, ComponentKind::Composer).unwrap();
        assert_eq!(newest.manifest.version, "2.9.2");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_existing_php_folder_with_package_json_wants_node() {
        let folder = std::env::temp_dir().join(format!("pendevo-php-node-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!php_folder_wants_node(&folder));
        std::fs::write(folder.join("package.json"), "{}").unwrap();
        assert!(php_folder_wants_node(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_template_needs_its_runtime() {
        assert!(matches!(
            build(&new_project("blog", Template::WordPress, node_choice())),
            Err(TemplateError::WrongRuntime { needs: "PHP", .. })
        ));
        assert!(matches!(
            build(&new_project("web", Template::Nuxt, php_choice(None))),
            Err(TemplateError::WrongRuntime { .. })
        ));
        assert!(matches!(
            build(&new_project("shop", Template::Laravel, php_choice(None))),
            Err(TemplateError::NodeNeeded)
        ));
        assert!(matches!(
            build(&new_project("Bad Name", Template::Blank, php_choice(None))),
            Err(TemplateError::InvalidName(_))
        ));
    }

    #[test]
    fn scaffold_lines_never_prompt() {
        assert_eq!(
            scaffold_line(Template::Vite, JsEngine::Node, ViteFlavour::Vue).unwrap(),
            "npm create vite@latest . -- --template vue-ts --no-interactive"
        );
        assert!(
            scaffold_line(Template::NextJs, JsEngine::Node, ViteFlavour::React)
                .unwrap()
                .contains("--yes")
        );
        assert!(
            scaffold_line(Template::Nuxt, JsEngine::Bun, ViteFlavour::React)
                .unwrap()
                .starts_with("bunx nuxi@latest init .")
        );
        assert_eq!(
            scaffold_line(Template::Joomla, JsEngine::Node, ViteFlavour::React),
            None
        );
    }

    #[test]
    fn blank_and_existing_check_their_folder() {
        let root = std::env::temp_dir().join(format!("pendevo-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let settings = Settings::default();
        let downloader = Downloader::new();
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(false);
        let mut ignore = |_step: CreateStep| {};

        let mut new = new_project("hello", Template::Blank, php_choice(None));
        new.folder = root.join("www").join("hello");
        let blank = build(&new).unwrap();
        creator
            .create(&blank, ViteFlavour::React, &mut ignore, &cancel)
            .unwrap();
        assert!(new.folder.is_dir());
        assert_eq!(std::fs::read_dir(&new.folder).unwrap().count(), 0);
        assert!(
            root.join("data")
                .join("projects")
                .join("hello")
                .join("project.json")
                .is_file()
        );

        std::fs::write(new.folder.join("index.php"), "<?php").unwrap();
        let mut new = new_project("landing", Template::Blank, node_choice());
        new.folder = root.join("www").join("hello");
        let blank_node = build(&new).unwrap();
        assert!(matches!(
            creator.create(&blank_node, ViteFlavour::React, &mut ignore, &cancel),
            Err(TemplateError::FolderNotEmpty { .. })
        ));
        let mut new = new_project("again", Template::Blank, php_choice(None));
        new.folder = root.join("www").join("hello");
        let blank_php = build(&new).unwrap();
        assert!(matches!(
            creator.create(&blank_php, ViteFlavour::React, &mut ignore, &cancel),
            Err(TemplateError::FolderNotEmpty { .. })
        ));

        let mut new = new_project("old", Template::Existing, node_choice());
        new.folder = root.join("www").join("missing");
        let existing = build(&new).unwrap();
        assert!(matches!(
            creator.create(&existing, ViteFlavour::React, &mut ignore, &cancel),
            Err(TemplateError::FolderMissing { .. })
        ));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_cancelled_create_saves_no_project() {
        let root =
            std::env::temp_dir().join(format!("pendevo-create-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let settings = Settings::default();
        let downloader = Downloader::new();
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(true);
        let mut ignore = |_step: CreateStep| {};
        let mut new = new_project("hello", Template::Blank, php_choice(None));
        new.folder = root.join("www").join("hello");
        let blank = build(&new).unwrap();
        let result = creator.create(&blank, ViteFlavour::React, &mut ignore, &cancel);
        assert!(matches!(
            result,
            Err(TemplateError::Download(DownloadError::Cancelled))
        ));
        assert!(!root.join("data").join("projects").join("hello").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Returns a creator on a fresh data folder under `root`.
    fn cancel_setup(root: &Path) -> (Paths, Settings, Downloader) {
        let _ = std::fs::remove_dir_all(root);
        (Paths::at(root), Settings::default(), Downloader::new())
    }

    #[test]
    fn a_cancelled_create_deletes_the_folder_it_made() {
        let root =
            std::env::temp_dir().join(format!("pendevo-create-cancel-made-{}", std::process::id()));
        let (paths, settings, downloader) = cancel_setup(&root);
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(true);
        let mut ignore = |_step: CreateStep| {};
        let mut new = new_project("hello", Template::Blank, php_choice(None));
        new.folder = root.join("www").join("hello");
        let blank = build(&new).unwrap();
        // Something PenDevo wrote for the project during the create, such as create.log.
        let logs = paths.project_logs("hello");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join(CREATE_LOG), "started").unwrap();

        let result = creator.create(&blank, ViteFlavour::React, &mut ignore, &cancel);

        assert!(matches!(
            result,
            Err(TemplateError::Download(DownloadError::Cancelled))
        ));
        assert!(!new.folder.exists(), "the folder this create made stays");
        assert!(!logs.exists(), "the project's logs stay");
        // `www` did not exist before: this create made it, so it goes too.
        assert!(
            !root.join("www").exists(),
            "the parent this create made stays"
        );
        assert!(root.is_dir(), "a folder that existed before was removed");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cancelled_create_keeps_a_folder_that_existed() {
        let root =
            std::env::temp_dir().join(format!("pendevo-create-cancel-kept-{}", std::process::id()));
        let (paths, settings, downloader) = cancel_setup(&root);
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(true);
        let mut ignore = |_step: CreateStep| {};

        // Blank PHP into a folder that already has files.
        let mut new = new_project("hello", Template::Blank, php_choice(None));
        new.folder = root.join("www").join("hello");
        std::fs::create_dir_all(&new.folder).unwrap();
        std::fs::write(new.folder.join("mine.php"), "keep").unwrap();
        let blank = build(&new).unwrap();
        assert!(
            creator
                .create(&blank, ViteFlavour::React, &mut ignore, &cancel)
                .is_err()
        );
        assert!(new.folder.join("mine.php").is_file());

        // Existing folder.
        let mut new = new_project("old", Template::Existing, node_choice());
        new.folder = root.join("www").join("old");
        std::fs::create_dir_all(&new.folder).unwrap();
        std::fs::write(new.folder.join("package.json"), "{}").unwrap();
        let existing = build(&new).unwrap();
        assert!(
            creator
                .create(&existing, ViteFlavour::React, &mut ignore, &cancel)
                .is_err()
        );
        assert!(new.folder.join("package.json").is_file());
        assert!(!root.join("data").join("projects").join("old").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cancelled_create_empties_a_folder_that_was_empty() {
        let root = std::env::temp_dir().join(format!(
            "pendevo-create-cancel-empty-{}",
            std::process::id()
        ));
        let (paths, settings, downloader) = cancel_setup(&root);
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(true);
        let mut steps = Vec::new();
        let mut record = |step: CreateStep| steps.push(step);

        // Blank PHP into an empty folder the user picked: its index.php goes again.
        let mut new = new_project("empty", Template::Blank, php_choice(None));
        new.folder = root.join("www").join("empty");
        std::fs::create_dir_all(&new.folder).unwrap();
        let blank = build(&new).unwrap();
        let result = creator.create(&blank, ViteFlavour::React, &mut record, &cancel);
        assert!(matches!(
            result,
            Err(TemplateError::Download(DownloadError::Cancelled))
        ));
        assert!(
            new.folder.is_dir(),
            "the folder the user picked was removed"
        );
        assert!(is_empty(&new.folder).unwrap(), "index.php stays");
        assert!(matches!(steps.last(), Some(CreateStep::RemovingFiles)));

        // What a cancelled template left inside an empty folder (a scaffold with a read-only
        // file) is removed; the folder stays.
        let start = FolderAtStart {
            made: false,
            was_empty: true,
            parents_made: Vec::new(),
        };
        std::fs::create_dir_all(new.folder.join("vendor").join("pkg")).unwrap();
        std::fs::write(new.folder.join("vendor").join("pkg").join("a.php"), "x").unwrap();
        let locked = new.folder.join("composer.json");
        std::fs::write(&locked, "{}").unwrap();
        let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&locked, permissions).unwrap();
        creator.clean_up_cancelled(&blank, start);
        assert!(new.folder.is_dir());
        assert!(is_empty(&new.folder).unwrap(), "the scaffold stays");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A scaffold whose `package.json` asks for a newer Node.js than the project's stops the
    /// create with a plain message, saves no project and removes the folder it made, so the
    /// project can be created again; on a Node.js that fits, the same scaffold is saved.
    #[test]
    fn a_scaffold_for_a_newer_node_stops_the_create() {
        use crate::builds::resolve::fake_build;
        use crate::catalog::ComponentKind;
        let root =
            std::env::temp_dir().join(format!("pendevo-create-engines-{}", std::process::id()));
        let (paths, settings, downloader) = cancel_setup(&root);
        let node = fake_build(
            &paths.bin(),
            ComponentKind::Node,
            "node-v20.19.0-win-x64",
            "20.19.0",
        );
        // The scaffolder: `npm create vite` runs this npm.cmd, which writes the package.json.
        let scaffold = node.folder.join("scaffold.json");
        std::fs::write(
            node.folder.join("npm.cmd"),
            "@copy /y \"%~dp0scaffold.json\" package.json >nul\r\n",
        )
        .unwrap();
        std::fs::write(
            &scaffold,
            r#"{"name":"web","engines":{"node":">=22.12.0"}}"#,
        )
        .unwrap();
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(false);
        let mut new = new_project(
            "web",
            Template::Vite,
            RuntimeChoice::Js {
                engine: JsEngine::Node,
                version: node.manifest.id,
            },
        );
        new.folder = root.join("www").join("web");
        let vite = build(&new).unwrap();
        let saved = root.join("data").join("projects").join("web");

        let mut steps = Vec::new();
        let mut record = |step: CreateStep| steps.push(step);
        let error = creator
            .create(&vite, ViteFlavour::React, &mut record, &cancel)
            .unwrap_err();
        assert!(matches!(error, TemplateError::NodeTooOld { .. }), "{error}");
        assert!(!error.is_cancelled());
        assert_eq!(
            error.to_string(),
            "This Vite needs Node.js 22.12 or newer; the project uses 20.19.0. Install Node.js \
             22 in Components and create it again."
        );
        assert!(matches!(steps.last(), Some(CreateStep::RemovingFiles)));
        assert!(!new.folder.exists(), "the scaffold stays");
        assert!(!saved.exists(), "the project was saved");

        std::fs::write(
            &scaffold,
            r#"{"name":"web","engines":{"node":">=20.19.0"}}"#,
        )
        .unwrap();
        let mut ignore = |_step: CreateStep| {};
        creator
            .create(&vite, ViteFlavour::React, &mut ignore, &cancel)
            .unwrap();
        assert!(new.folder.join("package.json").is_file());
        assert!(saved.join("project.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Existing folder is never blocked by `engines.node`: the project page shows it as a note.
    #[test]
    fn an_existing_folder_is_never_blocked_by_its_engines() {
        let root = std::env::temp_dir().join(format!(
            "pendevo-create-engines-existing-{}",
            std::process::id()
        ));
        let (paths, settings, downloader) = cancel_setup(&root);
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(false);
        let mut ignore = |_step: CreateStep| {};
        let mut new = new_project("old", Template::Existing, node_choice());
        new.folder = root.join("www").join("old");
        std::fs::create_dir_all(&new.folder).unwrap();
        std::fs::write(
            new.folder.join("package.json"),
            r#"{"engines":{"node":">=99.0.0"}}"#,
        )
        .unwrap();
        let existing = build(&new).unwrap();
        creator
            .create(&existing, ViteFlavour::React, &mut ignore, &cancel)
            .unwrap();
        assert!(
            root.join("data")
                .join("projects")
                .join("old")
                .join("project.json")
                .is_file()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_create_is_not_cleaned_up_when_cancel_comes_after_it() {
        let root = std::env::temp_dir().join(format!(
            "pendevo-create-fail-then-cancel-{}",
            std::process::id()
        ));
        let (paths, settings, downloader) = cancel_setup(&root);
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(false);
        let mut ignore = |_step: CreateStep| {};
        let mut new = new_project("landing", Template::Blank, node_choice());
        new.folder = root.join("www").join("landing");
        std::fs::create_dir_all(&new.folder).unwrap();
        std::fs::write(new.folder.join("mine.txt"), "keep").unwrap();
        let blank = build(&new).unwrap();
        let result = creator.create(&blank, ViteFlavour::React, &mut ignore, &cancel);
        cancel.store(true, Ordering::SeqCst);
        let error = result.unwrap_err();
        assert!(matches!(error, TemplateError::FolderNotEmpty { .. }));
        assert!(!error.is_cancelled());
        assert!(new.folder.join("mine.txt").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A step that fails while Cancel is already pressed is still a failure: the create reads
    /// the error, not the cancel flag, and touches no file.
    #[test]
    fn a_failure_while_cancel_is_pressed_stays_a_failure() {
        let root = std::env::temp_dir().join(format!(
            "pendevo-create-fail-while-cancel-{}",
            std::process::id()
        ));
        let (paths, settings, downloader) = cancel_setup(&root);
        let creator = Creator {
            task: 0,
            paths: &paths,
            settings: &settings,
            downloader: &downloader,
            clock: Arc::new(crate::power::SleepAwareClock::new()),
        };
        let cancel = AtomicBool::new(true);
        let mut ignore = |_step: CreateStep| {};
        let mut new = new_project("landing", Template::Blank, node_choice());
        new.folder = root.join("www").join("landing");
        std::fs::create_dir_all(&new.folder).unwrap();
        std::fs::write(new.folder.join("mine.txt"), "keep").unwrap();
        let blank = build(&new).unwrap();
        let error = creator
            .create(&blank, ViteFlavour::React, &mut ignore, &cancel)
            .unwrap_err();
        assert!(
            matches!(error, TemplateError::FolderNotEmpty { .. }),
            "{error}"
        );
        assert!(new.folder.join("mine.txt").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A cancelled create removes the parent folders it made on the way, when they are empty;
    /// a parent that existed before, or that got other files meanwhile, stays.
    #[test]
    fn a_cancelled_create_removes_the_parents_it_made() {
        let root =
            std::env::temp_dir().join(format!("pendevo-clean-up-parents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let folder = root.join("sites").join("client").join("shop");
        let mut start = FolderAtStart::default();
        create_folder(&folder, &mut start).unwrap();
        assert!(start.made);
        assert_eq!(
            start.parents_made,
            [root.join("sites").join("client"), root.join("sites")]
        );
        std::fs::write(folder.join("index.php"), "x").unwrap();
        assert_eq!(clean_up_folder(&folder, &start, 1, Duration::ZERO), None);
        assert!(!root.join("sites").exists(), "the parents it made stay");
        assert!(root.is_dir());

        // A parent that got another folder meanwhile stays.
        let mut start = FolderAtStart::default();
        create_folder(&folder, &mut start).unwrap();
        std::fs::create_dir_all(root.join("sites").join("blog")).unwrap();
        assert_eq!(clean_up_folder(&folder, &start, 1, Duration::ZERO), None);
        assert!(!root.join("sites").join("client").exists());
        assert!(root.join("sites").join("blog").is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A clean-up that cannot delete a held file names what is left, so the create can say
    /// the folder must be emptied before a new create.
    #[test]
    fn a_clean_up_that_gives_up_names_the_files_left() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder =
            std::env::temp_dir().join(format!("pendevo-clean-up-left-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("vendor")).unwrap();
        std::fs::write(folder.join("artisan"), "php").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(folder.join("artisan"))
            .unwrap();
        let start = FolderAtStart {
            made: false,
            was_empty: true,
            parents_made: Vec::new(),
        };
        let left = clean_up_folder(&folder, &start, 2, Duration::from_millis(10));
        assert_eq!(left.as_deref(), Some("artisan"));
        drop(held);
        assert_eq!(clean_up_folder(&folder, &start, 2, Duration::ZERO), None);
        assert!(folder.is_dir() && is_empty(&folder).unwrap());
        let error = TemplateError::LeftAfterCancel {
            folder: folder.clone(),
            left: "artisan".to_owned(),
        };
        assert!(error.is_cancelled());
        assert!(error.to_string().contains("Empty the folder"), "{error}");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
