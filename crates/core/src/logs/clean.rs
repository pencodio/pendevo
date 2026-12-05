//! Turns raw process output into lines for the log view (spec: "Clean up for display only").
//!
//! The file on disk stays raw. For display:
//! - lines are split on `\n`; a `\r` without `\n` makes the next text overwrite the line
//!   (progress bars, spinners);
//! - ANSI colours (SGR) are kept as styled spans; every other escape sequence is dropped;
//! - an erase-screen sequence adds a dim "── screen cleared ──" line instead of clearing;
//! - a line longer than [`MAX_LINE_CHARS`] keeps its start and ends with "… (+N chars)".

/// Lines longer than this are cut for display.
pub const MAX_LINE_CHARS: usize = 4000;

/// The line shown where a program cleared its screen.
pub const SCREEN_CLEARED: &str = "── screen cleared ──";

/// A terminal colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    /// One of the 256 palette colours (0-7 normal, 8-15 bright).
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// How a piece of text is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    /// Foreground and background swapped.
    pub inverse: bool,
}

/// A piece of a line with one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

/// One cleaned line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StyledLine {
    pub spans: Vec<Span>,
}

impl StyledLine {
    /// Returns the text without styles, for search and hints.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for span in &self.spans {
            text.push_str(&span.text);
        }
        text
    }

    /// Creates a line of plain text in one style.
    ///
    /// * `text` - the text.
    /// * `style` - its style.
    pub fn plain(text: &str, style: Style) -> StyledLine {
        StyledLine {
            spans: vec![Span {
                text: text.to_owned(),
                style,
            }],
        }
    }
}

/// The line being built and the finished lines, filled by the escape sequence parser.
#[derive(Debug, Default)]
struct Builder {
    style: Style,
    current: Vec<Span>,
    /// Characters in `current`.
    length: usize,
    /// Characters dropped from `current` because the line was too long.
    overflow: usize,
    /// A `\r` arrived: the next printed character starts the line again.
    overwrite_pending: bool,
    finished: Vec<StyledLine>,
}

impl Builder {
    /// Adds a printed character to the current line in the current style; past the longest
    /// line kept, it only counts it.
    ///
    /// * `character` - the character.
    fn push_char(&mut self, character: char) {
        if self.overwrite_pending {
            self.current.clear();
            self.length = 0;
            self.overflow = 0;
            self.overwrite_pending = false;
        }
        if self.length >= MAX_LINE_CHARS {
            self.overflow += 1;
            return;
        }
        self.length += 1;
        if let Some(last) = self.current.last_mut()
            && last.style == self.style
        {
            last.text.push(character);
            return;
        }
        self.current.push(Span {
            text: character.to_string(),
            style: self.style,
        });
    }

    /// Ends the current line, with a note of the characters cut off, and starts a new one.
    fn finish_line(&mut self) {
        let mut spans = std::mem::take(&mut self.current);
        if self.overflow > 0 {
            let note_style = Style {
                dim: true,
                ..Style::default()
            };
            spans.push(Span {
                text: format!("… (+{} chars)", self.overflow),
                style: note_style,
            });
        }
        self.finished.push(StyledLine { spans });
        self.length = 0;
        self.overflow = 0;
        self.overwrite_pending = false;
    }

    /// Marks a cleared screen with a dim line, after ending the current line.
    fn screen_cleared(&mut self) {
        if !self.current.is_empty() {
            self.finish_line();
        }
        let dim = Style {
            dim: true,
            ..Style::default()
        };
        self.finished.push(StyledLine::plain(SCREEN_CLEARED, dim));
    }

    /// Applies an SGR sequence (`ESC [ ... m`) to the current style.
    fn select_graphic_rendition(&mut self, params: &vte::Params) {
        let mut values: Vec<u16> = Vec::new();
        let mut groups: Vec<Vec<u16>> = Vec::new();
        for group in params.iter() {
            groups.push(group.to_vec());
            values.push(group.first().copied().unwrap_or(0));
        }
        if values.is_empty() {
            self.style = Style::default();
            return;
        }
        let mut index = 0;
        while index < values.len() {
            let value = values[index];
            match value {
                0 => self.style = Style::default(),
                1 => self.style.bold = true,
                2 => self.style.dim = true,
                3 => self.style.italic = true,
                4 => self.style.underline = true,
                7 => self.style.inverse = true,
                22 => {
                    self.style.bold = false;
                    self.style.dim = false;
                }
                23 => self.style.italic = false,
                24 => self.style.underline = false,
                27 => self.style.inverse = false,
                30..=37 => self.style.foreground = indexed(value - 30),
                39 => self.style.foreground = None,
                40..=47 => self.style.background = indexed(value - 40),
                49 => self.style.background = None,
                90..=97 => self.style.foreground = indexed(value - 90 + 8),
                100..=107 => {
                    self.style.background = indexed(value - 100 + 8);
                }
                38 | 48 => {
                    // Either "38;5;n" / "38;2;r;g;b" or the colon form "38:5:n" in one group.
                    let (color, used) = if groups[index].len() > 1 {
                        (extended_color(&groups[index][1..]), 0)
                    } else {
                        let rest: Vec<u16> = values[index + 1..].to_vec();
                        let color = extended_color(&rest);
                        let used = match rest.first() {
                            Some(5) => 2,
                            Some(2) => 4,
                            _ => 0,
                        };
                        (color, used)
                    };
                    if value == 38 {
                        self.style.foreground = color;
                    } else {
                        self.style.background = color;
                    }
                    index += used;
                }
                _ => {}
            }
            index += 1;
        }
    }
}

/// Reads `5;n` or `2;r;g;b` after 38 or 48.
fn extended_color(values: &[u16]) -> Option<Color> {
    match values {
        [5, index, ..] => Some(Color::Indexed(u8::try_from(*index).unwrap_or(u8::MAX))),
        [2, red, green, blue, ..] => Some(Color::Rgb(
            u8::try_from(*red).unwrap_or(u8::MAX),
            u8::try_from(*green).unwrap_or(u8::MAX),
            u8::try_from(*blue).unwrap_or(u8::MAX),
        )),
        _ => None,
    }
}

impl vte::Perform for Builder {
    fn print(&mut self, character: char) {
        self.push_char(character);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' => self.finish_line(),
            b'\r' => self.overwrite_pending = true,
            b'\t' => self.push_char('\t'),
            // Backspace removes the last character, as a terminal would show it.
            0x08 => {
                if let Some(last) = self.current.last_mut() {
                    last.text.pop();
                    self.length = self.length.saturating_sub(1);
                    if last.text.is_empty() {
                        self.current.pop();
                    }
                }
            }
            _ => {}
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        ignore: bool,
        action: char,
    ) {
        if ignore || !intermediates.is_empty() {
            return;
        }
        match action {
            'm' => self.select_graphic_rendition(params),
            'J' => {
                let mut mode = 0;
                if let Some(group) = params.iter().next() {
                    mode = group.first().copied().unwrap_or(0);
                }
                if mode == 2 || mode == 3 {
                    self.screen_cleared();
                }
            }
            // Cursor moves, erase line and the rest only make sense on a real screen.
            _ => {}
        }
    }
}

/// Cleans up a stream of output, one chunk at a time. Escape sequences and UTF-8
/// characters split across two chunks are handled.
#[derive(Default)]
pub struct LineCleaner {
    parser: vte::Parser,
    builder: Builder,
}

impl std::fmt::Debug for LineCleaner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LineCleaner")
            .field("builder", &self.builder)
            .finish()
    }
}

impl LineCleaner {
    /// Creates a cleaner for a new stream.
    pub fn new() -> LineCleaner {
        LineCleaner::default()
    }

    /// Feeds raw bytes and returns the lines they finished.
    ///
    /// * `bytes` - the next chunk of output.
    ///
    /// Returns the finished lines, oldest first.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<StyledLine> {
        self.parser.advance(&mut self.builder, bytes);
        std::mem::take(&mut self.builder.finished)
    }

    /// Returns the line that has no `\n` yet (a progress bar being redrawn), if any.
    pub fn partial(&self) -> Option<StyledLine> {
        if self.builder.current.is_empty() || self.builder.overwrite_pending {
            return None;
        }
        Some(StyledLine {
            spans: self.builder.current.clone(),
        })
    }
}

/// Finds the URL a dev server prints when it is ready, such as "Local: http://localhost:3000"
/// (spec: "The URL printed by the dev server is detected from the log").
///
/// * `line` - one line of text without styles.
///
/// Returns the URL, or `None` when the line has none.
pub fn local_url(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let label = lower.find("local:")?;
    let rest = &line[label + "local:".len()..];
    let start = rest.find("http://").or_else(|| rest.find("https://"))?;
    let url: String = rest[start..]
        .chars()
        .take_while(|character| !character.is_whitespace())
        .collect();
    let trimmed = url.trim_end_matches(['/', ',', '.']);
    if trimmed.len() <= "http://".len() {
        return None;
    }
    Some(format!("{trimmed}/"))
}

/// Turns a palette number into an indexed colour.
///
/// * `number` - the palette entry, 0 to 255.
///
/// Returns the colour, or `None` when the number is outside the palette.
fn indexed(number: u16) -> Option<Color> {
    u8::try_from(number).ok().map(Color::Indexed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(lines: &[StyledLine]) -> Vec<String> {
        lines.iter().map(StyledLine::text).collect()
    }

    #[test]
    fn lines_are_split_and_crlf_is_one_break() {
        let mut cleaner = LineCleaner::new();
        let lines = cleaner.feed(b"first\r\nsecond\nthi");
        assert_eq!(texts(&lines), vec!["first", "second"]);
        assert_eq!(cleaner.partial().unwrap().text(), "thi");
        let lines = cleaner.feed(b"rd\n");
        assert_eq!(texts(&lines), vec!["third"]);
        assert!(cleaner.partial().is_none());
    }

    #[test]
    fn a_carriage_return_overwrites_the_line() {
        let mut cleaner = LineCleaner::new();
        let lines = cleaner.feed(b"progress 10%\rprogress 50%\rprogress 100%\ndone\n");
        assert_eq!(texts(&lines), vec!["progress 100%", "done"]);
    }

    #[test]
    fn colours_are_kept_and_other_sequences_dropped() {
        let mut cleaner = LineCleaner::new();
        let lines =
            cleaner.feed(b"\x1b[2K\x1b[1G\x1b[32mready\x1b[0m in \x1b[1;38;5;208m120 ms\x1b[0m\n");
        assert_eq!(lines.len(), 1);
        let spans = &lines[0].spans;
        assert_eq!(lines[0].text(), "ready in 120 ms");
        assert_eq!(spans[0].text, "ready");
        assert_eq!(spans[0].style.foreground, Some(Color::Indexed(2)));
        assert_eq!(spans[1].text, " in ");
        assert_eq!(spans[1].style, Style::default());
        assert_eq!(spans[2].style.foreground, Some(Color::Indexed(208)));
        assert!(spans[2].style.bold);
    }

    #[test]
    fn true_colour_and_bright_colours() {
        let mut cleaner = LineCleaner::new();
        let lines = cleaner.feed(b"\x1b[38;2;10;20;30mrgb\x1b[39;91m bright\x1b[0m\n");
        assert_eq!(
            lines[0].spans[0].style.foreground,
            Some(Color::Rgb(10, 20, 30))
        );
        assert_eq!(lines[0].spans[1].style.foreground, Some(Color::Indexed(9)));
    }

    #[test]
    fn a_cleared_screen_becomes_a_marker_line() {
        let mut cleaner = LineCleaner::new();
        let lines = cleaner.feed(b"old\n\x1b[2J\x1b[Hnew\n");
        assert_eq!(texts(&lines), vec!["old", SCREEN_CLEARED, "new"]);
        assert!(lines[1].spans[0].style.dim);
    }

    #[test]
    fn utf8_and_escapes_split_across_chunks() {
        let mut cleaner = LineCleaner::new();
        let text = "Xin chào \x1b[31mđỏ\x1b[0m\n".as_bytes();
        let mut lines = Vec::new();
        for byte in text {
            lines.extend(cleaner.feed(&[*byte]));
        }
        assert_eq!(texts(&lines), vec!["Xin chào đỏ"]);
        assert_eq!(lines[0].spans[1].style.foreground, Some(Color::Indexed(1)));
    }

    #[test]
    fn a_very_long_line_is_cut() {
        let mut cleaner = LineCleaner::new();
        let mut bytes = vec![b'a'; MAX_LINE_CHARS + 25];
        bytes.push(b'\n');
        let lines = cleaner.feed(&bytes);
        let text = lines[0].text();
        assert!(text.starts_with("aaaa"));
        assert!(
            text.ends_with("… (+25 chars)"),
            "{}",
            &text[text.len() - 30..]
        );
    }

    #[test]
    fn the_local_url_is_found() {
        assert_eq!(
            local_url("  ➜  Local:   http://127.0.0.1:3005/").as_deref(),
            Some("http://127.0.0.1:3005/")
        );
        assert_eq!(
            local_url("   - Local:        http://127.0.0.1:3000").as_deref(),
            Some("http://127.0.0.1:3000/")
        );
        assert_eq!(local_url("Network: http://192.168.1.2:3000"), None);
        assert_eq!(local_url("compiled successfully"), None);
    }
}
