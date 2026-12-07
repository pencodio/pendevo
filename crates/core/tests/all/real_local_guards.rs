//! Roadmap 34.6 (security review M1, M5): shares and local services.
//!
//! - A share route answers 404 for paths with a dot segment (`/.env`, `/.git/config`,
//!   `/sub/.env`, also URL-encoded) but serves `/.well-known/...` and normal files; the local
//!   route still serves `/.env`. The share's public `Host` is sent straight to the proxy, no
//!   Cloudflare.
//! - A PHP project's Nginx or Apache refuses a request straight to its port with a foreign
//!   `Host`, and still answers through the proxy (local and share routes); PHP never sees the
//!   proxy's key.
//! - Adminer, opened with the link PenDevo builds (through the proxy at `adminer.<suffix>` and
//!   on its own port), sets its cookie and signs in to a PenDevo MySQL as a user with its
//!   password and as root with an empty password; without the cookie, with a foreign `Host` or
//!   for a server that is not a PenDevo instance it refuses.
//!
//! Run with `cargo test -p pendevo-core --test all real_local_guards:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::sync::Mutex;
use std::time::Duration;

use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::databases::admin;
use pendevo_core::databases::config::InstanceConfig;
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::tools::{
    ADMINER_COOKIE, ADMINER_OPEN_FROM_PENDEVO, AdminerAccess, adminer_direct_url, adminer_link,
    adminer_names, adminer_proxy_url, adminer_query, write_adminer_access,
};
use pendevo_core::paths::Paths;
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::process::supervisor::Service;
use pendevo_core::project::Project;
use pendevo_core::runtime::mysql::{MysqlServer, run_sql};
use pendevo_core::runtime::project::ProjectRunner;
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::runtime::shared::adminer_spec;
use pendevo_core::services::proxy::{
    BACKEND_KEY_HEADER, ExtraRoute, ProxyFolders, ShareRoute, backend_key,
};
use pendevo_core::settings::WebServerKind;

use crate::common::{
    Setup, blank_project, clock, cookies_of, fresh_instance, http_raw, php_runtime, release, root,
    setup, start, wait_for_page, web_server,
};

/// The tests share one data folder and the proxy port, so they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const PROXY_PORT: Port = Port(18031);

/// The end of a quick share's public name; the test puts the project name in front.
const QUICK_HOST: &str = "calm-river-1234.trycloudflare.com";

/// A Blank PHP project with a `.env`, a `.git` folder, a `.env` in a sub folder, a file under
/// `.well-known`, a plain file and an `index.php` that prints the proxy key header PHP sees.
fn guarded_project(
    setup: &Setup,
    name: &str,
    kind: WebServerKind,
    backend: u16,
    fastcgi: u16,
) -> Project {
    let folder = root().join("www").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    for sub in [".git", "sub", ".well-known"] {
        std::fs::create_dir_all(folder.join(sub)).unwrap();
    }
    std::fs::write(folder.join(".env"), "SECRET=top\n").unwrap();
    std::fs::write(folder.join(".git").join("config"), "[core]\n").unwrap();
    std::fs::write(folder.join("sub").join(".env"), "SUB_SECRET=1\n").unwrap();
    std::fs::write(folder.join(".well-known").join("x"), "well-known-file\n").unwrap();
    std::fs::write(folder.join("hello.txt"), "hello-file\n").unwrap();
    std::fs::write(
        folder.join("index.php"),
        "<?php echo 'key=' . ($_SERVER['HTTP_X_PENDEVO_PROXY'] ?? 'none') . ' env=' . (getenv('HTTP_X_PENDEVO_PROXY') === false ? 'none' : getenv('HTTP_X_PENDEVO_PROXY')) . \"\\n\";\n",
    )
    .unwrap();
    let runtime = php_runtime(
        &setup.php.version,
        web_server(setup, kind),
        (backend, fastcgi),
        2,
    );
    blank_project(name, &folder, runtime)
}

/// Sends a GET and returns the status and the whole response.
///
/// * `port` - where to connect on 127.0.0.1.
/// * `host` - the Host header.
/// * `path` - the path and query.
/// * `extra` - more header lines, each ending in `\r\n`.
pub(crate) fn get(port: Port, host: &str, path: &str, extra: &str) -> (u16, String) {
    let response = http_raw(
        port,
        &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{extra}Connection: close\r\n\r\n"),
    );
    (status_of(&response), response)
}

/// Returns the status code of a response, or 0.
fn status_of(response: &str) -> u16 {
    response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0)
}

#[test]
#[ignore = "downloads PHP, Apache and Nginx once; run with --ignored"]
fn shares_hide_dot_files_and_backends_answer_only_known_hosts() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[]);
    let paths = setup.paths.clone();
    let nginx = guarded_project(&setup, "guard-nginx", WebServerKind::Nginx, 18241, 19310);
    let apache = guarded_project(&setup, "guard-apache", WebServerKind::Apache, 18242, 19320);
    let projects = vec![nginx.clone(), apache.clone()];

    let nginx_runner = ProjectRunner::prepare(&paths, &setup.settings, &nginx, clock()).unwrap();
    let apache_runner = ProjectRunner::prepare(&paths, &setup.settings, &apache, clock()).unwrap();
    start(&nginx_runner);
    start(&apache_runner);

    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let proxy = ProxyServer::new(&paths, &nginx_dir, PROXY_PORT, clock());
    let mut shares = Vec::new();
    for project in &projects {
        shares.push(ShareRoute {
            project: project.name.to_string(),
            hosts: vec![format!("{}-{QUICK_HOST}", project.name)],
        });
    }
    proxy.set_share_routes(shares);
    assert_eq!(
        proxy.start(&projects).unwrap().state.kind(),
        StateKind::Running
    );
    let key = backend_key(&ProxyFolders::of(&paths)).unwrap();

    for (project, backend) in [(&nginx, Port(18241)), (&apache, Port(18242))] {
        let name = project.name.as_str();
        let local = format!("{name}.localhost");
        let public = format!("{name}-{QUICK_HOST}");
        wait_for_page(PROXY_PORT, &local, "key=", Duration::from_secs(15));

        // M1: the share route hides dot files and folders, .well-known stays.
        for path in [
            "/.env",
            "/.git/config",
            "/.git/",
            "/sub/.env",
            "/%2eenv",
            "/sub/%2Eenv",
            "/.well-known/../.env",
        ] {
            let (status, response) = get(PROXY_PORT, &public, path, "");
            assert_eq!(status, 404, "{name} share {path}:\n{response}");
            assert!(
                !response.contains("SECRET"),
                "{name} share {path}:\n{response}"
            );
        }
        let (status, response) = get(PROXY_PORT, &public, "/.well-known/x", "");
        assert_eq!(status, 200, "{name} share .well-known:\n{response}");
        assert!(response.contains("well-known-file"), "{response}");
        let (status, response) = get(PROXY_PORT, &public, "/hello.txt", "");
        assert_eq!(status, 200, "{name} share hello.txt:\n{response}");
        assert!(response.contains("hello-file"), "{response}");
        // The Windows short name of .env, for information: the backend decides.
        let (status, _) = get(PROXY_PORT, &public, "/ENV~1", "");
        println!("{name} share /ENV~1: {status}");

        // Locally nothing changes: .env is served as before.
        let (status, response) = get(PROXY_PORT, &local, "/.env", "");
        assert_eq!(status, 200, "{name} local .env:\n{response}");
        assert!(response.contains("SECRET=top"), "{response}");

        // M5: through the proxy (local and share) PHP answers and never sees the key.
        for host in [local.as_str(), public.as_str()] {
            let (status, response) = get(PROXY_PORT, host, "/", "");
            assert_eq!(
                status, 200,
                "{name} through the proxy as {host}:\n{response}"
            );
            assert!(
                response.contains("key=none env=none"),
                "{name} {host}:\n{response}"
            );
            assert!(!response.contains(&key), "{name} {host} shows the key");
        }

        // Straight to the backend port: own names and 127.0.0.1/localhost only.
        let port_host = format!("127.0.0.1:{backend}");
        let localhost_host = format!("localhost:{backend}");
        for host in [port_host.as_str(), localhost_host.as_str(), local.as_str()] {
            let (status, response) = get(backend, host, "/", "");
            assert_eq!(status, 200, "{name} direct as {host}:\n{response}");
        }
        let evil_with_port = format!("evil.example:{backend}");
        for host in ["evil.example", evil_with_port.as_str(), public.as_str()] {
            let (status, response) = get(backend, host, "/", "");
            assert_eq!(status, 403, "{name} direct as {host}:\n{response}");
            let (status, response) = get(backend, host, "/.env", "");
            assert_eq!(status, 403, "{name} direct .env as {host}:\n{response}");
        }
        let wrong_key = format!("{BACKEND_KEY_HEADER}: wrong-key-123456789\r\n");
        let (status, response) = get(backend, "evil.example", "/", &wrong_key);
        assert_eq!(status, 403, "{name} with a wrong key:\n{response}");
    }

    nginx_runner.stop();
    apache_runner.stop();
    proxy.stop();
    for port in [18241, 18242, 19310, 19320, PROXY_PORT.0] {
        assert!(ports::is_free(Port(port)), "port {port} is still in use");
    }
}

/// Writes what Adminer lets in, as PenDevo does each time it opens Adminer, and returns the
/// one-time token.
///
/// * `paths` - the app folders.
/// * `adminer_port` - Adminer's port.
/// * `suffix` - the domain suffix.
/// * `instances` - the ports of PenDevo's SQL instances.
pub(crate) fn allow_adminer(
    paths: &Paths,
    adminer_port: Port,
    suffix: &str,
    instances: &[Port],
) -> String {
    let token = pendevo_core::databases::secret::generate_password().unwrap();
    let mut servers = Vec::new();
    for port in instances {
        servers.push(format!("127.0.0.1:{port}"));
    }
    write_adminer_access(
        paths,
        &AdminerAccess {
            port: adminer_port,
            names: adminer_names(suffix),
            servers,
            token: token.clone(),
        },
    )
    .unwrap();
    token
}

/// Opens a link PenDevo builds, as the browser does: the token sets the cookie and the answer
/// sends the browser on to the same address without the token.
///
/// * `connect` - where the browser connects on 127.0.0.1 (the proxy or Adminer's port).
/// * `link` - the whole link, such as `http://adminer.test:18031/?server=...&pendevo_token=...`.
///
/// Returns the `Host` of the link and the cookie line for later requests.
pub(crate) fn open_adminer_link(connect: Port, link: &str) -> (String, String) {
    let rest = link.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    let (status, response) = get(connect, host, path, "");
    assert_eq!(status, 302, "{link}:\n{response}");
    let location = crate::real_redirects::location(&response).unwrap();
    assert!(!location.contains("pendevo_token"), "{location}");
    let set_cookie = response
        .lines()
        .find(|line| line.starts_with(&format!("Set-Cookie: {ADMINER_COOKIE}=")))
        .unwrap_or_else(|| panic!("no cookie:\n{response}"));
    assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
    assert!(set_cookie.contains("SameSite=Strict"), "{set_cookie}");
    (host.to_owned(), cookies_of(&response))
}

/// Percent-encodes a form value.
fn form_value(value: &str) -> String {
    let mut text = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            text.push(byte as char);
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

/// Signs in to Adminer through its login form, as a browser with PenDevo's cookie does.
///
/// * `connect` - where the browser connects on 127.0.0.1.
/// * `host` - the Host header.
/// * `cookie` - the cookie line from [`open_adminer_link`].
/// * `driver` - `server` (MySQL) or `pgsql`.
/// * `server` - such as `127.0.0.1:3306`.
/// * `user` - who signs in.
/// * `password` - the password, empty for root.
///
/// Returns the page after the sign-in.
pub(crate) fn adminer_sign_in(
    connect: Port,
    host: &str,
    cookie: &str,
    driver: &str,
    server: &str,
    user: &str,
    password: &str,
) -> String {
    let (_, first) = get(connect, host, "/", &format!("Cookie: {cookie}\r\n"));
    assert!(
        first.contains("name=\"auth[username]\""),
        "no login form:\n{first}"
    );
    let cookies = format!("{}; {cookie}", cookies_of(&first));
    let token_start = first.find("name='token' value='").unwrap() + "name='token' value='".len();
    let token_length = first[token_start..].find('\'').unwrap();
    let token = form_value(&first[token_start..token_start + token_length]);
    let form = format!(
        "token={token}&auth%5Bdriver%5D={driver}&auth%5Bserver%5D={}\
         &auth%5Busername%5D={}&auth%5Bpassword%5D={}&auth%5Bdb%5D=",
        form_value(server),
        form_value(user),
        form_value(password)
    );
    let answer = http_raw(
        connect,
        &format!(
            "POST / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nCookie: {cookies}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        ),
    );
    assert!(answer.starts_with("HTTP/1.1 303"), "{answer}");
    let location = crate::real_redirects::location(&answer)
        .unwrap_or_default()
        .replace("&amp;", "&");
    let location = if location.starts_with('/') {
        location
    } else {
        format!("/{location}")
    };
    // The session id changes at login, and PHP reads the first cookie of a name.
    let cookies = format!("{}; {cookies}", cookies_of(&answer));
    let (_, page) = get(connect, host, &location, &format!("Cookie: {cookies}\r\n"));
    page
}

/// Returns Adminer's error line on a page, or an empty string.
pub(crate) fn adminer_error(page: &str) -> String {
    page.lines()
        .find(|line| line.contains("class='error'"))
        .unwrap_or("")
        .to_owned()
}

#[test]
#[ignore = "downloads PHP, Nginx, MySQL 8.4 and Adminer once; run with --ignored"]
fn adminer_lets_in_only_pendevos_link_and_instances() {
    let _guard = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let setup = setup(&[(ComponentKind::Adminer, ""), (ComponentKind::Mysql, "8.4.")]);
    let paths = setup.paths.clone();
    let catalog = Catalog::built_in().unwrap();
    let mysql = release(&catalog, ComponentKind::Mysql, "8.4.");
    let adminer = release(&catalog, ComponentKind::Adminer, "");

    let mut instance = fresh_instance(
        &paths,
        "mysql-adminer-guard",
        Engine::Mysql,
        &mysql.version,
        13351,
        InstanceConfig::default(),
    );
    let mut server = MysqlServer::new(&paths, clock());
    assert_eq!(
        server.start(&mut instance).unwrap().state.kind(),
        StateKind::Running
    );
    let create = admin::create_database(
        "guard_shop",
        admin::DEFAULT_CHARSET,
        admin::DEFAULT_COLLATION,
    )
    .unwrap();
    let access = admin::Access::Databases(vec!["guard_shop".to_owned()]);
    let mut statements = vec![create];
    statements.extend(admin::create_user("guard_user", "Pass-123", &access).unwrap());
    run_sql(&paths, &instance, &statements.join("\n")).unwrap();

    let adminer_port = Port(18093);
    let spec = adminer_spec(&paths, &setup.php.version, &adminer.version, adminer_port).unwrap();
    let service = Service::new(spec, clock());
    assert_eq!(service.start().unwrap().state.kind(), StateKind::Running);
    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let proxy = ProxyServer::new(&paths, &nginx_dir, PROXY_PORT, clock());
    proxy.set_extra_routes(vec![ExtraRoute {
        name: "adminer".to_owned(),
        domain: "adminer.test".to_owned(),
        backend_port: adminer_port,
    }]);
    assert_eq!(proxy.start(&[]).unwrap().state.kind(), StateKind::Running);

    let mysql_server = format!("127.0.0.1:{}", instance.port);
    let query = adminer_query(
        Engine::Mysql,
        instance.port,
        "guard_user",
        Some("guard_shop"),
    );
    let direct_host = format!("127.0.0.1:{adminer_port}");

    // Nothing is let in before PenDevo writes the access file... and then only with the cookie.
    let token = allow_adminer(&paths, adminer_port, "test", &[instance.port]);
    let (status, page) = get(adminer_port, &direct_host, "/", "");
    assert_eq!(status, 403, "{page}");
    assert!(page.contains(ADMINER_OPEN_FROM_PENDEVO), "{page}");
    let (status, page) = get(PROXY_PORT, "adminer.test", &format!("/{query}"), "");
    assert_eq!(status, 403, "{page}");
    assert!(page.contains(ADMINER_OPEN_FROM_PENDEVO), "{page}");

    // Through the proxy at adminer.test, as PenDevo opens it.
    let link = adminer_link(&adminer_proxy_url(PROXY_PORT, "test", &query), &token);
    let (proxy_host, proxy_cookie) = open_adminer_link(PROXY_PORT, &link);
    assert_eq!(proxy_host, format!("adminer.test:{PROXY_PORT}"));
    // The token works once.
    let rest = link.strip_prefix("http://").unwrap();
    let path = &rest[rest.find('/').unwrap()..];
    let (status, again) = get(PROXY_PORT, &proxy_host, path, "");
    assert_eq!(status, 302, "{again}");
    assert!(!again.contains("Set-Cookie: pendevo_adminer"), "{again}");

    let page = adminer_sign_in(
        PROXY_PORT,
        &proxy_host,
        &proxy_cookie,
        "server",
        &mysql_server,
        "guard_user",
        "Pass-123",
    );
    assert!(adminer_error(&page).is_empty(), "{}", adminer_error(&page));
    assert!(page.contains("guard_shop"), "guard_user's page:\n{page}");
    let page = adminer_sign_in(
        PROXY_PORT,
        &proxy_host,
        &proxy_cookie,
        "server",
        &mysql_server,
        "root",
        "",
    );
    assert!(adminer_error(&page).is_empty(), "{}", adminer_error(&page));
    assert!(page.contains("guard_shop"), "root's page:\n{page}");
    assert!(page.contains("mysql"), "root sees every database:\n{page}");
    // A wrong password still fails: the database checks every login.
    let page = adminer_sign_in(
        PROXY_PORT,
        &proxy_host,
        &proxy_cookie,
        "server",
        &mysql_server,
        "guard_user",
        "wrong",
    );
    assert!(!adminer_error(&page).is_empty(), "{page}");

    // A server that is not a PenDevo instance is refused before Adminer connects.
    for foreign in ["127.0.0.1:13399", "192.0.2.1:3306", "localhost:13351"] {
        let page = adminer_sign_in(
            PROXY_PORT,
            &proxy_host,
            &proxy_cookie,
            "server",
            foreign,
            "root",
            "",
        );
        assert!(
            page.contains("opens only PenDevo's own database instances")
                || page.contains("opens only PenDevo&#039;s own database instances"),
            "{foreign}:\n{page}"
        );
        assert!(page.starts_with("HTTP/1.1 403"), "{foreign}:\n{page}");
    }

    // On its own port, used while the proxy is off.
    let token = allow_adminer(&paths, adminer_port, "test", &[instance.port]);
    let link = adminer_link(&adminer_direct_url(adminer_port, &query), &token);
    let (direct, direct_cookie) = open_adminer_link(adminer_port, &link);
    assert_eq!(direct, direct_host);
    let page = adminer_sign_in(
        adminer_port,
        &direct,
        &direct_cookie,
        "server",
        &mysql_server,
        "guard_user",
        "Pass-123",
    );
    assert!(adminer_error(&page).is_empty(), "{}", adminer_error(&page));
    assert!(page.contains("guard_shop"), "{page}");
    let localhost_host = format!("localhost:{adminer_port}");
    // localhost:<port> is Adminer's own address too: with the cookie it shows Adminer's login.
    let (_, page) = get(
        adminer_port,
        &localhost_host,
        "/",
        &format!("Cookie: {direct_cookie}\r\n"),
    );
    assert!(page.contains("auth[username]"), "{page}");

    // The same sign-in without the cookie, and with a foreign Host, is refused.
    let (status, page) = get(adminer_port, &direct, &format!("/{query}"), "");
    assert_eq!(status, 403, "{page}");
    assert!(page.contains(ADMINER_OPEN_FROM_PENDEVO), "{page}");
    assert!(!page.contains("auth[username]"), "{page}");
    let foreign = format!("evil.example:{adminer_port}");
    for host in [
        foreign.as_str(),
        "evil.example",
        "127.0.0.1",
        "127.0.0.1:9999",
    ] {
        let (status, page) = get(
            adminer_port,
            host,
            &format!("/{query}"),
            &format!("Cookie: {direct_cookie}\r\n"),
        );
        assert_eq!(status, 403, "{host}:\n{page}");
        assert!(
            page.contains("This address does not open Adminer"),
            "{host}:\n{page}"
        );
    }
    let (status, page) = get(
        PROXY_PORT,
        "adminer.test",
        &format!("/{query}"),
        "Cookie: pendevo_adminer=guess\r\n",
    );
    assert_eq!(status, 403, "{page}");
    assert!(page.contains(ADMINER_OPEN_FROM_PENDEVO), "{page}");

    // A new start makes a new secret: the old cookie stops working.
    service.stop().unwrap();
    let spec = adminer_spec(&paths, &setup.php.version, &adminer.version, adminer_port).unwrap();
    let service = Service::new(spec, clock());
    assert_eq!(service.start().unwrap().state.kind(), StateKind::Running);
    allow_adminer(&paths, adminer_port, "test", &[instance.port]);
    let (status, page) = get(
        adminer_port,
        &direct,
        "/",
        &format!("Cookie: {direct_cookie}\r\n"),
    );
    assert_eq!(status, 403, "{page}");
    assert!(page.contains(ADMINER_OPEN_FROM_PENDEVO), "{page}");

    proxy.stop();
    service.stop().unwrap();
    server.stop().unwrap();
    for port in [adminer_port, PROXY_PORT, instance.port] {
        assert!(ports::is_free(port), "port {port} is still in use");
    }
}
