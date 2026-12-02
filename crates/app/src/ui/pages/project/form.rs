// 1.3, 1.3b, 1.3c, 1.3f: the parts the settings tabs are built from, and the build dropdown
// every build picker uses (1.3b, 1.3c, 1.4, 1.4b, 1.7, 2.2, 4.1, 5.1).

//! Form parts of the project settings tabs: the tab title, the white card with labelled rows,
//! text fields, dropdowns and the "changed" chip.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, Response, Sense, Ui, UiBuilder,
    Vec2,
};

use pendevo_core::api::InstalledComponent;

use crate::ui::pen;
use crate::ui::theme::theme;

/// Draws the title of a tab and the line under it.
///
/// * `ui` - where to draw.
/// * `title` - "PHP", "Runtime".
/// * `subtitle` - the line under it.
pub fn title(ui: &mut Ui, title: &str, subtitle: &str) {
    let theme = theme();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        pen::text(ui, title, theme.bold(17.0), theme.ink);
        pen::wrapped(ui, subtitle, theme.body(12.0), theme.muted);
    });
}

/// Draws a white card with a border and returns what the content returned.
///
/// * `ui` - where to draw.
/// * `content` - draws the rows.
pub fn card<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let theme = theme();
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(theme.line_stroke())
        .corner_radius(CornerRadius::same(theme.radius_card))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            content(ui)
        })
        .inner
}

/// How a row of a card is laid out.
#[derive(Debug, Clone, Copy)]
pub struct RowLayout {
    /// Width of the label column.
    pub label_width: f32,
    /// Space above and below the content.
    pub padding_y: f32,
    /// Put the label at the top instead of the middle.
    pub label_on_top: bool,
}

/// The layout of the Runtime tab: 150-point labels in the middle of the row.
pub const RUNTIME_ROW: RowLayout = RowLayout {
    label_width: 150.0,
    padding_y: 9.0,
    label_on_top: false,
};

/// The layout of the Behaviour tab: 170-point labels at the top.
pub const BEHAVIOUR_ROW: RowLayout = RowLayout {
    label_width: 170.0,
    padding_y: 12.0,
    label_on_top: true,
};

/// What sits at the right of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    None,
    /// The "changed" chip with a link ("Undo", "Reset").
    Changed(&'static str),
}

/// Draws one labelled row of a card.
///
/// * `ui` - the card's ui.
/// * `layout` - column widths and padding.
/// * `first` - the first row has no line above it.
/// * `label` - the bold label.
/// * `status` - what sits at the right.
/// * `content` - draws the middle column.
///
/// Returns whether the status link was clicked.
pub fn row(
    ui: &mut Ui,
    layout: RowLayout,
    first: bool,
    label: &str,
    status: RowStatus,
    content: impl FnOnce(&mut Ui),
) -> bool {
    let theme = theme();
    let status_width = 110.0;
    let gap = 12.0;
    let full = ui.available_rect_before_wrap();
    let left = full.left();
    let right = full.right();
    let top = full.top();
    let content_rect = Rect::from_min_max(
        Pos2::new(
            left + 14.0 + layout.label_width + gap,
            top + layout.padding_y,
        ),
        Pos2::new(right - 14.0 - status_width - gap, f32::INFINITY),
    );
    let mut middle = ui.new_child(
        UiBuilder::new()
            .max_rect(content_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    middle.spacing_mut().item_spacing.y = if layout.label_on_top { 6.0 } else { 4.0 };
    content(&mut middle);
    let content_height = middle.min_rect().height().max(30.0);
    let height = content_height + 2.0 * layout.padding_y;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full.width(), height), Sense::hover());
    let painter = ui.painter();
    if !first {
        painter.line_segment(
            [
                Pos2::new(rect.left(), rect.top() + 0.5),
                Pos2::new(rect.right(), rect.top() + 0.5),
            ],
            theme.line_stroke_of(theme.divider),
        );
    }
    let label_y = if layout.label_on_top {
        rect.top() + layout.padding_y + 15.0
    } else {
        rect.center().y
    };
    painter.text(
        Pos2::new(rect.left() + 14.0, label_y),
        Align2::LEFT_CENTER,
        label,
        theme.bold(13.0),
        theme.ink,
    );
    let RowStatus::Changed(link) = status else {
        return false;
    };
    let status_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 14.0 - status_width, label_y - 11.0),
        Vec2::new(status_width, 22.0),
    );
    let mut right_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(status_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    right_ui.spacing_mut().item_spacing.x = 8.0;
    changed_chip(&mut right_ui);
    pen::link(&mut right_ui, link, 12.0).clicked()
}

/// Draws the amber "changed" chip.
///
/// * `ui` - where to draw.
pub fn changed_chip(ui: &mut Ui) -> Response {
    let theme = theme();
    pen::tag(ui, "changed", theme.warn_box, theme.warn_text)
}

/// Draws a grey chip with mono text ("npm", "pwsh 7").
///
/// * `ui` - where to draw.
/// * `text` - the text.
pub fn code_chip(ui: &mut Ui, text: &str) -> Response {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.mono(12.0), theme.ink2);
    let size = Vec2::new(galley.size().x + 16.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme.radius_chip), theme.chip);
    ui.painter().galley(
        Pos2::new(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        theme.ink2,
    );
    response
}

/// Draws a 30-point text field.
///
/// * `ui` - where to draw.
/// * `name` - what the field holds, for screen readers.
/// * `text` - the text, changed as the user types.
/// * `width` - the field's width.
/// * `mono` - use the mono font (values, ports, commands).
/// * `highlight` - draw it blue, for a value that differs from the default.
///
/// Returns the text edit's response.
pub fn text_field(
    ui: &mut Ui,
    name: &str,
    text: &mut String,
    width: f32,
    mono: bool,
    highlight: bool,
) -> Response {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    let (fill, border) = if highlight {
        (theme.primary_tint, theme.primary)
    } else {
        (theme.surface, theme.control)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        fill,
        theme.line_stroke_of(border),
        egui::StrokeKind::Inside,
    );
    let field_rect = rect.shrink2(Vec2::new(10.0, 1.0));
    let mut field = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let font = if mono {
        theme.mono(13.0)
    } else {
        theme.body(13.0)
    };
    field
        .add(
            egui::TextEdit::singleline(text)
                .frame(egui::Frame::NONE)
                .font(font)
                .text_color(theme.ink)
                .margin(Margin::ZERO)
                .align(Align2::LEFT_CENTER)
                .min_size(field_rect.size())
                .desired_width(field_rect.width()),
        )
        .accessible_name(name)
}

/// Draws a value that cannot be edited, in a field-sized grey box.
///
/// * `ui` - where to draw.
/// * `text` - the value.
/// * `width` - the box's width.
pub fn fixed_value(ui: &mut Ui, text: &str, width: f32) -> Response {
    let theme = theme();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), theme.paper);
    // A value too long for the box ends in "…"; the whole value shows on hover.
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat::simple(theme.mono(13.0), theme.ink2),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: (width - 20.0).max(10.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    let cut = galley.elided;
    let top = rect.center().y - galley.size().y / 2.0;
    ui.painter()
        .galley(Pos2::new(rect.left() + 10.0, top), galley, theme.ink2);
    if cut {
        response.on_hover_text(text)
    } else {
        response
    }
}

/// Draws a 30-point dropdown. Each choice is a label; the picked index is written back.
///
/// * `ui` - where to draw.
/// * `name` - what the dropdown picks, unique on the page; also read by screen readers.
/// * `selected` - the index of the picked choice.
/// * `choices` - the labels.
/// * `width` - the dropdown's width.
///
/// Returns whether the choice changed.
pub fn select(
    ui: &mut Ui,
    name: &str,
    selected: &mut usize,
    choices: &[String],
    width: f32,
) -> bool {
    select_sized(ui, name, selected, choices, width, 30.0)
}

/// Draws a dropdown of any height (dialogs use 32 points).
///
/// * `ui` - where to draw.
/// * `name` - what the dropdown picks, unique on the page; also read by screen readers.
/// * `selected` - the index of the picked choice.
/// * `choices` - the labels.
/// * `width` - the dropdown's width.
/// * `height` - the dropdown's height.
///
/// Returns whether the choice changed.
pub fn select_sized(
    ui: &mut Ui,
    name: &str,
    selected: &mut usize,
    choices: &[String],
    width: f32,
    height: f32,
) -> bool {
    let theme = theme();
    let before = *selected;
    let text = choices.get(*selected).cloned().unwrap_or_default();
    ui.scope(|ui| {
        style_select(ui, height);
        egui::ComboBox::from_id_salt(name)
            .selected_text(
                egui::RichText::new(text)
                    .font(theme.body(13.0))
                    .color(theme.ink),
            )
            .width(width)
            .wrap_mode(egui::TextWrapMode::Truncate)
            .show_ui(ui, |ui| {
                for (index, choice) in choices.iter().enumerate() {
                    ui.selectable_value(
                        selected,
                        index,
                        egui::RichText::new(choice).font(theme.body(13.0)),
                    );
                }
            })
            .response
            .accessible_name(name);
    });
    *selected != before
}

/// Gives a dropdown its look: the height, the padding, a white fill and a grey border.
///
/// * `ui` - the scope the dropdown is drawn in.
/// * `height` - the dropdown's height.
fn style_select(ui: &mut Ui, height: f32) {
    let theme = theme();
    ui.spacing_mut().interact_size.y = height;
    ui.spacing_mut().button_padding = Vec2::new(8.0, (height - 18.0) / 2.0);
    let visuals = ui.visuals_mut();
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_fill = theme.surface;
        widget.weak_bg_fill = theme.surface;
        widget.bg_stroke = theme.line_stroke_of(theme.control);
        widget.corner_radius = CornerRadius::same(6);
        widget.fg_stroke.color = theme.ink;
        widget.expansion = 0.0;
    }
}

/// One choice of a build dropdown (design updates T): a build is picked by its folder, so the
/// folder name is the main text and the version and build follow in grey.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildChoice {
    /// The main text: the folder name, or a word such as "Newest" or "None".
    pub title: String,
    /// The grey text, such as "8.4.16 · NTS x64"; empty for none.
    pub detail: String,
    /// The main text is grey too (None).
    pub muted: bool,
}

impl BuildChoice {
    /// Returns the choice of an installed build: its folder name, then "8.4.16 · NTS x64".
    ///
    /// * `build` - the build.
    ///
    /// Returns the choice.
    pub fn of_build(build: &InstalledComponent) -> BuildChoice {
        let detail = if build.build.is_empty() {
            build.version.clone()
        } else {
            format!("{} · {}", build.version, build.build)
        };
        BuildChoice {
            title: build.folder_name.clone(),
            detail,
            muted: false,
        }
    }

    /// Returns the choice of an installed build in a list that mixes components (web servers,
    /// MySQL and MariaDB): its folder name, then "Apache 2.4.71 · x64".
    ///
    /// * `build` - the build.
    ///
    /// Returns the choice.
    pub fn of_build_named(build: &InstalledComponent) -> BuildChoice {
        let mut choice = BuildChoice::of_build(build);
        choice.detail = format!("{} {}", build.kind.display_name(), choice.detail);
        choice
    }

    /// Returns a choice that is not a build, such as "Newest" or "8.2.29 (download)".
    ///
    /// * `title` - the text.
    ///
    /// Returns the choice.
    pub fn plain(title: &str) -> BuildChoice {
        BuildChoice {
            title: title.to_owned(),
            detail: String::new(),
            muted: false,
        }
    }

    /// Returns a grey choice that picks nothing, such as "None".
    ///
    /// * `title` - the text.
    ///
    /// Returns the choice.
    pub fn nothing(title: &str) -> BuildChoice {
        BuildChoice {
            title: title.to_owned(),
            detail: String::new(),
            muted: true,
        }
    }

    /// Returns the choice with a note added to its grey text, such as "LTS" or "same as
    /// shop-api".
    ///
    /// * `note` - the note.
    ///
    /// Returns the choice.
    pub fn with_note(mut self, note: &str) -> BuildChoice {
        if self.detail.is_empty() {
            self.detail = note.to_owned();
        } else {
            self.detail = format!("{} · {note}", self.detail);
        }
        self
    }

    /// Returns the main text and the grey text on one line, for hover text and tests.
    pub fn full_text(&self) -> String {
        if self.detail.is_empty() {
            self.title.clone()
        } else {
            format!("{} · {}", self.title, self.detail)
        }
    }
}

/// Draws a dropdown of builds (design updates T). The closed dropdown shows the picked folder
/// name, cut with "…" when it is too long (hover shows all of it with the version); the open
/// list shows each folder name with its version and build in grey below it.
///
/// * `ui` - where to draw.
/// * `name` - what the dropdown picks, unique on the page; also read by screen readers.
/// * `selected` - the index of the picked choice.
/// * `choices` - the choices.
/// * `width` - the dropdown's width.
/// * `height` - the dropdown's height (30 points on pages, 32 in dialogs).
///
/// Returns whether the choice changed.
pub fn build_select(
    ui: &mut Ui,
    name: &str,
    selected: &mut usize,
    choices: &[BuildChoice],
    width: f32,
    height: f32,
) -> bool {
    let theme = theme();
    let before = *selected;
    let picked = choices
        .get(*selected)
        .cloned()
        .unwrap_or_else(|| BuildChoice::plain(""));
    let title_color = if picked.muted { theme.muted } else { theme.ink };
    // The picked text is cut at the dropdown's width rather than the row's.
    let size = Vec2::new(width, height);
    let response = ui
        .allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            style_select(ui, height);
            egui::ComboBox::from_id_salt(name)
                .selected_text(
                    egui::RichText::new(&picked.title)
                        .font(theme.body(13.0))
                        .color(title_color),
                )
                .width(width)
                .wrap_mode(egui::TextWrapMode::Truncate)
                .show_ui(ui, |ui| {
                    for (index, choice) in choices.iter().enumerate() {
                        ui.selectable_value(selected, index, choice_text(choice))
                            .accessible_name(choice.full_text());
                    }
                })
                .response
                .accessible_name(name)
        })
        .inner;
    // The room for the text: the width less the padding on both sides and the arrow.
    let room = width - 16.0 - ui.spacing().icon_width - ui.spacing().item_spacing.x;
    let title_width = ui
        .painter()
        .layout_no_wrap(picked.title.clone(), theme.body(13.0), title_color)
        .size()
        .x;
    if title_width > room {
        response.on_hover_text(picked.full_text());
    }
    *selected != before
}

/// Lays out one choice of the open build list: the main text, and the grey text on a second,
/// smaller line.
///
/// * `choice` - the choice.
///
/// Returns the text for the list item.
fn choice_text(choice: &BuildChoice) -> egui::text::LayoutJob {
    let theme = theme();
    let mut job = egui::text::LayoutJob::default();
    let title_color = if choice.muted { theme.muted } else { theme.ink };
    job.append(
        &choice.title,
        0.0,
        egui::TextFormat::simple(theme.body(13.0), title_color),
    );
    if !choice.detail.is_empty() {
        job.append(
            &format!("\n{}", choice.detail),
            0.0,
            egui::TextFormat::simple(theme.body(11.5), theme.muted),
        );
    }
    job
}

/// Draws a grey note under a field.
///
/// * `ui` - where to draw.
/// * `text` - the note.
pub fn note(ui: &mut Ui, text: &str) -> Response {
    let theme = theme();
    pen::wrapped(ui, text, theme.body(12.0), theme.muted)
}

/// Draws a grey note with parts in mono, such as file names and commands.
///
/// * `ui` - where to draw.
/// * `parts` - (text, mono) pairs.
pub fn note_with_code(ui: &mut Ui, parts: &[(&str, bool)]) -> Response {
    let theme = theme();
    let spans: Vec<(&str, egui::FontId, egui::Color32)> = parts
        .iter()
        .map(|(text, mono)| {
            let font = if *mono {
                theme.mono(12.0)
            } else {
                theme.body(12.0)
            };
            (*text, font, theme.muted)
        })
        .collect();
    pen::spans(ui, &spans)
}

/// Draws an amber box with a bold title on the left and text on the right.
///
/// * `ui` - where to draw.
/// * `title` - the bold part.
/// * `parts` - (text, mono) pairs of the explanation.
pub fn warning(ui: &mut Ui, title: &str, parts: &[(&str, bool)]) {
    let theme = theme();
    pen::warn_box(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            pen::text(ui, title, theme.bold(12.0), theme.warn_text);
            let spans: Vec<(&str, egui::FontId, egui::Color32)> = parts
                .iter()
                .map(|(text, mono)| {
                    let font = if *mono {
                        theme.mono(12.0)
                    } else {
                        theme.body(12.0)
                    };
                    (*text, font, theme.warn_text)
                })
                .collect();
            pen::spans(ui, &spans);
        });
    });
}

#[cfg(all(test, feature = "design-preview"))]
mod build_choice_tests {
    use super::*;
    use pendevo_core::catalog::ComponentKind;

    #[test]
    fn two_builds_of_one_version_are_told_apart_by_their_folder_names() {
        let snapshot = crate::dev::fixtures::snapshot("3.2");
        let choices: Vec<BuildChoice> = snapshot
            .components
            .usable_builds(ComponentKind::Php)
            .into_iter()
            .map(BuildChoice::of_build)
            .collect();
        let twins: Vec<&BuildChoice> = choices
            .iter()
            .filter(|choice| choice.detail == "8.4.15 · NTS x64")
            .collect();
        assert_eq!(twins.len(), 2, "{choices:?}");
        assert_ne!(twins[0].title, twins[1].title);
        assert!(
            choices
                .iter()
                .any(|choice| choice.title == "php84-custom-pecl"),
            "{choices:?}"
        );
        assert_eq!(
            BuildChoice::plain("Newest")
                .with_note("php-8.5.13")
                .full_text(),
            "Newest · php-8.5.13"
        );
    }
}
