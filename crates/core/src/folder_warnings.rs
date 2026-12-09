//! The folder warnings (spec: "Folders live next to the exe by default"): the data folder or
//! the projects folder inside a OneDrive, Dropbox or Google Drive folder, with spaces or
//! non-ASCII characters, or so long that deep `node_modules` paths can pass Windows'
//! 260-character limit. They never block anything; Settings › General and Copy diagnostics
//! show them (design updates BW).

use std::path::{Component, Path, PathBuf};

/// A folder longer than this many characters gets the long path warning. The spec says about
/// 40 characters for `<root>`; the data and projects folders add `\data` or `\www` to it.
pub const LONG_PATH: usize = 45;

/// The environment variables in which Windows names the OneDrive folders.
const ONEDRIVE_VARIABLES: [&str; 3] = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"];

/// Returns the OneDrive folders named in the environment, for [`folder_warnings`].
pub fn sync_roots_from_environment() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for name in ONEDRIVE_VARIABLES {
        if let Some(value) = std::env::var_os(name)
            && !value.is_empty()
        {
            let root = PathBuf::from(value);
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    roots
}

/// Returns the warnings for the data folder and the projects folder, one line per problem.
/// A problem both folders have is one line that names both.
///
/// * `data` - `<data>`.
/// * `projects` - where new projects are created.
/// * `onedrive_roots` - the OneDrive folders from the environment
///   ([`sync_roots_from_environment`]).
///
/// Returns the lines, in a fixed order: sync, spaces, non-ASCII, length.
pub fn folder_warnings(data: &Path, projects: &Path, onedrive_roots: &[PathBuf]) -> Vec<String> {
    let folders = [("data folder", data), ("projects folder", projects)];
    let mut warnings = Vec::new();

    let mut synced: Vec<(&str, &'static str)> = Vec::new();
    for (label, folder) in folders {
        if let Some(service) = sync_service(folder, onedrive_roots) {
            synced.push((label, service));
        }
    }
    if !synced.is_empty() {
        let mut services: Vec<&str> = Vec::new();
        for (_, service) in &synced {
            if !services.contains(service) {
                services.push(service);
            }
        }
        let labels: Vec<&str> = synced.iter().map(|(label, _)| *label).collect();
        let (subject, verb) = subject(&labels, "is", "are");
        warnings.push(format!(
            "The {subject} {verb} inside {}: sync locks node_modules and database files. \
             Use a short path outside it, such as D:\\PenDevo\\.",
            services.join(" and ")
        ));
    }

    let with_spaces = labels_where(&folders, |text| text.contains(' '));
    if !with_spaces.is_empty() {
        let (subject, verb) = subject(&with_spaces, "has", "have");
        warnings.push(format!(
            "The {subject} {verb} spaces in the path, which break some native module builds. \
             A short path such as D:\\PenDevo\\ avoids this."
        ));
    }

    let non_ascii = labels_where(&folders, |text| !text.is_ascii());
    if !non_ascii.is_empty() {
        let (subject, verb) = subject(&non_ascii, "has", "have");
        warnings.push(format!(
            "The {subject} {verb} characters other than plain English letters in the path \
             (such as é or ü), which break some native module builds. A short path such as \
             D:\\PenDevo\\ avoids this."
        ));
    }

    let long = labels_where(&folders, |text| text.chars().count() > LONG_PATH);
    if !long.is_empty() {
        let (subject, verb) = subject(&long, "path is", "paths are");
        warnings.push(format!(
            "The {subject} {verb} longer than {LONG_PATH} characters: deep node_modules \
             folders can pass Windows' 260-character limit. A short path such as D:\\PenDevo\\ \
             avoids this."
        ));
    }
    warnings
}

/// Returns the labels of the folders whose path text matches a test.
///
/// * `folders` - each folder with its label.
/// * `test` - gets the path as text.
fn labels_where<'a>(folders: &[(&'a str, &Path); 2], test: impl Fn(&str) -> bool) -> Vec<&'a str> {
    let mut labels = Vec::new();
    for (label, folder) in folders {
        if test(&folder.to_string_lossy()) {
            labels.push(*label);
        }
    }
    labels
}

/// Returns the subject of a warning and its verb: "data folder" with the singular verb, or
/// "data and projects folders" with the plural one.
///
/// * `labels` - "data folder", "projects folder" or both.
/// * `singular` - the verb for one folder.
/// * `plural` - the verb for both.
fn subject(
    labels: &[&str],
    singular: &'static str,
    plural: &'static str,
) -> (String, &'static str) {
    if labels.len() > 1 {
        ("data and projects folders".to_owned(), plural)
    } else {
        (
            labels.first().copied().unwrap_or_default().to_owned(),
            singular,
        )
    }
}

/// Returns the sync service a folder is inside, if any: below a OneDrive folder from the
/// environment, or below a folder whose name a sync program gives its folder.
///
/// * `folder` - the folder.
/// * `onedrive_roots` - the OneDrive folders from the environment.
fn sync_service(folder: &Path, onedrive_roots: &[PathBuf]) -> Option<&'static str> {
    let lower = folder.to_string_lossy().to_lowercase();
    for root in onedrive_roots {
        let root = root.to_string_lossy().trim_end_matches('\\').to_lowercase();
        if !root.is_empty() && (lower == root || lower.starts_with(&format!("{root}\\"))) {
            return Some("OneDrive");
        }
    }
    for component in folder.components() {
        let Component::Normal(name) = component else {
            continue;
        };
        let name = name.to_string_lossy().to_lowercase();
        if name == "onedrive" || name.starts_with("onedrive - ") {
            return Some("OneDrive");
        }
        if name == "dropbox" || name.starts_with("dropbox (") {
            return Some("Dropbox");
        }
        if name == "google drive" || name == "my drive" {
            return Some("Google Drive");
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the warnings for two folders and no OneDrive from the environment.
    fn warnings(data: &str, projects: &str) -> Vec<String> {
        folder_warnings(Path::new(data), Path::new(projects), &[])
    }

    #[test]
    fn a_short_plain_path_has_no_warning() {
        assert!(warnings(r"D:\PenDevo\data", r"D:\PenDevo\www").is_empty());
    }

    #[test]
    fn a_folder_below_the_onedrive_of_the_environment_is_named() {
        let roots = vec![PathBuf::from(r"C:\Users\Ann\OneDrive - Contoso")];
        let lines = folder_warnings(
            Path::new(r"D:\PenDevo\data"),
            Path::new(r"c:\users\ann\onedrive - contoso\www"),
            &roots,
        );
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[0].starts_with("The projects folder is inside OneDrive: sync locks"),
            "{lines:?}"
        );
        // "OneDrive - Contoso" has spaces too.
        assert!(
            lines[1].starts_with("The projects folder has spaces"),
            "{lines:?}"
        );
    }

    #[test]
    fn dropbox_and_google_drive_are_found_by_their_folder_names() {
        let lines = warnings(r"C:\Dropbox\PenDevo\data", r"G:\My Drive\www");
        assert!(
            lines[0]
                .starts_with("The data and projects folders are inside Dropbox and Google Drive:"),
            "{lines:?}"
        );
    }

    #[test]
    fn a_folder_named_like_a_sync_folder_only_in_part_is_not_synced() {
        assert!(warnings(r"D:\dropbox-backup\data", r"D:\PenDevo\www").is_empty());
    }

    #[test]
    fn spaces_non_ascii_and_length_each_get_one_line() {
        let lines = warnings(
            r"D:\Café\data",
            r"D:\My Projects\a-rather-long-folder-name\www-sites",
        );
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            lines[0].starts_with("The projects folder has spaces"),
            "{lines:?}"
        );
        assert!(
            lines[1].starts_with("The data folder has characters other"),
            "{lines:?}"
        );
        assert!(
            lines[2].starts_with("The projects folder path is longer than 45 characters"),
            "{lines:?}"
        );
    }

    #[test]
    fn a_problem_of_both_folders_names_both() {
        let lines = warnings(r"D:\Pen Devo\data", r"D:\Pen Devo\www");
        assert_eq!(
            lines,
            vec![
                "The data and projects folders have spaces in the path, which break some \
                 native module builds. A short path such as D:\\PenDevo\\ avoids this."
                    .to_owned()
            ]
        );
    }
}
