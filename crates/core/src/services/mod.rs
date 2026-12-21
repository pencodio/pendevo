//! Services PenDevo runs. In milestone 4 this holds config generation only (spec: "Generated
//! config is disposable"): every file under `etc\projects\<project>` is rewritten from the project
//! settings on each start. Users change settings or the override files, never the
//! generated files.

pub mod apache;
pub mod meilisearch;
pub mod mongodb;
pub mod mysql;
pub mod nginx;
pub mod php_cgi;
pub mod postgres;
pub mod proxy;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::builds::{newest_build, version_of_pin};
use crate::catalog::ComponentKind;
use crate::catalog::install::component_dir;
use crate::paths::Paths;
use crate::project::{Project, ProjectId, Runtime};
use crate::settings::{PhpSettings, Settings, WebServerKind};

/// A config that could not be generated or written.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error(
        "{setting} = {value:?} is not a valid size. Use a number with K, M or G, such as 128M."
    )]
    InvalidSize {
        setting: &'static str,
        value: String,
    },
    #[error("{0}")]
    InvalidOption(String),
    #[error("The template {template} has no value for {{{{{name}}}}}.")]
    MissingValue {
        template: &'static str,
        name: String,
    },
    #[error("{project} is not a PHP project.")]
    NotPhp { project: ProjectId },
    #[error("Cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Returns the `Host` names a PHP project's web server answers on its own port without the
/// Web proxy's key: the domain and aliases with their `.localhost` twins, `127.0.0.1` and
/// `localhost` (security review M5). Names are lowercase and without a port.
///
/// * `project` - the project.
pub fn backend_host_names(project: &Project) -> Vec<String> {
    let mut names = vec![project.domain.to_ascii_lowercase()];
    for alias in &project.aliases {
        names.push(alias.to_ascii_lowercase());
    }
    let mut all = crate::domains::names_with_twins(&names);
    for local in ["127.0.0.1", "localhost"] {
        if !all.iter().any(|name| name == local) {
            all.push(local.to_owned());
        }
    }
    all
}

/// Fills `{{name}}` placeholders in a template. Every placeholder must have a value, so a
/// typo in a template fails the snapshot tests instead of reaching a server.
///
/// * `template_name` - shown in errors.
/// * `template` - the template text.
/// * `values` - the values by placeholder name.
///
/// Returns the filled text.
pub fn render(
    template_name: &'static str,
    template: &str,
    values: &BTreeMap<&str, String>,
) -> Result<String, ConfigError> {
    let mut output = String::with_capacity(template.len() + 512);
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            output.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let name = &after[..end];
        match values.get(name) {
            Some(value) => output.push_str(value),
            None => {
                return Err(ConfigError::MissingValue {
                    template: template_name,
                    name: name.to_owned(),
                });
            }
        }
        rest = &after[end + 2..];
    }
    output.push_str(rest);
    Ok(output)
}

/// Parses a PHP-style size ("128M", "1G", "512K", "1048576") into bytes.
///
/// * `text` - the size.
///
/// Returns `None` when the text is not a size.
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let (number, multiplier) = match text.chars().last()? {
        'k' | 'K' => (&text[..text.len() - 1], 1024),
        'm' | 'M' => (&text[..text.len() - 1], 1024 * 1024),
        'g' | 'G' => (&text[..text.len() - 1], 1024 * 1024 * 1024),
        _ => (text, 1),
    };
    let value: u64 = number.parse().ok()?;
    value.checked_mul(multiplier)
}

/// Writes a path with forward slashes, which Apache, Nginx and MySQL all accept on Windows
/// (in `my.ini` a backslash would start an escape).
///
/// * `path` - the path.
pub fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The PHP values a project runs with: its own overrides on top of Settings → PHP defaults,
/// plus the limits that are kept in step with them (spec: "Kept in step for you").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectivePhp {
    pub memory_limit: String,
    pub upload_max_filesize: String,
    /// Never smaller than `upload_max_filesize`.
    pub post_max_size: String,
    pub max_execution_time: u32,
    pub max_input_vars: u32,
    pub display_errors: bool,
    pub date_timezone: String,
    /// The web server's upload limit, from `post_max_size` (Apache `LimitRequestBody`,
    /// Nginx `client_max_body_size`).
    pub upload_limit_bytes: u64,
    /// The FastCGI timeout in seconds, from `max_execution_time` (an hour when PHP has no
    /// limit).
    pub fastcgi_timeout_secs: u32,
}

/// The FastCGI timeout used when `max_execution_time` is 0 (no limit).
const UNLIMITED_FASTCGI_TIMEOUT: u32 = 3600;

/// Apache's `LimitRequestBody` cannot be larger than 2 GB.
const APACHE_BODY_LIMIT_MAX: u64 = 2_147_483_647;

impl EffectivePhp {
    /// Combines the app defaults with a project's overrides.
    ///
    /// * `defaults` - Settings → PHP defaults.
    /// * `project` - the project.
    ///
    /// Returns the values, or an error naming a size that cannot be read.
    pub fn resolve(defaults: &PhpSettings, project: &Project) -> Result<EffectivePhp, ConfigError> {
        let overrides = &project.php;
        let memory_limit = overrides
            .memory_limit
            .clone()
            .unwrap_or_else(|| defaults.memory_limit.clone());
        let upload = overrides
            .upload_max_filesize
            .clone()
            .unwrap_or_else(|| defaults.upload_max_filesize.clone());
        // memory_limit may be -1 (no limit); everything else must be a size.
        if memory_limit.trim() != "-1" && parse_size(&memory_limit).is_none() {
            return Err(ConfigError::InvalidSize {
                setting: "memory_limit",
                value: memory_limit,
            });
        }
        let Some(upload_bytes) = parse_size(&upload) else {
            return Err(ConfigError::InvalidSize {
                setting: "upload_max_filesize",
                value: upload,
            });
        };
        let Some(default_post_bytes) = parse_size(&defaults.post_max_size) else {
            return Err(ConfigError::InvalidSize {
                setting: "post_max_size",
                value: defaults.post_max_size.clone(),
            });
        };
        let (post_max_size, post_bytes) = if default_post_bytes >= upload_bytes {
            (defaults.post_max_size.clone(), default_post_bytes)
        } else {
            (upload.clone(), upload_bytes)
        };
        let max_execution_time = overrides
            .max_execution_time
            .unwrap_or(defaults.max_execution_time);
        let fastcgi_timeout_secs = if max_execution_time == 0 {
            UNLIMITED_FASTCGI_TIMEOUT
        } else {
            max_execution_time
        };
        Ok(EffectivePhp {
            memory_limit,
            upload_max_filesize: upload,
            post_max_size,
            max_execution_time,
            max_input_vars: overrides.max_input_vars.unwrap_or(defaults.max_input_vars),
            display_errors: overrides.display_errors.unwrap_or(defaults.display_errors),
            date_timezone: overrides
                .date_timezone
                .clone()
                .unwrap_or_else(|| defaults.date_timezone.clone()),
            upload_limit_bytes: post_bytes,
            fastcgi_timeout_secs,
        })
    }

    /// Returns the upload limit for Apache, which cannot go above 2 GB.
    pub fn apache_body_limit(&self) -> u64 {
        self.upload_limit_bytes.min(APACHE_BODY_LIMIT_MAX)
    }
}

/// Where a project's generated files go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFolders {
    /// `<data>\etc\projects\<project>`: generated config and override files.
    pub etc: PathBuf,
    /// `<data>\logs\projects\<project>`.
    pub logs: PathBuf,
    /// `<data>\run\projects\<project>`: PID files, temporary files, sessions; the Nginx prefix.
    pub run: PathBuf,
}

impl ProjectFolders {
    /// Returns the folders of a project.
    ///
    /// * `paths` - the app folders.
    /// * `project` - the project name.
    pub fn of(paths: &Paths, project: &ProjectId) -> ProjectFolders {
        ProjectFolders {
            etc: paths.project_etc(project.as_str()),
            logs: paths.project_logs(project.as_str()),
            run: paths.project_run(project.as_str()),
        }
    }

    /// `php.override.ini`, appended to the generated `php.ini`.
    pub fn php_override(&self) -> PathBuf {
        self.etc.join("php.override.ini")
    }

    /// `nginx.override.conf`, included in the project's server block.
    pub fn nginx_override(&self) -> PathBuf {
        self.etc.join("nginx.override.conf")
    }

    /// `apache.override.conf`, included at the end of `httpd.conf`.
    pub fn apache_override(&self) -> PathBuf {
        self.etc.join("apache.override.conf")
    }

    /// Temporary files of PHP (uploads) and Nginx.
    pub fn temp(&self) -> PathBuf {
        self.run.join("temp")
    }

    /// PHP session files.
    pub fn sessions(&self) -> PathBuf {
        self.run.join("sessions")
    }
}

/// What PenDevo found in the installed components, for the parts of a config that depend on
/// the files present (spec: "Enable only extensions whose DLL exists", "load only modules
/// that exist").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    /// The PHP build folder.
    pub php_dir: PathBuf,
    /// The version of that PHP build ("8.4.15"); the project pins the build id.
    pub php_version: String,
    /// Extension names found as `ext\php_<name>.dll`.
    pub php_extensions: Vec<String>,
    /// The CA bundle file, when installed.
    pub ca_bundle: Option<PathBuf>,
    /// The Xdebug DLL for this PHP build, when downloaded.
    pub xdebug_dll: Option<PathBuf>,
    /// The Apache or Nginx build folder.
    pub web_server_dir: PathBuf,
    /// The version of that web server build.
    pub web_server_version: String,
    /// Module names found as `modules\mod_<name>.so` (Apache only).
    pub apache_modules: Vec<String>,
    /// Whether `bin\rotatelogs.exe` exists (Apache only).
    pub has_rotatelogs: bool,
}

impl Installed {
    /// Looks at the PHP and web server folders a project uses.
    ///
    /// * `paths` - the app folders.
    /// * `project` - a PHP project.
    ///
    /// Returns what was found; a missing folder gives empty lists.
    pub fn scan(paths: &Paths, project: &Project) -> Result<Installed, ConfigError> {
        let Runtime::Php(php) = &project.runtime else {
            return Err(ConfigError::NotPhp {
                project: project.name.clone(),
            });
        };
        let bin = paths.bin();
        let php_dir = component_dir(&bin, ComponentKind::Php, &php.php);
        let web_server_kind = match php.web_server.kind {
            WebServerKind::Apache => ComponentKind::Apache,
            WebServerKind::Nginx => ComponentKind::Nginx,
        };
        let web_server_dir = component_dir(&bin, web_server_kind, &php.web_server.version);
        let bundle = newest_build(&bin, ComponentKind::CaBundle)
            .map(|build| build.folder.join("cacert.pem"));
        // With local HTTPS set up, PHP also trusts the PenDevo CA.
        let ca_bundle = crate::certs::php_trust_file(paths, bundle.as_deref());
        Ok(Installed {
            php_extensions: names_in(&php_dir.join("ext"), "php_", ".dll"),
            php_version: version_of_pin(&bin, ComponentKind::Php, &php.php),
            web_server_version: version_of_pin(&bin, web_server_kind, &php.web_server.version),
            ca_bundle,
            xdebug_dll: crate::catalog::xdebug::installed_dll(&php_dir),
            apache_modules: names_in(&web_server_dir.join("modules"), "mod_", ".so"),
            has_rotatelogs: web_server_dir.join("bin").join("rotatelogs.exe").is_file(),
            php_dir,
            web_server_dir,
        })
    }
}

/// Lists file names of the form `<prefix><name><suffix>` in a folder, sorted.
pub(crate) fn names_in(folder: &Path, prefix: &str, suffix: &str) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return names;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix(prefix)
            && let Some(name) = rest.strip_suffix(suffix)
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    names
}

/// The files generated for a PHP project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedProject {
    pub php_ini: String,
    /// `httpd.conf` or `nginx.conf`, depending on the project's web server.
    pub web_server_conf: String,
    pub web_server: WebServerKind,
}

/// Generates the config of a PHP project.
///
/// * `paths` - the app folders.
/// * `project` - a PHP project.
/// * `settings` - the app settings.
/// * `installed` - what the component folders contain.
/// * `php_override` - the content of `php.override.ini`, when it exists.
///
/// Returns the file contents.
pub fn generate_php_project(
    paths: &Paths,
    project: &Project,
    settings: &Settings,
    installed: &Installed,
    php_override: Option<&str>,
) -> Result<GeneratedProject, ConfigError> {
    let Runtime::Php(php) = &project.runtime else {
        return Err(ConfigError::NotPhp {
            project: project.name.clone(),
        });
    };
    let backend_key = proxy::backend_key(&proxy::ProxyFolders::of(paths))?;
    let folders = ProjectFolders::of(paths, &project.name);
    let effective = EffectivePhp::resolve(&settings.php, project)?;
    let php_ini = php_cgi::php_ini(&php_cgi::PhpIniInput {
        project,
        php_version: &installed.php_version,
        folders: &folders,
        effective: &effective,
        installed,
        mail_port: settings.ports.mailpit_smtp,
        override_text: php_override,
    })?;
    let web_server_conf = match php.web_server.kind {
        WebServerKind::Apache => apache::httpd_conf(&apache::ApacheInput {
            project,
            runtime: php,
            folders: &folders,
            effective: &effective,
            installed,
            max_log_size_mb: settings.max_log_size_mb,
            backend_key: &backend_key,
        })?,
        WebServerKind::Nginx => generate_nginx_conf(paths, project, settings, installed)?,
    };
    Ok(GeneratedProject {
        php_ini,
        web_server_conf,
        web_server: php.web_server.kind,
    })
}

/// Generates the `nginx.conf` of a PHP project, with its URL rewriting in effect read from
/// the folder now (roadmap 37.7).
///
/// * `paths` - the app folders.
/// * `project` - a PHP project.
/// * `settings` - the app settings.
/// * `installed` - what the component folders contain.
///
/// Returns the file content.
pub fn generate_nginx_conf(
    paths: &Paths,
    project: &Project,
    settings: &Settings,
    installed: &Installed,
) -> Result<String, ConfigError> {
    let Runtime::Php(php) = &project.runtime else {
        return Err(ConfigError::NotPhp {
            project: project.name.clone(),
        });
    };
    let backend_key = proxy::backend_key(&proxy::ProxyFolders::of(paths))?;
    let folders = ProjectFolders::of(paths, &project.name);
    let effective = EffectivePhp::resolve(&settings.php, project)?;
    nginx::nginx_conf(&nginx::NginxInput {
        project,
        runtime: php,
        folders: &folders,
        effective: &effective,
        installed,
        rewrite: crate::project_check::url_rewriting::url_rewriting_in_effect(project).mode,
        backend_key: &backend_key,
    })
}

/// Generates and writes a PHP project's config into `etc\projects\<project>`, creating the folders
/// the servers need and empty override files (never rewritten once they exist).
///
/// * `paths` - the app folders.
/// * `project` - a PHP project.
/// * `settings` - the app settings.
/// * `installed` - what the component folders contain.
///
/// Returns the folders the files were written to.
pub fn write_php_project(
    paths: &Paths,
    project: &Project,
    settings: &Settings,
    installed: &Installed,
) -> Result<ProjectFolders, ConfigError> {
    let folders = ProjectFolders::of(paths, &project.name);
    let needed = vec![
        folders.etc.clone(),
        folders.logs.clone(),
        folders.run.clone(),
        folders.temp(),
        folders.sessions(),
    ];
    for folder in needed {
        if let Err(source) = std::fs::create_dir_all(&folder) {
            return Err(ConfigError::Write {
                path: folder,
                source,
            });
        }
    }
    let override_note = "; Your own PHP settings for this project. PenDevo loads this file last and never rewrites it.\n";
    let nginx_note = "# Your own Nginx rules for this project (inside its server block). PenDevo never rewrites this file.\n";
    let apache_note =
        "# Your own Apache rules for this project. PenDevo never rewrites this file.\n";
    create_if_missing(&folders.php_override(), override_note)?;
    create_if_missing(&folders.nginx_override(), nginx_note)?;
    create_if_missing(&folders.apache_override(), apache_note)?;

    let php_override = std::fs::read_to_string(folders.php_override()).ok();
    let generated =
        generate_php_project(paths, project, settings, installed, php_override.as_deref())?;
    write_file(&folders.etc.join("php.ini"), &generated.php_ini)?;
    let web_file = match generated.web_server {
        WebServerKind::Apache => "httpd.conf",
        WebServerKind::Nginx => "nginx.conf",
    };
    write_file(&folders.etc.join(web_file), &generated.web_server_conf)?;
    Ok(folders)
}

/// Writes a file, naming it in the error.
///
/// * `path` - the file.
/// * `content` - the text.
pub fn write_file(path: &Path, content: &str) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent()
        && let Err(source) = std::fs::create_dir_all(parent)
    {
        return Err(ConfigError::Write {
            path: parent.to_path_buf(),
            source,
        });
    }
    match std::fs::write(path, content) {
        Ok(()) => Ok(()),
        Err(source) => Err(ConfigError::Write {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Writes a file only when it does not exist yet, such as an override file the user owns.
///
/// * `path` - the file.
/// * `content` - the text of a new file.
pub(crate) fn create_if_missing(path: &Path, content: &str) -> Result<(), ConfigError> {
    if path.exists() {
        return Ok(());
    }
    write_file(path, content)
}

/// Fixed folders and component contents for snapshot tests, so snapshots do not depend on
/// the machine.
#[cfg(test)]
pub(crate) mod tests_support {
    use std::path::Path;

    use super::Installed;
    use crate::paths::Paths;

    pub(crate) fn fixture_paths() -> Paths {
        Paths::at(Path::new("D:\\PenDevoFixture"))
    }

    /// A PHP install with the usual Windows extensions, Apache 2.4.71 with its usual modules,
    /// and a CA bundle.
    pub(crate) fn fixture_installed(php_version: &str) -> Installed {
        let paths = fixture_paths();
        let bin = paths.bin();
        let mut extensions = Vec::new();
        for name in [
            "bz2",
            "curl",
            "enchant",
            "exif",
            "ffi",
            "fileinfo",
            "ftp",
            "gd",
            "gettext",
            "gmp",
            "imap",
            "intl",
            "ldap",
            "mbstring",
            "mysqli",
            "odbc",
            "opcache",
            "openssl",
            "pdo_mysql",
            "pdo_sqlite",
            "pgsql",
            "shmop",
            "soap",
            "sockets",
            "sodium",
            "sqlite3",
            "tidy",
            "xsl",
            "zip",
        ] {
            extensions.push(name.to_owned());
        }
        let php_5_or_7 = php_version.starts_with("5.") || php_version.starts_with("7.");
        if php_5_or_7 {
            // PHP 5 and 7 ship gd as php_gd2.dll.
            extensions.retain(|name| name != "gd");
            extensions.push("gd2".to_owned());
        }
        if php_5_or_7 && !php_version.starts_with("7.4") {
            // FFI arrived in PHP 7.4.
            extensions.retain(|name| name != "ffi");
        }
        if php_version.starts_with("5.")
            || php_version.starts_with("7.0")
            || php_version.starts_with("7.1")
        {
            // Sodium is bundled from PHP 7.2.
            extensions.retain(|name| name != "sodium");
        }
        if php_version.starts_with("8.5") || php_version.starts_with("8.6") {
            // OPcache is built in from PHP 8.5.
            extensions.retain(|name| name != "opcache");
        }
        extensions.sort();
        let mut modules = Vec::new();
        for name in [
            "access_compat",
            "alias",
            "auth_basic",
            "authn_core",
            "authz_core",
            "authz_host",
            "autoindex",
            "deflate",
            "dir",
            "env",
            "expires",
            "filter",
            "headers",
            "log_config",
            "mime",
            "proxy",
            "proxy_fcgi",
            "rewrite",
            "setenvif",
            "ssl",
        ] {
            modules.push(name.to_owned());
        }
        Installed {
            php_dir: bin.join("php").join(php_version),
            php_version: php_version.to_owned(),
            web_server_version: "2.4.71".to_owned(),
            php_extensions: extensions,
            ca_bundle: Some(bin.join("cacert").join("2026-11-05").join("cacert.pem")),
            xdebug_dll: None,
            web_server_dir: bin.join("apache").join("2.4.71"),
            apache_modules: modules,
            has_rotatelogs: true,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::project::tests::php_project;

    #[test]
    fn render_fills_every_placeholder_or_fails() {
        let mut values = BTreeMap::new();
        values.insert("name", "shop".to_owned());
        assert_eq!(
            render("t", "a {{name}} b {{name}}", &values).unwrap(),
            "a shop b shop"
        );
        let error = render("t", "{{missing}}", &values).unwrap_err();
        assert!(error.to_string().contains("{{missing}}"), "{error}");
        assert_eq!(render("t", "no close {{", &values).unwrap(), "no close {{");
    }

    #[test]
    fn sizes_parse_like_php() {
        assert_eq!(parse_size("128M"), Some(128 * 1024 * 1024));
        assert_eq!(parse_size("1g"), Some(1024 * 1024 * 1024));
        assert_eq!(parse_size("512K"), Some(512 * 1024));
        assert_eq!(parse_size("1000"), Some(1000));
        assert_eq!(parse_size("lots"), None);
        assert_eq!(parse_size(""), None);
    }

    #[test]
    fn post_max_size_never_falls_below_the_upload_limit() {
        let defaults = PhpSettings::default();
        let mut project = php_project("shop", 8080, 9100);
        let effective = EffectivePhp::resolve(&defaults, &project).unwrap();
        assert_eq!(effective.post_max_size, "128M");
        assert_eq!(effective.upload_limit_bytes, 128 * 1024 * 1024);
        assert_eq!(effective.fastcgi_timeout_secs, 300);

        project.php.upload_max_filesize = Some("256M".to_owned());
        project.php.max_execution_time = Some(0);
        let effective = EffectivePhp::resolve(&defaults, &project).unwrap();
        assert_eq!(effective.post_max_size, "256M");
        assert_eq!(effective.upload_limit_bytes, 256 * 1024 * 1024);
        assert_eq!(effective.fastcgi_timeout_secs, 3600);

        project.php.upload_max_filesize = Some("8G".to_owned());
        let effective = EffectivePhp::resolve(&defaults, &project).unwrap();
        assert_eq!(effective.apache_body_limit(), 2_147_483_647);

        project.php.upload_max_filesize = Some("big".to_owned());
        let error = EffectivePhp::resolve(&defaults, &project)
            .unwrap_err()
            .to_string();
        assert!(error.contains("upload_max_filesize"), "{error}");
    }

    #[test]
    fn write_creates_folders_and_keeps_override_files() {
        let root = std::env::temp_dir().join(format!("pendevo-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let project = php_project("shop", 8080, 9100);
        let installed = Installed::scan(&paths, &project).unwrap();
        let folders = ProjectFolders::of(&paths, &project.name);
        std::fs::create_dir_all(&folders.etc).unwrap();
        std::fs::write(folders.php_override(), "memory_limit = 2G\n").unwrap();

        write_php_project(&paths, &project, &Settings::default(), &installed).unwrap();
        assert!(folders.etc.join("nginx.conf").is_file());
        assert!(!folders.etc.join("logs").exists());
        assert!(!folders.etc.join("temp").exists());
        assert!(folders.temp().starts_with(&folders.run));
        assert!(folders.temp().is_dir());
        assert!(folders.sessions().is_dir());
        assert_eq!(
            std::fs::read_to_string(folders.php_override()).unwrap(),
            "memory_limit = 2G\n"
        );
        let php_ini = std::fs::read_to_string(folders.etc.join("php.ini")).unwrap();
        assert!(
            php_ini.trim_end().ends_with("memory_limit = 2G"),
            "the override comes last"
        );
        assert!(folders.nginx_override().is_file());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
