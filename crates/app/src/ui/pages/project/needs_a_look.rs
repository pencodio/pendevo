// 1.3o: the one-line "This project needs a look" band, and its grey "Good to know" form for notes only.

//! The band of the project check on the project page (design updates BA.3 and BA.6): one
//! 32-point line under the header bands, above the tabs, with the first problem, "(+N more)"
//! and a Details button that opens the dialog. A project with only notes gets the same line in
//! grey. There is no close button: the band follows the last check.

use eframe::egui::{
    Align, Align2, CornerRadius, Layout, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
    text::{LayoutJob, TextFormat, TextWrapping},
};
use egui_phosphor::regular as icon;
use pendevo_core::api::ProjectView;

use crate::ui::pen::{ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::needs_a_look;

/// Height of the band.
const HEIGHT: f32 = 32.0;

/// Draws the band when the project has problems or notes.
///
/// * `ui` - the page, inside its 32-point margins.
/// * `view` - the project.
///
/// Returns true when Details was clicked.
pub fn band(ui: &mut Ui, view: &ProjectView) -> bool {
    let theme = theme();
    let problems = needs_a_look::problems(view);
    let notes = needs_a_look::notes(view);
    let (glyph, title, list, fill, ink) = if !problems.is_empty() {
        (
            icon::WARNING,
            "This project needs a look",
            problems,
            theme.warn_box,
            theme.warn_text,
        )
    } else if !notes.is_empty() {
        (icon::INFO, "Good to know", notes, theme.subtle, theme.ink2)
    } else {
        return false;
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::same(8), fill);

    // Details, 4 points from the right edge.
    let mut buttons = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(4.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    let details = buttons
        .add(PenButton::new("Details").size(ButtonSize::Small))
        .clicked();
    let text_right = buttons.min_rect().left() - 8.0;

    let icon_center = Pos2::new(rect.left() + 14.0 + 7.0, rect.center().y);
    painter.text(
        icon_center,
        Align2::CENTER_CENTER,
        glyph,
        theme.body(14.0),
        ink,
    );
    let text_left = icon_center.x + 7.0 + 8.0;
    let mut job = LayoutJob::default();
    job.append(title, 0.0, TextFormat::simple(theme.bold(12.0), ink));
    job.append(
        &format!(" · {}", needs_a_look::summary(&list)),
        0.0,
        TextFormat::simple(theme.body(12.0), ink),
    );
    job.wrap = TextWrapping {
        max_width: (text_right - text_left).max(0.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let text_rect = Rect::from_min_size(
        Pos2::new(text_left, rect.center().y - galley.size().y / 2.0),
        galley.size(),
    );
    painter.galley(text_rect.min, galley, ink);
    details
}
