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

use std::sync::{Arc, RwLock};

use eframe::egui;
use pendevo_core::api::{CoreHandle, Folders, Snapshot};
use pendevo_core::paths::Paths;
use pendevo_core::settings::Settings;

/// Minimum and default window size in logical points (UI rules 14).
pub const WINDOW_SIZE: [f32; 2] = [1100.0, 640.0];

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
    let settings = Settings::load(paths.data()).unwrap_or_default();
    // The core's engine comes in step 7.7; until then the app shows the folders and settings.
    let snapshot = Snapshot {
        folders: Folders {
            root: paths.root().to_path_buf(),
            data: paths.data().to_path_buf(),
            projects: settings
                .projects_folder
                .clone()
                .unwrap_or_else(|| paths.www().to_path_buf()),
            is_fallback: paths.is_fallback(),
            warnings: Vec::new(),
        },
        settings,
        ..Snapshot::default()
    };
    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PenDevo")
            .with_inner_size(WINDOW_SIZE)
            .with_min_inner_size(WINDOW_SIZE),
        persist_window: true,
        persistence_path: Some(paths.data().to_path_buf()),
        ..Default::default()
    };
    eframe::run_native(
        "PenDevo",
        options,
        Box::new(|creation_context| {
            Ok(Box::new(app::PenDevoApp::new(
                &creation_context.egui_ctx,
                core,
            )))
        }),
    )
}
