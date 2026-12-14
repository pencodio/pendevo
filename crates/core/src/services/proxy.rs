//! The Web proxy: one shared Nginx on 127.0.0.1:80 (and [::1]:80 when free) that sends each `<name>.localhost` to the
//! project's backend port (spec: "Web proxy and domains"). The config lives in `<data>\proxy`
//! (`nginx.conf`, `sites\<project>.conf`, `html`), the logs in `<data>\logs\proxy` and the
//! PID file and temporary files in `<data>\run\proxy`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::certs::{DEFAULT_CERT, ProjectCertFiles, cert_files_in};
use crate::paths::Paths;
use crate::ports::Port;
use crate::project::{Project, Runtime, Template};
use crate::services::{ConfigError, render, slashed, write_file};

const MAIN_TEMPLATE: &str = include_str!("../../../../assets/templates/nginx-proxy.conf");
const SITE_TEMPLATE: &str = include_str!("../../../../assets/templates/nginx-site.conf");

/// Where the proxy listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listen {
    /// The HTTP port (80 by default).
    pub http: Port,
    /// The HTTPS port while local HTTPS is on (443 by default), else `None`.
    pub https: Option<Port>,
    /// Also listen on [::1], for programs that try it before 127.0.0.1 (Node 18).
    pub ipv6: bool,
    /// The port of PenDevo's wake listener ([`crate::wake::WakeListener`]), which every
    /// project route sends `/__pendevo/` to, so a page load of a stopped project gets the
    /// start page (roadmap 40.3). `None` leaves the start page out: a plain 502.
    pub wake: Option<Port>,
}

impl Listen {
    /// Listens on HTTP only.
    ///
    /// * `http` - the HTTP port.
    /// * `ipv6` - also listen on [::1].
    pub fn http(http: Port, ipv6: bool) -> Listen {
        Listen {
            http,
            https: None,
            ipv6,
            wake: None,
        }
    }
}

/// The proxy's folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyFolders {
    /// `<data>\proxy`: `nginx.conf`, `sites` and `html`.
    pub config: PathBuf,
    /// `<data>\logs\proxy`.
    pub logs: PathBuf,
    /// `<data>\run\proxy`: the PID file and temporary files; the proxy Nginx's prefix (`-p`).
    pub run: PathBuf,
}

impl ProxyFolders {
    /// Returns the proxy folders.
    ///
    /// * `paths` - the app folders.
    pub fn of(paths: &Paths) -> ProxyFolders {
        ProxyFolders {
            config: paths.proxy(),
            logs: paths.proxy_logs(),
            run: paths.proxy_run(),
        }
    }

    /// The proxy's main `nginx.conf`.
    pub fn main_conf(&self) -> PathBuf {
        self.config.join("nginx.conf")
    }

    /// The folder with one route file per project.
    pub fn sites(&self) -> PathBuf {
        self.config.join("sites")
    }

    /// The built-in pages: the project list and the start page of a stopped project.
    pub fn html(&self) -> PathBuf {
        self.config.join("html")
    }

    /// Nginx's temporary files.
    pub fn temp(&self) -> PathBuf {
        self.run.join("temp")
    }

    /// The certificates and keys: `<project>.pem`, `<project>.key` and the default one.
    pub fn certs(&self) -> PathBuf {
        self.config.join("certs")
    }

    /// The certificate files of a project, or of the default server with [`DEFAULT_CERT`].
    pub fn cert_files(&self, name: &str) -> ProjectCertFiles {
        cert_files_in(&self.certs(), name)
    }

    /// The route file of one project.
    pub fn site_file(&self, project: &str) -> PathBuf {
        self.sites().join(format!("{project}.conf"))
    }

    /// The route file of a shared project's public hostnames. Project names hold no dot, so
    /// it never clashes with [`ProxyFolders::site_file`].
    pub fn share_file(&self, project: &str) -> PathBuf {
        self.sites().join(format!("{project}.share.conf"))
    }

    /// The file with the key the proxy sends to PHP projects' web servers, see
    /// [`backend_key`].
    pub fn backend_key_file(&self) -> PathBuf {
        self.config.join("backend.key")
    }
}

/// The header that carries [`backend_key`] from the proxy to a PHP project's web server.
pub const BACKEND_KEY_HEADER: &str = "X-PenDevo-Proxy";

/// The header on the proxy's own pages (the page for unknown names and the start page), so
/// `pendevo start` never takes them as the project's answer ([`crate::http_check`]).
pub const FALLBACK_HEADER: &str = "X-PenDevo-Fallback";

/// Returns the key that tells a PHP project's Nginx or Apache a request came through the Web
/// proxy, creating it the first time.
///
/// A project's web server answers a request straight to its port only for the project's own
/// names, `127.0.0.1` and `localhost`, so a web page that points its own name at 127.0.0.1
/// (DNS rebinding) cannot read the project (security review M5). Requests through the proxy
/// may carry any name the proxy routes (aliases added later, a share's public name): the
/// proxy proves itself with this key in [`BACKEND_KEY_HEADER`], which the web server drops
/// before PHP. The key stays the same across starts, so projects that keep running while
/// PenDevo restarts still accept the proxy.
///
/// * `folders` - the proxy folders; the key lives in [`ProxyFolders::backend_key_file`].
///
/// Returns the key.
pub fn backend_key(folders: &ProxyFolders) -> Result<String, ConfigError> {
    let file = folders.backend_key_file();
    // Two threads (the proxy and a project start) may ask at once: the first one to create
    // the file wins, the other reads its key.
    for _ in 0..50 {
        if let Ok(text) = std::fs::read_to_string(&file) {
            let key = text.trim();
            if is_valid_backend_key(key) {
                return Ok(key.to_owned());
            }
            if !text.is_empty() {
                // A broken file: write a new key.
                let _ = std::fs::remove_file(&file);
            }
        }
        if let Some(folder) = file.parent()
            && let Err(source) = std::fs::create_dir_all(folder)
        {
            return Err(ConfigError::Write {
                path: folder.to_path_buf(),
                source,
            });
        }
        let key = crate::databases::secret::generate_password().map_err(|error| {
            ConfigError::InvalidOption(format!("Cannot make the proxy key: {error}"))
        })?;
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file);
        match created {
            Ok(mut opened) => {
                use std::io::Write;
                if let Err(source) = opened.write_all(key.as_bytes()) {
                    return Err(ConfigError::Write { path: file, source });
                }
                return Ok(key);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // Another thread is writing it: read it on the next round.
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(source) => return Err(ConfigError::Write { path: file, source }),
        }
    }
    Err(ConfigError::InvalidOption(format!(
        "Cannot read the proxy key in {}.",
        file.display()
    )))
}

/// Returns whether a text is a usable [`backend_key`]: letters and digits, long enough.
///
/// * `key` - the text.
fn is_valid_backend_key(key: &str) -> bool {
    key.len() >= 16
        && key
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
}

/// Returns the line of a route that sends [`backend_key`] to the project's web server: PHP
/// projects only, as Node.js dev servers do not check it.
///
/// * `project` - the project.
/// * `key` - the key.
fn backend_key_line(project: &Project, key: &str) -> String {
    match project.runtime {
        Runtime::Php(_) => {
            format!("        proxy_set_header {BACKEND_KEY_HEADER} \"{key}\";\n")
        }
        Runtime::Js(_) => String::new(),
    }
}

/// The lines of a share route that answer 404 for every path with a segment that starts
/// with a dot (`/.env`, `/.git/config`, `/sub/.env`), except `.well-known` (security review
/// M1). Nginx matches the decoded, normalised path, so `/%2eenv` is caught too. Local routes
/// serve these files as before.
const SHARE_GUARD: &str = "    # A share never shows dot files and folders such as .env and .git; .well-known stays.\n    location ~ \"(^|/)\\.(?!well-known(/|$))\" {\n        return 404;\n    }\n\n";

/// Generates the proxy's main `nginx.conf`.
///
/// * `folders` - the proxy folders.
/// * `nginx_dir` - `bin\nginx\<version>` of the proxy's Nginx.
/// * `listen` - the ports.
///
/// Returns the file content.
pub fn proxy_conf(
    folders: &ProxyFolders,
    nginx_dir: &Path,
    listen: &Listen,
) -> Result<String, ConfigError> {
    let port = listen.http;
    let ipv6 = listen.ipv6;
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("sites_dir", slashed(&folders.sites()));
    values.insert("pid_file", slashed(&folders.run.join("nginx.pid")));
    values.insert("error_log", slashed(&folders.logs.join("error.log")));
    values.insert("access_log", slashed(&folders.logs.join("access.log")));
    values.insert(
        "mime_types",
        slashed(&nginx_dir.join("conf").join("mime.types")),
    );
    values.insert("temp_dir", slashed(&folders.temp()));
    values.insert("port", port.to_string());
    values.insert("ipv6_listen", ipv6_listen(port, ipv6, " default_server"));
    values.insert(
        "https",
        https_lines(folders, listen, DEFAULT_CERT, " default_server", "        "),
    );
    values.insert("html_dir", slashed(&folders.html()));
    render("nginx-proxy.conf", MAIN_TEMPLATE, &values)
}

/// Generates the route file of one project: its domain and aliases to its backend port.
///
/// * `folders` - the proxy folders.
/// * `project` - the project.
/// * `listen` - the ports.
/// * `backend_key` - from [`backend_key`], sent to PHP projects' web servers.
///
/// Returns the file content.
pub fn site_conf(
    folders: &ProxyFolders,
    project: &Project,
    listen: &Listen,
    backend_key: &str,
) -> Result<String, ConfigError> {
    let port = listen.http;
    let ipv6 = listen.ipv6;
    let mut names = vec![project.domain.clone()];
    names.extend(project.aliases.iter().cloned());
    let names = crate::domains::names_with_twins(&names);
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("project", project.name.to_string());
    values.insert("port", port.to_string());
    values.insert("ipv6_listen", ipv6_listen(port, ipv6, ""));
    values.insert(
        "https",
        https_lines(folders, listen, project.name.as_str(), "", "    "),
    );
    values.insert("server_names", names.join(" "));
    values.insert("backend_port", project.backend_port().to_string());
    values.insert("read_timeout", project.proxy_read_timeout_secs.to_string());
    values.insert("html_dir", slashed(&folders.html()));
    let dev_resources = match project.runtime {
        Runtime::Js(_) => dev_resources_location(
            &names,
            project.backend_port(),
            project.proxy_read_timeout_secs,
        ),
        Runtime::Php(_) => String::new(),
    };
    values.insert("dev_resources", dev_resources);
    let twins = match project.runtime {
        Runtime::Js(_) => twins_of(&names),
        Runtime::Php(_) => Vec::new(),
    };
    values.insert("redirects", redirect_lines(project.backend_port(), &twins));
    let host_rewrite = if project.template == Template::Nuxt {
        nuxt_host_rewrite(&names)
    } else {
        String::new()
    };
    if host_rewrite.is_empty() {
        values.insert("host", "$http_host".to_owned());
    } else {
        values.insert("host", "$pendevo_host".to_owned());
    }
    values.insert("host_rewrite", host_rewrite);
    values.insert("origin", String::new());
    values.insert("forwarded_proto", "$scheme".to_owned());
    values.insert("forwarded_host", "$http_host".to_owned());
    values.insert("forwarded_port", "$server_port".to_owned());
    values.insert("share_header", String::new());
    values.insert("share_guard", String::new());
    values.insert("backend_key", backend_key_line(project, backend_key));
    values.insert("wake", wake_lines(folders, project, listen, backend_key));
    values.insert("live_skip", live_skip_lines(project, listen));
    values.insert("live_page", live_page_lines(project, listen));
    values.insert(
        "live_stream",
        live_stream_lines(project, listen, backend_key),
    );
    values.insert("connect_timeout", wake_connect_timeout(listen));
    render("nginx-site.conf", SITE_TEMPLATE, &values)
}

/// How long a project route waits for its backend's port before the start page shows
/// (roadmap 40.6). Windows refuses a connect to a closed 127.0.0.1 port only after about 2 s;
/// a port that listens answers within a few milliseconds, so a running project never waits
/// this long.
const WAKE_CONNECT_TIMEOUT: &str = "300ms";

/// Returns the connect timeout line of a project route's `location /` (roadmap 40.6): only
/// when the route has the start page ([`wake_lines`]), whose `error_page` also takes the 504
/// of this timeout. Empty without a wake listener, so the route keeps nginx's default.
///
/// * `listen` - the ports, with the wake listener's.
///
/// Returns the line, ending in a new line, or an empty text.
fn wake_connect_timeout(listen: &Listen) -> String {
    if listen.wake.is_none() {
        return String::new();
    }
    format!("        proxy_connect_timeout {WAKE_CONNECT_TIMEOUT};\n")
}

/// Returns the lines of a project route for a stopped project (roadmap 40.3, design updates
/// BL): `/__pendevo/` goes to PenDevo's wake listener with the proxy key and the project's
/// name, and a page load that gets 502 (the project's port does not answer) gets the start
/// page. Every other request keeps a plain 502. A backend that does not take the connection
/// within [`WAKE_CONNECT_TIMEOUT`] gives 504, which is handled the same way (roadmap 40.6).
/// Only a backend that never took the connection shows the start page; one that took it and
/// then failed keeps nginx's own 502 or 504 (`$pendevo_start_answer` in `nginx-proxy.conf`).
/// [`crate::wake::STARTING_PATH`] is the start page's own address, served from the file
/// without asking the backend, which PenDevo opens to follow a start. Both answers carry
/// `X-PenDevo-Fallback`, so `pendevo start` never takes the start page as the project's
/// answer. Empty when no wake listener runs.
///
/// * `folders` - the proxy folders.
/// * `project` - the project.
/// * `listen` - the ports, with the wake listener's.
/// * `key` - the proxy key, from [`backend_key`].
///
/// Returns the lines, each ending in a new line.
fn wake_lines(folders: &ProxyFolders, project: &Project, listen: &Listen, key: &str) -> String {
    let Some(wake) = listen.wake else {
        return String::new();
    };
    format!(
        "
    # A stopped project: a page load gets PenDevo's start page, which starts it through
    # PenDevo; every other request keeps a plain 502.
    location = {starting} {{
        root \"{html}\";
        default_type text/html;
        add_header Cache-Control \"no-store\" always;
        add_header {fallback_header} \"start page\" always;
        try_files /{page} =404;
    }}
    location ^~ {prefix} {{
{pass}        proxy_read_timeout 30s;
    }}
    error_page 502 504 @pendevo_start;
    location @pendevo_start {{
        if ($pendevo_start_answer = 502) {{
            return 502;
        }}
        if ($pendevo_start_answer = 504) {{
            return 504;
        }}
        root \"{html}\";
        add_header Cache-Control \"no-store\" always;
        add_header {fallback_header} $pendevo_start_fallback always;
        try_files /{page} =502;
    }}
",
        starting = crate::wake::STARTING_PATH,
        fallback_header = FALLBACK_HEADER,
        prefix = crate::wake::PATH_PREFIX,
        pass = wake_pass_lines(wake, project, key),
        html = slashed(&folders.html()),
        page = crate::wake::START_PAGE_FILE,
    )
}

/// Returns the lines of a location that sends its requests to PenDevo's wake listener with
/// the proxy key, the project's name and the scheme the browser used.
///
/// * `wake` - the wake listener's port.
/// * `project` - the project.
/// * `key` - the proxy key, from [`backend_key`].
///
/// Returns the lines, each indented for a location and ending in a new line.
fn wake_pass_lines(wake: Port, project: &Project, key: &str) -> String {
    format!(
        "        proxy_pass http://127.0.0.1:{wake};
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header Connection \"\";
        proxy_set_header {key_header} \"{key}\";
        proxy_set_header {project_header} \"{name}\";
        proxy_set_header {scheme_header} $scheme;
",
        key_header = BACKEND_KEY_HEADER,
        project_header = crate::wake::PROJECT_HEADER,
        scheme_header = crate::wake::SCHEME_HEADER,
        name = project.name,
    )
}

/// Returns whether a project's local route carries live reload (design updates BX 3, 7): a
/// PHP project with the switch on, while PenDevo's wake listener runs. Share and Adminer
/// routes never ask.
///
/// * `project` - the project.
/// * `listen` - the ports, with the wake listener's.
///
/// Returns `true` when the route gets the live reload lines.
fn has_live_reload(project: &Project, listen: &Listen) -> bool {
    let is_php = matches!(project.runtime, Runtime::Php(_));
    is_php && project.behaviour.live_reload && listen.wake.is_some()
}

/// The route variable that holds the page script tag, or nothing on the paths with no live
/// reload (design updates BX 12).
const LIVE_SCRIPT_VARIABLE: &str = "$pendevo_live_script";

/// Returns the server-level live reload lines of a project route (design updates BX 7, 12):
/// [`LIVE_SCRIPT_VARIABLE`] gets the page script tag, and an empty text when the URL path
/// starts with one of the project's paths with no live reload, so those pages are left as
/// the backend sent them. `$uri` has no query and is already decoded and tidied by Nginx; the
/// match ignores case, as the project's files on Windows do. Entries that fail
/// [`crate::project::validate_live_skip_path`] (a hand-edited project file) are left out,
/// never written. Empty when [`has_live_reload`] is false.
///
/// * `project` - the project.
/// * `listen` - the ports, with the wake listener's.
///
/// Returns the lines, each ending in a new line, or an empty text.
fn live_skip_lines(project: &Project, listen: &Listen) -> String {
    if !has_live_reload(project, listen) {
        return String::new();
    }
    let mut lines = format!(
        "    # Live reload: the page script, left out on the paths with no live reload.
    set {variable} '<script src=\"{script}\" defer></script>';
",
        variable = LIVE_SCRIPT_VARIABLE,
        script = crate::wake::LIVE_SCRIPT_PATH,
    );
    if let Some(pattern) = live_skip_pattern(&project.behaviour.live_skip_paths) {
        lines.push_str(&format!(
            "    if ($uri ~* \"{pattern}\") {{
        set {variable} '';
    }}
",
            variable = LIVE_SCRIPT_VARIABLE,
        ));
    }
    lines.push('\n');
    lines
}

/// Returns the regular expression that matches a URL path starting with one of the paths
/// with no live reload, on whole path segments (design updates BX 12): `/admin` matches
/// `/admin` and `/admin/users`, not `/administrator`; `/admin/` is read as `/admin`, and `/`
/// matches every page. Every character but letters, digits and `/ - _ ~` (none of them
/// special in an expression) is escaped, so a path is always read as plain text.
///
/// * `paths` - the project's paths with no live reload.
///
/// Returns the expression, or `None` when no valid path is listed.
fn live_skip_pattern(paths: &[String]) -> Option<String> {
    let mut choices: Vec<String> = Vec::new();
    for path in paths {
        if crate::project::validate_live_skip_path(path).is_err() {
            continue;
        }
        let mut escaped = String::new();
        for character in path.trim_end_matches('/').chars() {
            let plain =
                character.is_ascii_alphanumeric() || matches!(character, '/' | '-' | '_' | '~');
            if !plain {
                escaped.push('\\');
            }
            escaped.push(character);
        }
        escaped.push_str("(?:/|$)");
        if !choices.contains(&escaped) {
            choices.push(escaped);
        }
    }
    if choices.is_empty() {
        return None;
    }
    Some(format!("^(?:{})", choices.join("|")))
}

/// Returns the live reload lines of a project route's `location /` (design updates BX 6, 7):
/// the backend is asked for uncompressed answers, so `sub_filter` can add the page script
/// ([`LIVE_SCRIPT_VARIABLE`], empty on the paths with no live reload of BX 12) before
/// `</head>` of HTML pages, and `.css` and `.js` answers get `Cache-Control: no-cache`
/// (`$pendevo_live_cache_control` in `nginx-proxy.conf`) while every other answer keeps the
/// backend's header. The start page of a stopped project is served from another location and
/// is not touched. Empty when [`has_live_reload`] is false.
///
/// * `project` - the project.
/// * `listen` - the ports, with the wake listener's.
///
/// Returns the lines, each ending in a new line, or an empty text.
fn live_page_lines(project: &Project, listen: &Listen) -> String {
    if !has_live_reload(project, listen) {
        return String::new();
    }
    format!(
        "        # Live reload: uncompressed pages get the page script; .css and .js are
        # asked again on each load, other answers keep the backend's Cache-Control.
        proxy_set_header Accept-Encoding \"\";
        sub_filter '</head>' '{variable}</head>';
        sub_filter_once on;
        proxy_hide_header Cache-Control;
        add_header Cache-Control $pendevo_live_cache_control always;
",
        variable = LIVE_SCRIPT_VARIABLE,
    )
}

/// Returns the live reload stream's location of a project route (design updates BX 7, 8):
/// to the wake listener like the rest of `/__pendevo/`, but unbuffered and with a read
/// timeout of an hour, so each event reaches the page at once and an open stream is not
/// cut. Empty when [`has_live_reload`] is false.
///
/// * `project` - the project.
/// * `listen` - the ports, with the wake listener's.
/// * `key` - the proxy key, from [`backend_key`].
///
/// Returns the lines, each ending in a new line, or an empty text.
fn live_stream_lines(project: &Project, listen: &Listen, key: &str) -> String {
    let Some(wake) = listen.wake else {
        return String::new();
    };
    if !has_live_reload(project, listen) {
        return String::new();
    }
    format!(
        "
    # Live reload: the event stream of the open pages.
    location = {stream} {{
{pass}        proxy_buffering off;
        proxy_read_timeout 1h;
    }}
",
        stream = crate::wake::LIVE_STREAM_PATH,
        pass = wake_pass_lines(wake, project, key),
    )
}

/// Returns the `.localhost` twins of a route's names, without repeats: the names a Node route
/// may send as `Host` instead of the one the browser used.
///
/// * `names` - the route's names.
fn twins_of(names: &[String]) -> Vec<String> {
    let mut twins: Vec<String> = Vec::new();
    for name in names {
        if let Some(twin) = crate::domains::localhost_twin(name)
            && !twins.contains(&twin)
        {
            twins.push(twin);
        }
    }
    twins
}

/// Returns the server-level lines that keep a redirect on the address the browser used.
///
/// A `Location` that points at the backend port (the project's Nginx or Apache builds it from
/// its own port), or at a `.localhost` name the route sends as `Host` instead of the browser's
/// name, or at `http://` on the browser's own name and port (Apache never knows the browser
/// used HTTPS), becomes a path, and `absolute_redirect off` keeps that path relative. The
/// browser then stays on the name, port and scheme it used. Redirects to `https://` on the
/// browser's own name, to other sites, and relative ones pass unchanged.
///
/// * `backend_port` - the port the route sends to.
/// * `twins` - the `.localhost` names the route sends as `Host`, if any.
///
/// Returns the lines, each ending in a new line.
fn redirect_lines(backend_port: Port, twins: &[String]) -> String {
    let mut lines = String::from(
        "    # Redirects keep the address the browser used: a Location on the backend port\n    # (or on a .localhost name sent as Host) becomes a path, kept relative.\n    absolute_redirect off;\n",
    );
    lines.push_str(&format!(
        "    proxy_redirect ~^https?://[^/]+:{backend_port}(/.*)?$ $1;\n"
    ));
    for twin in twins {
        let pattern = twin.replace('.', "\\.");
        lines.push_str(&format!(
            "    proxy_redirect ~^https?://{pattern}(:[0-9]+)?(/.*)?$ $2;\n"
        ));
    }
    lines.push_str(
        "    # Apache always writes http:// with the browser's name: keep the browser's scheme.\n    # Known limit: an app that sends https visitors to http on the same name loops.\n    proxy_redirect http://$http_host/ /;\n",
    );
    lines
}

/// Returns the lines that send the `.localhost` twin as the `Host` of every request to a Nuxt
/// project, or an empty string when every name ends in `.localhost`.
///
/// Nuxt's dev server shows its loading page and error page only to `localhost`, `*.localhost`
/// and the names in `devServer.allowedHosts`; on `shop.test` it answers "Forbidden: this host
/// is not allowed" while it starts. `X-Forwarded-Host` keeps the name the browser used, which
/// Nuxt's `useRequestURL()` reads.
///
/// * `names` - the project's domain and aliases with their `.localhost` twins.
///
/// Returns the lines, each ending in a new line.
fn nuxt_host_rewrite(names: &[String]) -> String {
    let mut rewrites = String::new();
    for name in names {
        let Some(twin) = crate::domains::localhost_twin(name) else {
            continue;
        };
        rewrites.push_str(&format!(
            "        if ($host = \"{name}\") {{\n            set $pendevo_host \"{twin}\";\n        }}\n"
        ));
    }
    if rewrites.is_empty() {
        return String::new();
    }
    format!(
        "        # Nuxt shows its loading page only to localhost names: send the .localhost twin.\n        set $pendevo_host $http_host;\n{rewrites}"
    )
}

/// Returns the route for the dev server's own files of a Node project (Next.js hot reload under
/// `/_next` and `/__nextjs`, the Nuxt loading page under `/__nuxt_dev__`), or an empty
/// string when every name ends in `.localhost`.
///
/// Next.js and Nuxt serve these only to `localhost` or `*.localhost`. For a request to one of
/// the project's own names with another suffix, such as `shop.test`, the route sends the
/// `.localhost` twin as the `Host`, and as the `Origin` when the page was opened on such a
/// name. Other origins pass unchanged, so Next.js still blocks other websites.
///
/// * `names` - the project's domain and aliases with their `.localhost` twins.
/// * `backend_port` - the port of the dev server.
/// * `read_timeout` - the proxy read timeout in seconds.
///
/// Returns the `location` block with a leading empty line.
fn dev_resources_location(names: &[String], backend_port: Port, read_timeout: u32) -> String {
    let mut rewrites = String::new();
    for name in names {
        let Some(twin) = crate::domains::localhost_twin(name) else {
            continue;
        };
        rewrites.push_str(&format!(
            "        if ($host = \"{name}\") {{\n            set $pendevo_host \"{twin}\";\n        }}\n"
        ));
        let pattern = name.replace('.', "\\.");
        rewrites.push_str(&format!(
            "        if ($http_origin ~* \"^(https?://){pattern}(:[0-9]+)?$\") {{\n            set $pendevo_origin \"$1{twin}$2\";\n        }}\n"
        ));
    }
    if rewrites.is_empty() {
        return String::new();
    }
    format!(
        "
    # Next.js and Nuxt serve their dev files (hot reload, loading page) only to localhost:
    # a request to one of this project's names sends its .localhost twin here.
    location ~ ^/(_next|__nextjs|__nuxt_dev__) {{
        set $pendevo_host $host;
        set $pendevo_origin $http_origin;
{rewrites}        proxy_pass http://127.0.0.1:{backend_port};
        proxy_http_version 1.1;
        proxy_set_header Host $pendevo_host;
        proxy_set_header Origin $pendevo_origin;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_read_timeout {read_timeout}s;
    }}
"
    )
}

/// A route of PenDevo's own (Adminer) next to the projects' routes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraRoute {
    /// The file name in `sites` without `.conf`, and the label in the file. Project names
    /// cannot take it (`adminer` is reserved).
    pub name: String,
    /// The domain, such as `adminer.localhost`.
    pub domain: String,
    /// The local port the route sends to.
    pub backend_port: Port,
}

/// Generates the route file of an [`ExtraRoute`].
///
/// * `folders` - the proxy folders.
/// * `route` - the route.
/// * `listen` - the ports.
///
/// Returns the file content.
pub fn extra_route_conf(
    folders: &ProxyFolders,
    route: &ExtraRoute,
    listen: &Listen,
) -> Result<String, ConfigError> {
    let port = listen.http;
    let ipv6 = listen.ipv6;
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("project", route.name.clone());
    values.insert("port", port.to_string());
    values.insert("ipv6_listen", ipv6_listen(port, ipv6, ""));
    values.insert(
        "https",
        https_lines(folders, listen, &route.name, "", "    "),
    );
    let names = crate::domains::names_with_twins(std::slice::from_ref(&route.domain));
    values.insert("server_names", names.join(" "));
    values.insert("backend_port", route.backend_port.to_string());
    values.insert("read_timeout", "600".to_owned());
    values.insert("html_dir", slashed(&folders.html()));
    values.insert("dev_resources", String::new());
    values.insert("redirects", redirect_lines(route.backend_port, &[]));
    values.insert("host", "$http_host".to_owned());
    values.insert("host_rewrite", String::new());
    values.insert("origin", String::new());
    values.insert("forwarded_proto", "$scheme".to_owned());
    values.insert("forwarded_host", "$http_host".to_owned());
    values.insert("forwarded_port", "$server_port".to_owned());
    values.insert("share_header", String::new());
    values.insert("share_guard", String::new());
    values.insert("backend_key", String::new());
    values.insert("wake", String::new());
    values.insert("connect_timeout", String::new());
    // Live reload is for the project's own domains only (design updates BX 3).
    values.insert("live_skip", String::new());
    values.insert("live_page", String::new());
    values.insert("live_stream", String::new());
    render("nginx-site.conf", SITE_TEMPLATE, &values)
}

/// The public addresses of a shared project: the tunnel brings visitors to the proxy's HTTP
/// port with one of these names as `Host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareRoute {
    /// The project's name.
    pub project: String,
    /// The public hostnames, such as `calm-river-1234.trycloudflare.com` or `shop.example.com`.
    pub hosts: Vec<String>,
}

/// Returns whether a public hostname is safe to write into the proxy config: lowercase
/// letters, digits, dots and hyphens, with at least one dot.
///
/// * `host` - the hostname.
pub fn is_valid_public_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return false;
    }
    if host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    for character in host.chars() {
        let allowed = character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || character == '.'
            || character == '-';
        if !allowed {
            return false;
        }
    }
    true
}

/// Generates the route of a shared project: its public hostnames to its backend port.
///
/// Visitors come over HTTPS to Cloudflare, so the route sends `X-Forwarded-Proto: https` and
/// port 443; PHP then sees `HTTPS=on` and builds links on the public address. Node projects
/// get the `.localhost` name of the project as `Host` (and as `Origin` for requests from the
/// public page), because Vite, Next.js and Nuxt dev servers answer only names they know, and
/// the same name as `X-Forwarded-Host`, because Next.js refuses a Server Action whose `Origin`
/// differs from it (redirects built from that name become paths). PHP projects keep the
/// public name in `Host` and `X-Forwarded-Host`. Every answer carries `X-PenDevo-Share:
/// <project>`, so the share check (`runtime::share_check`) can tell the project's answers
/// from Cloudflare's error pages. Paths with a dot segment such as `/.env` get 404
/// ([`SHARE_GUARD`]).
///
/// * `folders` - the proxy folders.
/// * `project` - the shared project.
/// * `hosts` - its public hostnames, checked with [`is_valid_public_host`].
/// * `listen` - the ports; only the HTTP port is used.
/// * `backend_key` - from [`backend_key`], sent to PHP projects' web servers.
///
/// Returns the file content.
pub fn share_route_conf(
    folders: &ProxyFolders,
    project: &Project,
    hosts: &[String],
    listen: &Listen,
    backend_key: &str,
) -> Result<String, ConfigError> {
    for host in hosts {
        if !is_valid_public_host(host) {
            return Err(ConfigError::InvalidOption(format!(
                "{host:?} is not a valid public hostname."
            )));
        }
    }
    let port = listen.http;
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("project", format!("{} (shared)", project.name));
    values.insert("port", port.to_string());
    values.insert("ipv6_listen", ipv6_listen(port, listen.ipv6, ""));
    values.insert("https", String::new());
    values.insert("server_names", hosts.join(" "));
    values.insert("backend_port", project.backend_port().to_string());
    values.insert("read_timeout", project.proxy_read_timeout_secs.to_string());
    values.insert("html_dir", slashed(&folders.html()));
    values.insert("dev_resources", String::new());
    values.insert("forwarded_proto", "https".to_owned());
    values.insert("forwarded_port", "443".to_owned());
    values.insert(
        "share_header",
        format!(
            "    # PenDevo's share check knows the project's answers by this header.\n    add_header {} \"{}\" always;\n\n",
            crate::runtime::share_check::SHARE_HEADER,
            project.name
        ),
    );
    values.insert("share_guard", SHARE_GUARD.to_owned());
    // A share never starts a project (roadmap 40.3): a stopped one gives a plain 502.
    values.insert("wake", String::new());
    values.insert("connect_timeout", String::new());
    // Live reload is for the project's own domains only (design updates BX 3).
    values.insert("live_skip", String::new());
    values.insert("live_page", String::new());
    values.insert("live_stream", String::new());
    values.insert("backend_key", backend_key_line(project, backend_key));
    match project.runtime {
        Runtime::Js(_) => {
            let local = crate::domains::localhost_twin(&project.domain)
                .unwrap_or_else(|| project.domain.clone());
            let mut pattern: Vec<String> = Vec::new();
            for host in hosts {
                pattern.push(host.replace('.', "\\."));
            }
            values.insert(
                "redirects",
                redirect_lines(project.backend_port(), std::slice::from_ref(&local)),
            );
            values.insert("host", local.clone());
            // Next.js compares a Server Action's Origin with X-Forwarded-Host: send the twin.
            values.insert("forwarded_host", local.clone());
            values.insert(
                "host_rewrite",
                format!(
                    "        # Dev servers answer only the project's own .localhost name.\n        set $pendevo_origin $http_origin;\n        if ($http_origin ~* \"^https://({})$\") {{\n            set $pendevo_origin \"http://{local}\";\n        }}\n",
                    pattern.join("|")
                ),
            );
            values.insert(
                "origin",
                "        proxy_set_header Origin $pendevo_origin;\n".to_owned(),
            );
        }
        Runtime::Php(_) => {
            values.insert("redirects", redirect_lines(project.backend_port(), &[]));
            values.insert("host", "$http_host".to_owned());
            values.insert("forwarded_host", "$http_host".to_owned());
            values.insert("host_rewrite", String::new());
            values.insert("origin", String::new());
        }
    }
    render("nginx-site.conf", SITE_TEMPLATE, &values)
}

/// Returns the HTTPS lines of a server block: `listen ... ssl` and the certificate files, an
/// empty string while HTTPS is off, or a comment when the certificate files are missing (the
/// route then stays on HTTP so `nginx -t` still passes).
///
/// * `folders` - the proxy folders.
/// * `listen` - the ports.
/// * `name` - the project, route or [`DEFAULT_CERT`].
/// * `flags` - added after the address, such as " default_server".
/// * `indent` - the indent of the server block's lines.
fn https_lines(
    folders: &ProxyFolders,
    listen: &Listen,
    name: &str,
    flags: &str,
    indent: &str,
) -> String {
    let Some(port) = listen.https else {
        return String::new();
    };
    let files = folders.cert_files(name);
    if !files.cert.is_file() || !files.key.is_file() {
        return format!("{indent}# HTTPS: no certificate for {name} yet, so HTTP only.\n");
    }
    let mut lines = format!("{indent}listen 127.0.0.1:{port} ssl{flags};\n");
    if listen.ipv6 {
        lines.push_str(&format!("{indent}listen [::1]:{port} ssl{flags};\n"));
    }
    lines.push_str(&format!(
        "{indent}ssl_certificate \"{}\";\n",
        slashed(&files.cert)
    ));
    lines.push_str(&format!(
        "{indent}ssl_certificate_key \"{}\";\n",
        slashed(&files.key)
    ));
    lines
}

/// Returns the `listen [::1]` line of a server block, or a comment when the proxy listens on
/// 127.0.0.1 only.
///
/// * `port` - the proxy port.
/// * `ipv6` - whether [::1] is used.
/// * `flags` - added after the address, such as " default_server".
fn ipv6_listen(port: Port, ipv6: bool, flags: &str) -> String {
    if ipv6 {
        format!("listen [::1]:{port}{flags};")
    } else {
        "# [::1] is not used: taken by another program or no IPv6.".to_owned()
    }
}

/// Writes every proxy file: `nginx.conf`, one route per project, the built-in pages, and the
/// `logs` and `temp` folders Nginx needs. Route files of projects that no longer exist are
/// deleted. The caller runs `nginx -t` and `nginx -s reload` afterwards.
///
/// * `folders` - the proxy folders.
/// * `nginx_dir` - `bin\nginx\<version>` of the proxy's Nginx.
/// * `listen` - the ports.
/// * `projects` - every project.
/// * `extra` - PenDevo's own routes (Adminer while it runs).
/// * `shares` - the public hostnames of shared projects.
///
/// Returns nothing on success.
pub fn write_proxy_files(
    folders: &ProxyFolders,
    nginx_dir: &Path,
    listen: &Listen,
    projects: &[Project],
    extra: &[ExtraRoute],
    shares: &[ShareRoute],
) -> Result<(), ConfigError> {
    for folder in [
        folders.sites(),
        folders.html(),
        folders.logs.clone(),
        folders.run.clone(),
        folders.temp(),
    ] {
        if let Err(source) = std::fs::create_dir_all(&folder) {
            return Err(ConfigError::Write {
                path: folder,
                source,
            });
        }
    }
    write_file(
        &folders.main_conf(),
        &proxy_conf(folders, nginx_dir, listen)?,
    )?;
    let key = backend_key(folders)?;
    let mut wanted = Vec::new();
    for project in projects {
        let file = folders.site_file(project.name.as_str());
        write_file(&file, &site_conf(folders, project, listen, &key)?)?;
        wanted.push(file);
    }
    for route in extra {
        let file = folders.site_file(&route.name);
        write_file(&file, &extra_route_conf(folders, route, listen)?)?;
        wanted.push(file);
    }
    for share in shares {
        if share.hosts.is_empty() {
            continue;
        }
        let mut shared_project = None;
        for project in projects {
            if project.name.as_str() == share.project {
                shared_project = Some(project);
            }
        }
        let Some(project) = shared_project else {
            continue;
        };
        let file = folders.share_file(&share.project);
        write_file(
            &file,
            &share_route_conf(folders, project, &share.hosts, listen, &key)?,
        )?;
        wanted.push(file);
    }
    if let Ok(entries) = std::fs::read_dir(folders.sites()) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_route = path
                .extension()
                .is_some_and(|extension| extension == "conf");
            if is_route && !wanted.contains(&path) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    write_file(
        &folders.html().join(crate::wake::START_PAGE_FILE),
        crate::wake::START_PAGE,
    )?;
    // The page of PenDevo before roadmap 40.3, replaced by the start page.
    let _ = std::fs::remove_file(folders.html().join("pendevo-stopped.html"));
    write_file(
        &folders.html().join("index.html"),
        &index_page(projects, listen),
    )?;
    Ok(())
}

/// The page of the default server (an unknown domain or plain `http://localhost`): every
/// project with its domain. Live status needs the app and is not part of this static page.
///
/// * `projects` - every project.
/// * `listen` - the ports; links use HTTPS while it is on.
fn index_page(projects: &[Project], listen: &Listen) -> String {
    let (scheme, port, default_port) = match listen.https {
        Some(https) => ("https", https, 443),
        None => ("http", listen.http, 80),
    };
    let port_suffix = if port.0 == default_port {
        String::new()
    } else {
        format!(":{port}")
    };
    let mut rows = String::new();
    for project in projects {
        rows.push_str(&format!(
            "<li><a href=\"{scheme}://{domain}{port_suffix}/\">{domain}</a> · {name}</li>\n",
            domain = html_escape(&project.domain),
            name = html_escape(project.name.as_str()),
        ));
    }
    if rows.is_empty() {
        rows.push_str("<li>No projects yet. Create one in PenDevo.</li>\n");
    }
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>PenDevo projects</title></head>\n<body style=\"font-family: sans-serif; margin: 4em auto; max-width: 36em; color: #222\">\n<h1>PenDevo projects</h1>\n<ul>\n{rows}</ul>\n</body></html>\n"
    )
}

/// Escapes text for HTML.
fn html_escape(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::php_project;
    use crate::project::{JsEngine, JsRuntime, Runtime};
    use crate::services::tests_support::fixture_paths;

    #[test]
    fn proxy_conf_snapshot() {
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let nginx_dir = paths.bin().join("nginx").join("1.30.8");
        insta::assert_snapshot!(
            "proxy_nginx_conf",
            proxy_conf(&folders, &nginx_dir, &Listen::http(Port(80), true)).unwrap()
        );
    }

    #[test]
    fn site_conf_snapshots() {
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let mut php = php_project("joomla-demo", 8081, 9104);
        php.aliases.push("www.joomla-demo.localhost".to_owned());
        insta::assert_snapshot!(
            "proxy_site_php",
            site_conf(
                &folders,
                &php,
                &Listen {
                    wake: Some(Port(49200)),
                    ..Listen::http(Port(80), true)
                },
                "test-key"
            )
            .unwrap()
        );

        let mut node = php_project("shop-next", 1, 2);
        node.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        node.proxy_read_timeout_secs = 600;
        insta::assert_snapshot!(
            "proxy_site_node",
            site_conf(
                &folders,
                &node,
                &Listen::http(Port(8000), false),
                "test-key"
            )
            .unwrap()
        );
        assert_eq!(
            folders.site_file("shop-next"),
            paths
                .data()
                .join("proxy")
                .join("sites")
                .join("shop-next.conf")
        );
    }

    /// Returns what the `$pendevo_start_answer` map of the main template gives for a key,
    /// trying its regular expressions in order, as nginx does.
    ///
    /// * `key` - `page_load/upstream_connect_time/upstream_status`.
    fn start_answer(key: &str) -> String {
        let start = MAIN_TEMPLATE
            .find("$pendevo_start_answer {")
            .expect("the map is in the template");
        let body = &MAIN_TEMPLATE[start..];
        let body = &body[..body.find('}').unwrap()];
        let mut answer = String::new();
        for line in body.lines().skip(1) {
            let line = line.trim().trim_end_matches(';');
            if let Some(value) = line.strip_prefix("default ") {
                answer = value.to_owned();
                continue;
            }
            let Some((pattern, value)) = line.rsplit_once(' ') else {
                continue;
            };
            let pattern = pattern.trim_matches('"').trim_start_matches('~');
            if regex::Regex::new(pattern).unwrap().is_match(key) {
                return value.to_owned();
            }
        }
        answer
    }

    #[test]
    fn only_a_page_load_that_never_connected_gets_the_start_page() {
        // Closed port (502) or the 300 ms connect timeout (504), once or after several tries.
        assert_eq!(start_answer("1/-/502"), "start");
        assert_eq!(start_answer("1/-/504"), "start");
        assert_eq!(start_answer("1/-, -/502, 504"), "start");
        assert_eq!(start_answer("1/-, - : -/502, 502 : 504"), "start");
        assert_eq!(start_answer("1//502"), "start");
        // Not a page load and never connected: the plain 502 of a closed port.
        assert_eq!(start_answer("0/-/502"), "502");
        assert_eq!(start_answer("0/-/504"), "502");
        // Connected, then failed: nginx's own status.
        assert_eq!(start_answer("1/0.000/504"), "504");
        assert_eq!(start_answer("0/0.001/504"), "504");
        assert_eq!(start_answer("1/0.000/502"), "502");
        assert_eq!(start_answer("1/-, 0.000/502, 504"), "504");
    }

    #[test]
    fn only_routes_with_the_start_page_wait_300_ms_for_the_backend() {
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let php = php_project("joomla-demo", 8081, 9104);
        let with_wake = Listen {
            wake: Some(Port(49200)),
            ..Listen::http(Port(80), true)
        };
        let route = site_conf(&folders, &php, &with_wake, "test-key").unwrap();
        assert!(route.contains("        proxy_connect_timeout 300ms;\n    }\n"));
        assert!(route.contains("    error_page 502 504 @pendevo_start;\n"));
        // The exact location wins over the `^~ /__pendevo/` prefix to the wake listener.
        assert!(route.contains("    location = /__pendevo/starting {\n"));
        assert!(route.contains("    location ^~ /__pendevo/ {\n"));
        assert!(route.contains("        add_header X-PenDevo-Fallback \"start page\" always;\n"));
        // The 502 or 504 of a backend that took the connection keeps its status and carries
        // no fallback header.
        assert!(route.contains(
            "        if ($pendevo_start_answer = 504) {\n            return 504;\n        }\n"
        ));
        assert!(
            route.contains(
                "        add_header X-PenDevo-Fallback $pendevo_start_fallback always;\n"
            )
        );
        assert!(!route.contains("$pendevo_page_load"));

        let without = site_conf(&folders, &php, &Listen::http(Port(80), true), "test-key").unwrap();
        assert!(!without.contains("proxy_connect_timeout"));
        assert!(!without.contains("__pendevo"));
        let share = share_route_conf(
            &folders,
            &php,
            &["calm-river-1234.trycloudflare.com".to_owned()],
            &with_wake,
            "test-key",
        )
        .unwrap();
        assert!(!share.contains("proxy_connect_timeout"));
        assert!(!share.contains("__pendevo"));
    }

    #[test]
    fn share_route_snapshots() {
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let php = php_project("joomla-demo", 8081, 9104);
        let hosts = vec!["calm-river-1234.trycloudflare.com".to_owned()];
        insta::assert_snapshot!(
            "proxy_share_php",
            share_route_conf(
                &folders,
                &php,
                &hosts,
                &Listen::http(Port(80), true),
                "test-key"
            )
            .unwrap()
        );

        let mut node = php_project("shop-next", 1, 2);
        node.domain = "shop-next.test".to_owned();
        node.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        let hosts = vec![
            "calm-river-1234.trycloudflare.com".to_owned(),
            "shop-next.example.com".to_owned(),
        ];
        insta::assert_snapshot!(
            "proxy_share_node",
            share_route_conf(
                &folders,
                &node,
                &hosts,
                &Listen::http(Port(80), false),
                "test-key"
            )
            .unwrap()
        );
        assert_eq!(
            folders.share_file("shop-next"),
            paths
                .data()
                .join("proxy")
                .join("sites")
                .join("shop-next.share.conf")
        );
    }

    /// Design updates BX 3, 7: a PHP project with live reload on gets the page script, the
    /// stream location and the Cache-Control rule in its local route while the wake listener
    /// runs; its share route, Adminer's route, a Node.js project and a route without the
    /// wake listener never do.
    #[test]
    fn live_reload_lines_are_only_in_the_local_php_route() {
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let with_wake = Listen {
            wake: Some(Port(49200)),
            ..Listen::http(Port(80), true)
        };
        let mut php = php_project("blog-wp", 8081, 9104);
        php.behaviour.live_reload = true;
        php.behaviour.live_skip_paths = vec!["/wp-admin".to_owned(), "/wp-login.php".to_owned()];
        let route = site_conf(&folders, &php, &with_wake, "test-key").unwrap();
        insta::assert_snapshot!("proxy_site_php_live", route);
        assert!(route.contains("        proxy_set_header Accept-Encoding \"\";\n"));
        assert!(route.contains(
            "    set $pendevo_live_script '<script src=\"/__pendevo/live.js\" defer></script>';\n"
        ));
        assert!(route.contains(
            "    if ($uri ~* \"^(?:/wp-admin(?:/|$)|/wp-login\\.php(?:/|$))\") {\n        set $pendevo_live_script '';\n    }\n"
        ));
        assert!(route.contains("        sub_filter '</head>' '$pendevo_live_script</head>';\n"));
        // The variable is set at the server level, before `location /` uses it.
        assert!(
            route.find("set $pendevo_live_script").unwrap() < route.find("location /").unwrap()
        );
        assert!(route.contains("    location = /__pendevo/live {\n"));
        assert!(route.contains("        proxy_buffering off;\n        proxy_read_timeout 1h;\n"));
        assert!(
            route
                .contains("        add_header Cache-Control $pendevo_live_cache_control always;\n")
        );
        // The script and the Cache-Control rule are in `location /`, before the start page's
        // locations, which keep their own headers.
        let page_start = route.find("    location / {").unwrap();
        let page_end = page_start + route[page_start..].find("\n    }\n").unwrap();
        assert!(route.find("sub_filter").unwrap() > page_start);
        assert!(route.find("sub_filter").unwrap() < page_end);
        assert!(route.find("proxy_hide_header Cache-Control").unwrap() < page_end);
        assert_eq!(route.matches("sub_filter '").count(), 1);

        let mut off = php.clone();
        off.behaviour.live_reload = false;
        let route_off = site_conf(&folders, &off, &with_wake, "test-key").unwrap();
        assert!(!route_off.contains("sub_filter"));
        assert!(!route_off.contains("Accept-Encoding"));
        assert!(!route_off.contains("/__pendevo/live"));
        assert!(!route_off.contains("Cache-Control $pendevo_live_cache_control"));
        assert!(!route_off.contains("$pendevo_live_script"));

        // No paths listed: the script on every page, and no `if`.
        let mut every_page = php.clone();
        every_page.behaviour.live_skip_paths.clear();
        let route_every = site_conf(&folders, &every_page, &with_wake, "test-key").unwrap();
        assert!(route_every.contains("    set $pendevo_live_script '"));
        assert!(!route_every.contains("if ($uri"));
        assert!(route_every.contains("'$pendevo_live_script</head>'"));

        let without_wake =
            site_conf(&folders, &php, &Listen::http(Port(80), true), "test-key").unwrap();
        assert!(!without_wake.contains("sub_filter"));
        assert!(!without_wake.contains("__pendevo"));

        let mut node = php.clone();
        node.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        let node_route = site_conf(&folders, &node, &with_wake, "test-key").unwrap();
        assert!(!node_route.contains("sub_filter"));
        assert!(!node_route.contains("/__pendevo/live"));

        let share = share_route_conf(
            &folders,
            &php,
            &["calm-river-1234.trycloudflare.com".to_owned()],
            &with_wake,
            "test-key",
        )
        .unwrap();
        assert!(!share.contains("sub_filter"));
        assert!(!share.contains("__pendevo"));
        assert!(!share.contains("Accept-Encoding"));
        assert!(!share.contains("$pendevo_live_script"));

        let adminer = ExtraRoute {
            name: "adminer".to_owned(),
            domain: "adminer.localhost".to_owned(),
            backend_port: Port(8082),
        };
        let adminer_route = extra_route_conf(&folders, &adminer, &with_wake).unwrap();
        assert!(!adminer_route.contains("sub_filter"));
        assert!(!adminer_route.contains("__pendevo"));
    }

    /// Design updates BX 12: the paths with no live reload match whole path segments from
    /// the start of the URL path, any case; dots are plain text; an entry that is not a
    /// valid path is never written.
    #[test]
    fn live_skip_paths_match_whole_segments() {
        let paths: Vec<String> = ["/wp-admin", "/wp-login.php", "/admin", "/files/"]
            .iter()
            .map(|path| (*path).to_owned())
            .collect();
        let pattern = live_skip_pattern(&paths).unwrap();
        assert_eq!(
            pattern,
            "^(?:/wp-admin(?:/|$)|/wp-login\\.php(?:/|$)|/admin(?:/|$)|/files(?:/|$))"
        );
        let matcher = regex::RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .build()
            .unwrap();
        for path in [
            "/wp-admin",
            "/wp-admin/",
            "/wp-admin/post.php",
            "/WP-Admin/edit.php",
            "/wp-login.php",
            "/admin",
            "/admin/users",
            "/files",
            "/files/a.html",
        ] {
            assert!(matcher.is_match(path), "{path}");
        }
        for path in [
            "/",
            "/administrator",
            "/administrator/index.php",
            "/wp-adminx",
            "/wp-loginXphp",
            "/wp-login.php5",
            "/blog/wp-admin",
            "/filesx",
            "/index.php",
        ] {
            assert!(!matcher.is_match(path), "{path}");
        }
        let everything = live_skip_pattern(&["/".to_owned()]).unwrap();
        let everything = regex::Regex::new(&everything).unwrap();
        assert!(everything.is_match("/"));
        assert!(everything.is_match("/index.php"));

        // Every page when the list is empty; a bad entry is left out, never written.
        assert_eq!(live_skip_pattern(&[]), None);
        let bad = vec![
            "/x\"; return 200 \"".to_owned(),
            "admin".to_owned(),
            "/a}".to_owned(),
        ];
        assert_eq!(live_skip_pattern(&bad), None);
        let mut mixed = bad;
        mixed.push("/administrator".to_owned());
        assert_eq!(
            live_skip_pattern(&mixed).as_deref(),
            Some("^(?:/administrator(?:/|$))")
        );
    }

    /// The `$pendevo_live_cache_control` map of the main template: `.css` and `.js` (any
    /// case, the query is not part of `$uri`) get `no-cache`; every other path keeps the
    /// backend's own header.
    #[test]
    fn live_reload_asks_again_only_for_css_and_js() {
        let start = MAIN_TEMPLATE
            .find("map $uri $pendevo_live_cache_control {")
            .expect("the map is in the template");
        let body = &MAIN_TEMPLATE[start..];
        let body = &body[..body.find('}').unwrap()];
        assert!(body.contains("default $upstream_http_cache_control;"));
        let line = body
            .lines()
            .find(|line| line.contains("\"no-cache\""))
            .unwrap();
        let pattern = line.trim().split('"').nth(1).unwrap();
        let pattern = pattern.strip_prefix("~*").unwrap();
        let pattern = regex::RegexBuilder::new(pattern)
            .case_insensitive(true)
            .build()
            .unwrap();
        for path in [
            "/wp-content/themes/x/style.css",
            "/media/templates/site/cassiopeia/js/template.JS",
            "/a.min.css",
        ] {
            assert!(pattern.is_match(path), "{path}");
        }
        for path in [
            "/",
            "/index.php",
            "/style.css.map",
            "/img/logo.png",
            "/json",
        ] {
            assert!(!pattern.is_match(path), "{path}");
        }
    }

    #[test]
    fn public_hostnames_are_checked_before_they_are_written() {
        assert!(is_valid_public_host("calm-river-1234.trycloudflare.com"));
        assert!(is_valid_public_host("shop.example.com"));
        for bad in [
            "",
            "localhost",
            "Shop.example.com",
            "shop.example.com;",
            "shop example.com",
            ".example.com",
            "shop..example.com",
            "shop.example.com.",
            "shop.example.com\n",
        ] {
            assert!(!is_valid_public_host(bad), "{bad:?}");
        }
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let php = php_project("shop", 8080, 9100);
        let bad = vec!["evil.com; include x".to_owned()];
        assert!(
            share_route_conf(
                &folders,
                &php,
                &bad,
                &Listen::http(Port(80), false),
                "test-key"
            )
            .is_err()
        );
    }

    #[test]
    fn a_nuxt_route_on_another_suffix_sends_the_localhost_host_to_every_page() {
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let mut nuxt = php_project("shop-nuxt", 1, 2);
        nuxt.template = Template::Nuxt;
        nuxt.domain = "shop-nuxt.test".to_owned();
        nuxt.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        let conf = site_conf(&folders, &nuxt, &Listen::http(Port(80), false), "test-key").unwrap();
        let page_route = &conf[conf.find("location / {").unwrap()..];
        assert!(page_route.contains(
            "        set $pendevo_host $http_host;\n        if ($host = \"shop-nuxt.test\") {\n            set $pendevo_host \"shop-nuxt.localhost\";\n        }\n        proxy_pass http://127.0.0.1:3000;"
        ));
        assert!(page_route.contains("proxy_set_header Host $pendevo_host;"));
        assert!(page_route.contains("proxy_set_header X-Forwarded-Host $http_host;"));

        // On .localhost, and for other templates, the page route keeps the browser's Host.
        nuxt.domain = "shop-nuxt.localhost".to_owned();
        let conf = site_conf(&folders, &nuxt, &Listen::http(Port(80), false), "test-key").unwrap();
        assert!(conf.contains("    location / {\n        proxy_pass"));
        assert!(conf.contains("proxy_set_header Host $http_host;"));
        nuxt.domain = "shop-nuxt.test".to_owned();
        nuxt.template = Template::Vite;
        let conf = site_conf(&folders, &nuxt, &Listen::http(Port(80), false), "test-key").unwrap();
        let page_route = &conf[conf.find("location / {").unwrap()..];
        assert!(page_route.contains("proxy_set_header Host $http_host;"));
    }

    #[test]
    fn a_node_route_on_another_suffix_sends_the_localhost_origin_to_dev_files() {
        let paths = fixture_paths();
        let folders = ProxyFolders::of(&paths);
        let mut node = php_project("shop-next", 1, 2);
        node.domain = "shop-next.test".to_owned();
        node.aliases.push("www.shop-next.test".to_owned());
        node.runtime = Runtime::Js(JsRuntime {
            engine: JsEngine::Node,
            version: "24.22.3".to_owned(),
            app_port: Port(3000),
        });
        let conf = site_conf(&folders, &node, &Listen::http(Port(80), false), "test-key").unwrap();
        assert!(conf.contains("location ~ ^/(_next|__nextjs|__nuxt_dev__) {"));
        assert!(conf.contains(
            "if ($host = \"shop-next.test\") {\n            set $pendevo_host \"shop-next.localhost\";"
        ));
        assert!(conf.contains("proxy_set_header Host $pendevo_host;"));
        assert!(conf.contains(
            "if ($http_origin ~* \"^(https?://)shop-next\\.test(:[0-9]+)?$\") {\n            set $pendevo_origin \"$1shop-next.localhost$2\";"
        ));
        assert!(conf.contains("$1www.shop-next.localhost$2"));
        assert!(conf.contains("proxy_set_header Origin $pendevo_origin;"));

        // A PHP project and a Node project on .localhost get no such route.
        let mut php = php_project("blog", 8081, 9104);
        php.domain = "blog.test".to_owned();
        let php_conf =
            site_conf(&folders, &php, &Listen::http(Port(80), false), "test-key").unwrap();
        assert!(!php_conf.contains("_next"));
        node.domain = "shop-next.localhost".to_owned();
        node.aliases.clear();
        let local_conf =
            site_conf(&folders, &node, &Listen::http(Port(80), false), "test-key").unwrap();
        assert!(!local_conf.contains("_next"));
    }

    #[test]
    fn write_keeps_routes_in_step_with_the_projects() {
        let root = std::env::temp_dir().join(format!("pendevo-proxy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let folders = ProxyFolders::of(&paths);
        std::fs::create_dir_all(folders.sites()).unwrap();
        std::fs::write(folders.site_file("deleted-project"), "server {}").unwrap();
        let projects = vec![
            php_project("shop", 8080, 9100),
            php_project("blog", 8081, 9104),
        ];
        let adminer = ExtraRoute {
            name: "adminer".to_owned(),
            domain: "adminer.localhost".to_owned(),
            backend_port: Port(49152),
        };
        write_proxy_files(
            &folders,
            &paths.bin(),
            &Listen::http(Port(80), true),
            &projects,
            std::slice::from_ref(&adminer),
            &[ShareRoute {
                project: "shop".to_owned(),
                hosts: vec!["calm-river-1234.trycloudflare.com".to_owned()],
            }],
        )
        .unwrap();
        let shared = std::fs::read_to_string(folders.share_file("shop")).unwrap();
        assert!(
            shared.contains("server_name calm-river-1234.trycloudflare.com;"),
            "{shared}"
        );
        let route = std::fs::read_to_string(folders.site_file("adminer")).unwrap();
        assert!(route.contains("server_name adminer.localhost;"), "{route}");
        let on_test = ExtraRoute {
            domain: "adminer.test".to_owned(),
            ..adminer
        };
        let test_route =
            extra_route_conf(&folders, &on_test, &Listen::http(Port(80), false)).unwrap();
        assert!(
            test_route.contains("server_name adminer.test adminer.localhost;"),
            "{test_route}"
        );
        assert!(
            route.contains("proxy_pass http://127.0.0.1:49152;"),
            "{route}"
        );
        write_proxy_files(
            &folders,
            &paths.bin(),
            &Listen::http(Port(80), true),
            &projects,
            &[],
            &[],
        )
        .unwrap();
        assert!(!folders.site_file("adminer").exists());
        assert!(!folders.share_file("shop").exists(), "the share route goes");
        assert!(folders.site_file("shop").is_file());
        assert!(folders.site_file("blog").is_file());
        assert!(!folders.site_file("deleted-project").exists());
        assert!(folders.html().join("pendevo-start.html").is_file());
        let index = std::fs::read_to_string(folders.html().join("index.html")).unwrap();
        assert!(index.contains("http://shop.localhost/"), "{index}");
        assert!(index.contains("blog.localhost"));
        assert!(folders.temp().is_dir());
        assert!(folders.logs.is_dir());
        assert!(!folders.config.join("logs").exists());
        assert!(!folders.config.join("temp").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn https_routes_use_the_project_certificate_when_it_exists() {
        let root = std::env::temp_dir().join(format!("pendevo-proxy-https-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::at(&root);
        let folders = ProxyFolders::of(&paths);
        let listen = Listen {
            http: Port(80),
            https: Some(Port(443)),
            ipv6: true,
            wake: None,
        };
        let shop = php_project("shop", 8080, 9100);

        // No certificate yet: HTTP only, with a comment, so nginx -t still passes.
        let conf = site_conf(&folders, &shop, &listen, "test-key").unwrap();
        assert!(!conf.contains("ssl"), "{conf}");
        assert!(
            conf.contains("# HTTPS: no certificate for shop yet"),
            "{conf}"
        );

        let files = folders.cert_files("shop");
        std::fs::create_dir_all(folders.certs()).unwrap();
        std::fs::write(&files.cert, "cert").unwrap();
        std::fs::write(&files.key, "key").unwrap();
        let conf = site_conf(&folders, &shop, &listen, "test-key").unwrap();
        assert!(conf.contains("    listen 127.0.0.1:80;\n"), "{conf}");
        assert!(conf.contains("    listen 127.0.0.1:443 ssl;\n"), "{conf}");
        assert!(conf.contains("    listen [::1]:443 ssl;\n"), "{conf}");
        assert!(conf.contains(&format!("ssl_certificate \"{}\";", slashed(&files.cert))));
        assert!(conf.contains(&format!("ssl_certificate_key \"{}\";", slashed(&files.key))));
        assert!(conf.contains("proxy_set_header X-Forwarded-Proto $scheme;"));

        // The default server gets the default certificate and the index links use HTTPS.
        let default = folders.cert_files(DEFAULT_CERT);
        std::fs::write(&default.cert, "cert").unwrap();
        std::fs::write(&default.key, "key").unwrap();
        let main = proxy_conf(&folders, &paths.bin(), &listen).unwrap();
        assert!(
            main.contains("listen 127.0.0.1:443 ssl default_server;"),
            "{main}"
        );
        assert!(
            index_page(std::slice::from_ref(&shop), &listen).contains("https://shop.localhost/")
        );
        let other_port = Listen {
            https: Some(Port(8443)),
            ..listen
        };
        assert!(
            index_page(std::slice::from_ref(&shop), &other_port)
                .contains("https://shop.localhost:8443/")
        );

        // HTTPS off: nothing about it.
        let plain = site_conf(&folders, &shop, &Listen::http(Port(80), true), "test-key").unwrap();
        assert!(
            !plain.contains("443") && !plain.contains("HTTPS"),
            "{plain}"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
