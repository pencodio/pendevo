//! Roadmap 28.1: PenDevo with old Node.js builds. Node 10.24.1 and 14.21.3 (both with npm 6)
//! are downloaded from nodejs.org, checked against the SHA-256 in their SHASUMS256.txt, and
//! then:
//! - the DNS preload resolves `.localhost` names without an "experimental" warning;
//! - npm install runs on the first start and not again on the second (npm 6 writes no
//!   `node_modules/.package-lock.json`, so PenDevo's own marker counts);
//! - corepack is found only in the build that ships it (14.19 and newer).
//!
//! Run with `cargo test -p pendevo-core --test all real_old_node:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::time::Duration;

use pendevo_core::catalog::download::Downloader;
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{ComponentKind, Release};
use pendevo_core::paths::Paths;
use pendevo_core::ports::Port;
use pendevo_core::project::{
    Behaviour, Commands, InstallStep, JsEngine, JsRuntime, NodeOptions, PhpOverrides,
    ProcessCommand, Project, ProjectId, Runtime, Template,
};
use pendevo_core::runtime::oneshot::{self, OneShot};
use pendevo_core::runtime::project::{ProjectRunner, arguments};
use pendevo_core::runtime::write_dns_preload;
use pendevo_core::settings::Settings;

use crate::common::{clock, ensure_installed, root, start};

/// Returns a Node.js release from nodejs.org with the SHA-256 its SHASUMS256.txt gives.
///
/// * `version` - the version, such as "10.24.1".
fn node_release(version: &str) -> Release {
    let base = format!("https://nodejs.org/dist/v{version}");
    let file_name = format!("node-v{version}-win-x64.zip");
    let sums = Downloader::new()
        .get_text(&format!("{base}/SHASUMS256.txt"))
        .unwrap();
    let sha256 = sums
        .lines()
        .find_map(|line| {
            let (hash, name) = line.split_once("  ")?;
            (name.trim() == file_name).then(|| hash.trim().to_owned())
        })
        .unwrap_or_else(|| panic!("{file_name} is not in SHASUMS256.txt"));
    serde_json::from_value(serde_json::json!({
        "kind": "node",
        "version": version,
        "build": "win x64",
        "urls": [format!("{base}/{file_name}")],
        "sha256": sha256,
        "archive": "zip",
    }))
    .unwrap()
}

/// A Node project on one Node build that installs with npm and runs a small server.
///
/// * `name` - the project name.
/// * `folder` - the project folder.
/// * `version` - the Node.js version.
fn node_project(name: &str, folder: &std::path::Path, version: &str) -> Project {
    Project {
        start_with: Vec::new(),
        pinned_builds: Default::default(),
        schema: 1,
        name: ProjectId::new(name).unwrap(),
        folder: folder.to_path_buf(),
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: version.to_owned(),
            app_port: Port(13007),
        }),
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment: BTreeMap::new(),
        commands: Commands {
            install: vec![InstallStep::Node],
            processes: vec![ProcessCommand {
                name: "server".to_owned(),
                command: "node server.js {port}".to_owned(),
                auto_restart: false,
            }],
        },
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    }
}

#[test]
#[ignore = "downloads Node.js 10 and 14 from nodejs.org; run with --ignored"]
fn old_node_builds_resolve_localhost_install_once_and_report_corepack() {
    let paths = Paths::at(&root());
    paths.create_folders().unwrap();
    let settings = Settings::default();
    write_dns_preload(&paths).unwrap();

    // A server on 127.0.0.1 that the preload must find for a .localhost name.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 9\r\n\r\nhello old");
        }
    });

    for (version, corepack) in [("10.24.1", false), ("14.21.3", true)] {
        ensure_installed(&paths, &node_release(version));
        let node_dir = component_dir(&paths.bin(), ComponentKind::Node, version);
        assert_eq!(
            pendevo_core::node::has_corepack(&node_dir),
            corepack,
            "corepack in Node {version}"
        );

        let name = format!("old-node-{}", version.split('.').next().unwrap());
        let folder = root().join("www").join(&name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("local-dep")).unwrap();
        std::fs::write(
            folder.join("local-dep").join("package.json"),
            r#"{ "name": "local-dep", "version": "1.0.0" }"#,
        )
        .unwrap();
        std::fs::write(
            folder.join("package.json"),
            format!(
                r#"{{ "name": "{name}", "version": "1.0.0", "private": true, "dependencies": {{ "local-dep": "file:local-dep" }} }}"#
            ),
        )
        .unwrap();
        std::fs::write(
            folder.join("server.js"),
            "require('http').createServer(function (request, response) { response.end('ok'); })\n  .listen(Number(process.argv[2]), '127.0.0.1');\n",
        )
        .unwrap();
        let project = node_project(&name, &folder, version);

        // The preload: a .localhost name answers from 127.0.0.1, with no warning in the log.
        let environment = ProjectRunner::terminal_environment(&paths, &settings, &project).unwrap();
        let script = format!(
            "require('http').get('http://shop.localhost:{port}/', function (res) {{ let body = ''; \
             res.on('data', function (chunk) {{ body += chunk; }}); \
             res.on('end', function () {{ console.log('GET ' + body); }}); }}) \
             .setTimeout(5000, function () {{ console.log('TIMEOUT'); process.exit(0); }}) \
             .on('error', function (error) {{ console.log('GET-FAILED ' + error.code); }});"
        );
        let output = paths.run().join("old-node-preload.log");
        let _ = std::fs::remove_file(&output);
        let code = oneshot::run(
            &OneShot {
                program: node_dir.join("node.exe"),
                command_line: arguments(&["-e", &script]),
                working_dir: folder.clone(),
                environment: environment.to_list(),
                log_file: output.clone(),
                timeout: Duration::from_secs(30),
            },
            None,
        )
        .unwrap();
        let text = std::fs::read_to_string(&output).unwrap();
        println!("Node {version}: {}", text.trim().replace('\n', " | "));
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("GET hello old"), "Node {version}: {text}");
        assert!(!text.contains("Warning"), "Node {version}: {text}");

        // npm 6: the first start installs, the second does not.
        let first = ProjectRunner::prepare(&paths, &settings, &project, clock()).unwrap();
        let installs: Vec<&str> = first
            .planned_installs()
            .iter()
            .map(|install| install.line.as_str())
            .collect();
        assert_eq!(installs, ["npm install"], "Node {version}");
        start(&first);
        first.stop();
        let node_modules = folder.join("node_modules");
        assert!(node_modules.join("local-dep").exists(), "Node {version}");
        assert!(
            !node_modules.join(".package-lock.json").exists(),
            "npm 6 writes no .package-lock.json"
        );
        assert!(node_modules.join(".pendevo-npm-install").is_file());
        let second = ProjectRunner::prepare(&paths, &settings, &project, clock()).unwrap();
        assert!(
            second.planned_installs().is_empty(),
            "Node {version} installs again: {:?}",
            second.planned_installs()
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
}
