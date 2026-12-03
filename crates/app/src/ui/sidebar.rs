// Every screen: the left navigation panel (1.1 to 5.1).

//! The sidebar: the app name and one item per page (spec: UI rules 8 and 15). It stays 200
//! points wide at any window size.

use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;

use crate::app::{NavItem, UiState};
use crate::ui::theme::theme;

/// Draws the sidebar's content. The caller has set up the panel with its fill.
///
/// * `ui` - the panel's ui.
/// * `state` - the UI state; a click changes its page.
/// * `locked` - PenDevo is still loading: every item but Projects is greyed out and cannot be
///   clicked (design updates W).
pub fn show(ui: &mut Ui, state: &mut UiState, locked: bool) {
    let theme = theme();
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(20.0);
    // App name: a 28 pt blue square with "Pd", then "PenDevo" in SemiBold.
    let (logo_row, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
    let logo = Rect::from_center_size(
        Pos2::new(logo_row.left() + 8.0 + 14.0, logo_row.center().y),
        Vec2::splat(28.0),
    );
    let painter = ui.painter();
    painter.rect_filled(
        logo,
        CornerRadius::same(theme.radius_control),
        theme.primary,
    );
    painter.text(
        logo.center(),
        Align2::CENTER_CENTER,
        "Pd",
        theme.body(13.0),
        theme.on_primary,
    );
    painter.text(
        Pos2::new(logo.right() + 10.0, logo.center().y),
        Align2::LEFT_CENTER,
        "PenDevo",
        theme.bold(20.0),
        theme.ink,
    );
    ui.add_space(25.0);

    let current = state.page.nav_item();
    let items = [
        (NavItem::Projects, icon::FOLDER, "Projects"),
        (NavItem::Databases, icon::DATABASE, "Databases"),
        (NavItem::Services, icon::ENVELOPE_SIMPLE, "Services"),
        (NavItem::Components, icon::CUBE, "Components"),
        (
            NavItem::TerminalPath,
            icon::TERMINAL_WINDOW,
            "Terminal PATH",
        ),
        (NavItem::Settings, icon::SLIDERS_HORIZONTAL, "Settings"),
    ];
    for (item, glyph, label) in items {
        let usable = !locked || item == NavItem::Projects;
        let sense = if usable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), sense);
        let active = current == item;
        let hovered = usable && response.hovered();
        let mut painter = ui.painter().clone();
        if !usable {
            painter.multiply_opacity(crate::ui::pages::projects::loading::LOCKED_OPACITY);
        }
        if active {
            painter.rect_filled(
                rect,
                CornerRadius::same(theme.radius_control),
                theme.primary_tint,
            );
        } else if hovered {
            painter.rect_filled(rect, CornerRadius::same(theme.radius_control), theme.chip);
        }
        let color = if active {
            theme.primary_dark
        } else if hovered {
            theme.ink
        } else {
            theme.ink2
        };
        painter.text(
            Pos2::new(rect.left() + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            glyph,
            theme.body(18.0),
            color,
        );
        painter.text(
            Pos2::new(rect.left() + 38.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            theme.body(14.0),
            color,
        );
        if response.clicked() {
            state.navigate(item.page());
        }
        if usable {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        ui.add_space(4.0);
    }
}
