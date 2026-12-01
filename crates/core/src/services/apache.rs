//! Apache: the generated `httpd.conf` of a project (spec: "Service-specific rules" for
//! Apache, "Kept in step for you", log rotation through `rotatelogs.exe`).

use std::collections::BTreeMap;
use std::path::Path;

use crate::project::{PhpRuntime, Project};
use crate::services::{ConfigError, EffectivePhp, Installed, ProjectFolders, render, slashed};

const TEMPLATE: &str = include_str!("../../../../assets/templates/httpd.conf");

/// Modules loaded when their file exists, in this order.
const WANTED_MODULES: [&str; 17] = [
    "authz_core",
    "authz_host",
    "access_compat",
    "alias",
    "autoindex",
    "deflate",
    "dir",
    "env",
    "expires",
    "filter",
    "headers",
    "log_config",
    "mime",
    "rewrite",
    "setenvif",
    "proxy",
    "proxy_fcgi",
];

/// Everything `httpd.conf` is made from.
pub struct ApacheInput<'a> {
    pub project: &'a Project,
    pub runtime: &'a PhpRuntime,
    pub folders: &'a ProjectFolders,
    pub effective: &'a EffectivePhp,
    pub installed: &'a Installed,
    /// Settings → max size of one log file, for `rotatelogs.exe`.
    pub max_log_size_mb: u32,
}

/// Generates `httpd.conf` for one project.
///
/// * `input` - the project, its PHP values and what is installed.
///
/// Returns the file content.
pub fn httpd_conf(input: &ApacheInput) -> Result<String, ConfigError> {
    let installed = input.installed;
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("project", input.project.name.to_string());
    values.insert("apache_version", installed.web_server_version.clone());
    values.insert("override_path", slashed(&input.folders.apache_override()));
    values.insert("server_root", slashed(&installed.web_server_dir));
    values.insert("port", input.runtime.backend_port.to_string());
    values.insert("pid_file", slashed(&input.folders.run.join("httpd.pid")));
    values.insert("modules", module_lines(&installed.apache_modules));
    values.insert(
        "timeout",
        input.effective.fastcgi_timeout_secs.max(60).to_string(),
    );
    values.insert(
        "limit_request_body",
        input.effective.apache_body_limit().to_string(),
    );
    let error_log = input.folders.logs.join("apache-error.log");
    let access_log = input.folders.logs.join("apache-access.log");
    values.insert(
        "error_log",
        log_target(&error_log, installed.has_rotatelogs, input.max_log_size_mb),
    );
    values.insert(
        "access_log",
        log_target(&access_log, installed.has_rotatelogs, input.max_log_size_mb),
    );
    values.insert("document_root", slashed(&input.project.web_root_path()));
    values.insert(
        "fastcgi_timeout",
        input.effective.fastcgi_timeout_secs.to_string(),
    );
    values.insert("fastcgi_port", input.runtime.fastcgi_port.to_string());
    render("httpd.conf", TEMPLATE, &values)
}

/// The `LoadModule` lines for wanted modules whose file exists.
fn module_lines(available: &[String]) -> String {
    let mut lines = Vec::new();
    for wanted in WANTED_MODULES {
        if available.iter().any(|name| name == wanted) {
            lines.push(format!(
                "LoadModule {wanted}_module modules/mod_{wanted}.so"
            ));
        }
    }
    lines.join("\n")
}

/// A log destination: piped through `rotatelogs.exe` (keeps three files of the size limit)
/// when it exists, else the file itself.
fn log_target(file: &Path, has_rotatelogs: bool, max_size_mb: u32) -> String {
    if has_rotatelogs {
        format!(
            "\"|bin/rotatelogs.exe -n 3 \\\"{}\\\" {}M\"",
            slashed(file),
            max_size_mb.max(1)
        )
    } else {
        format!("\"{}\"", slashed(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, ComponentKind};
    use crate::project::tests::php_project;
    use crate::project::{Runtime, Template};
    use crate::services::tests_support::{fixture_installed, fixture_paths};
    use crate::settings::{PhpSettings, WebServerKind};

    fn generate(project: &Project, installed: &Installed) -> String {
        let Runtime::Php(runtime) = &project.runtime else {
            panic!("a PHP project");
        };
        let paths = fixture_paths();
        let folders = ProjectFolders::of(&paths, &project.name);
        let effective = EffectivePhp::resolve(&PhpSettings::default(), project).unwrap();
        httpd_conf(&ApacheInput {
            project,
            runtime,
            folders: &folders,
            effective: &effective,
            installed,
            max_log_size_mb: 20,
        })
        .unwrap()
    }

    fn apache_project(version: &str) -> Project {
        let mut project = php_project("joomla-demo", 8081, 9104);
        project.template = Template::Joomla;
        if let Runtime::Php(php) = &mut project.runtime {
            php.web_server.kind = WebServerKind::Apache;
            php.web_server.version = version.to_owned();
        }
        project
    }

    #[test]
    fn httpd_conf_for_every_catalog_version() {
        for release in Catalog::built_in().unwrap().releases(ComponentKind::Apache) {
            let project = apache_project(&release.version);
            let mut installed = fixture_installed("8.4.28");
            installed.web_server_version = release.version.clone();
            insta::assert_snapshot!(
                format!("httpd_conf_{}", release.version),
                generate(&project, &installed)
            );
        }
    }

    #[test]
    fn httpd_conf_without_rotatelogs_and_with_a_web_root() {
        let mut project = apache_project("2.4.71");
        project.web_root = "public".to_owned();
        project.php.upload_max_filesize = Some("256M".to_owned());
        let mut installed = fixture_installed("8.4.28");
        installed.has_rotatelogs = false;
        installed.apache_modules.retain(|name| name != "autoindex");
        let text = generate(&project, &installed);
        assert!(text.contains("DocumentRoot \"D:/PenDevo/www/joomla-demo/public\""));
        assert!(text.contains("LimitRequestBody 268435456"));
        assert!(!text.contains("mod_autoindex"));
        assert!(
            text.contains(
                "ErrorLog \"D:/PenDevo/data/logs/projects/joomla-demo/apache-error.log\""
            )
        );
    }
}
