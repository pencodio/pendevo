//! Milestone 31 for real: the newest Git for Windows from the built-in catalog installs from
//! its `.tar.bz2` without the parts PenDevo leaves out, its `git`, Git Bash, `less` and `ssh`
//! run, PenDevo recognises the build, a Terminal PATH slot gives a new terminal (the system
//! PATH, then the user PATH) PenDevo's `git` before any other Git on the user PATH, and a
//! project's terminal gets it too.
//!
//! The Terminal PATH test changes the real user PATH and puts it back at the end, also when it
//! fails. Git is downloaded once into `target\tmp\real-config`. Nothing reads or writes the
//! user's `~/.gitconfig`: the commands run with `HOME` in a test folder. Run with
//! `cargo test -p pendevo-core --test all real_git:: -- --ignored --nocapture --test-threads=1`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pendevo_core::builds::detect::{Detector, Health, SystemDetector};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{
    CommandLine, Job, PathScope, SpawnRequest, Window, read_path_value, spawn,
};
use pendevo_core::ports::Port;
use pendevo_core::project::{
    Behaviour, Commands, JsEngine, JsRuntime, NodeOptions, PhpOverrides, Project, ProjectId,
    Runtime, Template,
};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::settings::PhpSettings;
use pendevo_core::terminal_path::{PathSlot, point_slot, slot_folder};

use crate::common::{release, run_program, setup};
use crate::real_terminal_path::{
    RestoreUserPath, assert_pendevo_wins, in_new_terminal, sync_user_path,
};

/// Runs one of the Git build's programs with `HOME` in the test folder.
///
/// * `program` - the program.
/// * `arguments` - its arguments.
/// * `work` - the working folder, also `HOME`.
fn run_in(program: &Path, arguments: &[&str], work: &Path) -> (u32, String) {
    let home = work.display().to_string();
    let (code, output) = run_program(
        program,
        arguments,
        work,
        &[("HOME", &home)],
        Duration::from_secs(60),
    );
    println!(
        "> {} {}\n{}",
        program.display(),
        arguments.join(" "),
        output.trim_end()
    );
    (code, output)
}

/// A Node.js project with nothing else, for its terminal environment.
fn node_project(folder: &Path, version: &str) -> Project {
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name: ProjectId::new("real-git").unwrap(),
        folder: folder.to_path_buf(),
        web_root: String::new(),
        domain: "real-git.localhost".to_owned(),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: version.to_owned(),
            app_port: Port(13031),
        }),
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment: Default::default(),
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    }
}

/// Installs the newest Git of the built-in catalog (once) and returns the app folders and the
/// build folder.
fn installed_git() -> (Paths, PathBuf, String) {
    let catalog = Catalog::built_in().unwrap();
    let git = release(&catalog, ComponentKind::Git, "");
    let started = Instant::now();
    let setup = setup(&[(ComponentKind::Git, ""), (ComponentKind::Node, "24.")]);
    println!(
        "Git {} ready in {:.0} s",
        git.version,
        started.elapsed().as_secs_f32()
    );
    let folder = component_dir(&setup.paths.bin(), ComponentKind::Git, &git.version);
    (setup.paths, folder, git.version)
}

#[test]
#[ignore = "downloads Git for Windows (about 200 MB)"]
fn the_newest_git_installs_and_runs() {
    let (paths, folder, version) = installed_git();
    println!("installed in {}", folder.display());
    for file in [
        "cmd\\git.exe",
        "bin\\bash.exe",
        "usr\\bin\\less.exe",
        "usr\\bin\\ssh.exe",
    ] {
        assert!(folder.join(file).is_file(), "{file} is missing");
    }
    for core in ["mingw64", "ucrt64"] {
        let git_core = folder.join(core).join("libexec").join("git-core");
        let Ok(entries) = std::fs::read_dir(&git_core) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            assert!(
                !name.starts_with("libllvm-") && !name.starts_with("rustc_driver-"),
                "{name} was installed"
            );
        }
    }

    let work = paths.run().join("real-git");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let git = folder.join("cmd").join("git.exe");
    let (code, output) = run_in(&git, &["--version"], &work);
    assert_eq!(code, 0);
    let windows_release = match version.split('.').nth(3) {
        Some(number) => number.to_owned(),
        None => "1".to_owned(),
    };
    let git_version: Vec<&str> = version.split('.').take(3).collect();
    assert!(
        output.contains(&format!(
            "git version {}.windows.{windows_release}",
            git_version.join(".")
        )),
        "{output}"
    );

    // The HTML manual is installed where `git help` looks for it.
    let (code, output) = run_in(&git, &["help", "-a"], &work);
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("commit"), "{output}");
    let (code, output) = run_in(&git, &["--html-path"], &work);
    assert_eq!(code, 0);
    let html_path = output.trim();
    let html_folder = if html_path.starts_with('/') {
        // An MSYS path such as /ucrt64/share/doc/git-doc, relative to the build folder.
        folder.join(html_path.trim_start_matches('/').replace('/', "\\"))
    } else {
        PathBuf::from(html_path)
    };
    let page = html_folder.join("git-commit.html");
    assert!(page.is_file(), "{} is missing", page.display());

    // Real work in a fresh repository: the identity is given on the command line.
    let repository = work.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    let repository_text = repository.display().to_string();
    let (code, _) = run_in(&git, &["init", "-q", &repository_text], &work);
    assert_eq!(code, 0);
    std::fs::write(repository.join("readme.txt"), "hello\n").unwrap();
    let (code, _) = run_in(&git, &["-C", &repository_text, "add", "readme.txt"], &work);
    assert_eq!(code, 0);
    let (code, output) = run_in(
        &git,
        &[
            "-C",
            &repository_text,
            "-c",
            "user.name=PenDevo Test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "-q",
            "-m",
            "first",
        ],
        &work,
    );
    assert_eq!(code, 0, "{output}");
    let (code, output) = run_in(
        &git,
        &["-C", &repository_text, "log", "--format=%s by %an"],
        &work,
    );
    assert_eq!(code, 0);
    assert_eq!(output.trim(), "first by PenDevo Test");
    assert!(
        !work.join(".gitconfig").exists(),
        "nothing wrote a .gitconfig"
    );

    // Git Bash, with process substitution: it needs /dev/fd, which the MSYS runtime makes itself
    // (the tar's symbolic link to it is left out). MSYS programs cannot write to the append-only
    // log a hidden test process gets, so the script writes its own file.
    let bash = folder.join("bin").join("bash.exe");
    let (code, _) = run_in(
        &bash,
        &[
            "-c",
            "{ cat <(echo from-bash) && less --version | head -n 1 && ssh -V; } > bash-check.txt 2>&1",
        ],
        &work,
    );
    let output = std::fs::read_to_string(work.join("bash-check.txt")).unwrap_or_default();
    println!("{}", output.trim_end());
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("from-bash"), "{output}");
    assert!(output.contains("less "), "{output}");
    assert!(output.contains("OpenSSH"), "{output}");

    // PenDevo recognises the build when it scans bin.
    let detector = SystemDetector { work_dir: work };
    let detection = detector.detect(ComponentKind::Git, &folder, None);
    assert_eq!(detection.health, Health::Ready);
    assert_eq!(detection.version.as_deref(), Some(version.as_str()));
}

#[test]
#[ignore = "changes the real user PATH and downloads Git for Windows (about 200 MB)"]
fn new_terminals_and_project_terminals_run_pendevos_git() {
    let (paths, folder, version) = installed_git();
    let work = paths.run().join("real-git-terminal");
    std::fs::create_dir_all(&work).unwrap();
    let php = PhpSettings::default();
    let original = read_path_value(PathScope::User).unwrap();
    let _restore = RestoreUserPath { original };

    point_slot(&paths, PathSlot::Git, Some(&folder), &php).unwrap();
    sync_user_path(&paths, true);
    assert_pendevo_wins(&paths, PathSlot::Git, &work);
    let windows_release = version.split('.').nth(3).unwrap_or("1").to_owned();
    let (code, output) = in_new_terminal("git --version", &work);
    assert_eq!(code, 0);
    assert!(
        output.contains(&format!(".windows.{windows_release}")),
        "{output}"
    );
    for command in ["gitk", "git-gui", "scalar"] {
        let (code, output) = in_new_terminal(&format!("where {command}"), &work);
        assert_eq!(code, 0, "{command}: {output}");
    }
    // Only cmd is on PATH: the Unix tools of usr\bin never hide Windows' own.
    let (_, output) = in_new_terminal("where find", &work);
    let ours = slot_folder(&paths, PathSlot::Git)
        .display()
        .to_string()
        .to_lowercase();
    assert!(
        !output.to_lowercase().contains(&ours),
        "find comes from PenDevo's Git: {output}"
    );

    // A project's terminal gets the newest Git first on PATH, whatever the user PATH says.
    let catalog = Catalog::built_in().unwrap();
    let node = release(&catalog, ComponentKind::Node, "24.");
    let project_folder = work.join("project");
    std::fs::create_dir_all(&project_folder).unwrap();
    let project = node_project(&project_folder, &node.version);
    let settings = pendevo_core::settings::Settings::default();
    let environment = ProjectRunner::terminal_environment(&paths, &settings, &project).unwrap();
    let path = environment
        .get("PATH")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let first = path.split(';').next().unwrap_or_default().to_owned();
    assert!(
        first.eq_ignore_ascii_case(&folder.join("cmd").display().to_string()),
        "the project terminal's PATH starts with {first}"
    );
    let job = Job::new().unwrap();
    let log = work.join("project-terminal.log");
    let _ = std::fs::remove_file(&log);
    let mut variables = environment.to_list();
    variables.retain(|(name, _)| !name.eq_ignore_ascii_case("HOME"));
    variables.push((OsString::from("HOME"), work.into_os_string()));
    let system_root = std::env::var_os("SystemRoot").unwrap();
    let child = spawn(&SpawnRequest {
        program: PathBuf::from(system_root).join("System32").join("cmd.exe"),
        command_line: CommandLine::Arguments(vec![
            OsString::from("/d"),
            OsString::from("/c"),
            OsString::from("git --version"),
        ]),
        working_dir: project_folder,
        environment: variables,
        output_log: Some(log.clone()),
        job: &job,
        window: Window::Hidden,
    })
    .unwrap();
    let code = child.wait(Some(Duration::from_secs(60))).unwrap();
    let output = std::fs::read_to_string(&log).unwrap_or_default();
    println!("> git --version (project terminal)\n{}", output.trim_end());
    assert_eq!(code, Some(0));
    assert!(
        output.contains(&format!(".windows.{windows_release}")),
        "{output}"
    );

    point_slot(&paths, PathSlot::Git, None, &php).unwrap();
    sync_user_path(&paths, false);
    assert!(!slot_folder(&paths, PathSlot::Git).exists());
}
