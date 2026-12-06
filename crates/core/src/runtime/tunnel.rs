//! Sharing a project through a Cloudflare tunnel (`cloudflared`, milestone 14).
//!
//! A quick tunnel needs no account: cloudflared asks Cloudflare for a random
//! `https://<words>.trycloudflare.com` address, prints it in its log and sends every request
//! for it to the Web proxy's HTTP port with the visitor's `Host`. The proxy then routes that
//! name to the project (see `services::proxy::share_route_conf`).

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::paths::Paths;
use crate::ports::Port;
use crate::process::state::StateKind;
use crate::process::supervisor::{Service, ServiceSpec};
use crate::runtime::env::Environment;
use crate::runtime::project::arguments;

/// How long a quick tunnel may take to print its address.
pub const QUICK_ADDRESS_TIMEOUT: Duration = Duration::from_secs(45);

/// Returns the log file of a project's tunnel: `<data>\logs\share\<project>.log`.
///
/// * `paths` - the app folders.
/// * `project` - the project name.
pub fn share_log(paths: &Paths, project: &str) -> PathBuf {
    paths.share_logs().join(format!("{project}.log"))
}

/// Returns the home folder cloudflared runs with, so it never reads a `config.yml` or
/// certificate the user keeps in `%USERPROFILE%\.cloudflared`.
///
/// * `paths` - the app folders.
pub fn cloudflared_home(paths: &Paths) -> PathBuf {
    paths.cloudflared().join("home")
}

/// Builds the service that runs a quick tunnel for one project.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe` of the build to use.
/// * `project` - the project name, for the service name and the log.
/// * `proxy_port` - the Web proxy's HTTP port the tunnel sends requests to.
///
/// Returns the service description.
pub fn quick_tunnel_spec(
    paths: &Paths,
    program: &Path,
    project: &str,
    proxy_port: Port,
) -> ServiceSpec {
    let home = cloudflared_home(paths);
    let mut environment = Environment::from_system();
    environment.set("USERPROFILE", home.clone());
    environment.set("HOME", home.clone());
    let origin = format!("http://127.0.0.1:{proxy_port}");
    ServiceSpec {
        name: format!("Share tunnel ({project})"),
        program: program.to_path_buf(),
        command_line: arguments(&["tunnel", "--no-autoupdate", "--url", origin.as_str()]),
        working_dir: home,
        environment: environment.to_list(),
        log_file: share_log(paths, project),
        ports: Vec::new(),
        ipv6_optional: false,
        ready_port: None,
        start_timeout: Duration::from_secs(10),
        auto_restart: false,
        slow_start: false,
        graceful_stop: None,
        terminal: None,
    }
}

/// Finds the address of a quick tunnel in cloudflared's output.
///
/// * `text` - the log text.
///
/// Returns the address without a trailing slash, such as
/// `https://calm-river-1234.trycloudflare.com`, or `None` while it has not been printed.
pub fn find_quick_address(text: &str) -> Option<String> {
    let suffix = ".trycloudflare.com";
    let mut rest = text;
    while let Some(start) = rest.find("https://") {
        let after = &rest[start + "https://".len()..];
        let mut host = String::new();
        for character in after.chars() {
            let allowed = character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '-'
                || character == '.';
            if !allowed {
                break;
            }
            host.push(character);
        }
        let name = host.strip_suffix(suffix).unwrap_or_default();
        // "api.trycloudflare.com" is the service cloudflared asks, not a tunnel address.
        if !name.is_empty() && !name.contains('.') && name != "api" {
            return Some(format!("https://{host}"));
        }
        rest = after;
    }
    None
}

/// Returns the size of a log file now, so only what is written after it is read.
///
/// * `log` - the log file.
pub fn log_length(log: &Path) -> u64 {
    match std::fs::metadata(log) {
        Ok(metadata) => metadata.len(),
        Err(_) => 0,
    }
}

/// Waits until a started quick tunnel prints its address.
///
/// * `service` - the tunnel's service.
/// * `log` - its log file.
/// * `from` - where the log ended before the start.
/// * `timeout` - how long to wait.
///
/// Returns the address, or why there is none: the tunnel stopped, or it took too long.
pub fn wait_for_quick_address(
    service: &Arc<Service>,
    log: &Path,
    from: u64,
    timeout: Duration,
) -> Result<String, String> {
    let started = Instant::now();
    loop {
        let text = read_from(log, from);
        if let Some(address) = find_quick_address(&text) {
            return Ok(address);
        }
        let kind = service.status().state.kind();
        if kind == StateKind::Stopped || kind == StateKind::Crashed {
            return Err(failure_reason(&text));
        }
        if started.elapsed() >= timeout {
            let _ = service.stop();
            return Err(format!(
                "Cloudflare gave no address within {} seconds. {}",
                timeout.as_secs(),
                failure_reason(&text)
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Reads a log file from an offset; an unreadable file reads as empty.
///
/// * `log` - the file.
/// * `from` - the offset.
pub fn read_from(log: &Path, from: u64) -> String {
    let Ok(mut file) = std::fs::File::open(log) else {
        return String::new();
    };
    if file.seek(SeekFrom::Start(from)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Picks the line that says why a tunnel failed: the last error cloudflared logged.
///
/// * `text` - the log text since the start.
fn failure_reason(text: &str) -> String {
    if text.contains("status 429") {
        return "Cloudflare is limiting new quick tunnels from this network (429 Too Many Requests). Wait a few minutes and share again.".to_owned();
    }
    let mut last_error = None;
    for line in text.lines() {
        if line.contains(" ERR ") || line.contains("error=") || line.contains("failed") {
            last_error = Some(line.trim());
        }
    }
    match last_error {
        Some(line) => format!("cloudflared said: {line}"),
        None => "See the share log for details.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quick_address_is_read_from_the_banner() {
        let log = "2026-12-02T09:40:01Z INF Requesting new quick Tunnel on trycloudflare.com...\n\
            2026-12-02T09:40:03Z INF +--------------------------------------------------------+\n\
            2026-12-02T09:40:03Z INF |  Your quick Tunnel has been created! Visit it at:     |\n\
            2026-12-02T09:40:03Z INF |  https://calm-river-pick-1234.trycloudflare.com       |\n";
        assert_eq!(
            find_quick_address(log).as_deref(),
            Some("https://calm-river-pick-1234.trycloudflare.com")
        );
        assert_eq!(
            find_quick_address(
                "INF Requesting new quick Tunnel on https://api.trycloudflare.com/tunnel"
            ),
            None
        );
        assert_eq!(find_quick_address("https://example.com"), None);
        assert_eq!(find_quick_address(""), None);
    }

    #[test]
    fn the_failure_reason_is_the_last_error() {
        let log = "INF Starting\nERR failed to unmarshal quick Tunnel: invalid character\nINF bye";
        assert_eq!(
            failure_reason(log),
            "cloudflared said: ERR failed to unmarshal quick Tunnel: invalid character"
        );
        let limited = "ERR Error unmarshaling QuickTunnel response: quick tunnel provisioning failed with status 429: [10000] Tunnelstore request failed";
        assert!(failure_reason(limited).starts_with("Cloudflare is limiting new quick tunnels"));
        assert_eq!(failure_reason("INF fine"), "See the share log for details.");
    }

    #[test]
    fn the_tunnel_runs_with_its_own_home_and_log() {
        let paths = Paths::at(Path::new("D:\\PenDevo"));
        let spec = quick_tunnel_spec(
            &paths,
            Path::new("D:\\PenDevo\\data\\bin\\cloudflared\\x\\cloudflared.exe"),
            "shop",
            Port(80),
        );
        assert_eq!(spec.log_file, paths.share_logs().join("shop.log"));
        assert_eq!(spec.working_dir, paths.cloudflared().join("home"));
        let home = spec
            .environment
            .iter()
            .find(|(name, _)| name == "USERPROFILE")
            .map(|(_, value)| value.clone());
        assert_eq!(
            home,
            Some(paths.cloudflared().join("home").into_os_string())
        );
        assert!(spec.ready_port.is_none() && !spec.auto_restart);
    }
}
