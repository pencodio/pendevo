//! What a run changed and what went wrong, printed as Markdown for the pull request body.

/// What happened to one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

/// One entry of a data file that was added, removed or changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The data file, such as "assets/catalog.json".
    pub file: &'static str,
    pub kind: ChangeKind,
    /// What it is, such as "PHP 5.6.40 (NTS x64 VC11)".
    pub text: String,
}

/// Everything a run found.
#[derive(Debug, Default)]
pub struct Report {
    pub changes: Vec<Change>,
    /// Links that answered 404 or 410.
    pub dead_links: Vec<String>,
    /// Links that could not be checked (another error, no answer).
    pub unchecked_links: Vec<String>,
    /// Lines a download page offers that PenDevo does not (a new PostgreSQL major).
    pub new_lines: Vec<String>,
    /// Lines PenDevo offers that a download page no longer lists (kept as they are).
    pub gone_lines: Vec<String>,
    /// Pages or sources that could not be read. Any error makes the run fail.
    pub errors: Vec<String>,
}

impl Report {
    /// Notes an added entry.
    ///
    /// * `file` - the data file.
    /// * `text` - what was added.
    pub fn added(&mut self, file: &'static str, text: String) {
        self.push(file, ChangeKind::Added, text);
    }

    /// Notes a removed entry.
    ///
    /// * `file` - the data file.
    /// * `text` - what was removed.
    pub fn removed(&mut self, file: &'static str, text: String) {
        self.push(file, ChangeKind::Removed, text);
    }

    /// Notes a changed entry.
    ///
    /// * `file` - the data file.
    /// * `text` - what changed.
    pub fn changed(&mut self, file: &'static str, text: String) {
        self.push(file, ChangeKind::Changed, text);
    }

    /// Notes a page or source that could not be read.
    ///
    /// * `message` - what failed and where.
    pub fn error(&mut self, message: String) {
        eprintln!("error: {message}");
        self.errors.push(message);
    }

    fn push(&mut self, file: &'static str, kind: ChangeKind, text: String) {
        self.changes.push(Change { file, kind, text });
    }

    /// Returns the report as Markdown: the changes by file, then the links, the new lines and
    /// the errors.
    pub fn markdown(&self) -> String {
        let mut text = String::from("## Catalog update\n\n");
        if self.changes.is_empty() {
            text.push_str("No data file changed.\n\n");
        }
        let mut files: Vec<&'static str> = Vec::new();
        for change in &self.changes {
            if !files.contains(&change.file) {
                files.push(change.file);
            }
        }
        for file in files {
            text.push_str(&format!("### `{file}`\n\n"));
            for (kind, title) in [
                (ChangeKind::Added, "Added"),
                (ChangeKind::Removed, "Removed"),
                (ChangeKind::Changed, "Changed"),
            ] {
                let lines: Vec<&Change> = self
                    .changes
                    .iter()
                    .filter(|change| change.file == file && change.kind == kind)
                    .collect();
                if lines.is_empty() {
                    continue;
                }
                text.push_str(&format!("**{title}**\n\n"));
                for change in lines {
                    text.push_str(&format!("- {}\n", change.text));
                }
                text.push('\n');
            }
        }
        section(&mut text, "Dead links (404 or 410)", &self.dead_links);
        section(
            &mut text,
            "Links that could not be checked",
            &self.unchecked_links,
        );
        section(
            &mut text,
            "New lines on the download pages (not added; PenDevo offers them only after a decision)",
            &self.new_lines,
        );
        section(
            &mut text,
            "Lines a download page no longer lists (kept as they are)",
            &self.gone_lines,
        );
        section(
            &mut text,
            "Errors (pages or sources that could not be read)",
            &self.errors,
        );
        text
    }
}

/// Adds a titled list when it has lines.
///
/// * `text` - the Markdown so far.
/// * `title` - the heading.
/// * `lines` - the items.
fn section(text: &mut String, title: &str, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    text.push_str(&format!("### {title}\n\n"));
    for line in lines {
        text.push_str(&format!("- {line}\n"));
    }
    text.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_lists_changes_by_file_and_the_errors() {
        let mut report = Report::default();
        report.added(
            "assets/catalog.json",
            "PHP 5.6.40 (NTS x64 VC11)".to_owned(),
        );
        report.removed("assets/catalog.json", "Nginx 1.28.3 (legacy)".to_owned());
        report.changed(
            "assets/lifecycle.json",
            "PHP 8.6: 2030-12-31 -> 2031-12-31".to_owned(),
        );
        report
            .errors
            .push("Nginx: the download page has no Stable version".to_owned());
        let text = report.markdown();
        assert!(
            text.contains(
                "### `assets/catalog.json`\n\n**Added**\n\n- PHP 5.6.40 (NTS x64 VC11)\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("**Removed**\n\n- Nginx 1.28.3 (legacy)"),
            "{text}"
        );
        assert!(text.contains("### `assets/lifecycle.json`"), "{text}");
        assert!(text.contains("### Errors"), "{text}");
        assert!(
            Report::default()
                .markdown()
                .contains("No data file changed.")
        );
    }
}
