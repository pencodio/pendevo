//! Roadmap 22.3 for real: `pendevo exec` and the `php` and `composer` shortcuts run the
//! project's own builds with the environment of its terminal, in the current folder when it is
//! inside the project, and pass the exit code back. Uses the PHP, Nginx and Composer builds
//! already in `target\tmp\real-config` (left there by the other real tests) and skips with a
//! message when they are missing. Run with
//! `cargo test -p pendevo-core --test all real_exec:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use pendevo_core::builds::newest_build;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::ConsoleOutput;
use pendevo_core::project::Project;
use pendevo_core::runtime::exec::{ExecCommand, Tool, prepare_from_data, run};

use crate::common::root;

/// The test project's name.
const PROJECT: &str = "exec-cli";

/// Runs a command for the test project the way `pendevo` does, with its output in a file.
///
/// * `paths` - the app folders.
/// * `current` - the current folder.
/// * `command` - what to run.
///
/// Returns the exit code and the output.
fn exec(paths: &Paths, current: &Path, command: &ExecCommand) -> (u32, String) {
    let prepared = prepare_from_data(paths, None, Some(current), command).unwrap();
    let log = root().join(format!("{PROJECT}-exec.log"));
    let _ = std::fs::remove_file(&log);
    let code = run(&prepared, ConsoleOutput::File(&log)).unwrap();
    let output = std::fs::read_to_string(&log).unwrap_or_default();
    println!(
        "> {:?} in {} (exit {code})\n{}",
        command,
        prepared.working_dir.display(),
        output.trim_end()
    );
    (code, output)
}

fn tool(tool: Tool, arguments: &[&str]) -> ExecCommand {
    ExecCommand::Tool {
        tool,
        arguments: arguments.iter().map(OsString::from).collect(),
    }
}

fn program(words: &[&str]) -> ExecCommand {
    ExecCommand::Program {
        program: OsString::from(words[0]),
        arguments: words[1..].iter().map(OsString::from).collect(),
    }
}

#[test]
#[ignore = "real builds: run with --ignored"]
fn exec_runs_the_project_php_and_composer() {
    let paths = Paths::at(&root());
    let bin = paths.bin();
    let builds = (
        newest_build(&bin, ComponentKind::Php),
        newest_build(&bin, ComponentKind::Nginx),
        newest_build(&bin, ComponentKind::Composer),
    );
    let (Some(php), Some(nginx), Some(composer)) = builds else {
        println!(
            "SKIPPED: no PHP, Nginx or Composer build in {}. Run real_services:: first to \
             install them.",
            bin.display()
        );
        return;
    };
    println!(
        "PHP {} ({}), Nginx {}, Composer {}",
        php.manifest.version,
        php.folder.display(),
        nginx.manifest.version,
        composer.manifest.version
    );

    let folder = root().join("www").join(PROJECT);
    let inside = folder.join("src");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::write(
        folder.join("args.cmd"),
        "@php -r \"echo json_encode(array_slice($argv, 1));\" %*\r\n",
    )
    .unwrap();
    let project: Project = serde_json::from_value(serde_json::json!({
        "name": PROJECT,
        "folder": folder,
        "domain": format!("{PROJECT}.localhost"),
        "aliases": [],
        "template": "blank",
        "runtime": {
            "kind": "php",
            "php": php.manifest.id,
            "web_server": { "kind": "nginx", "version": nginx.manifest.id },
            "backend_port": 18990,
            "fastcgi_port": 19990,
            "workers": 1
        },
        "environment": { "EXEC_CLI_CHECK": "from the Environment tab" }
    }))
    .unwrap();
    pendevo_core::project::save(paths.data(), &project).unwrap();

    // php -v runs the project's PHP.
    let (code, output) = exec(&paths, &inside, &tool(Tool::Php, &["-v"]));
    assert_eq!(code, 0, "{output}");
    assert!(
        output.contains(&format!("PHP {}", php.manifest.version)),
        "{output}"
    );

    // The terminal's environment and the current folder inside the project.
    let script = "echo getenv('PHPRC'), '|', getcwd(), '|', php_ini_loaded_file(), '|', \
                  getenv('EXEC_CLI_CHECK');";
    let (code, output) = exec(&paths, &inside, &tool(Tool::Php, &["-r", script]));
    assert_eq!(code, 0, "{output}");
    let parts: Vec<&str> = output.trim().split('|').collect();
    let etc = paths.project_etc(PROJECT);
    assert_eq!(PathBuf::from(parts[0]), etc, "{output}");
    assert_eq!(PathBuf::from(parts[1]), inside, "{output}");
    assert_eq!(PathBuf::from(parts[2]), etc.join("php.ini"), "{output}");
    assert_eq!(parts[3], "from the Environment tab", "{output}");

    // Outside the project, the project folder is used.
    let (_, output) = exec_named(&paths, &root(), &tool(Tool::Php, &["-r", "echo getcwd();"]));
    assert_eq!(PathBuf::from(output.trim()), folder, "{output}");

    // The exit code comes back.
    let (code, _) = exec(&paths, &inside, &tool(Tool::Php, &["-r", "exit(7);"]));
    assert_eq!(code, 7);

    // composer -V on the project's PHP.
    let (code, output) = exec(&paths, &folder, &tool(Tool::Composer, &["-V", "--no-ansi"]));
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("Composer version"), "{output}");
    assert!(
        output.contains(&format!("PHP version {}", php.manifest.version)),
        "{output}"
    );

    // exec finds programs on the project's PATH: php, and the composer.cmd of its terminal.
    let (code, output) = exec(
        &paths,
        &inside,
        &program(&["php", "-r", "echo PHP_VERSION;"]),
    );
    assert_eq!(code, 0, "{output}");
    assert_eq!(output.trim(), php.manifest.version);
    let (code, output) = exec(&paths, &inside, &program(&["composer", "-V", "--no-ansi"]));
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("Composer version"), "{output}");

    // A batch file gets its arguments unchanged, cmd's special characters included.
    let (code, output) = exec(
        &paths,
        &folder,
        &program(&[".\\args.cmd", "a&b|c", "50%", "two words", "say \"hi\""]),
    );
    assert_eq!(code, 0, "{output}");
    assert_eq!(
        output.trim(),
        r#"["a&b|c","50%","two words","say \"hi\""]"#,
        "{output}"
    );
}

/// Runs a command for the test project named with `--project`, from any folder.
///
/// * `paths` - the app folders.
/// * `current` - the current folder, outside the project.
/// * `command` - what to run.
///
/// Returns the exit code and the output.
fn exec_named(paths: &Paths, current: &Path, command: &ExecCommand) -> (u32, String) {
    let prepared = prepare_from_data(paths, Some(PROJECT), Some(current), command).unwrap();
    let log = root().join(format!("{PROJECT}-exec-named.log"));
    let _ = std::fs::remove_file(&log);
    let code = run(&prepared, ConsoleOutput::File(&log)).unwrap();
    (code, std::fs::read_to_string(&log).unwrap_or_default())
}
