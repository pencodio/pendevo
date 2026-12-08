//! Real test of the Windows certificate store (roadmap 12.2). It adds a throwaway PenDevo CA
//! to the current user's trusted root store and removes it again, so Windows shows its
//! Security Warning dialog twice: answer Yes both times.
//!
//! Run by hand: `cargo test -p pendevo-core --test all real_cert_store:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a test stops at the first failure")]

use pendevo_core::certs::{Authority, TrustState, trust_state};
use pendevo_core::paths::Paths;
use time::OffsetDateTime;

#[test]
#[ignore = "changes the Windows certificate store and needs a person to click Yes twice"]
fn a_throwaway_ca_is_trusted_and_removed() {
    let root = std::env::temp_dir().join("pendevo-real-cert-store");
    let _ = std::fs::remove_dir_all(&root);
    let paths = Paths::at(&root);
    assert_eq!(trust_state(&paths).unwrap(), TrustState::None);

    let authority = Authority::create(OffsetDateTime::now_utc(), "localhost").unwrap();
    authority.save(&paths).unwrap();
    assert_eq!(trust_state(&paths).unwrap(), TrustState::Made);

    println!(
        "Windows asks to install \"PenDevo Local CA\" ({}): click Yes.",
        authority.id()
    );
    authority.trust().unwrap();
    assert_eq!(trust_state(&paths).unwrap(), TrustState::Trusted);
    // Adding it again keeps the one copy and asks nothing.
    authority.trust().unwrap();

    println!("Windows asks to delete it: click Yes.");
    assert!(authority.untrust().unwrap());
    assert_eq!(trust_state(&paths).unwrap(), TrustState::Made);
    assert!(!authority.untrust().unwrap());
    let _ = std::fs::remove_dir_all(&root);
}
