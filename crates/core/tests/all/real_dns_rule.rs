//! Real test of the custom domain suffix (step 10.6): Windows resolves `<name>.test` through
//! PenDevo's DNS server and the NRPT rule. When the rule is missing it is set up through one UAC
//! prompt, like Settings › Set up, and kept afterwards (remove it in Settings when it is no longer
//! wanted); when it is already there, nothing asks. Runs only by hand:
//! `cargo test -p pendevo-core --test all real_dns_rule:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::ffi::OsStr;
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

use pendevo_core::dns::{DnsServer, LISTEN};
use pendevo_core::nrpt::{self, RuleState};
use pendevo_core::platform::windows::{ElevatedOutcome, read_machine_strings, run_elevated};

/// Reads PenDevo's rule like the engine does.
fn rule_state(suffix: &str) -> RuleState {
    let names = read_machine_strings(nrpt::RULE_KEY, "Name", true)
        .unwrap_or_else(|error| panic!("cannot read the rule's Name: {error}"));
    let server = read_machine_strings(nrpt::RULE_KEY, "GenericDNSServers", false)
        .unwrap_or_else(|error| panic!("cannot read the rule's server: {error}"))
        .and_then(|values| values.into_iter().next())
        .unwrap_or_default();
    nrpt::state_of(names.as_deref(), &server, suffix)
}

/// Runs one of the rule's commands through the UAC prompt and expects exit code 0.
fn run_as_admin(command: &str) {
    let parameters = nrpt::cmd_parameters(command);
    let outcome = run_elevated(
        OsStr::new("cmd.exe"),
        OsStr::new(&parameters),
        Duration::from_secs(120),
    )
    .unwrap_or_else(|error| panic!("{command} did not start: {error}"));
    assert!(
        matches!(outcome, ElevatedOutcome::Exited(0)),
        "{command}: {outcome:?}"
    );
}

/// Resolves a name with Windows' own resolver (getaddrinfo), as browsers and tools do.
fn resolves_to_loopback(name: &str) -> bool {
    match (name, 80).to_socket_addrs() {
        Ok(addresses) => addresses
            .into_iter()
            .any(|address| address.ip().is_loopback()),
        Err(_) => false,
    }
}

#[test]
#[ignore = "may set up the DNS rule through a UAC prompt; run by hand"]
fn windows_resolves_the_custom_suffix_through_the_rule() {
    let suffix = "test";
    let _server = DnsServer::start(LISTEN, suffix).expect("127.0.0.1:53 is free");
    let folder = std::env::temp_dir().join(format!("pendevo-dns-rule-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(nrpt::REG_FILE);
    std::fs::write(&file, nrpt::reg_file(suffix)).unwrap();

    let before = rule_state(suffix);
    println!("rule before: {before:?}");
    if before == RuleState::Active {
        println!("the rule is already set up: no prompt");
    } else {
        run_as_admin(&nrpt::setup_command(&file));
    }
    assert_eq!(rule_state(suffix), RuleState::Active);
    let started = Instant::now();
    let mut resolved = false;
    while started.elapsed() < Duration::from_secs(15) {
        if resolves_to_loopback("pendevo-check.test") && resolves_to_loopback("api.shop.test") {
            resolved = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    println!(
        "resolved: {resolved} after {} ms",
        started.elapsed().as_millis()
    );
    let _ = std::fs::remove_dir_all(&folder);
    assert!(
        resolved,
        "Windows did not resolve .test names through the rule"
    );
}
