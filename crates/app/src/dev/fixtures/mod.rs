//! The sample data of the design screens as a fake [`Snapshot`] (spec: Design files and the
//! preview loop). Ten projects: shop-next crashed; shop-api with nginx, php-cgi 8.4, npm run
//! dev, queue:work, schedule:work and reverb:start; docs-vite and api-bun running; MySQL 8.4
//! running, MySQL 8.0 and Redis stopped; Web proxy and Mailpit running.
//!
//! This is the only place where the designs' example data may appear.

mod app_wide;
mod builders;
mod components;
mod databases;
mod needs_a_look;
mod parked;
mod project_page;
mod projects;
mod services;
mod settings;
mod ui_state;

use std::path::PathBuf;

use pendevo_core::api::{
    Folders, Notice, NoticeLevel, ParkedView, ProcessState, SharedService, Snapshot, StartProgress,
    StartStage,
};
use pendevo_core::ports::Port;
use pendevo_core::settings::Settings;

use app_wide::{closing_screens, leftovers, quit_long, strip_starting, toasts};
use components::{components, components_screens};
use databases::{databases, instances, linked_instances};
use needs_a_look::needs_a_look;
use parked::parked_screens;
use project_page::{missing_builds, project_page};
use projects::{
    blank_states, dialogs, first_run, http_wait, no_proxy_yet, node_starting, projects,
    projects_hero, projects_start_with, share_screens, terminal_hot,
};
use services::services;
use settings::{settings_screens, terminal_path_page, update_check};

#[cfg(test)]
pub(crate) use builders::installed_build;
pub use ui_state::set_up;

/// Returns the snapshot a screen is drawn from.
///
/// * `screen` - the screen number ("1.1", "1.3d").
///
/// Returns the screen's snapshot.
pub fn snapshot(screen: &str) -> Snapshot {
    if let Some(progress) = loading(screen) {
        return Snapshot {
            loading: Some(progress),
            ..Snapshot::default()
        };
    }
    let now = now_ms();
    let mut snapshot = base_snapshot(now);
    fill_screen(&mut snapshot, screen, now);
    if matches!(
        screen,
        "1.1v" | "1.1w" | "1.1x" | "1.1y" | "1.3r" | "1.3s" | "1.3t" | "1.3u"
    ) {
        https_on(&mut snapshot);
    }
    needs_a_look(&mut snapshot, screen);
    update_check(&mut snapshot, screen, now);
    snapshot
}

/// 1.1v to 1.1y and 1.3r to 1.3u (design updates BL): local HTTPS on, so the project addresses
/// start with https.
///
/// * `snapshot` - the snapshot to change.
fn https_on(snapshot: &mut Snapshot) {
    snapshot.https = pendevo_core::api::HttpsView {
        state: pendevo_core::certs::TrustState::Trusted,
        port: Port(443),
        busy: false,
        renewing: false,
        ca_file: PathBuf::from(r"D:\PenDevo\data\certs\ca.pem"),
        valid_until: None,
        limits: Some(vec!["localhost".to_owned()]),
    };
}

/// Returns the snapshot every screen starts from: the ten projects, three instances, the Web
/// proxy and Mailpit running, and the footer about shop-next's crash.
///
/// * `now` - the fixtures' clock.
///
/// Returns the base snapshot.
fn base_snapshot(now: u64) -> Snapshot {
    Snapshot {
        version: 1,
        folders: Folders {
            root: PathBuf::from(r"D:\PenDevo"),
            data: PathBuf::from(r"D:\PenDevo\data"),
            projects: PathBuf::from(r"D:\PenDevo\www"),
            is_fallback: false,
            warnings: Vec::new(),
        },
        settings: Settings {
            editor: r"C:\Program Files\Microsoft VS Code\Code.exe".to_owned(),
            ..Settings::default()
        },
        projects: projects(now),
        // The projects folder is parked by default.
        parked: ParkedView {
            folders: vec![PathBuf::from(r"D:\PenDevo\www")],
            skipped: Vec::new(),
        },
        instances: instances(now),
        proxy: SharedService {
            state: ProcessState::Running,
            pid: Some(4120),
            port: Some(Port(80)),
            version: Some("1.30.8".to_owned()),
            started_ms: Some(now - 3_600_000),
            count: Some(7),
            start_page: true,
            ..SharedService::default()
        },
        mailpit: SharedService {
            state: ProcessState::Running,
            pid: Some(4388),
            port: Some(Port(1025)),
            ui_port: Some(Port(8025)),
            version: Some("1.27.10".to_owned()),
            started_ms: Some(now - 3_600_000),
            ..SharedService::default()
        },
        footer: Some(Notice {
            id: 1,
            level: NoticeLevel::Warning,
            text: "shop-next crashed {ago} · 0 of 3 automatic restarts used".to_owned(),
            at_ms: now - 2 * 60_000 - 5_000,
            action: None,
        }),
        auto_terminal: "pwsh 7".to_owned(),
        heidisql: Some(PathBuf::from("C:\\Program Files\\HeidiSQL\\heidisql.exe")),
        ..Snapshot::default()
    }
}

/// Changes the base snapshot into what one screen shows, by asking the fixtures of the
/// screen's page.
///
/// * `snapshot` - the base snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn fill_screen(snapshot: &mut Snapshot, screen: &str, now: u64) {
    match screen {
        "toasts" => toasts(snapshot, now),
        "leftovers" => leftovers(snapshot),
        "strip-starting" => strip_starting(snapshot, now),
        "quit-long" => quit_long(snapshot),
        _ if screen.starts_with("closing") => closing_screens(snapshot, screen),
        "1.1b" | "1.1x" => node_starting(snapshot, now),
        "1.1o" => http_wait(snapshot, "1.1o", now),
        "1.1l" => missing_builds(snapshot, screen),
        "1.1g" => blank_states(snapshot, now),
        "1.1n" => terminal_hot(snapshot),
        "1.1h" => first_run(snapshot, now),
        "0.1" | "0.1b" | "0.1b-cancelling" | "0.1c" => {
            first_run(snapshot, now);
            no_proxy_yet(snapshot, screen);
        }
        _ if screen.starts_with("1.3") => {
            project_page(snapshot, screen, now);
            if screen == "1.3j" || screen == "1.3js" {
                linked_instances(snapshot, screen, now);
            }
        }
        "1.1u" | "1.6b" | "1.6c" | "1.6d" => parked_screens(snapshot, screen),
        "4.1l" => {
            settings_screens(snapshot, screen, now);
            parked_screens(snapshot, screen);
        }
        "1.4" | "1.4b" | "1.4c" | "1.4d" | "1.4ds" | "1.4e" | "1.4f" | "1.4g" | "1.4wp"
        | "1.4nx" | "1.4nu" | "1.4vi" | "1.4ex" | "1.5" => {
            dialogs(snapshot);
            if screen.starts_with("1.4") {
                linked_instances(snapshot, screen, now);
            }
        }
        "1.1m" => projects_start_with(snapshot, now),
        // Not a design screen: the user guide's front-page picture, 1.1f with most projects
        // running.
        "1.1fh" => projects_hero(snapshot, now),
        "1.7" => components(snapshot, now),
        _ if screen.starts_with("2.") => databases(snapshot, screen, now),
        "3.1" | "3.1b" | "3.4" => services(snapshot, now),
        "3.2" | "3.2a" | "3.2c" | "3.2d" | "3.2g" | "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling"
        | "3.3d" => components_screens(snapshot, screen, now),
        "1.8" | "1.8b" | "1.1i" | "1.1r" | "1.1s" => share_screens(snapshot, screen),
        // "5.1g" is not a design screen: 5.1 in a taller window, down to the Git row. "5.1n"
        // is not one either: the PenDevo command row without pendevo-cli.exe.
        "5.1" | "5.1g" | "5.1h" | "5.1n" | "5.1p" | "5.1q" => terminal_path_page(snapshot, screen),
        // Not a design screen: Share project before cloudflared is installed.
        "share-setup" => {}
        "4.1" | "4.1b" | "4.1c" | "4.1d" | "4.1e" | "4.1f" | "4.1g" | "4.1h" | "4.1i" | "4.1j"
        | "4.1m" | "4.1n" | "4.1o" | "4.1k" | "4.2" | "4.2b" | "4.2c" | "4.2d" | "4.3" | "4.4"
        | "4.1w" | "sharing" | "https" | "dns" | "suffix" | "orphans" => {
            settings_screens(snapshot, screen, now);
        }
        _ => {}
    }
}

/// The window size of the screens that need more room than the default window, in points,
/// for [`screen_size`].
const SCREEN_SIZES: &[(&[&str], [f32; 2])] = &[
    // The maximised screen.
    (&["1.1f", "1.1fh"], [1600.0, 900.0]),
    // The PHP tab down to the Extensions card.
    (&["1.3h", "1.3h-switch"], [1100.0, 1250.0]),
    // The connection strip with its Adminer download line, and the cards down to Backups.
    (&["2.1x"], [1100.0, 760.0]),
    // Terminal PATH down to its last row, Git.
    (&["5.1g"], [1100.0, 900.0]),
    (&["2.1mb"], [1100.0, 700.0]),
    (&["2.1s"], [1100.0, 820.0]),
    (&["2.1sb"], [1100.0, 1000.0]),
    // The whole instance page down to the Backups card.
    (&["2.1bk"], [1100.0, 1340.0]),
    // New project in a taller window: the whole form fits.
    (&["1.4c", "1.4e"], [1100.0, 940.0]),
    (&["1.4f"], [1100.0, 900.0]),
    (&["1.4g"], [1100.0, 980.0]),
    // The template previews of the user guide: the whole form fits.
    (&["1.4wp", "1.4ex"], [1100.0, 940.0]),
    (&["1.4nx", "1.4nu", "1.4vi"], [1100.0, 900.0]),
    // Instance config with the band: the whole dialog fits.
    (&["2.8d"], [1100.0, 760.0]),
    // The Runtime tab down to the second Connection details block.
    (&["1.3j"], [1100.0, 1080.0]),
    // Its Start with chips take two lines, so the Meilisearch block needs more room.
    (&["1.3js"], [1100.0, 1140.0]),
    (&["1.1m"], [1100.0, 720.0]),
    // Tall enough to show wp-test, the last row, with its tooltip.
    (&["1.1v", "1.1w", "1.1y"], [1100.0, 800.0]),
    // 1.1i in a taller window, so the Copy link popup fits under its button.
    (&["1.1r"], [1100.0, 840.0]),
    // Settings › General down to the Updates group with the release notes.
    (&["4.1f"], [1100.0, 1200.0]),
    // Settings › General down to the Updates group.
    (&["4.1g", "4.1h", "4.1i"], [1100.0, 980.0]),
    // Tall enough to show the WordPress choice at the bottom of the Change the domain suffix
    // confirmation.
    (&["suffix"], [1100.0, 900.0]),
    // Settings â€º General down to the Updates group, past Parked folders.
    (&["4.1l"], [1100.0, 1080.0]),
];

/// Returns the window size of a screen in points: the size [`SCREEN_SIZES`] gives it, otherwise
/// the default window size.
///
/// * `screen` - the screen number.
///
/// Returns the width and height.
pub fn screen_size(screen: &str) -> [f32; 2] {
    for (screens, size) in SCREEN_SIZES {
        if screens.contains(&screen) {
            return *size;
        }
    }
    crate::WINDOW_SIZE
}

/// Returns what the engine reports while it loads, for the Loading screens; `None` for the
/// other screens.
///
/// * `screen` - the screen number.
pub(super) fn loading(screen: &str) -> Option<StartProgress> {
    match screen {
        // Reading 12 projects: one stage of eleven done.
        "1.1j" => Some(StartProgress {
            stage: StartStage::Projects,
            furthest: StartStage::Projects,
            projects: Some(12),
            ..StartProgress::default()
        }),
        // The bin scan: six stages done and 5 of 14 build folders.
        "1.1k" => Some(StartProgress {
            stage: StartStage::BinScan,
            furthest: StartStage::BinScan,
            projects: Some(12),
            databases: Some(3),
            folders: Some((5, 14)),
            failed: None,
        }),
        _ => None,
    }
}

/// The time the fixtures are drawn at: 30 November 2026, 12:00 UTC. The UI clock is frozen
/// to it, so "2 minutes ago" and "38 s" never change between runs.
pub const NOW_MS: u64 = 1_796_040_000_000;

/// Freezes the UI clock at [`NOW_MS`] and returns it.
///
/// Returns the fixtures' time in milliseconds.
fn now_ms() -> u64 {
    crate::ui::format::freeze_clock(NOW_MS);
    NOW_MS
}
