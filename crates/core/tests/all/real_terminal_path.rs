//! Milestone 21 for real: the Terminal PATH slots point at real PHP, Node.js and Composer
//! builds, PenDevo's folders go on the real user PATH, and a new terminal (a `cmd.exe` with the
//! PATH Windows gives new terminals: the system PATH, then the user PATH) runs `php`, `node`,
//! `npm` and `composer` from them. Switching PHP changes `php -v` without another PATH edit,
//! and None for every slot gives the user PATH back as it was.
//!
//! A second test turns the PenDevo command row on through the engine (roadmap 22.4): a new
//! terminal runs `pendevo version` from the copy in `<data>\path\pendevo`, and turning the
//! row off takes the copy and the PATH entry away.
//!
//! The tests change the real user PATH and put it back at the end, also when they fail.
//! Components are downloaded once into `target\tmp\real-config`. Run with
//! `cargo test -p pendevo-core --test all real_terminal_path:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::path_variable;
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{
    CommandLine, Job, PathScope, PathValue, SpawnRequest, Window, broadcast_environment_change,
    expand_environment, read_path_value, spawn, write_user_path,
};
use pendevo_core::settings::PhpSettings;
use pendevo_core::terminal_path::{PathSlot, path_entries, point_slot, user_path_change};

use crate::common::wait_for_snapshot;
use crate::common::{release, setup};

/// Puts the user PATH back as it was when the test started, also after a failure.
pub struct RestoreUserPath {
    pub original: Option<PathValue>,
}

impl Drop for RestoreUserPath {
    fn drop(&mut self) {
        let value = self.original.clone().unwrap_or(PathValue {
            text: String::new(),
            expandable: true,
        });
        if let Err(error) = write_user_path(&value) {
            eprintln!("could not put the user PATH back: {error}; it was {value:?}");
        }
        broadcast_environment_change();
    }
}

/// Returns PenDevo's PATH folders as text.
///
/// * `paths` - the app folders.
fn entries(paths: &Paths) -> Vec<String> {
    path_entries(paths)
        .iter()
        .map(|entry| entry.display().to_string())
        .collect()
}

/// Writes the user PATH PenDevo wants, as the engine does after a slot changes.
///
/// * `paths` - the app folders.
/// * `any_slot_set` - whether a slot points at a build.
///
/// Returns whether the user PATH was written.
pub fn sync_user_path(paths: &Paths, any_slot_set: bool) -> bool {
    let current = read_path_value(PathScope::User).unwrap();
    match user_path_change(current.as_ref(), &entries(paths), any_slot_set) {
        Some(value) => {
            write_user_path(&value).unwrap();
            broadcast_environment_change();
            true
        }
        None => false,
    }
}

/// Returns the PATH a terminal opened now gets: the system PATH, then the user PATH, both
/// read from the registry and expanded.
fn new_terminal_path() -> String {
    let mut folders = Vec::new();
    for scope in [PathScope::System, PathScope::User] {
        if let Some(value) = read_path_value(scope).unwrap() {
            folders.extend(path_variable::split(&expand_environment(&value.text)));
        }
    }
    folders.join(";")
}

/// Runs one command line in a new hidden `cmd.exe` with the environment of a new terminal.
///
/// * `command` - the line, such as `php -v`.
/// * `work` - a folder for the output log.
///
/// Returns the exit code and the output.
pub fn in_new_terminal(command: &str, work: &Path) -> (u32, String) {
    let job = Job::new().unwrap();
    std::fs::create_dir_all(work).unwrap();
    let log = work.join("terminal.log");
    let _ = std::fs::remove_file(&log);
    let mut environment = vec![(OsString::from("PATH"), OsString::from(new_terminal_path()))];
    for name in [
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "ComSpec",
        "PATHEXT",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    let system_root = std::env::var_os("SystemRoot").unwrap();
    let cmd = PathBuf::from(system_root).join("System32").join("cmd.exe");
    let child = spawn(&SpawnRequest {
        program: cmd,
        command_line: CommandLine::Arguments(vec![
            OsString::from("/d"),
            OsString::from("/c"),
            OsString::from(command),
        ]),
        working_dir: work.to_path_buf(),
        environment,
        output_log: Some(log.clone()),
        job: &job,
        window: Window::Hidden,
    })
    .unwrap();
    let code = child
        .wait(Some(Duration::from_secs(120)))
        .unwrap()
        .unwrap_or(u32::MAX);
    let output = std::fs::read_to_string(&log).unwrap_or_default();
    println!("> {command}\n{}", output.trim_end());
    (code, output)
}

/// Checks that a new terminal finds a command in PenDevo's folder for the slot, so a PHP or
/// Node.js on the system PATH of this PC does not make the test pass by luck.
///
/// * `paths` - the app folders.
/// * `slot` - the slot.
/// * `work` - a folder for the output log.
pub fn assert_pendevo_wins(paths: &Paths, slot: PathSlot, work: &Path) {
    let command = slot.commands()[0];
    let (code, output) = in_new_terminal(&format!("where {command}"), work);
    assert_eq!(code, 0, "{command} is not found in a new terminal");
    let first = output.lines().next().unwrap_or_default().to_lowercase();
    let ours = pendevo_core::terminal_path::slot_folder(paths, slot)
        .display()
        .to_string()
        .to_lowercase();
    assert!(
        first.starts_with(&ours),
        "a new terminal runs {first} for {command}, not the one in {ours}"
    );
}

#[test]
#[ignore = "changes the real user PATH and downloads PHP, Node.js and Composer"]
fn new_terminals_run_the_chosen_builds() {
    let catalog = Catalog::built_in().unwrap();
    let setup = setup(&[
        (ComponentKind::Php, "8.3."),
        (ComponentKind::Node, ""),
        (ComponentKind::Composer, ""),
    ]);
    let paths = setup.paths.clone();
    let bin = paths.bin();
    let php84 = component_dir(&bin, ComponentKind::Php, &setup.php.version);
    let php83_release = release(&catalog, ComponentKind::Php, "8.3.");
    let php83 = component_dir(&bin, ComponentKind::Php, &php83_release.version);
    let node_release = release(&catalog, ComponentKind::Node, "");
    let node = component_dir(&bin, ComponentKind::Node, &node_release.version);
    let composer_release = release(&catalog, ComponentKind::Composer, "");
    let composer = component_dir(&bin, ComponentKind::Composer, &composer_release.version);
    let work = paths.run().join("terminal-path-test");
    let php = PhpSettings::default();

    let original = read_path_value(PathScope::User).unwrap();
    let _restore = RestoreUserPath {
        original: original.clone(),
    };

    // PHP 8.4, Node.js and Composer go on PATH.
    point_slot(&paths, PathSlot::Php, Some(&php84), &php).unwrap();
    point_slot(&paths, PathSlot::Node, Some(&node), &php).unwrap();
    point_slot(&paths, PathSlot::Composer, Some(&composer), &php).unwrap();
    assert!(
        sync_user_path(&paths, true),
        "the user PATH gets PenDevo's folders"
    );
    let with_pendevo = read_path_value(PathScope::User).unwrap().unwrap();
    assert!(path_variable::starts_with_entries(
        &with_pendevo.text,
        &entries(&paths)
    ));
    if let Some(original) = &original {
        assert_eq!(
            with_pendevo.expandable, original.expandable,
            "the value keeps its type"
        );
    }

    for slot in [PathSlot::Php, PathSlot::Node, PathSlot::Composer] {
        assert_pendevo_wins(&paths, slot, &work);
    }
    let (code, output) = in_new_terminal("php -v", &work);
    assert_eq!(code, 0);
    assert!(
        output.contains(&format!("PHP {}", setup.php.version)),
        "{output}"
    );
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("extensions.php"),
        "<?php echo implode(',', array_filter(['openssl', 'curl', 'mbstring'], 'extension_loaded'));",
    )
    .unwrap();
    let (code, output) = in_new_terminal("php extensions.php", &work);
    assert_eq!(code, 0);
    assert_eq!(
        output.trim(),
        "openssl,curl,mbstring",
        "the terminal php.ini loads the extensions"
    );
    let (code, output) = in_new_terminal("node -v", &work);
    assert_eq!(code, 0);
    assert!(
        output.contains(&format!("v{}", node_release.version)),
        "{output}"
    );
    let (code, _) = in_new_terminal("npm -v", &work);
    assert_eq!(code, 0, "npm runs");
    let (code, output) = in_new_terminal("npm prefix -g", &work);
    assert_eq!(code, 0);
    assert!(
        output
            .lines()
            .last()
            .unwrap_or_default()
            .trim()
            .eq_ignore_ascii_case(&node.join("global").display().to_string()),
        "global npm packages go to the version's own folder: {output}"
    );
    let (code, output) = in_new_terminal("composer -V", &work);
    assert_eq!(code, 0);
    assert!(output.contains(&composer_release.version), "{output}");

    // Switching PHP changes the junction only; the user PATH is not written again.
    point_slot(&paths, PathSlot::Php, Some(&php83), &php).unwrap();
    assert!(!sync_user_path(&paths, true), "no second PATH edit");
    let (code, output) = in_new_terminal("php -v", &work);
    assert_eq!(code, 0);
    assert!(
        output.contains(&format!("PHP {}", php83_release.version)),
        "{output}"
    );
    let (code, output) = in_new_terminal("composer -V", &work);
    assert_eq!(code, 0, "Composer follows the PHP slot: {output}");

    // None everywhere: the commands go away and the user PATH is as it was.
    for slot in [PathSlot::Php, PathSlot::Node, PathSlot::Composer] {
        point_slot(&paths, slot, None, &php).unwrap();
    }
    assert!(
        sync_user_path(&paths, false),
        "PenDevo's folders leave the user PATH"
    );
    let after = read_path_value(PathScope::User).unwrap();
    let original_text = original
        .as_ref()
        .map(|value| value.text.clone())
        .unwrap_or_default();
    let after_text = after
        .as_ref()
        .map(|value| value.text.clone())
        .unwrap_or_default();
    assert_eq!(
        path_variable::split(&after_text),
        path_variable::split(&original_text),
        "the user PATH is back as it was"
    );
    assert!(!pendevo_core::terminal_path::slot_folder(&paths, PathSlot::Php).exists());
}

#[test]
#[ignore = "changes the real user PATH; needs target\\debug\\pendevo-cli.exe (cargo build -p pendevo-cli)"]
fn new_terminals_run_the_pendevo_command() {
    use pendevo_core::api::{Command, PathWinner};

    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let built = target
        .parent()
        .unwrap()
        .join("debug")
        .join("pendevo-cli.exe");
    assert!(
        built.is_file(),
        "{} is missing: run cargo build -p pendevo-cli first",
        built.display()
    );
    let root = target.join("real-pendevo-command");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::copy(&built, root.join("pendevo-cli.exe")).unwrap();
    let paths = Paths::at(&root);
    let work = root.join("work");

    let original = read_path_value(PathScope::User).unwrap();
    let _restore = RestoreUserPath {
        original: original.clone(),
    };

    let core = pendevo_core::engine::start_as(
        paths.clone(),
        std::sync::Arc::new(|| {}),
        Some(root.join("pendevo.exe")),
    )
    .unwrap();
    wait_for_snapshot(
        &core,
        "the expected snapshot",
        Duration::from_secs(20),
        &|snapshot| snapshot.terminal_path.command.cli_found,
    );

    // On: the copy is made and its folder goes on the user PATH.
    core.send(Command::SetPendevoCommand(true));
    let snapshot = wait_for_snapshot(
        &core,
        "the expected snapshot",
        Duration::from_secs(20),
        &|snapshot| {
            let command = &snapshot.terminal_path.command;
            command.on
                && command
                    .found
                    .as_ref()
                    .is_some_and(|found| found.winner == PathWinner::PenDevo)
        },
    );
    assert!(snapshot.settings.pendevo_command);
    let copy = pendevo_core::pendevo_command::copy_file(&paths);
    assert!(copy.is_file());
    let folder = pendevo_core::pendevo_command::folder(&paths);
    let with_pendevo = read_path_value(PathScope::User).unwrap().unwrap();
    assert!(
        path_variable::split(&with_pendevo.text)
            .iter()
            .any(|entry| path_variable::same_folder(entry, &folder.to_string_lossy())),
        "the user PATH has {}",
        folder.display()
    );

    let (code, output) = in_new_terminal("where pendevo", &work);
    assert_eq!(code, 0, "pendevo is not found in a new terminal");
    let first = output.lines().next().unwrap_or_default().to_lowercase();
    assert_eq!(first, copy.display().to_string().to_lowercase());
    let (code, output) = in_new_terminal("pendevo version", &work);
    assert_eq!(code, 0, "{output}");
    assert!(output.contains(env!("CARGO_PKG_VERSION")), "{output}");

    // Off: the copy and the PATH entry go; the user PATH is as it was.
    core.send(Command::SetPendevoCommand(false));
    let snapshot = wait_for_snapshot(
        &core,
        "the expected snapshot",
        Duration::from_secs(20),
        &|snapshot| !snapshot.terminal_path.command.on,
    );
    assert!(!snapshot.settings.pendevo_command);
    assert!(!folder.exists(), "the copy's folder is removed");
    let after = read_path_value(PathScope::User).unwrap();
    let text = |value: &Option<PathValue>| {
        value
            .as_ref()
            .map(|value| value.text.clone())
            .unwrap_or_default()
    };
    assert_eq!(
        path_variable::split(&text(&after)),
        path_variable::split(&text(&original)),
        "the user PATH is back as it was"
    );
    core.send(Command::StopAllForExit);
}

/// Design updates BI.4: a PenDevo folder moved to another place. The user PATH holds the
/// entries of the old place (`<old>\data\path\...`, now gone); at start the engine puts the
/// entries of the new place where they were, keeps the rest of PATH, and shows one info toast.
/// The user PATH is put back exactly as it was at the end.
#[test]
#[ignore = "changes the real user PATH and puts it back"]
fn a_moved_pendevo_folder_gets_its_path_entries_replaced() {
    let original = read_path_value(PathScope::User).unwrap();
    let _restore = RestoreUserPath {
        original: original.clone(),
    };
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("real-moved-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let old_root = base.join("old");
    let new_root = base.join("new");
    let old = Paths::at(&old_root);
    old.create_folders().unwrap();
    std::fs::create_dir_all(old.terminal_path()).unwrap();
    let settings = pendevo_core::settings::Settings {
        pendevo_command: true,
        ..Default::default()
    };
    settings.save(old.data()).unwrap();
    // The old PenDevo's entries lead the user PATH, as it wrote them.
    assert!(sync_user_path(&old, true));
    let rest = original
        .as_ref()
        .map(|value| path_variable::split(&value.text))
        .unwrap_or_default();

    std::fs::rename(&old_root, &new_root).unwrap();
    let paths = Paths::at(&new_root);
    let core =
        pendevo_core::engine::start_as(paths.clone(), std::sync::Arc::new(|| {}), None).unwrap();
    let text = "Terminal PATH now points to the new PenDevo folder. Reopen terminals and editors.";
    wait_for_snapshot(
        &core,
        "the moved-folder notice",
        Duration::from_secs(30),
        &|snapshot| snapshot.notices.iter().any(|notice| notice.text == text),
    );
    let after = read_path_value(PathScope::User).unwrap().unwrap();
    let mut expected = entries(&paths);
    expected.extend(rest.iter().cloned());
    assert_eq!(path_variable::split(&after.text), expected);
    let old_entries = entries(&old);
    assert!(
        !path_variable::split(&after.text)
            .iter()
            .any(|entry| old_entries
                .iter()
                .any(|old| path_variable::same_folder(old, entry))),
        "no entry of the old place is left"
    );
    assert_eq!(
        after.expandable,
        original.as_ref().is_none_or(|value| value.expandable)
    );
    core.send(pendevo_core::api::Command::StopAllForExit);
    std::thread::sleep(Duration::from_millis(500));
    drop(_restore);
    let restored = read_path_value(PathScope::User).unwrap();
    assert_eq!(restored, original, "the user PATH is back exactly");
    let _ = std::fs::remove_dir_all(&base);
}
