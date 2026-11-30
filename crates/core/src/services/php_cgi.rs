//! php-cgi: the generated `php.ini` (spec: "Service-specific rules" for php-cgi, "Xdebug per
//! project", "PHP" tab).

use std::collections::BTreeMap;

use crate::ports::Port;
use crate::project::Project;
use crate::services::{ConfigError, EffectivePhp, Installed, ProjectFolders, render};

const TEMPLATE: &str = include_str!("../../../../assets/templates/php.ini");

/// Extensions turned on when their DLL exists, in load order (mbstring before exif).
/// `gd` is `php_gd2.dll` on PHP 7.4.
const WANTED_EXTENSIONS: [&str; 19] = [
    "bz2",
    "curl",
    "fileinfo",
    "gd",
    "gettext",
    "intl",
    "mbstring",
    "exif",
    "mysqli",
    "openssl",
    "pdo_mysql",
    "pdo_sqlite",
    "sqlite3",
    "sodium",
    "zip",
    "soap",
    "sockets",
    "xsl",
    "ftp",
];

/// Everything `php.ini` is made from.
pub struct PhpIniInput<'a> {
    pub project: &'a Project,
    pub php_version: &'a str,
    pub folders: &'a ProjectFolders,
    pub effective: &'a EffectivePhp,
    pub installed: &'a Installed,
    /// Mailpit's SMTP port, for `mail()`.
    pub mail_port: Port,
    /// The content of `php.override.ini`, appended last.
    pub override_text: Option<&'a str>,
}

/// Generates `php.ini` for one project.
///
/// * `input` - the project, its PHP values and what is installed.
///
/// Returns the file content.
pub fn php_ini(input: &PhpIniInput) -> Result<String, ConfigError> {
    let effective = input.effective;
    let on_off = if effective.display_errors {
        "On"
    } else {
        "Off"
    };
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("project", input.project.name.to_string());
    values.insert("php_version", input.php_version.to_owned());
    values.insert(
        "override_path",
        input.folders.php_override().display().to_string(),
    );
    values.insert(
        "max_execution_time",
        effective.max_execution_time.to_string(),
    );
    values.insert("max_input_vars", effective.max_input_vars.to_string());
    values.insert("memory_limit", effective.memory_limit.clone());
    values.insert("display_errors", on_off.to_owned());
    values.insert(
        "error_log",
        input
            .folders
            .logs
            .join("php-error.log")
            .display()
            .to_string(),
    );
    values.insert("post_max_size", effective.post_max_size.clone());
    values.insert("upload_max_filesize", effective.upload_max_filesize.clone());
    values.insert(
        "extension_dir",
        input.installed.php_dir.join("ext").display().to_string(),
    );
    values.insert("temp_dir", input.folders.temp().display().to_string());
    values.insert(
        "session_dir",
        input.folders.sessions().display().to_string(),
    );
    values.insert("date_timezone", effective.date_timezone.clone());
    values.insert("mail_port", input.mail_port.to_string());
    values.insert(
        "extensions",
        extension_lines(&input.installed.php_extensions),
    );
    values.insert("tls", tls_lines(input.installed));
    values.insert(
        "xdebug",
        xdebug_lines(input.project.xdebug, input.installed),
    );
    values.insert("override", override_lines(input.override_text));
    let text = render("php.ini", TEMPLATE, &values)?;
    Ok(tidy(&text))
}

/// The `extension=` lines for the wanted extensions whose DLL exists, then OPcache.
fn extension_lines(available: &[String]) -> String {
    let mut lines = Vec::new();
    for wanted in WANTED_EXTENSIONS {
        if available.iter().any(|name| name == wanted) {
            lines.push(format!("extension={wanted}"));
        } else if wanted == "gd" && available.iter().any(|name| name == "gd2") {
            lines.push("extension=gd2".to_owned());
        }
    }
    // OPcache is a Zend extension; PHP 8.5 builds it in and ships no DLL.
    if available.iter().any(|name| name == "opcache") {
        lines.push("zend_extension=opcache".to_owned());
    }
    if lines.is_empty() {
        return "; (no extension DLLs found)".to_owned();
    }
    lines.join("\n")
}

/// `curl.cainfo` and `openssl.cafile` point at the bundled `cacert.pem`, so HTTPS calls
/// from PHP work.
fn tls_lines(installed: &Installed) -> String {
    match &installed.ca_bundle {
        Some(bundle) => format!(
            "[curl]\ncurl.cainfo = \"{path}\"\n\n[openssl]\nopenssl.cafile = \"{path}\"",
            path = bundle.display()
        ),
        None => {
            "; No CA bundle is installed: HTTPS calls from PHP may fail. Install it in Components."
                .to_owned()
        }
    }
}

/// The port Xdebug connects back to (the IDE listens on it).
pub const XDEBUG_PORT: u16 = 9003;

/// Xdebug for this project only, when its switch is on and the DLL is downloaded.
fn xdebug_lines(enabled: bool, installed: &Installed) -> String {
    if !enabled {
        return String::new();
    }
    match &installed.xdebug_dll {
        Some(dll) => format!(
            "[xdebug]\nzend_extension = \"{}\"\nxdebug.mode = debug\nxdebug.start_with_request = yes\nxdebug.client_host = 127.0.0.1\nxdebug.client_port = {}",
            dll.display(),
            XDEBUG_PORT
        ),
        None => "; Xdebug is on for this project, but its DLL is not downloaded yet.".to_owned(),
    }
}

fn override_lines(text: Option<&str>) -> String {
    match text {
        Some(text) if !text.trim().is_empty() => {
            format!(
                "; ---- php.override.ini (loaded last) ----\n{}",
                text.trim_end()
            )
        }
        _ => String::new(),
    }
}

/// Removes the blank lines left by empty sections and ends the file with one newline.
fn tidy(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut blank_run = 0;
    for line in text.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
        } else {
            blank_run = 0;
        }
        output.push_str(line);
        output.push('\n');
    }
    while output.ends_with("\n\n") {
        output.pop();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, ComponentKind};
    use crate::project::tests::php_project;
    use crate::services::tests_support::{fixture_installed, fixture_paths};
    use crate::settings::PhpSettings;

    fn generate(
        project: &Project,
        version: &str,
        installed: &Installed,
        override_text: Option<&str>,
    ) -> String {
        let paths = fixture_paths();
        let folders = ProjectFolders::of(&paths, &project.name);
        let effective = EffectivePhp::resolve(&PhpSettings::default(), project).unwrap();
        php_ini(&PhpIniInput {
            project,
            php_version: version,
            folders: &folders,
            effective: &effective,
            installed,
            mail_port: Port(1025),
            override_text,
        })
        .unwrap()
    }

    /// One snapshot per PHP version in the catalog (spec: "snapshot tests run for every
    /// version in the catalog").
    #[test]
    fn php_ini_for_every_catalog_version() {
        let project = php_project("shop", 8080, 9100);
        for release in Catalog::built_in().unwrap().releases(ComponentKind::Php) {
            let installed = fixture_installed(&release.version);
            let text = generate(&project, &release.version, &installed, None);
            insta::assert_snapshot!(format!("php_ini_{}", release.version), text);
        }
    }

    #[test]
    fn php_ini_with_overrides_xdebug_and_an_override_file() {
        let mut project = php_project("shop", 8080, 9100);
        project.php.memory_limit = Some("1G".to_owned());
        project.php.upload_max_filesize = Some("512M".to_owned());
        project.php.display_errors = Some(false);
        project.xdebug = true;
        let mut installed = fixture_installed("8.4.28");
        installed.xdebug_dll = Some(
            installed
                .php_dir
                .join("ext")
                .join("php_xdebug-3.4.7-8.4-nts-vs17-x86_64.dll"),
        );
        installed.ca_bundle = None;
        let text = generate(&project, "8.4.28", &installed, Some("extension=ldap\n"));
        insta::assert_snapshot!("php_ini_custom", text);
    }

    #[test]
    fn only_existing_extensions_are_enabled() {
        let available = vec![
            "curl".to_owned(),
            "gd2".to_owned(),
            "mbstring".to_owned(),
            "opcache".to_owned(),
        ];
        assert_eq!(
            extension_lines(&available),
            "extension=curl\nextension=gd2\nextension=mbstring\nzend_extension=opcache"
        );
        assert_eq!(extension_lines(&[]), "; (no extension DLLs found)");
    }
}
