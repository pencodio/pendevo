//! The generated config read by the real servers (spec: "Integration with real services").
//! Snapshot tests prove the files do not change by accident; this test proves Apache, Nginx,
//! PHP and MySQL accept them. It downloads the components once into
//! `target\tmp\real-config` and reuses them on later runs.
//!
//! Run with `cargo test -p pendevo-core --test all real_config:: -- --ignored`. A zip placed in
//! `target\tmp\real-config\downloads-cache\<kind>-<version>.zip` is used instead of downloading.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::{install, install_from_file, is_installed};
use pendevo_core::catalog::{Catalog, ComponentKind, Release};
use pendevo_core::certs::{Authority, DEFAULT_CERT, save_project_cert};
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::paths::Paths;
use pendevo_core::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};
use pendevo_core::ports::Port;
use pendevo_core::project::{
    Behaviour, Commands, NodeOptions, PhpOverrides, PhpRuntime, Project, ProjectId, Runtime,
    Template, WebServer,
};
use pendevo_core::runtime::project::nginx_arguments;
use pendevo_core::services::mysql::write_my_ini;
use pendevo_core::services::proxy::{Listen, ProxyFolders, ShareRoute, write_proxy_files};
use pendevo_core::services::{Installed, ProjectFolders, write_php_project};
use pendevo_core::settings::{Settings, WebServerKind};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-config")
}

/// Installs a release unless it is there already.
fn ensure_installed(paths: &Paths, release: &Release) {
    let bin = paths.bin();
    if is_installed(&bin, release.kind, &release.version) {
        return;
    }
    let cancel = AtomicBool::new(false);
    let cached = root().join("downloads-cache").join(format!(
        "{}-{}.zip",
        release.kind.folder_name(),
        release.version
    ));
    let result = if cached.is_file() {
        install_from_file(&cached, release, &bin, &mut |_| {}, &cancel)
    } else {
        install(
            &Downloader::new(),
            release,
            &bin,
            &paths.downloads(),
            &mut |_| {},
            &cancel,
        )
    };
    result.unwrap_or_else(|error| panic!("{} {}: {error}", release.kind, release.version));
}

/// Runs a program to its end and returns its exit code and output.
fn run(program: &Path, arguments: &[&str], working_dir: &Path) -> (u32, String) {
    let job = Job::new().unwrap();
    let log = working_dir.join(format!(
        "check-{}.log",
        program.file_stem().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_file(&log);
    let mut argument_list = Vec::new();
    for argument in arguments {
        argument_list.push(OsString::from(argument));
    }
    let mut path = OsString::new();
    path.push(program.parent().unwrap().as_os_str());
    path.push(";");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    let mut environment = vec![(OsString::from("PATH"), path)];
    for name in ["SystemRoot", "SystemDrive", "WINDIR", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    let child = spawn(&SpawnRequest {
        program: program.to_path_buf(),
        command_line: CommandLine::Arguments(argument_list),
        working_dir: working_dir.to_path_buf(),
        environment,
        output_log: Some(log.clone()),
        job: &job,
        window: Window::Hidden,
    })
    .unwrap();
    let code = child
        .wait(Some(Duration::from_secs(60)))
        .unwrap()
        .expect("the check finished");
    (code, std::fs::read_to_string(&log).unwrap_or_default())
}

fn project(
    name: &str,
    php: &str,
    kind: WebServerKind,
    server_version: &str,
    backend: u16,
    fastcgi: u16,
) -> Project {
    let folder = root().join("www").join(name);
    std::fs::create_dir_all(folder.join("public")).unwrap();
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name: ProjectId::new(name).unwrap(),
        folder,
        web_root: "public".to_owned(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Laravel,
        runtime: Runtime::Php(PhpRuntime {
            php: php.to_owned(),
            web_server: WebServer {
                kind,
                version: server_version.to_owned(),
            },
            backend_port: Port(backend),
            fastcgi_port: Port(fastcgi),
            workers: 4,
            node: None,
        }),
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment: Default::default(),
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    }
}

#[test]
#[ignore = "downloads PHP, Apache, Nginx, MySQL and the CA bundle once (about 330 MB); run with --ignored"]
fn the_servers_accept_the_generated_config() {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let catalog = Catalog::built_in().unwrap();
    let php = catalog
        .releases(ComponentKind::Php)
        .into_iter()
        .find(|release| release.version.starts_with("8.4."))
        .unwrap();
    let apache = catalog.releases(ComponentKind::Apache)[0];
    let nginx = catalog
        .releases(ComponentKind::Nginx)
        .into_iter()
        .find(|release| {
            release.note.as_deref() == Some("stable") || release.build.contains("stable")
        })
        .unwrap_or(catalog.releases(ComponentKind::Nginx)[0]);
    let mysql = catalog
        .releases(ComponentKind::Mysql)
        .into_iter()
        .find(|release| release.version.starts_with("8.4."))
        .unwrap();
    let ca_bundle = catalog.releases(ComponentKind::CaBundle)[0];
    for release in [php, apache, nginx, mysql, ca_bundle] {
        ensure_installed(&paths, release);
    }
    let settings = Settings::default();

    // PHP: every enabled extension loads without a warning.
    let apache_project = project(
        "real-apache",
        &php.version,
        WebServerKind::Apache,
        &apache.version,
        18080,
        19100,
    );
    let installed = Installed::scan(&paths, &apache_project).unwrap();
    assert!(installed.ca_bundle.is_some());
    let folders = write_php_project(&paths, &apache_project, &settings, &installed).unwrap();
    let php_ini = folders.etc.join("php.ini");
    let php_exe = installed.php_dir.join("php.exe");
    let (code, output) = run(
        &php_exe,
        &["-c", php_ini.to_str().unwrap(), "-m"],
        &folders.etc,
    );
    assert_eq!(code, 0, "{output}");
    assert!(
        !output.contains("Warning") && !output.contains("Unable to load"),
        "{output}"
    );
    for module in ["curl", "openssl", "mbstring", "pdo_mysql", "Zend OPcache"] {
        assert!(output.contains(module), "{module} is not loaded:\n{output}");
    }
    let (code, output) = run(
        &php_exe,
        &[
            "-c",
            php_ini.to_str().unwrap(),
            "-r",
            "echo ini_get('curl.cainfo');",
        ],
        &folders.etc,
    );
    assert_eq!(code, 0, "{output}");
    assert!(output.ends_with("cacert.pem"), "{output}");
    let php_cgi = installed.php_dir.join("php-cgi.exe");
    let (code, output) = run(
        &php_cgi,
        &["-c", php_ini.to_str().unwrap(), "-v"],
        &folders.etc,
    );
    assert_eq!(code, 0, "{output}");

    // Apache: httpd -t.
    let httpd = installed.web_server_dir.join("bin").join("httpd.exe");
    let httpd_conf = folders.etc.join("httpd.conf");
    let (code, output) = run(
        &httpd,
        &["-t", "-f", httpd_conf.to_str().unwrap()],
        &folders.etc,
    );
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("Syntax OK"), "{output}");

    // Nginx: nginx -t with the project's own prefix.
    let nginx_project = project(
        "real-nginx",
        &php.version,
        WebServerKind::Nginx,
        &nginx.version,
        18081,
        19104,
    );
    let installed = Installed::scan(&paths, &nginx_project).unwrap();
    let folders: ProjectFolders =
        write_php_project(&paths, &nginx_project, &settings, &installed).unwrap();
    let nginx_exe = installed.web_server_dir.join("nginx.exe");
    let arguments = nginx_arguments(
        &folders.run,
        &folders.etc.join("nginx.conf"),
        &folders.logs.join("error.log"),
        &["-t"],
    );
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (code, output) = run(&nginx_exe, &arguments, &folders.run);
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("test is successful"), "{output}");

    // The Web proxy: nginx -t with both projects and a Node project routed, and each of them
    // shared on public hostnames.
    let proxy = ProxyFolders::of(&paths);
    let mut node_project = nginx_project.clone();
    node_project.name = pendevo_core::project::ProjectId::new("shop-node").unwrap();
    node_project.domain = "shop-node.test".to_owned();
    node_project.runtime = pendevo_core::project::Runtime::Js(pendevo_core::project::JsRuntime {
        engine: pendevo_core::project::JsEngine::Node,
        version: "24.11.1".to_owned(),
        app_port: Port(13000),
    });
    let projects = vec![apache_project, nginx_project, node_project];
    let mut shares = Vec::new();
    for (index, project) in projects.iter().enumerate() {
        shares.push(ShareRoute {
            project: project.name.as_str().to_owned(),
            hosts: vec![
                format!("calm-river-{index}.trycloudflare.com"),
                format!("{}.example.com", project.name.as_str()),
            ],
        });
    }
    write_proxy_files(
        &proxy,
        &installed.web_server_dir,
        &Listen::http(Port(18000), true),
        &projects,
        &[],
        &shares,
    )
    .unwrap();
    assert!(proxy.share_file("shop-node").is_file());
    let arguments = nginx_arguments(
        &proxy.run,
        &proxy.main_conf(),
        &proxy.logs.join("error.log"),
        &["-t"],
    );
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (code, output) = run(&nginx_exe, &arguments, &proxy.run);
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("test is successful"), "{output}");

    // The Web proxy with local HTTPS: real certificates, nginx -t again.
    let authority = Authority::create(time::OffsetDateTime::now_utc()).unwrap();
    let now = time::OffsetDateTime::now_utc();
    for project in &projects {
        let names = vec![project.domain.clone()];
        let certificate = authority.issue(&names, now).unwrap();
        save_project_cert(&paths, project.name.as_str(), &certificate).unwrap();
    }
    let certificate = authority.issue(&["localhost".to_owned()], now).unwrap();
    save_project_cert(&paths, DEFAULT_CERT, &certificate).unwrap();
    let listen = Listen {
        http: Port(18000),
        https: Some(Port(18443)),
        ipv6: true,
    };
    write_proxy_files(
        &proxy,
        &installed.web_server_dir,
        &listen,
        &projects,
        &[],
        &shares,
    )
    .unwrap();
    let route = std::fs::read_to_string(proxy.site_file(projects[0].name.as_str())).unwrap();
    assert!(route.contains("listen 127.0.0.1:18443 ssl;"), "{route}");
    let (code, output) = run(&nginx_exe, &arguments, &proxy.run);
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("test is successful"), "{output}");

    // MySQL: mysqld --validate-config.
    let instance = Instance {
        pinned_build: None,
        name: "mysql-8.4".to_owned(),
        engine: Engine::Mysql,
        version: mysql.version.clone(),
        port: Port(13307),
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let my_ini = write_my_ini(&paths, &instance).unwrap();
    let mysqld = paths
        .bin()
        .join("mysql")
        .join(&mysql.version)
        .join("bin")
        .join("mysqld.exe");
    let defaults = format!("--defaults-file={}", my_ini.display());
    let (code, output) = run(&mysqld, &[&defaults, "--validate-config"], &paths.run());
    assert_eq!(code, 0, "{output}");
}
