// 1.3j, 1.4c, 1.4d, 1.4ds, 1.4e: the multi-select dropdown of database instances (Start with).

//! A dropdown that picks several database instances (design updates AE). Closed, it shows
//! each picked instance as a chip with its status dot, name, port and a ✕ that removes it,
//! then a chevron; with nothing picked it says "None". Open, it lists the instances grouped
//! by engine, in the order of [`Engine::ALL`], each with a checkbox, status dot, name, port
//! and state; the list stays open while boxes are ticked and closes on a click outside or
//! Escape. It is an egui popup on the foreground layer, so a dialog's scroll area never clips
//! it, and it opens upward when there is no room below the field. It is at most 280 px high
//! and keeps 8 px below the dialog's title; its groups scroll inside it (design updates AP.6).
//! Its last line links to
//! Databases; with no instance at all it says how to add one.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Margin, Popup, PopupCloseBehavior, Pos2, Rect, RectAlign,
    Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use egui_phosphor::regular as icon;
use pendevo_core::api::{InstanceStatus, Snapshot};
use pendevo_core::databases::instance::Engine;
use pendevo_core::ports::Port;
use pendevo_core::project::Template;

use crate::ui::pen;
use crate::ui::theme::theme;

/// Height of a chip in the closed field.
const CHIP_HEIGHT: f32 = 24.0;

/// Space between chips, across and down.
const CHIP_GAP: f32 = 4.0;

/// Height of one instance line in the open list.
const ITEM_HEIGHT: f32 = 30.0;

/// Height of an engine heading in the open list.
const GROUP_TITLE_HEIGHT: f32 = 25.0;

/// The open list is at most this high (design updates AP.6).
const LIST_MAX_HEIGHT: f32 = 280.0;

/// Space kept free between the open list and the top of the dialog's scrolling body (below
/// its title bar), or the bottom of the window.
const LIST_MARGIN: f32 = 8.0;

/// Space between the field and the open list.
const LIST_GAP: f32 = 4.0;

/// Height of the open list's last line with the divider above it ("Instances are added and
/// configured in Databases.").
const FOOTER_HEIGHT: f32 = 43.0;

/// The open list's border and its padding above and below the lines.
const LIST_CHROME: f32 = 2.0 + 4.0 + 4.0;

/// One instance the dropdown offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    pub engine: Engine,
    pub port: Port,
    pub status: InstanceStatus,
}

impl Choice {
    /// Returns every database instance of the snapshot as a choice.
    ///
    /// * `snapshot` - the instances.
    pub fn all(snapshot: &Snapshot) -> Vec<Choice> {
        snapshot
            .instances
            .iter()
            .map(|view| Choice {
                name: view.instance.name.clone(),
                engine: view.instance.engine,
                port: view.instance.port,
                status: view.status,
            })
            .collect()
    }
}

/// What happened in the dropdown this frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// The picked instances changed.
    pub changed: bool,
    /// The Databases link was clicked.
    pub open_databases: bool,
}

/// Returns the dot colour of an instance's status: green when it runs, blue while it comes
/// up, red when it crashed, grey otherwise.
///
/// * `status` - the status.
pub fn status_color(status: InstanceStatus) -> Color32 {
    let theme = theme();
    match status {
        InstanceStatus::Running => theme.ok,
        InstanceStatus::Crashed => theme.error_dot,
        InstanceStatus::Stopping => theme.warn,
        status if status.is_coming_up() => theme.primary,
        _ => theme.disabled,
    }
}

/// Draws the dropdown.
///
/// * `ui` - where to draw; the field takes `width` and grows down when its chips wrap.
/// * `name` - what the dropdown picks, unique on the page; also read by screen readers.
/// * `choices` - every instance it offers.
/// * `selected` - the picked instance names, in the order they were picked.
/// * `open` - whether the list is open; kept by the caller between frames.
/// * `width` - the width of the field and of the list.
/// * `min_height` - the height of the field with one line of chips.
///
/// Returns what changed.
pub fn show(
    ui: &mut Ui,
    name: &str,
    choices: &[Choice],
    selected: &mut Vec<String>,
    open: &mut bool,
    width: f32,
    min_height: f32,
) -> Outcome {
    let theme = theme();
    let mut outcome = Outcome::default();
    let picked: Vec<Choice> = selected
        .iter()
        .filter_map(|picked| choices.iter().find(|choice| &choice.name == picked))
        .cloned()
        .collect();

    // The chips, laid out in lines inside the field.
    let left_pad = 6.0;
    let right_pad = 10.0;
    let chevron = 14.0;
    let room = width - left_pad - right_pad - chevron - 6.0;
    let mut lines: Vec<Vec<(f32, &Choice)>> = Vec::new();
    let mut line_width = 0.0;
    for choice in &picked {
        let chip = chip_width(ui, choice);
        let needed = line_width + CHIP_GAP + chip;
        match lines.last_mut() {
            Some(line) if needed <= room => {
                line.push((chip, choice));
                line_width = needed;
            }
            _ => {
                lines.push(vec![(chip, choice)]);
                line_width = chip;
            }
        }
    }
    let line_count = lines.len().max(1) as f32;
    let chips_height = line_count * CHIP_HEIGHT + (line_count - 1.0) * CHIP_GAP;
    let height = (chips_height + 8.0).max(min_height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .accessible_name(name);

    let painter = ui.painter().clone();
    let stroke = if *open || response.has_focus() {
        Stroke::new(2.0, theme.primary)
    } else {
        Stroke::new(theme.stroke_line, theme.control)
    };
    painter.rect(
        rect,
        CornerRadius::same(6),
        theme.surface,
        stroke,
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.right() - right_pad - chevron / 2.0, rect.center().y),
        Align2::CENTER_CENTER,
        icon::CARET_DOWN,
        theme.body(14.0),
        theme.ink2,
    );

    // Chips with ✕; each ✕ is added after the field, so a click on it is not the field's.
    let mut removed: Option<String> = None;
    let top = rect.center().y - chips_height / 2.0;
    if lines.is_empty() {
        painter.text(
            Pos2::new(rect.left() + left_pad + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            "None",
            theme.body(13.0),
            theme.disabled,
        );
    }
    for (row, line) in lines.iter().enumerate() {
        let mut x = rect.left() + left_pad;
        let y = top + row as f32 * (CHIP_HEIGHT + CHIP_GAP);
        for (chip, choice) in line {
            let chip_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(*chip, CHIP_HEIGHT));
            if paint_chip(ui, &painter, chip_rect, choice, name) {
                removed = Some(choice.name.clone());
            }
            x += chip + CHIP_GAP;
        }
    }

    let was_open = *open;
    if response.clicked() && removed.is_none() {
        *open = !*open;
    }
    // A list that has just opened brings its field and the hint under it into view, so the
    // list is drawn next to it.
    let shown_id = ui.scope_id().with((name, "shown"));
    let shown_before: bool = ui.data(|data| data.get_temp(shown_id)).unwrap_or(false);
    if *open && !shown_before {
        ui.scroll_to_rect(rect.expand2(Vec2::new(0.0, 12.0)), None);
    }
    ui.data_mut(|data| data.insert_temp(shown_id, *open));
    if let Some(gone) = &removed {
        selected.retain(|picked| picked != gone);
        outcome.changed = true;
    }
    if *open {
        // The list never covers what is above the scrolling body, such as a dialog's title.
        let ceiling = ui.clip_rect().top() + LIST_MARGIN;
        list(
            &response,
            name,
            choices,
            selected,
            open,
            width,
            ceiling,
            &mut outcome,
        );
        // A ✕ clicked while the list is open counts as a click outside it; keep it open.
        if removed.is_some() && was_open {
            *open = true;
        }
    }
    outcome
}

/// Returns the width of a chip: padding, dot, name, port and ✕.
///
/// * `ui` - for laying out the text.
/// * `choice` - the instance.
fn chip_width(ui: &Ui, choice: &Choice) -> f32 {
    let theme = theme();
    let name = ui
        .painter()
        .layout_no_wrap(choice.name.clone(), theme.body(12.0), theme.ink);
    let port =
        ui.painter()
            .layout_no_wrap(format!(":{}", choice.port), theme.mono(12.0), theme.muted);
    (8.0 + 8.0 + 6.0 + name.size().x + 6.0 + port.size().x + 6.0 + 16.0 + 4.0).ceil()
}

/// Paints one chip of the closed field and its ✕.
///
/// * `ui` - for the ✕'s click.
/// * `painter` - where to paint.
/// * `rect` - the chip.
/// * `choice` - the instance.
/// * `name` - the dropdown's name, for the ✕'s id.
///
/// Returns whether the ✕ was clicked.
fn paint_chip(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    choice: &Choice,
    name: &str,
) -> bool {
    let theme = theme();
    painter.rect_filled(rect, CornerRadius::same(theme.radius_chip), theme.chip);
    let center_y = rect.center().y;
    let mut x = rect.left() + 8.0;
    painter.circle_filled(
        Pos2::new(x + 4.0, center_y),
        4.0,
        status_color(choice.status),
    );
    x += 8.0 + 6.0;
    let label = painter.layout_no_wrap(choice.name.clone(), theme.body(12.0), theme.ink);
    let label_width = label.size().x;
    painter.galley(
        Pos2::new(x, center_y - label.size().y / 2.0),
        label,
        theme.ink,
    );
    x += label_width + 6.0;
    let port = painter.layout_no_wrap(format!(":{}", choice.port), theme.mono(12.0), theme.muted);
    let port_width = port.size().x;
    painter.galley(
        Pos2::new(x, center_y - port.size().y / 2.0),
        port,
        theme.muted,
    );
    x += port_width + 6.0;
    let cross = Rect::from_min_size(Pos2::new(x, center_y - 8.0), Vec2::splat(16.0));
    let response = ui
        .interact(
            cross,
            ui.scope_id().with((name, "remove", &choice.name)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .accessible_name(format!("Remove {}", choice.name));
    let color = if response.hovered() {
        theme.ink
    } else {
        theme.muted
    };
    painter.text(
        cross.center(),
        Align2::CENTER_CENTER,
        icon::X,
        theme.body(11.0),
        color,
    );
    response.clicked()
}

/// Where the open list goes and how high its groups may be.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placement {
    /// The list opens below the field (`false`: above it).
    below: bool,
    /// The most height the groups may take before they scroll.
    groups_height: f32,
}

/// Decides where the open list goes: below the field when the list fits there, otherwise
/// above it; either way at most [`LIST_MAX_HEIGHT`] high and never past `ceiling` or the
/// window's bottom (design updates AP.6).
///
/// * `field` - the field.
/// * `groups_height` - the height of every group and instance line.
/// * `ceiling` - the highest the list may reach.
/// * `floor` - the lowest the list may reach.
fn placement(field: Rect, groups_height: f32, ceiling: f32, floor: f32) -> Placement {
    let whole = (groups_height + FOOTER_HEIGHT + LIST_CHROME).min(LIST_MAX_HEIGHT);
    let room_below = floor - (field.bottom() + LIST_GAP);
    let room_above = field.top() - LIST_GAP - ceiling;
    let (below, room) = if whole <= room_below {
        (true, room_below)
    } else {
        (false, room_above)
    };
    let height = LIST_MAX_HEIGHT.min(room);
    Placement {
        below,
        groups_height: (height - FOOTER_HEIGHT - LIST_CHROME).max(ITEM_HEIGHT),
    }
}

/// Draws the open list under the field, or above it when there is no room below; its groups
/// scroll when the list reaches its height limit.
///
/// * `field` - the field's response, the popup's anchor.
/// * `name` - the dropdown's name.
/// * `choices` - every instance.
/// * `selected` - the picked names; a tick adds or removes one.
/// * `open` - set to false when the list closes.
/// * `width` - the list's width.
/// * `ceiling` - the highest the list may reach.
/// * `outcome` - what changed.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is a separate part of the dropdown"
)]
fn list(
    field: &Response,
    name: &str,
    choices: &[Choice],
    selected: &mut Vec<String>,
    open: &mut bool,
    width: f32,
    ceiling: f32,
    outcome: &mut Outcome,
) {
    let theme = theme();
    let padding = if choices.is_empty() {
        Margin::symmetric(16, 18)
    } else {
        Margin::symmetric(0, 4)
    };
    // The frame's border and padding are outside the content.
    let content = width - 2.0 - f32::from(padding.left) - f32::from(padding.right);
    let groups: Vec<(Engine, Vec<&Choice>)> = Engine::ALL
        .into_iter()
        .map(|engine| {
            let group = choices
                .iter()
                .filter(|choice| choice.engine == engine)
                .collect::<Vec<&Choice>>();
            (engine, group)
        })
        .filter(|(_, group)| !group.is_empty())
        .collect();
    let groups_height = groups
        .iter()
        .map(|(_, group)| GROUP_TITLE_HEIGHT + group.len() as f32 * ITEM_HEIGHT)
        .sum::<f32>();
    let floor = field.ctx.content_rect().bottom() - LIST_MARGIN;
    let place = placement(field.rect, groups_height, ceiling, floor);
    let (align, alternatives): (RectAlign, &[RectAlign]) = if choices.is_empty() {
        (RectAlign::BOTTOM_START, &[RectAlign::TOP_START])
    } else if place.below {
        (RectAlign::BOTTOM_START, &[])
    } else {
        (RectAlign::TOP_START, &[])
    };
    Popup::from_response(field)
        .id(egui::Id::unique(("multi-select", name)))
        .open_bool(open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(align)
        .align_alternatives(alternatives)
        .gap(LIST_GAP)
        .width(width)
        .accessible_name(format!("{name}: database instances"))
        .frame(pen::popup_frame(padding))
        .show(|ui| {
            ui.set_width(content);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if choices.is_empty() {
                empty_state(ui, content, outcome);
                return;
            }
            // A list at its height limit always shows its thin scrollbar, so it reads as
            // scrolling.
            let visibility = if groups_height > place.groups_height {
                let scroll = &mut ui.spacing_mut().scroll;
                scroll.dormant_handle_opacity = 0.6;
                scroll.floating_width = 4.0;
                egui::scroll_area::ScrollBarVisibility::AlwaysVisible
            } else {
                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
            };
            egui::ScrollArea::vertical()
                .id_salt(("multi-select-groups", name))
                .scroll_bar_visibility(visibility)
                .max_height(place.groups_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(content);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (engine, group) in &groups {
                        group_title(ui, engine.display_name(), content);
                        for choice in group {
                            let mut ticked = selected.contains(&choice.name);
                            if item(ui, choice, &mut ticked, content) {
                                if ticked {
                                    selected.push(choice.name.clone());
                                } else {
                                    selected.retain(|picked| *picked != choice.name);
                                }
                                outcome.changed = true;
                            }
                        }
                    }
                });
            ui.add_space(6.0);
            let (line, _) = ui.allocate_exact_size(Vec2::new(content, 1.0), Sense::hover());
            ui.painter()
                .rect_filled(line, CornerRadius::ZERO, theme.divider);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(12.0);
                pen::text(
                    ui,
                    "Instances are added and configured in ",
                    theme.body(12.0),
                    theme.muted,
                );
                if pen::link(ui, "Databases", 12.0).clicked() {
                    outcome.open_databases = true;
                }
                pen::text(ui, ".", theme.body(12.0), theme.muted);
            });
            ui.add_space(4.0);
        });
}

/// Draws an engine's heading in the open list: "MYSQL".
///
/// * `ui` - the list.
/// * `title` - the engine's name.
/// * `width` - the list's content width.
fn group_title(ui: &mut Ui, title: &str, width: f32) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 25.0), Sense::hover());
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &title.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: theme.bold(11.0),
            color: theme.muted,
            extra_letter_spacing: 0.9,
            ..Default::default()
        },
    );
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(
        Pos2::new(rect.left() + 12.0, rect.bottom() - 2.0 - galley.size().y),
        galley,
        theme.muted,
    );
}

/// Draws one instance line of the open list: checkbox, dot, name, port and state.
///
/// * `ui` - the list.
/// * `choice` - the instance.
/// * `ticked` - whether it is picked; toggled on a click.
/// * `width` - the list's content width.
///
/// Returns whether it was toggled.
fn item(ui: &mut Ui, choice: &Choice, ticked: &mut bool, width: f32) -> bool {
    let theme = theme();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ITEM_HEIGHT), Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .accessible_name(choice.name.clone());
    let painter = ui.painter();
    if *ticked {
        painter.rect_filled(rect, CornerRadius::ZERO, theme.filter_chip_fill);
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, CornerRadius::ZERO, theme.sidebar);
    }
    let center_y = rect.center().y;
    let mut x = rect.left() + 12.0;
    let box_rect = Rect::from_min_size(Pos2::new(x, center_y - 7.0), Vec2::splat(14.0));
    pen::paint_checkbox(painter, box_rect, *ticked, true);
    x += 14.0 + 8.0;
    painter.circle_filled(
        Pos2::new(x + 4.0, center_y),
        4.0,
        status_color(choice.status),
    );
    x += 8.0 + 8.0;
    painter.text(
        Pos2::new(x, center_y),
        Align2::LEFT_CENTER,
        &choice.name,
        theme.body(13.0),
        theme.ink,
    );
    let state_right = rect.right() - 12.0;
    let state_color = match choice.status {
        InstanceStatus::Running => theme.ok,
        InstanceStatus::Crashed => theme.error_text,
        status if status.is_busy() => theme.primary,
        _ => theme.disabled,
    };
    painter.text(
        Pos2::new(state_right, center_y),
        Align2::RIGHT_CENTER,
        choice.status.word().to_lowercase(),
        theme.body(11.0),
        state_color,
    );
    painter.text(
        Pos2::new(state_right - 54.0 - 8.0, center_y),
        Align2::RIGHT_CENTER,
        format!(":{}", choice.port),
        theme.mono(12.0),
        theme.ink2,
    );
    if response.clicked() {
        *ticked = !*ticked;
        return true;
    }
    false
}

/// Draws the list when there is no instance at all (1.4e).
///
/// * `ui` - the list.
/// * `width` - the list's content width.
/// * `outcome` - set when the Databases link is clicked.
fn empty_state(ui: &mut Ui, width: f32, outcome: &mut Outcome) {
    let theme = theme();
    ui.vertical_centered(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 6.0;
        pen::text(ui, icon::DATABASE, theme.body(22.0), theme.disabled);
        pen::text(
            ui,
            "No database instances yet.",
            theme.body(13.0),
            theme.ink,
        );
        let text_width = ui
            .painter()
            .layout_no_wrap(
                "Add one in Databases.".to_owned(),
                theme.body(12.0),
                theme.muted,
            )
            .size()
            .x;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(((width - text_width) / 2.0).max(0.0));
            pen::text(ui, "Add one in ", theme.body(12.0), theme.muted);
            if pen::link(ui, "Databases", 12.0).clicked() {
                outcome.open_databases = true;
            }
            pen::text(ui, ".", theme.body(12.0), theme.muted);
        });
    });
}

/// Returns the instance names a template suggests: the first MySQL or MariaDB instance for
/// Joomla, WordPress and Laravel; none for the other templates.
///
/// * `template` - the template.
/// * `choices` - every instance.
pub fn suggested(template: Template, choices: &[Choice]) -> Vec<String> {
    if !matches!(
        template,
        Template::Joomla | Template::WordPress | Template::Laravel
    ) {
        return Vec::new();
    }
    for engine in [Engine::Mysql, Engine::Mariadb] {
        if let Some(choice) = choices.iter().find(|choice| choice.engine == engine) {
            return vec![choice.name.clone()];
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(name: &str, engine: Engine) -> Choice {
        Choice {
            name: name.to_owned(),
            engine,
            port: Port(3307),
            status: InstanceStatus::Stopped,
        }
    }

    /// The list opens below when it fits there; otherwise above, at most 280 px high and
    /// never closer than 8 px to the dialog's title (design updates AP.6).
    #[test]
    fn the_open_list_keeps_to_its_height_limit() {
        let field = Rect::from_min_size(Pos2::new(450.0, 472.0), Vec2::new(460.0, 32.0));
        // Four instances in three groups fit below a field near the top.
        let high = Rect::from_min_size(Pos2::new(450.0, 100.0), Vec2::new(460.0, 32.0));
        let small = 3.0 * GROUP_TITLE_HEIGHT + 4.0 * ITEM_HEIGHT;
        let place = placement(high, small, 97.0, 632.0);
        assert!(place.below);
        assert!(place.groups_height >= small, "{place:?}");

        // Six groups above a low field: the list stops at 280 px and its groups scroll.
        let many = 6.0 * GROUP_TITLE_HEIGHT + 7.0 * ITEM_HEIGHT;
        let place = placement(field, many, 97.0, 632.0);
        assert!(!place.below);
        assert_eq!(
            place.groups_height + FOOTER_HEIGHT + LIST_CHROME,
            LIST_MAX_HEIGHT
        );

        // A small window: the list stops 8 px under the title bar.
        let low_room = Rect::from_min_size(Pos2::new(450.0, 300.0), Vec2::new(460.0, 32.0));
        let place = placement(low_room, many, 97.0, 420.0);
        assert!(!place.below);
        assert_eq!(
            place.groups_height + FOOTER_HEIGHT + LIST_CHROME,
            300.0 - LIST_GAP - 97.0
        );
    }

    #[test]
    fn php_cms_templates_suggest_the_first_mysql_or_mariadb_instance() {
        let choices = vec![
            choice("redis-8", Engine::Redis),
            choice("mariadb-11", Engine::Mariadb),
            choice("mysql-8.4", Engine::Mysql),
        ];
        assert_eq!(suggested(Template::Joomla, &choices), vec!["mysql-8.4"]);
        assert_eq!(
            suggested(Template::Laravel, &choices[..2]),
            vec!["mariadb-11"]
        );
        assert!(suggested(Template::NextJs, &choices).is_empty());
        assert!(suggested(Template::WordPress, &choices[..1]).is_empty());
    }
}
