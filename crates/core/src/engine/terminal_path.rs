//! The Terminal PATH page in the engine (roadmap milestone 21): pointing slots at builds,
//! keeping PenDevo's folders on the user PATH, finding which folder answers each command, and
//! removing another folder from the system PATH through one UAC prompt. Also the PenDevo
//! command row (roadmap 22.4).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{Core, Event};
use crate::api::{
    CommandPipeState, FoundCommand, NoticeAction, NoticeLevel, PathChoice, PathSlotView,
    PathWinner, PendevoCommandView, TerminalPathView,
};
use crate::path_variable::{self, Origin};
use crate::pendevo_command::{self, COMMAND, CopyOutcome};
use crate::platform::windows::{
    PathScope, broadcast_environment_change, expand_environment, read_path_value, write_user_path,
};
use crate::terminal_path::{
    PHP_INI_MARK, PathSlot, PhpIni, link_target, moved_folder_change, path_entries, point_slot,
    slot_folder, user_path_change,
};

/// What the engine last found on PATH, for the Terminal PATH page.
#[derive(Debug, Default)]
pub(super) struct PathState {
    /// What a new terminal runs for each slot's first command.
    found: BTreeMap<PathSlot, FoundCommand>,
    /// PenDevo's folders lead the user PATH.
    first: bool,
    /// Remove from system PATH waits for its elevated command.
    busy: bool,
    /// The app's own exe, next to which `pendevo-cli.exe` is looked for; `None` when unknown.
    pub(super) app: Option<PathBuf>,
    /// `pendevo-cli.exe` was found next to the app at the last check.
    cli_found: bool,
    /// What a new terminal runs for `pendevo`.
    command_found: Option<FoundCommand>,
    /// The keeper of the `pendevo` command's pipe; only the app hands one over.
    #[cfg(windows)]
    pipe: Option<std::sync::Arc<crate::command_pipe::PipeKeeper>>,
    /// Whether this PenDevo serves that pipe, as last tried.
    pipe_state: CommandPipeState,
}

impl Core {
    /// Points a slot at a build, or at nothing, then keeps the user PATH in step.
    ///
    /// * `slot` - the slot.
    /// * `build` - a build id, or `None`.
    pub(super) fn set_path_slot(&mut self, slot: PathSlot, build: Option<String>) {
        let row = match &build {
            Some(id) => {
                let found = self.installed.iter().find(|row| {
                    row.id.as_deref() == Some(id.as_str())
                        && slot.kinds().contains(&row.kind)
                        && row.is_usable()
                });
                match found {
                    Some(row) => Some(row.clone()),
                    None => {
                        self.notify(
                            NoticeLevel::Error,
                            format!("That {} build is not installed any more.", slot.label()),
                        );
                        return;
                    }
                }
            }
            None => None,
        };
        let folder = row.as_ref().map(|row| row.folder.clone());
        let php_ini = match point_slot(&self.paths, slot, folder.as_deref(), &self.settings.php) {
            Ok(php_ini) => php_ini,
            Err(error) => {
                self.notify(NoticeLevel::Error, format!("Terminal PATH: {error}"));
                return;
            }
        };
        let mut choices = self.settings.terminal_path.clone();
        match &build {
            Some(id) => {
                choices.insert(slot, id.clone());
            }
            None => {
                choices.remove(&slot);
            }
        }
        if !self.save_path_choices(choices) {
            return;
        }
        self.sync_user_path();
        self.refresh_terminal_path();
        match &row {
            Some(row) => {
                let commands = slot.commands_of(row.corepack).join(", ");
                self.notify(
                    NoticeLevel::Success,
                    format!(
                        "New terminals now run {} {} for {commands}. Terminals and editors that are already open keep the old PATH until they are reopened.",
                        row.kind.display_name(),
                        row.version
                    ),
                );
            }
            None => self.notify(
                NoticeLevel::Success,
                format!("{} is off the Terminal PATH.", slot.label()),
            ),
        }
        if php_ini == Some(PhpIni::OwnFileKept)
            && let Some(row) = &row
        {
            self.notify(
                NoticeLevel::Warning,
                format!(
                    "{} is your own file, so PenDevo left it alone. PHP in terminals reads it.",
                    row.folder.join("php.ini").display()
                ),
            );
        }
    }

    /// Puts PenDevo's folders back at the front of the user PATH (another folder there was
    /// moved in front of them).
    pub(super) fn put_path_first(&mut self) {
        self.sync_user_path();
        self.refresh_terminal_path();
    }

    /// Saves new slot choices in the settings.
    ///
    /// * `choices` - the build id of each set slot.
    ///
    /// Returns whether they were saved; a failure is shown as a toast.
    fn save_path_choices(&mut self, choices: BTreeMap<PathSlot, String>) -> bool {
        let mut settings = self.settings.clone();
        settings.terminal_path = choices;
        if let Err(error) = settings.save(self.paths.data()) {
            self.notify(NoticeLevel::Error, error.to_string());
            return false;
        }
        self.settings = settings;
        self.dirty = true;
        true
    }

    /// Writes the user PATH when it is not right: PenDevo's folders in front while a slot is
    /// set or the PenDevo command is on, gone otherwise. Tells Windows about the change so new terminals see it.
    fn sync_user_path(&mut self) {
        let entries: Vec<String> = path_entries(&self.paths)
            .iter()
            .map(|entry| entry.display().to_string())
            .collect();
        let any_set = !self.settings.terminal_path.is_empty() || self.settings.pendevo_command;
        let current = match read_path_value(PathScope::User) {
            Ok(current) => current,
            Err(error) => {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot read your PATH: {error}"),
                );
                return;
            }
        };
        let Some(new_value) = user_path_change(current.as_ref(), &entries, any_set) else {
            return;
        };
        if let Err(error) = write_user_path(&new_value) {
            self.notify(
                NoticeLevel::Error,
                format!("Cannot change your PATH: {error}"),
            );
            return;
        }
        tell_windows_about_the_change();
    }

    /// At start, after the PenDevo folder was moved: replaces the user PATH entries of the old
    /// place with the current ones and says so once (design updates BI.4). Only while a slot is
    /// set or the PenDevo command is on.
    pub(super) fn fix_moved_path_entries(&mut self) {
        if self.settings.terminal_path.is_empty() && !self.settings.pendevo_command {
            return;
        }
        let Ok(Some(current)) = read_path_value(PathScope::User) else {
            return;
        };
        let entries = path_entries(&self.paths);
        let Some(new_value) = moved_folder_change(
            &current,
            &self.paths.terminal_path(),
            &entries,
            Path::exists,
        ) else {
            return;
        };
        if let Err(error) = write_user_path(&new_value) {
            self.notify(
                NoticeLevel::Error,
                format!("Cannot change your PATH: {error}"),
            );
            return;
        }
        tell_windows_about_the_change();
        self.notify(
            NoticeLevel::Info,
            "Terminal PATH now points to the new PenDevo folder. Reopen terminals and editors."
                .to_owned(),
        );
    }

    /// Reads both PATH values again and finds what a new terminal runs for each slot.
    pub(super) fn refresh_terminal_path(&mut self) {
        let read = |scope: PathScope| -> Vec<String> {
            match read_path_value(scope) {
                Ok(Some(value)) => path_variable::split(&expand_environment(&value.text)),
                _ => Vec::new(),
            }
        };
        let system = read(PathScope::System);
        let user = read(PathScope::User);
        let entries: Vec<String> = path_entries(&self.paths)
            .iter()
            .map(|entry| entry.display().to_string())
            .collect();
        let user_text = user.join(";");
        let first = path_variable::starts_with_entries(&user_text, &entries);
        let pathext = std::env::var("PATHEXT").ok();
        let extensions = path_variable::extensions(pathext.as_deref());
        let mut found = BTreeMap::new();
        for slot in PathSlot::ALL {
            let command = slot.commands()[0];
            let Some(hit) =
                path_variable::find_command(&system, &user, command, &extensions, Path::is_file)
            else {
                continue;
            };
            let ours = slot_folder(&self.paths, slot);
            let winner = if path_variable::same_folder(
                &hit.folder.to_string_lossy(),
                &ours.to_string_lossy(),
            ) {
                PathWinner::PenDevo
            } else {
                match hit.origin {
                    Origin::System => PathWinner::System,
                    Origin::User => PathWinner::User,
                }
            };
            found.insert(
                slot,
                FoundCommand {
                    file: hit.file,
                    folder: hit.folder,
                    winner,
                },
            );
        }
        let command_found =
            path_variable::find_command(&system, &user, COMMAND, &extensions, Path::is_file).map(
                |hit| {
                    let ours = pendevo_command::folder(&self.paths);
                    let winner = if path_variable::same_folder(
                        &hit.folder.to_string_lossy(),
                        &ours.to_string_lossy(),
                    ) {
                        PathWinner::PenDevo
                    } else {
                        match hit.origin {
                            Origin::System => PathWinner::System,
                            Origin::User => PathWinner::User,
                        }
                    };
                    FoundCommand {
                        file: hit.file,
                        folder: hit.folder,
                        winner,
                    }
                },
            );
        let cli_found = self.cli_source().is_some_and(|cli| cli.is_file());
        if found != self.path.found
            || first != self.path.first
            || command_found != self.path.command_found
            || cli_found != self.path.cli_found
        {
            self.path.found = found;
            self.path.first = first;
            self.path.command_found = command_found;
            self.path.cli_found = cli_found;
            self.dirty = true;
        }
    }

    /// Returns where `pendevo-cli.exe` belongs: next to the app.
    fn cli_source(&self) -> Option<PathBuf> {
        self.path.app.as_deref().map(pendevo_command::cli_next_to)
    }

    /// Turns the PenDevo command row on or off: the copy of `pendevo-cli.exe` named
    /// `pendevo.exe` in `<data>\path\pendevo`, and that folder on the user PATH.
    ///
    /// * `on` - whether the command goes on the Terminal PATH.
    pub(super) fn set_pendevo_command(&mut self, on: bool) {
        let folder = pendevo_command::folder(&self.paths);
        if on {
            let (Some(app), Some(cli)) = (self.path.app.clone(), self.cli_source()) else {
                self.notify(
                    NoticeLevel::Error,
                    "PenDevo cannot tell where it runs from, so the pendevo command cannot be turned on.".to_owned(),
                );
                return;
            };
            if !cli.is_file() {
                self.notify(
                    NoticeLevel::Error,
                    format!(
                        "{} is missing next to pendevo.exe, so the pendevo command cannot be turned on. Put it back from the PenDevo download.",
                        cli.display()
                    ),
                );
                self.refresh_terminal_path();
                return;
            }
            if let Err(error) = pendevo_command::install(&cli, &folder, &app) {
                self.notify(NoticeLevel::Error, format!("Terminal PATH: {error}"));
                return;
            }
        } else if let Err(error) = pendevo_command::remove(&folder) {
            self.notify(NoticeLevel::Error, format!("Terminal PATH: {error}"));
            return;
        }
        let mut settings = self.settings.clone();
        settings.pendevo_command = on;
        if let Err(error) = settings.save(self.paths.data()) {
            self.notify(NoticeLevel::Error, error.to_string());
            return;
        }
        self.settings = settings;
        self.dirty = true;
        self.sync_user_path();
        self.refresh_terminal_path();
        if on {
            self.notify(
                NoticeLevel::Success,
                "New terminals now run pendevo. Terminals and editors that are already open keep the old PATH until they are reopened.".to_owned(),
            );
        } else {
            self.notify(
                NoticeLevel::Success,
                "The pendevo command is off the Terminal PATH.".to_owned(),
            );
        }
    }

    /// Keeps the PenDevo command's copy in step at start: made again when it differs from
    /// `pendevo-cli.exe` (after an update), old copies that were in use removed. Only file
    /// sizes and times are read when nothing changed.
    pub(super) fn check_pendevo_command(&mut self) {
        let folder = pendevo_command::folder(&self.paths);
        if !self.settings.pendevo_command {
            // Left from turning it off while a command ran.
            if folder.exists() {
                let _ = pendevo_command::remove(&folder);
            }
            return;
        }
        pendevo_command::remove_old_copies(&folder);
        let (Some(app), Some(cli)) = (self.path.app.clone(), self.cli_source()) else {
            return;
        };
        if !cli.is_file() {
            tracing::warn!(
                "{} is missing, so the pendevo command on PATH is not updated",
                cli.display()
            );
            return;
        }
        match pendevo_command::install(&cli, &folder, &app) {
            Ok(CopyOutcome::Unchanged) => {}
            Ok(outcome) => tracing::info!("the pendevo command on PATH was updated ({outcome:?})"),
            Err(error) => self.notify(
                NoticeLevel::Warning,
                format!("The pendevo command on PATH could not be updated: {error}"),
            ),
        }
    }

    /// Keeps the slots in step with the installed builds: a slot whose build is gone goes back
    /// to None, and a junction that points elsewhere (the data folder moved) is made again.
    /// Runs after every scan of `bin`.
    pub(super) fn check_path_slots(&mut self) {
        if self.settings.terminal_path.is_empty() {
            self.refresh_terminal_path();
            return;
        }
        let mut choices = self.settings.terminal_path.clone();
        let mut changed = false;
        for (slot, id) in self.settings.terminal_path.clone() {
            let row = self
                .installed
                .iter()
                .find(|row| row.id.as_deref() == Some(id.as_str()) && row.is_usable())
                .cloned();
            let Some(row) = row else {
                let _ = point_slot(&self.paths, slot, None, &self.settings.php);
                choices.remove(&slot);
                changed = true;
                self.notify(
                    NoticeLevel::Warning,
                    format!(
                        "{} was taken off the Terminal PATH: its build is not installed any more.",
                        slot.label()
                    ),
                );
                continue;
            };
            let wanted = slot.programs_folder(&row.folder);
            let in_step = match slot {
                PathSlot::Composer => slot_folder(&self.paths, slot)
                    .join("composer.cmd")
                    .is_file(),
                _ => link_target(&self.paths, slot).is_some_and(|target| {
                    path_variable::same_folder(&target.to_string_lossy(), &wanted.to_string_lossy())
                }),
            };
            if !in_step
                && let Err(error) =
                    point_slot(&self.paths, slot, Some(&row.folder), &self.settings.php)
            {
                self.notify(NoticeLevel::Error, format!("Terminal PATH: {error}"));
            }
        }
        if changed && self.save_path_choices(choices) {
            self.sync_user_path();
        }
        self.refresh_terminal_path();
    }

    /// Takes a build off the Terminal PATH before it is removed.
    ///
    /// * `id` - the build id.
    pub(super) fn release_path_slots_of(&mut self, id: &str) {
        let slots: Vec<PathSlot> = self
            .settings
            .terminal_path
            .iter()
            .filter(|(_, chosen)| chosen.as_str() == id)
            .map(|(slot, _)| *slot)
            .collect();
        for slot in slots {
            self.set_path_slot(slot, None);
        }
    }

    /// Removes a folder from the system PATH: one elevated `reg.exe add` writes the new value
    /// (one UAC prompt), with no file in between (security review M2).
    ///
    /// * `folder` - the folder, expanded, as the page shows it.
    pub(super) fn remove_from_system_path(&mut self, folder: PathBuf) {
        if self.path.busy {
            return;
        }
        let value = match read_path_value(PathScope::System) {
            Ok(Some(value)) => value,
            Ok(None) => {
                self.notify(NoticeLevel::Info, "There is no system PATH.".to_owned());
                return;
            }
            Err(error) => {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot read the system PATH: {error}"),
                );
                return;
            }
        };
        let (text, removed) =
            path_variable::without_folder(&value.text, &folder, expand_environment);
        if !removed {
            self.notify(
                NoticeLevel::Info,
                format!("{} is not on the system PATH any more.", folder.display()),
            );
            self.refresh_terminal_path();
            return;
        }
        let key = format!("HKLM\\{}", crate::platform::windows::SYSTEM_ENVIRONMENT_KEY);
        let parameters = path_variable::system_path_parameters(&key, &text, value.expandable);
        self.path.busy = true;
        self.dirty = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let reg = crate::platform::windows::system_program("reg.exe");
            let result = crate::nrpt::run_as_admin(&reg, &parameters);
            let _ = events.send(Event::SystemPathDone { folder, result });
        });
    }

    /// Applies the end of Remove from system PATH.
    ///
    /// * `folder` - the folder that was to be removed.
    /// * `result` - the error message when it failed.
    pub(super) fn on_system_path_done(&mut self, folder: &Path, result: Result<(), String>) {
        self.path.busy = false;
        self.dirty = true;
        match result {
            Ok(()) => {
                tell_windows_about_the_change();
                self.notify(
                    NoticeLevel::Success,
                    format!(
                        "{} was removed from the system PATH. Terminals that are already open keep the old PATH.",
                        folder.display()
                    ),
                );
            }
            Err(message) => self.notify(
                NoticeLevel::Error,
                format!(
                    "{} was not removed from the system PATH. {message}",
                    folder.display()
                ),
            ),
        }
        self.refresh_terminal_path();
    }

    /// Builds the Terminal PATH page's part of the snapshot.
    pub(super) fn terminal_path_view(&self) -> TerminalPathView {
        let mut slots = Vec::new();
        for slot in PathSlot::ALL {
            let mut choices: Vec<PathChoice> = Vec::new();
            for row in &self.installed {
                let Some(id) = &row.id else {
                    continue;
                };
                if !slot.kinds().contains(&row.kind) || !row.is_usable() {
                    continue;
                }
                choices.push(PathChoice {
                    id: id.clone(),
                    kind: row.kind,
                    version: row.version.clone(),
                    folder_name: row.folder_name.clone(),
                    build: row.build.clone(),
                });
            }
            choices.sort_by(|first, second| {
                crate::catalog::compare_versions(&second.version, &first.version)
            });
            let chosen = self.settings.terminal_path.get(&slot).cloned();
            let own_php_ini = slot == PathSlot::Php
                && chosen.as_deref().is_some_and(|id| self.has_own_php_ini(id));
            let corepack = self
                .installed
                .iter()
                .any(|row| row.id.is_some() && row.id == chosen && row.corepack);
            slots.push(PathSlotView {
                slot,
                commands: slot.commands_of(corepack),
                chosen,
                choices,
                found: self.path.found.get(&slot).cloned(),
                own_php_ini,
            });
        }
        TerminalPathView {
            slots,
            first_on_user_path: self.path.first,
            busy: self.path.busy,
            folder: self.paths.terminal_path(),
            command: PendevoCommandView {
                on: self.settings.pendevo_command,
                cli_found: self.path.cli_found,
                cli: self.cli_source().unwrap_or_default(),
                found: self.path.command_found.clone(),
                pipe: self.path.pipe_state.clone(),
            },
        }
    }

    /// Takes the keeper of the `pendevo` command's pipe from the app. When another Windows
    /// account holds the pipe, one error toast says so (design updates BI.2, 5.1p).
    ///
    /// * `keeper` - the keeper, which has tried once already.
    #[cfg(windows)]
    pub(super) fn attach_command_pipe(
        &mut self,
        keeper: std::sync::Arc<crate::command_pipe::PipeKeeper>,
    ) {
        self.path.pipe_state = keeper.state();
        self.path.pipe = Some(keeper);
        self.dirty = true;
        if matches!(self.path.pipe_state, CommandPipeState::OtherAccount { .. }) {
            self.notify_with_action(
                NoticeLevel::Error,
                "Another Windows account holds the pipe of the pendevo command, so the command cannot reach PenDevo.".to_owned(),
                Some(NoticeAction::OpenTerminalPath),
            );
        }
    }

    /// Tries again to serve the `pendevo` command's pipe (Try again, or the Terminal PATH
    /// page opening). Nothing happens while it is served.
    pub(super) fn retry_command_pipe(&mut self) {
        #[cfg(windows)]
        if let Some(keeper) = &self.path.pipe {
            let state = keeper.try_serve();
            if state != self.path.pipe_state {
                self.path.pipe_state = state;
                self.dirty = true;
            }
        }
    }

    /// Tells whether a PHP build has a `php.ini` PenDevo did not write.
    ///
    /// * `id` - the build id.
    fn has_own_php_ini(&self, id: &str) -> bool {
        let Some(row) = self
            .installed
            .iter()
            .find(|row| row.id.as_deref() == Some(id))
        else {
            return false;
        };
        match std::fs::read_to_string(row.folder.join("php.ini")) {
            Ok(text) => !text.starts_with(PHP_INI_MARK),
            Err(_) => false,
        }
    }
}

/// Tells Explorer and other programs that the environment changed, on its own thread: a
/// program that does not answer would hold the command thread for seconds.
fn tell_windows_about_the_change() {
    std::thread::spawn(broadcast_environment_change);
}
