// 1.1h and the empty Projects list: hatched empty states.

//! The hatched area of an empty state with its content centred in it (spec: UI rules →
//! Visual style: hatching only in empty states).

use eframe::egui::{Align, CornerRadius, Layout, Pos2, Rect, StrokeKind, Ui, UiBuilder};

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
    // The content's height is known only after it is drawn: place it by the height measured
    // on the previous frame, and ask for another frame when that height changed.
    let area = rect.shrink(16.0);
    let height_id = ui.scope_id().with("empty-state-height");
    let remembered: Option<f32> = ui.data(|data| data.get_temp(height_id));
    let top = match remembered {
        Some(height) => (area.center().y - height / 2.0).max(area.top()),
        None => area.top(),
    };
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(Pos2::new(area.left(), top), area.max))
            .layout(Layout::top_down(Align::Center)),
    );
    content(&mut inner);
    let height = inner.min_rect().height();
    if remembered != Some(height) {
        ui.data_mut(|data| data.insert_temp(height_id, height));
        ui.ctx().request_repaint();
    }
}
