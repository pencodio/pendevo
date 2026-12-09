// tray (a preview variant): the tray icon's right-click menu, with Projects open.

//! A picture of the tray menu for the user guide (roadmap 23.7a). The real menu is a Windows
//! menu that `pendevo_core::platform::windows` opens, which a screenshot of the window cannot
//! show, so the design preview draws the same lines, built by [`pendevo_core::tray::menu`]
//! from the snapshot, in the look of a Windows 11 menu at the bottom right of the window.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Order, Pos2, Rect, Shadow, Stroke, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::Snapshot;
use pendevo_core::tray::{MenuItem, menu};

use crate::ui::theme::theme;

/// Width of the main menu and of the open submenu.
const MENU_WIDTH: f32 = 220.0;
/// Height of one line, and of a separator.
const LINE_HEIGHT: f32 = 30.0;
const SEPARATOR_HEIGHT: f32 = 9.0;
/// Space between the menu's edge and its lines.
const PADDING: f32 = 4.0;
/// The submenu that is drawn open.
const OPEN_SUBMENU: &str = "Projects";

/// Draws the tray menu of a snapshot over the window, with the Projects submenu open to its
/// left.
///
/// * `context` - the egui context.
/// * `snapshot` - what the menu lists.
pub fn show(context: &egui::Context, snapshot: &Snapshot) {
    let items = menu(snapshot).items;
    let screen = context.content_rect();
    let height = menu_height(&items);
    let main = Rect::from_min_size(
        Pos2::new(
            screen.right() - MENU_WIDTH - 16.0,
            screen.bottom() - height - 16.0,
        ),
        Vec2::new(MENU_WIDTH, height),
    );
    let painter = context.layer_painter(egui::LayerId::new(
        Order::Foreground,
        egui::Id::unique("preview-tray-menu"),
    ));
    let mut top = main.top() + PADDING;
    let mut open_line = None;
    for item in &items {
        if let MenuItem::Submenu { text, .. } = item
            && text == OPEN_SUBMENU
        {
            open_line = Some(top);
        }
        top += item_height(item);
    }
    draw_menu(&painter, main, &items, Some(OPEN_SUBMENU));
    let Some(line_top) = open_line else {
        return;
    };
    let Some(MenuItem::Submenu { items: sub, .. }) = items
        .iter()
        .find(|item| matches!(item, MenuItem::Submenu { text, .. } if text == OPEN_SUBMENU))
    else {
        return;
    };
    let sub_height = menu_height(sub);
    let sub_top = (line_top - PADDING).min(screen.bottom() - sub_height - 16.0);
    let submenu = Rect::from_min_size(
        Pos2::new(main.left() - MENU_WIDTH + 4.0, sub_top),
        Vec2::new(MENU_WIDTH, sub_height),
    );
    draw_menu(&painter, submenu, sub, None);
}

/// Returns the height of a menu with its padding.
///
/// * `items` - its lines.
fn menu_height(items: &[MenuItem]) -> f32 {
    let mut height = PADDING * 2.0;
    for item in items {
        height += item_height(item);
    }
    height
}

/// Returns the height of one line.
///
/// * `item` - the line.
fn item_height(item: &MenuItem) -> f32 {
    match item {
        MenuItem::Separator => SEPARATOR_HEIGHT,
        _ => LINE_HEIGHT,
    }
}

/// Paints one menu: its box with a shadow, then each line.
///
/// * `painter` - the foreground painter.
/// * `rect` - the menu's box.
/// * `items` - its lines.
/// * `open` - the submenu line drawn as hovered, if any.
fn draw_menu(painter: &egui::Painter, rect: Rect, items: &[MenuItem], open: Option<&str>) {
    let theme = theme();
    let ink = Color32::from_rgb(0x1A, 0x1A, 0x1A);
    let disabled = Color32::from_rgb(0xA0, 0xA0, 0xA0);
    let shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(40),
    };
    painter.add(shadow.as_shape(rect, CornerRadius::same(8)));
    painter.rect(
        rect,
        CornerRadius::same(8),
        Color32::from_rgb(0xF9, 0xF9, 0xF9),
        Stroke::new(1.0, Color32::from_rgb(0xDD, 0xDD, 0xDD)),
        egui::StrokeKind::Inside,
    );
    let mut top = rect.top() + PADDING;
    for item in items {
        let line = Rect::from_min_size(
            Pos2::new(rect.left() + PADDING, top),
            Vec2::new(rect.width() - PADDING * 2.0, item_height(item)),
        );
        top += item_height(item);
        let (text, checked, enabled, bold, submenu) = match item {
            MenuItem::Separator => {
                let y = line.center().y;
                painter.line_segment(
                    [
                        Pos2::new(line.left() + 4.0, y),
                        Pos2::new(line.right() - 4.0, y),
                    ],
                    Stroke::new(1.0, Color32::from_rgb(0xE0, 0xE0, 0xE0)),
                );
                continue;
            }
            MenuItem::Action {
                text,
                checked,
                enabled,
                default,
                ..
            } => (text, *checked, *enabled, *default, false),
            MenuItem::Submenu { text, checked, .. } => (text, *checked, true, false, true),
        };
        if open == Some(text.as_str()) {
            painter.rect_filled(
                line,
                CornerRadius::same(4),
                Color32::from_rgb(0xEA, 0xEA, 0xEA),
            );
        }
        let color = if enabled { ink } else { disabled };
        let font: FontId = if bold {
            theme.bold(13.0)
        } else {
            theme.body(13.0)
        };
        if checked {
            painter.text(
                Pos2::new(line.left() + 14.0, line.center().y),
                Align2::CENTER_CENTER,
                icon::CHECK,
                theme.body(13.0),
                color,
            );
        }
        painter.text(
            Pos2::new(line.left() + 30.0, line.center().y),
            Align2::LEFT_CENTER,
            text,
            font,
            color,
        );
        if submenu {
            painter.text(
                Pos2::new(line.right() - 12.0, line.center().y),
                Align2::CENTER_CENTER,
                icon::CARET_RIGHT,
                theme.body(12.0),
                color,
            );
        }
    }
}
