//! The Windows NRPT rule that sends `<name>.<suffix>` lookups to PenDevo's DNS server
//! (milestone 10). Windows keeps the rule in the registry under
//! `HKLM\SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig`. Writing there
//! needs administrator rights, and PenDevo never runs elevated: Set up and Remove start one
//! elevated `cmd.exe` (one UAC prompt) that runs `reg.exe add` for each value by its System32
//! path, so no file that another program could swap is read (security review M2, design
//! updates BI.3). The user can also paste the same lines into an administrator prompt.

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use crate::platform::windows::{ElevatedOutcome, run_elevated, system_program};

/// The rule's key below `HKEY_LOCAL_MACHINE`. The fixed name lets PenDevo find and remove its own
/// rule without touching rules made by other programs.
pub const RULE_KEY: &str = "SYSTEM\\CurrentControlSet\\Services\\Dnscache\\Parameters\\DnsPolicyConfig\\{6A5E1F3C-2B7D-4C19-9E84-50454E44564F}";

/// The DNS server the rule points at (PenDevo's, see [`crate::dns::LISTEN`]).
pub const SERVER: &str = "127.0.0.1";

/// The `.reg` file earlier builds wrote to `<data>\etc\dns`; deleted at start when left over.
pub const OLD_REG_FILE: &str = "pendevo-dns-rule.reg";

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

/// The registry type of one of the rule's values, as `reg.exe add /t` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// `REG_DWORD`.
    Number,
    /// `REG_MULTI_SZ` with one string.
    List,
    /// `REG_SZ`, `reg.exe`'s default type.
    Text,
}

/// One value of the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleValue {
    pub name: &'static str,
    pub kind: ValueKind,
    /// The data as `reg.exe add /d` takes it: a number in decimal, or the text.
    pub data: String,
}

/// Returns the rule's values: the same values `Add-DnsClientNrptRule` writes.
///
/// * `suffix` - the suffix without its dot.
pub fn rule_values(suffix: &str) -> Vec<RuleValue> {
    let namespace = format!(".{suffix}");
    let value = |name: &'static str, kind: ValueKind, data: &str| RuleValue {
        name,
        kind,
        data: data.to_owned(),
    };
    vec![
        value("Version", ValueKind::Number, "2"),
        value("Name", ValueKind::List, &namespace),
        value("ConfigOptions", ValueKind::Number, "8"),
        value("GenericDNSServers", ValueKind::Text, SERVER),
        value("IPSECCARestriction", ValueKind::Text, ""),
        value(
            "DisplayName",
            ValueKind::Text,
            &format!("PenDevo {namespace}"),
        ),
        value("Comment", ValueKind::Text, "Added by PenDevo"),
    ]
}

/// Tells whether a suffix holds only letters, digits, dots and hyphens, so its values can go
/// on a `cmd.exe` line unchanged: no `%`, quote, `&` or other character that `cmd.exe` reads.
///
/// * `suffix` - the suffix without its dot.
fn is_plain(suffix: &str) -> bool {
    !suffix.is_empty()
        && suffix.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '.' || character == '-'
        })
}

/// Quotes a `reg.exe` argument for a `cmd.exe` line when it is empty or holds a space.
///
/// * `text` - a plain argument (see [`is_plain`]).
fn cmd_quoted(text: &str) -> String {
    if text.is_empty() || text.contains(' ') {
        format!("\"{text}\"")
    } else {
        text.to_owned()
    }
}

/// Returns the `reg.exe add` arguments after the key that set one value:
/// `/v <name> [/t <type>] /d <data> /f`, with the data quoted for `cmd.exe` when needed.
///
/// * `value` - the value.
fn add_tail(value: &RuleValue) -> String {
    let kind = match value.kind {
        ValueKind::Number => " /t REG_DWORD",
        ValueKind::List => " /t REG_MULTI_SZ",
        ValueKind::Text => "",
    };
    format!("/v {}{kind} /d {} /f", value.name, cmd_quoted(&value.data))
}

/// Tells the DNS Client service to read its rules again; without it a new rule waits for the
/// next policy refresh.
const RELOAD_ARGUMENTS: &str = "control Dnscache paramchange";

/// The lines a user pastes into Command Prompt opened as administrator to set the rule up by
/// hand (design updates BI.3): `set K=<key>`, one `reg.exe add "%K%" ...` line per value, then
/// `sc.exe control Dnscache paramchange`.
///
/// * `suffix` - the suffix without its dot.
///
/// Returns the lines joined by `\n`, without a line break after the last one.
pub fn by_hand_lines(suffix: &str) -> String {
    let mut lines = vec![format!("set K=HKLM\\{RULE_KEY}")];
    for value in rule_values(suffix) {
        lines.push(format!("reg.exe add \"%K%\" {}", add_tail(&value)));
    }
    lines.push(format!("sc.exe {RELOAD_ARGUMENTS}"));
    lines.join("\n")
}

/// The text Copy puts on the clipboard: the by-hand lines with Windows line breaks and one
/// after the last line, so a paste into Command Prompt runs them all.
///
/// * `lines` - from [`by_hand_lines`].
pub fn by_hand_copy(lines: &str) -> String {
    let mut text = lines.replace('\n', "\r\n");
    text.push_str("\r\n");
    text
}

/// The parameters of the one elevated `cmd.exe` that Set up runs: `reg.exe add` for each
/// value of the rule, then the DNS Client reload, each program by its System32 path. Every
/// value is a plain word (see [`is_plain`]), so `cmd.exe` passes it to `reg.exe` unchanged.
///
/// * `key` - the full key, such as `HKLM\SYSTEM\...`; tests pass a key below `HKCU`.
/// * `suffix` - the suffix without its dot.
/// * `reload` - whether to tell the DNS Client service at the end (not in tests).
///
/// Returns the parameters, or the message to show when the suffix holds other characters.
pub fn setup_parameters(key: &str, suffix: &str, reload: bool) -> Result<String, String> {
    if !is_plain(suffix) {
        return Err(format!(
            "The suffix .{suffix} holds characters a DNS rule cannot use."
        ));
    }
    let reg = system_program("reg.exe");
    let mut steps = Vec::new();
    for value in rule_values(suffix) {
        steps.push(format!(
            "\"{}\" add \"{key}\" {}",
            reg.display(),
            add_tail(&value)
        ));
    }
    if reload {
        steps.push(format!(
            "\"{}\" {RELOAD_ARGUMENTS}",
            system_program("sc.exe").display()
        ));
    }
    Ok(cmd_parameters(&steps.join(" && ")))
}

/// The parameters of the one elevated `cmd.exe` that Remove runs: `reg.exe delete` of the
/// rule's key, then the DNS Client reload.
pub fn remove_parameters() -> String {
    cmd_parameters(&format!(
        "\"{}\" delete \"HKLM\\{RULE_KEY}\" /f && \"{}\" {RELOAD_ARGUMENTS}",
        system_program("reg.exe").display(),
        system_program("sc.exe").display()
    ))
}

/// The command that removes the rule, as the user would type it in an administrator prompt.
pub fn remove_command() -> String {
    format!("reg.exe delete \"HKLM\\{RULE_KEY}\" /f && sc.exe {RELOAD_ARGUMENTS}")
}

/// The parameters for `cmd.exe` that run one line: `/d` skips AutoRun scripts, `/s /c` keeps
/// the inner quotes as written.
///
/// * `line` - the line.
pub fn cmd_parameters(line: &str) -> String {
    format!("/d /s /c \"{line}\"")
}

/// How long the elevated command may take after the UAC prompt was answered.
const ELEVATED_TIMEOUT: Duration = Duration::from_secs(120);

/// Runs a program as administrator, through one UAC prompt, and waits for it (Set up and
/// Remove of the DNS rule, Remove from system PATH). PenDevo itself stays unelevated. Call it
/// on a worker thread: it waits up to two minutes.
///
/// * `program` - the program by its full path, such as System32's `cmd.exe` or `reg.exe`.
/// * `parameters` - its command line after the program.
///
/// Returns `Ok(())` when it ended with exit code 0, or the message to show the user.
pub fn run_as_admin(program: &Path, parameters: &str) -> Result<(), String> {
    let outcome = run_elevated(
        program.as_os_str(),
        OsStr::new(parameters),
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

    #[test]
    fn the_rule_values_are_those_of_the_old_reg_file() {
        // The old `.reg` file held: Version dword 2, Name hex(7) ".test", ConfigOptions
        // dword 8, GenericDNSServers "127.0.0.1", IPSECCARestriction "", DisplayName
        // "PenDevo .test", Comment "Added by PenDevo".
        let values: Vec<(&str, ValueKind, String)> = rule_values("test")
            .into_iter()
            .map(|value| (value.name, value.kind, value.data))
            .collect();
        assert_eq!(
            values,
            vec![
                ("Version", ValueKind::Number, "2".to_owned()),
                ("Name", ValueKind::List, ".test".to_owned()),
                ("ConfigOptions", ValueKind::Number, "8".to_owned()),
                ("GenericDNSServers", ValueKind::Text, "127.0.0.1".to_owned()),
                ("IPSECCARestriction", ValueKind::Text, String::new()),
                ("DisplayName", ValueKind::Text, "PenDevo .test".to_owned()),
                ("Comment", ValueKind::Text, "Added by PenDevo".to_owned()),
            ]
        );
    }

    #[test]
    fn the_by_hand_lines_match_the_design() {
        let lines = by_hand_lines("test");
        assert_eq!(
            lines,
            "set K=HKLM\\SYSTEM\\CurrentControlSet\\Services\\Dnscache\\Parameters\\DnsPolicyConfig\\{6A5E1F3C-2B7D-4C19-9E84-50454E44564F}\n\
             reg.exe add \"%K%\" /v Version /t REG_DWORD /d 2 /f\n\
             reg.exe add \"%K%\" /v Name /t REG_MULTI_SZ /d .test /f\n\
             reg.exe add \"%K%\" /v ConfigOptions /t REG_DWORD /d 8 /f\n\
             reg.exe add \"%K%\" /v GenericDNSServers /d 127.0.0.1 /f\n\
             reg.exe add \"%K%\" /v IPSECCARestriction /d \"\" /f\n\
             reg.exe add \"%K%\" /v DisplayName /d \"PenDevo .test\" /f\n\
             reg.exe add \"%K%\" /v Comment /d \"Added by PenDevo\" /f\n\
             sc.exe control Dnscache paramchange"
        );
        let copied = by_hand_copy(&lines);
        assert!(copied.ends_with("sc.exe control Dnscache paramchange\r\n"));
        // Nine lines, each ending in a line break.
        assert_eq!(copied.matches("\r\n").count(), 9);
        assert!(!copied.contains("\r\n\r\n"));
    }

    #[test]
    fn the_elevated_line_names_system_programs_by_full_path() {
        let parameters = setup_parameters(&format!("HKLM\\{RULE_KEY}"), "test", true).unwrap();
        let reg = system_program("reg.exe").display().to_string();
        let sc = system_program("sc.exe").display().to_string();
        assert!(parameters.starts_with(&format!("/d /s /c \"\"{reg}\" add \"HKLM\\SYSTEM\\")));
        assert_eq!(parameters.matches(&format!("\"{reg}\" add")).count(), 7);
        assert!(parameters.ends_with(&format!(" && \"{sc}\" control Dnscache paramchange\"")));
        assert!(!parameters.contains('%'));
        assert!(remove_parameters().contains(&format!("\"{reg}\" delete \"HKLM\\SYSTEM\\")));
        // A suffix cmd.exe would read differently is refused.
        assert!(setup_parameters("HKLM\\x", "te%st%", true).is_err());
        assert!(setup_parameters("HKLM\\x", "a&b", true).is_err());
    }

    /// Runs the Set up line unelevated against a test key below `HKCU` and reads the values
    /// back: `cmd.exe` and `reg.exe` write exactly the rule's values.
    #[test]
    fn the_setup_line_writes_the_rule_values() {
        use crate::platform::windows::read_user_value;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Registry::{REG_DWORD, REG_MULTI_SZ, REG_SZ};

        let sub_key = format!("Software\\PenDevoTest-nrpt-{}", std::process::id());
        let key = format!("HKCU\\{sub_key}");
        let parameters = setup_parameters(&key, "test", false).unwrap();
        let status = std::process::Command::new(system_program("cmd.exe"))
            .raw_arg(&parameters)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        let read = |name: &str| read_user_value(&sub_key, name).unwrap();
        let found: Vec<Option<(String, u32)>> = [
            "Version",
            "Name",
            "ConfigOptions",
            "GenericDNSServers",
            "IPSECCARestriction",
            "DisplayName",
            "Comment",
        ]
        .iter()
        .map(|name| read(name))
        .collect();
        let _ = std::process::Command::new(system_program("reg.exe"))
            .args(["delete", key.as_str(), "/f"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        assert!(status.success(), "{status:?}");
        let expected = [
            ("2", REG_DWORD),
            (".test", REG_MULTI_SZ),
            ("8", REG_DWORD),
            ("127.0.0.1", REG_SZ),
            ("", REG_SZ),
            ("PenDevo .test", REG_SZ),
            ("Added by PenDevo", REG_SZ),
        ];
        let expected: Vec<Option<(String, u32)>> = expected
            .iter()
            .map(|(text, kind)| Some(((*text).to_owned(), *kind)))
            .collect();
        assert_eq!(found, expected);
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
    fn the_remove_command_is_readable() {
        assert!(remove_command().starts_with("reg.exe delete \"HKLM\\SYSTEM\\"));
        assert_eq!(cmd_parameters("a \"b\""), "/d /s /c \"a \"b\"\"");
    }
}
