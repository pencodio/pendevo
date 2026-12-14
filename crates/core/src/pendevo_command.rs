//! The `pendevo` command on the Terminal PATH (roadmap 22.4).
//!
//! Turned on, PenDevo copies `pendevo-cli.exe` from its own folder to
//! `<data>\path\pendevo\pendevo.exe`, and that folder goes on the user PATH with the slot folders
//! of milestone 21. A small note next to the copy names the app, so the copy finds
//! `pendevo.exe` and its data folder wherever the data folder is. At each start the copy is
//! made again when it differs from `pendevo-cli.exe` (after an update). A copy that is in use
//! by a running command is renamed to `.old` first and removed at a later start.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::paths::Paths;
use crate::terminal_path::PathError;

/// The command program shipped next to `pendevo.exe`.
pub const CLI_FILE: &str = "pendevo-cli.exe";

/// The name of the copy on PATH, so terminals run it as `pendevo`.
pub const COPY_FILE: &str = "pendevo.exe";

/// The command as typed in a terminal.
pub const COMMAND: &str = "pendevo";

/// What `pendevo help ai` prints and the Terminal PATH page's Copy AI rules copies: rules for
/// an AI coding tool, which the user pastes where the tool reads its instructions (a global
/// CLAUDE.md, AGENTS.md, ...). PenDevo writes it into no file (owner, 2026-12-05; roadmap
/// 22.11, 22.14).
pub const AI_RULES: &str = "\
## Local development: PenDevo

This PC runs its web projects, databases and services with PenDevo. Use the
`pendevo` command for them instead of starting servers, databases, PHP or
Node.js by other means.

- In a project folder, start with `pendevo describe --json`: URLs, ports,
  builds, database logins, log files and \"problems\", what needs a look in the
  folder (code, severity, text, found, hint); tell the user about each one with
  severity problem and follow its hint. `pendevo help --json` is a short
  map of every command (usage, options, result fields);
  `pendevo help <command> --json` gives one command's full help and examples.
- Builds: check the versions first with `pendevo components list <kind> --json`
  or `pendevo create --dry-run --json`. create, components install and config
  download and check the builds themselves (and check the official source once
  when a version is missing); do not fetch PHP or Node.js by other means. On
  not_found, follow the steps of the message in their order, and ask the user
  before `pendevo update --yes` or before adding a build by hand.
- Add --json to pendevo commands and read \"ok\", \"result\" and \"error\".
  Exit codes: 0 done; 1 it did not work (the message says why and what to do
  next; error kind still_running: the wait ended and the work goes on in
  PenDevo, so check its outcome before running it again); 2 wrong command
  line; 3 PenDevo cannot be reached (error kind elevated: the terminal runs as
  administrator, and PenDevo is never opened from it; ask the user to start
  PenDevo); 4 not found.
  pendevo exec and the tools end with the tool's own exit code (1 with error
  kind no_build when the build they need is not installed).
- Run the project's tools through pendevo so its own builds are used:
  `pendevo php artisan migrate`, `pendevo composer install`,
  `pendevo npm run build`, `pendevo exec -- <command>`.
- `pendevo start` returns once the project's URL answers. On exit code 1, read
  log_lines and problems or run `pendevo logs --tail 50`, fix the cause and
  start again.
- Pretty URLs that give 404 on a PHP project on Nginx: read url_rewriting of
  `pendevo describe --json`. When its mode is files-only and the app has an
  index.php front controller, run
  `pendevo config --url-rewriting front-controller`.
- A repo that is not a PenDevo project yet: run `pendevo create --dry-run --json`
  first, then `pendevo create`. Use the choices it reads from the repo without
  asking; tell the user which ones are defaults and how to change them.
- Parked folders (`pendevo parked --json`): each subfolder of one is a project,
  added by itself. A clone into a parked folder needs no `pendevo create`: wait
  a few seconds, then `pendevo describe --json` in it. Park or unpark folders
  (`pendevo park`, `pendevo unpark`) only when the user asked.
- Live reload (`pendevo live`, \"live_reload\" in `pendevo describe`): when it
  is on for a PHP project, an edited page updates by itself, so do not ask the
  user to reload. Pages under \"live_skip_paths\" (admin pages such as
  /wp-admin) never update by themselves; the command cannot change that list:
  the user changes it on the project's Behaviour tab in PenDevo. Turn live
  reload on or off (`pendevo live on|off`) only when the user asked. If
  package.json builds the CSS (a build or watch script), check a build
  with `pendevo npm run build` and edit the source files, not the files the build
  writes.
- Passwords and keys are hidden (••••••) in `pendevo describe` and
  `pendevo db create`, and \"secrets_hidden\" is true. To put a login into the
  project's .env, use `pendevo db create --write-env`, which writes the real
  password without printing it. Add --show-secrets only when you really need a
  password yourself (such as a config file PenDevo does not write), and never
  repeat it in your answer.
- Tell the user every entry of \"warnings\" in a result, and a note on stderr
  that the running PenDevo is another copy.
- Never run `pendevo share` unless the user asked to share the project: it puts
  the project on the internet. End it with `pendevo share --stop`.
- Never run `pendevo update --yes` unless the user asked to update PenDevo: it
  stops every project and database for a moment. `pendevo update --check` is fine.
  A release the user skipped is installed only when named
  (`pendevo update --yes <version>`); name it only when the user asked for it.
- Never run `pendevo poweroff --yes` unless the user asked to stop everything.
- Ask the user before `pendevo db restore`, `pendevo db drop` (it makes no
  backup; `pendevo db backup` first keeps a copy),
  `pendevo db import` (it drops the tables first; --append keeps them) and
  `pendevo delete`, and add --yes only after the user agreed. In a parked
  folder delete moves the project's code folder to the Recycle Bin; on
  recycle_bin_refused, ask again before
  `pendevo delete --permanent --yes`: it deletes the folder for good.
";

/// The folder inside `<data>\path` that holds the copy.
const FOLDER: &str = "pendevo";

/// The note next to the copy that names the app's exe.
const APP_NOTE: &str = "pendevo-app.txt";

/// The end of the name of a copy that was in use when it had to be replaced.
const OLD_SUFFIX: &str = ".old";

/// What [`install`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyOutcome {
    /// The copy was already the same as `pendevo-cli.exe`.
    Unchanged,
    /// The copy was made, or made again.
    Copied,
    /// The old copy was in use, so it was renamed to `.old` and the new one copied.
    ReplacedInUse,
}

/// Returns `<data>\path\pendevo`, the folder that goes on the user PATH for the command.
///
/// * `paths` - the app folders.
pub fn folder(paths: &Paths) -> PathBuf {
    paths.terminal_path().join(FOLDER)
}

/// Returns the copy terminals run: `<data>\path\pendevo\pendevo.exe`.
///
/// * `paths` - the app folders.
pub fn copy_file(paths: &Paths) -> PathBuf {
    folder(paths).join(COPY_FILE)
}

/// Returns where `pendevo-cli.exe` belongs: next to the app.
///
/// * `app` - the app's exe.
pub fn cli_next_to(app: &Path) -> PathBuf {
    match app.parent() {
        Some(folder) => folder.join(CLI_FILE),
        None => PathBuf::from(CLI_FILE),
    }
}

/// Returns the root folder of the data folder a command lives in, when the command is the
/// copy on PATH: `<root>\data\path\pendevo\<exe>` gives `<root>`.
///
/// * `command` - the running command's own exe.
pub fn root_of_copy(command: &Path) -> Option<PathBuf> {
    let pendevo = command.parent()?;
    let path = pendevo.parent()?;
    let data = path.parent()?;
    let named = |folder: &Path, name: &str| {
        folder
            .file_name()
            .is_some_and(|own| own.to_string_lossy().eq_ignore_ascii_case(name))
    };
    if named(pendevo, FOLDER) && named(path, "path") && named(data, "data") {
        data.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

/// Returns the app named in the note next to the copy, if the note is there.
///
/// * `command` - the copy's exe.
pub fn app_from_note(command: &Path) -> Option<PathBuf> {
    let note = command.parent()?.join(APP_NOTE);
    let text = std::fs::read_to_string(note).ok()?;
    let line = text.lines().next()?.trim();
    if line.is_empty() {
        None
    } else {
        Some(PathBuf::from(line))
    }
}

/// Makes the copy, or makes it again when it differs from `pendevo-cli.exe`, and writes the
/// note that names the app. Cheap when nothing changed: the sizes and modified times are
/// compared first, and the files are only read when the sizes match but the times do not.
///
/// * `source` - `pendevo-cli.exe`.
/// * `folder` - `<data>\path\pendevo`.
/// * `app` - the app's exe, written in the note.
///
/// Returns what was done, or why the copy could not be made.
pub fn install(source: &Path, folder: &Path, app: &Path) -> Result<CopyOutcome, PathError> {
    std::fs::create_dir_all(folder).map_err(|error| io_error("create", folder, error))?;
    write_note(folder, app)?;
    let target = folder.join(COPY_FILE);
    if is_same_file(source, &target) {
        return Ok(CopyOutcome::Unchanged);
    }
    let renamed = move_away(&target)?;
    std::fs::copy(source, &target).map_err(|error| io_error("copy", source, error))?;
    if renamed {
        Ok(CopyOutcome::ReplacedInUse)
    } else {
        Ok(CopyOutcome::Copied)
    }
}

/// Removes the copy, its note and old copies, then the folder when it is empty. A copy that
/// is in use is renamed to `.old` instead, so terminals no longer find it, and removed at a
/// later start.
///
/// * `folder` - `<data>\path\pendevo`.
///
/// Returns an error when the copy can be neither removed nor renamed.
pub fn remove(folder: &Path) -> Result<(), PathError> {
    if !folder.is_dir() {
        return Ok(());
    }
    move_away(&folder.join(COPY_FILE))?;
    let _ = std::fs::remove_file(folder.join(APP_NOTE));
    remove_old_copies(folder);
    let _ = std::fs::remove_dir(folder);
    Ok(())
}

/// Removes the copies that were renamed to `.old` because they were in use. One still in use
/// stays until a later try.
///
/// * `folder` - `<data>\path\pendevo`.
pub fn remove_old_copies(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(OLD_SUFFIX) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Tells whether the copy is the same as the source: same size and modified time, or, when
/// only the times differ, the same bytes.
///
/// * `source` - `pendevo-cli.exe`.
/// * `copy` - the copy.
fn is_same_file(source: &Path, copy: &Path) -> bool {
    let (Ok(source_facts), Ok(copy_facts)) = (std::fs::metadata(source), std::fs::metadata(copy))
    else {
        return false;
    };
    if source_facts.len() != copy_facts.len() {
        return false;
    }
    let (Ok(source_time), Ok(copy_time)) = (source_facts.modified(), copy_facts.modified()) else {
        return false;
    };
    if source_time == copy_time {
        return true;
    }
    if !same_bytes(source, copy) {
        return false;
    }
    // Same bytes under another time: give the copy the source's time, so the next start
    // compares the times only. A copy in use cannot be opened for writing; that is fine.
    if let Ok(file) = File::options().write(true).open(copy) {
        let _ = file.set_modified(source_time);
    }
    true
}

/// Compares two files of the same size byte for byte.
///
/// * `first` - one file.
/// * `second` - the other file.
fn same_bytes(first: &Path, second: &Path) -> bool {
    let (Ok(mut first), Ok(mut second)) = (File::open(first), File::open(second)) else {
        return false;
    };
    let mut first_chunk = vec![0_u8; 64 * 1024];
    let mut second_chunk = vec![0_u8; 64 * 1024];
    loop {
        let Ok(read) = first.read(&mut first_chunk) else {
            return false;
        };
        if read == 0 {
            // The sizes match, so the second file has ended too.
            return true;
        }
        if second.read_exact(&mut second_chunk[..read]).is_err() {
            return false;
        }
        if first_chunk[..read] != second_chunk[..read] {
            return false;
        }
    }
}

/// Gets a file out of the way: removes it, or renames it to a free `.old` name when it is in
/// use (Windows lets a running exe be renamed but not removed).
///
/// * `file` - the file.
///
/// Returns whether it had to be renamed, or why neither worked.
fn move_away(file: &Path) -> Result<bool, PathError> {
    match std::fs::remove_file(file) {
        Ok(()) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => {}
    }
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut last_error = None;
    for number in 0..100 {
        let old_name = if number == 0 {
            format!("{name}{OLD_SUFFIX}")
        } else {
            format!("{name}.{number}{OLD_SUFFIX}")
        };
        let old = file.with_file_name(old_name);
        // An older .old that is no longer in use makes room.
        let _ = std::fs::remove_file(&old);
        if old.exists() {
            continue;
        }
        match std::fs::rename(file, &old) {
            Ok(()) => return Ok(true),
            Err(error) => last_error = Some(error),
        }
    }
    Err(io_error(
        "replace",
        file,
        last_error.unwrap_or_else(|| std::io::Error::other("no free .old name")),
    ))
}

/// Writes the note that names the app, unless it already does.
///
/// * `folder` - `<data>\path\pendevo`.
/// * `app` - the app's exe.
fn write_note(folder: &Path, app: &Path) -> Result<(), PathError> {
    let note = folder.join(APP_NOTE);
    let text = format!("{}\r\n", app.display());
    if std::fs::read_to_string(&note).is_ok_and(|current| current == text) {
        return Ok(());
    }
    std::fs::write(&note, text).map_err(|error| io_error("write", &note, error))
}

/// Builds the error for a file that could not be changed.
///
/// * `action` - what was tried, such as "copy".
/// * `path` - the file or folder.
/// * `source` - the OS error.
fn io_error(action: &'static str, path: &Path, source: std::io::Error) -> PathError {
    PathError::Io {
        action,
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// A fresh folder in the temp folder with a fake `pendevo-cli.exe` and `pendevo.exe`.
    ///
    /// Returns the root, the source and the app.
    fn setup(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("pendevo-command-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        let source = root.join(CLI_FILE);
        std::fs::write(&source, b"first build").expect("source");
        let app = root.join("pendevo.exe");
        std::fs::write(&app, b"app").expect("app");
        (root, source, app)
    }

    #[test]
    fn the_copy_is_made_with_the_note_and_left_alone_when_unchanged() {
        let (root, source, app) = setup("copy");
        let paths = Paths::at(&root);
        let folder = folder(&paths);
        assert_eq!(folder, root.join("data\\path\\pendevo"));
        assert_eq!(
            install(&source, &folder, &app).unwrap(),
            CopyOutcome::Copied
        );
        let copy = copy_file(&paths);
        assert_eq!(std::fs::read(&copy).unwrap(), b"first build");
        assert_eq!(
            std::fs::metadata(&copy).unwrap().modified().unwrap(),
            std::fs::metadata(&source).unwrap().modified().unwrap(),
            "the copy keeps the source's time, so the next start compares times only"
        );
        assert_eq!(app_from_note(&copy).as_deref(), Some(app.as_path()));
        assert_eq!(
            install(&source, &folder, &app).unwrap(),
            CopyOutcome::Unchanged
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_changed_source_is_copied_again() {
        let (root, source, app) = setup("refresh");
        let folder = folder(&Paths::at(&root));
        install(&source, &folder, &app).unwrap();
        // Another build of the same size, as after an update.
        std::fs::write(&source, b"other build").unwrap();
        assert_eq!(
            install(&source, &folder, &app).unwrap(),
            CopyOutcome::Copied
        );
        assert_eq!(
            std::fs::read(folder.join(COPY_FILE)).unwrap(),
            b"other build"
        );
        // A longer build.
        std::fs::write(&source, b"a newer, longer build").unwrap();
        assert_eq!(
            install(&source, &folder, &app).unwrap(),
            CopyOutcome::Copied
        );
        assert_eq!(
            std::fs::read(folder.join(COPY_FILE)).unwrap(),
            b"a newer, longer build"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_same_bytes_under_another_time_are_not_copied_again() {
        let (root, source, app) = setup("touch");
        let folder = folder(&Paths::at(&root));
        install(&source, &folder, &app).unwrap();
        let later = SystemTime::now() + Duration::from_secs(60);
        File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(
            install(&source, &folder, &app).unwrap(),
            CopyOutcome::Unchanged
        );
        let copy_time = std::fs::metadata(folder.join(COPY_FILE))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(copy_time, later, "the copy gets the source's time");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_copy_in_use_is_renamed_to_old_and_removed_later() {
        let (root, source, app) = setup("in-use");
        std::fs::copy(cmd_exe(), &source).unwrap();
        let folder = folder(&Paths::at(&root));
        install(&source, &folder, &app).unwrap();
        let copy = folder.join(COPY_FILE);
        let running = Running::start(&copy, &root);
        std::fs::write(&source, b"updated build").unwrap();
        assert_eq!(
            install(&source, &folder, &app).unwrap(),
            CopyOutcome::ReplacedInUse
        );
        assert_eq!(std::fs::read(&copy).unwrap(), b"updated build");
        let old = folder.join("pendevo.exe.old");
        assert!(old.is_file());
        remove_old_copies(&folder);
        assert!(old.is_file(), "still running, so it stays");
        running.stop();
        remove_old_copies(&folder);
        assert!(!old.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_takes_the_copy_and_its_folder_away_even_when_in_use() {
        let (root, source, app) = setup("remove");
        std::fs::copy(cmd_exe(), &source).unwrap();
        let folder = folder(&Paths::at(&root));
        install(&source, &folder, &app).unwrap();
        let running = Running::start(&folder.join(COPY_FILE), &root);
        remove(&folder).unwrap();
        assert!(
            !folder.join(COPY_FILE).exists(),
            "terminals no longer find it"
        );
        assert!(folder.join("pendevo.exe.old").is_file());
        running.stop();
        remove(&folder).unwrap();
        assert!(!folder.exists());
        remove(&folder).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_copy_on_path_names_its_root() {
        assert_eq!(
            root_of_copy(Path::new("D:\\PenDevo\\data\\path\\pendevo\\pendevo.exe")),
            Some(PathBuf::from("D:\\PenDevo"))
        );
        assert_eq!(
            root_of_copy(Path::new(
                "C:\\Users\\me\\AppData\\Local\\PenDevo\\Data\\Path\\PenDevo\\PENDEVO.EXE"
            )),
            Some(PathBuf::from("C:\\Users\\me\\AppData\\Local\\PenDevo"))
        );
        assert_eq!(
            root_of_copy(Path::new("D:\\PenDevo\\pendevo-cli.exe")),
            None
        );
        assert_eq!(
            root_of_copy(Path::new("D:\\tools\\path\\pendevo\\pendevo.exe")),
            None
        );
    }

    #[test]
    fn the_cli_belongs_next_to_the_app() {
        assert_eq!(
            cli_next_to(Path::new("D:\\PenDevo\\pendevo.exe")),
            PathBuf::from("D:\\PenDevo\\pendevo-cli.exe")
        );
    }

    /// Returns Windows' `cmd.exe`, a real program to stand in for a running command.
    fn cmd_exe() -> PathBuf {
        let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        PathBuf::from(system_root).join("System32").join("cmd.exe")
    }

    /// A copy that runs, as a `pendevo logs -f` in a terminal would.
    struct Running {
        job: crate::platform::windows::Job,
        child: crate::platform::windows::ChildProcess,
    }

    impl Running {
        /// Runs a copy of `cmd.exe` that waits about 30 seconds.
        ///
        /// * `program` - the copy.
        /// * `work` - a folder for its output.
        fn start(program: &Path, work: &Path) -> Running {
            use crate::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};
            use std::ffi::OsString;
            let job = Job::new().unwrap();
            let system32 = cmd_exe().parent().unwrap().to_path_buf();
            let child = spawn(&SpawnRequest {
                program: program.to_path_buf(),
                command_line: CommandLine::Arguments(vec![
                    OsString::from("/d"),
                    OsString::from("/c"),
                    OsString::from("ping -n 30 127.0.0.1"),
                ]),
                working_dir: work.to_path_buf(),
                environment: vec![
                    (OsString::from("PATH"), system32.into_os_string()),
                    (
                        OsString::from("SystemRoot"),
                        std::env::var_os("SystemRoot").unwrap_or_default(),
                    ),
                ],
                output_log: Some(work.join("running.log")),
                job: &job,
                window: Window::Hidden,
            })
            .unwrap();
            Running { job, child }
        }

        /// Stops it and waits until it has ended.
        fn stop(self) {
            drop(self.job);
            let _ = self.child.wait(Some(Duration::from_secs(10)));
        }
    }
}
