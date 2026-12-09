// Every screen: the left navigation panel (1.1 to 5.1), with Update available (1.1p, 4.1f).

//! The sidebar: the app name and one item per page (spec: UI rules 8 and 15). It stays 200
//! points wide at any window size.

use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;

use crate::app::{NavItem, Page, UiState};
use crate::ui::pages::settings::SettingsTab;
use crate::ui::theme::theme;
use pendevo_core::update::check::AvailableUpdate;

/// Draws the sidebar's content. The caller has set up the panel with its fill.
///
/// * `ui` - the panel's ui.
/// * `state` - the UI state; a click changes its page.
/// * `locked` - PenDevo is still loading: every item but Projects is greyed out and cannot be
///   clicked (design updates W).
/// * `update` - a newer PenDevo to show at the bottom (Update available), if there is one.
pub fn show(ui: &mut Ui, state: &mut UiState, locked: bool, update: Option<&AvailableUpdate>) {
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
    if let Some(update) = update
        && !locked
    {
        update_badge(ui, state, update);
    }
}

/// Draws Update available at the bottom of the sidebar: a blue box with the new version. A
/// click opens Settings › General at its Updates group.
///
/// * `ui` - the sidebar.
/// * `state` - the UI state; a click changes its page.
/// * `update` - the newer release.
fn update_badge(ui: &mut Ui, state: &mut UiState, update: &AvailableUpdate) {
    let theme = theme();
    let area = ui.max_rect();
    let rect = Rect::from_min_max(
        Pos2::new(area.left(), area.bottom() - 16.0 - 52.0),
        Pos2::new(area.right(), area.bottom() - 16.0),
    );
    let response = ui
        .interact(rect, ui.scope_id().with("update-available"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let response = response.accessible_name("Update available");
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), theme.primary_tint);
    if response.hovered() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            egui::Stroke::new(1.0, theme.primary),
            egui::StrokeKind::Inside,
        );
    }
    painter.text(
        Pos2::new(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        icon::ARROW_CIRCLE_UP,
        theme.body(20.0),
        theme.primary,
    );
    painter.text(
        Pos2::new(rect.left() + 40.0, rect.top() + 17.0),
        Align2::LEFT_CENTER,
        "Update available",
        theme.bold(13.0),
        theme.primary_dark,
    );
    painter.text(
        Pos2::new(rect.left() + 40.0, rect.top() + 35.0),
        Align2::LEFT_CENTER,
        format!("PenDevo {}", update.version),
        theme.body(12.0),
        theme.ink2,
    );
    if response.clicked() {
        state.navigate(Page::Settings);
        state.settings.tab = SettingsTab::General;
        state.settings.reveal_updates = true;
    }
}
