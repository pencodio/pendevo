//! Real test of the custom domain suffix (step 10.6): Windows resolves `<name>.test` through
//! PenDevo's DNS server and the NRPT rule. The rule is set up through one UAC prompt exactly as
//! Settings › Set up does it (one elevated `cmd.exe` running `reg.exe add` for each value,
//! roadmap 34.10), also when it is there already (the values are the same), and kept afterwards
//! (remove it in Settings when it is no longer wanted). Runs only by hand:
//! `cargo test -p pendevo-core --test all real_dns_rule:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

use pendevo_core::dns::{DnsServer, LISTEN};
use pendevo_core::nrpt::{self, RuleState};
use pendevo_core::platform::windows::{read_machine_strings, system_program};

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
#[ignore = "sets up the DNS rule through a UAC prompt; run by hand"]
fn windows_resolves_the_custom_suffix_through_the_rule() {
    let suffix = "test";
    let _server = DnsServer::start(LISTEN, suffix).expect("127.0.0.1:53 is free");
    println!("rule before: {:?}", rule_state(suffix));
    let parameters =
        nrpt::setup_parameters(&format!("HKLM\\{}", nrpt::RULE_KEY), suffix, true).unwrap();
    println!("Set up: one Windows prompt for cmd.exe {parameters}");
    nrpt::run_as_admin(&system_program("cmd.exe"), &parameters)
        .unwrap_or_else(|message| panic!("Set up failed: {message}"));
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
    assert!(
        resolved,
        "Windows did not resolve .test names through the rule"
    );
}
