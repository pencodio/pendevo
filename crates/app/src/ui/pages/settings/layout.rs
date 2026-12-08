// 4.1, 4.1b, 4.1c, 4.1d, 4.1n: the groups and rows every Settings tab is built from.

//! The parts of the Settings tabs: a group (a white box with a heading), the setting row with
//! its label, field and grey hint, fields side by side, and the build dropdown row.

use eframe::egui::{self, Align, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};
use pendevo_core::api::Snapshot;
use pendevo_core::catalog::ComponentKind;

use crate::ui::format;
use crate::ui::pages::project::form;
use crate::ui::pen;
use crate::ui::theme::theme;

/// Space between fields that sit side by side with their label above.
const FIELD_GAP: f32 = 16.0;

/// The width of the label column of a setting row.
const LABEL_WIDTH: f32 = 180.0;

/// The widest field of a setting row.
pub(super) const FIELD_WIDTH: f32 = 300.0;

/// Space between the columns of a setting row.
const COLUMN_GAP: f32 = 16.0;

/// Space between setting rows.
const ROW_GAP: f32 = 8.0;

/// The height of a field.
pub(super) const FIELD_HEIGHT: f32 = 30.0;

/// Draws a group of a tab: a white box with a small heading.
///
/// * `ui` - the tab.
/// * `title` - the heading.
/// * `content` - draws what is under the heading.
///
/// Returns the box's response, so a caller can scroll to it.
pub(super) fn group(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) -> egui::Response {
    let theme = theme();
    let padding = Margin {
        left: 16,
        right: 16,
        top: 12,
        bottom: 14,
    };
    pen::card(padding)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            pen::text(ui, title, theme.bold(14.0), theme.ink);
            ui.add_space(10.0);
            content(ui);
        })
        .response
}

/// Draws setting rows one under the other, [`ROW_GAP`] apart.
///
/// * `ui` - the group.
/// * `rows` - draws the rows.
pub(super) fn rows(ui: &mut Ui, rows: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, ROW_GAP);
        rows(ui);
    });
}

/// A grey hint beside a field: (text, mono) parts.
type Hint<'a> = &'a [(&'a str, bool)];

/// Draws one setting row: the label on the left, the field, and a grey hint on the right, all
/// centred on the row.
///
/// * `ui` - the group.
/// * `label` - the label.
/// * `hint` - the hint; empty for none.
/// * `field` - draws the field, at most [`FIELD_WIDTH`] wide and [`FIELD_HEIGHT`] tall.
pub(super) fn setting_row(ui: &mut Ui, label: &str, hint: Hint<'_>, field: impl FnOnce(&mut Ui)) {
    setting_row_with_colour(ui, label, hint, theme().muted, field);
}

/// Draws one setting row whose hint has its own colour, such as the red or amber line of the
/// Domain suffix (design updates BH.5, BH.6).
///
/// * `ui` - the group.
/// * `label` - the label.
/// * `hint` - the hint; empty for none.
/// * `colour` - the hint's colour.
/// * `field` - draws the field, at most [`FIELD_WIDTH`] wide and [`FIELD_HEIGHT`] tall.
pub(super) fn setting_row_with_colour(
    ui: &mut Ui,
    label: &str,
    hint: Hint<'_>,
    colour: egui::Color32,
    field: impl FnOnce(&mut Ui),
) {
    let theme = theme();
    let width = ui.available_width();
    let field_left = LABEL_WIDTH + COLUMN_GAP;
    let hint_left = field_left + FIELD_WIDTH + COLUMN_GAP;
    let hint_width = (width - hint_left).max(80.0);
    let hint_galley = if hint.is_empty() {
        None
    } else {
        let mut job = egui::text::LayoutJob::default();
        for (text, mono) in hint {
            let font = if *mono {
                theme.mono(12.0)
            } else {
                theme.body(12.0)
            };
            job.append(text, 0.0, egui::TextFormat::simple(font, colour));
        }
        job.wrap.max_width = hint_width;
        Some(ui.fonts_mut(|fonts| fonts.layout_job(job)))
    };
    let mut label_job = egui::text::LayoutJob::single_section(
        label.to_owned(),
        egui::TextFormat::simple(theme.body(13.0), theme.ink2),
    );
    label_job.wrap.max_width = LABEL_WIDTH;
    let label_galley = ui.fonts_mut(|fonts| fonts.layout_job(label_job));
    let height = [
        FIELD_HEIGHT,
        label_galley.size().y,
        hint_galley.as_ref().map_or(0.0, |galley| galley.size().y),
    ]
    .into_iter()
    .fold(0.0, f32::max);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let middle = rect.center().y;
    ui.painter().galley(
        Pos2::new(rect.left(), middle - label_galley.size().y / 2.0),
        label_galley,
        theme.ink2,
    );
    if let Some(galley) = hint_galley {
        ui.painter().galley(
            Pos2::new(rect.left() + hint_left, middle - galley.size().y / 2.0),
            galley,
            colour,
        );
    }
    let field_rect = Rect::from_min_size(
        Pos2::new(rect.left() + field_left, middle - FIELD_HEIGHT / 2.0),
        Vec2::new(FIELD_WIDTH, FIELD_HEIGHT),
    );
    let mut field_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field(&mut field_ui);
}

/// Draws something that starts under the fields of the setting rows and runs to the right
/// edge, such as a checkbox or a warning.
///
/// * `ui` - the group.
/// * `content` - draws it.
pub(super) fn row_without_label(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(LABEL_WIDTH + COLUMN_GAP);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), FIELD_HEIGHT),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_height(FIELD_HEIGHT);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_height(FIELD_HEIGHT);
                    content(ui);
                });
            },
        );
    });
}

/// One field of a row: its label, and what draws it at a given width.
type Field<'a> = (&'a str, Box<dyn FnOnce(&mut Ui, f32) + 'a>);

/// Draws fields side by side, each with its label above it (for short values such as the
/// PHP defaults and the port ranges).
///
/// * `ui` - the group.
/// * `columns` - how many columns the group's width is split into.
/// * `fields` - each field's label and content.
pub(super) fn field_row(ui: &mut Ui, columns: usize, fields: Vec<Field<'_>>) {
    let width = ui.available_width();
    let column = ((width - FIELD_GAP * (columns as f32 - 1.0)) / columns as f32).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = FIELD_GAP;
        for (label, content) in fields {
            ui.allocate_ui_with_layout(
                Vec2::new(column, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.set_width(column);
                    if !label.is_empty() {
                        pen::text(ui, label, theme().body(12.0), theme().ink2);
                        ui.add_space(4.0);
                    }
                    content(ui, column);
                },
            );
        }
    });
}

/// Draws a text field.
///
/// * `ui` - the field's column.
/// * `name` - its name for screen readers.
/// * `text` - its text.
/// * `width` - its width.
/// * `mono` - whether it holds a path or a value.
pub(super) fn text_field(ui: &mut Ui, name: &str, text: &mut String, width: f32, mono: bool) {
    form::text_field(ui, name, text, width, mono, false);
}

/// Draws a text field with a red border, for a value that is refused (design updates BH.5).
///
/// * `ui` - the field's column.
/// * `name` - its name for screen readers.
/// * `text` - its text.
/// * `width` - its width.
pub(super) fn refused_text_field(ui: &mut Ui, name: &str, text: &mut String, width: f32) {
    let response = form::text_field(ui, name, text, width, false, false);
    // The field's frame is 10 points wider on each side and 1 taller than its text edit.
    let frame = response.rect.expand2(Vec2::new(10.0, 1.0));
    ui.painter().rect_stroke(
        frame,
        egui::CornerRadius::same(6),
        theme().line_stroke_of(theme().error_dot),
        egui::StrokeKind::Inside,
    );
}

/// The choices of a build dropdown (design updates T): "Newest" first, then each usable build by
/// its folder name, and the saved build when it was removed.
struct BuildChoices {
    /// What each choice saves: `None` for the newest, else a build id.
    pins: Vec<Option<String>>,
    /// What each choice shows.
    choices: Vec<form::BuildChoice>,
    /// The picked choice.
    index: usize,
}

impl BuildChoices {
    /// Lists the choices and finds the picked one.
    ///
    /// * `value` - the picked build id; `None` for the newest. A version saved by an older
    ///   PenDevo picks the build it resolves to.
    /// * `snapshot` - the installed builds.
    /// * `kind` - the component.
    fn new(value: Option<&str>, snapshot: &Snapshot, kind: ComponentKind) -> BuildChoices {
        let components = &snapshot.components;
        let builds = components.usable_builds(kind);
        let mut pins: Vec<Option<String>> = vec![None];
        let mut newest = form::BuildChoice::plain("Newest");
        if let Some(first) = builds.first() {
            newest = newest.with_note(&first.folder_name);
        }
        let mut choices = vec![newest];
        for build in &builds {
            pins.push(Some(format::build_pin(build)));
            choices.push(form::BuildChoice::of_build(build));
        }
        let saved_build = value
            .and_then(|saved| components.build(kind, saved))
            .filter(|build| build.is_usable());
        let index = match (value, saved_build) {
            (None, _) => 0,
            (Some(_), Some(found)) => builds
                .iter()
                .position(|build| std::ptr::eq(*build, found))
                .map_or(0, |position| position + 1),
            (Some(saved), None) => {
                // The build was removed: Newest is used until another one is picked.
                pins.push(Some(saved.to_owned()));
                choices.push(
                    form::BuildChoice::nothing(&components.version_of(kind, saved))
                        .with_note("missing, the newest is used"),
                );
                pins.len() - 1
            }
        };
        BuildChoices {
            pins,
            choices,
            index,
        }
    }

    /// Returns the grey text beside the dropdown: the picked build's version and build, such
    /// as "8.3.14 · NTS x64"; empty for Newest.
    fn hint(&self) -> String {
        if self.index == 0 {
            return String::new();
        }
        self.choices
            .get(self.index)
            .map(|choice| choice.detail.clone())
            .unwrap_or_default()
    }
}

/// Draws a setting row with a build dropdown and the picked build's version beside it. A pick
/// saves the build id.
///
/// * `ui` - the group.
/// * `label` - the row's label.
/// * `name` - the dropdown's name for screen readers.
/// * `value` - the picked build id; `None` for the newest. A version saved by an older
///   PenDevo stays as it is until another build is picked.
/// * `snapshot` - the installed builds.
/// * `kind` - the component.
pub(super) fn build_row(
    ui: &mut Ui,
    label: &str,
    name: &str,
    value: &mut Option<String>,
    snapshot: &Snapshot,
    kind: ComponentKind,
) {
    let mut list = BuildChoices::new(value.as_deref(), snapshot, kind);
    let hint = list.hint();
    setting_row(ui, label, &[(hint.as_str(), false)], |ui| {
        if form::build_select(
            ui,
            name,
            &mut list.index,
            &list.choices,
            FIELD_WIDTH,
            FIELD_HEIGHT,
        ) && let Some(pin) = list.pins.get(list.index)
        {
            *value = pin.clone();
        }
    });
}

/// Draws a setting row whose right column is drawn by the caller and may wrap: the label and
/// the field stay centred on the first line.
///
/// * `ui` - the group.
/// * `label` - the label.
/// * `field` - draws the field, at most [`FIELD_WIDTH`] wide.
/// * `status` - draws the right column.
pub(super) fn status_row(
    ui: &mut Ui,
    label: &str,
    field: impl FnOnce(&mut Ui),
    status: impl FnOnce(&mut Ui),
) {
    let theme = theme();
    let width = ui.available_width();
    let top_left = ui.cursor().min;
    let field_left = LABEL_WIDTH + COLUMN_GAP;
    let status_left = field_left + FIELD_WIDTH + COLUMN_GAP;
    let status_rect = Rect::from_min_size(
        Pos2::new(top_left.x + status_left, top_left.y),
        Vec2::new((width - status_left).max(80.0), FIELD_HEIGHT),
    );
    let mut status_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(status_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    status(&mut status_ui);
    let height = status_ui.min_rect().height().max(FIELD_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let middle = rect.top() + FIELD_HEIGHT / 2.0;
    let galley =
        ui.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), theme.body(13.0), theme.ink2));
    ui.painter().galley(
        Pos2::new(rect.left(), middle - galley.size().y / 2.0),
        galley,
        theme.ink2,
    );
    let field_rect = Rect::from_min_size(
        Pos2::new(rect.left() + field_left, rect.top()),
        Vec2::new(FIELD_WIDTH, FIELD_HEIGHT),
    );
    let mut field_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field(&mut field_ui);
}
