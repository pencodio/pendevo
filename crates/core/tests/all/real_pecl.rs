//! Milestone 15 with the real PECL builds from downloads.php.net: redis, apcu and imagick install
//! into PHP 7.4 and PHP 8.4 from PenDevo's pinned list (with mongodb, the fourth entry since
//! milestone 17, whose own use is tested with MongoDB), load in php-cgi through the project's
//! `php.ini`, and work in a real project page: Redis talks to a PenDevo Redis server, APCu keeps
//! a value, and Imagick writes and reads a PNG with the ImageMagick files PenDevo unpacked.
//!
//! Components and the extensions are downloaded once into `target\tmp\real-config` (shared
//! with the other real tests). Run with
//! `cargo test -p pendevo-core --test all real_pecl:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::pecl;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::process::state::StateKind;
use pendevo_core::process::supervisor::Service;
use pendevo_core::project::{
    Behaviour, Commands, NodeOptions, PhpOverrides, PhpRuntime, Project, ProjectId, Runtime,
    Template, WebServer,
};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::runtime::shared::redis_spec;
use pendevo_core::settings::WebServerKind;

use crate::common::{Setup, clock, release, root, setup, start, wait_for_page};

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The port of the Redis server the pages talk to.
const REDIS_PORT: Port = Port(16381);

/// The page that uses all three extensions.
const PAGE: &str = r#"<?php
$redis = new Redis();
$redis->connect('127.0.0.1', 16381);
$redis->set('pecl-' . PHP_VERSION, 'redis-ok');
apcu_store('pecl', 'apcu-ok');
$image = new Imagick();
$image->newImage(20, 10, new ImagickPixel('red'));
$image->setImageFormat('png');
$blob = $image->getImageBlob();
$read = new Imagick();
$read->readImageBlob($blob);
echo 'php=' . PHP_VERSION
    . ' redis=' . $redis->get('pecl-' . PHP_VERSION)
    . ' apcu=' . apcu_fetch('pecl')
    . ' png=' . $read->getImageWidth() . 'x' . $read->getImageHeight() . ' ' . $read->getImageFormat()
    . ' loaded=' . implode(',', array_filter(['redis', 'apcu', 'imagick'], 'extension_loaded'));
"#;

/// Installs the three extensions into a PHP build unless they are there already.
///
/// * `paths` - the app folders.
/// * `php_version` - the PHP build.
fn ensure_extensions(paths: &Paths, php_version: &str) {
    let php_dir = component_dir(&paths.bin(), ComponentKind::Php, php_version);
    let downloader = Downloader::new();
    for (extension, _) in pecl::EXTENSIONS {
        let ready = pecl::extension_dll(&php_dir, extension).is_file()
            && (extension != "imagick" || pecl::imagick_dir(&php_dir).is_dir());
        if ready {
            continue;
        }
        let build = pecl::build_for(extension, php_version)
            .unwrap_or_else(|| panic!("no {extension} build for PHP {php_version}"));
        println!(
            "installing {extension} {} for PHP {php_version}",
            build.version
        );
        pecl::install(
            &downloader,
            &build,
            &php_dir,
            &paths.downloads(),
            1,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap_or_else(|error| panic!("{extension} for PHP {php_version}: {error}"));
    }
}

/// A plain PHP project on Nginx with the three extensions turned on.
fn project(setup: &Setup, name: &str, php_version: &str, backend: u16, fastcgi: u16) -> Project {
    let folder = root().join("www").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("index.php"), PAGE).unwrap();
    let mut php = PhpOverrides::default();
    for (extension, _) in pecl::EXTENSIONS {
        php.extensions.insert(extension.to_owned(), true);
    }
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name: ProjectId::new(name).unwrap(),
        folder,
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: Runtime::Php(PhpRuntime {
            php: php_version.to_owned(),
            web_server: WebServer {
                kind: WebServerKind::Nginx,
                version: setup.nginx.version.clone(),
            },
            backend_port: Port(backend),
            fastcgi_port: Port(fastcgi),
            workers: 1,
            node: None,
        }),
        php,
        node: NodeOptions::default(),
        environment: BTreeMap::new(),
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    }
}

/// Returns the project's generated `php.ini`.
fn php_ini(paths: &Paths, name: &str) -> String {
    std::fs::read_to_string(paths.etc().join("projects").join(name).join("php.ini"))
        .unwrap_or_default()
}

#[test]
#[ignore = "downloads PHP 7.4 and 8.4, Nginx, Redis and the PECL builds (about 65 MB) once"]
fn redis_apcu_and_imagick_work_on_php_7_4_and_8_4() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Php, "7.4."), (ComponentKind::Redis, "")]);
    let catalog = Catalog::built_in().unwrap();
    let php_74 = release(&catalog, ComponentKind::Php, "7.4.").version;
    let php_84 = setup.php.version.clone();
    assert!(
        php_74.starts_with("7.4."),
        "no PHP 7.4 in the catalog: {php_74}"
    );

    let redis = release(&catalog, ComponentKind::Redis, "");
    let instance = Instance {
        pinned_build: None,
        name: "redis-pecl".to_owned(),
        engine: Engine::Redis,
        version: redis.version,
        port: REDIS_PORT,
        start_on_open: false,
        initialized: false,
        admin_password: None,
        root_password: None,
        users: Vec::new(),
        config: Default::default(),
    };
    let _ = std::fs::remove_dir_all(instance.data_folder(setup.paths.data()));
    let redis_service = Service::new(redis_spec(&setup.paths, &instance).unwrap(), clock());
    let status = redis_service.start().unwrap();
    assert_eq!(status.state.kind(), StateKind::Running, "{status:?}");

    let cases = [
        (php_74, "pecl-php74", 18281u16, 19281u16),
        (php_84, "pecl-php84", 18282, 19282),
    ];
    let mut failures = Vec::new();
    for (php_version, name, backend, fastcgi) in cases {
        ensure_extensions(&setup.paths, &php_version);
        let project = project(&setup, name, &php_version, backend, fastcgi);
        let runner =
            ProjectRunner::prepare(&setup.paths, &setup.settings, &project, clock()).unwrap();
        start(&runner);
        let ini = php_ini(&setup.paths, name);
        for extension in ["apcu", "imagick", "redis"] {
            assert!(
                ini.contains(&format!("extension={extension}")),
                "{name}: php.ini does not load {extension}:\n{ini}"
            );
        }
        let page = wait_for_page(
            Port(backend),
            &format!("{name}.localhost"),
            "php=",
            Duration::from_secs(30),
        );
        println!("{name}: {}", page.text.trim());
        let expected = [
            "redis=redis-ok",
            "apcu=apcu-ok",
            "png=20x10 PNG",
            "loaded=redis,apcu,imagick",
        ];
        for part in expected {
            if !page.text.contains(part) {
                failures.push(format!("{name}: no \"{part}\" in {}", page.text.trim()));
            }
        }
        runner.stop();
    }
    let _ = redis_service.stop();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Removing imagick deletes its DLL and the ImageMagick folder from the build.
#[test]
#[ignore = "downloads PHP 8.4 and imagick (31 MB) once"]
fn imagick_is_removed_with_its_libraries() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let php_dir = component_dir(&setup.paths.bin(), ComponentKind::Php, &setup.php.version);
    ensure_extensions(&setup.paths, &setup.php.version);
    let library = pecl::imagick_dir(&php_dir);
    assert!(library.join("CORE_RL_MagickCore_.dll").is_file());
    assert!(Path::new(&library.join("config")).is_dir());
    pecl::remove(&php_dir, "imagick").unwrap();
    assert!(!pecl::extension_dll(&php_dir, "imagick").exists());
    assert!(!library.exists());
}
