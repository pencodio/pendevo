// 3.2, 4.1: two cards side by side that share a height, a card beside two stacked cards, or one
// card across the row.

//! A row of two cards whose heights match (spec: UI rules 12). Each row remembers its taller
//! card from the previous frame and gives both cards that height; the first frame may show
//! them uneven.

use eframe::egui::{Align, Id, Layout, Margin, Ui, Vec2};

use crate::ui::pen;
use crate::ui::theme::theme;

/// Space between the two cards.
pub const GAP: f32 = 14.0;

/// Draws two cards side by side with the same height.
///
/// * `ui` - where to draw; the row takes its full width.
/// * `id` - a name for the row, unique on the page.
/// * `padding` - the cards' inner margin.
/// * `data` - what both cards change, such as a form; passed to each in turn.
/// * `left` - draws the left card's content.
/// * `right` - draws the right card's content.
pub fn pair<T>(
    ui: &mut Ui,
    id: &str,
    padding: Margin,
    data: &mut T,
    left: impl FnOnce(&mut Ui, &mut T),
    right: impl FnOnce(&mut Ui, &mut T),
) {
    let key = Id::unique(("card-row", id));
    let remembered: f32 = ui.data(|data| data.get_temp(key)).unwrap_or(0.0);
    // The width the page gave, not what is left: a card's border would widen the next row.
    let column = ((ui.max_rect().width() - GAP) / 2.0).floor();
    let inner_min = (remembered - padding.sum().y).max(0.0);
    let mut tallest: f32 = 0.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let first = one_card(ui, column, padding, inner_min, |ui| left(ui, data));
        let second = one_card(ui, column, padding, inner_min, |ui| right(ui, data));
        tallest = first.max(second);
    });
    if (tallest - remembered).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(key, tallest));
        ui.ctx().request_repaint();
    }
}

/// Draws a card on the left and two cards stacked on the right; the left card and the right
/// column share a height, and the lower right card takes up what is left.
///
/// * `ui` - where to draw; the row takes its full width.
/// * `id` - a name for the row, unique on the page.
/// * `padding` - the cards' inner margin.
/// * `data` - what the cards change, such as a form; passed to each in turn.
/// * `left` - draws the left card's content.
/// * `right_top` - draws the upper right card's content.
/// * `right_bottom` - draws the lower right card's content.
pub fn pair_with_stack<T>(
    ui: &mut Ui,
    id: &str,
    padding: Margin,
    data: &mut T,
    left: impl FnOnce(&mut Ui, &mut T),
    right_top: impl FnOnce(&mut Ui, &mut T),
    right_bottom: impl FnOnce(&mut Ui, &mut T),
) {
    let key = Id::unique(("card-row", id));
    let remembered: f32 = ui.data(|data| data.get_temp(key)).unwrap_or(0.0);
    let column = ((ui.max_rect().width() - GAP) / 2.0).floor();
    let inner_min = (remembered - padding.sum().y).max(0.0);
    let mut tallest: f32 = 0.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let first = one_card(ui, column, padding, inner_min, |ui| left(ui, data));
        let mut second = 0.0;
        ui.allocate_ui_with_layout(Vec2::new(column, 0.0), Layout::top_down(Align::Min), |ui| {
            let top = one_card(ui, column, padding, 0.0, |ui| right_top(ui, data));
            ui.add_space(GAP);
            let bottom_min = (remembered - top - GAP - padding.sum().y).max(0.0);
            let bottom = one_card(ui, column, padding, bottom_min, |ui| right_bottom(ui, data));
            second = top + GAP + bottom;
        });
        tallest = first.max(second);
    });
    if (tallest - remembered).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(key, tallest));
        ui.ctx().request_repaint();
    }
}

/// Draws one card alone on its row, as wide as the row.
///
/// * `ui` - where to draw.
/// * `padding` - the card's inner margin.
/// * `data` - what the card changes, such as a form.
/// * `content` - draws the card's content.
pub fn single<T>(
    ui: &mut Ui,
    padding: Margin,
    data: &mut T,
    content: impl FnOnce(&mut Ui, &mut T),
) {
    let width = ui.max_rect().width().floor();
    one_card(ui, width, padding, 0.0, |ui| content(ui, data));
}

/// Draws one card of a row.
///
/// * `ui` - the row.
/// * `width` - the card's width.
/// * `padding` - its inner margin.
/// * `inner_min` - the least height of its content.
/// * `content` - draws the content.
///
/// Returns the height the card needs for its content.
fn one_card(
    ui: &mut Ui,
    width: f32,
    padding: Margin,
    inner_min: f32,
    content: impl FnOnce(&mut Ui),
) -> f32 {
    let mut natural = 0.0;
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
        pen::card(padding).show(ui, |ui| {
            ui.set_width(width - padding.sum().x - 2.0 * theme().stroke_line);
            let content_height = ui.vertical(content).response.rect.height();
            natural = content_height + padding.sum().y;
            // Fill up to the row's height; set_min_height would add to the height instead.
            if inner_min > content_height {
                ui.add_space(inner_min - content_height);
            }
        });
    });
    natural
}
