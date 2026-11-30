//! PenDevo desktop app. Milestone 1 only opens an empty window at the minimum size, so the
//! build setup, binary size and build time can be measured. The screens come in milestone 7.

// Release builds open no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use eframe::egui;

/// Minimum and default window size in logical points (UI rules, Window size).
const WINDOW_SIZE: [f32; 2] = [1100.0, 640.0];

fn main() -> eframe::Result {
    #[cfg(windows)]
    pendevo_core::platform::windows::disable_crash_dialog();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PenDevo")
            .with_inner_size(WINDOW_SIZE)
            .with_min_inner_size(WINDOW_SIZE),
        ..Default::default()
    };
    eframe::run_native(
        "PenDevo",
        options,
        Box::new(|_creation_context| Ok(Box::new(PenDevoApp))),
    )
}

/// The app state. Empty until the screens are built.
struct PenDevoApp;

impl eframe::App for PenDevoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("PenDevo");
            ui.label("Milestone 1: workspace and process primitives.");
        });
    }
}
