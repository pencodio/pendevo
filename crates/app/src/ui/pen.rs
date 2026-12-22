// Every screen: buttons, chips, dots, hatching, cards and the other pieces of the pen UI.

//! Small helpers for what egui's `Visuals` cannot express (spec: UI rules → Visual style →
//! egui mapping): primary and danger buttons, chips, status dots, hatching, section titles,
//! cards, segmented controls and checkboxes. Every colour comes from [`theme()`].

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Response, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2, Widget, WidgetText,
};

use crate::ui::theme::theme;

/// How a [`PenButton`] looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Filled blue with white text. One per screen or dialog.
    Primary,
    /// White with a grey border.
    Secondary,
    /// White with a blue border and blue text: every Start button for a project, database
    /// instance or service (design-updates AH).
    PrimaryOutline,
    /// Filled red with white text (only in a confirmation dialog).
    Danger,
    /// White with a light red border and red text (Drop in a table, and every Stop button
    /// for a project, database instance or service: design-updates AH).
    DangerOutline,
}

/// The height and font size of a [`PenButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSize {
    /// 32 points, 13 pt.
    Normal,
    /// 28 points, 13 pt: actions in a list row.
    Row,
    /// 26 points, 12 pt: buttons in tables and toolbars.
    Small,
    /// 22 points, 12 pt: inside chips.
    Tiny,
    /// 30 points, 13 pt: toolbar buttons next to a segmented control.
    Toolbar,
    /// 30 points, 13 pt: a dropdown such as Sort.
    Select,
    /// 30 points, 12 pt: toolbar buttons next to a 30-point search box.
    ToolbarSmall,
    /// 28 points, 12 pt: actions in a table row.
    RowSmall,
}

impl ButtonSize {
    /// Returns the button's height in points.
    fn height(self) -> f32 {
        match self {
            ButtonSize::Normal => 32.0,
            ButtonSize::Row | ButtonSize::RowSmall => 28.0,
            ButtonSize::Small => 26.0,
            ButtonSize::Tiny => 22.0,
            ButtonSize::Toolbar | ButtonSize::Select | ButtonSize::ToolbarSmall => 30.0,
        }
    }

    /// Returns the size of the button's text in points.
    fn font_size(self) -> f32 {
        match self {
            ButtonSize::Normal | ButtonSize::Row | ButtonSize::Toolbar | ButtonSize::Select => 13.0,
            ButtonSize::Small
            | ButtonSize::Tiny
            | ButtonSize::ToolbarSmall
            | ButtonSize::RowSmall => 12.0,
        }
    }

    /// Returns the space left and right of the button's text in points.
    fn padding(self) -> f32 {
        match self {
            ButtonSize::Normal => 13.0,
            ButtonSize::Row
            | ButtonSize::Small
            | ButtonSize::Toolbar
            | ButtonSize::ToolbarSmall
            | ButtonSize::RowSmall => 10.0,
            ButtonSize::Tiny => 7.0,
            ButtonSize::Select => 9.0,
        }
    }

    /// Returns the font of the button's text.
    fn font(self) -> FontId {
        theme().body(self.font_size())
    }
}

/// A button in the Sketchbook style: Noto Sans text, straight 1.5 pt border, radius 7.
#[derive(Debug, Clone)]
pub struct PenButton {
    text: String,
    icon: Option<&'static str>,
    kind: ButtonKind,
    size: ButtonSize,
    enabled: bool,
    min_width: f32,
    selected: bool,
    badge: usize,
    trailing_icon: Option<&'static str>,
    inert: bool,
}

impl PenButton {
    /// Creates a secondary button of normal size.
    ///
    /// * `text` - the label.
    pub fn new(text: impl Into<String>) -> PenButton {
        PenButton {
            text: text.into(),
            icon: None,
            kind: ButtonKind::Secondary,
            size: ButtonSize::Normal,
            enabled: true,
            min_width: 0.0,
            selected: false,
            badge: 0,
            trailing_icon: None,
            inert: false,
        }
    }

    /// Creates a primary button of normal size.
    ///
    /// * `text` - the label.
    pub fn primary(text: impl Into<String>) -> PenButton {
        PenButton::new(text).kind(ButtonKind::Primary)
    }

    /// Sets the look.
    ///
    /// * `kind` - the look.
    pub fn kind(mut self, kind: ButtonKind) -> PenButton {
        self.kind = kind;
        self
    }

    /// Sets the size.
    ///
    /// * `size` - the size.
    pub fn size(mut self, size: ButtonSize) -> PenButton {
        self.size = size;
        self
    }

    /// Puts an icon glyph before the text.
    ///
    /// * `icon` - a Phosphor glyph.
    pub fn icon(mut self, icon: &'static str) -> PenButton {
        self.icon = Some(icon);
        self
    }

    /// Enables or disables the button.
    ///
    /// * `enabled` - whether it can be clicked.
    pub fn enabled(mut self, enabled: bool) -> PenButton {
        self.enabled = enabled;
        self
    }

    /// Sets a minimum width.
    ///
    /// * `width` - the width in points.
    pub fn min_width(mut self, width: f32) -> PenButton {
        self.min_width = width;
        self
    }

    /// Shows a blue count badge after the text; 0 hides it.
    ///
    /// * `count` - the number in the badge.
    pub fn badge(mut self, count: usize) -> PenButton {
        self.badge = count;
        self
    }

    /// Puts an icon glyph after the text (the caret of a dropdown).
    ///
    /// * `icon` - a Phosphor glyph.
    pub fn trailing_icon(mut self, icon: &'static str) -> PenButton {
        self.trailing_icon = Some(icon);
        self
    }

    /// Keeps the button's enabled look but makes it do nothing: no click, no hover or pressed
    /// state and no hand cursor; a tooltip still shows. For a state the button only reports,
    /// such as a share that is stopped elsewhere.
    ///
    /// * `inert` - whether the button does nothing.
    pub fn inert(mut self, inert: bool) -> PenButton {
        self.inert = inert;
        self
    }

    /// Draws the button highlighted, as when its popup is open.
    ///
    /// * `selected` - whether it is highlighted.
    pub fn selected(mut self, selected: bool) -> PenButton {
        self.selected = selected;
        self
    }
}

impl Widget for PenButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = theme();
        let font = self.size.font();
        let mut text = String::new();
        if let Some(icon) = self.icon {
            text.push_str(icon);
            if !self.text.is_empty() {
                text.push(' ');
            }
        }
        text.push_str(&self.text);
        if let Some(icon) = self.trailing_icon {
            text.push_str("  ");
            text.push_str(icon);
        }
        let galley = ui
            .painter()
            .layout_no_wrap(text, font, Color32::PLACEHOLDER);
        let badge_galley = if self.badge > 0 {
            Some(ui.painter().layout_no_wrap(
                self.badge.to_string(),
                theme.bold(11.0),
                theme.on_primary,
            ))
        } else {
            None
        };
        let badge_width = match &badge_galley {
            Some(badge) => (badge.size().x + 8.0).max(16.0) + 6.0,
            None => 0.0,
        };
        let width = (galley.size().x + badge_width + self.size.padding() * 2.0).max(self.min_width);
        let size = Vec2::new(width.round(), self.size.height());
        let clickable = self.enabled && !self.inert;
        let sense = if clickable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        let enabled = clickable;
        let label = self.text.clone();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
        if ui.is_rect_visible(rect) {
            let hovered = clickable && response.hovered();
            let pressed = clickable && response.is_pointer_button_down_on();
            let (fill, stroke_color, text_color) = match self.kind {
                ButtonKind::Primary => {
                    let fill = if hovered || pressed {
                        theme.primary_dark
                    } else {
                        theme.primary
                    };
                    (fill, fill, theme.on_primary)
                }
                ButtonKind::Danger => {
                    let fill = if hovered || pressed {
                        theme.error_text
                    } else {
                        theme.error_dot
                    };
                    (fill, fill, theme.on_primary)
                }
                ButtonKind::Secondary => {
                    let fill = if pressed || self.selected {
                        theme.chip
                    } else if hovered {
                        theme.subtle
                    } else {
                        theme.surface
                    };
                    let stroke = if self.selected {
                        theme.primary
                    } else {
                        theme.control
                    };
                    (fill, stroke, theme.ink)
                }
                ButtonKind::PrimaryOutline => {
                    let fill = if hovered || pressed || self.selected {
                        theme.primary_tint
                    } else {
                        theme.surface
                    };
                    (fill, theme.primary, theme.primary)
                }
                ButtonKind::DangerOutline => {
                    let fill = if hovered || pressed {
                        theme.error_box
                    } else {
                        theme.surface
                    };
                    (fill, theme.error_border, theme.error_text)
                }
            };
            let (fill, stroke_color, text_color) = if self.enabled {
                (fill, stroke_color, text_color)
            } else {
                match self.kind {
                    ButtonKind::Primary | ButtonKind::Danger => {
                        (theme.disabled, theme.disabled, theme.on_primary)
                    }
                    _ => (theme.surface, theme.line, theme.disabled),
                }
            };
            let painter = ui.painter();
            let radius = CornerRadius::same(theme.radius_control);
            painter.rect(
                rect,
                radius,
                fill,
                Stroke::new(theme.stroke_control, stroke_color),
                StrokeKind::Inside,
            );
            let content_width = galley.size().x + badge_width;
            let text_pos = Pos2::new(
                rect.center().x - content_width / 2.0,
                rect.center().y - galley.size().y / 2.0,
            );
            let text_right = text_pos.x + galley.size().x;
            painter.galley(text_pos, galley, text_color);
            if let Some(badge) = badge_galley {
                let badge_rect = Rect::from_min_size(
                    Pos2::new(text_right + 6.0, rect.center().y - 8.0),
                    Vec2::new(badge_width - 6.0, 16.0),
                );
                painter.rect_filled(badge_rect, CornerRadius::same(8), theme.primary);
                painter.galley(
                    badge_rect.center() - badge.size() / 2.0,
                    badge,
                    theme.on_primary,
                );
            }
        }
        if clickable {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    }
}

/// Draws a grey chip: 22 points high, radius 5, 12 pt text.
///
/// * `ui` - where to draw.
/// * `text` - the label.
///
/// Returns the chip's response.
pub fn chip(ui: &mut Ui, text: &str) -> Response {
    chip_with_dot(ui, None, text)
}

/// Draws a grey chip with a status dot before the text.
///
/// * `ui` - where to draw.
/// * `dot` - the dot colour, or `None` for no dot.
/// * `text` - the label.
///
/// Returns the chip's response.
pub fn chip_with_dot(ui: &mut Ui, dot: Option<Color32>, text: &str) -> Response {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(12.0), theme.ink2);
    let dot_space = if dot.is_some() { 14.0 } else { 0.0 };
    let size = Vec2::new((galley.size().x + 16.0 + dot_space).round(), 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(theme.radius_chip), theme.chip);
        let mut x = rect.left() + 8.0;
        if let Some(color) = dot {
            painter.circle_filled(Pos2::new(x + 4.0, rect.center().y), 4.0, color);
            x += dot_space;
        }
        let y = rect.center().y - galley.size().y / 2.0;
        painter.galley(Pos2::new(x, y), galley, theme.ink2);
    }
    response
}

/// Draws a 36 × 20 switch: `primary` when on, `control` when off, `line` when it cannot be
/// used.
///
/// * `ui` - where to draw.
/// * `on` - whether it is on.
/// * `enabled` - whether it can be clicked.
/// * `name` - the switch's name for screen readers.
///
/// Returns its response; a click means "toggle".
pub fn switch(ui: &mut Ui, on: bool, enabled: bool, name: &str) -> Response {
    let theme = theme();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), sense);
    let painter = ui.painter();
    let fill = if !enabled {
        theme.line
    } else if on {
        theme.primary
    } else {
        theme.control
    };
    painter.rect_filled(rect, CornerRadius::same(10), fill);
    let knob_x = if on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    painter.circle_filled(Pos2::new(knob_x, rect.center().y), 8.0, theme.surface);
    let response = response.accessible_name(name);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Draws a chip in its own colours, such as the green "PenDevo" or the red "System PATH wins":
/// 22 points high, radius 5, 12 pt text.
///
/// * `ui` - where to draw.
/// * `text` - the label.
/// * `fill` - the background.
/// * `color` - the text colour.
///
/// Returns the chip's response.
pub fn colored_chip(ui: &mut Ui, text: &str, fill: Color32, color: Color32) -> Response {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(12.0), color);
    let size = Vec2::new((galley.size().x + 16.0).round(), 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(theme.radius_chip), fill);
        let y = rect.center().y - galley.size().y / 2.0;
        painter.galley(Pos2::new(rect.left() + 8.0, y), galley, color);
    }
    response
}

/// Returns how wide `tag` draws a label.
///
/// * `ui` - for measuring the text.
/// * `text` - the label.
pub fn tag_width(ui: &Ui, text: &str) -> f32 {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), theme().body(11.0), Color32::PLACEHOLDER);
    (galley.size().x + 12.0).round()
}

/// Draws a small tag such as "changed" or "auto": 18 points high, 11 pt text.
///
/// * `ui` - where to draw.
/// * `text` - the label.
/// * `fill` - the background.
/// * `color` - the text colour.
///
/// Returns the tag's response.
pub fn tag(ui: &mut Ui, text: &str, fill: Color32, color: Color32) -> Response {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(11.0), color);
    let size = Vec2::new(tag_width(ui, text), 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(4), fill);
        let y = rect.center().y - galley.size().y / 2.0;
        painter.galley(Pos2::new(rect.left() + 6.0, y), galley, color);
    }
    response
}

/// How a status dot is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotStyle {
    Filled,
    /// A dashed ring: Not set up (grey) and Running in terminal (green).
    Dashed,
}

/// Paints a status dot centred on a point.
///
/// * `painter` - where to paint.
/// * `center` - the dot's centre.
/// * `diameter` - its size (8 or 9).
/// * `color` - its colour.
/// * `style` - filled or dashed.
pub fn paint_dot(
    painter: &egui::Painter,
    center: Pos2,
    diameter: f32,
    color: Color32,
    style: DotStyle,
) {
    let radius = diameter / 2.0;
    match style {
        DotStyle::Filled => {
            painter.circle_filled(center, radius, color);
        }
        DotStyle::Dashed => {
            let segments = 8;
            for index in 0..segments {
                if index % 2 == 1 {
                    continue;
                }
                let start = index as f32 / segments as f32 * std::f32::consts::TAU;
                let end = (index + 1) as f32 / segments as f32 * std::f32::consts::TAU;
                let mut points = Vec::new();
                for step in 0..=4 {
                    let angle = start + (end - start) * step as f32 / 4.0;
                    points.push(Pos2::new(
                        center.x + (radius - 0.75) * angle.cos(),
                        center.y + (radius - 0.75) * angle.sin(),
                    ));
                }
                painter.add(Shape::line(points, Stroke::new(1.5, color)));
            }
        }
    }
}

/// Allocates space for a status dot and paints it.
///
/// * `ui` - where to draw.
/// * `diameter` - its size.
/// * `color` - its colour.
/// * `style` - filled or dashed.
pub fn status_dot(ui: &mut Ui, diameter: f32, color: Color32, style: DotStyle) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    paint_dot(ui.painter(), rect.center(), diameter, color, style);
    response
}

/// Draws a busy spinner: a three-quarter ring that turns once a second. Unlike egui's
/// spinner its arc keeps its length, so it never shrinks to a dot (also not in a still
/// screenshot).
///
/// * `ui` - where to draw.
/// * `size` - its width and height.
/// * `color` - the ring's colour.
///
/// Returns the response of its area.
pub fn spinner(ui: &mut Ui, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::new(egui::Role::ProgressIndicator));
    if ui.is_rect_visible(rect) {
        ui.ctx().request_repaint();
        let stroke_width = 1.5;
        let radius = size / 2.0 - stroke_width;
        paint_spinner_ring(ui, rect.center(), radius, Stroke::new(stroke_width, color));
    }
    response
}

/// Paints the turning three-quarter ring of a busy spinner; the caller asks for the repaint.
/// Also used inside buttons that show a running task.
///
/// * `ui` - where to paint; its clock turns the ring once a second.
/// * `center` - the ring's centre.
/// * `radius` - the ring's radius.
/// * `stroke` - the ring's width and colour.
pub fn paint_spinner_ring(ui: &Ui, center: Pos2, radius: f32, stroke: Stroke) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the part of a turn is between 0 and 1"
    )]
    let turn = ui.input(|input| input.time).fract() as f32;
    let start = turn * std::f32::consts::TAU;
    let sweep = 270_f32.to_radians();
    let point_count = 24;
    let points: Vec<Pos2> = (0..=point_count)
        .map(|index| {
            let angle = start + sweep * index as f32 / point_count as f32;
            center + radius * Vec2::new(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter().add(Shape::line(points, stroke));
}

/// Paints hatching (1 pt lines at 45°, 7 points apart) clipped to a rectangle. Only for
/// empty states.
///
/// * `painter` - where to paint.
/// * `rect` - the area.
pub fn hatch(painter: &egui::Painter, rect: Rect) {
    let theme = theme();
    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let stroke = Stroke::new(theme.stroke_line, theme.hatch);
    let spacing = theme.hatch_spacing;
    let height = rect.height();
    let mut x = rect.left() - height;
    while x < rect.right() {
        let start = Pos2::new(x, rect.bottom());
        let end = Pos2::new(x + height, rect.top());
        clipped.line_segment([start, end], stroke);
        x += spacing;
    }
}

/// Draws a section title in Noto Sans SemiBold (16 pt).
///
/// * `ui` - where to draw.
/// * `text` - the title.
#[expect(dead_code, reason = "used by the screens of steps 7.3 to 7.6")]
pub fn section_title(ui: &mut Ui, text: &str) -> Response {
    let theme = theme();
    ui.label(
        egui::RichText::new(text)
            .font(theme.bold(16.0))
            .color(theme.ink),
    )
}

/// Draws a label in one font and colour, cut with an ellipsis when too long.
///
/// * `ui` - where to draw.
/// * `text` - the text.
/// * `font` - the font.
/// * `color` - the colour.
pub fn text(ui: &mut Ui, text: impl Into<String>, font: FontId, color: Color32) -> Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text.into()).font(font).color(color))
            .truncate()
            .selectable(false),
    )
}

/// Draws a label that wraps.
///
/// * `ui` - where to draw.
/// * `text` - the text.
/// * `font` - the font.
/// * `color` - the colour.
pub fn wrapped(ui: &mut Ui, text: impl Into<String>, font: FontId, color: Color32) -> Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text.into()).font(font).color(color))
            .wrap()
            .selectable(false),
    )
}

/// Draws a blue link.
///
/// * `ui` - where to draw.
/// * `text` - the text.
/// * `size` - the font size.
pub fn link(ui: &mut Ui, text: &str, size: f32) -> Response {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(size), theme.primary);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
    let color = if response.hovered() {
        theme.primary_dark
    } else {
        theme.primary
    };
    ui.painter().galley(rect.min, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Returns the frame of a card: white, 1 pt border, radius 10.
///
/// * `padding` - the inner margin.
pub fn card(padding: Margin) -> Frame {
    let theme = theme();
    Frame::new()
        .fill(theme.surface)
        .stroke(theme.line_stroke())
        .corner_radius(CornerRadius::same(theme.radius_card))
        .inner_margin(padding)
}

/// Returns the frame of an inner panel or info box: subtle fill, radius 8.
///
/// * `padding` - the inner margin.
pub fn subtle_box(padding: Margin) -> Frame {
    let theme = theme();
    Frame::new()
        .fill(theme.subtle)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(padding)
}

/// Returns the frame of an amber hint box.
///
/// * `padding` - the inner margin.
pub fn warn_box(padding: Margin) -> Frame {
    let theme = theme();
    Frame::new()
        .fill(theme.warn_box)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(padding)
}

/// Returns the frame of a red error box.
///
/// * `padding` - the inner margin.
pub fn error_box(padding: Margin) -> Frame {
    let theme = theme();
    Frame::new()
        .fill(theme.error_box)
        .stroke(Stroke::new(theme.stroke_line, theme.error_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(padding)
}

/// One choice of a [`segmented`] control.
#[derive(Debug, Clone)]
pub struct Segment<'a> {
    pub label: &'a str,
    /// A small count after the label ("All 10").
    pub count: Option<usize>,
    pub enabled: bool,
}

impl<'a> Segment<'a> {
    /// Creates an enabled choice without a count.
    ///
    /// * `label` - the label.
    pub fn new(label: &'a str) -> Segment<'a> {
        Segment {
            label,
            count: None,
            enabled: true,
        }
    }

    /// Adds a count.
    ///
    /// * `count` - the number shown after the label.
    pub fn count(mut self, count: usize) -> Segment<'a> {
        self.count = Some(count);
        self
    }
}

/// Draws a segmented control (status tabs, Apache | Nginx). The selected choice is filled
/// blue.
///
/// * `ui` - where to draw.
/// * `selected` - the index of the selected choice; changed on a click.
/// * `segments` - the choices.
/// * `height` - 30 for toolbars, 32 in forms.
/// * `font_size` - 13 in toolbars and forms.
///
/// Returns whether the selection changed.
pub fn segmented(
    ui: &mut Ui,
    selected: &mut usize,
    segments: &[Segment<'_>],
    height: f32,
    font_size: f32,
) -> bool {
    let theme = theme();
    let mut galleys = Vec::new();
    let mut widths = Vec::new();
    for segment in segments {
        let label = ui.painter().layout_no_wrap(
            segment.label.to_owned(),
            theme.body(font_size),
            Color32::PLACEHOLDER,
        );
        let count = segment.count.map(|count| {
            ui.painter()
                .layout_no_wrap(count.to_string(), theme.body(11.0), Color32::PLACEHOLDER)
        });
        let mut width = label.size().x + 22.0;
        if let Some(count) = &count {
            width += count.size().x + 6.0;
        }
        widths.push(width.round());
        galleys.push((label, count));
    }
    let total: f32 = widths.iter().sum();
    let (rect, whole) = ui.allocate_exact_size(Vec2::new(total, height), Sense::hover());
    let mut changed = false;
    let radius = theme.radius_control;
    let mut x = rect.left();
    let count_segments = segments.len();
    for (index, segment) in segments.iter().enumerate() {
        let segment_rect =
            Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(widths[index], height));
        let id = whole.id.with(("segment", index));
        let sense = if segment.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(segment_rect, id, sense);
        if response.clicked() && *selected != index {
            *selected = index;
            changed = true;
        }
        let is_selected = *selected == index;
        let corner = CornerRadius {
            nw: if index == 0 { radius } else { 0 },
            sw: if index == 0 { radius } else { 0 },
            ne: if index + 1 == count_segments {
                radius
            } else {
                0
            },
            se: if index + 1 == count_segments {
                radius
            } else {
                0
            },
        };
        let fill = if is_selected {
            theme.primary
        } else if response.hovered() && segment.enabled {
            theme.subtle
        } else {
            theme.surface
        };
        let painter = ui.painter();
        painter.rect_filled(segment_rect, corner, fill);
        if index > 0 && !is_selected && *selected + 1 != index {
            painter.line_segment(
                [segment_rect.left_top(), segment_rect.left_bottom()],
                Stroke::new(1.0, theme.line),
            );
        }
        let (label, count) = &galleys[index];
        let text_color = if is_selected {
            theme.on_primary
        } else if segment.enabled {
            theme.ink
        } else {
            theme.disabled
        };
        let mut content_width = label.size().x;
        if let Some(count) = count {
            content_width += 6.0 + count.size().x;
        }
        let mut text_x = segment_rect.center().x - content_width / 2.0;
        painter.galley(
            Pos2::new(text_x, segment_rect.center().y - label.size().y / 2.0),
            label.clone(),
            text_color,
        );
        text_x += label.size().x + 6.0;
        if let Some(count) = count {
            let count_color = if is_selected {
                theme.primary_tint
            } else {
                theme.muted
            };
            painter.galley(
                Pos2::new(text_x, segment_rect.center().y - count.size().y / 2.0 + 0.5),
                count.clone(),
                count_color,
            );
        }
        if segment.enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        x += widths[index];
    }
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(radius),
        theme.control_stroke(),
        StrokeKind::Inside,
    );
    changed
}

/// Draws wrapped text made of parts in different fonts and colours (body text with a mono
/// command in it).
///
/// * `ui` - where to draw; the text wraps at its width.
/// * `parts` - each part's text, font and colour.
pub fn spans(ui: &mut Ui, parts: &[(&str, FontId, Color32)]) -> Response {
    let mut job = egui::text::LayoutJob::default();
    for (text, font, color) in parts {
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), *color));
    }
    job.wrap.max_width = ui.available_width();
    ui.add(egui::Label::new(job).wrap())
}

/// Draws buttons on the right and wrapped text in the rest of the line, both centred
/// vertically (a details line with Set start command, the suggestion bar).
///
/// * `ui` - where to draw.
/// * `buttons` - adds the buttons, rightmost first.
/// * `text` - draws the text.
pub fn text_and_buttons(ui: &mut Ui, buttons: impl FnOnce(&mut Ui), text: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 0.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            buttons(ui);
            ui.with_layout(
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    text(ui);
                },
            );
        },
    );
}

/// Draws wrapped text on the left and a small primary button on the right, both centred
/// vertically in the row (the watch script bar of 1.3v). The text wraps at the width left by
/// the button.
///
/// * `ui` - where to draw; the row takes its full width.
/// * `parts` - each part's text, font and colour.
/// * `button` - the button's label, or `None` for a row of text only.
///
/// Returns whether the button was clicked.
pub fn text_beside_button(
    ui: &mut Ui,
    parts: &[(&str, FontId, Color32)],
    button: Option<&str>,
) -> bool {
    let gap = 8.0;
    let size = ButtonSize::Small;
    let button_width = match button {
        Some(label) => {
            let galley =
                ui.painter()
                    .layout_no_wrap(label.to_owned(), size.font(), Color32::PLACEHOLDER);
            (galley.size().x + size.padding() * 2.0).round()
        }
        None => 0.0,
    };
    let full_width = ui.available_width();
    let text_width = if button.is_some() {
        full_width - button_width - gap
    } else {
        full_width
    };
    let mut job = egui::text::LayoutJob::default();
    for (text, font, color) in parts {
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), *color));
    }
    job.wrap.max_width = text_width;
    let galley = ui.painter().layout_job(job);
    let row_height = galley.size().y.max(size.height());
    let (row, _) = ui.allocate_exact_size(Vec2::new(full_width, row_height), Sense::hover());
    let text_pos = egui::pos2(row.left(), row.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, Color32::PLACEHOLDER);
    let Some(label) = button else {
        return false;
    };
    let button_rect = Rect::from_min_size(
        egui::pos2(
            row.right() - button_width,
            row.center().y - size.height() / 2.0,
        ),
        Vec2::new(button_width, size.height()),
    );
    ui.put(button_rect, PenButton::primary(label).size(size))
        .clicked()
}

/// Returns the frame of a popup or menu: white, 1 pt control border, radius 8, shadow.
///
/// * `padding` - the inner margin.
pub fn popup_frame(padding: Margin) -> Frame {
    let theme = theme();
    Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(theme.stroke_line, theme.control))
        .corner_radius(CornerRadius::same(8))
        .shadow(theme.popup_shadow())
        .inner_margin(padding)
}

/// Paints a 14-point checkbox (blue when ticked).
///
/// * `painter` - where to paint.
/// * `box_rect` - the box.
/// * `checked` - whether it is ticked.
/// * `enabled` - whether it can be changed (grey when not).
pub fn paint_checkbox(painter: &egui::Painter, box_rect: Rect, checked: bool, enabled: bool) {
    let theme = theme();
    let (fill, stroke) = if checked {
        let color = if enabled {
            theme.primary
        } else {
            theme.disabled
        };
        (color, Stroke::new(1.0, color))
    } else {
        let color = if enabled { theme.ink2 } else { theme.disabled };
        (theme.surface, Stroke::new(1.0, color))
    };
    painter.rect(
        box_rect,
        CornerRadius::same(3),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    if checked {
        let points = vec![
            Pos2::new(box_rect.left() + 3.0, box_rect.center().y + 0.2),
            Pos2::new(box_rect.left() + 6.0, box_rect.bottom() - 3.5),
            Pos2::new(box_rect.right() - 3.0, box_rect.top() + 3.5),
        ];
        painter.add(Shape::line(points, Stroke::new(1.8, theme.on_primary)));
    }
}

/// Draws a checkbox in the design's style (blue when ticked) with its label.
///
/// * `ui` - where to draw.
/// * `checked` - the value; toggled on a click.
/// * `label` - the text after the box.
/// * `enabled` - whether it can be changed.
///
/// Returns the response; `changed()` is set when it was toggled.
pub fn checkbox(
    ui: &mut Ui,
    checked: &mut bool,
    label: impl Into<WidgetText>,
    enabled: bool,
) -> Response {
    let theme = theme();
    let text: WidgetText = label.into();
    let box_size = 14.0;
    let gap = 8.0;
    // Long labels wrap in the space that is left.
    let wrap_width = (ui.available_width() - box_size - gap).max(40.0);
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        wrap_width,
        egui::TextStyle::Body,
    );
    let height = galley.size().y.max(box_size);
    let size = Vec2::new(box_size + gap + galley.size().x, height);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(size, sense);
    if response.clicked() && enabled {
        *checked = !*checked;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let box_rect = Rect::from_center_size(
            Pos2::new(rect.left() + box_size / 2.0, rect.center().y),
            Vec2::splat(box_size),
        );
        paint_checkbox(painter, box_rect, *checked, enabled);
        let text_color = if enabled { theme.ink } else { theme.disabled };
        let text_pos = Pos2::new(
            box_rect.right() + gap,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(text_pos, galley, text_color);
    }
    response
}

/// Draws a radio button with its label.
///
/// * `ui` - where to draw.
/// * `selected` - whether this choice is selected.
/// * `label` - the text.
///
/// Returns the response; `clicked()` when it was picked.
#[expect(dead_code, reason = "used by the screens of steps 7.3 to 7.6")]
pub fn radio(ui: &mut Ui, selected: bool, label: impl Into<WidgetText>) -> Response {
    let theme = theme();
    let text: WidgetText = label.into();
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let size = Vec2::new(14.0 + 8.0 + galley.size().x, galley.size().y.max(14.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = Pos2::new(rect.left() + 7.0, rect.center().y);
        if selected {
            painter.circle(center, 6.5, theme.surface, Stroke::new(1.0, theme.primary));
            painter.circle_filled(center, 3.5, theme.primary);
        } else {
            painter.circle(center, 6.5, theme.surface, Stroke::new(1.0, theme.ink2));
        }
        let text_pos = Pos2::new(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0);
        painter.galley(text_pos, galley, theme.ink);
    }
    response
}

/// Paints a text at a position with an alignment, for custom-drawn rows.
///
/// * `painter` - where to paint.
/// * `pos` - the anchor point.
/// * `align` - how the text sits on the anchor.
/// * `text` - the text.
/// * `font` - the font.
/// * `color` - the colour.
///
/// Returns the rectangle the text covers.
#[expect(dead_code, reason = "used by the screens of steps 7.3 to 7.6")]
pub fn paint_text(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    text: impl ToString,
    font: FontId,
    color: Color32,
) -> Rect {
    painter.text(pos, align, text, font, color)
}
