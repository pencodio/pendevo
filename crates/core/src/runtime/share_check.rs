//! Whether a share's public address really reaches the project (roadmap 36.15).
//!
//! cloudflared prints a quick address, or logs its connection for a named one, before
//! visitors can always open it: Cloudflare may still answer with its own error page (530,
//! 1033, 502), and a brand-new name may not be known to every DNS server yet. So once the
//! address is known, PenDevo opens `https://<address>/` itself every 2 seconds for up to 90
//! seconds. The share route adds the [`SHARE_HEADER`] header with the project's name
//! (`services::proxy::share_route_conf`), and only an answer that carries it counts; any
//! status counts, since a 500 of the site is still the project.
//!
//! The check never asks Windows' DNS: it looks the name up over DNS over HTTPS at Cloudflare
//! (1.1.1.1) and connects to that address with the real name for TLS. A check that comes too
//! early therefore leaves no "no such name" answer in Windows' cache, which would then break
//! the user's own browser for minutes.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::api::ShareProblem;

/// How long the check keeps trying before the share is called not reachable.
pub const CHECK_LIMIT: Duration = Duration::from_secs(90);

/// The pause between two attempts.
pub const CHECK_PAUSE: Duration = Duration::from_secs(2);

/// The header the share route adds to every answer, with the project's name as its value.
pub const SHARE_HEADER: &str = "X-PenDevo-Share";

/// Cloudflare's DNS over HTTPS servers, asked by address so no DNS lookup is needed first.
const DOH_SERVERS: [&str; 2] = ["1.1.1.1", "1.0.0.1"];

/// How long one DNS over HTTPS question may take.
const DOH_TIMEOUT: Duration = Duration::from_secs(5);

/// How long one visit of the public address may take.
const VISIT_TIMEOUT: Duration = Duration::from_secs(10);

/// What one attempt found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempt {
    /// The address answered with the project.
    Reached,
    /// It did not, and why.
    Problem(ShareProblem),
}

/// What a DNS over HTTPS answer says about a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// The name's addresses.
    Found(Vec<IpAddr>),
    /// The name does not exist, or has no address of the asked type.
    NotFound,
    /// The DNS server failed or gave no answer that could be read.
    Failed,
}

/// The time the check counts with; tests pass a fake one.
pub trait CheckClock {
    /// Returns the time since the check started.
    fn elapsed(&self) -> Duration;

    /// Waits before the next attempt.
    ///
    /// * `length` - how long.
    fn pause(&self, length: Duration);
}

/// The real clock: the time since it was made, and a real sleep.
struct WallClock {
    started: Instant,
}

impl CheckClock for WallClock {
    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn pause(&self, length: Duration) {
        std::thread::sleep(length);
    }
}

/// Checks a share's public address until it reaches the project or [`CHECK_LIMIT`] has
/// passed. Runs on a worker thread: it takes up to about 100 seconds.
///
/// * `address` - the public address, such as `https://calm-river-1234.trycloudflare.com`.
/// * `project` - the project's name, the value the share route's header carries.
/// * `cancel` - set when the share stops; the check then ends at the next attempt.
///
/// Returns `Ok` once the address answered with the project, or why it did not.
pub fn check_share(address: &str, project: &str, cancel: &AtomicBool) -> Result<(), ShareProblem> {
    let host = host_of(address);
    let clock = WallClock {
        started: Instant::now(),
    };
    let mut attempt = || attempt_once(&host, project);
    wait_until_reachable(&mut attempt, &clock, cancel)
}

/// Returns the host name of a public address.
///
/// * `address` - such as `https://shop.example.com/`.
fn host_of(address: &str) -> String {
    let without_scheme = address
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let host = without_scheme.split('/').next().unwrap_or_default();
    host.to_ascii_lowercase()
}

/// Runs attempts until one reaches the project, the time is up or the check is cancelled.
///
/// * `attempt` - one attempt.
/// * `clock` - the time.
/// * `cancel` - ends the check before the next attempt.
///
/// Returns `Ok` when an attempt reached the project, else the last attempt's problem.
pub fn wait_until_reachable(
    attempt: &mut dyn FnMut() -> Attempt,
    clock: &dyn CheckClock,
    cancel: &AtomicBool,
) -> Result<(), ShareProblem> {
    let mut last = ShareProblem::NoAnswer;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(last);
        }
        match attempt() {
            Attempt::Reached => return Ok(()),
            Attempt::Problem(problem) => last = problem,
        }
        let elapsed = clock.elapsed();
        if elapsed >= CHECK_LIMIT {
            return Err(last);
        }
        clock.pause(CHECK_PAUSE.min(CHECK_LIMIT - elapsed));
    }
}

/// Makes one attempt: looks the name up over DNS over HTTPS, then opens the address there.
///
/// * `host` - the public host name.
/// * `project` - the project's name.
fn attempt_once(host: &str, project: &str) -> Attempt {
    let addresses = match resolve_over_https(host) {
        Lookup::Found(addresses) => addresses,
        Lookup::NotFound => return Attempt::Problem(ShareProblem::NameNotFound),
        Lookup::Failed => return Attempt::Problem(ShareProblem::NoAnswer),
    };
    let mut sockets = Vec::new();
    for address in addresses {
        sockets.push(SocketAddr::new(address, 443));
    }
    visit(&format!("https://{host}/"), &sockets, project, false)
}

/// Looks a name up at Cloudflare's DNS over HTTPS: its IPv4 addresses, else its IPv6 ones.
///
/// * `host` - the name.
///
/// Returns the addresses, or whether the name is unknown or the lookup failed.
fn resolve_over_https(host: &str) -> Lookup {
    let agent = doh_agent();
    let ipv4 = ask_doh(&agent, host, "A");
    if ipv4 != Lookup::NotFound {
        return ipv4;
    }
    match ask_doh(&agent, host, "AAAA") {
        Lookup::Found(addresses) => Lookup::Found(addresses),
        _ => Lookup::NotFound,
    }
}

/// Asks Cloudflare's DNS over HTTPS servers for one record type, the second server when the
/// first gives no answer.
///
/// * `agent` - the HTTPS agent.
/// * `host` - the name.
/// * `record_type` - `A` or `AAAA`.
fn ask_doh(agent: &ureq::Agent, host: &str, record_type: &str) -> Lookup {
    for server in DOH_SERVERS {
        let url = format!("https://{server}/dns-query?name={host}&type={record_type}");
        let answer = agent
            .get(&url)
            .header("Accept", "application/dns-json")
            .call()
            .ok()
            .filter(|response| response.status().as_u16() == 200)
            .and_then(|mut response| response.body_mut().read_to_string().ok());
        if let Some(body) = answer {
            return parse_doh_answer(&body);
        }
    }
    Lookup::Failed
}

/// Returns the agent that asks the DNS over HTTPS servers: HTTPS only, no proxy.
fn doh_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(DOH_TIMEOUT))
        .user_agent(format!("PenDevo/{}", crate::VERSION))
        .build();
    ureq::Agent::new_with_config(config)
}

/// Reads a DNS over HTTPS answer in Cloudflare's JSON form:
/// `{"Status":0,"Answer":[{"type":1,"data":"104.16.0.1"}]}`.
///
/// * `body` - the answer.
///
/// Returns the A and AAAA addresses; `NotFound` for "no such name" (status 3) or no address,
/// `Failed` for any other status or a body that is not such JSON.
pub fn parse_doh_answer(body: &str) -> Lookup {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Lookup::Failed;
    };
    match value.get("Status").and_then(serde_json::Value::as_u64) {
        Some(0) => {}
        Some(3) => return Lookup::NotFound,
        _ => return Lookup::Failed,
    }
    let mut addresses = Vec::new();
    if let Some(answers) = value.get("Answer").and_then(serde_json::Value::as_array) {
        for answer in answers {
            let record_type = answer.get("type").and_then(serde_json::Value::as_u64);
            if record_type != Some(1) && record_type != Some(28) {
                continue;
            }
            let data = answer.get("data").and_then(serde_json::Value::as_str);
            if let Some(address) = data.and_then(|text| text.parse::<IpAddr>().ok()) {
                addresses.push(address);
            }
        }
    }
    if addresses.is_empty() {
        Lookup::NotFound
    } else {
        Lookup::Found(addresses)
    }
}

/// Sends every connection to the addresses the DNS over HTTPS lookup found, so Windows' DNS
/// is never asked; the URL keeps the real name for TLS and the Host header.
#[derive(Debug)]
struct FixedResolver {
    addresses: Vec<SocketAddr>,
}

impl ureq::unversioned::resolver::Resolver for FixedResolver {
    fn resolve(
        &self,
        _uri: &ureq::http::Uri,
        _config: &ureq::config::Config,
        _timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let mut result = self.empty();
        for address in self.addresses.iter().take(16) {
            result.push(*address);
        }
        if result.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(result)
    }
}

/// Opens an address at fixed socket addresses and tells whether the answer came from the
/// project.
///
/// * `url` - the page to open, with the real name.
/// * `addresses` - where to connect.
/// * `project` - the project's name.
/// * `allow_http` - only tests pass true, to talk to a local plain HTTP server.
///
/// Returns what the attempt found.
pub fn visit(url: &str, addresses: &[SocketAddr], project: &str, allow_http: bool) -> Attempt {
    let config = ureq::Agent::config_builder()
        .https_only(!allow_http)
        .proxy(None)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(VISIT_TIMEOUT))
        .user_agent(format!("PenDevo/{}", crate::VERSION))
        .build();
    let agent = ureq::Agent::with_parts(
        config,
        ureq::unversioned::transport::DefaultConnector::new(),
        FixedResolver {
            addresses: addresses.to_vec(),
        },
    );
    match agent.get(url).header("Cache-Control", "no-cache").call() {
        Ok(response) => {
            let header = response
                .headers()
                .get(SHARE_HEADER)
                .and_then(|value| value.to_str().ok());
            classify(header, project)
        }
        Err(_) => Attempt::Problem(ShareProblem::NoAnswer),
    }
}

/// Tells an answer of the project from one of Cloudflare: only the share route's header with
/// the project's name counts, whatever the status.
///
/// * `header` - the value of [`SHARE_HEADER`], if the answer had it.
/// * `project` - the project's name.
pub fn classify(header: Option<&str>, project: &str) -> Attempt {
    match header {
        Some(value) if value.trim().eq_ignore_ascii_case(project) => Attempt::Reached,
        _ => Attempt::Problem(ShareProblem::CloudflareNotReady),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A clock that moves only when the check pauses, or by the time an attempt takes.
    struct FakeClock {
        now: Cell<Duration>,
        pauses: Cell<u32>,
    }

    impl CheckClock for FakeClock {
        fn elapsed(&self) -> Duration {
            self.now.get()
        }

        fn pause(&self, length: Duration) {
            self.pauses.set(self.pauses.get() + 1);
            self.now.set(self.now.get() + length);
        }
    }

    /// Serves connections on a free port with a fixed reply, until `count` were served.
    ///
    /// * `reply` - the bytes sent back after the request was read.
    /// * `count` - how many connections to serve.
    fn serve(reply: &'static [u8], count: usize) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..count {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut request = [0_u8; 2048];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(reply);
            }
        });
        address
    }

    #[test]
    fn only_an_answer_with_the_projects_header_counts() {
        let project = serve(
            b"HTTP/1.1 500 Internal Server Error\r\nX-PenDevo-Share: shop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            1,
        );
        assert_eq!(
            visit(
                "http://calm-river.trycloudflare.com/",
                &[project],
                "shop",
                true
            ),
            Attempt::Reached,
            "a 500 of the site is still the project"
        );
        let redirect = serve(
            b"HTTP/1.1 302 Found\r\nLocation: /login\r\nx-pendevo-share: shop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            1,
        );
        assert_eq!(
            visit("http://shop.example.com/", &[redirect], "shop", true),
            Attempt::Reached,
            "a redirect of the site is not followed and counts"
        );
        let other = serve(
            b"HTTP/1.1 200 OK\r\nX-PenDevo-Share: blog\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            1,
        );
        assert_eq!(
            visit("http://shop.example.com/", &[other], "shop", true),
            Attempt::Problem(ShareProblem::CloudflareNotReady),
            "another project's answer"
        );
        let plain = serve(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
            1,
        );
        assert_eq!(
            visit("http://shop.example.com/", &[plain], "shop", true),
            Attempt::Problem(ShareProblem::CloudflareNotReady)
        );
    }

    #[test]
    fn cloudflare_error_pages_never_count() {
        let pages: [&'static [u8]; 3] = [
            b"HTTP/1.1 530 \r\nServer: cloudflare\r\nCF-RAY: 8f00-AMS\r\nContent-Length: 39\r\nConnection: close\r\n\r\n<title>Error 1033: Argo Tunnel error</title>",
            b"HTTP/1.1 404 Not Found\r\nServer: cloudflare\r\nContent-Length: 35\r\nConnection: close\r\n\r\nerror code: 1033 Cloudflare Tunnel",
            b"HTTP/1.1 502 Bad Gateway\r\nServer: cloudflare\r\nContent-Length: 15\r\nConnection: close\r\n\r\n502 Bad Gateway",
        ];
        for page in pages {
            let address = serve(page, 1);
            assert_eq!(
                visit(
                    "http://calm-river.trycloudflare.com/",
                    &[address],
                    "shop",
                    true
                ),
                Attempt::Problem(ShareProblem::CloudflareNotReady),
                "{}",
                String::from_utf8_lossy(page)
            );
        }
    }

    #[test]
    fn no_answer_is_no_answer() {
        // A port nothing listens on: bind one, then free it.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed = listener.local_addr().unwrap();
        drop(listener);
        assert_eq!(
            visit("http://shop.example.com/", &[closed], "shop", true),
            Attempt::Problem(ShareProblem::NoAnswer)
        );
        // A server that closes without a word.
        let silent = serve(b"", 1);
        assert_eq!(
            visit("http://shop.example.com/", &[silent], "shop", true),
            Attempt::Problem(ShareProblem::NoAnswer)
        );
        assert_eq!(
            visit("http://shop.example.com/", &[], "shop", true),
            Attempt::Problem(ShareProblem::NoAnswer)
        );
    }

    #[test]
    fn the_header_is_matched_without_case_or_spaces() {
        assert_eq!(classify(Some(" Shop "), "shop"), Attempt::Reached);
        assert_eq!(
            classify(None, "shop"),
            Attempt::Problem(ShareProblem::CloudflareNotReady)
        );
    }

    #[test]
    fn doh_answers_are_read() {
        let found = r#"{"Status":0,"TC":false,"Question":[{"name":"calm-river.trycloudflare.com","type":1}],
            "Answer":[{"name":"calm-river.trycloudflare.com","type":5,"TTL":300,"data":"x.cdn.cloudflare.net."},
            {"name":"calm-river.trycloudflare.com","type":1,"TTL":300,"data":"104.16.230.132"},
            {"name":"calm-river.trycloudflare.com","type":1,"TTL":300,"data":"104.16.231.132"}]}"#;
        assert_eq!(
            parse_doh_answer(found),
            Lookup::Found(vec![
                "104.16.230.132".parse().unwrap(),
                "104.16.231.132".parse().unwrap()
            ])
        );
        let six = r#"{"Status":0,"Answer":[{"type":28,"data":"2606:4700::6810:e684"}]}"#;
        assert_eq!(
            parse_doh_answer(six),
            Lookup::Found(vec!["2606:4700::6810:e684".parse().unwrap()])
        );
        let missing = r#"{"Status":3,"Authority":[{"name":"trycloudflare.com","type":6,"data":"ns.cloudflare.com."}]}"#;
        assert_eq!(parse_doh_answer(missing), Lookup::NotFound);
        assert_eq!(parse_doh_answer(r#"{"Status":0}"#), Lookup::NotFound);
        assert_eq!(parse_doh_answer(r#"{"Status":2}"#), Lookup::Failed);
        assert_eq!(parse_doh_answer("<html>blocked</html>"), Lookup::Failed);
    }

    #[test]
    fn the_check_gives_up_after_90_seconds_with_the_last_reason() {
        let clock = FakeClock {
            now: Cell::new(Duration::ZERO),
            pauses: Cell::new(0),
        };
        let cancel = AtomicBool::new(false);
        let mut attempts = 0;
        let mut attempt = || {
            attempts += 1;
            if attempts < 10 {
                Attempt::Problem(ShareProblem::NameNotFound)
            } else {
                Attempt::Problem(ShareProblem::CloudflareNotReady)
            }
        };
        let result = wait_until_reachable(&mut attempt, &clock, &cancel);
        assert_eq!(result, Err(ShareProblem::CloudflareNotReady));
        assert_eq!(clock.now.get(), CHECK_LIMIT, "it stops at the limit");
        // One attempt at the start and one after each 2 s pause up to 90 s.
        assert_eq!(attempts, 46);
        assert_eq!(clock.pauses.get(), 45);
    }

    #[test]
    fn the_check_ends_at_the_first_answer_of_the_project() {
        let clock = FakeClock {
            now: Cell::new(Duration::ZERO),
            pauses: Cell::new(0),
        };
        let cancel = AtomicBool::new(false);
        let mut attempts = 0;
        let mut attempt = || {
            attempts += 1;
            if attempts == 3 {
                Attempt::Reached
            } else {
                Attempt::Problem(ShareProblem::CloudflareNotReady)
            }
        };
        assert_eq!(wait_until_reachable(&mut attempt, &clock, &cancel), Ok(()));
        assert_eq!(clock.now.get(), Duration::from_secs(4));
    }

    #[test]
    fn a_cancelled_check_makes_no_attempt() {
        let clock = FakeClock {
            now: Cell::new(Duration::ZERO),
            pauses: Cell::new(0),
        };
        let cancel = AtomicBool::new(true);
        let mut attempt = || Attempt::Reached;
        assert_eq!(
            wait_until_reachable(&mut attempt, &clock, &cancel),
            Err(ShareProblem::NoAnswer)
        );
    }

    #[test]
    fn the_host_is_read_from_the_address() {
        assert_eq!(
            host_of("https://Calm-River.trycloudflare.com/"),
            "calm-river.trycloudflare.com"
        );
        assert_eq!(host_of("https://shop.example.com"), "shop.example.com");
    }
}
