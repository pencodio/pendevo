//! The custom domain suffix in the engine (milestone 10): PenDevo's DNS server and the Windows
//! NRPT rule that points at it.

use std::ffi::OsStr;
use std::time::Duration;

use super::{Core, Event};
use crate::api::NoticeLevel;
use crate::nrpt::{self, RuleState};
use crate::platform::windows::{ElevatedOutcome, read_machine_strings, run_elevated};

/// How long the elevated command may take after the UAC prompt was answered.
const ELEVATED_TIMEOUT: Duration = Duration::from_secs(120);

/// Reads PenDevo's NRPT rule from the registry.
///
/// * `suffix` - the current suffix without its dot.
///
/// Returns the rule's state; a registry error counts as unknown.
pub(super) fn read_rule_state(suffix: &str) -> RuleState {
    let names = match read_machine_strings(nrpt::RULE_KEY, "Name", true) {
        Ok(names) => names,
        Err(_) => return RuleState::Unknown,
    };
    let server = read_machine_strings(nrpt::RULE_KEY, "GenericDNSServers", false)
        .ok()
        .flatten()
        .and_then(|values| values.into_iter().next())
        .unwrap_or_default();
    nrpt::state_of(names.as_deref(), &server, suffix)
}

impl Core {
    /// Starts, updates or stops the DNS server to match the domain suffix: it runs only for a
    /// suffix other than `.localhost`, which Windows resolves on its own. Reads the rule's
    /// state again too.
    pub(super) fn sync_dns(&mut self) {
        let suffix = self.settings.proxy.domain_suffix.clone();
        self.dirty = true;
        self.refresh_dns_rule();
        if suffix == crate::domains::DEFAULT_SUFFIX {
            self.dns = None;
            self.dns_error = None;
            return;
        }
        if let Some(server) = &self.dns {
            server.set_suffix(&suffix);
            return;
        }
        match crate::dns::DnsServer::start(self.dns_address, &suffix) {
            Ok(server) => {
                self.dns = Some(server);
                self.dns_error = None;
            }
            Err(error) => {
                let message = format!(
                    "PenDevo's DNS server could not listen on {}: {error}. .{suffix} names will not resolve until it can.",
                    self.dns_address
                );
                self.dns_error = Some(message.clone());
                self.notify(NoticeLevel::Error, message);
            }
        }
    }

    /// Reads the NRPT rule's state again (after a change, or when the window gets focus, as the
    /// user may have run the command by hand).
    pub(super) fn refresh_dns_rule(&mut self) {
        let state = read_rule_state(&self.settings.proxy.domain_suffix);
        if state != self.dns_rule {
            self.dns_rule = state;
            self.dirty = true;
        }
    }

    /// Returns the `.reg` file of the rule for the current suffix, written to `<data>\etc\dns`.
    pub(super) fn dns_rule_file(&self) -> std::path::PathBuf {
        self.paths.etc().join("dns").join(nrpt::REG_FILE)
    }

    /// The command Set up runs, as shown to the user.
    pub(super) fn dns_setup_command(&self) -> String {
        nrpt::setup_command(&self.dns_rule_file())
    }

    /// Sets up or removes the NRPT rule through one elevated command (one UAC prompt).
    ///
    /// * `set_up` - true for Set up, false for Remove.
    pub(super) fn change_dns_rule(&mut self, set_up: bool) {
        if self.dns_rule_busy {
            return;
        }
        let suffix = self.settings.proxy.domain_suffix.clone();
        if set_up && suffix == crate::domains::DEFAULT_SUFFIX {
            self.notify(
                NoticeLevel::Info,
                ".localhost needs no DNS rule; Windows resolves it on its own.".to_owned(),
            );
            return;
        }
        // Read the registry again first: a rule that is already right (or already gone) needs
        // no Windows prompt.
        self.refresh_dns_rule();
        if set_up && self.dns_rule == RuleState::Active {
            self.notify(
                NoticeLevel::Info,
                format!("The DNS rule for .{suffix} is already set up."),
            );
            return;
        }
        if !set_up && self.dns_rule == RuleState::Missing {
            self.notify(
                NoticeLevel::Info,
                "There is no DNS rule to remove.".to_owned(),
            );
            return;
        }
        let command = if set_up {
            let file = self.dns_rule_file();
            let written = match file.parent() {
                Some(folder) => std::fs::create_dir_all(folder)
                    .and_then(|()| std::fs::write(&file, nrpt::reg_file(&suffix))),
                None => Ok(()),
            };
            if let Err(error) = written {
                self.notify(
                    NoticeLevel::Error,
                    format!("Cannot write {}: {error}", file.display()),
                );
                return;
            }
            nrpt::setup_command(&file)
        } else {
            nrpt::remove_command()
        };
        self.dns_rule_busy = true;
        self.dirty = true;
        let events = self.events.clone();
        std::thread::spawn(move || {
            let parameters = nrpt::cmd_parameters(&command);
            let outcome = run_elevated(
                OsStr::new("cmd.exe"),
                OsStr::new(&parameters),
                ELEVATED_TIMEOUT,
            );
            let result = match outcome {
                Ok(ElevatedOutcome::Exited(0)) => Ok(()),
                Ok(ElevatedOutcome::Exited(code)) => {
                    Err(format!("The command ended with exit code {code}."))
                }
                Ok(ElevatedOutcome::Cancelled) => {
                    Err("Nothing changed: the Windows prompt was cancelled.".to_owned())
                }
                Ok(ElevatedOutcome::TimedOut) => {
                    Err("The command did not finish within two minutes.".to_owned())
                }
                Err(error) => Err(format!("The command did not start: {error}")),
            };
            let _ = events.send(Event::DnsRuleDone { set_up, result });
        });
    }

    /// Applies the end of Set up or Remove.
    ///
    /// * `set_up` - which of the two ran.
    /// * `result` - the error message when it failed.
    pub(super) fn on_dns_rule_done(&mut self, set_up: bool, result: Result<(), String>) {
        self.dns_rule_busy = false;
        self.dirty = true;
        self.refresh_dns_rule();
        let suffix = self.settings.proxy.domain_suffix.clone();
        match result {
            Ok(()) if set_up => self.notify(
                NoticeLevel::Success,
                format!("DNS rule set up: Windows now asks PenDevo for .{suffix} names."),
            ),
            Ok(()) => self.notify(NoticeLevel::Success, "DNS rule removed.".to_owned()),
            Err(message) => {
                let action = if set_up { "set up" } else { "removed" };
                self.notify(
                    NoticeLevel::Error,
                    format!("The DNS rule was not {action}. {message}"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reading HKLM needs no administrator rights, so the state is never "unknown" here.
    #[test]
    fn the_rule_state_can_be_read_without_elevation() {
        assert_ne!(read_rule_state("test"), RuleState::Unknown);
    }
}
