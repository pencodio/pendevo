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
mod ui;

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui;
use pendevo_core::api::{Command, CoreHandle};
use pendevo_core::engine::{self, Repaint};
use pendevo_core::paths::Paths;

/// Minimum and default window size in logical points (UI rules 14).
pub const WINDOW_SIZE: [f32; 2] = [1100.0, 640.0];

/// The window's title bar and taskbar icon: the simplified drawing, which stays readable when
/// Windows scales it down to 16 to 32 pixels. pendevo.exe itself carries the full .ico.
const WINDOW_ICON: &[u8] = include_bytes!("../assets/pendevo-64.png");

/// How long the app waits for services to stop when it closes. MySQL may need a while to
/// shut down gracefully.
const EXIT_TIMEOUT: Duration = Duration::from_secs(60);

fn main() -> eframe::Result {
    #[cfg(windows)]
    pendevo_core::platform::windows::disable_crash_dialog();

    #[cfg(feature = "design-preview")]
    {
        let arguments: Vec<String> = std::env::args().collect();
        if let Some(preview) = dev::preview::PreviewArgs::parse(&arguments) {
            return dev::preview::run(preview);
        }
    }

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
    // it runs from another folder) and ends. When the lock cannot be created at all,
    // PenDevo still runs.
    let instance_lock = match pendevo_core::single_instance::claim(&paths) {
        Ok(pendevo_core::single_instance::Claim::First(lock)) => Some(lock),
        Ok(pendevo_core::single_instance::Claim::Taken(running)) => {
            pendevo_core::single_instance::handle_second_start(&paths, running.as_ref());
            return Ok(());
        }
        Err(error) => {
            eprintln!("PenDevo cannot check for another running copy: {error}");
            None
        }
    };
    // The engine asks for a repaint after each snapshot; the egui context exists only once
    // the window is up, so it is handed over when the app is created.
    let context: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    let repaint_context = Arc::clone(&context);
    let repaint: Repaint = Arc::new(move || {
        if let Some(context) = repaint_context.get() {
            context.request_repaint();
        }
    });
    let core = match engine::start(paths.clone(), repaint) {
        Ok(core) => core,
        Err(error) => {
            eprintln!("PenDevo cannot start its engine: {error}");
            std::process::exit(1);
        }
    };
    let exit_handle = core.clone();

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
            Ok(Box::new(app::PenDevoApp::new(
                &creation_context.egui_ctx,
                core,
            )))
        }),
    );
    stop_services(&exit_handle);
    drop(instance_lock);
    result
}

/// Stops every service before the process exits (spec: "Shutdown order") and waits until
/// the engine reports that all of them have stopped, or [`EXIT_TIMEOUT`] has passed.
///
/// * `core` - the handle to the engine.
fn stop_services(core: &CoreHandle) {
    core.send(Command::StopAllForExit);
    let started = Instant::now();
    while started.elapsed() < EXIT_TIMEOUT {
        let snapshot = core.snapshot();
        if let Some(closing) = &snapshot.closing
            && closing.done
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
