// 1.4, 1.4b, 1.4c, 1.4e: the template grid and the fields of New project.

//! The upper part of New project (spec: 1.4): the template tiles, name, folder, domain and
//! aliases, the Start with row, and the row and domain field parts the dialog is built from.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
    text::LayoutJob,
};
use pendevo_core::api::Snapshot;
use pendevo_core::project::Template;

use crate::ui::dialogs::{self, FIELD_HEIGHT};
use crate::ui::format;
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::multi_select;

use super::Actions;
use super::form::Form;
use super::runtime::runtime_rows;

/// The width of the label column of a runtime row.
pub(super) const LABEL_WIDTH: f32 = 140.0;

/// The width of a build dropdown, wide enough for a full folder name.
pub(super) const SELECT_WIDTH: f32 = 300.0;

/// The width of the Start with field.
const START_WITH_WIDTH: f32 = 460.0;

/// Space between the label, the field and the hint of a runtime row.
pub(super) const COLUMN_GAP: f32 = 16.0;

/// Space between runtime rows.
pub(super) const ROW_GAP: f32 = 8.0;

/// The templates in the order of the grid.
const TEMPLATES: [Template; 8] = [
    Template::Blank,
    Template::Joomla,
    Template::WordPress,
    Template::Laravel,
    Template::NextJs,
    Template::Nuxt,
    Template::Vite,
    Template::Existing,
];

/// Draws the eight template tiles in two rows.
///
/// * `ui` - the body.
/// * `form` - the form; a click picks the template.
pub(super) fn template_grid(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    let gap = 8.0;
    let width = ((ui.available_width() - 3.0 * gap) / 4.0).floor();
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    for (index, template) in TEMPLATES.iter().enumerate() {
        let column = (index % 4) as f32;
        let row = (index / 4) as f32;
        let rect = Rect::from_min_size(
            Pos2::new(left + column * (width + gap), top + row * (44.0 + gap)),
            Vec2::new(width, 44.0),
        );
        let label = template_title(*template);
        let response = ui
            .interact(
                rect,
                ui.scope_id().with(("template", index)),
                Sense::click(),
            )
            .accessible_name(label);
        if response.clicked() {
            form.set_template(*template);
        }
        let selected = form.template == *template;
        let (fill, stroke) = if selected {
            (theme.primary_tint, Stroke::new(2.0, theme.primary))
        } else if response.hovered() {
            (
                theme.subtle,
                Stroke::new(theme.stroke_control, theme.control),
            )
        } else {
            (
                theme.surface,
                Stroke::new(theme.stroke_control, theme.control),
            )
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(7),
            fill,
            stroke,
            StrokeKind::Inside,
        );
        painter.text(
            Pos2::new(rect.left() + 13.0, rect.center().y - 6.0),
            Align2::LEFT_CENTER,
            label,
            theme.body(13.0),
            theme.ink,
        );
        painter.text(
            Pos2::new(rect.left() + 13.0, rect.center().y + 11.0),
            Align2::LEFT_CENTER,
            template_detail(*template),
            theme.body(10.0),
            theme.muted,
        );
    }
    ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 2.0 * 44.0 + gap),
        Sense::hover(),
    );
}

/// Returns a template's name on its tile.
///
/// * `template` - the template.
fn template_title(template: Template) -> &'static str {
    if template == Template::Existing {
        "Existing folder"
    } else {
        format::template_name(template)
    }
}

/// Returns the small line under a template's name.
///
/// * `template` - the template.
fn template_detail(template: Template) -> &'static str {
    match template {
        Template::Blank => "PHP, Node or Bun",
        Template::Joomla | Template::WordPress => "latest · PHP",
        Template::Laravel => "Composer · PHP",
        Template::NextJs | Template::Nuxt => "Node or Bun",
        Template::Vite => "React or Vue",
        Template::Existing => "PHP or Node",
    }
}

/// Draws the fields: name, folder, domain and aliases in two columns, then the runtime rows.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - versions and ports.
/// * `actions` - Browse.
pub(super) fn fields(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, actions: &mut Actions) {
    let column = ((ui.available_width() - 16.0) / 2.0).floor();
    two_columns(
        ui,
        column,
        form,
        |ui, form| {
            dialogs::label(ui, "Name");
            if dialogs::input(ui, "Name", &mut form.name, column, false, "").changed() {
                form.name_edited = true;
                form.name = form.name.to_lowercase();
            }
        },
        |ui, form| {
            dialogs::label(ui, "Folder");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let browse = PenButton::new("Browse");
                let browse_width = 72.0;
                let field = column - browse_width - 6.0;
                if dialogs::input(ui, "Folder", &mut form.folder, field, true, "").changed() {
                    form.folder_edited = true;
                }
                if ui.add(browse.min_width(browse_width)).clicked() {
                    actions.browse = true;
                }
            });
        },
    );
    ui.add_space(14.0);
    two_columns(
        ui,
        column,
        form,
        |ui, form| {
            dialogs::label(ui, "Domain");
            let suffix = &snapshot.settings.proxy.domain_suffix;
            if domain_field(ui, &mut form.domain, suffix, column).changed() {
                form.domain_edited = true;
            }
        },
        |ui, form| {
            dialogs::label(ui, "Aliases");
            dialogs::input(
                ui,
                "Aliases",
                &mut form.aliases,
                column,
                true,
                &format!(
                    "Optional, e.g. j5.{}",
                    snapshot.settings.proxy.domain_suffix
                ),
            );
        },
    );
    ui.add_space(18.0);
    runtime_rows(ui, form, snapshot);
    ui.add_space(ROW_GAP);
    start_with_row(ui, form, snapshot, actions);
}

/// Draws the Start with row (1.4c): the label, the multi-select of database instances and
/// the hint under it.
///
/// * `ui` - the body.
/// * `form` - the form.
/// * `snapshot` - the instances.
/// * `actions` - the Databases link.
fn start_with_row(ui: &mut Ui, form: &mut Form, snapshot: &Snapshot, actions: &mut Actions) {
    let theme = theme();
    let choices = multi_select::Choice::all(snapshot);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let (label, _) = ui.allocate_exact_size(
            Vec2::new(LABEL_WIDTH + COLUMN_GAP, FIELD_HEIGHT),
            Sense::hover(),
        );
        ui.painter().text(
            Pos2::new(label.left(), label.top() + FIELD_HEIGHT / 2.0),
            Align2::LEFT_CENTER,
            "Start with",
            theme.body(13.0),
            theme.ink,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let width = START_WITH_WIDTH.min(ui.available_width());
            let outcome = multi_select::show(
                ui,
                "Start with",
                &choices,
                &mut form.start_with,
                &mut form.start_with_open,
                width,
                FIELD_HEIGHT,
            );
            if outcome.changed {
                form.start_with_edited = true;
            }
            if outcome.open_databases {
                actions.open_databases = true;
            }
            pen::text(
                ui,
                "Started before the project; never stopped with it.",
                theme.body(12.0),
                theme.muted,
            );
        });
    });
}

/// Lays out two equal columns side by side.
///
/// * `ui` - the body.
/// * `width` - the width of each column.
/// * `form` - the form both columns change.
/// * `left` - draws the left column.
/// * `right` - draws the right column.
fn two_columns(
    ui: &mut Ui,
    width: f32,
    form: &mut Form,
    left: impl FnOnce(&mut Ui, &mut Form),
    right: impl FnOnce(&mut Ui, &mut Form),
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
            left(ui, form)
        });
        ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
            right(ui, form)
        });
    });
}

/// Draws the domain field with its fixed ending (`.localhost` or the suffix set in Settings).
///
/// * `ui` - the column.
/// * `domain` - the domain without the ending.
/// * `ending` - the suffix without its dot.
/// * `width` - the field's width.
///
/// Returns the text edit's response.
pub fn domain_field(ui: &mut Ui, domain: &mut String, ending: &str, width: f32) -> egui::Response {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, FIELD_HEIGHT), Sense::hover());
    let suffix = ui
        .painter()
        .layout_no_wrap(format!(".{ending}"), theme.mono(12.0), theme.muted);
    let suffix_width = suffix.size().x + 20.0;
    let suffix_rect =
        Rect::from_min_max(Pos2::new(rect.right() - suffix_width, rect.top()), rect.max);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), theme.surface);
    painter.rect_filled(
        suffix_rect,
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 6,
            se: 6,
        },
        theme.paper,
    );
    painter.line_segment(
        [suffix_rect.left_top(), suffix_rect.left_bottom()],
        Stroke::new(theme.stroke_line, theme.control),
    );
    painter.galley(
        Pos2::new(
            suffix_rect.left() + 10.0,
            rect.center().y - suffix.size().y / 2.0,
        ),
        suffix,
        theme.muted,
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(theme.stroke_line, theme.control),
        StrokeKind::Inside,
    );
    let text_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 10.0, rect.top() + 1.0),
        Pos2::new(suffix_rect.left() - 6.0, rect.bottom() - 1.0),
    );
    dialogs::edit_in(ui, text_rect, "Domain", domain, true, "")
}

/// Draws one runtime row: the label on the left, the field, and a grey hint on the right, all
/// centred on the row.
///
/// * `ui` - the body.
/// * `label` - the label.
/// * `hint` - the grey text beside the field, such as "8.3.14 · NTS x64"; empty for none.
/// * `field` - draws the field, at most [`SELECT_WIDTH`] wide.
pub(super) fn field_row(ui: &mut Ui, label: &str, hint: &str, field: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let width = ui.available_width();
    let field_left = LABEL_WIDTH + COLUMN_GAP;
    let hint_left = field_left + SELECT_WIDTH + COLUMN_GAP;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, FIELD_HEIGHT), Sense::hover());
    let middle = rect.center().y;
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left(), middle),
        Align2::LEFT_CENTER,
        label,
        theme.body(13.0),
        theme.ink,
    );
    if !hint.is_empty() {
        let mut job = LayoutJob::single_section(
            hint.to_owned(),
            egui::TextFormat::simple(theme.body(12.0), theme.muted),
        );
        job.wrap.max_width = (width - hint_left).max(40.0);
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        ui.painter().galley(
            Pos2::new(rect.left() + hint_left, middle - galley.size().y / 2.0),
            galley,
            theme.muted,
        );
    }
    let field_rect = Rect::from_min_size(
        Pos2::new(rect.left() + field_left, rect.top()),
        Vec2::new(SELECT_WIDTH, FIELD_HEIGHT),
    );
    let mut field_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    field(&mut field_ui);
}
