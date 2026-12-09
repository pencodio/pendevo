// 1.3d, 1.3e: the dark log panel of the project Logs tab and the Service log dialog.

//! Shows log lines from one or more sources on a dark panel (spec: UI rules 11). Only the
//! visible rows are drawn; each line is laid out once and kept as a galley. Lines never wrap:
//! the panel scrolls sideways. Click a line to select it, Shift+click or drag to extend,
//! Ctrl+C copies the selection as plain text, Ctrl+A selects every line in memory.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, Galley, Margin, Pos2, ScrollArea, Sense, Ui, Vec2, text::LayoutJob,
};
use pendevo_core::api::LogHandle;
use pendevo_core::logs::clean::{Color, Style};
use pendevo_core::logs::tail::LogLine;
use pendevo_core::sync::lock;

use crate::ui::theme::theme;

/// Height of one log row.
const ROW_HEIGHT: f32 = 20.0;

/// Width of the source prefix in All, in characters.
const PREFIX_CHARS: usize = 7;

/// Galleys kept before the cache is emptied.
const MAX_CACHED: usize = 20_000;

/// One source shown in the panel.
pub struct Source<'a> {
    /// The short name in front of each line in All ("vite", "php").
    pub prefix: &'a str,
    /// Picks the prefix colour from the theme.
    pub color_index: usize,
    pub buffer: &'a LogHandle,
}

/// What the panel remembers between frames.
#[derive(Debug, Clone)]
pub struct LogViewState {
    /// Keep the newest line in view.
    pub follow: bool,
    /// What is shown; a new key starts over.
    key: String,
    /// Every line in order: (source index, line number since the source started).
    order: Vec<(usize, u64)>,
    /// What each source looked like when `order` was built: lines ever added and kept.
    seen: Vec<(u64, usize)>,
    galleys: HashMap<(usize, u64), Arc<Galley>>,
    widest: f32,
    /// Selected rows, first and last, inclusive.
    selection: Option<(usize, usize)>,
    anchor: Option<usize>,
    /// Clear view: per buffer (by its address), the lines ever added when it was cleared.
    /// Only the view forgets them; the buffer, which `pendevo logs` reads, keeps them
    /// (roadmap 42.9).
    cleared: HashMap<usize, u64>,
}

impl Default for LogViewState {
    fn default() -> LogViewState {
        LogViewState {
            follow: true,
            key: String::new(),
            order: Vec::new(),
            seen: Vec::new(),
            galleys: HashMap::new(),
            widest: 0.0,
            selection: None,
            anchor: None,
            cleared: HashMap::new(),
        }
    }
}

impl LogViewState {
    /// Rebuilds the line order when the sources or their lines changed.
    ///
    /// * `key` - names what is shown; a new key starts over.
    /// * `sources` - the sources.
    fn refresh(&mut self, key: &str, sources: &[Source<'_>]) {
        if self.key != key {
            let follow = self.follow;
            let cleared = std::mem::take(&mut self.cleared);
            *self = LogViewState::default();
            self.follow = follow;
            self.cleared = cleared;
            self.key = key.to_owned();
        }
        let mut seen = Vec::with_capacity(sources.len());
        for source in sources {
            let buffer = lock(source.buffer);
            seen.push((buffer.added(), buffer.lines().len()));
        }
        if seen == self.seen {
            return;
        }
        let mut entries: Vec<(u64, usize, u64)> = Vec::new();
        for (index, source) in sources.iter().enumerate() {
            let from = self.cleared_mark(source.buffer);
            let buffer = lock(source.buffer);
            let first = buffer.added() - buffer.lines().len() as u64;
            for (offset, line) in buffer.lines().iter().enumerate() {
                let number = first + offset as u64;
                if number >= from {
                    entries.push((line.time_ms, index, number));
                }
            }
        }
        if sources.len() > 1 {
            // Merged by time; lines of one source keep their order.
            entries.sort_by_key(|entry| entry.0);
        }
        self.order = entries
            .into_iter()
            .map(|(_, source, number)| (source, number))
            .collect();
        if self.seen.len() != seen.len() {
            self.galleys.clear();
        }
        self.seen = seen;
        if let Some((_, last)) = self.selection
            && last >= self.order.len()
        {
            self.selection = None;
            self.anchor = None;
        }
    }
}

impl LogViewState {
    /// Clear view: hides the lines a buffer holds now. The buffer keeps them, so `pendevo
    /// logs` and the log file still have them (roadmap 42.9); new lines show as they come.
    ///
    /// * `buffer` - the buffer of the log shown.
    pub fn clear_view(&mut self, buffer: &LogHandle) {
        let added = lock(buffer).added();
        self.cleared.insert(buffer_key(buffer), added);
        // The order is built again on the next frame.
        self.seen.clear();
        self.selection = None;
        self.anchor = None;
    }

    /// Returns the first line number the view shows of a buffer: 0, or the lines ever added
    /// when it was cleared.
    ///
    /// * `buffer` - the buffer.
    fn cleared_mark(&self, buffer: &LogHandle) -> u64 {
        self.cleared.get(&buffer_key(buffer)).copied().unwrap_or(0)
    }
}

/// Returns a key that names a buffer while it lives: its address.
///
/// * `buffer` - the buffer.
fn buffer_key(buffer: &LogHandle) -> usize {
    Arc::as_ptr(buffer) as usize
}

/// Returns one line of a source by its number, if it is still kept.
///
/// * `source` - the source.
/// * `number` - the line number since the source started.
fn line_at(source: &Source<'_>, number: u64) -> Option<LogLine> {
    let buffer = lock(source.buffer);
    let first = buffer.added() - buffer.lines().len() as u64;
    let index = usize::try_from(number.checked_sub(first)?).ok()?;
    buffer.lines().get(index).cloned()
}

/// Draws the panel. It fills the space it is given.
///
/// * `ui` - where to draw.
/// * `state` - follow, selection and cached lines.
/// * `key` - names what is shown ("shop-next/app"); a new key resets the view.
/// * `sources` - the sources; with more than one, lines are merged by time and prefixed.
pub fn show(ui: &mut Ui, state: &mut LogViewState, key: &str, sources: &[Source<'_>]) {
    let theme = theme();
    state.refresh(key, sources);
    let prefixed = sources.len() > 1;
    let size = ui.available_size();
    let (panel, panel_response) = ui.allocate_exact_size(size, Sense::click());
    ui.painter()
        .rect_filled(panel, CornerRadius::same(theme.radius_card), theme.log_bg);
    let inner = panel - Margin::symmetric(16, 14);
    let mut content = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    content.set_clip_rect(inner);
    // Rows are exactly ROW_HEIGHT apart, and the dark panel needs no fade at its edges.
    content.spacing_mut().item_spacing = Vec2::ZERO;
    content.spacing_mut().scroll.fade.strength = 0.0;

    if state.order.is_empty() {
        content.painter().text(
            inner.left_top(),
            egui::Align2::LEFT_TOP,
            "No log lines yet.",
            theme.mono(12.0),
            theme.log_dim,
        );
        return;
    }

    let mut clicked_row: Option<(usize, bool)> = None;
    let mut dragged_to: Option<usize> = None;
    let rows = state.order.len();
    let widest = state.widest;
    let follow = state.follow;
    ScrollArea::both()
        .id_salt(("log-view", key))
        .auto_shrink([false, false])
        .stick_to_bottom(follow)
        .show_rows(&mut content, ROW_HEIGHT, rows, |ui, range| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let width = ui.available_width().max(widest + 8.0);
            for row in range {
                let (source_index, number) = state.order[row];
                let galley = match state.galleys.get(&(source_index, number)) {
                    Some(galley) => galley.clone(),
                    None => {
                        let galley = match line_at(&sources[source_index], number) {
                            Some(line) => layout(ui, &line, &sources[source_index], prefixed),
                            None => layout_text(ui, "", theme.log_text),
                        };
                        if state.galleys.len() > MAX_CACHED {
                            state.galleys.clear();
                        }
                        state.widest = state.widest.max(galley.size().x);
                        state.galleys.insert((source_index, number), galley.clone());
                        galley
                    }
                };
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::click_and_drag());
                if let Some((first, last)) = state.selection
                    && row >= first
                    && row <= last
                {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::ZERO, theme.log_selection);
                }
                let top = rect.center().y - galley.size().y / 2.0;
                ui.painter()
                    .galley(Pos2::new(rect.left(), top), galley, theme.log_text);
                if response.clicked() {
                    let shift = ui.input(|input| input.modifiers.shift);
                    clicked_row = Some((row, shift));
                }
                if response.drag_started() {
                    clicked_row = Some((row, false));
                }
                // While a drag that started on a line goes on, the row under the pointer
                // ends the selection.
                let dragging = ui.ctx().dragged_id().is_some();
                if dragging
                    && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                    && rect.y_range().contains(pointer.y)
                {
                    dragged_to = Some(row);
                }
            }
        });

    if let Some((row, shift)) = clicked_row {
        match (shift, state.anchor) {
            (true, Some(anchor)) => state.selection = Some((anchor.min(row), anchor.max(row))),
            _ => {
                state.anchor = Some(row);
                state.selection = Some((row, row));
            }
        }
    } else if let (Some(row), Some(anchor)) = (dragged_to, state.anchor) {
        state.selection = Some((anchor.min(row), anchor.max(row)));
    }

    let hovered = panel_response.hovered() || ui.rect_contains_pointer(panel);
    if hovered && ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::A)) {
        state.anchor = Some(0);
        state.selection = Some((0, rows - 1));
    }
    let copy = ui.input(|input| {
        input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Copy))
    });
    if copy
        && hovered
        && let Some((first, last)) = state.selection
    {
        let mut text = String::new();
        for &(source_index, number) in &state.order[first..=last] {
            if let Some(line) = line_at(&sources[source_index], number) {
                if prefixed {
                    text.push_str(&format!(
                        "{:<width$}| ",
                        sources[source_index].prefix,
                        width = PREFIX_CHARS
                    ));
                }
                text.push_str(&line.line.text());
                text.push('\n');
            }
        }
        ui.ctx().copy_text(text);
    }
}

/// Lays out one line: the coloured prefix in All, then the spans in their ANSI colours.
///
/// * `ui` - for the fonts.
/// * `line` - the line.
/// * `source` - its source, for the prefix.
/// * `prefixed` - whether to put the prefix in front.
///
/// Returns the laid-out line.
fn layout(ui: &Ui, line: &LogLine, source: &Source<'_>, prefixed: bool) -> Arc<Galley> {
    let theme = theme();
    let font = theme.mono(12.0);
    let mut job = LayoutJob::default();
    if prefixed {
        let color = theme.log_sources[source.color_index % theme.log_sources.len()];
        let prefix = format!("{:<width$}│ ", source.prefix, width = PREFIX_CHARS);
        job.append(&prefix, 0.0, egui::TextFormat::simple(font.clone(), color));
    }
    ui.fonts_mut(|fonts| {
        for span in &line.line.spans {
            let text = drawable(fonts, &font, &span.text);
            job.append(&text, 0.0, span_format(&span.style, font.clone()));
        }
        job.wrap.max_width = f32::INFINITY;
        fonts.layout_job(job)
    })
}

/// Returns the text with the symbols the log font cannot draw replaced by a look-alike it
/// can, such as the "✓" that Next.js and Vite print.
///
/// * `fonts` - the fonts, to check which glyphs exist.
/// * `font` - the log font.
/// * `text` - the text of a span.
///
/// Returns the text to draw.
fn drawable(
    fonts: &mut egui::epaint::text::FontsView<'_>,
    font: &egui::FontId,
    text: &str,
) -> String {
    if fonts.has_glyphs(font, text) {
        return text.to_owned();
    }
    let mut result = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control() || fonts.has_glyph(font, character) {
            result.push(character);
            continue;
        }
        let look_alike = match character {
            '✓' | '✔' => '√',
            '✗' | '✘' | '✕' | '✖' => '×',
            '➜' | '➔' | '→' => '>',
            _ => '?',
        };
        if fonts.has_glyph(font, look_alike) {
            result.push(look_alike);
        } else {
            result.push('?');
        }
    }
    result
}

/// Lays out plain text in one colour.
///
/// * `ui` - for the fonts.
/// * `text` - the text.
/// * `color` - its colour.
///
/// Returns the laid-out text.
fn layout_text(ui: &Ui, text: &str, color: Color32) -> Arc<Galley> {
    let font = theme().mono(12.0);
    ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font, color))
}

/// Returns the text format of an ANSI style.
///
/// * `style` - the style of a span.
/// * `font` - the log font.
fn span_format(style: &Style, font: egui::FontId) -> egui::TextFormat {
    let theme = theme();
    let mut foreground = match style.foreground {
        Some(color) => terminal_color(color),
        None => theme.log_text,
    };
    let mut background = style
        .background
        .map(terminal_color)
        .unwrap_or(Color32::TRANSPARENT);
    if style.inverse {
        let swapped = if background == Color32::TRANSPARENT {
            theme.log_bg
        } else {
            background
        };
        background = foreground;
        foreground = swapped;
    }
    if style.dim {
        foreground = foreground.gamma_multiply(0.6);
    }
    let mut format = egui::TextFormat::simple(font, foreground);
    format.background = background;
    format.italics = style.italic;
    if style.underline {
        format.underline = egui::Stroke::new(1.0, foreground);
    }
    format
}

/// Returns the colour of a terminal colour value.
///
/// * `color` - a palette index or an RGB value.
fn terminal_color(color: Color) -> Color32 {
    match color {
        Color::Indexed(index) => theme().ansi_256(index),
        Color::Rgb(red, green, blue) => Color32::from_rgb(red, green, blue),
    }
}

/// Returns the bounds of the selected rows, for tests.
#[cfg(test)]
pub fn selection(state: &LogViewState) -> Option<(usize, usize)> {
    state.selection
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use pendevo_core::logs::clean::StyledLine;
    use pendevo_core::logs::tail::LogBuffer;

    use super::*;

    fn buffer(lines: &[(u64, &str)]) -> LogHandle {
        let mut buffer = LogBuffer::default();
        for (time, text) in lines {
            buffer.push(LogLine {
                time_ms: *time,
                source: Arc::from("test"),
                line: StyledLine::plain(text, Style::default()),
            });
        }
        Arc::new(Mutex::new(buffer))
    }

    /// Clear view hides the lines in the view only: the buffer keeps them for `pendevo logs`,
    /// and new lines show (roadmap 42.9).
    #[test]
    fn clear_view_forgets_lines_only_in_the_view() {
        let log = buffer(&[(1, "old 1"), (2, "old 2")]);
        let sources = [Source {
            prefix: "a",
            color_index: 0,
            buffer: &log,
        }];
        let mut state = LogViewState::default();
        state.refresh("svc", &sources);
        assert_eq!(state.order.len(), 2);
        state.clear_view(&log);
        state.refresh("svc", &sources);
        assert!(state.order.is_empty());
        assert_eq!(lock(&log).lines().len(), 2);
        lock(&log).push(LogLine {
            time_ms: 3,
            source: Arc::from("test"),
            line: StyledLine::plain("new", Style::default()),
        });
        state.refresh("other-tab", &sources);
        assert_eq!(state.order, vec![(0, 2)]);
    }

    #[test]
    fn sources_are_merged_by_time() {
        let first = buffer(&[(1, "a1"), (5, "a2")]);
        let second = buffer(&[(3, "b1"), (7, "b2")]);
        let sources = [
            Source {
                prefix: "a",
                color_index: 0,
                buffer: &first,
            },
            Source {
                prefix: "b",
                color_index: 1,
                buffer: &second,
            },
        ];
        let mut state = LogViewState::default();
        state.refresh("all", &sources);
        assert_eq!(state.order, vec![(0, 0), (1, 0), (0, 1), (1, 1)]);
        assert_eq!(selection(&state), None);
    }
}
