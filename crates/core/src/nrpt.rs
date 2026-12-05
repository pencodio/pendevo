//! The Windows NRPT rule that sends `<name>.<suffix>` lookups to PenDevo's DNS server
//! (milestone 10). Windows keeps the rule in the registry under
//! `HKLM\SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig`. Writing there
//! needs administrator rights, and PenDevo never runs elevated: Set up and Remove start one
//! elevated command (one UAC prompt) that the user can also read and run by hand.

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use crate::platform::windows::{ElevatedOutcome, run_elevated};

/// The rule's key below `HKEY_LOCAL_MACHINE`. The fixed name lets PenDevo find and remove its own
/// rule without touching rules made by other programs.
pub const RULE_KEY: &str = "SYSTEM\\CurrentControlSet\\Services\\Dnscache\\Parameters\\DnsPolicyConfig\\{6A5E1F3C-2B7D-4C19-9E84-50454E44564F}";

/// The DNS server the rule points at (PenDevo's, see [`crate::dns::LISTEN`]).
pub const SERVER: &str = "127.0.0.1";

/// The file name of the rule, written to `<data>\etc\dns`.
pub const REG_FILE: &str = "pendevo-dns-rule.reg";

/// What Windows has for PenDevo's rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RuleState {
    /// Not read yet.
    #[default]
    Unknown,
    /// There is no rule: `<name>.<suffix>` does not resolve.
    Missing,
    /// The rule sends the current suffix to PenDevo's DNS server.
    Active,
    /// The rule is there but for another suffix or server (the suffix changed since).
    Outdated {
        /// The suffixes the rule covers, such as `.test`.
        names: Vec<String>,
    },
}

/// Compares what the registry holds with the rule PenDevo wants.
///
/// * `names` - the rule's `Name` values (`.test`), or `None` when the rule is missing.
/// * `server` - the rule's `GenericDNSServers` value.
/// * `suffix` - the current suffix without its dot.
///
/// Returns the rule's state.
pub fn state_of(names: Option<&[String]>, server: &str, suffix: &str) -> RuleState {
    let Some(names) = names else {
        return RuleState::Missing;
    };
    let wanted = format!(".{suffix}");
    let covers = names.iter().any(|name| name.eq_ignore_ascii_case(&wanted));
    if covers && server.trim() == SERVER {
        RuleState::Active
    } else {
        RuleState::Outdated {
            names: names.to_vec(),
        }
    }
}

/// Builds the `.reg` file of the rule: the same values `Add-DnsClientNrptRule` writes. The file is
/// UTF-16 with a byte order mark, as `reg.exe import` expects for version 5 files.
///
/// * `suffix` - the suffix without its dot.
///
/// Returns the file's bytes.
pub fn reg_file(suffix: &str) -> Vec<u8> {
    let namespace = format!(".{suffix}");
    let mut multi = String::new();
    for unit in namespace.encode_utf16().chain([0u16, 0u16]) {
        for byte in unit.to_le_bytes() {
            if !multi.is_empty() {
                multi.push(',');
            }
            multi.push_str(&format!("{byte:02x}"));
        }
    }
    let text = format!(
        "Windows Registry Editor Version 5.00\r\n\r\n\
         ; PenDevo: send {namespace} lookups to PenDevo's DNS server on {SERVER}.\r\n\
         ; Remove it in PenDevo (Settings > Web proxy) or with:\r\n\
         ; reg.exe delete \"HKLM\\{RULE_KEY}\" /f\r\n\r\n\
         [HKEY_LOCAL_MACHINE\\{RULE_KEY}]\r\n\
         \"Version\"=dword:00000002\r\n\
         \"Name\"=hex(7):{multi}\r\n\
         \"ConfigOptions\"=dword:00000008\r\n\
         \"GenericDNSServers\"=\"{SERVER}\"\r\n\
         \"IPSECCARestriction\"=\"\"\r\n\
         \"DisplayName\"=\"PenDevo {namespace}\"\r\n\
         \"Comment\"=\"Added by PenDevo\"\r\n"
    );
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// Tells the DNS Client service to read its rules again; without it a new rule waits for the
/// next policy refresh.
const RELOAD: &str = "sc.exe control Dnscache paramchange";

/// The command that sets up the rule, as the user would type it in an administrator prompt.
///
/// * `file` - the `.reg` file written by [`reg_file`].
pub fn setup_command(file: &Path) -> String {
    format!("reg.exe import \"{}\" && {RELOAD}", file.display())
}

/// The command that removes the rule, as the user would type it in an administrator prompt.
pub fn remove_command() -> String {
    format!("reg.exe delete \"HKLM\\{RULE_KEY}\" /f && {RELOAD}")
}

/// The parameters for `cmd.exe` that run one of the commands above: `/d` skips AutoRun
/// scripts, `/s /c` keeps the inner quotes as written.
///
/// * `command` - [`setup_command`] or [`remove_command`].
pub fn cmd_parameters(command: &str) -> String {
    format!("/d /s /c \"{command}\"")
}

/// How long the elevated command may take after the UAC prompt was answered.
const ELEVATED_TIMEOUT: Duration = Duration::from_secs(120);

/// Runs a command in `cmd.exe` as administrator, through one UAC prompt, and waits for it
/// (Set up and Remove of the DNS rule, Remove from system PATH). PenDevo itself stays
/// unelevated. Call it on a worker thread: it waits up to two minutes.
///
/// * `command` - the command, such as [`setup_command`].
///
/// Returns `Ok(())` when it ended with exit code 0, or the message to show the user.
pub fn run_elevated_cmd(command: &str) -> Result<(), String> {
    let parameters = cmd_parameters(command);
    let outcome = run_elevated(
        OsStr::new("cmd.exe"),
        OsStr::new(&parameters),
        ELEVATED_TIMEOUT,
    );
    match outcome {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(bytes: &[u8]) -> String {
        assert_eq!(&bytes[0..2], &[0xFF, 0xFE], "UTF-16 byte order mark");
        let mut units = Vec::new();
        for pair in bytes[2..].chunks(2) {
            units.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn the_reg_file_holds_the_rule() {
        let text = text_of(&reg_file("test"));
        assert!(text.starts_with("Windows Registry Editor Version 5.00\r\n"));
        assert!(text.contains(&format!("[HKEY_LOCAL_MACHINE\\{RULE_KEY}]")));
        // ".test" in UTF-16 with two closing zeros.
        assert!(
            text.contains("\"Name\"=hex(7):2e,00,74,00,65,00,73,00,74,00,00,00,00,00\r\n"),
            "{text}"
        );
        assert!(text.contains("\"GenericDNSServers\"=\"127.0.0.1\""));
        assert!(text.contains("\"ConfigOptions\"=dword:00000008"));
    }

    #[test]
    fn the_state_compares_suffix_and_server() {
        let test = vec![".test".to_owned()];
        assert_eq!(state_of(None, "", "test"), RuleState::Missing);
        assert_eq!(
            state_of(Some(&test), "127.0.0.1", "test"),
            RuleState::Active
        );
        assert_eq!(
            state_of(Some(&test), "127.0.0.1", "lab"),
            RuleState::Outdated {
                names: test.clone()
            }
        );
        assert!(matches!(
            state_of(Some(&test), "10.0.0.1", "test"),
            RuleState::Outdated { .. }
        ));
    }

    #[test]
    fn the_commands_are_readable() {
        let file = Path::new("D:\\Pen Devo\\data\\etc\\dns\\pendevo-dns-rule.reg");
        let setup = setup_command(file);
        assert_eq!(
            setup,
            "reg.exe import \"D:\\Pen Devo\\data\\etc\\dns\\pendevo-dns-rule.reg\" && sc.exe control Dnscache paramchange"
        );
        assert!(remove_command().starts_with("reg.exe delete \"HKLM\\SYSTEM\\"));
        assert_eq!(cmd_parameters("a \"b\""), "/d /s /c \"a \"b\"\"");
    }
}
