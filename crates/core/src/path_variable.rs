//! The PATH variable as text (roadmap milestone 21): adding and removing PenDevo's folders,
//! removing another folder from the system PATH, and finding which folder answers a command
//! in a new terminal. Reading and writing the registry is in `platform::windows`.

use std::path::{Path, PathBuf};

/// The extensions Windows tries when `PATHEXT` is not set.
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

/// Where a folder on PATH comes from. A new terminal gets the system PATH first, then the
/// user's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    System,
    User,
}

/// The program a new terminal runs for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The PATH folder it is in, as listed (expanded).
    pub folder: PathBuf,
    /// The program file, such as `C:\xampp\php\php.exe`.
    pub file: PathBuf,
    pub origin: Origin,
}

/// Splits a PATH value into its folders, dropping empty entries and surrounding quotes.
///
/// * `value` - the value, such as `C:\a;C:\b`.
pub fn split(value: &str) -> Vec<String> {
    let mut folders = Vec::new();
    for part in value.split(';') {
        let folder = part.trim().trim_matches('"').trim();
        if !folder.is_empty() {
            folders.push(folder.to_owned());
        }
    }
    folders
}

/// Tells whether two PATH entries name the same folder: letter case, slashes and a trailing
/// backslash do not count.
///
/// * `first` - one entry.
/// * `second` - the other.
pub fn same_folder(first: &str, second: &str) -> bool {
    normalise(first) == normalise(second)
}

/// Returns an entry in a form that compares equal for the same folder.
fn normalise(entry: &str) -> String {
    let lower = entry.trim().replace('/', "\\").to_lowercase();
    lower.trim_end_matches('\\').to_owned()
}

/// Puts PenDevo's folders at the front of a PATH value, in order, and drops any other copy
/// of them further down.
///
/// * `value` - the current value.
/// * `entries` - PenDevo's folders.
///
/// Returns the new value.
pub fn with_entries_first(value: &str, entries: &[String]) -> String {
    let mut folders: Vec<String> = entries.to_vec();
    for folder in split(value) {
        if !entries.iter().any(|entry| same_folder(entry, &folder)) {
            folders.push(folder);
        }
    }
    folders.join(";")
}

/// Removes PenDevo's folders from a PATH value.
///
/// * `value` - the current value.
/// * `entries` - PenDevo's folders.
///
/// Returns the new value, which may be empty.
pub fn without_entries(value: &str, entries: &[String]) -> String {
    let mut folders = Vec::new();
    for folder in split(value) {
        if !entries.iter().any(|entry| same_folder(entry, &folder)) {
            folders.push(folder);
        }
    }
    folders.join(";")
}

/// Tells whether a PATH value starts with PenDevo's folders, in order.
///
/// * `value` - the current value.
/// * `entries` - PenDevo's folders.
pub fn starts_with_entries(value: &str, entries: &[String]) -> bool {
    let folders = split(value);
    if folders.len() < entries.len() {
        return false;
    }
    entries
        .iter()
        .zip(folders.iter())
        .all(|(entry, folder)| same_folder(entry, folder))
}

/// Removes every entry that names one folder from a PATH value. Entries are compared after
/// `%VARIABLES%` are expanded, as Windows reads them; the others keep their written form.
///
/// * `value` - the value as the registry keeps it.
/// * `folder` - the folder to remove, expanded.
/// * `expand` - expands `%VARIABLES%` in one entry.
///
/// Returns the new value, and whether anything was removed.
pub fn without_folder(
    value: &str,
    folder: &Path,
    expand: impl Fn(&str) -> String,
) -> (String, bool) {
    let target = folder.to_string_lossy();
    let mut kept = Vec::new();
    let mut removed = false;
    for entry in split(value) {
        if same_folder(&expand(&entry), &target) {
            removed = true;
        } else {
            kept.push(entry);
        }
    }
    (kept.join(";"), removed)
}

/// Returns the extensions a terminal tries for a command, in order, from `PATHEXT`.
///
/// * `pathext` - the `PATHEXT` value, if set.
pub fn extensions(pathext: Option<&str>) -> Vec<String> {
    let value = match pathext {
        Some(text) if !text.trim().is_empty() => text,
        _ => DEFAULT_PATHEXT,
    };
    let mut list = Vec::new();
    for part in value.split(';') {
        let extension = part.trim();
        if !extension.is_empty() {
            list.push(extension.to_lowercase());
        }
    }
    list
}

/// Finds the program a new terminal runs for a command: the first folder, system PATH
/// first, that holds the command with one of the extensions.
///
/// * `system` - the folders of the system PATH, expanded.
/// * `user` - the folders of the user PATH, expanded.
/// * `command` - the command, such as `php`.
/// * `extensions` - from [`extensions`].
/// * `is_file` - tells whether a file exists; [`Path::is_file`] in the app, a fake in tests.
pub fn find_command(
    system: &[String],
    user: &[String],
    command: &str,
    extensions: &[String],
    is_file: impl Fn(&Path) -> bool,
) -> Option<Found> {
    let all = system
        .iter()
        .map(|folder| (folder, Origin::System))
        .chain(user.iter().map(|folder| (folder, Origin::User)));
    for (folder, origin) in all {
        for extension in extensions {
            let file = Path::new(folder).join(format!("{command}{extension}"));
            if is_file(&file) {
                return Some(Found {
                    folder: PathBuf::from(folder),
                    file,
                    origin,
                });
            }
        }
    }
    None
}

/// Builds the `.reg` file that sets the system PATH to a new value, keeping its type. The
/// value is written as hex so no character needs escaping. The file is UTF-16 with a byte
/// order mark, as `reg.exe import` expects.
///
/// * `text` - the new value, with `%VARIABLES%` as written.
/// * `expandable` - write a `REG_EXPAND_SZ` (the usual type) rather than a `REG_SZ`.
/// * `removed` - the folder taken out, named in the file's comment.
///
/// Returns the file's bytes.
pub fn system_path_reg_file(text: &str, expandable: bool, removed: &Path) -> Vec<u8> {
    let mut hex = String::new();
    for unit in text.encode_utf16().chain([0u16]) {
        for byte in unit.to_le_bytes() {
            if !hex.is_empty() {
                hex.push(',');
            }
            hex.push_str(&format!("{byte:02x}"));
        }
    }
    let kind = if expandable { 2 } else { 1 };
    let key = crate::platform::windows::SYSTEM_ENVIRONMENT_KEY;
    let file = format!(
        "Windows Registry Editor Version 5.00\r\n\r\n\
         ; PenDevo: the system PATH without {removed}.\r\n\r\n\
         [HKEY_LOCAL_MACHINE\\{key}]\r\n\
         \"Path\"=hex({kind}):{hex}\r\n",
        removed = removed.display()
    );
    let mut bytes = vec![0xFF, 0xFE];
    for unit in file.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// The command that applies the file of [`system_path_reg_file`], as the user would type it
/// in an administrator prompt.
///
/// * `file` - the `.reg` file.
pub fn system_path_command(file: &Path) -> String {
    format!("reg.exe import \"{}\"", file.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(entries: &[&str]) -> Vec<String> {
        entries.iter().map(|entry| (*entry).to_owned()).collect()
    }

    #[test]
    fn split_drops_empty_entries_and_quotes() {
        assert_eq!(split(" C:\\a ;;\"C:\\b c\";"), owned(&["C:\\a", "C:\\b c"]));
        assert!(split("").is_empty());
    }

    #[test]
    fn folders_compare_without_case_or_trailing_backslash() {
        assert!(same_folder("C:\\Tools\\", "c:/tools"));
        assert!(!same_folder("C:\\Tools", "C:\\Tools2"));
    }

    #[test]
    fn pendevo_folders_go_first_once() {
        let entries = owned(&["D:\\Pd\\path\\shims", "D:\\Pd\\path\\php"]);
        let value = "C:\\a;d:\\pd\\path\\php\\;%USERPROFILE%\\bin";
        let first = with_entries_first(value, &entries);
        assert_eq!(
            first,
            "D:\\Pd\\path\\shims;D:\\Pd\\path\\php;C:\\a;%USERPROFILE%\\bin"
        );
        assert!(starts_with_entries(&first, &entries));
        assert!(!starts_with_entries(value, &entries));
        assert_eq!(
            with_entries_first(&first, &entries),
            first,
            "the same on a second run"
        );
        assert_eq!(
            without_entries(&first, &entries),
            "C:\\a;%USERPROFILE%\\bin"
        );
        assert_eq!(without_entries("D:\\Pd\\path\\php", &entries), "");
    }

    #[test]
    fn a_folder_is_removed_by_its_expanded_form() {
        let expand = |entry: &str| entry.replace("%SystemDrive%", "C:");
        let (value, removed) = without_folder(
            "%SystemRoot%\\system32;%SystemDrive%\\xampp\\php;C:\\nodejs",
            Path::new("C:\\xampp\\php"),
            expand,
        );
        assert!(removed);
        assert_eq!(value, "%SystemRoot%\\system32;C:\\nodejs");
        let (same, removed) =
            without_folder("C:\\a", Path::new("C:\\b"), |entry: &str| entry.to_owned());
        assert!(!removed);
        assert_eq!(same, "C:\\a");
    }

    #[test]
    fn the_system_path_wins_over_the_user_path() {
        let system = owned(&["C:\\Windows", "C:\\xampp\\php"]);
        let user = owned(&["D:\\Pd\\path\\php"]);
        let files = ["c:\\xampp\\php\\php.exe", "d:\\pd\\path\\php\\php.exe"];
        let is_file = |path: &Path| files.contains(&path.to_string_lossy().to_lowercase().as_str());
        let found = find_command(&system, &user, "php", &extensions(None), is_file).expect("found");
        assert_eq!(found.folder, PathBuf::from("C:\\xampp\\php"));
        assert_eq!(found.origin, Origin::System);
        let found = find_command(&[], &user, "php", &extensions(None), is_file).expect("found");
        assert_eq!(found.origin, Origin::User);
        assert!(find_command(&system, &user, "node", &extensions(None), is_file).is_none());
    }

    #[test]
    fn every_extension_is_tried_in_one_folder_before_the_next() {
        let folders = owned(&["C:\\one", "C:\\two"]);
        let is_file = |path: &Path| {
            path == Path::new("C:\\one\\composer.bat") || path == Path::new("C:\\two\\composer.exe")
        };
        let found = find_command(
            &folders,
            &[],
            "composer",
            &extensions(Some(".EXE;.BAT")),
            is_file,
        )
        .expect("found");
        assert_eq!(found.file, PathBuf::from("C:\\one\\composer.bat"));
    }

    #[test]
    fn the_reg_file_keeps_the_type_and_writes_hex() {
        let bytes = system_path_reg_file("C:\\a", true, Path::new("C:\\xampp\\php"));
        assert_eq!(&bytes[0..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = String::from_utf16(&units).expect("utf-16");
        assert!(text.contains(
            "[HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment]"
        ));
        assert!(
            text.contains("\"Path\"=hex(2):43,00,3a,00,5c,00,61,00,00,00\r\n"),
            "{text}"
        );
        assert!(text.contains("without C:\\xampp\\php"));
        let plain = system_path_reg_file("C:\\a", false, Path::new("C:\\b"));
        let units: Vec<u16> = plain[2..]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert!(
            String::from_utf16(&units)
                .expect("utf-16")
                .contains("\"Path\"=hex(1):")
        );
    }
}
