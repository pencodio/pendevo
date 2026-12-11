//! What the command says when the user presses Ctrl+C while it waits (roadmap 42.3). The work
//! it asked for goes on in PenDevo without it, except a share that is not live yet: PenDevo
//! stops that one when the command goes, so nothing stays public behind a command that was
//! given up.

use pendevo_core::platform::windows::exit_on_ctrl_c_with_note;

use pendevo_core::command_pipe::protocol::Action;

use crate::args::{Command, ComponentsCommand, DbCommand, ExtAction};
use crate::exit;

/// Makes Ctrl+C print what goes on in PenDevo and how to follow it, then end the command with
/// exit code 1, for a command that waits for work. Commands that only read leave Ctrl+C as
/// it is.
///
/// * `command` - the command about to run.
pub(crate) fn arm(command: &Command) {
    if let Some(note) = note(command) {
        // Without the handler Ctrl+C still ends the command; only the note is missing.
        let code = i32::try_from(exit::FAILED).unwrap_or(1);
        let _ = exit_on_ctrl_c_with_note(code, note);
    }
}

/// Returns the line Ctrl+C prints while a command waits, or `None` for a command that does
/// not wait for work in PenDevo.
///
/// * `command` - the command.
pub(crate) fn note(command: &Command) -> Option<String> {
    let (work, follow) = match command {
        Command::Control { action, .. } => {
            let work = match action {
                Action::Start => "the start",
                Action::Stop => "the stop",
                Action::Restart => "the restart",
            };
            (work, "`pendevo list` shows where it stands".to_owned())
        }
        Command::Poweroff => (
            "stopping everything",
            "`pendevo list` shows where it stands".to_owned(),
        ),
        Command::Db(db) => match db {
            DbCommand::List { .. } | DbCommand::Backups { .. } => return None,
            DbCommand::Create { .. } => (
                "creating the database",
                "`pendevo db list` shows it once it is there".to_owned(),
            ),
            DbCommand::Drop { .. } => (
                "the drop",
                "`pendevo db list` shows it once it is gone".to_owned(),
            ),
            DbCommand::Backup { .. } | DbCommand::Export { .. } => (
                "the backup",
                "`pendevo db backups` lists it once it is done".to_owned(),
            ),
            DbCommand::Import { .. } => ("the import", task_list()),
            DbCommand::Restore { .. } => ("the restore", task_list()),
        },
        Command::Components(components) => match components {
            ComponentsCommand::List { .. } => return None,
            ComponentsCommand::Install { .. } => (
                "the download",
                "`pendevo components list` shows it once it is installed".to_owned(),
            ),
            ComponentsCommand::Rescan => (
                "the scan",
                "`pendevo components list` shows what it found".to_owned(),
            ),
            ComponentsCommand::Refresh { .. } => (
                "the check for new versions",
                "`pendevo components list` shows what it found".to_owned(),
            ),
        },
        Command::Ext {
            action: ExtAction::List,
            ..
        } => return None,
        Command::Ext { .. } => (
            "the change",
            "`pendevo ext list` shows where it stands".to_owned(),
        ),
        Command::Create(_) => (
            "creating the project",
            "`pendevo list` shows it once it is there".to_owned(),
        ),
        Command::Config { .. } => (
            "the change (and any download it needs)",
            "`pendevo config` shows the settings".to_owned(),
        ),
        Command::Live { on: None, .. } => return None,
        Command::Live { .. } => ("the change", "`pendevo live` shows the state".to_owned()),
        Command::Delete { .. } => (
            "the delete",
            "`pendevo list` shows it once it is gone".to_owned(),
        ),
        Command::Park { .. } | Command::Unpark { .. } => (
            "the change",
            "`pendevo parked` shows it once it is saved".to_owned(),
        ),
        Command::Share { .. } => {
            return Some(
                "Stopped waiting. A share this command started is stopped before it goes live, \
                 so nothing is public; a share that was there already is left as it is \
                 (`pendevo describe` shows it)."
                    .to_owned(),
            );
        }
        Command::StopShare { .. } => (
            "ending the share",
            "`pendevo describe` shows whether it is still shared".to_owned(),
        ),
        Command::Update { check: true, .. } => (
            "the check for updates",
            "`pendevo update --check` shows its result".to_owned(),
        ),
        Command::Update { yes: true, .. } => (
            "the update",
            "`pendevo version` shows the version once PenDevo has restarted".to_owned(),
        ),
        Command::Update { .. }
        | Command::List
        | Command::Describe { .. }
        | Command::Launch { .. }
        | Command::Logs { .. }
        | Command::Exec { .. }
        | Command::Parked
        | Command::Version
        | Command::Help { .. } => return None,
    };
    Some(format!(
        "Stopped waiting: {work} goes on in PenDevo. Follow it in PenDevo's window; {follow}."
    ))
}

/// How to follow a database import or restore.
fn task_list() -> String {
    "the task list on its Databases page shows its end".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse;

    /// Reads a command line typed as one string.
    fn command(line: &str) -> Command {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse(&words).unwrap().command
    }

    #[test]
    fn ctrl_c_says_the_work_goes_on_and_how_to_follow_it() {
        let import = note(&command("db import shop a.sql --yes")).unwrap();
        assert!(
            import.starts_with("Stopped waiting: the import goes on in PenDevo."),
            "{import}"
        );
        assert!(import.contains("task list"), "{import}");
        let start = note(&command("start shop")).unwrap();
        assert!(start.contains("the start goes on"), "{start}");
        assert!(start.contains("`pendevo list`"), "{start}");
        let install = note(&command("components install node 22")).unwrap();
        assert!(install.contains("the download goes on"), "{install}");
        let live = note(&command("live on shop")).unwrap();
        assert!(live.contains("the change goes on"), "{live}");
    }

    #[test]
    fn ctrl_c_on_a_share_says_it_is_stopped_before_it_goes_live() {
        let share = note(&command("share shop --yes")).unwrap();
        assert!(share.contains("nothing is public"), "{share}");
        assert!(!share.contains("goes on"), "{share}");
    }

    #[test]
    fn commands_that_only_read_keep_ctrl_c_as_it_is() {
        for line in [
            "list",
            "describe shop",
            "db list",
            "db backups",
            "version",
            "parked",
            "live",
            "live shop",
        ] {
            assert_eq!(note(&command(line)), None, "{line}");
        }
    }
}
