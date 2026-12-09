//! PenDevo desktop app (spec: UI rules (egui)). The core runs every process; this crate only
//! draws its snapshot and sends commands.

// Release builds open no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod app;
#[cfg(any(test, feature = "design-preview"))]
mod dev;
#[cfg(test)]
mod snapshots;
mod start_log;
mod ui;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui;
use pendevo_core::api::{Command, CoreHandle};
use pendevo_core::engine::{self, Repaint};
use pendevo_core::paths::Paths;
#[cfg(windows)]
use pendevo_core::tray::TrayService;

/// Minimum and default window size in logical points (UI rules 14).
pub const WINDOW_SIZE: [f32; 2] = [1100.0, 640.0];

/// The window's title bar and taskbar icon: the simplified drawing, which stays readable when
/// Windows scales it down to 16 to 32 pixels. pendevo.exe itself carries the full .ico.
const WINDOW_ICON: &[u8] = include_bytes!("../assets/pendevo-64.png");

/// How long the app waits for services to stop when it closes after its window: the closing
/// view's limit, after which it offers Close anyway. MySQL may need a while to shut down
/// gracefully, and a Set up HTTPS waits for Windows' trust dialog.
const EXIT_TIMEOUT: Duration = ui::closing::LIMIT;

/// The exit code of a start that hands over to another PenDevo (roadmap 27.3).
const HANDED_OVER_EXIT_CODE: u32 = pendevo_core::update::restart::HANDED_OVER_EXIT_CODE;

/// How long a new start waits for a PenDevo that is still closing before it opens.
const CLOSING_WAIT: Duration = Duration::from_secs(10);

/// The argument that opens PenDevo hidden in the tray (roadmap 22.1): the `pendevo` command
/// starts the app this way when it is not running.
const TRAY_ARGUMENT: &str = pendevo_core::command_pipe::launcher::TRAY_ARGUMENT;

fn main() -> eframe::Result {
    // Security review L5: DLLs load only from System32, before anything else can load one.
    #[cfg(windows)]
    if let Err(error) = pendevo_core::platform::windows::limit_dll_search() {
        eprintln!("PenDevo cannot limit where DLLs load from: {error}");
    }
    let mut start_log = start_log::StartLog::new();
    #[cfg(windows)]
    pendevo_core::platform::windows::disable_crash_dialog();

    #[cfg(feature = "design-preview")]
    {
        let arguments: Vec<String> = std::env::args().collect();
        if let Some(preview) = dev::preview::PreviewArgs::parse(&arguments) {
            return dev::preview::run(preview);
        }
    }

    let in_tray = std::env::args()
        .skip(1)
        .any(|argument| argument == TRAY_ARGUMENT);

    let paths = match Paths::resolve() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("PenDevo cannot use its data folder: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = pendevo_core::applog::init(&paths) {
        eprintln!("PenDevo cannot open its log: {error}");
    }
    // One PenDevo per Windows session: a second start shows the running one (or asks, when
    // it runs from another folder) and ends. A PenDevo that is still closing is waited for,
    // and this one opens once it has ended. When the lock cannot be created at all,
    // PenDevo still runs.
    let instance_lock =
        match pendevo_core::single_instance::claim_after_closing(&paths, CLOSING_WAIT) {
            Ok(pendevo_core::single_instance::Claim::First(lock)) => Some(lock),
            Ok(pendevo_core::single_instance::Claim::Taken(running)) => {
                let line = match &running {
                    Some(running) if running.closing => format!(
                        "Another PenDevo (process {}) is still closing; this start ends.",
                        running.pid
                    ),
                    Some(running) => format!(
                        "Another PenDevo (process {}) runs; this start shows it and ends.",
                        running.pid
                    ),
                    None => "Another PenDevo runs; this start ends.".to_owned(),
                };
                pendevo_core::applog::info(&line);
                // A start in the tray (by the pendevo command) shows nothing: the running
                // PenDevo answers the command itself.
                if !in_tray {
                    pendevo_core::single_instance::handle_second_start(&paths, running.as_ref());
                }
                // The exit code tells the pendevo command and an update's watch that another
                // PenDevo carries on (roadmap 27.3).
                std::process::exit(HANDED_OVER_EXIT_CODE.cast_signed());
            }
            Err(error) => {
                eprintln!("PenDevo cannot check for another running copy: {error}");
                None
            }
        };
    // An update in progress (roadmap 27.3): the new version counts its starts, and goes back
    // to the old files by itself when an earlier start of it never loaded.
    #[cfg(windows)]
    match pendevo_core::update::restart::at_launch(paths.data(), pendevo_core::VERSION) {
        pendevo_core::update::restart::LaunchCheck::Continue => {}
        pendevo_core::update::restart::LaunchCheck::Exit => {
            pendevo_core::applog::info(
                "An update goes back to the version before it; this start ends.",
            );
            std::process::exit(HANDED_OVER_EXIT_CODE.cast_signed());
        }
        pendevo_core::update::restart::LaunchCheck::Reopen(app) => {
            drop(instance_lock);
            if let Err(error) = pendevo_core::platform::windows::start_on_its_own(&app, &[]) {
                eprintln!("PenDevo cannot start {}: {error}", app.display());
            }
            std::process::exit(HANDED_OVER_EXIT_CODE.cast_signed());
        }
    }
    #[cfg(feature = "release-test")]
    pendevo_core::update::restart::end_when_test_asks();
    // The engine asks for a repaint after each snapshot; the egui context exists only once
    // the window is up, so it is handed over when the app is created.
    let context: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    let repaint_context = Arc::clone(&context);
    // The tray icon follows every snapshot too (tooltip, crash notifications); it is made once
    // the engine thread runs, and removed as soon as the window has closed.
    #[cfg(windows)]
    let tray_slot: Arc<Mutex<Option<Arc<TrayService>>>> = Arc::new(Mutex::new(None));
    #[cfg(windows)]
    let repaint_tray = Arc::clone(&tray_slot);
    let repaint: Repaint = Arc::new(move || {
        if let Some(context) = repaint_context.get() {
            context.request_repaint();
        }
        #[cfg(windows)]
        {
            let tray = match repaint_tray.lock() {
                Ok(slot) => slot.clone(),
                Err(poisoned) => poisoned.into_inner().clone(),
            };
            if let Some(tray) = tray {
                tray.snapshot_changed();
            }
        }
    });
    start_log.mark("before engine");
    // The engine loads on its own thread; the window opens meanwhile and shows the Loading
    // state until the first full snapshot (design updates W).
    let core = match engine::start_with_update_checks(paths.clone(), repaint) {
        Ok(core) => core,
        Err(error) => {
            eprintln!("PenDevo cannot start its engine: {error}");
            std::process::exit(1);
        }
    };
    let exit_handle = core.clone();
    start_log.mark("engine thread");

    // The pendevo command talks to this PenDevo over a pipe only this Windows user can open.
    // Without it the app still runs; only the command cannot reach it. The engine gets the
    // keeper, so the Terminal PATH page can say who holds the pipe and try again.
    #[cfg(windows)]
    let command_pipe = pendevo_core::command_pipe::PipeKeeper::start(core.clone());
    #[cfg(windows)]
    core.send(pendevo_core::api::Command::AttachCommandPipe(Arc::clone(
        &command_pipe,
    )));

    // The tray's Quit PenDevo sets this and wakes the window, which then stops everything.
    let tray_quit = Arc::new(AtomicBool::new(false));
    // Set by the closing view's Close anyway: the window closed before everything stopped.
    let closed_anyway = Arc::new(AtomicBool::new(false));
    let app_closed_anyway = Arc::clone(&closed_anyway);
    #[cfg(windows)]
    let tray = {
        let quit_flag = Arc::clone(&tray_quit);
        let quit_context = Arc::clone(&context);
        let on_quit = Box::new(move || {
            quit_flag.store(true, Ordering::SeqCst);
            if let Some(context) = quit_context.get() {
                context.request_repaint();
            }
        });
        match TrayService::start(core.clone(), on_quit) {
            Ok(tray) => {
                let tray = Arc::new(tray);
                set_tray(&tray_slot, Some(Arc::clone(&tray)));
                Some(tray)
            }
            Err(error) => {
                eprintln!("PenDevo cannot add its tray icon: {error}");
                None
            }
        }
    };

    start_log.mark("tray");

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("PenDevo")
        .with_inner_size(WINDOW_SIZE)
        .with_min_inner_size(WINDOW_SIZE);
    // Without an icon of its own, eframe would show egui's logo in the title bar and taskbar.
    match eframe::icon_data::from_png_bytes(WINDOW_ICON) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(error) => eprintln!("PenDevo cannot load its window icon: {error}"),
    }
    let options = eframe::NativeOptions {
        viewport,
        // eframe keeps the window's size and position in this file and restores them on
        // the next start.
        persist_window: true,
        persistence_path: Some(paths.data().join("window.ron")),
        // OpenGL, not wgpu: on Windows a wgpu surface can stop showing new frames after a
        // fast window resize while the app keeps drawing (gfx-rs/wgpu#10781), which looks
        // like a hung window.
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let result = eframe::run_native(
        "PenDevo",
        options,
        Box::new(move |creation_context| {
            let _ = context.set(creation_context.egui_ctx.clone());
            start_log.mark("window");
            let app = app::PenDevoApp::new(&creation_context.egui_ctx, core)
                .with_start_log(start_log)
                .with_quiet_loading()
                .with_rows_closed_at_open()
                .with_closed_anyway(app_closed_anyway);
            // Opened in the tray: the window stays hidden until the tray icon shows it.
            // Without a tray icon the window is shown, or there would be no way to reach
            // PenDevo.
            #[cfg(windows)]
            let app = match tray {
                Some(tray) if in_tray => app.with_tray(tray, tray_quit).with_hidden_start(),
                Some(tray) => app.with_tray(tray, tray_quit),
                None => app,
            };
            #[cfg(not(windows))]
            drop(tray_quit);
            Ok(Box::new(app))
        }),
    );
    // The window is gone: so is the tray icon. A new start from now on waits for this one to
    // end instead of trying to show its window.
    #[cfg(windows)]
    set_tray(&tray_slot, None);
    if let Some(lock) = &instance_lock {
        lock.mark_closing();
    }
    // Update and restart: the new files are in place and everything has stopped.
    let restart = exit_handle.snapshot().update.restart;
    if exit_handle.stop_loading() {
        // Closed while the engine loaded: it starts nothing and ends after its current step.
        exit_handle.wait_for_engine_end(EXIT_TIMEOUT);
    } else if closed_anyway.load(Ordering::SeqCst) {
        // Close anyway: what still runs ends with this process, through its Job Object.
        pendevo_core::applog::info(&closed_anyway_line(&exit_handle.snapshot()));
    } else if !stop_services(&exit_handle, EXIT_TIMEOUT) {
        // The limit passed: like Close anyway, what still runs ends with this process.
        pendevo_core::applog::info(&closed_anyway_line(&exit_handle.snapshot()));
    }
    #[cfg(windows)]
    command_pipe.stop();
    drop(instance_lock);
    // The last work of the old version: start the new one and go back when it does not load.
    #[cfg(windows)]
    if restart {
        pendevo_core::update::restart::restart_and_watch(paths.data());
    }
    #[cfg(not(windows))]
    let _ = restart;
    result
}

/// Puts the tray icon in the slot the engine's repaint reads, or takes it out, which removes
/// the icon once the app has dropped its own copy.
///
/// * `slot` - the slot.
/// * `tray` - the tray icon, or `None`.
#[cfg(windows)]
fn set_tray(slot: &Mutex<Option<Arc<TrayService>>>, tray: Option<Arc<TrayService>>) {
    match slot.lock() {
        Ok(mut guard) => *guard = tray,
        Err(poisoned) => *poisoned.into_inner() = tray,
    }
}

/// Returns the log line of a Close anyway: what was still stopping or cancelling.
///
/// * `snapshot` - the engine's latest snapshot.
fn closed_anyway_line(snapshot: &pendevo_core::api::Snapshot) -> String {
    let mut left: Vec<String> = Vec::new();
    for task in &snapshot.tasks {
        if task.state == pendevo_core::api::TaskState::Running {
            left.push(ui::format::task_title(&task.kind));
        }
    }
    if let Some(closing) = &snapshot.closing {
        left.extend(closing.waiting_for.iter().cloned());
    }
    format!(
        "Closed anyway after the closing time limit; ended with PenDevo: {}",
        if left.is_empty() {
            "nothing".to_owned()
        } else {
            left.join(", ")
        }
    )
}

/// Stops every service before the process exits (spec: "Shutdown order") and waits until
/// the engine reports that all of them have stopped, or the limit has passed.
///
/// * `core` - the handle to the engine.
/// * `limit` - how long to wait: [`EXIT_TIMEOUT`], the closing view's limit.
///
/// Returns whether everything stopped within the limit.
fn stop_services(core: &CoreHandle, limit: Duration) -> bool {
    core.send(Command::StopAllForExit);
    let started = Instant::now();
    loop {
        let snapshot = core.snapshot();
        if let Some(closing) = &snapshot.closing
            && closing.done
        {
            return true;
        }
        if started.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wait after the window has closed follows the closing view's 2-minute limit, and
    /// says when it gave up, so the closing is logged like a Close anyway.
    #[test]
    fn the_exit_wait_follows_the_closing_limit() {
        assert_eq!(EXIT_TIMEOUT, ui::closing::LIMIT);
        let snapshot = Arc::new(std::sync::RwLock::new(Arc::new(
            pendevo_core::api::Snapshot::default(),
        )));
        let (sender, receiver) = std::sync::mpsc::channel();
        let core = CoreHandle::new(sender, Arc::clone(&snapshot));
        assert!(!stop_services(&core, Duration::from_millis(50)));
        assert!(matches!(receiver.try_recv(), Ok(Command::StopAllForExit)));

        let mut done = pendevo_core::api::Snapshot::default();
        done.closing = Some(pendevo_core::api::Closing {
            done: true,
            ..Default::default()
        });
        *snapshot.write().unwrap() = Arc::new(done);
        assert!(stop_services(&core, Duration::from_millis(50)));
    }
}
