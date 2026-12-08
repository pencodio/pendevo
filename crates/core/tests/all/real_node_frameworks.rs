//! Roadmap 36.16: Node frameworks through the Web proxy and a share. Small real projects for
//! Next.js, Nuxt, Vite, Express, NestJS, Fastify, Payload 3 (SQLite), SvelteKit and Astro run
//! on PenDevo's runner, one at a time, behind the real proxy. Each case is asked as four
//! visitors: the local name over HTTP and over HTTPS, and each kind of share's public `Host`
//! (a quick `trycloudflare.com` name and an own domain) sent straight to the proxy, no
//! Cloudflare.
//!
//! Pass: every `Location` is relative or keeps the address the visitor used (name, port,
//! scheme), never the internal port or the `.localhost` twin; POSTs are not refused for their
//! `Origin`; login cookies are set in a way the visitor's browser keeps. Cases that fail today
//! are listed in [`EXPECTED_FAILURES`] with their cause; the test fails when one of them starts
//! to pass, so the list stays true.
//!
//! Package versions are pinned; npm keeps its usual cache (`%LOCALAPPDATA%\npm-cache`) and the
//! project folders keep `node_modules`, so a rerun installs nothing. Set `PENDEVO_NF_ONLY` to
//! project names (such as `nf-next,nf-kit`) to run only those frameworks.
//!
//! Run with `cargo test -p pendevo-core --test all real_node_frameworks:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::common::{clock, node_project, release, root, setup};
use crate::real_https::CaCleanup;
use crate::real_redirects::{QUICK_HOST, location};
use pendevo_core::catalog::install::component_dir;
use pendevo_core::catalog::{Catalog, ComponentKind};
use pendevo_core::certs::{Authority, DEFAULT_CERT, ensure_project_cert};
use pendevo_core::ports::{self, Port};
use pendevo_core::process::state::StateKind;
use pendevo_core::project::{Commands, InstallStep, ProcessCommand, Project, Template};
use pendevo_core::runtime::project::{ProjectRunner, StartStep};
use pendevo_core::runtime::proxy::ProxyServer;
use pendevo_core::services::proxy::ShareRoute;

const HTTP_PORT: Port = Port(18021);
const HTTPS_PORT: Port = Port(18464);

/// The cases that fail today: framework, case and visitor, each with its cause and the
/// follow-up step that plans the fix. Empty now: 36.17 fixed the Next.js Server Actions
/// through a share that 36.16 found (the share route sent the public name as
/// `X-Forwarded-Host` but the `.localhost` twin as `Origin`, and Next.js refused the action).
const EXPECTED_FAILURES: &[(&str, &str, &str)] = &[];

/// Who asks: the local name over HTTP or HTTPS, or a share's public name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Visitor {
    Http,
    Https,
    Quick,
    Own,
}

impl Visitor {
    const ALL: [Visitor; 4] = [Visitor::Http, Visitor::Https, Visitor::Quick, Visitor::Own];

    fn label(self) -> &'static str {
        match self {
            Visitor::Http => "http",
            Visitor::Https => "https",
            Visitor::Quick => "quick",
            Visitor::Own => "own",
        }
    }

    /// The name (and port) in the visitor's address bar.
    ///
    /// * `name` - the project name.
    fn host(self, name: &str) -> String {
        match self {
            Visitor::Http => format!("{name}.test:{HTTP_PORT}"),
            Visitor::Https => format!("{name}.test:{HTTPS_PORT}"),
            Visitor::Quick => format!("{name}-{QUICK_HOST}"),
            Visitor::Own => format!("{name}.example.com"),
        }
    }

    /// The visitor's origin, as its browser sends it in `Origin`.
    ///
    /// * `name` - the project name.
    fn origin(self, name: &str) -> String {
        match self {
            Visitor::Http => format!("http://{}", self.host(name)),
            _ => format!("https://{}", self.host(name)),
        }
    }
}

/// The body of a request.
enum Body<'a> {
    Empty,
    Form(&'a str),
    Json(&'a str),
    /// Plain text, as a browser sends the arguments of a Server Action called from code.
    Text(&'a str),
    Multipart(&'a [(&'a str, &'a str)]),
}

/// An answer: the status, the header block and the body.
struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    /// Every value of a header.
    ///
    /// * `name` - the header name, any case.
    fn headers(&self, name: &str) -> Vec<String> {
        let mut values = Vec::new();
        for line in self.head.lines().skip(1) {
            if let Some((key, value)) = line.split_once(':')
                && key.trim().eq_ignore_ascii_case(name)
            {
                values.push(value.trim().to_owned());
            }
        }
        values
    }

    /// The status and `Location`, for messages.
    fn summary(&self) -> String {
        format!("{} Location: {:?}", self.status, location(&self.head))
    }
}

/// Sends a request to the proxy as a visitor, with Windows' curl.exe (redirects are not
/// followed; the HTTPS certificate is not checked here, `real_https.rs` does that).
///
/// * `visitor` - who asks.
/// * `name` - the project name.
/// * `method` - GET or POST.
/// * `path` - the path.
/// * `headers` - extra headers.
/// * `body` - the body.
fn send(
    visitor: Visitor,
    name: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &Body,
) -> Reply {
    let host = visitor.host(name);
    let mut args: Vec<String> = vec![
        "-s".into(),
        "-k".into(),
        "-i".into(),
        "--max-time".into(),
        "240".into(),
        "-H".into(),
        "Expect:".into(),
        "-X".into(),
        method.into(),
    ];
    match visitor {
        Visitor::Http | Visitor::Https => {
            let port = if visitor == Visitor::Http {
                HTTP_PORT
            } else {
                HTTPS_PORT
            };
            let scheme = if visitor == Visitor::Http {
                "http"
            } else {
                "https"
            };
            args.push("--resolve".into());
            args.push(format!("{name}.test:{port}:127.0.0.1"));
            args.push(format!("{scheme}://{host}{path}"));
        }
        Visitor::Quick | Visitor::Own => {
            // cloudflared brings share visitors to the HTTP port with the public name as Host.
            args.push("-H".into());
            args.push(format!("Host: {host}"));
            args.push(format!("http://127.0.0.1:{HTTP_PORT}{path}"));
        }
    }
    for (key, value) in headers {
        args.push("-H".into());
        args.push(format!("{key}: {value}"));
    }
    match body {
        Body::Empty => {}
        Body::Form(text) => {
            args.push("-H".into());
            args.push("Content-Type: application/x-www-form-urlencoded".into());
            args.push("--data-binary".into());
            args.push((*text).to_owned());
        }
        Body::Json(text) => {
            args.push("-H".into());
            args.push("Content-Type: application/json".into());
            args.push("--data-binary".into());
            args.push((*text).to_owned());
        }
        Body::Text(text) => {
            args.push("-H".into());
            args.push("Content-Type: text/plain;charset=UTF-8".into());
            args.push("--data-binary".into());
            args.push((*text).to_owned());
        }
        Body::Multipart(fields) => {
            for (key, value) in *fields {
                args.push("--form-string".into());
                args.push(format!("{key}={value}"));
            }
        }
    }
    let output = std::process::Command::new("curl.exe")
        .args(&args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let (head, body) = match text.split_once("\r\n\r\n") {
        Some((head, body)) => (head.to_owned(), body.to_owned()),
        None => (text.clone(), String::new()),
    };
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    Reply { status, head, body }
}

/// Sends a GET as a visitor.
fn get(visitor: Visitor, name: &str, path: &str, headers: &[(&str, &str)]) -> Reply {
    send(visitor, name, "GET", path, headers, &Body::Empty)
}

/// Checks a redirect: a 3xx whose `Location` is `expected`, as a path (also one relative to
/// the request, such as `../about`) or on the visitor's own address.
///
/// * `reply` - the answer.
/// * `visitor` - who asked.
/// * `name` - the project name.
/// * `request` - the path that was asked for.
/// * `expected` - the path the redirect should lead to.
///
/// Returns the status and `Location`, with the reason when it does not pass.
fn check_redirect(
    reply: &Reply,
    visitor: Visitor,
    name: &str,
    request: &str,
    expected: &str,
) -> Outcome {
    let summary = reply.summary();
    if !(300..400).contains(&reply.status) {
        return Err(format!("{summary}: not a redirect"));
    }
    let Some(found) = location(&reply.head) else {
        return Err(format!("{summary}: no Location"));
    };
    check_target(&found, visitor, name, request, expected)
        .map(|()| summary.clone())
        .map_err(|reason| format!("{summary}: {reason}"))
}

/// Checks where a redirect leads: a path, a reference relative to the request, or an address
/// on the visitor's own name, port and scheme; and that it is `expected`.
///
/// * `found` - the redirect target.
/// * `visitor` - who asked.
/// * `name` - the project name.
/// * `request` - the path that was asked for.
/// * `expected` - the path the redirect should lead to.
fn check_target(
    found: &str,
    visitor: Visitor,
    name: &str,
    request: &str,
    expected: &str,
) -> Result<(), String> {
    let origin = visitor.origin(name);
    let path = if found.starts_with('/') && !found.starts_with("//") {
        found.to_owned()
    } else if let Some(rest) = found.strip_prefix(&origin)
        && (rest.is_empty() || rest.starts_with('/'))
    {
        rest.to_owned()
    } else if !found.contains("://") && !found.starts_with("//") {
        resolve(request, found)
    } else {
        return Err(format!(
            "neither a path nor on the visitor's address {origin}"
        ));
    };
    if path != expected {
        return Err(format!("leads to {path}, expected {expected}"));
    }
    Ok(())
}

/// Resolves a relative reference such as `../about` against the path it was answered for,
/// as a browser does.
///
/// * `base` - the path asked for, such as `/about/`.
/// * `reference` - the relative reference.
fn resolve(base: &str, reference: &str) -> String {
    let mut segments: Vec<&str> = base.split('/').collect();
    segments.pop();
    for part in reference.split('/') {
        match part {
            "." => {}
            ".." => {
                if segments.len() > 1 {
                    segments.pop();
                }
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

/// Checks a redirect made by a Next.js server component (Payload's admin): a 3xx, or once the
/// page has started to stream, a 200 whose payload carries `NEXT_REDIRECT;<kind>;<target>;`,
/// which the browser follows on the page.
///
/// * `reply` - the answer.
/// * `visitor` - who asked.
/// * `name` - the project name.
/// * `request` - the path that was asked for.
/// * `expected` - the path the redirect should lead to.
fn check_next_redirect(
    reply: &Reply,
    visitor: Visitor,
    name: &str,
    request: &str,
    expected: &str,
) -> Outcome {
    if (300..400).contains(&reply.status) {
        return check_redirect(reply, visitor, name, request, expected);
    }
    let Some(target) = next_redirect(&reply.body) else {
        return Err(format!("{}: no redirect in the page", reply.status));
    };
    let summary = format!("{} NEXT_REDIRECT to {target}", reply.status);
    check_target(&target, visitor, name, request, expected)
        .map(|()| summary.clone())
        .map_err(|reason| format!("{summary}: {reason}"))
}

/// The target of a `NEXT_REDIRECT;<kind>;<target>;<status>;` digest in a streamed page.
fn next_redirect(body: &str) -> Option<String> {
    let start = body.find("NEXT_REDIRECT;")? + "NEXT_REDIRECT;".len();
    let mut parts = body[start..].split(';');
    let _kind = parts.next()?;
    Some(parts.next()?.to_owned())
}

/// Checks that an answer sets a cookie the visitor's browser keeps: present, not `Secure` on
/// plain HTTP, and with no `Domain` other than the visitor's name.
///
/// * `reply` - the answer.
/// * `visitor` - who asked.
/// * `name` - the project name.
/// * `cookie` - the cookie name.
fn check_cookie(reply: &Reply, visitor: Visitor, name: &str, cookie: &str) -> Outcome {
    let prefix = format!("{cookie}=");
    let Some(found) = reply
        .headers("set-cookie")
        .into_iter()
        .find(|value| value.starts_with(&prefix))
    else {
        return Err(format!(
            "{} with no {cookie} cookie (Set-Cookie: {:?})",
            reply.status,
            reply.headers("set-cookie")
        ));
    };
    let attributes = found.to_ascii_lowercase();
    if visitor == Visitor::Http && attributes.contains("; secure") {
        return Err(format!(
            "Set-Cookie: {found}: Secure on plain HTTP, the browser drops it"
        ));
    }
    let host = visitor.host(name);
    let bare = host.split(':').next().unwrap_or("");
    for part in attributes.split(';') {
        if let Some(domain) = part.trim().strip_prefix("domain=") {
            let domain = domain.trim_start_matches('.');
            if bare != domain && !bare.ends_with(&format!(".{domain}")) {
                return Err(format!(
                    "Set-Cookie: {found}: Domain is not the visitor's name {bare}"
                ));
            }
        }
    }
    Ok(format!("{} Set-Cookie: {found}", reply.status))
}

/// What a case found: the detail when it passes, the reason when it does not.
type Outcome = Result<String, String>;

/// One case as one visitor.
struct CaseResult {
    framework: &'static str,
    case: &'static str,
    visitor: Visitor,
    outcome: Outcome,
}

/// Collects the results of one framework.
struct Results<'a> {
    framework: &'static str,
    list: &'a mut Vec<CaseResult>,
}

impl Results<'_> {
    fn add(&mut self, case: &'static str, visitor: Visitor, outcome: Outcome) {
        match &outcome {
            Ok(detail) => println!("  PASS {case} [{}] {detail}", visitor.label()),
            Err(detail) => println!("  FAIL {case} [{}] {detail}", visitor.label()),
        }
        self.list.push(CaseResult {
            framework: self.framework,
            case,
            visitor,
            outcome,
        });
    }

    /// Asks a GET as each visitor and checks the redirect.
    fn redirects(&mut self, case: &'static str, name: &str, path: &str, expected: &str) {
        for visitor in Visitor::ALL {
            let reply = get(visitor, name, path, &[]);
            self.add(
                case,
                visitor,
                check_redirect(&reply, visitor, name, path, expected),
            );
        }
    }
}

/// A framework's test project.
struct App {
    /// The project name; its domain is `<name>.test`.
    name: &'static str,
    /// The framework, for the report.
    framework: &'static str,
    template: Template,
    /// The dev command, as PenDevo's template or detection gives it.
    command: &'static str,
    app_port: u16,
    /// A path that answers once the dev server has compiled, and a text it contains.
    ready: (&'static str, &'static str),
    /// The project's files, relative to its folder.
    files: Vec<(&'static str, &'static str)>,
    /// Files deleted before each start, so each run starts fresh.
    fresh: Vec<&'static str>,
    /// The cases.
    checks: fn(&str, &mut Results),
}

/// Writes a file unless it already has this content, so `package.json` keeps its time and
/// npm install does not run again.
fn write_if_changed(path: &Path, content: &str) {
    if std::fs::read_to_string(path).ok().as_deref() == Some(content) {
        return;
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// Builds the PenDevo project of an app and writes its files.
///
/// * `app` - the app.
/// * `node` - the Node.js version.
fn app_project(app: &App, node: &str) -> Project {
    let folder = root().join("www").join(app.name);
    for (file, content) in &app.files {
        write_if_changed(&folder.join(file), content);
    }
    for file in &app.fresh {
        let _ = std::fs::remove_file(folder.join(file));
    }
    let mut project = node_project(app.name, &folder, node, app.app_port);
    project.domain = format!("{}.test", app.name);
    project.template = app.template;
    project.commands = Commands {
        install: vec![InstallStep::Node],
        processes: vec![ProcessCommand {
            name: "dev".to_owned(),
            command: app.command.to_owned(),
            auto_restart: false,
        }],
    };
    project.node.start_timeout_secs = 300;
    for (key, value) in [
        ("NEXT_TELEMETRY_DISABLED", "1"),
        ("NUXT_TELEMETRY_DISABLED", "1"),
        ("ASTRO_TELEMETRY_DISABLED", "1"),
    ] {
        project.environment.insert(key.to_owned(), value.to_owned());
    }
    project
}

/// Stops a runner when the framework's checks end, also when they panic.
struct StopOnDrop(ProjectRunner);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Asks the ready path over the proxy until the dev server answers it.
///
/// * `app` - the app.
fn wait_until_ready(app: &App) -> Result<(), String> {
    let started = Instant::now();
    let (path, marker) = app.ready;
    loop {
        let reply = get(Visitor::Http, app.name, path, &[]);
        if reply.status > 0 && reply.status < 500 && reply.body.contains(marker) {
            println!(
                "[{:>5.1}s] {path} answers {}",
                started.elapsed().as_secs_f32(),
                reply.status
            );
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(300) {
            return Err(format!(
                "{path} did not answer: {}\n{}",
                reply.head,
                reply.body.chars().take(600).collect::<String>()
            ));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[test]
#[ignore = "installs nine Node framework projects with npm; run with --ignored"]
fn node_frameworks_keep_the_visitors_address() {
    let started = Instant::now();
    let setup = setup(&[(ComponentKind::Node, "24.")]);
    let catalog = Catalog::built_in().unwrap();
    let node = release(&catalog, ComponentKind::Node, "24.").version;
    let paths = setup.paths.clone();
    let _cleanup = CaCleanup(paths.clone());
    let now = time::OffsetDateTime::now_utc();
    let authority = Authority::create(now, "test").unwrap();
    authority.save(&paths).unwrap();

    let only = std::env::var("PENDEVO_NF_ONLY").ok();
    let apps: Vec<App> = all_apps()
        .into_iter()
        .filter(|app| {
            only.as_deref()
                .is_none_or(|only| only.split(',').any(|name| name.trim() == app.name))
        })
        .collect();
    let projects: Vec<Project> = apps.iter().map(|app| app_project(app, &node)).collect();
    for project in &projects {
        let names = pendevo_core::domains::names_with_twins(std::slice::from_ref(&project.domain));
        ensure_project_cert(&paths, &authority, project.name.as_str(), &names, now).unwrap();
    }
    ensure_project_cert(
        &paths,
        &authority,
        DEFAULT_CERT,
        &["localhost".to_owned()],
        now,
    )
    .unwrap();

    let nginx_dir = component_dir(&paths.bin(), ComponentKind::Nginx, &setup.nginx.version);
    let proxy = ProxyServer::new(&paths, &nginx_dir, HTTP_PORT, clock());
    proxy.set_https(Some(HTTPS_PORT));
    let mut shares = Vec::new();
    for project in &projects {
        shares.push(ShareRoute {
            project: project.name.to_string(),
            hosts: vec![
                Visitor::Quick.host(project.name.as_str()),
                Visitor::Own.host(project.name.as_str()),
            ],
        });
    }
    proxy.set_share_routes(shares);
    assert_eq!(
        proxy.start(&projects).unwrap().state.kind(),
        StateKind::Running
    );

    let mut results: Vec<CaseResult> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for (app, project) in apps.iter().zip(&projects) {
        let app_started = Instant::now();
        println!("== {} ({})", app.framework, app.name);
        let runner =
            StopOnDrop(ProjectRunner::prepare(&paths, &setup.settings, project, clock()).unwrap());
        let cancel = AtomicBool::new(false);
        let start = runner.0.start(
            &mut |step| {
                if let StartStep::Installing { label, .. } = step {
                    println!("[{:>5.1}s] {label}", app_started.elapsed().as_secs_f32());
                }
            },
            &cancel,
        );
        let ready = match start {
            Ok(_) => wait_until_ready(app),
            Err(error) => Err(format!("start failed: {error}")),
        };
        if let Err(error) = ready {
            println!("SKIPPED {}: {error}", app.framework);
            skipped.push(format!("{}: {error}", app.framework));
            continue;
        }
        let mut collected = Results {
            framework: app.framework,
            list: &mut results,
        };
        (app.checks)(app.name, &mut collected);
        drop(runner);
        println!(
            "[{:>5.1}s] {} done",
            app_started.elapsed().as_secs_f32(),
            app.framework
        );
    }
    proxy.stop();

    let mut report = String::new();
    let mut unexpected = Vec::new();
    let mut fixed = Vec::new();
    for result in &results {
        let expected = EXPECTED_FAILURES.iter().any(|(framework, case, visitor)| {
            *framework == result.framework
                && *case == result.case
                && *visitor == result.visitor.label()
        });
        let mark = match (&result.outcome, expected) {
            (Ok(_), false) => "pass",
            (Ok(_), true) => {
                fixed.push(format!(
                    "{} {} [{}]",
                    result.framework,
                    result.case,
                    result.visitor.label()
                ));
                "PASS (listed as failing)"
            }
            (Err(_), true) => "fail (expected)",
            (Err(detail), false) => {
                unexpected.push(format!(
                    "{} {} [{}]: {detail}",
                    result.framework,
                    result.case,
                    result.visitor.label()
                ));
                "FAIL"
            }
        };
        let detail = match &result.outcome {
            Ok(detail) | Err(detail) => detail,
        };
        let _ = writeln!(
            report,
            "{:<10} {:<34} {:<6} {mark}: {detail}",
            result.framework,
            result.case,
            result.visitor.label()
        );
    }
    println!("\n{report}");
    std::fs::write(root().join("node-frameworks-report.txt"), &report).unwrap();
    println!(
        "took {:.0} s; skipped: {skipped:?}",
        started.elapsed().as_secs_f32()
    );
    for port in [HTTP_PORT, HTTPS_PORT] {
        assert!(ports::is_free(port), "port {port} is still in use");
    }
    assert!(skipped.is_empty(), "frameworks not run: {skipped:#?}");
    assert!(unexpected.is_empty(), "failures: {unexpected:#?}");
    assert!(
        fixed.is_empty(),
        "these pass now; remove them from EXPECTED_FAILURES: {fixed:#?}"
    );
}

/// Every framework's project.
fn all_apps() -> Vec<App> {
    vec![
        next_app(),
        nuxt_app(),
        vite_app(),
        express_app(),
        nest_app(),
        fastify_app(),
        payload_app(),
        kit_app(),
        astro_app(),
    ]
}

/// A page component of a Next.js app router project that shows one line.
const NEXT_LAYOUT: &str = "export default function RootLayout({ children }) {\n  return <html><body>{children}</body></html>;\n}\n";

fn next_app() -> App {
    App {
        name: "nf-next",
        framework: "Next.js",
        template: Template::NextJs,
        command: "npm run dev -- -p {port}",
        app_port: 18331,
        ready: ("/", "nf-next home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-next",
  "private": true,
  "scripts": { "dev": "next dev" },
  "dependencies": { "next": "16.5.0", "react": "19.3.1", "react-dom": "19.3.1" }
}
"#,
            ),
            (
                "next.config.mjs",
                "export default {\n  async redirects() {\n    return [{ source: '/old', destination: '/new', permanent: false }];\n  },\n};\n",
            ),
            (
                "proxy.js",
                "import { NextResponse } from 'next/server';\n\nexport function proxy(request) {\n  return NextResponse.redirect(new URL('/login', request.url));\n}\n\nexport const config = { matcher: '/private' };\n",
            ),
            ("app/layout.js", NEXT_LAYOUT),
            (
                "app/page.js",
                "export default function Page() {\n  return <p>nf-next home</p>;\n}\n",
            ),
            (
                "app/about/page.js",
                "export default function Page() {\n  return <p>about</p>;\n}\n",
            ),
            (
                "app/new/page.js",
                "export default function Page() {\n  return <p>new</p>;\n}\n",
            ),
            (
                "app/login/page.js",
                "export default function Page() {\n  return <p>login</p>;\n}\n",
            ),
            (
                "app/done/page.js",
                "export default function Page() {\n  return <p>done</p>;\n}\n",
            ),
            (
                "app/action/page.js",
                "import { cookies } from 'next/headers';\nimport { redirect } from 'next/navigation';\n\nasync function act(formData) {\n  'use server';\n  (await cookies()).set('next_session', String(formData.get('x')));\n  redirect('/done');\n}\n\nexport default function Page() {\n  return (\n    <form action={act}>\n      <input name=\"x\" defaultValue=\"1\" />\n      <button>Go</button>\n    </form>\n  );\n}\n",
            ),
        ],
        fresh: Vec::new(),
        checks: next_checks,
    }
}

fn next_checks(name: &str, results: &mut Results) {
    results.redirects("trailing slash /about/", name, "/about/", "/about");
    results.redirects("next.config redirects()", name, "/old", "/new");
    results.redirects("proxy NextResponse.redirect", name, "/private", "/login");
    for visitor in Visitor::ALL {
        let page = get(visitor, name, "/action", &[]);
        let Some(id) = action_id(&page.body) else {
            results.add(
                "Server Action POST",
                visitor,
                Err(format!("{}: no $ACTION_ID_ in the page", page.status)),
            );
            continue;
        };
        let field = format!("$ACTION_ID_{id}");
        let origin = visitor.origin(name);
        let reply = send(
            visitor,
            name,
            "POST",
            "/action",
            &[("Origin", &origin), ("Accept", "text/html")],
            &Body::Multipart(&[(&field, ""), ("x", "1")]),
        );
        results.add(
            "Server Action POST",
            visitor,
            check_redirect(&reply, visitor, name, "/action", "/done"),
        );
        results.add(
            "Server Action cookie",
            visitor,
            check_cookie(&reply, visitor, name, "next_session"),
        );
    }
}

/// The id of the Server Action of a page's form without JavaScript (`$ACTION_ID_<id>`).
fn action_id(page: &str) -> Option<String> {
    let start = page.find("$ACTION_ID_")? + "$ACTION_ID_".len();
    let id: String = page[start..]
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric())
        .collect();
    (!id.is_empty()).then_some(id)
}

fn nuxt_app() -> App {
    App {
        name: "nf-nuxt",
        framework: "Nuxt",
        template: Template::Nuxt,
        command: "npx nuxi dev --port {port} --host 127.0.0.1",
        app_port: 18332,
        ready: ("/", "nf-nuxt home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-nuxt",
  "private": true,
  "type": "module",
  "scripts": { "dev": "nuxt dev" },
  "dependencies": { "nuxt": "4.7.1" }
}
"#,
            ),
            (
                "nuxt.config.js",
                "export default { devtools: { enabled: false }, telemetry: false };\n",
            ),
            ("app/app.vue", "<template>\n  <NuxtPage />\n</template>\n"),
            (
                "app/pages/index.vue",
                "<template>\n  <p>nf-nuxt home</p>\n</template>\n",
            ),
            (
                "app/pages/target.vue",
                "<template>\n  <p>target</p>\n</template>\n",
            ),
            (
                "app/pages/go.vue",
                "<script setup>\nawait navigateTo('/target', { redirectCode: 302 });\n</script>\n\n<template>\n  <p>go</p>\n</template>\n",
            ),
            (
                "server/routes/send.get.js",
                "export default defineEventHandler((event) => sendRedirect(event, '/target', 302));\n",
            ),
            (
                "server/routes/send-abs.get.js",
                "export default defineEventHandler((event) =>\n  sendRedirect(event, new URL('/target', getRequestURL(event)).href, 302),\n);\n",
            ),
            (
                "server/routes/form.post.js",
                "export default defineEventHandler(async (event) => {\n  const body = await readBody(event);\n  setCookie(event, 'nuxt_session', '1', { path: '/' });\n  return 'form ok ' + body.x;\n});\n",
            ),
        ],
        fresh: Vec::new(),
        checks: nuxt_checks,
    }
}

fn nuxt_checks(name: &str, results: &mut Results) {
    results.redirects("navigateTo on the server", name, "/go", "/target");
    results.redirects("sendRedirect relative", name, "/send", "/target");
    results.redirects("sendRedirect getRequestURL", name, "/send-abs", "/target");
    for visitor in Visitor::ALL {
        let origin = visitor.origin(name);
        let reply = send(
            visitor,
            name,
            "POST",
            "/form",
            &[("Origin", &origin)],
            &Body::Form("x=1"),
        );
        let outcome = if reply.status == 200 && reply.body.contains("form ok 1") {
            Ok(format!("{} {}", reply.status, reply.body.trim()))
        } else {
            Err(format!(
                "{} {}",
                reply.status,
                reply.body.chars().take(200).collect::<String>()
            ))
        };
        results.add("form POST", visitor, outcome);
        results.add(
            "form POST cookie",
            visitor,
            check_cookie(&reply, visitor, name, "nuxt_session"),
        );
    }
}

fn vite_app() -> App {
    App {
        name: "nf-vite",
        framework: "Vite",
        template: Template::Vite,
        command: "npm run dev -- --port {port} --strictPort --host 127.0.0.1",
        app_port: 18333,
        ready: ("/app/", "nf-vite home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-vite",
  "private": true,
  "type": "module",
  "scripts": { "dev": "vite" },
  "devDependencies": { "vite": "8.4.1" }
}
"#,
            ),
            ("vite.config.js", "export default { base: '/app/' };\n"),
            (
                "index.html",
                "<!doctype html>\n<html>\n  <body>\n    <p>nf-vite home</p>\n    <script type=\"module\" src=\"/main.js\"></script>\n  </body>\n</html>\n",
            ),
            ("main.js", "console.log('nf-vite');\n"),
        ],
        fresh: Vec::new(),
        checks: vite_checks,
    }
}

fn vite_checks(name: &str, results: &mut Results) {
    results.redirects("base redirect /", name, "/", "/app/");
    // `/app` without its slash gets Vite's own 404 page ("did you mean /app/?"), also on the
    // dev server's own port: not a redirect, so not a case here.
}

fn express_app() -> App {
    App {
        name: "nf-express",
        framework: "Express",
        template: Template::Existing,
        command: "node server.cjs",
        app_port: 18334,
        ready: ("/", "nf-express home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-express",
  "private": true,
  "dependencies": { "express": "5.3.0" }
}
"#,
            ),
            (
                "server.cjs",
                "const express = require('express');\n\nfunction absolute(req, res) {\n  res.redirect(req.protocol + '://' + req.get('host') + '/target');\n}\n\nconst app = express();\napp.get('/', function (req, res) { res.send('nf-express home'); });\napp.get('/rel', function (req, res) { res.redirect('/target'); });\napp.get('/abs', absolute);\nconst trusted = express();\ntrusted.set('trust proxy', true);\ntrusted.get('/abs', absolute);\napp.use('/trusted', trusted);\napp.use(express.static('public'));\napp.listen(Number(process.env.PORT), '127.0.0.1');\n",
            ),
            ("public/docs/index.html", "<p>docs</p>\n"),
        ],
        fresh: Vec::new(),
        checks: express_checks,
    }
}

fn express_checks(name: &str, results: &mut Results) {
    results.redirects("res.redirect relative", name, "/rel", "/target");
    results.redirects("req.protocol + host", name, "/abs", "/target");
    results.redirects(
        "req.protocol + host, trust proxy",
        name,
        "/trusted/abs",
        "/target",
    );
    results.redirects("express.static folder", name, "/docs", "/docs/");
}

fn nest_app() -> App {
    App {
        name: "nf-nest",
        framework: "NestJS",
        template: Template::Existing,
        command: "node main.cjs",
        app_port: 18335,
        ready: ("/", "nf-nest home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-nest",
  "private": true,
  "dependencies": {
    "@nestjs/common": "12.6.3",
    "@nestjs/core": "12.6.3",
    "@nestjs/platform-express": "12.6.3",
    "reflect-metadata": "0.2.2",
    "rxjs": "7.8.2"
  }
}
"#,
            ),
            (
                "main.cjs",
                "require('reflect-metadata');\nconst { NestFactory } = require('@nestjs/core');\nconst { Controller, Get, Module, Redirect, Req } = require('@nestjs/common');\n\n// Plain JavaScript: the decorators are applied by hand.\nclass AppController {\n  home() { return 'nf-nest home'; }\n  old() {}\n  abs(req) { return { url: req.protocol + '://' + req.get('host') + '/target' }; }\n}\n\nfunction decorate(key, ...decorators) {\n  const descriptor = Object.getOwnPropertyDescriptor(AppController.prototype, key);\n  for (const decorator of decorators) {\n    decorator(AppController.prototype, key, descriptor);\n  }\n}\n\ndecorate('home', Get());\ndecorate('old', Get('old'), Redirect('/target', 302));\nReq()(AppController.prototype, 'abs', 0);\ndecorate('abs', Get('abs'), Redirect());\nController()(AppController);\n\nclass AppModule {}\nModule({ controllers: [AppController] })(AppModule);\n\nasync function main() {\n  const app = await NestFactory.create(AppModule, { logger: ['error', 'warn'] });\n  await app.listen(Number(process.env.PORT), '127.0.0.1');\n}\nmain();\n",
            ),
        ],
        fresh: Vec::new(),
        checks: nest_checks,
    }
}

fn nest_checks(name: &str, results: &mut Results) {
    results.redirects("@Redirect relative", name, "/old", "/target");
    results.redirects("@Redirect req.protocol + host", name, "/abs", "/target");
}

fn fastify_app() -> App {
    App {
        name: "nf-fastify",
        framework: "Fastify",
        template: Template::Existing,
        command: "node server.cjs",
        app_port: 18336,
        ready: ("/", "nf-fastify home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-fastify",
  "private": true,
  "dependencies": { "fastify": "5.12.8", "@fastify/static": "11.0.0" }
}
"#,
            ),
            (
                "server.cjs",
                "const path = require('node:path');\nconst fastify = require('fastify')({ logger: false });\n\nfastify.register(require('@fastify/static'), { root: path.join(__dirname, 'public'), redirect: true });\nfastify.get('/', async function () { return 'nf-fastify home'; });\nfastify.get('/rel', function (request, reply) { reply.redirect('/target'); });\nfastify.get('/abs', function (request, reply) {\n  reply.redirect(request.protocol + '://' + request.host + '/target');\n});\nfastify.listen({ port: Number(process.env.PORT), host: '127.0.0.1' });\n",
            ),
            ("public/docs/index.html", "<p>docs</p>\n"),
        ],
        fresh: Vec::new(),
        checks: fastify_checks,
    }
}

fn fastify_checks(name: &str, results: &mut Results) {
    results.redirects("reply.redirect relative", name, "/rel", "/target");
    results.redirects("request.protocol + host", name, "/abs", "/target");
    results.redirects("@fastify/static folder", name, "/docs", "/docs/");
}

fn payload_app() -> App {
    App {
        name: "nf-payload",
        framework: "Payload",
        template: Template::Existing,
        command: "npm run dev -- -p {port} -H 127.0.0.1",
        app_port: 18337,
        ready: ("/api/users/me", "user"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-payload",
  "private": true,
  "type": "module",
  "scripts": { "dev": "next dev" },
  "dependencies": {
    "@payloadcms/db-sqlite": "3.94.2",
    "@payloadcms/next": "3.94.2",
    "graphql": "16.15.0",
    "next": "16.5.0",
    "payload": "3.94.2",
    "react": "19.3.1",
    "react-dom": "19.3.1"
  }
}
"#,
            ),
            (
                "jsconfig.json",
                "{\n  \"compilerOptions\": {\n    \"baseUrl\": \".\",\n    \"paths\": { \"@payload-config\": [\"./payload.config.js\"] }\n  }\n}\n",
            ),
            (
                "next.config.mjs",
                "import { withPayload } from '@payloadcms/next/withPayload';\n\nexport default withPayload({});\n",
            ),
            (
                "payload.config.js",
                "import { sqliteAdapter } from '@payloadcms/db-sqlite';\nimport { buildConfig } from 'payload';\n\nexport default buildConfig({\n  secret: 'pendevo-test-secret',\n  db: sqliteAdapter({ client: { url: 'file:./payload.db' } }),\n  admin: { user: 'users' },\n  collections: [{ slug: 'users', auth: true, fields: [] }],\n  typescript: { autoGenerate: false },\n  telemetry: false,\n});\n",
            ),
            (
                "app/(payload)/layout.js",
                "import config from '@payload-config';\nimport '@payloadcms/next/css';\nimport { handleServerFunctions, RootLayout } from '@payloadcms/next/layouts';\nimport { importMap } from './admin/importMap.js';\n\nasync function serverFunction(args) {\n  'use server';\n  return handleServerFunctions({ ...args, config, importMap });\n}\n\nexport default function Layout({ children }) {\n  return (\n    <RootLayout config={config} importMap={importMap} serverFunction={serverFunction}>\n      {children}\n    </RootLayout>\n  );\n}\n",
            ),
            (
                "app/(payload)/admin/importMap.js",
                "export const importMap = {};\n",
            ),
            (
                "app/(payload)/admin/[[...segments]]/page.js",
                "import config from '@payload-config';\nimport { RootPage, generatePageMetadata } from '@payloadcms/next/views';\nimport { importMap } from '../importMap.js';\n\nexport function generateMetadata({ params, searchParams }) {\n  return generatePageMetadata({ config, params, searchParams });\n}\n\nexport default function Page({ params, searchParams }) {\n  return RootPage({ config, params, searchParams, importMap });\n}\n",
            ),
            (
                "app/(payload)/api/[...slug]/route.js",
                "import config from '@payload-config';\nimport { REST_DELETE, REST_GET, REST_OPTIONS, REST_PATCH, REST_POST, REST_PUT } from '@payloadcms/next/routes';\n\nexport const GET = REST_GET(config);\nexport const POST = REST_POST(config);\nexport const DELETE = REST_DELETE(config);\nexport const PATCH = REST_PATCH(config);\nexport const PUT = REST_PUT(config);\nexport const OPTIONS = REST_OPTIONS(config);\n",
            ),
        ],
        fresh: vec!["payload.db", "payload.db-shm", "payload.db-wal"],
        checks: payload_checks,
    }
}

/// The first user of the Payload project.
const PAYLOAD_LOGIN: &str = r#"{"email":"dev@example.com","password":"pendevo-test-1"}"#;

fn payload_checks(name: &str, results: &mut Results) {
    // With no user yet, /admin sends to the login page and that one to create-first-user.
    payload_admin_redirects(
        results,
        name,
        "/admin to login, no user",
        "/admin",
        "/admin/login",
    );
    payload_admin_redirects(
        results,
        name,
        "/admin/login to create-first-user",
        "/admin/login",
        "/admin/create-first-user",
    );
    let origin = Visitor::Http.origin(name);
    let first = send(
        Visitor::Http,
        name,
        "POST",
        "/api/users/first-register",
        &[("Origin", &origin)],
        &Body::Json(PAYLOAD_LOGIN),
    );
    println!(
        "  first-register: {} {}",
        first.status,
        first.body.chars().take(200).collect::<String>()
    );
    payload_admin_redirects(results, name, "/admin to login", "/admin", "/admin/login");
    for visitor in Visitor::ALL {
        let origin = visitor.origin(name);
        let reply = send(
            visitor,
            name,
            "POST",
            "/api/users/login",
            &[("Origin", &origin)],
            &Body::Json(PAYLOAD_LOGIN),
        );
        let outcome = if reply.status == 200 {
            Ok(format!("{}", reply.status))
        } else {
            Err(format!(
                "{} {}",
                reply.status,
                reply.body.chars().take(200).collect::<String>()
            ))
        };
        results.add("login POST", visitor, outcome);
        let cookie = check_cookie(&reply, visitor, name, "payload-token");
        let token = reply
            .headers("set-cookie")
            .into_iter()
            .find(|value| value.starts_with("payload-token="))
            .map(|value| value.split(';').next().unwrap_or("").to_owned());
        results.add("login cookie", visitor, cookie);
        let Some(token) = token else {
            continue;
        };
        let admin = get(visitor, name, "/admin", &[("Cookie", &token)]);
        let outcome = if admin.status == 200 && next_redirect(&admin.body).is_none() {
            Ok("200, no redirect".to_owned())
        } else {
            Err(format!(
                "{} NEXT_REDIRECT {:?}",
                admin.summary(),
                next_redirect(&admin.body)
            ))
        };
        results.add("/admin with the cookie", visitor, outcome);
        results.add(
            "admin server function",
            visitor,
            payload_server_function(&admin.body, visitor, name, &token),
        );
        let me = get(
            visitor,
            name,
            "/api/users/me",
            &[("Cookie", &token), ("Origin", &origin)],
        );
        let outcome = if me.body.contains("dev@example.com") {
            Ok(format!("{} user found", me.status))
        } else {
            Err(format!(
                "{} {}",
                me.status,
                me.body.chars().take(200).collect::<String>()
            ))
        };
        results.add("/api/users/me with the cookie", visitor, outcome);
    }
}

fn kit_app() -> App {
    App {
        name: "nf-kit",
        framework: "SvelteKit",
        template: Template::Existing,
        command: "npm run dev -- --port {port} --strictPort --host 127.0.0.1",
        app_port: 18338,
        ready: ("/", "nf-kit home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-kit",
  "private": true,
  "type": "module",
  "scripts": { "dev": "vite dev" },
  "devDependencies": {
    "@sveltejs/kit": "3.5.0",
    "@sveltejs/vite-plugin-svelte": "7.3.3",
    "svelte": "5.60.2",
    "vite": "8.4.1"
  }
}
"#,
            ),
            (
                "vite.config.js",
                "import { sveltekit } from '@sveltejs/kit/vite';\n\nexport default { plugins: [sveltekit()] };\n",
            ),
            (
                "src/app.html",
                "<!doctype html>\n<html>\n  <head>%sveltekit.head%</head>\n  <body>%sveltekit.body%</body>\n</html>\n",
            ),
            ("src/routes/+page.svelte", "<p>nf-kit home</p>\n"),
            ("src/routes/about/+page.svelte", "<p>about</p>\n"),
            ("src/routes/target/+page.svelte", "<p>target</p>\n"),
            (
                "src/routes/old/+page.server.js",
                "import { redirect } from '@sveltejs/kit';\n\nexport function load() {\n  redirect(307, '/target');\n}\n",
            ),
            (
                "src/routes/form/+page.server.js",
                "export const actions = {\n  default: async function ({ cookies }) {\n    cookies.set('kit_session', '1', { path: '/' });\n    return { done: 'form ok' };\n  },\n};\n",
            ),
            (
                "src/routes/form/+page.svelte",
                "<script>\n  let { form } = $props();\n</script>\n\n<p>{form?.done ?? 'form'}</p>\n<form method=\"POST\"><input name=\"x\" value=\"1\" /><button>Go</button></form>\n",
            ),
        ],
        // SvelteKit 3 takes its options in vite.config.js and refuses to start with this file.
        fresh: vec!["svelte.config.js"],
        checks: kit_checks,
    }
}

fn kit_checks(name: &str, results: &mut Results) {
    results.redirects("redirect() in load", name, "/old", "/target");
    results.redirects("trailing slash /about/", name, "/about/", "/about");
    for visitor in Visitor::ALL {
        let origin = visitor.origin(name);
        let reply = send(
            visitor,
            name,
            "POST",
            "/form",
            &[("Origin", &origin), ("Accept", "text/html")],
            &Body::Form("x=1"),
        );
        let outcome = if reply.status == 200 && reply.body.contains("form ok") {
            Ok(format!("{} form ok", reply.status))
        } else {
            Err(format!(
                "{} {}",
                reply.status,
                reply.body.chars().take(200).collect::<String>()
            ))
        };
        results.add("form action POST", visitor, outcome);
        results.add(
            "form action cookie",
            visitor,
            check_cookie(&reply, visitor, name, "kit_session"),
        );
    }
}

fn astro_app() -> App {
    App {
        name: "nf-astro",
        framework: "Astro",
        template: Template::Existing,
        command: "npm run dev -- --port {port} --host 127.0.0.1",
        app_port: 18339,
        ready: ("/", "nf-astro home"),
        files: vec![
            (
                "package.json",
                r#"{
  "name": "nf-astro",
  "private": true,
  "type": "module",
  "scripts": { "dev": "astro dev" },
  "dependencies": { "astro": "7.4.14" }
}
"#,
            ),
            (
                "astro.config.mjs",
                "export default { trailingSlash: 'always' };\n",
            ),
            ("src/pages/index.astro", "<p>nf-astro home</p>\n"),
            ("src/pages/about.astro", "<p>about</p>\n"),
            ("src/pages/target.astro", "<p>target</p>\n"),
            (
                "src/pages/old.astro",
                "---\nreturn Astro.redirect('/target/');\n---\n",
            ),
        ],
        fresh: Vec::new(),
        checks: astro_checks,
    }
}

fn astro_checks(name: &str, results: &mut Results) {
    // Astro's dev server answers a missing or extra trailing slash with a 404 page; it
    // redirects only doubled slashes.
    results.redirects("doubled slash /about//", name, "/about//", "/about/");
    results.redirects("Astro.redirect", name, "/old/", "/target/");
}

/// Calls Payload's admin server function (a Next.js Server Action, as the admin UI does from
/// code) with the login cookie: its `slugify` function needs a user and answers the slug.
///
/// * `admin` - the body of `/admin` asked with the cookie; it carries the action's id.
/// * `visitor` - who asks.
/// * `name` - the project name.
/// * `token` - the `payload-token=...` cookie.
fn payload_server_function(admin: &str, visitor: Visitor, name: &str, token: &str) -> Outcome {
    let Some(id) = server_reference_id(admin) else {
        return Err("no server function id in /admin".to_owned());
    };
    let origin = visitor.origin(name);
    let reply = send(
        visitor,
        name,
        "POST",
        "/admin",
        &[
            ("Next-Action", &id),
            ("Accept", "text/x-component"),
            ("Origin", &origin),
            ("Cookie", token),
        ],
        &Body::Text(
            r#"[{"name":"slugify","args":{"collectionSlug":"users","path":"email","valueToSlugify":"Hello PenDevo"}}]"#,
        ),
    );
    if reply.status == 200 && reply.body.contains("\"hello-pendevo\"") {
        Ok(format!("{} slug answered", reply.status))
    } else {
        Err(format!(
            "{} {}",
            reply.status,
            reply.body.chars().take(300).collect::<String>()
        ))
    }
}

/// The id of the first Server Action a Next.js page hands to its client code: React writes it
/// as `{"id":"<hex>","bound":null}` in the page's payload, with escaped quotes in the HTML.
fn server_reference_id(page: &str) -> Option<String> {
    let unescaped = page.replace("\\\"", "\"");
    let marker = "{\"id\":\"";
    let mut rest = unescaped.as_str();
    while let Some(start) = rest.find(marker) {
        rest = &rest[start + marker.len()..];
        let id: String = rest
            .chars()
            .take_while(|character| character.is_ascii_hexdigit())
            .collect();
        if id.len() >= 40 && rest[id.len()..].starts_with("\",\"bound\"") {
            return Some(id);
        }
    }
    None
}

/// Asks a page of Payload's admin as each visitor and checks where it sends them.
///
/// * `results` - where the outcomes go.
/// * `name` - the project name.
/// * `case` - the case name.
/// * `path` - the admin page asked for.
/// * `expected` - the page it should lead to.
fn payload_admin_redirects(
    results: &mut Results,
    name: &str,
    case: &'static str,
    path: &str,
    expected: &str,
) {
    for visitor in Visitor::ALL {
        let reply = get(visitor, name, path, &[]);
        results.add(
            case,
            visitor,
            check_next_redirect(&reply, visitor, name, path, expected),
        );
    }
}
