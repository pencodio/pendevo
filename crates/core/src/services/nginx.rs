//! Nginx: the generated `nginx.conf` of a project (spec: "Service-specific rules" for Nginx,
//! "Apache ↔ Nginx"). Nginx runs with `-p run\projects\<project>` as its prefix, so its pid
//! file and temporary folders never collide with another project on the same install.

use std::collections::BTreeMap;

use crate::ports::Port;
use crate::project::{PhpRuntime, Project};
use crate::project_check::url_rewriting::RewriteMode;
use crate::services::php_cgi::worker_ports;
use crate::services::{ConfigError, EffectivePhp, Installed, ProjectFolders, render, slashed};

const TEMPLATE: &str = include_str!("../../../../assets/templates/nginx.conf");

/// The Nginx release lines PenDevo has templates for. Both use the same template today;
/// a line that needs a different one gets its own entry here.
pub fn template_for(_version: &str) -> &'static str {
    TEMPLATE
}

/// Everything a project's `nginx.conf` is made from.
pub struct NginxInput<'a> {
    pub project: &'a Project,
    pub runtime: &'a PhpRuntime,
    pub folders: &'a ProjectFolders,
    pub effective: &'a EffectivePhp,
    pub installed: &'a Installed,
    /// What Nginx does with a URL that is not a file or folder: the project's URL rewriting
    /// in effect (roadmap 37.7).
    pub rewrite: RewriteMode,
    /// The Web proxy's key, from [`crate::services::proxy::backend_key`].
    pub backend_key: &'a str,
}

/// Generates `nginx.conf` for one PHP project.
///
/// * `input` - the project, its PHP values and what is installed.
///
/// Returns the file content.
pub fn nginx_conf(input: &NginxInput) -> Result<String, ConfigError> {
    let installed = input.installed;
    let conf_dir = installed.web_server_dir.join("conf");
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("project", input.project.name.to_string());
    values.insert("nginx_version", installed.web_server_version.clone());
    values.insert("override_path", slashed(&input.folders.nginx_override()));
    values.insert("pid_file", slashed(&input.folders.run.join("nginx.pid")));
    values.insert("error_log", slashed(&input.folders.logs.join("error.log")));
    values.insert(
        "access_log",
        slashed(&input.folders.logs.join("access.log")),
    );
    values.insert("mime_types", slashed(&conf_dir.join("mime.types")));
    values.insert("fastcgi_params", slashed(&conf_dir.join("fastcgi_params")));
    values.insert("temp_dir", slashed(&input.folders.temp()));
    values.insert(
        "client_max_body_size",
        input.effective.upload_limit_bytes.to_string(),
    );
    values.insert("port", input.runtime.backend_port.to_string());
    values.insert("document_root", slashed(&input.project.web_root_path()));
    values.insert("try_files", try_files(input.rewrite).to_owned());
    values.insert("backend_key", input.backend_key.to_owned());
    let host_names = crate::services::backend_host_names(input.project);
    let mut known_hosts = String::new();
    for name in &host_names {
        known_hosts.push_str(&format!("        \"{name}\" 1;\n"));
    }
    values.insert("known_hosts", known_hosts);
    let longest_key = host_names
        .iter()
        .map(String::len)
        .chain([input.backend_key.len()])
        .max()
        .unwrap_or(0);
    values.insert(
        "map_hash_bucket_size",
        map_hash_bucket_size(longest_key).to_string(),
    );
    let ports = worker_ports(input.runtime, &installed.php_version);
    let (fastcgi_pass, fastcgi_upstream) = fastcgi_target(&ports, &installed.php_version);
    values.insert("fastcgi_pass", fastcgi_pass);
    values.insert("fastcgi_upstream", fastcgi_upstream);
    values.insert(
        "fastcgi_timeout",
        input.effective.fastcgi_timeout_secs.to_string(),
    );
    render(
        "nginx.conf",
        template_for(&installed.web_server_version),
        &values,
    )
}

/// Returns a `map_hash_bucket_size` that holds a `map` key of the given length.
///
/// Nginx keeps each key in a bucket as a pointer plus the key padded to 8 bytes, and the
/// bucket needs room for one more pointer. The default bucket (32 on Windows builds) fails
/// with "could not build map_hash" as soon as a name is longer than about 20 characters.
///
/// * `longest_key` - the length in bytes of the longest key in the config's maps.
///
/// Returns a power of two, at least 128.
pub fn map_hash_bucket_size(longest_key: usize) -> usize {
    let pointer = 8;
    let padded_key = (longest_key + 2).div_ceil(8) * 8;
    let needed = pointer + padded_key + pointer;
    needed.next_power_of_two().max(128)
}

/// Returns where Nginx sends PHP requests and the `upstream` block that goes with it.
///
/// * `ports` - the php-cgi ports, from [`worker_ports`].
/// * `php_version` - the PHP build's version, for the comment.
///
/// Returns the `fastcgi_pass` target and the block (empty for one php-cgi port): with one
/// php-cgi per worker, each request goes to the least busy worker, and a refused connection
/// (a worker that is restarting) goes on to the next one.
fn fastcgi_target(ports: &[Port], php_version: &str) -> (String, String) {
    if ports.len() < 2 {
        let port = ports.first().map(|port| port.0).unwrap_or_default();
        return (format!("127.0.0.1:{port}"), String::new());
    }
    let mut block = format!(
        "    # PHP {php_version}: one php-cgi per worker, as its php-cgi ignores PHP_FCGI_CHILDREN\n    # on Windows.\n    upstream pendevo_php {{\n        least_conn;\n"
    );
    for port in ports {
        block.push_str(&format!("        server 127.0.0.1:{port} max_fails=0;\n"));
    }
    block.push_str("    }\n\n");
    ("pendevo_php".to_owned(), block)
}

/// The standard front-controller rule, or plain files. Anything else goes in
/// `nginx.override.conf`.
///
/// * `rewrite` - the project's URL rewriting in effect.
fn try_files(rewrite: RewriteMode) -> &'static str {
    match rewrite {
        RewriteMode::FrontController => "try_files $uri $uri/ /index.php?$args;",
        RewriteMode::FilesOnly => "try_files $uri $uri/ =404;",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Catalog, ComponentKind};
    use crate::project::tests::php_project;
    use crate::project::{Runtime, UrlRewriting};
    use crate::project_check::url_rewriting::url_rewriting_in_effect;
    use crate::services::tests_support::{fixture_installed, fixture_paths};
    use crate::settings::{PhpSettings, WebServerKind};

    fn generate(project: &Project) -> String {
        let Runtime::Php(runtime) = &project.runtime else {
            panic!("a PHP project");
        };
        generate_on(project, &runtime.php)
    }

    fn generate_on(project: &Project, php_version: &str) -> String {
        let Runtime::Php(runtime) = &project.runtime else {
            panic!("a PHP project");
        };
        let paths = fixture_paths();
        let folders = ProjectFolders::of(&paths, &project.name);
        let effective = EffectivePhp::resolve(&PhpSettings::default(), project).unwrap();
        let mut installed = fixture_installed(php_version);
        installed.web_server_dir = paths.bin().join("nginx").join(&runtime.web_server.version);
        installed.web_server_version = runtime.web_server.version.clone();
        nginx_conf(&NginxInput {
            project,
            runtime,
            folders: &folders,
            effective: &effective,
            installed: &installed,
            rewrite: url_rewriting_in_effect(project).mode,
            backend_key: "test-key",
        })
        .unwrap()
    }

    #[test]
    fn nginx_conf_for_every_catalog_version() {
        for release in Catalog::built_in().unwrap().releases(ComponentKind::Nginx) {
            let mut project = php_project("shop-api", 8082, 9108);
            project.template = crate::project::Template::Laravel;
            project.url_rewriting = UrlRewriting::FrontController;
            project.web_root = "public".to_owned();
            if let Runtime::Php(php) = &mut project.runtime {
                php.web_server.kind = WebServerKind::Nginx;
                php.web_server.version = release.version.clone();
            }
            insta::assert_snapshot!(
                format!("nginx_conf_{}", release.version),
                generate(&project)
            );
        }
    }

    #[test]
    fn old_php_gets_an_upstream_with_one_server_per_worker() {
        let mut project = php_project("legacy", 8084, 9121);
        if let Runtime::Php(php) = &mut project.runtime {
            php.workers = 3;
        }
        let text = generate_on(&project, "5.6.40");
        assert!(
            text.contains(
                "    upstream pendevo_php {\n        least_conn;\n        server 127.0.0.1:9121 max_fails=0;\n        server 127.0.0.1:9122 max_fails=0;\n        server 127.0.0.1:9123 max_fails=0;\n    }\n\n    server {"
            ),
            "{text}"
        );
        assert!(text.contains("fastcgi_pass pendevo_php;"), "{text}");
        assert!(!text.contains("9124"), "{text}");

        // PHP 7.1 and newer keep one php-cgi with its children on the first port.
        let text = generate_on(&project, "7.1.33");
        assert!(!text.contains("upstream"), "{text}");
        assert!(text.contains("fastcgi_pass 127.0.0.1:9121;"), "{text}");
    }

    #[test]
    fn a_blank_project_serves_plain_files() {
        let project = php_project("blank", 8083, 9112);
        let text = generate(&project);
        assert!(text.contains("try_files $uri $uri/ =404;"));
        assert!(text.contains("client_max_body_size 134217728;"));
        assert!(text.contains("fastcgi_read_timeout 300s;"));
    }

    /// A long project name or alias gets a map bucket big enough for it, so Nginx does not
    /// stop with "could not build map_hash".
    #[test]
    fn the_map_bucket_fits_the_longest_name() {
        assert_eq!(map_hash_bucket_size(0), 128);
        assert_eq!(map_hash_bucket_size(31), 128);
        assert_eq!(map_hash_bucket_size(110), 128);
        assert_eq!(map_hash_bucket_size(111), 256);
        assert_eq!(map_hash_bucket_size(253), 512);

        let mut project = php_project("blank", 8083, 9112);
        project.aliases = vec![format!("{}.localhost", "a".repeat(200))];
        let text = generate(&project);
        assert!(text.contains("map_hash_bucket_size 256;"), "{text}");
    }

    /// Roadmap 37.7: each URL rewriting mode gives its own `try_files`; Auto follows the
    /// folder.
    #[test]
    fn nginx_conf_per_url_rewriting_mode() {
        let mut project = php_project("rewrite", 8085, 9130);
        project.url_rewriting = UrlRewriting::FrontController;
        insta::assert_snapshot!("nginx_conf_front_controller", generate(&project));
        project.url_rewriting = UrlRewriting::FilesOnly;
        insta::assert_snapshot!("nginx_conf_files_only", generate(&project));

        let folder =
            std::env::temp_dir().join(format!("pendevo-nginx-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("public")).unwrap();
        std::fs::write(folder.join("artisan"), "").unwrap();
        std::fs::write(folder.join("public").join("index.php"), "").unwrap();
        project.folder = folder.clone();
        project.web_root = "public".to_owned();
        project.url_rewriting = UrlRewriting::Auto;
        assert!(generate(&project).contains("try_files $uri $uri/ /index.php?$args;"));
        std::fs::remove_file(folder.join("artisan")).unwrap();
        assert!(generate(&project).contains("try_files $uri $uri/ =404;"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
