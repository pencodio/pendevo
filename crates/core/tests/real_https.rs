//! Roadmap 12.6: local HTTPS with real servers. The Web proxy serves PHP projects on Apache and
//! Nginx over HTTPS with certificates from a PenDevo CA; Node and PHP curl reach them over
//! HTTPS and trust the CA the way PenDevo sets it up (`NODE_EXTRA_CA_CERTS`, the PHP CA file).
//! The CA is not added to Windows here (that is `real_cert_store.rs`), so no dialog shows.
//!
//! Run with `cargo test -p pendevo-core --test real_https -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use common::{Setup, clock, http_get, release, root, run_program, setup, start, wait_for_page};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::certs::{
    self, Authority, DEFAULT_CERT, authority_cert_path, ensure_project_cert, remove_authority,
};
use pendevo_core::paths::Paths;
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::project::{
    Behaviour, Commands, NodeOptions, PhpOverrides, PhpRuntime, Project, ProjectId, Runtime,
    Template, WebServer,
};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::settings::WebServerKind;

/// The tests share one data folder, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const HTTP_PORT: Port = Port(18000);
const HTTPS_PORT: Port = Port(18443);

/// Removes the test CA and every certificate when the test ends, passed or not, so the other
/// real tests that share the data folder run without HTTPS.
struct CaCleanup(Paths);

impl Drop for CaCleanup {
    fn drop(&mut self) {
        let _ = remove_authority(&self.0);
        let _ = std::fs::remove_dir_all(self.0.proxy_certs());
        let _ = std::fs::remove_file(certs::trust_bundle_path(&self.0));
    }
}

fn php_project(
    setup: &Setup,
    name: &str,
    kind: WebServerKind,
    backend: u16,
    fastcgi: u16,
) -> Project {
    let folder = root().join("www").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("index.php"),
        "<?php echo 'scheme=' . ((($_SERVER['HTTPS'] ?? '') === 'on') ? 'https' : 'http') . ' host=' . $_SERVER['HTTP_HOST'] . ' project=' . getenv('PENDEVO_TEST');\n",
    )
    .unwrap();
    // PHP curl calls the other project over HTTPS through the proxy.
    std::fs::write(
        folder.join("call.php"),
        "<?php $c = curl_init($_GET['url']); curl_setopt($c, CURLOPT_RETURNTRANSFER, true); $body = curl_exec($c); echo $body === false ? 'curl error: ' . curl_error($c) : 'curl ok: ' . $body;\n",
    )
    .unwrap();
    let version = match kind {
        WebServerKind::Apache => setup.apache.version.clone(),
        WebServerKind::Nginx => setup.nginx.version.clone(),
    };
    let mut environment = BTreeMap::new();
    environment.insert("PENDEVO_TEST".to_owned(), name.to_owned());
    Project {
        schema: 1,
        name: ProjectId::new(name).unwrap(),
        folder,
        web_root: String::new(),
        domain: format!("{name}.localhost"),
        aliases: Vec::new(),
        template: Template::Blank,
        runtime: Runtime::Php(PhpRuntime {
            php: setup.php.version.clone(),
            web_server: WebServer { kind, version },
            backend_port: Port(backend),
            fastcgi_port: Port(fastcgi),
            workers: 2,
            node: None,
        }),
        php: PhpOverrides::default(),
        node: NodeOptions::default(),
        environment,
        commands: Commands::default(),
        proxy_read_timeout_secs: 300,
        behaviour: Behaviour::default(),
        xdebug: false,
        needs_reinstall: false,
    }
}

/// The Node script that fetches a page over HTTPS from 127.0.0.1 with a given name (SNI and
/// Host), and prints whether the certificate was trusted, the status and the body.
const NODE_CLIENT: &str = r#"
const https = require('https');
const [name, port, path] = process.argv.slice(2);
const request = https.get({ host: '127.0.0.1', port: Number(port), path, servername: name, headers: { Host: name + ':' + port } }, (response) => {
  const authorized = response.socket.authorized;
  let body = '';
  response.on('data', (chunk) => { body += chunk; });
  response.on('end', () => { console.log('authorized=' + authorized + ' status=' + response.statusCode + ' body=' + body); });
});
request.on('error', (error) => { console.log('error=' + error.code + ' ' + error.message); });
"#;

fn node_fetch(node: &Path, script: &Path, name: &str, path: &str, trust: Option<&Path>) -> String {
    let ca;
    let mut extra: Vec<(&str, &str)> = Vec::new();
    if let Some(file) = trust {
        ca = file.display().to_string();
        extra.push(("NODE_EXTRA_CA_CERTS", ca.as_str()));
    }
    let port = HTTPS_PORT.0.to_string();
    let (_, output) = run_program(
        node,
        &[script.to_str().unwrap(), name, &port, path],
        script.parent().unwrap(),
        &extra,
        Duration::from_secs(60),
    );
    output.trim().to_owned()
}

#[test]
#[ignore = "downloads PHP, Apache, Nginx, Node.js and the CA bundle once; run with --ignored"]
fn projects_answer_over_https_and_trust_the_ca() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Node, "24.")]);
    let paths = setup.paths.clone();
    let _cleanup = CaCleanup(paths.clone());
    let now = time::OffsetDateTime::now_utc();
    let authority = Authority::create(now).unwrap();
    authority.save(&paths).unwrap();

    let apache = php_project(&setup, "tls-apache", WebServerKind::Apache, 18180, 19180);
    let nginx = php_project(&setup, "tls-nginx", WebServerKind::Nginx, 18181, 19190);
    let projects = vec![apache.clone(), nginx.clone()];
    for project in &projects {
        let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&project.domain));
        assert!(
            ensure_project_cert(&paths, &authority, project.name.as_str(), &names, now).unwrap()
        );
    }
    ensure_project_cert(
        &paths,
        &authority,
        DEFAULT_CERT,
        &["localhost".to_owned()],
        now,
    )
    .unwrap();

    let apache_runner = ProjectRunner::prepare(&paths, &setup.settings, &apache, clock()).unwrap();
    let nginx_runner = ProjectRunner::prepare(&paths, &setup.settings, &nginx, clock()).unwrap();
    start(&apache_runner);
    start(&nginx_runner);
    // The project's php.ini uses the CA file with the PenDevo CA in it.
    let ini = std::fs::read_to_string(
        paths
            .etc()
            .join("projects")
            .join("tls-apache")
            .join("php.ini"),
    )
    .unwrap_or_default();
    let bundle = certs::trust_bundle_path(&paths);
    assert!(
        ini.contains(&bundle.display().to_string()),
        "php.ini does not use {}:\n{ini}",
        bundle.display()
    );

    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let proxy = ProxyServer::new(&paths, &nginx_dir, HTTP_PORT, clock());
    proxy.set_https(Some(HTTPS_PORT));
    assert_eq!(
        proxy.start(&projects).unwrap().state.kind(),
        StateKind::Running
    );

    // HTTP still works, and PHP sees plain HTTP there.
    let page = wait_for_page(
        HTTP_PORT,
        "tls-apache.localhost",
        "scheme=",
        Duration::from_secs(15),
    );
    assert!(
        page.text
            .contains("scheme=http host=tls-apache.localhost project=tls-apache"),
        "{}",
        page.text
    );

    // Node with NODE_EXTRA_CA_CERTS trusts the certificates; PHP sees HTTPS on both servers.
    let catalog = Catalog::built_in().unwrap();
    let node_version = release(&catalog, ComponentKind::Node, "24.").version;
    let node = component_dir(&paths.bin(), ComponentKind::Node, &node_version).join("node.exe");
    let work = root().join("https-client");
    std::fs::create_dir_all(&work).unwrap();
    let script = work.join("fetch.js");
    std::fs::write(&script, NODE_CLIENT).unwrap();
    let ca = authority_cert_path(&paths);
    for name in ["tls-apache", "tls-nginx"] {
        let host = format!("{name}.localhost");
        let output = node_fetch(&node, &script, &host, "/", Some(&ca));
        println!("{host}: {output}");
        let expected = format!(
            "authorized=true status=200 body=scheme=https host={host}:{} project={name}",
            HTTPS_PORT
        );
        assert!(output.contains(&expected), "{host}: {output}");
    }
    // Without the CA, Node refuses the certificate: the trust comes from PenDevo's variable.
    let refused = node_fetch(&node, &script, "tls-apache.localhost", "/", None);
    assert!(refused.contains("error="), "{refused}");
    // An unknown name gets the default server with its own certificate for localhost.
    let index = node_fetch(&node, &script, "localhost", "/", Some(&ca));
    assert!(
        index.contains("authorized=true status=200") && index.contains("PenDevo projects"),
        "{index}"
    );

    // PHP curl (with the project's php.ini) calls the other project over HTTPS.
    let target = format!("https://tls-nginx.localhost:{}/", HTTPS_PORT);
    let page = http_get(
        HTTP_PORT,
        "tls-apache.localhost",
        &format!("/call.php?url={target}"),
    )
    .unwrap();
    println!("PHP curl: {}", page.text.lines().last().unwrap_or(""));
    assert!(
        page.text.contains(&format!(
            "curl ok: scheme=https host=tls-nginx.localhost:{} project=tls-nginx",
            HTTPS_PORT
        )),
        "{}",
        page.text
    );

    nginx_runner.stop();
    apache_runner.stop();
    proxy.stop();
    for port in [18180, 18181, 19180, 19190, HTTP_PORT.0, HTTPS_PORT.0] {
        assert!(ports::is_free(Port(port)), "port {port} is still in use");
    }
}
