// 1.1r: the popup under Copy link of a shared project, with the link's QR code.

//! The popup that Copy link opens in the blue bar of a shared project (design updates O.8):
//! "Link copied", the QR code of the public address, the address and a hint to scan it with a
//! phone. The QR code is made here from the address and drawn as rectangles, so it stays sharp
//! at any scale. The popup closes on a click outside it, on Esc and when the share ends.

use eframe::egui::{
    self, Align, CornerRadius, Margin, Mesh, Popup, PopupCloseBehavior, Rect, RectAlign, Response,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, text::LayoutJob,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::Snapshot;
use pendevo_core::project::ProjectId;

use crate::app::UiState;
use crate::ui::pen;
use crate::ui::theme::theme;

/// About the side of the QR code's white square, quiet zone included, in points; the real side
/// is a whole number of pixels per module (see [`module_size`]).
pub const QR_SIZE: f32 = 180.0;

/// The light modules around the code that a reader needs to find it (the QR standard asks for 4).
pub const QUIET_ZONE: usize = 4;

/// The width of the popup's content, in points.
const CONTENT_WIDTH: f32 = 212.0;

/// The dark and light modules of a QR code, without its quiet zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrModules {
    /// The number of modules on each side.
    pub width: usize,
    /// Whether each module is dark, row by row from the top left.
    pub dark: Vec<bool>,
}

impl QrModules {
    /// Makes the QR code of a text, with medium error correction.
    ///
    /// * `text` - the text to put in the code, here a public address.
    ///
    /// Returns the modules, or `None` when the text is too long for a QR code.
    pub fn of(text: &str) -> Option<Self> {
        let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
        let dark = code
            .to_colors()
            .into_iter()
            .map(|color| color == qrcode::Color::Dark)
            .collect();
        Some(Self {
            width: code.width(),
            dark,
        })
    }

    /// Returns whether the module in a column and row is dark.
    ///
    /// * `column` - the column, counted from 0 at the left.
    /// * `row` - the row, counted from 0 at the top.
    pub fn is_dark(&self, column: usize, row: usize) -> bool {
        self.dark
            .get(row * self.width + column)
            .copied()
            .unwrap_or(false)
    }
}

/// The popup of a shared project's Copy link, while it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenShareQr {
    /// The shared project.
    pub project: ProjectId,
    /// The public address the popup shows.
    pub url: String,
}

/// Closes the popup when its project's share has ended or has another address now.
///
/// * `state` - the UI state with the open popup.
/// * `snapshot` - the core's latest snapshot.
pub fn forget_ended(state: &mut UiState, snapshot: &Snapshot) {
    let Some(open) = &state.projects.share_qr else {
        return;
    };
    let live = snapshot
        .projects
        .iter()
        .find(|project| project.project.name == open.project)
        .and_then(|project| project.share.as_ref())
        .and_then(|share| share.url.as_ref());
    if live != Some(&open.url) {
        state.projects.share_qr = None;
    }
}

/// Draws the popup under Copy link when it is open for this project.
///
/// * `button` - Copy link's response.
/// * `state` - the UI state; `state.projects.share_qr` says which popup is open.
/// * `project` - the shared project.
/// * `copied_now` - Copy link was clicked on this frame, so the popup stays open.
pub fn show(button: &Response, state: &mut UiState, project: &ProjectId, copied_now: bool) {
    let Some(open_for) = state.projects.share_qr.clone() else {
        return;
    };
    if open_for.project != *project {
        return;
    }
    let mut open = true;
    Popup::from_response(button)
        .id(egui::Id::unique(("share-qr", project)))
        .open_bool(&mut open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(RectAlign::BOTTOM_START)
        .align_alternatives(&[RectAlign::TOP_START, RectAlign::BOTTOM_END])
        .gap(4.0)
        .width(CONTENT_WIDTH + 2.0 * 14.0 + 2.0)
        .frame(pen::popup_frame(Margin::same(14)))
        .show(|ui| contents(ui, &open_for.url));
    if !open && !copied_now {
        state.projects.share_qr = None;
    }
}

/// Draws what the popup holds: "Link copied", the QR code, the address and the hint.
///
/// * `ui` - the popup.
/// * `url` - the public address.
fn contents(ui: &mut Ui, url: &str) {
    let theme = theme();
    ui.set_width(CONTENT_WIDTH);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        pen::text(ui, icon::CHECK_CIRCLE, theme.body(16.0), theme.ok);
        pen::text(ui, "Link copied", theme.bold(13.0), theme.ink);
    });
    ui.add_space(10.0);
    if let Some(modules) = QrModules::of(url) {
        let module = module_size(&modules, ui.ctx().pixels_per_point());
        let side = module * count_as_f32(modules.width + 2 * QUIET_ZONE);
        let (row, _) = ui.allocate_exact_size(Vec2::new(CONTENT_WIDTH, side), Sense::hover());
        let corner = row.center_top() - Vec2::new(side / 2.0, 0.0);
        paint_qr(ui, corner, module, &modules);
        ui.add_space(10.0);
    }
    let mut job = LayoutJob::simple(url.to_owned(), theme.mono(12.0), theme.ink, CONTENT_WIDTH);
    job.wrap.break_anywhere = true;
    job.halign = Align::Center;
    let galley = ui.painter().layout_job(job);
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(CONTENT_WIDTH, galley.size().y), Sense::hover());
    ui.painter().galley(rect.center_top(), galley, theme.ink);
    ui.add_space(4.0);
    let hint = ui.painter().layout_no_wrap(
        "Or scan it with your phone's camera".to_owned(),
        theme.body(12.0),
        theme.muted,
    );
    let (rect, _) = ui.allocate_exact_size(Vec2::new(CONTENT_WIDTH, hint.size().y), Sense::hover());
    let left = rect.center().x - hint.size().x / 2.0;
    ui.painter()
        .galley(egui::pos2(left, rect.top()), hint, theme.muted);
}

/// Returns the side of one module in points: a whole number of pixels, so the code stays
/// sharp, chosen so the code with its quiet zone is about [`QR_SIZE`] points.
///
/// * `modules` - the QR code.
/// * `pixels_per_point` - the screen's scale.
pub fn module_size(modules: &QrModules, pixels_per_point: f32) -> f32 {
    let side = count_as_f32(modules.width + 2 * QUIET_ZONE);
    let pixels = (QR_SIZE * pixels_per_point / side).round().max(1.0);
    pixels / pixels_per_point
}

/// Paints a QR code in a white square with a thin border: dark modules on white with the
/// quiet zone of [`QUIET_ZONE`] modules.
///
/// * `ui` - where to paint.
/// * `corner` - the top left corner of the white square.
/// * `module` - the side of one module in points.
/// * `modules` - the QR code.
fn paint_qr(ui: &Ui, corner: egui::Pos2, module: f32, modules: &QrModules) {
    let theme = theme();
    let painter = ui.painter();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let corner = egui::pos2(
        (corner.x * pixels_per_point).round() / pixels_per_point,
        (corner.y * pixels_per_point).round() / pixels_per_point,
    );
    let side = module * count_as_f32(modules.width + 2 * QUIET_ZONE);
    painter.rect(
        Rect::from_min_size(corner, Vec2::splat(side)),
        CornerRadius::same(6),
        theme.surface,
        Stroke::new(theme.stroke_line, theme.line),
        StrokeKind::Inside,
    );
    let quiet = module * count_as_f32(QUIET_ZONE);
    let origin = corner + Vec2::splat(quiet);
    // One mesh without anti-aliasing, so modules side by side leave no hairline between them.
    let mut mesh = Mesh::default();
    for row in 0..modules.width {
        for column in 0..modules.width {
            if modules.is_dark(column, row) {
                let min =
                    origin + Vec2::new(count_as_f32(column) * module, count_as_f32(row) * module);
                mesh.add_colored_rect(Rect::from_min_size(min, Vec2::splat(module)), theme.ink);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Turns a small module count into points.
///
/// * `count` - a number of modules; a QR code has at most 177 on a side.
fn count_as_f32(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

#[cfg(test)]
mod tests {
    use super::{QUIET_ZONE, QrModules, count_as_f32, module_size};

    /// Draws the modules as a greyscale picture, `scale` pixels per module with the quiet zone,
    /// and reads it back the way a phone camera would.
    ///
    /// * `modules` - the QR code.
    /// * `scale` - pixels per module.
    ///
    /// Returns the texts of the codes found.
    fn read_back(modules: &QrModules, scale: usize) -> Vec<String> {
        let side = (modules.width + 2 * QUIET_ZONE) * scale;
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| {
            let column = (x / scale).checked_sub(QUIET_ZONE);
            let row = (y / scale).checked_sub(QUIET_ZONE);
            match (column, row) {
                (Some(column), Some(row))
                    if column < modules.width
                        && row < modules.width
                        && modules.is_dark(column, row) =>
                {
                    0
                }
                _ => 255,
            }
        });
        image
            .detect_grids()
            .into_iter()
            .map(|grid| grid.decode().unwrap().1)
            .collect()
    }

    /// The QR code of each kind of share address (own domain and quick link) reads back as
    /// that address.
    #[test]
    fn the_qr_code_of_a_share_address_reads_back_as_the_address() {
        for url in [
            "https://shop-api.example.com",
            "https://loose-maple-reports-bit.trycloudflare.com",
        ] {
            let modules = QrModules::of(url).unwrap();
            assert_eq!(modules.dark.len(), modules.width * modules.width);
            assert_eq!(read_back(&modules, 4), vec![url.to_owned()]);
        }
    }

    /// Each module is a whole number of pixels, and the code with its quiet zone stays about
    /// 180 points on every common screen scale.
    #[test]
    fn modules_are_whole_pixels_and_the_code_is_about_180_points() {
        for url in [
            "https://shop-api.example.com",
            "https://loose-maple-reports-bit.trycloudflare.com",
        ] {
            let modules = QrModules::of(url).unwrap();
            for pixels_per_point in [1.0_f32, 1.25, 1.5, 2.0] {
                let module = module_size(&modules, pixels_per_point);
                let pixels = module * pixels_per_point;
                assert!(
                    (pixels - pixels.round()).abs() < 1e-4,
                    "{url} at {pixels_per_point}"
                );
                let side = module * count_as_f32(modules.width + 2 * QUIET_ZONE);
                assert!(
                    (160.0..=200.0).contains(&side),
                    "{url} at {pixels_per_point}: {side}"
                );
            }
        }
    }
}
