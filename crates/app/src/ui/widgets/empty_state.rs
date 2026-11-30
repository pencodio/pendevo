// 1.1h and the empty Projects list: hatched empty states.

//! The hatched area of an empty state with its content centred in it (spec: UI rules →
//! Visual style: hatching only in empty states).

use eframe::egui::{Align, CornerRadius, Layout, Rect, StrokeKind, Ui, UiBuilder};

use crate::ui::pen;
use crate::ui::theme::theme;

/// Paints a bordered, hatched area and draws its content centred in it.
///
/// * `ui` - the ui to draw in.
/// * `rect` - the area.
/// * `content` - draws what sits in the middle.
pub fn show(ui: &mut Ui, rect: Rect, content: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(theme.radius_card), theme.paper);
    pen::hatch(painter, rect.shrink(1.0));
    painter.rect_stroke(
        rect,
        CornerRadius::same(theme.radius_card),
        theme.line_stroke(),
        StrokeKind::Inside,
    );
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(16.0))
            .layout(Layout::top_down(Align::Center).with_main_align(Align::Center)),
    );
    content(&mut inner);
}
