// 4.1f: the release notes of a newer PenDevo in Settings › General › Updates.

//! Release notes as GitHub keeps them (Markdown), drawn as plain lines: headings in bold, list
//! items with a bullet, links and emphasis marks left out.

use eframe::egui::{self, Margin, ScrollArea, Ui, Vec2};

use crate::ui::pen;
use crate::ui::theme::theme;

/// How one line of the notes is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteLine {
    /// A heading (`#`, `##`, `###`), in bold.
    Heading(String),
    /// A list item (`-`, `*`, `+`), after a bullet.
    Item(String),
    /// A plain line.
    Text(String),
    /// An empty line between paragraphs.
    Gap,
}

/// Removes the Markdown marks that would show as noise: `**`, `__`, backticks, and links
/// written `[text](address)`, which keep their text.
///
/// * `text` - one line.
///
/// Returns the line as it is read.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let Some(close) = after.find("](") else {
            break;
        };
        let Some(end) = after[close + 2..].find(')') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&after[..close]);
        rest = &after[close + 2 + end + 1..];
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

/// Splits release notes into the lines to draw. Several empty lines count as one gap.
///
/// * `notes` - the release notes.
///
/// Returns the lines, without a gap at the start or the end.
pub fn note_lines(notes: &str) -> Vec<NoteLine> {
    let mut lines = Vec::new();
    for raw in notes.lines() {
        let line = raw.trim();
        if line.is_empty() {
            if !matches!(lines.last(), None | Some(NoteLine::Gap)) {
                lines.push(NoteLine::Gap);
            }
            continue;
        }
        let heading = line.trim_start_matches('#');
        if heading.len() < line.len() && heading.starts_with(' ') {
            lines.push(NoteLine::Heading(plain(heading.trim())));
            continue;
        }
        let item = ["- ", "* ", "+ "]
            .iter()
            .find_map(|mark| line.strip_prefix(mark));
        match item {
            Some(item) => lines.push(NoteLine::Item(plain(item.trim()))),
            None => lines.push(NoteLine::Text(plain(line))),
        }
    }
    if lines.last() == Some(&NoteLine::Gap) {
        lines.pop();
    }
    lines
}

/// Draws release notes in a white inset box that scrolls past `max_height`.
///
/// * `ui` - where to draw.
/// * `notes` - the release notes.
/// * `max_height` - the tallest the box's content gets before it scrolls.
pub fn show(ui: &mut Ui, notes: &str, max_height: f32) {
    let theme = theme();
    let lines = note_lines(notes);
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(theme.line_stroke())
        .corner_radius(6)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical()
                .id_salt("release-notes")
                .max_height(max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 3.0);
                    if lines.is_empty() {
                        pen::text(ui, "No release notes.", theme.body(12.0), theme.muted);
                    }
                    for line in &lines {
                        match line {
                            NoteLine::Heading(text) => {
                                pen::wrapped(ui, text.as_str(), theme.bold(13.0), theme.ink);
                            }
                            NoteLine::Item(text) => {
                                pen::wrapped(
                                    ui,
                                    format!("•  {text}"),
                                    theme.body(12.0),
                                    theme.ink2,
                                );
                            }
                            NoteLine::Text(text) => {
                                pen::wrapped(ui, text.as_str(), theme.body(12.0), theme.ink2);
                            }
                            NoteLine::Gap => ui.add_space(4.0),
                        }
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_turns_into_plain_lines() {
        let notes = "## New\n\n- **Faster** start from an HDD\n* See [the docs](https://x.y/z) now\n\n\nPlain `code`\n\n";
        assert_eq!(
            note_lines(notes),
            vec![
                NoteLine::Heading("New".to_owned()),
                NoteLine::Gap,
                NoteLine::Item("Faster start from an HDD".to_owned()),
                NoteLine::Item("See the docs now".to_owned()),
                NoteLine::Gap,
                NoteLine::Text("Plain code".to_owned()),
            ]
        );
        assert!(note_lines("").is_empty());
        assert_eq!(
            note_lines("#hashtag"),
            vec![NoteLine::Text("#hashtag".to_owned())]
        );
    }
}
