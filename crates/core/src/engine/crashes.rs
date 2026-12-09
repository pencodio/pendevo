//! Crash toasts (spec: "Auto-restart only where it is safe"): when a service that was
//! running stops on its own and no automatic restart follows, one error toast says so, with
//! View log and Restart buttons. A failed start is not reported here; the start reports it.

use std::collections::HashSet;

use crate::api::{
    InstanceView, NoticeAction, NoticeLevel, ProcessKind, ProcessState, ProjectView, SharedService,
};

use super::Core;

/// Remembers which services reached Running, so each crash after that gets one toast.
#[derive(Debug, Default)]
pub(super) struct CrashWatch {
    /// Keys of the services that ran and have not stopped since.
    running: HashSet<String>,
}

impl CrashWatch {
    /// Looks at the current state of one service.
    ///
    /// * `key` - a key unique to the service.
    /// * `state` - its state now.
    ///
    /// Returns `Some(exit code)` when the service ran before and has now crashed for good,
    /// so a toast is due; `None` otherwise.
    fn look(&mut self, key: String, state: &ProcessState) -> Option<Option<u32>> {
        match state {
            ProcessState::Running => {
                self.running.insert(key);
                None
            }
            // An automatic restart is on its way, or under way.
            ProcessState::Starting
            | ProcessState::Crashed {
                will_restart: true, ..
            } => None,
            ProcessState::Crashed {
                will_restart: false,
                exit_code,
                ..
            } => {
                if self.running.remove(&key) {
                    Some(*exit_code)
                } else {
                    None
                }
            }
            _ => {
                self.running.remove(&key);
                None
            }
        }
    }
}

/// Returns the message of a crash toast.
///
/// * `what` - the service, for example "mysql-8.4" or "next dev of shop-next".
/// * `exit_code` - the exit code, when there is one.
fn crash_text(what: &str, exit_code: Option<u32>) -> String {
    let code = match exit_code {
        Some(code) => format!(" (exit code {code})"),
        None => String::new(),
    };
    format!("{what} stopped unexpectedly{code}. Check its log, then restart it.")
}

impl Core {
    /// Adds a toast for each service that crashed since the last snapshot.
    ///
    /// * `projects` - the project views about to be published.
    /// * `instances` - the instance views.
    /// * `proxy` - the Web proxy view.
    /// * `mailpit` - the Mailpit view.
    pub(super) fn notice_crashes(
        &mut self,
        projects: &[ProjectView],
        instances: &[InstanceView],
        proxy: &SharedService,
        mailpit: &SharedService,
    ) {
        let mut crashes: Vec<(String, NoticeAction)> = Vec::new();
        for view in projects {
            let project = &view.project.name;
            for process in &view.processes {
                if process.kind == ProcessKind::Install {
                    continue;
                }
                let key = format!("process:{}:{}", project.as_str(), process.key);
                if let Some(exit_code) = self.crash_watch.look(key, &process.state) {
                    let what = format!("{} of {}", process.label, project.as_str());
                    let action = NoticeAction::Process {
                        project: project.clone(),
                        process: process.key.clone(),
                    };
                    crashes.push((crash_text(&what, exit_code), action));
                }
            }
        }
        for view in instances {
            let name = view.name();
            let key = format!("instance:{name}");
            if let Some(exit_code) = self.crash_watch.look(key, &view.state) {
                let action = NoticeAction::Instance(name.to_owned());
                crashes.push((crash_text(name, exit_code), action));
            }
        }
        if let Some(exit_code) = self.crash_watch.look("proxy".to_owned(), &proxy.state) {
            crashes.push((crash_text("The Web proxy", exit_code), NoticeAction::Proxy));
        }
        if let Some(exit_code) = self.crash_watch.look("mailpit".to_owned(), &mailpit.state) {
            crashes.push((crash_text("Mailpit", exit_code), NoticeAction::Mailpit));
        }
        for (text, action) in crashes {
            self.notify_with_action(NoticeLevel::Error, text, Some(action));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crashed(will_restart: bool) -> ProcessState {
        ProcessState::Crashed {
            reason: "exited".to_owned(),
            exit_code: Some(1),
            will_restart,
        }
    }

    #[test]
    fn only_a_crash_after_running_gets_one_toast() {
        let mut watch = CrashWatch::default();
        let key = || "instance:mysql".to_owned();
        // A failed start: never ran, no toast.
        assert_eq!(watch.look(key(), &ProcessState::Starting), None);
        assert_eq!(watch.look(key(), &crashed(false)), None);
        // Runs, then crashes: one toast, not repeated on the next snapshot.
        assert_eq!(watch.look(key(), &ProcessState::Running), None);
        assert_eq!(watch.look(key(), &crashed(false)), Some(Some(1)));
        assert_eq!(watch.look(key(), &crashed(false)), None);
        // Automatic restarts that end in a crash: one toast at the end.
        assert_eq!(watch.look(key(), &ProcessState::Running), None);
        assert_eq!(watch.look(key(), &crashed(true)), None);
        assert_eq!(watch.look(key(), &ProcessState::Starting), None);
        assert_eq!(watch.look(key(), &crashed(false)), Some(Some(1)));
        // Stopped by the user: no toast.
        assert_eq!(watch.look(key(), &ProcessState::Running), None);
        assert_eq!(watch.look(key(), &ProcessState::Stopping), None);
        assert_eq!(watch.look(key(), &ProcessState::Stopped), None);
        assert_eq!(watch.look(key(), &crashed(false)), None);
    }

    #[test]
    fn crash_text_names_the_exit_code_when_there_is_one() {
        assert_eq!(
            crash_text("mysql-8.4", Some(3)),
            "mysql-8.4 stopped unexpectedly (exit code 3). Check its log, then restart it."
        );
        assert_eq!(
            crash_text("Mailpit", None),
            "Mailpit stopped unexpectedly. Check its log, then restart it."
        );
    }
}
