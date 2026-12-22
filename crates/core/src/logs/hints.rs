//! Known problems found in a process's log, with what to do about them (spec: Logs tab
//! Hint box; ".localhost inside projects"; "Sleep and resume"; node-gyp installs). Only the
//! newest lines are read, newest first; the first problem found wins.

use crate::api::Hint;

/// How many of the newest lines are searched.
pub const LINES_SEARCHED: usize = 300;
/// How long after a resume a lost database connection is blamed on the sleep.
pub const AFTER_RESUME_MS: u64 = 5 * 60 * 1000;

/// What the search needs to know about PenDevo's state.
#[derive(Debug, Clone, Default)]
pub struct HintContext {
    /// Ports of the MySQL instances.
    pub mysql_ports: Vec<u16>,
    /// Every project domain and alias with the project's backend port.
    pub domains: Vec<(String, u16)>,
    /// For a Node process with "Resolve *.localhost" on: the `--require` flag of the preload.
    pub node_preload: Option<String>,
    /// When the PC last woke up, milliseconds since 1970.
    pub resumed_ms: Option<u64>,
    /// The project domain suffixes without their dot: `localhost` and the custom one, if any.
    /// Empty means `localhost` only.
    pub suffixes: Vec<String>,
    /// The process is a dependency install that failed.
    pub failed_install: bool,
}

/// One log line as the search sees it.
#[derive(Debug, Clone, Copy)]
pub struct HintLine<'a> {
    /// When PenDevo read it, milliseconds since 1970.
    pub time_ms: u64,
    pub text: &'a str,
}

/// Finds the newest known problem in a log.
///
/// * `lines` - the log, oldest first; only the last [`LINES_SEARCHED`] are read.
/// * `context` - PenDevo's state.
///
/// Returns the hint, or `None` when nothing is recognised.
pub fn find_hint(lines: &[HintLine], context: &HintContext) -> Option<Hint> {
    let start = lines.len().saturating_sub(LINES_SEARCHED);
    for line in lines[start..].iter().rev() {
        if let Some(hint) = hint_for_line(line, context) {
            return Some(hint);
        }
    }
    None
}

/// Checks one line against every known problem.
fn hint_for_line(line: &HintLine, context: &HintContext) -> Option<Hint> {
    let text = line.text;
    if context.failed_install && text.contains("node-gyp") {
        return Some(plain(
            "A package builds a native module with node-gyp, which needs Python and the Visual \
             Studio Build Tools (Desktop development with C++). Install them, then run Reinstall \
             dependencies."
                .to_owned(),
        ));
    }
    if let Some(port) = ipv6_mysql_port(text, &context.mysql_ports) {
        return Some(plain(format!(
            "The app tried ::1:{port}. MySQL listens on 127.0.0.1 only. Set DB_HOST to 127.0.0.1 \
             in the project's .env (Databases › Copy › .env lines gives the right lines)."
        )));
    }
    if let Some(host) = unresolved_local_name(text, &context.suffixes) {
        return Some(resolve_hint(&host, context));
    }
    if lost_after_resume(line, context) {
        return Some(plain(
            "The app's database connection was closed while the PC slept (MySQL closes idle \
             connections after wait_timeout). It reconnects on the next try, or restart the app."
                .to_owned(),
        ));
    }
    None
}

/// Returns a hint without a Copy button.
fn plain(text: String) -> Hint {
    Hint { text, copy: None }
}

/// Returns the MySQL port the line tried over IPv6 (`::1:3307` or `[::1]:3307`).
fn ipv6_mysql_port(text: &str, mysql_ports: &[u16]) -> Option<u16> {
    for port in mysql_ports {
        if text.contains(&format!("::1:{port}")) || text.contains(&format!("[::1]:{port}")) {
            return Some(*port);
        }
    }
    None
}

/// Returns the project name a line failed to resolve: `ENOTFOUND <name>.localhost`,
/// `getaddrinfo` with a `.localhost` name, or `Could not resolve host: <name>.localhost`; the
/// same for the custom suffix.
///
/// * `text` - the log line.
/// * `suffixes` - the suffixes without their dot; empty means `localhost` only.
fn unresolved_local_name(text: &str, suffixes: &[String]) -> Option<String> {
    let failed = text.contains("ENOTFOUND")
        || text.contains("getaddrinfo")
        || text.contains("Could not resolve host");
    if !failed {
        return None;
    }
    for word in text.split(|character: char| character.is_whitespace() || character == '/') {
        let host = word.trim_matches(|character: char| {
            !(character.is_ascii_alphanumeric() || character == '.' || character == '-')
        });
        let host = host
            .split(':')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if is_local_name(&host, suffixes) {
            return Some(host);
        }
    }
    None
}

/// Returns whether a name ends in one of the project suffixes, with a name in front.
fn is_local_name(host: &str, suffixes: &[String]) -> bool {
    if suffixes.is_empty() {
        return ends_in_suffix(host, crate::domains::DEFAULT_SUFFIX);
    }
    suffixes.iter().any(|suffix| ends_in_suffix(host, suffix))
}

/// Returns whether `host` is `<something>.<suffix>`.
fn ends_in_suffix(host: &str, suffix: &str) -> bool {
    match host.strip_suffix(suffix) {
        Some(front) => front.len() > 1 && front.ends_with('.'),
        None => false,
    }
}

/// Builds the hint for a `.localhost` name a process could not resolve.
fn resolve_hint(host: &str, context: &HintContext) -> Hint {
    let address = match context.domains.iter().find(|(domain, _)| domain == host) {
        Some((_, port)) => format!("http://127.0.0.1:{port}"),
        None => "http://127.0.0.1:<port>".to_owned(),
    };
    let mut text = format!(
        "This process can't resolve {host}. Use {address} for calls between projects \
         (··· → Copy internal URL)."
    );
    let custom = crate::domains::suffix_of(host);
    if custom != crate::domains::DEFAULT_SUFFIX {
        text.push_str(&format!(
            " Windows resolves .{custom} only through PenDevo's DNS rule: check Settings › \
             Web and domains."
        ));
    }
    let mut copy = None;
    if let Some(flag) = &context.node_preload {
        text.push_str(&format!(
            " A script may be replacing NODE_OPTIONS (for example cross-env). Add {flag} to it, \
             or use Copy internal URL."
        ));
        copy = Some((flag.clone(), "Copy flag".to_owned()));
    }
    Hint { text, copy }
}

/// Returns whether a line reports a lost MySQL connection within a few minutes after a
/// resume. `ECONNRESET` counts only with a MySQL port on 127.0.0.1.
fn lost_after_resume(line: &HintLine, context: &HintContext) -> bool {
    let Some(resumed) = context.resumed_ms else {
        return false;
    };
    if line.time_ms < resumed || line.time_ms - resumed > AFTER_RESUME_MS {
        return false;
    }
    let text = line.text;
    if text.contains("MySQL server has gone away")
        || text.contains("Lost connection to MySQL server")
        || text.contains("PROTOCOL_CONNECTION_LOST")
    {
        return true;
    }
    text.contains("ECONNRESET")
        && context
            .mysql_ports
            .iter()
            .any(|port| text.contains(&format!("127.0.0.1:{port}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> HintContext {
        HintContext {
            mysql_ports: vec![3307],
            domains: vec![("shop-api.localhost".to_owned(), 8081)],
            ..HintContext::default()
        }
    }

    fn line(text: &str) -> HintLine<'_> {
        HintLine {
            time_ms: 1_000,
            text,
        }
    }

    #[test]
    fn ipv6_mysql_is_recognised() {
        let lines = [line("Error: connect ECONNREFUSED ::1:3307")];
        let hint = find_hint(&lines, &context()).unwrap();
        assert!(hint.text.starts_with("The app tried ::1:3307."));
        assert!(find_hint(&[line("connect ECONNREFUSED ::1:5432")], &context()).is_none());
    }

    #[test]
    fn an_unresolved_localhost_name_points_to_the_internal_url() {
        let lines = [line(
            "TypeError: fetch failed getaddrinfo ENOTFOUND shop-api.localhost",
        )];
        let hint = find_hint(&lines, &context()).unwrap();
        assert!(hint.text.contains("can't resolve shop-api.localhost"));
        assert!(hint.text.contains("http://127.0.0.1:8081"));
        assert!(hint.copy.is_none());

        let mut node = context();
        node.node_preload = Some("--require \"D:/PenDevo/data/lib/pendevo-dns.cjs\"".to_owned());
        let curl = [line("curl: (6) Could not resolve host: blog.localhost")];
        let hint = find_hint(&curl, &node).unwrap();
        assert!(hint.text.contains("http://127.0.0.1:<port>"));
        assert!(hint.text.contains("cross-env"));
        assert_eq!(hint.copy.unwrap().1, "Copy flag");
    }

    #[test]
    fn node_gyp_only_counts_in_a_failed_install() {
        let lines = [line("gyp ERR! node-gyp -v v10.1.0")];
        assert!(find_hint(&lines, &context()).is_none());
        let failed = HintContext {
            failed_install: true,
            ..context()
        };
        assert!(
            find_hint(&lines, &failed)
                .unwrap()
                .text
                .contains("Build Tools")
        );
    }

    #[test]
    fn a_lost_connection_counts_only_soon_after_a_resume() {
        let lost = HintLine {
            time_ms: 100_000,
            text: "Error: read ECONNRESET 127.0.0.1:3307",
        };
        assert!(find_hint(&[lost], &context()).is_none());
        let resumed = HintContext {
            resumed_ms: Some(90_000),
            ..context()
        };
        assert!(
            find_hint(&[lost], &resumed)
                .unwrap()
                .text
                .contains("while the PC slept")
        );
        let much_later = HintLine {
            time_ms: 90_000 + AFTER_RESUME_MS + 1,
            text: "PROTOCOL_CONNECTION_LOST",
        };
        assert!(find_hint(&[much_later], &resumed).is_none());
    }

    #[test]
    fn the_newest_problem_wins() {
        let lines = [
            line("connect ECONNREFUSED ::1:3307"),
            line("getaddrinfo ENOTFOUND shop-api.localhost"),
        ];
        let hint = find_hint(&lines, &context()).unwrap();
        assert!(hint.text.contains("shop-api.localhost"));
    }

    #[test]
    fn the_custom_suffix_is_recognised_too() {
        let context = HintContext {
            domains: vec![("shop-api.test".to_owned(), 8081)],
            suffixes: vec!["localhost".to_owned(), "test".to_owned()],
            ..HintContext::default()
        };
        let lines = [line("getaddrinfo ENOTFOUND shop-api.test")];
        let hint = find_hint(&lines, &context).unwrap();
        assert!(
            hint.text.contains("can't resolve shop-api.test"),
            "{}",
            hint.text
        );
        assert!(hint.text.contains("http://127.0.0.1:8081"), "{}", hint.text);
        assert!(
            hint.text.contains("Settings › Web and domains"),
            "{}",
            hint.text
        );
        let localhost_only = HintContext::default();
        assert!(find_hint(&lines, &localhost_only).is_none());
        let real = [line("getaddrinfo ENOTFOUND example.com")];
        assert!(find_hint(&real, &context).is_none());
    }
}
