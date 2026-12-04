//! `pendevo.exe --preview <screen> --screenshot <file.png>` (spec: Design files and the
//! preview loop): opens one design screen with the fixtures at the screen's size, waits a few
//! frames, saves a screenshot and exits.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use eframe::egui;
use pendevo_core::api::CoreHandle;

use crate::app::PenDevoApp;
use crate::dev::fixtures;

/// Frames drawn before the screenshot, so popups and cached sizes have settled.
const FRAMES_BEFORE_SCREENSHOT: u32 = 8;

/// The command line of a preview run.
#[derive(Debug, Clone)]
pub struct PreviewArgs {
    pub screen: String,
    pub screenshot: Option<PathBuf>,
}

impl PreviewArgs {
    /// Reads `--preview <screen>` and `--screenshot <file>` from the arguments.
    ///
    /// * `arguments` - the program's arguments, the program name first.
    ///
    /// Returns `None` when `--preview` is not given.
    pub fn parse(arguments: &[String]) -> Option<PreviewArgs> {
        let mut screen = None;
        let mut screenshot = None;
        let mut index = 1;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--preview" => {
                    screen = arguments.get(index + 1).cloned();
                    index += 1;
                }
                "--screenshot" => {
                    screenshot = arguments.get(index + 1).map(PathBuf::from);
                    index += 1;
                }
                _ => {}
            }
            index += 1;
        }
        screen.map(|screen| PreviewArgs { screen, screenshot })
    }
}

/// Runs the preview window.
///
/// * `arguments` - what to show and where to save it.
pub fn run(arguments: PreviewArgs) -> eframe::Result {
    let size = fixtures::screen_size(&arguments.screen);
    let snapshot = fixtures::snapshot(&arguments.screen);
    let (sender, _receiver) = std::sync::mpsc::channel();
    let core = CoreHandle::new(sender, Arc::new(RwLock::new(Arc::new(snapshot))));
    // A screenshot needs the exact design size; a preview to look at behaves like the app.
    let capture = arguments.screenshot.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("PenDevo preview {}", arguments.screen))
        .with_inner_size(size)
        .with_resizable(!capture);
    if !capture {
        viewport = viewport.with_min_inner_size(crate::WINDOW_SIZE);
    }
    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        // The same renderer as the app (see main.rs).
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "PenDevo preview",
        options,
        Box::new(move |creation_context| {
            let context = &creation_context.egui_ctx;
            if capture {
                // Draw at one pixel per point so the screenshot matches the design PNGs.
                let native = context.native_pixels_per_point().unwrap_or(1.0);
                context.set_zoom_factor(1.0 / native);
            }
            let mut app = PenDevoApp::new(context, core);
            app.stops_services_on_close = false;
            if capture {
                // Popups fade in; the screenshot is taken before that would finish.
                context.all_styles_mut(|style| style.animation_time = 0.0);
            }
            fixtures::set_up(&arguments.screen, &mut app.state);
            Ok(Box::new(PreviewApp {
                app,
                arguments,
                size,
                frames: 0,
                requested: false,
            }))
        }),
    )
}

struct PreviewApp {
    app: PenDevoApp,
    arguments: PreviewArgs,
    size: [f32; 2],
    frames: u32,
    requested: bool,
}

impl eframe::App for PreviewApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        let capture = self.arguments.screenshot.is_some();
        if capture && self.frames == 0 {
            // With zoom 1/native, one point is one physical pixel: ask for the window size in
            // the new points.
            context.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.size.into()));
        }
        eframe::App::ui(&mut self.app, ui, frame);
        self.frames += 1;
        if self.frames < FRAMES_BEFORE_SCREENSHOT || self.requested {
            context.request_repaint();
            return;
        }
        let Some(path) = self.arguments.screenshot.clone() else {
            return;
        };
        self.requested = true;
        let closer = context.clone();
        context.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |image| {
                let [width, height] = image.size;
                let mut rgba = Vec::with_capacity(width * height * 4);
                for pixel in &image.pixels {
                    rgba.extend_from_slice(&pixel.to_srgba_unmultiplied());
                }
                match crate::dev::png::write_rgba(&path, width, height, &rgba) {
                    Ok(()) => println!("{} ({width}x{height})", path.display()),
                    Err(error) => eprintln!("Cannot write {}: {error}", path.display()),
                }
                closer.send_viewport_cmd(egui::ViewportCommand::Close);
                closer.request_repaint();
            }),
        ));
        context.request_repaint();
    }

    /// Never keeps egui's memory (scroll positions, open popups) between previews, so each
    /// screenshot starts from the fixtures alone.
    fn persist_egui_memory(&self) -> bool {
        false
    }
}
