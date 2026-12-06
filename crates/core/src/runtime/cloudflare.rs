//! The named tunnel on the user's Cloudflare account (milestone 14).
//!
//! Settings › Sharing › Connect Cloudflare runs `cloudflared tunnel login`; the user picks a
//! domain in the browser and cloudflared saves a certificate for it. PenDevo then creates one
//! tunnel, `pendevo-<computer>`, and keeps its files in `<data>\cloudflared\`. Each project
//! shared on the domain gets a DNS route to the tunnel and an ingress rule; one
//! `cloudflared tunnel run` serves them all and sends every request to the Web proxy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::paths::Paths;
use crate::ports::Port;
use crate::process::state::StateKind;
use crate::process::supervisor::{Service, ServiceSpec};
use crate::runtime::env::Environment;
use crate::runtime::oneshot::{self, OneShot, OneShotError};
use crate::runtime::project::arguments;
use crate::runtime::tunnel::{cloudflared_home, log_length, read_from};

/// How long the user has to log in and pick a domain in the browser.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);

/// How long the tunnel may take to connect to Cloudflare after a start.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(45);

/// How long one cloudflared command (create, route, delete) may run.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(90);

/// What PenDevo keeps about the connected account, in `<data>\cloudflared\account.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The tunnel's name, `pendevo-<computer>`.
    pub tunnel_name: String,
    /// The tunnel's id (a UUID).
    pub tunnel_id: String,
    /// The domain picked at login, such as `example.com`; `None` when Cloudflare did not say
    /// and the user has not typed it yet.
    #[serde(default)]
    pub domain: Option<String>,
    /// The hostname each project was last shared at, by project name.
    #[serde(default)]
    pub hostnames: BTreeMap<String, String>,
}

/// Returns PenDevo's account file: `<data>\cloudflared\account.json`.
///
/// * `paths` - the app folders.
pub fn account_file(paths: &Paths) -> PathBuf {
    paths.cloudflared().join("account.json")
}

/// Returns the certificate `cloudflared tunnel login` saves for the picked domain.
///
/// * `paths` - the app folders.
pub fn cert_file(paths: &Paths) -> PathBuf {
    cloudflared_home(paths)
        .join(".cloudflared")
        .join("cert.pem")
}

/// Returns the tunnel's credentials file: `<data>\cloudflared\tunnel.json`.
///
/// * `paths` - the app folders.
pub fn credentials_file(paths: &Paths) -> PathBuf {
    paths.cloudflared().join("tunnel.json")
}

/// Returns the tunnel's ingress config: `<data>\cloudflared\config.yml`.
///
/// * `paths` - the app folders.
pub fn config_file(paths: &Paths) -> PathBuf {
    paths.cloudflared().join("config.yml")
}

/// Returns the log of the login and of the one-off cloudflared commands.
///
/// * `paths` - the app folders.
pub fn account_log(paths: &Paths) -> PathBuf {
    paths.share_logs().join("cloudflare-account.log")
}

/// Returns the log of the named tunnel's runner.
///
/// * `paths` - the app folders.
pub fn runner_log(paths: &Paths) -> PathBuf {
    paths.share_logs().join("named-tunnel.log")
}

/// Loads the connected account; `None` when Cloudflare is not connected or a file is missing.
///
/// * `paths` - the app folders.
pub fn load_account(paths: &Paths) -> Option<Account> {
    if !cert_file(paths).is_file() || !credentials_file(paths).is_file() {
        return None;
    }
    let text = std::fs::read_to_string(account_file(paths)).ok()?;
    let account: Account = serde_json::from_str(&text).ok()?;
    if account.tunnel_id.is_empty() {
        return None;
    }
    Some(account)
}

/// Saves the account file.
///
/// * `paths` - the app folders.
/// * `account` - what to save.
///
/// Returns why it could not be written.
pub fn save_account(paths: &Paths, account: &Account) -> Result<(), String> {
    let file = account_file(paths);
    let text = match serde_json::to_string_pretty(account) {
        Ok(text) => text,
        Err(error) => return Err(error.to_string()),
    };
    if let Some(folder) = file.parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        return Err(format!("Cannot create {}: {error}", folder.display()));
    }
    match std::fs::write(&file, text) {
        Ok(()) => Ok(()),
        Err(error) => Err(format!("Cannot write {}: {error}", file.display())),
    }
}

/// Deletes the certificate, the tunnel credentials, the config and the account file.
///
/// * `paths` - the app folders.
pub fn forget_account(paths: &Paths) {
    for file in [
        cert_file(paths),
        credentials_file(paths),
        config_file(paths),
        account_file(paths),
    ] {
        let _ = std::fs::remove_file(file);
    }
}

/// Returns the tunnel name for a computer: `pendevo-<computer>` in lowercase letters, digits
/// and dashes.
///
/// * `computer` - the computer's name, such as `DESKTOP-AB12`.
pub fn tunnel_name(computer: &str) -> String {
    let mut name = String::from("pendevo");
    let mut part = String::new();
    for character in computer.chars() {
        if character.is_ascii_alphanumeric() {
            part.push(character.to_ascii_lowercase());
        } else if !part.ends_with('-') && !part.is_empty() {
            part.push('-');
        }
    }
    let part = part.trim_end_matches('-');
    if !part.is_empty() {
        name.push('-');
        name.push_str(part);
    }
    name
}

/// Returns this computer's name from `COMPUTERNAME`, or "pc".
pub fn computer_name() -> String {
    match std::env::var("COMPUTERNAME") {
        Ok(name) if !name.trim().is_empty() => name,
        _ => "pc".to_owned(),
    }
}

/// Returns the environment cloudflared runs with: PenDevo's home for it, and a PATH without
/// `cmd.exe`, so the login cannot start a browser inside its job (the job would close that
/// browser when the login ends). PenDevo opens the login page itself.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
fn environment(paths: &Paths, program: &Path) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let home = cloudflared_home(paths);
    let mut environment = Environment::from_system();
    environment.set("USERPROFILE", home.clone());
    environment.set("HOME", home);
    let folder = match program.parent() {
        Some(folder) => folder.to_path_buf(),
        None => PathBuf::new(),
    };
    environment.set("PATH", folder);
    environment.to_list()
}

/// Builds the service that runs `cloudflared tunnel login`.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
pub fn login_spec(paths: &Paths, program: &Path) -> ServiceSpec {
    ServiceSpec {
        name: "Cloudflare login".to_owned(),
        program: program.to_path_buf(),
        command_line: arguments(&["tunnel", "login"]),
        working_dir: cloudflared_home(paths),
        environment: environment(paths, program),
        log_file: account_log(paths),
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

/// Finds the login page cloudflared asks the user to open.
///
/// * `text` - the login's output.
///
/// Returns the address, such as `https://dash.cloudflare.com/argotunnel?aud=&callback=...`.
pub fn find_login_url(text: &str) -> Option<String> {
    let start = text.find("https://dash.cloudflare.com/argotunnel")?;
    let rest = &text[start..];
    let mut url = String::new();
    for character in rest.chars() {
        if character.is_whitespace() {
            break;
        }
        url.push(character);
    }
    Some(url)
}

/// What the login certificate holds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CertToken {
    #[serde(rename = "zoneID")]
    pub zone_id: String,
    #[serde(rename = "accountID")]
    pub account_id: String,
    #[serde(rename = "apiToken")]
    pub api_token: String,
}

/// Reads the token inside the login certificate (`ARGO TUNNEL TOKEN` block).
///
/// * `text` - the content of `cert.pem`.
pub fn read_cert_token(text: &str) -> Option<CertToken> {
    for block in pem::parse_many(text).ok()? {
        if block.tag() == "ARGO TUNNEL TOKEN"
            && let Ok(token) = serde_json::from_slice::<CertToken>(block.contents())
        {
            return Some(token);
        }
    }
    None
}

/// Asks Cloudflare for the name of the zone the login was for.
///
/// * `token` - the token from the certificate.
///
/// Returns the domain, such as `example.com`, or why it is not known.
pub fn zone_name(token: &CertToken) -> Result<String, String> {
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(concat!("PenDevo/", env!("CARGO_PKG_VERSION")))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let url = format!(
        "https://api.cloudflare.com/client/v4/zones/{}",
        token.zone_id
    );
    let response = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {}", token.api_token))
        .call();
    let mut response = match response {
        Ok(response) => response,
        Err(error) => return Err(error.to_string()),
    };
    let status = response.status().as_u16();
    let text = match response.body_mut().read_to_string() {
        Ok(text) => text,
        Err(error) => return Err(error.to_string()),
    };
    if status != 200 {
        return Err(format!("Cloudflare answered {status}"));
    }
    parse_zone_name(&text).ok_or_else(|| "Cloudflare sent no zone name".to_owned())
}

/// Reads `result.name` from Cloudflare's zone answer.
///
/// * `text` - the JSON answer.
fn parse_zone_name(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let name = value.get("result")?.get("name")?.as_str()?;
    Some(name.to_owned())
}

/// Runs one cloudflared command to its end.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
/// * `list` - the arguments.
/// * `cancel` - set to `true` to stop the command early.
///
/// Returns the exit code and what the command printed.
fn run_command(
    paths: &Paths,
    program: &Path,
    list: &[&str],
    cancel: Option<&AtomicBool>,
) -> Result<(u32, String), OneShotError> {
    let log = account_log(paths);
    let from = log_length(&log);
    let command = OneShot {
        program: program.to_path_buf(),
        command_line: arguments(list),
        working_dir: cloudflared_home(paths),
        environment: environment(paths, program),
        log_file: log.clone(),
        timeout: COMMAND_TIMEOUT,
    };
    let code = oneshot::run(&command, cancel)?;
    Ok((code, read_from(&log, from)))
}

/// Returns the last line of a command's output, for an error message.
///
/// * `output` - what the command printed.
fn last_line(output: &str) -> String {
    let mut last = "";
    for line in output.lines() {
        if !line.trim().is_empty() {
            last = line.trim();
        }
    }
    last.to_owned()
}

/// PenDevo's tunnel after [`ensure_tunnel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeTunnel {
    /// The tunnel's id (a UUID).
    pub id: String,
    /// This call created it; `false` when it was left by an earlier connect.
    pub created: bool,
}

/// Why [`ensure_tunnel`] has no tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelError {
    /// Cancel stopped cloudflared. `created` is the id of a tunnel the stopped command had
    /// already created (its credentials file was written), so it can be deleted again.
    Cancelled {
        created: Option<String>,
    },
    Failed(String),
}

/// Creates PenDevo's tunnel, or fetches the credentials of the one it created before.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
/// * `name` - the tunnel name.
/// * `cancel` - set to `true` to stop cloudflared early.
pub fn ensure_tunnel(
    paths: &Paths,
    program: &Path,
    name: &str,
    cancel: &AtomicBool,
) -> Result<MadeTunnel, TunnelError> {
    let credentials = credentials_file(paths);
    let credentials_text = credentials.display().to_string();
    let created = run_command(
        paths,
        program,
        &[
            "tunnel",
            "create",
            "--credentials-file",
            &credentials_text,
            name,
        ],
        Some(cancel),
    );
    let (code, output) = match created {
        Ok(answer) => answer,
        Err(OneShotError::Cancelled) => {
            return Err(TunnelError::Cancelled {
                created: written_tunnel(paths),
            });
        }
        Err(error) => return Err(TunnelError::Failed(error.to_string())),
    };
    let mut made_now = true;
    if code != 0 {
        if !output.contains("already exists") {
            return Err(TunnelError::Failed(format!(
                "cloudflared could not create the tunnel {name}: {}",
                last_line(&output)
            )));
        }
        // Created on an earlier connect: fetch its credentials again.
        made_now = false;
        let fetched = run_command(
            paths,
            program,
            &["tunnel", "token", "--cred-file", &credentials_text, name],
            Some(cancel),
        );
        let (code, output) = match fetched {
            Ok(answer) => answer,
            Err(OneShotError::Cancelled) => {
                // The tunnel was there before: only its fetched credentials go.
                let _ = std::fs::remove_file(&credentials);
                return Err(TunnelError::Cancelled { created: None });
            }
            Err(error) => return Err(TunnelError::Failed(error.to_string())),
        };
        if code != 0 {
            return Err(TunnelError::Failed(format!(
                "cloudflared could not read the tunnel {name}: {}",
                last_line(&output)
            )));
        }
    }
    let text = match std::fs::read_to_string(&credentials) {
        Ok(text) => text,
        Err(error) => {
            return Err(TunnelError::Failed(format!(
                "Cannot read {}: {error}",
                credentials.display()
            )));
        }
    };
    match tunnel_id_of(&text) {
        Some(id) => Ok(MadeTunnel {
            id,
            created: made_now,
        }),
        None => Err(TunnelError::Failed(format!(
            "{} has no tunnel id",
            credentials.display()
        ))),
    }
}

/// Returns the id in the tunnel's credentials file, when cloudflared has written it.
///
/// * `paths` - the app folders.
pub fn written_tunnel(paths: &Paths) -> Option<String> {
    let text = std::fs::read_to_string(credentials_file(paths)).ok()?;
    tunnel_id_of(&text)
}

/// Reads `TunnelID` from a credentials file.
///
/// * `text` - the file's JSON.
fn tunnel_id_of(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let id = value.get("TunnelID")?.as_str()?;
    Some(id.to_owned())
}

/// Points a hostname at the tunnel with a CNAME record. A record that already points there is
/// fine; a record that points elsewhere is left alone and reported.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
/// * `tunnel_id` - the tunnel.
/// * `hostname` - the public hostname.
/// * `cancel` - set to `true` to stop cloudflared early (Stop sharing while it runs).
pub fn route_dns(
    paths: &Paths,
    program: &Path,
    tunnel_id: &str,
    hostname: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let routed = run_command(
        paths,
        program,
        &["tunnel", "route", "dns", tunnel_id, hostname],
        Some(cancel),
    );
    let (code, output) = match routed {
        Ok(answer) => answer,
        Err(error) => return Err(error.to_string()),
    };
    if code == 0 {
        return Ok(());
    }
    if output.contains("already exists") {
        return Err(format!(
            "{hostname} already has a DNS record in Cloudflare that points elsewhere. Pick another hostname, or delete that record in the Cloudflare dashboard."
        ));
    }
    Err(format!(
        "cloudflared could not add the DNS record for {hostname}: {}",
        last_line(&output)
    ))
}

/// Writes the ingress config: each shared hostname goes to the Web proxy, anything else gets
/// a 404 from cloudflared.
///
/// * `tunnel_id` - the tunnel.
/// * `credentials` - the credentials file.
/// * `hosts` - the shared hostnames.
/// * `proxy_port` - the Web proxy's HTTP port.
pub fn ingress_config(
    tunnel_id: &str,
    credentials: &Path,
    hosts: &[String],
    proxy_port: Port,
) -> String {
    let mut text = String::new();
    text.push_str("# Written by PenDevo; changes are overwritten when a share starts or stops.\n");
    text.push_str(&format!("tunnel: {tunnel_id}\n"));
    text.push_str(&format!("credentials-file: '{}'\n", credentials.display()));
    text.push_str("ingress:\n");
    for host in hosts {
        text.push_str(&format!("  - hostname: {host}\n"));
        text.push_str(&format!("    service: http://127.0.0.1:{proxy_port}\n"));
    }
    text.push_str("  - service: http_status:404\n");
    text
}

/// Builds the service that runs the named tunnel with the config file.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
/// * `tunnel_id` - the tunnel.
pub fn runner_spec(paths: &Paths, program: &Path, tunnel_id: &str) -> ServiceSpec {
    let config = config_file(paths).display().to_string();
    ServiceSpec {
        name: "Share tunnel (Cloudflare account)".to_owned(),
        program: program.to_path_buf(),
        command_line: arguments(&[
            "tunnel",
            "--no-autoupdate",
            "--config",
            config.as_str(),
            "run",
            tunnel_id,
        ]),
        working_dir: cloudflared_home(paths),
        environment: environment(paths, program),
        log_file: runner_log(paths),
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

/// Waits until a started runner has a connection to Cloudflare.
///
/// * `service` - the runner.
/// * `log` - its log file.
/// * `from` - where the log ended before the start.
/// * `timeout` - how long to wait.
///
/// Returns why it did not connect.
pub fn wait_for_connection(
    service: &Arc<Service>,
    log: &Path,
    from: u64,
    timeout: Duration,
) -> Result<(), String> {
    let started = Instant::now();
    loop {
        let text = read_from(log, from);
        if text.contains("Registered tunnel connection") {
            return Ok(());
        }
        let kind = service.status().state.kind();
        if kind == StateKind::Stopped || kind == StateKind::Crashed {
            return Err(format!("The tunnel stopped: {}", last_line(&text)));
        }
        if started.elapsed() >= timeout {
            let _ = service.stop();
            return Err(format!(
                "The tunnel did not connect to Cloudflare within {} seconds. See {}.",
                timeout.as_secs(),
                log.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Deletes PenDevo's tunnel from the account. Its DNS records stay; cloudflared cannot
/// remove them.
///
/// * `paths` - the app folders.
/// * `program` - `cloudflared.exe`.
/// * `tunnel_id` - the tunnel.
pub fn delete_tunnel(paths: &Paths, program: &Path, tunnel_id: &str) -> Result<(), String> {
    let _ = run_command(paths, program, &["tunnel", "cleanup", tunnel_id], None);
    let deleted = run_command(paths, program, &["tunnel", "delete", "-f", tunnel_id], None);
    let (code, output) = match deleted {
        Ok(answer) => answer,
        Err(error) => return Err(error.to_string()),
    };
    if code == 0 {
        Ok(())
    } else {
        Err(last_line(&output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tunnel_is_named_after_the_computer() {
        assert_eq!(tunnel_name("DESKTOP-AB12"), "pendevo-desktop-ab12");
        assert_eq!(tunnel_name("Dev PC__2"), "pendevo-dev-pc-2");
        assert_eq!(tunnel_name("--"), "pendevo");
    }

    #[test]
    fn the_login_page_is_read_from_the_output() {
        let output = "Please open the following URL and log in with your Cloudflare account:\n\nhttps://dash.cloudflare.com/argotunnel?aud=&callback=https%3A%2F%2Flogin.cloudflareaccess.org%2Fabc%3D\n\nLeave cloudflared running";
        assert_eq!(
            find_login_url(output).as_deref(),
            Some(
                "https://dash.cloudflare.com/argotunnel?aud=&callback=https%3A%2F%2Flogin.cloudflareaccess.org%2Fabc%3D"
            )
        );
        assert_eq!(find_login_url("INF starting"), None);
    }

    #[test]
    fn the_certificate_token_and_the_zone_name_are_read() {
        let json = r#"{"zoneID":"z1","accountID":"a1","apiToken":"t1"}"#;
        let block = pem::Pem::new("ARGO TUNNEL TOKEN", json.as_bytes().to_vec());
        let text = pem::encode(&block);
        assert_eq!(
            read_cert_token(&text),
            Some(CertToken {
                zone_id: "z1".to_owned(),
                account_id: "a1".to_owned(),
                api_token: "t1".to_owned(),
            })
        );
        assert_eq!(read_cert_token("not a certificate"), None);
        assert_eq!(
            parse_zone_name(r#"{"success":true,"result":{"id":"z1","name":"example.com"}}"#)
                .as_deref(),
            Some("example.com")
        );
        assert_eq!(parse_zone_name(r#"{"success":false}"#), None);
        assert_eq!(
            tunnel_id_of(r#"{"AccountTag":"a","TunnelSecret":"s","TunnelID":"6ff4-1"}"#).as_deref(),
            Some("6ff4-1")
        );
    }

    #[test]
    fn the_ingress_sends_each_hostname_to_the_proxy() {
        let config = ingress_config(
            "6ff4-1",
            Path::new("D:\\PenDevo\\data\\cloudflared\\tunnel.json"),
            &["shop.example.com".to_owned(), "blog.example.com".to_owned()],
            Port(80),
        );
        assert_eq!(
            config,
            "# Written by PenDevo; changes are overwritten when a share starts or stops.\n\
             tunnel: 6ff4-1\n\
             credentials-file: 'D:\\PenDevo\\data\\cloudflared\\tunnel.json'\n\
             ingress:\n  - hostname: shop.example.com\n    service: http://127.0.0.1:80\n\
             \x20 - hostname: blog.example.com\n    service: http://127.0.0.1:80\n\
             \x20 - service: http_status:404\n"
        );
    }

    #[test]
    fn the_account_is_loaded_only_with_its_files() {
        let root = std::env::temp_dir().join(format!("pendevo-cf-{}", std::process::id()));
        let paths = Paths::at(&root);
        let account = Account {
            tunnel_name: "pendevo-pc".to_owned(),
            tunnel_id: "6ff4-1".to_owned(),
            domain: Some("example.com".to_owned()),
            hostnames: BTreeMap::new(),
        };
        save_account(&paths, &account).unwrap();
        assert_eq!(load_account(&paths), None);
        std::fs::create_dir_all(cert_file(&paths).parent().unwrap()).unwrap();
        std::fs::write(cert_file(&paths), "cert").unwrap();
        std::fs::write(credentials_file(&paths), "{}").unwrap();
        assert_eq!(load_account(&paths), Some(account));
        forget_account(&paths);
        assert_eq!(load_account(&paths), None);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A create stopped by Cancel names the tunnel only when cloudflared wrote its
    /// credentials, so Connect knows whether a tunnel is left to delete.
    #[test]
    fn a_cancelled_create_names_the_tunnel_it_wrote() {
        let root = std::env::temp_dir().join(format!("pendevo-cf-written-{}", std::process::id()));
        let paths = Paths::at(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(written_tunnel(&paths), None);
        std::fs::create_dir_all(paths.cloudflared()).unwrap();
        std::fs::write(
            credentials_file(&paths),
            r#"{"AccountTag":"a","TunnelSecret":"s","TunnelID":"6ff4-1"}"#,
        )
        .unwrap();
        assert_eq!(written_tunnel(&paths).as_deref(), Some("6ff4-1"));
        let _ = std::fs::remove_dir_all(root);
    }
}
