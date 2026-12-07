//! The timeout port (roadmap 37.2): when a Node.js or Bun start times out with no HTTP
//! answer, the last lines of the app's log may show it listening on another port than the one
//! PenDevo gave it through `PORT` ("Local: http://localhost:5173/" while PORT is 41234).
//! This module reads such a line; the engine reads the log and keeps the problem until the
//! next start or stop.

use std::sync::LazyLock;

use regex::Regex;

use super::{Problem, ProblemCode};
use crate::logs::clean::LineCleaner;
use crate::ports::Port;

/// A full address: `http://localhost:5173`, `https://127.0.0.1:8443/`, `http://[::1]:3000`.
static ADDRESS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\bhttps?://(?:\[[0-9a-f:]*\]|[a-z0-9.-]+):(\d{1,5})\b").ok());

/// A local host and port without a scheme: `localhost:5173`, `0.0.0.0:3000`.
static HOST_AND_PORT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^\w.])(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):(\d{1,5})\b").ok()
});

/// The word port and a number: `listening on port 3000`, `port: 3000`, `PORT=3000`.
static PORT_WORD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\bport\b\s*[:=]?\s*(\d{2,5})\b").ok());

/// PenDevo's own lines in a project log start with the time since the start: `[00:00:03] `.
static OWN_LINE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\[\d{2}:\d{2}:\d{2}\] ").ok());

/// The longest "found" line kept, in characters.
const LONGEST_LINE: usize = 160;

/// A port the app's log says it listens on, and the line that says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListeningPort {
    pub port: u16,
    /// The log line, without colours, trimmed.
    pub line: String,
}

/// Turns raw log bytes into plain text lines, oldest first: colours and cursor moves are
/// taken out, and a last line without a line break is kept.
///
/// * `bytes` - the end of a log file.
pub fn log_lines(bytes: &[u8]) -> Vec<String> {
    let mut cleaner = LineCleaner::new();
    let mut lines: Vec<String> = cleaner.feed(bytes).iter().map(|line| line.text()).collect();
    if let Some(partial) = cleaner.partial() {
        lines.push(partial.text());
    }
    lines
}

/// Finds the port an app's log says it listens on. A full address wins over a host and port,
/// which wins over "port 3000"; among lines of the same kind the newest wins, and among
/// addresses the newest "Local" one. Lines about a debugger, a WebSocket, a port in use and
/// PenDevo's own lines are skipped.
///
/// * `lines` - the log lines, oldest first, without colours.
///
/// Returns the port and its line, or `None` when no line names one.
pub fn listening_port(lines: &[String]) -> Option<ListeningPort> {
    let candidates: Vec<&String> = lines
        .iter()
        .rev()
        .filter(|line| !is_skipped(line))
        .collect();
    let addresses: Vec<ListeningPort> = candidates
        .iter()
        .filter_map(|line| port_in(&ADDRESS, line))
        .collect();
    let local = addresses
        .iter()
        .find(|found| found.line.to_ascii_lowercase().contains("local"));
    if let Some(found) = local.or(addresses.first()) {
        return Some(found.clone());
    }
    for pattern in [&HOST_AND_PORT, &PORT_WORD] {
        if let Some(found) = candidates.iter().find_map(|line| port_in(pattern, line)) {
            return Some(found);
        }
    }
    None
}

/// Makes the timeout port problem when the log shows another port than `PORT`.
///
/// * `found` - what the log shows.
/// * `given` - the port PenDevo gave the app through `PORT`.
/// * `hint` - what the user can do.
///
/// Returns the problem, or `None` when the app listens on the given port.
pub fn start_port_problem(found: &ListeningPort, given: Port, hint: String) -> Option<Problem> {
    if found.port == given.0 {
        return None;
    }
    let problem = Problem::new(
        ProblemCode::StartPort,
        format!(
            "The app listens on {}; PenDevo gave it {given} through PORT",
            found.port
        ),
        found.line.clone(),
    );
    Some(problem.with_hint(hint))
}

/// Returns whether a line never names the app's own port.
///
/// * `line` - the line.
fn is_skipped(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    OWN_LINE
        .as_ref()
        .is_some_and(|own| own.is_match(line.trim_start()))
        || lower.starts_with("pendevo:")
        || lower.contains("ws://")
        || lower.contains("debugger")
        || lower.contains("in use")
}

/// Reads the port of a pattern in a line.
///
/// * `pattern` - the pattern; its first group is the port.
/// * `line` - the line.
fn port_in(pattern: &Option<Regex>, line: &str) -> Option<ListeningPort> {
    let captures = pattern.as_ref()?.captures(line)?;
    let port: u16 = captures.get(1)?.as_str().parse().ok()?;
    if port == 0 {
        return None;
    }
    let trimmed = line.trim();
    let shown: String = trimmed.chars().take(LONGEST_LINE).collect();
    Some(ListeningPort {
        port,
        line: if shown.len() < trimmed.len() {
            format!("{shown}…")
        } else {
            shown
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the port a raw log shows.
    fn port_of(raw: &str) -> Option<ListeningPort> {
        listening_port(&log_lines(raw.as_bytes()))
    }

    #[test]
    fn vite_start_output_with_colours() {
        let raw = "\n> shop@0.0.0 dev\n> vite\n\n\
            \x1b[1G\x1b[0K\n  \x1b[32m\x1b[1mVITE\x1b[22m v6.0.3\x1b[39m  \x1b[2mready in \x1b[0m\x1b[1m312\x1b[22m\x1b[2m\x1b[0m ms\x1b[22m\n\n\
            \x20 \x1b[32m\u{279C}\x1b[39m  \x1b[1mLocal\x1b[22m:   \x1b[36mhttp://localhost:\x1b[1m5173\x1b[22m/\x1b[39m\n\
            \x20 \x1b[32m\u{279C}\x1b[39m  \x1b[1mNetwork\x1b[22m\x1b[2m: use \x1b[22m\x1b[1m--host\x1b[22m\x1b[2m to expose\x1b[22m\n\
            \x20 \x1b[2m\x1b[32m\u{279C}\x1b[39m\x1b[22m\x1b[2m  press \x1b[22m\x1b[1mh + enter\x1b[22m\x1b[2m to show help\x1b[22m\n";
        let found = port_of(raw).unwrap();
        assert_eq!(found.port, 5173);
        assert_eq!(found.line, "\u{279C}  Local:   http://localhost:5173/");
    }

    #[test]
    fn vite_that_moved_to_the_next_port() {
        let raw = "Port 5173 is in use, trying another one...\n\n  VITE v5.4.11  ready in 280 ms\n\n\
                   \x20 \u{279C}  Local:   http://localhost:5174/\n";
        assert_eq!(port_of(raw).unwrap().port, 5174);
    }

    #[test]
    fn next_js_start_output() {
        let raw = "\n> shop@0.1.0 dev\n> next dev --turbopack\n\n   \u{25B2} Next.js 15.0.3 (Turbopack)\n\
                   \x20  - Local:        http://localhost:3000\n   - Network:      http://192.168.1.10:3000\n\n\
                   \x20\u{2713} Starting...\n \u{2713} Ready in 1342ms\n";
        let found = port_of(raw).unwrap();
        assert_eq!(found.port, 3000);
        assert_eq!(found.line, "- Local:        http://localhost:3000");
        let older = "ready - started server on 0.0.0.0:3000, url: http://localhost:3000\n";
        assert_eq!(port_of(older).unwrap().port, 3000);
    }

    #[test]
    fn nuxt_start_output() {
        let raw = "Nuxt 3.14.1592 with Nitro 2.10.4\n\n  \u{279C} Local:    http://localhost:3000/\n\
                   \x20 \u{279C} Network:  use --host to expose\n\n\
                   \x20 \u{279C} DevTools: press Shift + Alt + D in the browser (v1.6.0)\n\n\
                   \u{2714} Vite client built in 45ms\n\u{2714} Vite server built in 512ms\n\
                   \u{2714} Nuxt Nitro server built in 801 ms\n";
        assert_eq!(port_of(raw).unwrap().port, 3000);
        let nuxt2 = "\u{2139} Listening on: http://localhost:3000/\n";
        assert_eq!(port_of(nuxt2).unwrap().port, 3000);
    }

    #[test]
    fn express_start_output() {
        let raw = "\n> api@1.0.0 start\n> node index.js\n\nExample app listening on port 3000\n";
        let found = port_of(raw).unwrap();
        assert_eq!(found.port, 3000);
        assert_eq!(found.line, "Example app listening on port 3000");
        let with_address = "Server running at http://127.0.0.1:8080/\n";
        assert_eq!(port_of(with_address).unwrap().port, 8080);
    }

    #[test]
    fn astro_start_output() {
        let raw = "\n> site@0.0.1 dev\n> astro dev\n\n\x1b[42m\x1b[30m astro \x1b[39m\x1b[49m \x1b[32mv5.0.3\x1b[39m \x1b[2mready in\x1b[22m 412 \x1b[2mms\x1b[22m\n\n\
                   \u{2503} Local    \x1b[36mhttp://localhost:4321/\x1b[39m\n\
                   \u{2503} Network  use --host to expose\n\n\
                   \x1b[2m12:00:01\x1b[22m \x1b[34m[watch]\x1b[39m watching for file changes...\n";
        let found = port_of(raw).unwrap();
        assert_eq!(found.port, 4321);
        assert_eq!(found.line, "\u{2503} Local    http://localhost:4321/");
    }

    #[test]
    fn debugger_pendevo_lines_and_quiet_logs_name_no_port() {
        let raw = "Debugger listening on ws://127.0.0.1:9229/0f2c\n\
                   \x1b[90m[00:00:03] Port 41234 is open \u{00B7} waiting for http://shop.localhost:8080 to answer\x1b[0m\n\
                   PenDevo: app ended; starting it again.\ncompiling...\n";
        assert_eq!(port_of(raw), None);
    }

    #[test]
    fn the_problem_names_both_ports_and_is_none_for_the_given_one() {
        let found = ListeningPort {
            port: 5173,
            line: "\u{279C}  Local:   http://localhost:5173/".to_owned(),
        };
        let problem = start_port_problem(
            &found,
            Port(41234),
            "Make the app listen on process.env.PORT".into(),
        )
        .unwrap();
        assert_eq!(problem.code, ProblemCode::StartPort);
        assert_eq!(
            problem.text,
            "The app listens on 5173; PenDevo gave it 41234 through PORT"
        );
        assert_eq!(problem.found, found.line);
        assert_eq!(problem.code.as_str(), "start_port");
        assert_eq!(start_port_problem(&found, Port(5173), String::new()), None);
    }
}
