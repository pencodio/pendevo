//! Terminals for a project (spec: "Terminals and the activate command"): which shell to
//! use, the activate scripts in `<data>\projects\<name>\`, and opening a console window in
//! the project folder with the project's environment.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::paths::Paths;
use crate::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};
use crate::project::{Project, Runtime, project_dir};
use crate::runtime::RunError;
use crate::runtime::env::Environment;
use crate::settings::{TerminalChoice, WebServerKind};

/// A shell PenDevo can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    /// PowerShell 7 (`pwsh.exe`).
    Pwsh,
    /// Windows PowerShell 5.1 (`powershell.exe`).
    WindowsPowershell,
    Cmd,
}

/// A shell and where its program is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub kind: ShellKind,
    pub program: PathBuf,
}

impl Shell {
    /// Returns the short name shown in Settings and in the ··· menu, such as "pwsh 7".
    pub fn label(&self) -> &'static str {
        match self.kind {
            ShellKind::Pwsh => "pwsh 7",
            ShellKind::WindowsPowershell => "PowerShell 5.1",
            ShellKind::Cmd => "cmd",
        }
    }

    /// Returns whether the shell loads `activate.cmd` (cmd) rather than `activate.ps1`.
    pub fn uses_cmd(&self) -> bool {
        self.kind == ShellKind::Cmd
    }
}

/// Finds `pwsh.exe` on `PATH`, then in `%ProgramFiles%\PowerShell\7`.
///
/// * `path` - the `PATH` value.
/// * `program_files` - the `%ProgramFiles%` folder.
///
/// Returns the program, or `None` when PowerShell 7 is not installed.
pub fn find_pwsh(path: Option<&OsStr>, program_files: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = path {
        for folder in std::env::split_paths(path) {
            let candidate = folder.join("pwsh.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let candidate = program_files?.join("PowerShell").join("7").join("pwsh.exe");
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Finds one shell on this machine.
///
/// * `kind` - the shell.
fn find(kind: ShellKind) -> Option<Shell> {
    let program = match kind {
        ShellKind::Pwsh => {
            let path = std::env::var_os("PATH");
            let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
            find_pwsh(path.as_deref(), program_files.as_deref())?
        }
        ShellKind::WindowsPowershell => {
            let program = crate::platform::windows::system_folder()
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe");
            if !program.is_file() {
                return None;
            }
            program
        }
        ShellKind::Cmd => crate::platform::windows::system_program("cmd.exe"),
    };
    Some(Shell { kind, program })
}

/// Returns the shell Auto uses: PowerShell 7, then Windows PowerShell, then cmd.
pub fn auto_shell() -> Shell {
    for kind in [ShellKind::Pwsh, ShellKind::WindowsPowershell] {
        if let Some(shell) = find(kind) {
            return shell;
        }
    }
    Shell {
        kind: ShellKind::Cmd,
        program: crate::platform::windows::system_program("cmd.exe"),
    }
}

/// Returns the shell for Settings → Terminal. A chosen shell that is missing falls back to
/// Auto, with a note that says so.
///
/// * `choice` - the setting.
///
/// Returns the shell and the note, if there is one.
pub fn pick_shell(choice: TerminalChoice) -> (Shell, Option<String>) {
    let wanted = match choice {
        TerminalChoice::Auto => return (auto_shell(), None),
        TerminalChoice::Pwsh => ShellKind::Pwsh,
        TerminalChoice::WindowsPowershell => ShellKind::WindowsPowershell,
        TerminalChoice::Cmd => ShellKind::Cmd,
    };
    if let Some(shell) = find(wanted) {
        return (shell, None);
    }
    let shell = auto_shell();
    let missing = Shell {
        kind: wanted,
        program: PathBuf::new(),
    };
    let note = format!(
        "{} was not found, so {} was opened instead.",
        missing.label(),
        shell.label()
    );
    (shell, Some(note))
}

/// Returns the line a terminal shows first: the project and its runtime versions.
///
/// * `project` - the project.
pub fn banner(project: &Project) -> String {
    let runtime = match &project.runtime {
        Runtime::Php(php) => {
            let server = match php.web_server.kind {
                WebServerKind::Apache => "Apache",
                WebServerKind::Nginx => "Nginx",
            };
            let mut text = format!("PHP {}, {server} {}", php.php, php.web_server.version);
            if let Some(node) = &php.node {
                text.push_str(&format!(", Node {node}"));
            }
            text
        }
        Runtime::Js(js) => {
            let engine = match js.engine {
                crate::project::JsEngine::Node => "Node",
                crate::project::JsEngine::Bun => "Bun",
            };
            format!("{engine} {}, port {}", js.version, js.app_port)
        }
    };
    format!("PenDevo: {} - {runtime}", project.name)
}

/// Lists the variables a project's environment adds or changes compared with PenDevo's own.
///
/// * `environment` - the project's environment.
/// * `base` - PenDevo's own environment.
///
/// Returns name and value pairs, sorted by name.
pub fn changed_variables(environment: &Environment, base: &Environment) -> Vec<(String, String)> {
    let mut list = Vec::new();
    for (name, value) in environment.to_list() {
        let name_text = name.to_string_lossy().to_string();
        if base.get(&name_text) == Some(value.as_os_str()) {
            continue;
        }
        list.push((name_text, value.to_string_lossy().to_string()));
    }
    list.sort();
    list
}

/// Returns the text of `activate.ps1`.
///
/// * `banner` - the first line it prints.
/// * `variables` - what it sets.
pub fn activate_ps1(banner: &str, variables: &[(String, String)]) -> String {
    let mut text = String::from("# Written by PenDevo. Load it with: . '<this file>'\r\n");
    for (name, value) in variables {
        text.push_str(&format!(
            "$env:{name} = '{}'\r\n",
            value.replace('\'', "''")
        ));
    }
    text.push_str(&format!(
        "Write-Host '{}' -ForegroundColor Cyan\r\n",
        banner.replace('\'', "''")
    ));
    text
}

/// Returns the text of `activate.cmd`.
///
/// * `banner` - the first line it prints.
/// * `variables` - what it sets.
pub fn activate_cmd(banner: &str, variables: &[(String, String)]) -> String {
    let mut text =
        String::from("@echo off\r\nrem Written by PenDevo. Load it with: call \"<this file>\"\r\n");
    for (name, value) in variables {
        text.push_str(&format!("set \"{name}={}\"\r\n", value.replace('%', "%%")));
    }
    text.push_str(&format!("echo {}\r\n", cmd_safe(banner)));
    text
}

/// Removes the characters `cmd.exe` treats as operators from a text it echoes.
///
/// * `text` - the text.
fn cmd_safe(text: &str) -> String {
    let mut cleaned = String::new();
    for character in text.chars() {
        if !matches!(character, '&' | '|' | '<' | '>' | '^' | '%' | '"') {
            cleaned.push(character);
        }
    }
    cleaned
}

/// Writes `activate.ps1` and `activate.cmd` into `<data>\projects\<name>\` (never into
/// the code folder).
///
/// * `paths` - the app folders.
/// * `project` - the project.
/// * `environment` - its terminal environment.
///
/// Returns the two files.
pub fn write_activate_scripts(
    paths: &Paths,
    project: &Project,
    environment: &Environment,
) -> Result<(PathBuf, PathBuf), RunError> {
    let folder = project_dir(paths.data(), &project.name);
    std::fs::create_dir_all(&folder).map_err(|source| RunError::Io {
        action: "create",
        path: folder.clone(),
        source,
    })?;
    let variables = changed_variables(environment, &Environment::from_system());
    let banner = banner(&project.with_versions(&paths.bin()));
    let ps1 = folder.join("activate.ps1");
    let cmd = folder.join("activate.cmd");
    // A byte order mark lets Windows PowerShell 5.1 read non-ASCII paths as UTF-8.
    let ps1_text = format!("\u{feff}{}", activate_ps1(&banner, &variables));
    for (path, text) in [(&ps1, ps1_text), (&cmd, activate_cmd(&banner, &variables))] {
        std::fs::write(path, text).map_err(|source| RunError::Io {
            action: "write",
            path: path.clone(),
            source,
        })?;
    }
    Ok((ps1, cmd))
}

/// Returns the shell's arguments: stay open after showing the banner.
///
/// * `shell` - the shell.
/// * `banner` - the first line it prints.
pub fn shell_arguments(shell: &Shell, banner: &str) -> CommandLine {
    if shell.uses_cmd() {
        return CommandLine::Raw(OsString::from(format!("/K echo {}", cmd_safe(banner))));
    }
    CommandLine::Arguments(vec![
        OsString::from("-NoLogo"),
        OsString::from("-NoExit"),
        OsString::from("-Command"),
        OsString::from(format!(
            "Write-Host '{}' -ForegroundColor Cyan",
            banner.replace('\'', "''")
        )),
    ])
}

/// What a shell needs to run one app process in its own window.
#[derive(Debug, Clone)]
pub struct WindowRun<'a> {
    /// The window title.
    pub title: &'a str,
    /// The command, as it would be typed in cmd.
    pub line: &'a str,
    /// The project folder.
    pub folder: &'a Path,
    /// Where the shell writes the command's exit code.
    pub exit_file: &'a Path,
    /// The shell stays open after the command ends.
    pub keep_open: bool,
}

/// Builds the shell's arguments for running an app process in its own window (spec: "Run in
/// a terminal window"). PowerShell gets the script as `-EncodedCommand`, so no quoting can
/// break it and the execution policy does not apply; the command itself runs through cmd,
/// as in the Logs mode. cmd gets a small batch file, written to `script_file`.
///
/// * `shell` - the shell.
/// * `run` - what to run.
/// * `script_file` - where the batch file for cmd goes (not used for PowerShell).
///
/// Returns the arguments, or the error of writing the batch file.
pub fn window_arguments(
    shell: &Shell,
    run: &WindowRun,
    script_file: &Path,
) -> std::io::Result<CommandLine> {
    if shell.uses_cmd() {
        std::fs::write(script_file, window_batch(run))?;
        let switch = if run.keep_open { "/K" } else { "/C" };
        return Ok(CommandLine::Raw(OsString::from(format!(
            "/D {switch} \"\"{}\"\"",
            script_file.display()
        ))));
    }
    let mut arguments = vec![OsString::from("-NoLogo")];
    if run.keep_open {
        arguments.push(OsString::from("-NoExit"));
    }
    arguments.push(OsString::from("-EncodedCommand"));
    arguments.push(OsString::from(encode_command(&window_script(run))));
    Ok(CommandLine::Arguments(arguments))
}

/// Returns the PowerShell script that runs an app process in its window.
///
/// * `run` - what to run.
pub fn window_script(run: &WindowRun) -> String {
    let quote = |text: &str| text.replace('\'', "''");
    let mut script = String::new();
    script.push_str(&format!(
        "$Host.UI.RawUI.WindowTitle = '{}'\n",
        quote(run.title)
    ));
    script.push_str(&format!(
        "Set-Location -LiteralPath '{}'\n",
        quote(&run.folder.to_string_lossy())
    ));
    // cmd.exe by its System32 path; --% passes the rest of the line to cmd as written.
    script.push_str(&format!(
        "& '{}' --% /D /S /C \"{}\"\n",
        quote(&crate::platform::windows::system_program("cmd.exe").to_string_lossy()),
        run.line
    ));
    script.push_str("$pendevoExit = $LASTEXITCODE\n");
    script.push_str(&format!(
        "Set-Content -LiteralPath '{}' -Value $pendevoExit\n",
        quote(&run.exit_file.to_string_lossy())
    ));
    if !run.keep_open {
        script.push_str("exit $pendevoExit\n");
    }
    script
}

/// Returns the batch file that runs an app process in a cmd window. It is written as UTF-8
/// and switches the console to UTF-8 first, so the title keeps its "·".
///
/// * `run` - what to run.
pub fn window_batch(run: &WindowRun) -> String {
    let mut text = String::from("@chcp 65001 >nul\r\n");
    text.push_str(&format!("@title {}\r\n", cmd_safe(run.title)));
    text.push_str(&format!("@cd /d \"{}\"\r\n", run.folder.display()));
    // call: a command that is itself a batch file (npm.cmd) returns here when it ends.
    text.push_str(&format!("@call {}\r\n", run.line));
    text.push_str(&format!(
        "@>\"{}\" echo %errorlevel%\r\n",
        run.exit_file.display()
    ));
    text
}

/// Encodes a script for PowerShell's `-EncodedCommand`: Base64 of its UTF-16LE bytes.
///
/// * `script` - the script.
pub fn encode_command(script: &str) -> String {
    let mut bytes = Vec::new();
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    base64(&bytes)
}

/// Encodes bytes as standard Base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(*chunk.get(1).unwrap_or(&0));
        let third = u32::from(*chunk.get(2).unwrap_or(&0));
        let group = (first << 16) | (second << 8) | third;
        let symbols = chunk.len() + 1;
        for index in 0..4 {
            if index < symbols {
                let value = (group >> (18 - 6 * index)) & 63;
                text.push(char::from(ALPHABET[value as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Opens a console window with the shell in the project folder and the project's
/// environment. The shell is started directly, never through `wt.exe`, and keeps running
/// when PenDevo closes.
///
/// * `shell` - the shell.
/// * `project` - the project.
/// * `environment` - its terminal environment.
///
/// Returns the shell's process ID.
pub fn open_terminal(
    shell: &Shell,
    project: &Project,
    environment: &Environment,
) -> std::io::Result<u32> {
    if !project.folder.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("the folder {} does not exist", project.folder.display()),
        ));
    }
    let job = Job::new_lasting()?;
    let request = SpawnRequest {
        program: shell.program.clone(),
        command_line: shell_arguments(shell, &banner(project)),
        working_dir: project.folder.clone(),
        environment: environment.to_list(),
        output_log: None,
        job: &job,
        window: Window::NewConsole,
    };
    let child = spawn(&request)?;
    Ok(child.pid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_known_answers() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // PowerShell's own example: "dir" as UTF-16LE.
        assert_eq!(encode_command("dir"), "ZABpAHIA");
    }

    #[test]
    fn the_window_script_runs_the_command_and_writes_its_exit_code() {
        let run = WindowRun {
            title: "PenDevo · it's · dev",
            line: "npm run dev -- --port 3004",
            folder: Path::new("D:\\www\\shop"),
            exit_file: Path::new("D:\\data\\run\\shop\\dev.exit"),
            keep_open: false,
        };
        let script = window_script(&run);
        assert!(script.contains("WindowTitle = 'PenDevo · it''s · dev'"));
        let cmd = crate::platform::windows::system_program("cmd.exe");
        assert!(script.contains(&format!(
            "& '{}' --% /D /S /C \"npm run dev -- --port 3004\"",
            cmd.display()
        )));
        assert!(script.contains("Set-Content -LiteralPath 'D:\\data\\run\\shop\\dev.exit'"));
        assert!(script.ends_with("exit $pendevoExit\n"));
        let batch = window_batch(&run);
        assert!(batch.contains("@call npm run dev -- --port 3004\r\n"));
        assert!(batch.contains("@>\"D:\\data\\run\\shop\\dev.exit\" echo %errorlevel%"));
    }

    #[test]
    fn scripts_quote_values_for_their_shell() {
        let variables = vec![
            ("PATH".to_owned(), "D:\\bin\\node;C:\\it's".to_owned()),
            ("TOKEN".to_owned(), "50%".to_owned()),
        ];
        let ps1 = activate_ps1("PenDevo: shop", &variables);
        assert!(ps1.contains("$env:PATH = 'D:\\bin\\node;C:\\it''s'"));
        let cmd = activate_cmd("PenDevo: shop & co", &variables);
        assert!(cmd.contains("set \"TOKEN=50%%\""));
        assert!(cmd.contains("echo PenDevo: shop  co"));
    }

    #[test]
    fn only_changed_variables_are_written() {
        let mut base = Environment::default();
        base.set("Path", "C:\\Windows");
        base.set("TEMP", "C:\\Temp");
        let mut project = base.clone();
        project.prepend_path(&[PathBuf::from("D:\\php")]);
        project.set("PORT", "8080");
        let changed = changed_variables(&project, &base);
        assert_eq!(
            changed,
            vec![
                ("PORT".to_owned(), "8080".to_owned()),
                ("Path".to_owned(), "D:\\php;C:\\Windows".to_owned()),
            ]
        );
    }

    #[test]
    fn cmd_is_always_found() {
        let (shell, note) = pick_shell(TerminalChoice::Cmd);
        assert_eq!(shell.kind, ShellKind::Cmd);
        assert!(note.is_none());
        assert!(!auto_shell().label().is_empty());
    }
}
