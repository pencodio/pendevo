//! Checks a downloaded archive before it is pinned: the folder PenDevo installs (`root`, or the
//! single top-level folder, or the zip root) holds the component's main program.

use std::path::Path;

use pendevo_core::catalog::{ArchiveKind, Release};

/// Returns the names in a zip, with `/` between folders.
///
/// * `path` - the zip.
pub fn zip_names(path: &Path) -> Result<Vec<String>, String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("{} is not a zip: {error}", path.display()))?;
    let mut names = Vec::new();
    for name in archive.file_names() {
        let name = name.map_err(|error| format!("{} cannot be read: {error}", path.display()))?;
        names.push(name.replace('\\', "/"));
    }
    Ok(names)
}

/// Checks that the folder PenDevo installs from a zip holds the main program.
///
/// * `release` - the release (its component and `root`).
/// * `names` - the names in the zip, see [`zip_names`].
///
/// Returns the folder inside the zip that is installed ("" for the zip root), or what is wrong.
pub fn installed_folder(release: &Release, names: &[String]) -> Result<String, String> {
    let prefix = match &release.root {
        Some(root) => format!("{root}/"),
        None => single_top_folder(names).unwrap_or_default(),
    };
    if let Some(root) = &release.root
        && !names.iter().any(|name| name.starts_with(&prefix))
    {
        return Err(format!("the zip has no folder {root}"));
    }
    let main = pendevo_core::builds::main_file(release.kind).replace('\\', "/");
    let wanted = format!("{prefix}{main}");
    if names.contains(&wanted) {
        Ok(prefix)
    } else {
        Err(format!("the zip has no {wanted}"))
    }
}

/// Returns "name/" when every entry of the zip is inside one top-level folder.
fn single_top_folder(names: &[String]) -> Option<String> {
    let mut top: Option<&str> = None;
    for name in names {
        let (first, rest) = name.split_once('/')?;
        if rest.is_empty() && top.is_none() {
            top = Some(first);
            continue;
        }
        match top {
            Some(known) if known != first => return None,
            _ => top = Some(first),
        }
    }
    top.map(|name| format!("{name}/"))
}

/// Checks a downloaded file of a release: a zip must hold the main program where PenDevo
/// installs it; single files and tar archives are not opened.
///
/// * `release` - the release.
/// * `path` - the downloaded file.
pub fn check(release: &Release, path: &Path) -> Result<(), String> {
    match release.archive {
        ArchiveKind::Zip => {
            let names = zip_names(path)?;
            installed_folder(release, &names).map(|_| ())
        }
        ArchiveKind::File | ArchiveKind::TarBz2 => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pendevo_core::catalog::ComponentKind;

    fn release(kind: ComponentKind, root: Option<&str>) -> Release {
        serde_json::from_value(serde_json::json!({
            "kind": kind,
            "version": "1.0.0",
            "urls": ["https://example.org/a.zip"],
            "root": root,
        }))
        .unwrap()
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_installed_folder_holds_the_main_program() {
        let nginx = names(&[
            "nginx-1.31.10/",
            "nginx-1.31.10/nginx.exe",
            "nginx-1.31.10/conf/nginx.conf",
        ]);
        assert_eq!(
            installed_folder(&release(ComponentKind::Nginx, None), &nginx).unwrap(),
            "nginx-1.31.10/"
        );
        let php = names(&["php-cgi.exe", "php.exe", "ext/php_curl.dll"]);
        assert_eq!(
            installed_folder(&release(ComponentKind::Php, None), &php).unwrap(),
            ""
        );
        let apache = names(&["Apache24/bin/httpd.exe", "ReadMe.txt"]);
        assert_eq!(
            installed_folder(&release(ComponentKind::Apache, Some("Apache24")), &apache).unwrap(),
            "Apache24/"
        );
        let error = installed_folder(&release(ComponentKind::Apache, Some("Apache25")), &apache)
            .unwrap_err();
        assert!(error.contains("no folder Apache25"), "{error}");
        let mysql = names(&["mysql-8.4.14-winx64/bin/mysql.exe"]);
        let error = installed_folder(&release(ComponentKind::Mysql, None), &mysql).unwrap_err();
        assert!(error.contains("bin/mysqld.exe"), "{error}");
    }
}
