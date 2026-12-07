//! Apache: the generated `httpd.conf` of a project (spec: "Service-specific rules" for
//! Apache, "Kept in step for you", log rotation through `rotatelogs.exe`).

use std::collections::BTreeMap;
use std::path::Path;

use crate::ports::Port;
use crate::project::{PhpRuntime, Project};
use crate::services::php_cgi::worker_ports;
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
    /// The Web proxy's key, from [`crate::services::proxy::backend_key`].
    pub backend_key: &'a str,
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
    let ports = worker_ports(input.runtime, &installed.php_version);
    let balanced = ports.len() >= 2;
    values.insert("modules", module_lines(&installed.apache_modules, balanced));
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
    let (handler, balancer) =
        php_handler(&ports, &installed.php_version, &installed.apache_modules);
    values.insert("php_handler", handler);
    values.insert("php_balancer", balancer);
    values.insert("host_check", host_check(input.project, input.backend_key));
    render("httpd.conf", TEMPLATE, &values)
}

/// Returns the lines that refuse a request straight to the project's port with a `Host` that
/// is not one of its names, `127.0.0.1` or `localhost`, unless it carries the Web proxy's key
/// (security review M5), and that keep the key away from PHP.
///
/// * `project` - the project.
/// * `backend_key` - the Web proxy's key.
///
/// Returns the lines, each ending in a new line.
fn host_check(project: &Project, backend_key: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    for name in crate::services::backend_host_names(project) {
        names.push(name.replace('.', "\\."));
    }
    let header = crate::services::proxy::BACKEND_KEY_HEADER;
    // The header stays on the request, as Apache checks again after a folder's index or a
    // rewrite sends the request on (to index.php, say); only PHP's copy is removed.
    let php_variable = format!("HTTP_{}", header.to_ascii_uppercase().replace('-', "_"));
    format!(
        "<If \"%{{HTTP:{header}}} != '{backend_key}' && %{{HTTP_HOST}} !~ m#^({})(:[0-9]+)?$#i\">\n    Require all denied\n</If>\nProxyFCGISetEnvIf \"true\" !{php_variable}\n",
        names.join("|")
    )
}

/// Modules a project with one php-cgi per worker loads too, when their file exists: the
/// balancer, its shared memory and the two ways it picks a worker.
const BALANCER_MODULES: [&str; 4] = [
    "proxy_balancer",
    "slotmem_shm",
    "lbmethod_bybusyness",
    "lbmethod_byrequests",
];

/// The `LoadModule` lines for wanted modules whose file exists.
///
/// * `available` - the module names found in `modules`.
/// * `balanced` - the project runs one php-cgi per worker, so the balancer modules load too.
fn module_lines(available: &[String], balanced: bool) -> String {
    let mut lines = Vec::new();
    let mut wanted_modules: Vec<&str> = WANTED_MODULES.to_vec();
    if balanced {
        wanted_modules.extend(BALANCER_MODULES);
    }
    for wanted in wanted_modules {
        if available.iter().any(|name| name == wanted) {
            lines.push(format!(
                "LoadModule {wanted}_module modules/mod_{wanted}.so"
            ));
        }
    }
    lines.join("\n")
}

/// Returns the handler of PHP files and the balancer that goes with it.
///
/// * `ports` - the php-cgi ports, from [`worker_ports`].
/// * `php_version` - the PHP build's version, for the comment.
/// * `available` - the module names found in `modules`, to pick how a worker is chosen.
///
/// Returns the `SetHandler` target and the balancer block (empty for one php-cgi port). With
/// one php-cgi per worker, each request goes to the least busy worker, a refused connection
/// (a worker that is restarting) goes on to the next one, and a worker is tried again at
/// once after an error (`retry=0`).
fn php_handler(ports: &[Port], php_version: &str, available: &[String]) -> (String, String) {
    if ports.len() < 2 {
        let port = ports.first().map(|port| port.0).unwrap_or_default();
        return (format!("proxy:fcgi://127.0.0.1:{port}/"), String::new());
    }
    let method = if available.iter().any(|name| name == "lbmethod_bybusyness") {
        "bybusyness"
    } else {
        "byrequests"
    };
    let mut block = format!(
        "# PHP {php_version}: one php-cgi per worker, as its php-cgi ignores PHP_FCGI_CHILDREN on\n# Windows.\n<Proxy \"balancer://pendevo-php\">\n"
    );
    for port in ports {
        block.push_str(&format!(
            "    BalancerMember \"fcgi://127.0.0.1:{port}\" retry=0\n"
        ));
    }
    block.push_str(&format!("    ProxySet lbmethod={method}\n</Proxy>\n"));
    block.push_str(
        "ProxyFCGISetEnvIf \"reqenv('SCRIPT_FILENAME') =~ m#^proxy:balancer://[^/]+/([A-Za-z]:/.*)$#\" SCRIPT_FILENAME \"$1\"\n",
    );
    ("proxy:balancer://pendevo-php/".to_owned(), block)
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
            backend_key: "test-key",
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
    fn old_php_gets_a_balancer_with_one_member_per_worker() {
        let mut project = apache_project("2.4.71");
        if let Runtime::Php(php) = &mut project.runtime {
            php.workers = 3;
        }
        let mut installed = fixture_installed("7.0.33");
        for name in BALANCER_MODULES {
            installed.apache_modules.push(name.to_owned());
        }
        let text = generate(&project, &installed);
        assert!(
            text.contains(
                "<Proxy \"balancer://pendevo-php\">\n    BalancerMember \"fcgi://127.0.0.1:9104\" retry=0\n    BalancerMember \"fcgi://127.0.0.1:9105\" retry=0\n    BalancerMember \"fcgi://127.0.0.1:9106\" retry=0\n    ProxySet lbmethod=bybusyness\n</Proxy>\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("    SetHandler \"proxy:balancer://pendevo-php/\"\n"),
            "{text}"
        );
        for name in BALANCER_MODULES {
            assert!(
                text.contains(&format!("LoadModule {name}_module modules/mod_{name}.so")),
                "{name}: {text}"
            );
        }
        assert!(!text.contains("9107"), "{text}");

        // Without mod_lbmethod_bybusyness the balancer counts requests instead.
        installed
            .apache_modules
            .retain(|name| name != "lbmethod_bybusyness");
        let text = generate(&project, &installed);
        assert!(text.contains("ProxySet lbmethod=byrequests"), "{text}");

        // PHP 7.1 and newer keep one php-cgi on the first port and load no balancer.
        installed.php_version = "7.1.33".to_owned();
        let text = generate(&project, &installed);
        assert!(!text.contains("balancer"), "{text}");
        assert!(
            text.contains("    SetHandler \"proxy:fcgi://127.0.0.1:9104/\"\n"),
            "{text}"
        );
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
