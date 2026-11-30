// Every screen: colours, fonts and sizes of the Sketchbook minimal skin (design/tokens.json).

//! The one place that holds colours, font sizes and shapes (spec: UI rules → Visual style).
//! No other file uses a colour literal; widgets read [`theme()`]. Another skin later is one
//! more [`Theme`] value.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, TextStyle, Visuals,
};

use crate::ui::fonts::{BOLD, HAND};

/// Colours, sizes and shapes of one skin.
#[derive(Debug, Clone, Copy)]
#[expect(dead_code, reason = "used by the screens of steps 7.3 to 7.6")]
pub struct Theme {
    pub paper: Color32,
    pub surface: Color32,
    pub sidebar: Color32,
    pub subtle: Color32,
    pub chip: Color32,
    pub divider: Color32,
    pub line: Color32,
    pub control: Color32,
    pub ink: Color32,
    pub ink2: Color32,
    pub muted: Color32,
    pub disabled: Color32,
    pub hatch: Color32,
    pub primary: Color32,
    pub primary_dark: Color32,
    pub primary_tint: Color32,
    pub ok: Color32,
    pub ok_tint: Color32,
    pub warn: Color32,
    pub warn_box: Color32,
    pub warn_text: Color32,
    pub error_dot: Color32,
    pub error_text: Color32,
    pub error_box: Color32,
    pub error_border: Color32,
    /// The red tint of a crashed project row.
    pub error_row: Color32,
    /// The amber tint of a row with a warning.
    pub warn_row: Color32,
    pub overlay: Color32,
    pub log_bg: Color32,
    pub log_text: Color32,
    /// The dim text of log timestamps and markers.
    pub log_dim: Color32,
    /// The background of selected log lines.
    pub log_selection: Color32,
    /// Prefix colours of the sources in the All log view, in order of use.
    pub log_sources: [Color32; 6],
    /// The 16 ANSI colours of the log panel (0-7 normal, 8-15 bright).
    pub ansi: [Color32; 16],
    /// White text on primary and danger buttons.
    pub on_primary: Color32,
    /// Active-filter chips under the Projects toolbar.
    pub filter_chip_fill: Color32,
    pub filter_chip_border: Color32,

    pub radius_control: u8,
    pub radius_card: u8,
    pub radius_dialog: u8,
    pub radius_chip: u8,
    pub radius_filter_chip: u8,
    pub control_height: f32,
    pub row_height: f32,
    pub list_header_height: f32,
    pub sidebar_width: f32,
    pub stroke_line: f32,
    pub stroke_control: f32,
    pub hatch_spacing: f32,
    pub dialog_max_height: f32,
}

/// Sketchbook minimal: ivory paper, graphite greys and colour pencil for the main action,
/// the current state and status.
pub const SKETCHBOOK: Theme = Theme {
    paper: Color32::from_rgb(0xFC, 0xFB, 0xF8),
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    sidebar: Color32::from_rgb(0xF7, 0xF6, 0xF1),
    subtle: Color32::from_rgb(0xF5, 0xF4, 0xEF),
    chip: Color32::from_rgb(0xEF, 0xEE, 0xE8),
    divider: Color32::from_rgb(0xEF, 0xEE, 0xE8),
    line: Color32::from_rgb(0xE7, 0xE6, 0xE0),
    control: Color32::from_rgb(0xB5, 0xB5, 0xAF),
    ink: Color32::from_rgb(0x2B, 0x2B, 0x28),
    ink2: Color32::from_rgb(0x4E, 0x4E, 0x4A),
    muted: Color32::from_rgb(0x6B, 0x6B, 0x66),
    disabled: Color32::from_rgb(0xA3, 0xA3, 0x9D),
    hatch: Color32::from_rgb(0xD9, 0xD8, 0xD1),
    primary: Color32::from_rgb(0x2E, 0x54, 0xB8),
    primary_dark: Color32::from_rgb(0x1E, 0x3A, 0x7B),
    primary_tint: Color32::from_rgb(0xE8, 0xEE, 0xFB),
    ok: Color32::from_rgb(0x26, 0x7A, 0x4A),
    ok_tint: Color32::from_rgb(0xE6, 0xF1, 0xEA),
    warn: Color32::from_rgb(0xE3, 0xAE, 0x34),
    warn_box: Color32::from_rgb(0xFB, 0xF1, 0xD9),
    warn_text: Color32::from_rgb(0x7A, 0x52, 0x00),
    error_dot: Color32::from_rgb(0xC2, 0x37, 0x2B),
    error_text: Color32::from_rgb(0xA3, 0x30, 0x1F),
    error_box: Color32::from_rgb(0xFB, 0xEA, 0xE7),
    error_border: Color32::from_rgb(0xE9, 0xC4, 0xBE),
    error_row: Color32::from_rgb(0xFD, 0xF7, 0xF6),
    warn_row: Color32::from_rgb(0xFE, 0xFA, 0xEF),
    overlay: Color32::from_rgba_premultiplied(14, 14, 13, 82),
    log_bg: Color32::from_rgb(0x2B, 0x2B, 0x28),
    log_text: Color32::from_rgb(0xE7, 0xE6, 0xE0),
    log_dim: Color32::from_rgb(0xA3, 0xA3, 0x9D),
    log_selection: Color32::from_rgb(0x3D, 0x4A, 0x6B),
    log_sources: [
        Color32::from_rgb(0x7F, 0xC8, 0xF8),
        Color32::from_rgb(0xC3, 0x9B, 0xF0),
        Color32::from_rgb(0x8F, 0xD6, 0x9A),
        Color32::from_rgb(0xF2, 0xC4, 0x6D),
        Color32::from_rgb(0xF0, 0x9A, 0x8A),
        Color32::from_rgb(0x9A, 0xD8, 0xD0),
    ],
    ansi: [
        Color32::from_rgb(0x2B, 0x2B, 0x28),
        Color32::from_rgb(0xF0, 0x7A, 0x6A),
        Color32::from_rgb(0x8F, 0xD6, 0x9A),
        Color32::from_rgb(0xF2, 0xC4, 0x6D),
        Color32::from_rgb(0x7F, 0xB0, 0xF8),
        Color32::from_rgb(0xC3, 0x9B, 0xF0),
        Color32::from_rgb(0x7F, 0xC8, 0xF8),
        Color32::from_rgb(0xE7, 0xE6, 0xE0),
        Color32::from_rgb(0x8A, 0x8A, 0x84),
        Color32::from_rgb(0xFF, 0x95, 0x86),
        Color32::from_rgb(0xA8, 0xE6, 0xB2),
        Color32::from_rgb(0xFF, 0xD8, 0x8A),
        Color32::from_rgb(0x9C, 0xC4, 0xFF),
        Color32::from_rgb(0xD6, 0xB4, 0xFF),
        Color32::from_rgb(0x9C, 0xDC, 0xFF),
        Color32::from_rgb(0xFF, 0xFF, 0xFF),
    ],
    on_primary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    filter_chip_fill: Color32::from_rgb(0xF3, 0xF6, 0xFD),
    filter_chip_border: Color32::from_rgb(0xC9, 0xD5, 0xF2),

    radius_control: 7,
    radius_card: 10,
    radius_dialog: 12,
    radius_chip: 5,
    radius_filter_chip: 12,
    control_height: 32.0,
    row_height: 44.0,
    list_header_height: 30.0,
    sidebar_width: 200.0,
    stroke_line: 1.0,
    stroke_control: 1.5,
    hatch_spacing: 7.0,
    dialog_max_height: 600.0,
};

/// Returns the skin in use.
pub fn theme() -> &'static Theme {
    &SKETCHBOOK
}

impl Theme {
    /// Returns Patrick Hand at a size (titles, buttons, navigation).
    ///
    /// * `size` - the size in points.
    pub fn hand(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(HAND.into()))
    }

    /// Returns Nunito Regular at a size (body text).
    ///
    /// * `size` - the size in points.
    pub fn body(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Proportional)
    }

    /// Returns Nunito Bold at a size (labels, table headers; weights 600 and 700).
    ///
    /// * `size` - the size in points.
    pub fn bold(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(BOLD.into()))
    }

    /// Returns Noto Sans Mono at a size (paths, ports, commands, logs).
    ///
    /// * `size` - the size in points.
    pub fn mono(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Monospace)
    }

    /// Returns the control stroke (buttons, inputs).
    pub fn control_stroke(&self) -> Stroke {
        Stroke::new(self.stroke_control, self.control)
    }

    /// Returns the card and table border stroke.
    pub fn line_stroke(&self) -> Stroke {
        Stroke::new(self.stroke_line, self.line)
    }

    /// Returns a colour of the 256-colour terminal palette: 0-15 from the theme, 16-231 the
    /// 6 × 6 × 6 cube, 232-255 the grey ramp.
    ///
    /// * `index` - the palette index.
    pub fn ansi_256(&self, index: u8) -> Color32 {
        if index < 16 {
            return self.ansi[index as usize];
        }
        if index >= 232 {
            let level = 8 + (index - 232) * 10;
            return Color32::from_rgb(level, level, level);
        }
        let cube = index - 16;
        Color32::from_rgb(
            cube_level(cube / 36),
            cube_level((cube / 6) % 6),
            cube_level(cube % 6),
        )
    }

    /// Returns the shadow under popups and menus.
    pub fn popup_shadow(&self) -> Shadow {
        Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x2B, 0x2B, 0x28, 36),
        }
    }

    /// Returns a 1-point stroke in a colour (the search box border).
    ///
    /// * `color` - the colour.
    pub fn line_stroke_of(&self, color: Color32) -> Stroke {
        Stroke::new(self.stroke_line, color)
    }

    /// Returns a corner radius.
    ///
    /// * `radius` - one of the `radius_*` values.
    pub fn corner(&self, radius: u8) -> CornerRadius {
        CornerRadius::same(radius)
    }

    /// Applies the skin to egui's visuals and text styles. Called once at start.
    ///
    /// * `context` - the egui context.
    pub fn apply(&self, context: &egui::Context) {
        let mut visuals = Visuals::light();
        visuals.panel_fill = self.paper;
        visuals.window_fill = self.surface;
        visuals.window_stroke = self.line_stroke();
        visuals.window_corner_radius = self.corner(self.radius_dialog);
        visuals.window_shadow = Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(40),
        };
        visuals.popup_shadow = self.popup_shadow();
        visuals.menu_corner_radius = self.corner(self.radius_card);
        visuals.extreme_bg_color = self.surface;
        visuals.text_edit_bg_color = Some(self.surface);
        visuals.faint_bg_color = self.subtle;
        visuals.code_bg_color = self.subtle;
        visuals.hyperlink_color = self.primary;
        visuals.warn_fg_color = self.warn_text;
        visuals.error_fg_color = self.error_text;
        visuals.override_text_color = None;
        visuals.selection.bg_fill = self.primary.gamma_multiply(0.3);
        visuals.selection.stroke = Stroke::new(1.0, self.primary_dark);
        visuals.text_cursor.stroke = Stroke::new(1.5, self.primary);

        let control = self.corner(self.radius_control);
        visuals.widgets.noninteractive.bg_fill = self.surface;
        visuals.widgets.noninteractive.weak_bg_fill = self.surface;
        visuals.widgets.noninteractive.bg_stroke = self.line_stroke();
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.ink);
        visuals.widgets.noninteractive.corner_radius = control;

        visuals.widgets.inactive.bg_fill = self.surface;
        visuals.widgets.inactive.weak_bg_fill = self.surface;
        visuals.widgets.inactive.bg_stroke = self.control_stroke();
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.ink);
        visuals.widgets.inactive.corner_radius = control;

        visuals.widgets.hovered.bg_fill = self.chip;
        visuals.widgets.hovered.weak_bg_fill = self.chip;
        visuals.widgets.hovered.bg_stroke = Stroke::new(self.stroke_control, self.ink2);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, self.ink);
        visuals.widgets.hovered.corner_radius = control;
        visuals.widgets.hovered.expansion = 0.0;

        visuals.widgets.active.bg_fill = self.chip;
        visuals.widgets.active.weak_bg_fill = self.chip;
        visuals.widgets.active.bg_stroke = Stroke::new(self.stroke_control, self.primary);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, self.ink);
        visuals.widgets.active.corner_radius = control;
        visuals.widgets.active.expansion = 0.0;

        visuals.widgets.open.bg_fill = self.surface;
        visuals.widgets.open.weak_bg_fill = self.chip;
        visuals.widgets.open.bg_stroke = Stroke::new(self.stroke_control, self.primary);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, self.ink);
        visuals.widgets.open.corner_radius = control;

        context.set_visuals(visuals);

        context.all_styles_mut(|style| {
            style.text_styles = [
                (TextStyle::Heading, self.hand(32.0)),
                (TextStyle::Button, self.hand(17.0)),
                (TextStyle::Body, self.body(14.0)),
                (TextStyle::Small, self.body(12.0)),
                (TextStyle::Monospace, self.mono(13.0)),
            ]
            .into();
            style.spacing.interact_size.y = 24.0;
            style.spacing.button_padding = egui::vec2(12.0, 4.0);
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.scroll.bar_width = 8.0;
            style.spacing.scroll.floating = true;
            style.interaction.selectable_labels = false;
            style.url_in_tooltip = false;
        });
    }
}

/// Returns the channel value of one step (0-5) of the 256-colour cube.
///
/// * `step` - the step.
fn cube_level(step: u8) -> u8 {
    if step == 0 { 0 } else { 55 + step * 40 }
}
