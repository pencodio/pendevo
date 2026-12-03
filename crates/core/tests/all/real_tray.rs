//! Real test of the tray icon (roadmap milestone 16): the icon is added with a tooltip, its
//! tooltip and a notification change, its hidden window is found by title, and dropping it
//! removes the icon. Shows a notification on the desktop, so it runs only by hand:
//! `cargo test -p pendevo-core --test all real_tray:: -- --ignored --nocapture`.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::time::Duration;

use pendevo_core::platform::windows::{NotificationKind, Tray, find_app_window};
use pendevo_core::tray::MenuItem;

#[test]
#[ignore = "adds a real tray icon and shows a Windows notification"]
fn the_tray_icon_comes_and_goes() {
    let tray = Tray::start(
        "PenDevo test · no projects running",
        Box::new(|| {
            vec![MenuItem::Action {
                id: 1,
                text: "Open PenDevo".to_owned(),
                checked: false,
                enabled: true,
                default: true,
            }]
        }),
        Box::new(|event| println!("tray event: {event:?}")),
    )
    .expect("Windows adds the tray icon");

    // The tray's own hidden window is found by its title, as PenDevo's hidden window is.
    let window = find_app_window(std::process::id(), "PenDevoTray")
        .expect("the hidden tray window is found");
    assert!(!window.is_visible(), "the tray window stays hidden");

    tray.set_tooltip("PenDevo test · 1 project running");
    tray.notify(
        "PenDevo test",
        "The tray icon works. This notification comes from the real_tray test.",
        NotificationKind::Info,
    );
    std::thread::sleep(Duration::from_secs(3));

    drop(tray);
    assert!(
        find_app_window(std::process::id(), "PenDevoTray").is_none(),
        "dropping the tray destroys its window and removes the icon"
    );
}
