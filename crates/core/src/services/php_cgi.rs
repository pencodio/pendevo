//! php-cgi: the generated `php.ini` (spec: "Service-specific rules" for php-cgi, "Xdebug per
//! project", "PHP" tab).

use std::collections::BTreeMap;
use std::path::Path;

use crate::ports::Port;
use crate::project::{PhpRuntime, Project};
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
        extension_lines(
            &input.installed.php_extensions,
            input.php_version,
            &input.project.php.extensions,
        ),
    );
    values.insert("tls", tls_lines(input.installed));
    values.insert(
        "xdebug",
        xdebug_lines(input.project.xdebug, input.installed),
    );
    values.insert("override", override_lines(input.override_text));
    values.insert(
        "opcache_cache_id",
        opcache_cache_id(&input.installed.php_dir),
    );
    let text = render("php.ini", TEMPLATE, &values)?;
    Ok(tidy(&text))
}

/// Names the OPcache cache of a PHP build folder. Projects on the same folder share one
/// cache; a copy of that build in another folder gets its own.
///
/// * `php_dir` - the PHP build folder.
///
/// Returns 16 hex digits made from the folder path, in any letter case.
fn opcache_cache_id(php_dir: &Path) -> String {
    let path = php_dir.to_string_lossy().to_lowercase().replace('/', "\\");
    // FNV-1a: stable across runs and versions, unlike the standard library's hasher.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Tells whether a PHP version understands short extension names (`extension=mysqli`),
/// which came with PHP 7.2. Older versions need the file name (`extension=php_mysqli.dll`).
///
/// * `php_version` - the version, such as "5.6.40". An unreadable one counts as new.
///
/// Returns `true` for PHP 7.2 and newer.
fn knows_short_extension_names(php_version: &str) -> bool {
    let mut parts = php_version.split('.');
    let major: u32 = parts
        .next()
        .and_then(|part| part.parse().ok())
        .unwrap_or(u32::MAX);
    let minor: u32 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    major > 7 || (major == 7 && minor >= 2)
}

/// Tells whether an extension is on when a project has not changed it: the extensions of
/// [`WANTED_EXTENSIONS`] (and `gd2`, the name of `gd` on PHP 7.4) are on, every other one is off.
///
/// * `name` - the extension name, as in `ext\php_<name>.dll`.
pub fn extension_on_by_default(name: &str) -> bool {
    name == "gd2" || WANTED_EXTENSIONS.contains(&name)
}

/// Tells whether an extension DLL is one a project can turn on or off. OPcache is always on and
/// Xdebug has its own switch, so neither is listed.
///
/// * `name` - the extension name, as in `ext\php_<name>.dll`.
pub fn is_switchable_extension(name: &str) -> bool {
    name != "opcache" && !name.starts_with("xdebug")
}

/// The extensions of a PHP build a project can turn on or off, in name order.
///
/// * `php_dir` - the PHP build folder.
pub fn switchable_extensions(php_dir: &Path) -> Vec<String> {
    let mut names = crate::services::names_in(&php_dir.join("ext"), "php_", ".dll");
    names.retain(|name| is_switchable_extension(name));
    names
}

/// Tells whether a project has an extension on.
///
/// * `name` - the extension name.
/// * `choices` - the project's changes from the default.
pub fn extension_is_on(name: &str, choices: &BTreeMap<String, bool>) -> bool {
    match choices.get(name) {
        Some(on) => *on,
        None => extension_on_by_default(name),
    }
}

/// The `extension=` lines for the extensions that are on and whose DLL exists, then OPcache.
/// The default ones come first in their load order (mbstring before exif), then the others
/// the project turned on, by name.
///
/// * `available` - extension names found as `ext\php_<name>.dll`.
/// * `php_version` - the PHP version, which decides how the lines name a DLL.
/// * `choices` - the project's changes from the default.
///
/// Returns the lines, or a comment when no DLL was found.
pub(crate) fn extension_lines(
    available: &[String],
    php_version: &str,
    choices: &BTreeMap<String, bool>,
) -> String {
    let short = knows_short_extension_names(php_version);
    let line = |directive: &str, name: &str| -> String {
        if short {
            format!("{directive}={name}")
        } else {
            format!("{directive}=php_{name}.dll")
        }
    };
    let has = |name: &str| available.iter().any(|found| found == name);
    let mut lines = Vec::new();
    for wanted in WANTED_EXTENSIONS {
        let dll = if wanted == "gd" && !has("gd") && has("gd2") {
            "gd2"
        } else {
            wanted
        };
        if has(dll) && extension_is_on(dll, choices) {
            lines.push(line("extension", dll));
        }
    }
    for name in available {
        if extension_on_by_default(name) || !is_switchable_extension(name) {
            continue;
        }
        if extension_is_on(name, choices) {
            lines.push(line("extension", name));
        }
    }
    // OPcache is a Zend extension; PHP 8.5 builds it in and ships no DLL.
    if available.iter().any(|name| name == "opcache") {
        lines.push(line("zend_extension", "opcache"));
    }
    if lines.is_empty() {
        return "; (no extension DLLs found)".to_owned();
    }
    lines.join("\n")
}

/// `curl.cainfo` and `openssl.cafile` point at the bundled `cacert.pem`, so HTTPS calls
/// from PHP work.
fn tls_lines(installed: &Installed) -> String {
    ca_lines(installed.ca_bundle.as_deref())
}

/// The `curl.cainfo` and `openssl.cafile` lines for a CA bundle file.
///
/// * `bundle` - the CA bundle, when one is installed.
///
/// Returns the lines, or a comment that says HTTPS calls may fail.
pub(crate) fn ca_lines(bundle: Option<&Path>) -> String {
    match bundle {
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

/// Xdebug for this project only, when its switch is on and the DLL is downloaded. Xdebug 2
/// (the only one for PHP 7.1) has other setting names; it is set to behave the same way.
fn xdebug_lines(enabled: bool, installed: &Installed) -> String {
    if !enabled {
        return String::new();
    }
    match &installed.xdebug_dll {
        Some(dll) if is_xdebug_2(dll) => format!(
            "[xdebug]\nzend_extension = \"{}\"\nxdebug.remote_enable = 1\nxdebug.remote_autostart = 1\nxdebug.remote_host = 127.0.0.1\nxdebug.remote_port = {}",
            dll.display(),
            XDEBUG_PORT
        ),
        Some(dll) => format!(
            "[xdebug]\nzend_extension = \"{}\"\nxdebug.mode = debug\nxdebug.start_with_request = yes\nxdebug.client_host = 127.0.0.1\nxdebug.client_port = {}",
            dll.display(),
            XDEBUG_PORT
        ),
        None => "; Xdebug is on for this project, but its DLL is not downloaded yet.".to_owned(),
    }
}

/// Returns whether an Xdebug DLL is Xdebug 2, from its file name ("php_xdebug-2.9.8-...").
///
/// * `dll` - the DLL path.
fn is_xdebug_2(dll: &std::path::Path) -> bool {
    dll.file_name()
        .map(|name| {
            name.to_string_lossy()
                .to_lowercase()
                .starts_with("php_xdebug-2.")
        })
        .unwrap_or(false)
}

/// Returns the user's `php.override.ini` as the last lines of the PHP config, under a
/// heading; empty when the file is empty or missing.
///
/// * `text` - the override file's text.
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

/// Returns whether a PHP build runs one php-cgi per worker. Windows php-cgi starts the
/// children of `PHP_FCGI_CHILDREN` only from PHP 7.1; older builds ignore it and answer one
/// request at a time, so PenDevo starts one php-cgi per worker on the project's port block
/// for them (roadmap 36.9).
///
/// * `php_version` - the version of the build ("5.6.40", "8.4.28").
///
/// Returns `true` for PHP 7.0 and older; `false` for newer builds and for a version that
/// cannot be read.
pub fn one_process_per_worker(php_version: &str) -> bool {
    let mut parts = php_version.trim().split('.');
    let major: Option<u32> = parts.next().and_then(|part| part.parse().ok());
    let minor: u32 = parts
        .next()
        .and_then(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .unwrap_or(0);
    match major {
        Some(major) => major < 7 || (major == 7 && minor < 1),
        None => false,
    }
}

/// Returns the ports a project's php-cgi listens on: one per worker from the first php-cgi
/// port when the build runs one process per worker, else the first port alone.
///
/// * `runtime` - the project's PHP settings (first port and worker count).
/// * `php_version` - the version of the project's PHP build.
pub fn worker_ports(runtime: &PhpRuntime, php_version: &str) -> Vec<Port> {
    if !one_process_per_worker(php_version) {
        return vec![runtime.fastcgi_port];
    }
    let mut ports = Vec::new();
    for offset in 0..runtime.workers.max(1) {
        match runtime.fastcgi_port.0.checked_add(offset) {
            Some(port) => ports.push(Port(port)),
            None => break,
        }
    }
    ports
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
            extension_lines(&available, "8.4.28", &BTreeMap::new()),
            "extension=curl\nextension=gd2\nextension=mbstring\nzend_extension=opcache"
        );
        assert_eq!(
            extension_lines(&[], "8.4.28", &BTreeMap::new()),
            "; (no extension DLLs found)"
        );
    }

    #[test]
    fn a_project_turns_extensions_on_and_off() {
        let available = vec![
            "curl".to_owned(),
            "ldap".to_owned(),
            "mbstring".to_owned(),
            "opcache".to_owned(),
            "redis".to_owned(),
            "xdebug-3.5.3-8.4-nts-vs17-x86_64".to_owned(),
        ];
        let mut choices = BTreeMap::new();
        choices.insert("curl".to_owned(), false);
        choices.insert("redis".to_owned(), true);
        choices.insert("ldap".to_owned(), true);
        choices.insert("imagick".to_owned(), true);
        assert_eq!(
            extension_lines(&available, "8.4.28", &choices),
            "extension=mbstring\nextension=ldap\nextension=redis\nzend_extension=opcache"
        );
        assert!(extension_on_by_default("gd2"));
        assert!(!extension_on_by_default("redis"));
        assert!(!is_switchable_extension("opcache"));
        assert!(!is_switchable_extension("xdebug-3.5.3-8.4-nts-vs17-x86_64"));
    }

    #[test]
    fn php_before_7_2_gets_extension_file_names() {
        let available = vec!["curl".to_owned(), "mysqli".to_owned(), "opcache".to_owned()];
        assert_eq!(
            extension_lines(&available, "5.6.40", &BTreeMap::new()),
            "extension=php_curl.dll\nextension=php_mysqli.dll\nzend_extension=php_opcache.dll"
        );
        assert_eq!(
            extension_lines(&available, "7.2.0", &BTreeMap::new()),
            "extension=curl\nextension=mysqli\nzend_extension=opcache"
        );
        assert!(!knows_short_extension_names("7.1.33"));
        assert!(knows_short_extension_names("8.4.28"));
    }

    #[test]
    fn each_php_folder_gets_its_own_opcache() {
        let original = opcache_cache_id(Path::new(
            "C:/PenDevo/data/bin/php/php-8.4.28-nts-Win32-vs17-x64",
        ));
        let same = opcache_cache_id(Path::new(
            "c:\\pendevo\\data\\bin\\php\\PHP-8.4.28-nts-Win32-vs17-x64",
        ));
        let copy = opcache_cache_id(Path::new("C:/PenDevo/data/bin/php/php84-custom-pecl"));
        assert_eq!(original, same);
        assert_ne!(original, copy);
        assert_eq!(original.len(), 16);
    }

    #[test]
    fn xdebug_2_gets_its_own_setting_names() {
        let mut installed = crate::services::tests_support::fixture_installed("7.1.33");
        installed.xdebug_dll = Some(std::path::PathBuf::from(
            "D:\\PenDevo\\data\\bin\\php\\7.1.33\\ext\\php_xdebug-2.9.8-7.1-vc14-nts-x86_64.dll",
        ));
        let lines = xdebug_lines(true, &installed);
        assert!(lines.contains("xdebug.remote_enable = 1"), "{lines}");
        assert!(lines.contains("xdebug.remote_port = 9003"));
        assert!(!lines.contains("xdebug.mode"));
        installed.xdebug_dll = Some(std::path::PathBuf::from(
            "D:\\PenDevo\\data\\bin\\php\\7.2.34\\ext\\php_xdebug-3.1.6-7.2-vc15-nts-x86_64.dll",
        ));
        let lines = xdebug_lines(true, &installed);
        assert!(lines.contains("xdebug.mode = debug"), "{lines}");
        assert!(xdebug_lines(false, &installed).is_empty());
    }

    #[test]
    fn php_before_7_1_runs_one_process_per_worker() {
        for version in ["5.6.40", "7.0.33", "7.0", "5.4"] {
            assert!(one_process_per_worker(version), "{version}");
        }
        for version in ["7.1.33", "7.4.33", "8.4.28", "8.6.0RC1", "", "unknown"] {
            assert!(!one_process_per_worker(version), "{version}");
        }
    }

    #[test]
    fn workers_get_the_ports_of_the_block_only_on_old_php() {
        let project = php_project("old", 8090, 9101);
        let crate::project::Runtime::Php(mut runtime) = project.runtime else {
            panic!("a PHP project");
        };
        runtime.workers = 4;
        assert_eq!(worker_ports(&runtime, "8.4.28"), vec![Port(9101)]);
        assert_eq!(
            worker_ports(&runtime, "7.0.33"),
            vec![Port(9101), Port(9102), Port(9103), Port(9104)]
        );
        runtime.workers = 0;
        assert_eq!(worker_ports(&runtime, "5.6.40"), vec![Port(9101)]);
        runtime.workers = 3;
        runtime.fastcgi_port = Port(65534);
        assert_eq!(
            worker_ports(&runtime, "5.6.40"),
            vec![Port(65534), Port(65535)]
        );
    }
}
