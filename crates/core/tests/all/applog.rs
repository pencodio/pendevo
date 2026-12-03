//! PenDevo's own log: a test binary of its own, because the log can be set up once per process.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use pendevo_core::applog;
use pendevo_core::diagnostics::log_errors;
use pendevo_core::paths::Paths;

#[test]
fn events_land_in_pendevo_log_and_diagnostics_reads_the_errors() {
    let root = std::env::temp_dir().join(format!("pendevo-applog-{}", std::process::id()));
    let paths = Paths::at(&root);
    applog::init(&paths).unwrap();
    tracing::info!("shop-api: Stopped -> Starting, pid -");
    tracing::error!("php-cgi 8.4 (shop-api): Starting -> Crashed, pid 4120, error: exit code 255");
    let text = std::fs::read_to_string(paths.app_log()).unwrap();
    assert!(text.contains("PenDevo"));
    assert!(text.contains("Stopped -> Starting"));
    let errors = log_errors(&paths.app_log());
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("exit code 255"));
    assert!(applog::init(&paths).is_err());
    let _ = std::fs::remove_dir_all(&root);
}
