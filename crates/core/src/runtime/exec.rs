//! `pendevo exec` and its `php`, `composer`, `npm` and `node` shortcuts (roadmap 22.3): run
//! a command in a project's own environment, exactly as the project's terminal gets it, in the
//! console the command was typed in. Nothing here needs the running app: the project and the
//! settings are read from the data folder.
//!
//! The program is always resolved to a full path here (spec: "Process creation on Windows"):
//! a shortcut to the project's own build, any other command against the project's `PATH`.
//! Batch files (`npm.cmd`) run through `cmd.exe` with every argument quoted for it.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::catalog::ComponentKind;
use crate::catalog::install::component_dir;
use crate::paths::Paths;
use crate::platform::windows::{CommandLine, ConsoleOutput, ConsoleRequest, run_in_console};
use crate::project::{JsEngine, Project, Runtime};
use crate::runtime::env::Environment;
use crate::runtime::oneshot::cmd_exe;
use crate::runtime::project::{ProjectRunner, composer_command};
use crate::settings::Settings;

/// The extensions of programs `exec` can start, in the order Windows tries them when
/// `PATHEXT` does not say otherwise.
const RUNNABLE: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

/// A project tool with a shortcut command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Php,
    Composer,
    Npm,
    Node,
}

impl Tool {
    /// Every tool, in the order `pendevo help` lists them.
    pub const ALL: [Tool; 4] = [Tool::Php, Tool::Composer, Tool::Npm, Tool::Node];

    /// Returns the tool's command word: `php`, `composer`, `npm` or `node`.
    pub fn word(self) -> &'static str {
        match self {
            Tool::Php => "php",
            Tool::Composer => "composer",
            Tool::Npm => "npm",
            Tool::Node => "node",
        }
    }

    /// Finds the tool of a command word.
    ///
    /// * `word` - the word, in any case.
    ///
    /// Returns the tool, or `None` for another word.
    pub fn from_word(word: &str) -> Option<Tool> {
        Tool::ALL
            .into_iter()
            .find(|tool| tool.word().eq_ignore_ascii_case(word))
    }
}

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecCommand {
    /// A tool of the project (`pendevo php -v`).
    Tool {
        tool: Tool,
        arguments: Vec<OsString>,
    },
    /// Any program on the project's `PATH` (`pendevo exec -- git status`).
    Program {
        program: OsString,
        arguments: Vec<OsString>,
    },
}

/// Why a command cannot run. Each message says what to do next.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExecError {
    /// No project has the name, or no project holds the current folder.
    #[error("{0}")]
    ProjectNotFound(String),
    /// The project has no build of the tool asked for.
    #[error("{0}")]
    NoBuild(String),
    /// The program is not on the project's `PATH`.
    #[error("{0}")]
    ProgramNotFound(String),
    /// The settings, the project's environment or an argument is not usable.
    #[error("{0}")]
    Failed(String),
}

/// A command ready to run: the full program path, its arguments, folder and environment.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// The project it runs for.
    pub project: String,
    /// Full path of the program; `cmd.exe` for a batch file.
    pub program: PathBuf,
    pub command_line: CommandLine,
    pub working_dir: PathBuf,
    /// The project's terminal environment.
    pub environment: Environment,
}

/// Reads the settings and projects from the data folder and prepares a command for a
/// project.
///
/// * `paths` - the app folders, as the app finds them.
/// * `project` - the project name, or `None` for the project of `current`.
/// * `current` - the current folder.
/// * `command` - what to run.
///
/// Returns the prepared command, or why it cannot run.
pub fn prepare_from_data(
    paths: &Paths,
    project: Option<&str>,
    current: Option<&Path>,
    command: &ExecCommand,
) -> Result<Prepared, ExecError> {
    let settings = Settings::load(paths.data()).map_err(|error| {
        ExecError::Failed(format!(
            "Cannot read PenDevo's settings in {}: {error}. Open PenDevo to fix them.",
            paths.data().display()
        ))
    })?;
    let (projects, _) = crate::project::load_all(paths.data());
    let picked = pick_project(&projects, project, current)?;
    prepare(paths, &settings, picked, command, current)
}

/// Finds the project a command runs for: the one named, or the innermost one whose folder
/// holds the current folder.
///
/// * `projects` - the saved projects.
/// * `name` - the name given with `--project`, if any.
/// * `current` - the current folder.
///
/// Returns the project, or a not-found error that says what to do.
pub fn pick_project<'a>(
    projects: &'a [Project],
    name: Option<&str>,
    current: Option<&Path>,
) -> Result<&'a Project, ExecError> {
    if let Some(name) = name {
        return projects
            .iter()
            .find(|project| project.name.as_str().eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                ExecError::ProjectNotFound(format!(
                    "There is no project named {name}. Run `pendevo list` to see the projects."
                ))
            });
    }
    let Some(current) = current else {
        return Err(ExecError::ProjectNotFound(
            "Cannot read the current folder. Name the project with --project (`pendevo list` \
             shows them)."
                .to_owned(),
        ));
    };
    let folders = projects
        .iter()
        .map(|project| (project.folder.as_path(), project));
    crate::command_pipe::answers::innermost_holder(folders, current).ok_or_else(|| {
        ExecError::ProjectNotFound(format!(
            "No PenDevo project holds {}. Run the command inside a project folder, or name the \
             project with --project (`pendevo list` shows them).",
            current.display()
        ))
    })
}

/// Returns the folder a command runs in: the current folder when it lies inside the project
/// folder, otherwise the project folder.
///
/// * `project` - the project.
/// * `current` - the current folder.
pub fn working_folder(project: &Project, current: Option<&Path>) -> PathBuf {
    match current {
        Some(current) if crate::paths::is_inside(current, &project.folder) => current.to_path_buf(),
        _ => project.folder.clone(),
    }
}

/// Prepares a command for a project: the project's terminal environment (the same one Open
/// terminal here builds, which also writes its `php.ini`), the program resolved to a full
/// path, and the folder.
///
/// * `paths` - the app folders.
/// * `settings` - the app settings.
/// * `project` - the project.
/// * `command` - what to run.
/// * `current` - the current folder.
///
/// Returns the prepared command, or why it cannot run.
pub fn prepare(
    paths: &Paths,
    settings: &Settings,
    project: &Project,
    command: &ExecCommand,
    current: Option<&Path>,
) -> Result<Prepared, ExecError> {
    // The tool is checked first, so a missing build is named before anything is written.
    let tool_start = match command {
        ExecCommand::Tool { tool, .. } => Some(tool_program(paths, project, *tool)?),
        ExecCommand::Program { .. } => None,
    };
    let environment =
        ProjectRunner::terminal_environment(paths, settings, project).map_err(|error| {
            ExecError::Failed(format!(
                "Cannot prepare the environment of {}: {error}. Open the project in PenDevo to \
                 check its settings, then run the command again.",
                project.name
            ))
        })?;
    let working_dir = working_folder(project, current);
    if !working_dir.is_dir() {
        return Err(ExecError::Failed(format!(
            "The folder of {}, {}, does not exist. Fix the folder in PenDevo, then run the \
             command again.",
            project.name,
            working_dir.display()
        )));
    }
    let (program, arguments) = match (command, tool_start) {
        (ExecCommand::Tool { arguments, .. }, Some((program, mut leading))) => {
            leading.extend(arguments.iter().cloned());
            (program, leading)
        }
        (ExecCommand::Program { program, arguments }, _) => {
            let found = find_program(program, &environment, &working_dir).ok_or_else(|| {
                ExecError::ProgramNotFound(format!(
                    "{} was not found on the PATH of {}. Install it, or give its full path.",
                    program.to_string_lossy(),
                    project.name
                ))
            })?;
            (found, arguments.clone())
        }
        (ExecCommand::Tool { .. }, None) => {
            return Err(ExecError::Failed(
                "No program to run. Name one, such as `pendevo exec -- php -v`.".to_owned(),
            ));
        }
    };
    let (program, command_line) = command_for(program, &arguments)?;
    Ok(Prepared {
        project: project.name.to_string(),
        program,
        command_line,
        working_dir,
        environment,
    })
}

/// Returns the build program of a tool and the arguments that come before the user's own.
///
/// * `paths` - the app folders.
/// * `project` - the project.
/// * `tool` - the tool.
///
/// Returns the program and leading arguments, or the error that says how to get the build.
pub fn tool_program(
    paths: &Paths,
    project: &Project,
    tool: Tool,
) -> Result<(PathBuf, Vec<OsString>), ExecError> {
    let name = &project.name;
    match tool {
        Tool::Php | Tool::Composer => {
            let Runtime::Php(php) = &project.runtime else {
                return Err(ExecError::NoBuild(format!(
                    "{name} is a {} project and has no PHP. Name a PHP project with --project \
                     (`pendevo list` shows them), or run another command with \
                     `pendevo exec -- <command>`.",
                    engine_name(project)
                )));
            };
            if tool == Tool::Php {
                let php_exe =
                    component_dir(&paths.bin(), ComponentKind::Php, &php.php).join("php.exe");
                return Ok((php_exe, Vec::new()));
            }
            composer_command(paths, project).ok_or_else(|| {
                ExecError::NoBuild(
                    "No Composer is installed. Install Composer on PenDevo's Components page, \
                     then run the command again."
                        .to_owned(),
                )
            })
        }
        Tool::Node | Tool::Npm => {
            let version = match &project.runtime {
                Runtime::Php(php) => php.node.clone().ok_or_else(|| {
                    ExecError::NoBuild(format!(
                        "{name} has no Node.js. Pick a Node.js version in the project's Runtime \
                         tab in PenDevo, then run the command again."
                    ))
                })?,
                Runtime::Js(js) => match js.engine {
                    JsEngine::Node => js.version.clone(),
                    JsEngine::Bun => {
                        return Err(ExecError::NoBuild(format!(
                            "{name} runs on Bun, not Node.js. Run `pendevo exec -- bun ...` \
                             instead, or switch the project to Node.js in its Runtime tab."
                        )));
                    }
                },
            };
            let folder = component_dir(&paths.bin(), ComponentKind::Node, &version);
            let found = program_in(&folder, OsStr::new(tool.word()), &default_extensions());
            let program = found.ok_or_else(|| {
                ExecError::NoBuild(format!(
                    "The Node.js build of {name} ({}) has no {}. Install that Node.js again on \
                     PenDevo's Components page, or pick another one in the project's Runtime tab.",
                    folder.display(),
                    tool.word()
                ))
            })?;
            Ok((program, Vec::new()))
        }
    }
}

/// Returns the name of a project's runtime for messages: PHP, Node.js or Bun.
///
/// * `project` - the project.
fn engine_name(project: &Project) -> &'static str {
    match &project.runtime {
        Runtime::Php(_) => "PHP",
        Runtime::Js(js) => match js.engine {
            JsEngine::Node => "Node.js",
            JsEngine::Bun => "Bun",
        },
    }
}

/// Finds a program as a terminal with this environment would: a name with a folder in it is
/// taken from the working folder (or as an absolute path), a bare name is looked for in each
/// `PATH` folder in order. Without an extension, the extensions of `PATHEXT` are tried. Only
/// `.com`, `.exe`, `.bat` and `.cmd` files are found; the working folder itself is not
/// searched for a bare name.
///
/// * `name` - the program as typed, such as `git` or `vendor\bin\phpunit.bat`.
/// * `environment` - the project's environment, for `PATH` and `PATHEXT`.
/// * `folder` - the working folder.
///
/// Returns the program's full path, or `None`.
pub fn find_program(name: &OsStr, environment: &Environment, folder: &Path) -> Option<PathBuf> {
    let extensions = extensions_of(environment);
    let text = name.to_string_lossy();
    let path = Path::new(name);
    if path.is_absolute() || text.contains(['\\', '/']) {
        let full = folder.join(path);
        let parent = full.parent()?.to_path_buf();
        let file = full.file_name()?.to_os_string();
        return program_in(&parent, &file, &extensions);
    }
    path_folders(environment)
        .iter()
        .find_map(|path_folder| program_in(path_folder, name, &extensions))
}

/// Looks for a program in one folder.
///
/// * `folder` - the folder.
/// * `name` - the file name, with or without its extension.
/// * `extensions` - the extensions to try for a name without one, lowercase with the dot.
///
/// Returns the file's full path, or `None`.
fn program_in(folder: &Path, name: &OsStr, extensions: &[String]) -> Option<PathBuf> {
    let lower = name.to_string_lossy().to_lowercase();
    if RUNNABLE.iter().any(|extension| lower.ends_with(extension)) {
        let candidate = folder.join(name);
        return candidate.is_file().then_some(candidate);
    }
    for extension in extensions {
        let mut file = name.to_os_string();
        file.push(extension);
        let candidate = folder.join(file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Returns the folders of an environment's `PATH`, in order, without empty entries and quotes.
///
/// * `environment` - the environment.
fn path_folders(environment: &Environment) -> Vec<PathBuf> {
    let Some(path) = environment.get("PATH") else {
        return Vec::new();
    };
    path.to_string_lossy()
        .split(';')
        .map(|entry| entry.trim().trim_matches('"'))
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Returns the extensions to try, in the order of the environment's `PATHEXT`, keeping only
/// those `exec` can start.
///
/// * `environment` - the environment.
fn extensions_of(environment: &Environment) -> Vec<String> {
    let Some(pathext) = environment.get("PATHEXT") else {
        return default_extensions();
    };
    let mut extensions: Vec<String> = Vec::new();
    for entry in pathext.to_string_lossy().split(';') {
        let extension = entry.trim().to_lowercase();
        if RUNNABLE.contains(&extension.as_str()) && !extensions.contains(&extension) {
            extensions.push(extension);
        }
    }
    if extensions.is_empty() {
        return default_extensions();
    }
    extensions
}

/// Returns [`RUNNABLE`] as owned strings.
fn default_extensions() -> Vec<String> {
    RUNNABLE
        .iter()
        .map(|extension| (*extension).to_owned())
        .collect()
}

/// Returns how to start a program: a batch file through `cmd.exe`, anything else directly
/// with its arguments passed as they are.
///
/// * `program` - the program's full path.
/// * `arguments` - its arguments.
///
/// Returns the program to start and its command line, or an error for an argument a batch
/// file cannot be given.
pub fn command_for(
    program: PathBuf,
    arguments: &[OsString],
) -> Result<(PathBuf, CommandLine), ExecError> {
    let lower = program.to_string_lossy().to_lowercase();
    if lower.ends_with(".bat") || lower.ends_with(".cmd") {
        let line = batch_line(&program, arguments)?;
        return Ok((cmd_exe(), CommandLine::Raw(line)));
    }
    Ok((program, CommandLine::Arguments(arguments.to_vec())))
}

/// Returns the `cmd.exe` arguments that run a batch file with arguments, each one quoted so
/// `cmd.exe` treats `&`, `|`, `<`, `>`, `^` and `%` in it as plain text.
///
/// * `script` - the batch file's full path.
/// * `arguments` - its arguments.
///
/// Returns the arguments after `cmd.exe`, or an error for an argument with a line break.
pub fn batch_line(script: &Path, arguments: &[OsString]) -> Result<OsString, ExecError> {
    let mut line = String::from("/D /V:OFF /S /C \"");
    line.push_str(&batch_argument(&script.to_string_lossy())?);
    for argument in arguments {
        line.push(' ');
        line.push_str(&batch_argument(&argument.to_string_lossy())?);
    }
    line.push('"');
    Ok(OsString::from(line))
}

/// Quotes one argument for a batch file run through `cmd.exe /S /C`: inside double quotes,
/// with `"` doubled, `%` written so `cmd.exe` does not expand it, and backslashes before a
/// quote doubled as programs that read the arguments expect.
///
/// * `argument` - the argument.
///
/// Returns the quoted argument, or an error for a line break or a NUL, which cannot pass.
fn batch_argument(argument: &str) -> Result<String, ExecError> {
    if argument.contains(['\r', '\n', '\0']) {
        return Err(ExecError::Failed(
            "An argument for a batch file (.cmd or .bat) cannot hold a line break. Put the text \
             in a file and pass the file instead."
                .to_owned(),
        ));
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for character in argument.chars() {
        match character {
            '\\' => {
                backslashes += 1;
                continue;
            }
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes * 2));
                quoted.push_str("\"\"");
            }
            '%' => {
                quoted.push_str(&"\\".repeat(backslashes));
                // `%cd:~,%` expands to nothing, so the `%` before it is never the start of
                // a variable.
                quoted.push_str("%%cd:~,%");
            }
            other => {
                quoted.push_str(&"\\".repeat(backslashes));
                quoted.push(other);
            }
        }
        backslashes = 0;
    }
    quoted.push_str(&"\\".repeat(backslashes * 2));
    quoted.push('"');
    Ok(quoted)
}

/// Runs a prepared command and waits for it: in this process's console, or with its output
/// in a file (tests). Ctrl+C reaches the command.
///
/// * `prepared` - the command.
/// * `output` - where its input and output go.
///
/// Returns the command's exit code, or the OS error that stopped it from starting.
pub fn run(prepared: &Prepared, output: ConsoleOutput) -> std::io::Result<u32> {
    run_in_console(&ConsoleRequest {
        program: prepared.program.clone(),
        command_line: prepared.command_line.clone(),
        working_dir: prepared.working_dir.clone(),
        environment: prepared.environment.to_list(),
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds::resolve::fake_build;
    use crate::ports::Port;
    use crate::project::tests::php_project;
    use crate::project::{JsEngine, JsRuntime};

    /// A fresh data folder for one test.
    ///
    /// * `name` - a name for the folder.
    fn fresh_paths(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("pendevo-exec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        paths.create_folders().unwrap();
        paths
    }

    fn js_project(name: &str, engine: JsEngine) -> Project {
        let mut project = php_project(name, 1, 2);
        project.runtime = Runtime::Js(JsRuntime {
            engine,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        project
    }

    fn os(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn batch_arguments_are_quoted_for_cmd() {
        let line = batch_line(
            Path::new("D:\\node\\npm.cmd"),
            &os(&["run", "dev", "a&b|c", "50%", "say \"hi\"", "C:\\dir\\", ""]),
        )
        .unwrap();
        assert_eq!(
            line.to_string_lossy(),
            "/D /V:OFF /S /C \"\"D:\\node\\npm.cmd\" \"run\" \"dev\" \"a&b|c\" \"50%%cd:~,%\" \
             \"say \"\"hi\"\"\" \"C:\\dir\\\\\" \"\"\""
        );
        assert!(matches!(
            batch_line(Path::new("x.cmd"), &os(&["one\ntwo"])),
            Err(ExecError::Failed(_))
        ));
        let (program, command_line) =
            command_for(PathBuf::from("D:\\tools\\npm.CMD"), &[]).unwrap();
        assert_eq!(program, cmd_exe());
        assert!(matches!(command_line, CommandLine::Raw(_)));
        let (program, command_line) =
            command_for(PathBuf::from("D:\\php\\php.exe"), &os(&["-v"])).unwrap();
        assert_eq!(program, PathBuf::from("D:\\php\\php.exe"));
        assert_eq!(command_line, CommandLine::Arguments(os(&["-v"])));
    }

    #[test]
    fn programs_are_found_on_the_project_path_in_order() {
        let paths = fresh_paths("find");
        let root = paths.root().to_path_buf();
        let first = root.join("first");
        let second = root.join("second");
        let work = root.join("work");
        for folder in [&first, &second, &work.join("bin")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(first.join("tool.cmd"), "").unwrap();
        std::fs::write(second.join("tool.exe"), "").unwrap();
        std::fs::write(second.join("both.exe"), "").unwrap();
        std::fs::write(second.join("both.cmd"), "").unwrap();
        std::fs::write(second.join("notes.txt"), "").unwrap();
        std::fs::write(work.join("bin").join("run.bat"), "").unwrap();
        let mut environment = Environment::default();
        environment.set(
            "Path",
            format!("{};\"{}\";;", first.display(), second.display()),
        );
        environment.set("PATHEXT", ".COM;.EXE;.BAT;.CMD;.VBS");

        let find = |name: &str, environment: &Environment| {
            find_program(OsStr::new(name), environment, &work)
        };
        // The first PATH folder wins, as in a terminal.
        assert_eq!(find("tool", &environment), Some(first.join("tool.cmd")));
        assert_eq!(
            find("tool.exe", &environment),
            Some(second.join("tool.exe"))
        );
        // Within a folder, PATHEXT decides.
        assert_eq!(find("both", &environment), Some(second.join("both.exe")));
        let mut cmd_first = environment.clone();
        cmd_first.set("PATHEXT", ".CMD;.EXE");
        assert_eq!(find("both", &cmd_first), Some(second.join("both.cmd")));
        // A name with a folder is taken from the working folder; nothing else is runnable.
        assert_eq!(
            find("bin\\run", &environment),
            Some(work.join("bin").join("run.bat"))
        );
        assert_eq!(find("notes", &environment), None);
        assert_eq!(find("notes.txt", &environment), None);
        assert_eq!(find("missing", &environment), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_current_folder_is_used_only_inside_the_project() {
        let project = php_project("shop", 1, 2);
        let inside = PathBuf::from("d:\\pendevo\\WWW\\shop\\public");
        assert_eq!(working_folder(&project, Some(&inside)), inside);
        assert_eq!(
            working_folder(&project, Some(Path::new("D:\\PenDevo\\www\\shop-two"))),
            project.folder
        );
        assert_eq!(working_folder(&project, None), project.folder);
    }

    #[test]
    fn the_project_is_named_or_found_from_the_folder() {
        let shop = php_project("shop", 1, 2);
        let mut admin = php_project("admin", 3, 4);
        admin.folder = shop.folder.join("admin");
        let projects = vec![shop, admin];
        let pick = |name: Option<&str>, folder: Option<&str>| {
            pick_project(&projects, name, folder.map(Path::new))
                .map(|project| project.name.to_string())
        };
        assert_eq!(pick(Some("SHOP"), None).unwrap(), "shop");
        assert_eq!(
            pick(None, Some("D:\\PenDevo\\www\\shop\\admin\\src")).unwrap(),
            "admin"
        );
        assert_eq!(pick(None, Some("D:\\PenDevo\\www\\shop")).unwrap(), "shop");
        let unknown = pick(Some("blog"), None).unwrap_err();
        assert!(
            unknown.to_string().contains("no project named blog"),
            "{unknown}"
        );
        let outside = pick(None, Some("D:\\other")).unwrap_err();
        assert!(matches!(outside, ExecError::ProjectNotFound(_)));
        assert!(outside.to_string().contains("--project"), "{outside}");
        assert!(matches!(
            pick(None, None),
            Err(ExecError::ProjectNotFound(_))
        ));
    }

    #[test]
    fn a_missing_tool_says_how_to_get_one() {
        let paths = fresh_paths("missing");
        let message = |project: &Project, tool: Tool| match tool_program(&paths, project, tool) {
            Err(ExecError::NoBuild(message)) => message,
            other => panic!("{other:?}"),
        };
        let node = js_project("site", JsEngine::Node);
        assert!(message(&node, Tool::Php).contains("site is a Node.js project and has no PHP"));
        assert!(message(&node, Tool::Composer).contains("has no PHP"));
        let bun = js_project("bunny", JsEngine::Bun);
        assert!(message(&bun, Tool::Npm).contains("runs on Bun, not Node.js"));
        assert!(message(&bun, Tool::Node).contains("pendevo exec -- bun"));
        let shop = php_project("shop", 1, 2);
        let text = message(&shop, Tool::Node);
        assert!(text.contains("shop has no Node.js"), "{text}");
        assert!(text.contains("Runtime tab"), "{text}");
        assert!(message(&shop, Tool::Composer).contains("No Composer is installed"));
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn tools_run_the_project_builds_in_the_terminal_environment() {
        let paths = fresh_paths("prepare");
        let bin = paths.bin();
        let php = fake_build(
            &bin,
            ComponentKind::Php,
            "php-8.4.28-nts-Win32-vs17-x64",
            "8.4.28",
        );
        std::fs::write(php.folder.join("php.exe"), "fake").unwrap();
        let nginx = fake_build(&bin, ComponentKind::Nginx, "nginx-1.30.8", "1.30.8");
        let node = fake_build(
            &bin,
            ComponentKind::Node,
            "node-v24.22.3-win-x64",
            "24.22.3",
        );
        std::fs::write(node.folder.join("npm.cmd"), "fake").unwrap();
        let composer = fake_build(&bin, ComponentKind::Composer, "composer-2.11.3", "2.11.3");
        std::fs::write(composer.folder.join("composer.phar"), "fake").unwrap();

        let mut project = php_project("shop", 1, 2);
        project.folder = paths.root().join("www").join("shop");
        std::fs::create_dir_all(project.folder.join("public")).unwrap();
        if let Runtime::Php(runtime) = &mut project.runtime {
            runtime.php = php.manifest.id.clone();
            runtime.web_server.version = nginx.manifest.id;
            runtime.node = Some(node.manifest.id);
        }
        let settings = Settings::default();
        let inside = project.folder.join("public");
        let tool = |tool: Tool, arguments: &[&str]| ExecCommand::Tool {
            tool,
            arguments: os(arguments),
        };

        let prepared = prepare(
            &paths,
            &settings,
            &project,
            &tool(Tool::Php, &["-v"]),
            Some(&inside),
        )
        .unwrap();
        assert_eq!(prepared.program, php.folder.join("php.exe"));
        assert_eq!(prepared.command_line, CommandLine::Arguments(os(&["-v"])));
        assert_eq!(prepared.working_dir, inside);
        // The very environment Open terminal here gets.
        let terminal = ProjectRunner::terminal_environment(&paths, &settings, &project).unwrap();
        assert_eq!(prepared.environment, terminal);
        assert!(prepared.environment.get("PHPRC").is_some());

        let prepared = prepare(
            &paths,
            &settings,
            &project,
            &tool(Tool::Composer, &["-V"]),
            None,
        )
        .unwrap();
        assert_eq!(prepared.program, php.folder.join("php.exe"));
        assert_eq!(prepared.working_dir, project.folder);
        let CommandLine::Arguments(arguments) = &prepared.command_line else {
            panic!("{:?}", prepared.command_line);
        };
        assert_eq!(arguments[0], "-c");
        assert!(arguments[1].to_string_lossy().ends_with("php.ini"));
        assert_eq!(
            arguments[2],
            composer.folder.join("composer.phar").into_os_string()
        );
        assert_eq!(arguments[3], "-V");

        let prepared = prepare(
            &paths,
            &settings,
            &project,
            &tool(Tool::Npm, &["run", "build"]),
            None,
        )
        .unwrap();
        assert_eq!(prepared.program, cmd_exe());
        let CommandLine::Raw(line) = &prepared.command_line else {
            panic!("{:?}", prepared.command_line);
        };
        let line = line.to_string_lossy();
        assert!(line.contains("npm.cmd\" \"run\" \"build\""), "{line}");

        // Any other program comes from the project's PATH: here the Node.js build's npm.
        let program = ExecCommand::Program {
            program: OsString::from("npm"),
            arguments: os(&["-v"]),
        };
        let prepared = prepare(&paths, &settings, &project, &program, None).unwrap();
        assert_eq!(prepared.program, cmd_exe());
        let missing = ExecCommand::Program {
            program: OsString::from("pendevo-no-such-program"),
            arguments: Vec::new(),
        };
        assert!(matches!(
            prepare(&paths, &settings, &project, &missing, None),
            Err(ExecError::ProgramNotFound(_))
        ));
        let _ = std::fs::remove_dir_all(paths.root());
    }
}
