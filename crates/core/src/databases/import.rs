//! Reading a dump for Import (spec: "Import and restore", dialog 2.7).
//!
//! The source is a `.sql`, a `.sql.gz` (also PenDevo's own backups) or a `.zip` holding one
//! `.sql`. It is streamed line by line into the instance's `mysql` client and never loaded
//! whole. On the way:
//! - collations the server does not know (MariaDB's `utf8mb4_uca1400_ai_ci` on MySQL, say)
//!   are replaced with the server's nearest one, and each change is listed;
//! - `USE` and `CREATE DATABASE` lines are turned into comments, so everything goes into
//!   the database the user picked, and so are `SET @@GLOBAL.GTID_PURGED` and
//!   `SET @@SESSION.SQL_LOG_BIN` of dumps from GTID servers, which the import's user may not
//!   run;
//! - every `DEFINER=…` becomes `DEFINER=CURRENT_USER`, the user the import runs as (roadmap
//!   34.5), so views, triggers and routines import without rights to name another user.

use std::collections::{BTreeSet, HashSet};
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The kinds of file Import reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Sql,
    Gzip,
    Zip,
}

impl SourceKind {
    /// Returns the kind of a file from its name, or `None` for other files.
    ///
    /// * `path` - the file.
    pub fn of(path: &Path) -> Option<SourceKind> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        if name.ends_with(".sql") {
            Some(SourceKind::Sql)
        } else if name.ends_with(".sql.gz") || name.ends_with(".gz") {
            Some(SourceKind::Gzip)
        } else if name.ends_with(".zip") {
            Some(SourceKind::Zip)
        } else {
            None
        }
    }
}

/// A reader that counts the bytes read through it, for "MB read of total".
pub struct Counting<R> {
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R: Read> Counting<R> {
    /// Wraps a reader.
    ///
    /// * `inner` - the reader.
    /// * `count` - incremented by every byte read.
    pub fn new(inner: R, count: Arc<AtomicU64>) -> Counting<R> {
        Counting { inner, count }
    }
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.count.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

/// Returns the collation the server should use instead of one it does not know.
///
/// * `name` - the collation in the dump, such as `utf8mb4_uca1400_ai_ci`.
/// * `known` - every collation the server knows, in lower case.
///
/// Returns `None` when the server knows it, or has nothing of the same character set.
pub fn map_collation(name: &str, known: &HashSet<String>) -> Option<String> {
    let lower = name.to_lowercase();
    if known.contains(&lower) {
        return None;
    }
    let charset = lower.split('_').next()?;
    let endings: &[&str] = if lower.ends_with("_bin") {
        &["bin"]
    } else if lower.ends_with("_cs") {
        &["0900_as_cs", "bin"]
    } else {
        &["0900_ai_ci", "unicode_520_ci", "unicode_ci", "general_ci"]
    };
    for ending in endings {
        let candidate = format!("{charset}_{ending}");
        if known.contains(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Rewrites the lines of a dump on their way to the server.
#[derive(Debug)]
pub struct Rewriter {
    known: HashSet<String>,
    /// The changes made, as "from → to".
    changes: BTreeSet<String>,
    /// How many lines were turned into comments.
    skipped: u64,
    /// A skipped server setting goes on over the next line (a long `GTID_PURGED` list).
    in_setting: bool,
}

impl Rewriter {
    /// Creates a rewriter for a server.
    ///
    /// * `known` - every collation the server knows, in lower case.
    pub fn new(known: HashSet<String>) -> Rewriter {
        Rewriter {
            known,
            changes: BTreeSet::new(),
            skipped: 0,
            in_setting: false,
        }
    }

    /// Returns the collations changed so far, as "from → to".
    pub fn changes(&self) -> Vec<String> {
        self.changes.iter().cloned().collect()
    }

    /// Returns how many lines were turned into comments so far: database switches and the
    /// server settings of a dump from a GTID server.
    pub fn skipped(&self) -> u64 {
        self.skipped
    }

    /// Rewrites one line (with its line break, if any).
    ///
    /// * `line` - the line as read.
    ///
    /// Returns the line to send.
    pub fn rewrite(&mut self, line: &[u8]) -> Vec<u8> {
        let setting = self.in_setting || is_server_setting(line);
        if setting || is_database_switch(line) {
            if setting {
                // The statement ends on the line that ends with `;`.
                self.in_setting = !line.trim_ascii_end().ends_with(b";");
            }
            self.skipped += 1;
            let mut commented = b"-- Skipped by PenDevo: ".to_vec();
            commented.extend_from_slice(line);
            return commented;
        }
        let mut output = line.to_vec();
        for keyword in [&b"collate"[..], &b"collation_connection"[..]] {
            output = self.replace_after(&output, keyword);
        }
        if !is_data_line(&output) {
            output = rewrite_definers(&output);
        }
        output
    }

    /// Replaces unknown collation names that follow a keyword (`COLLATE x`, `COLLATE=x`,
    /// `collation_connection = x`).
    fn replace_after(&mut self, line: &[u8], keyword: &[u8]) -> Vec<u8> {
        let mut output = Vec::with_capacity(line.len());
        let mut position = 0;
        while let Some(found) = find_ignoring_case(&line[position..], keyword) {
            let keyword_end = position + found + keyword.len();
            // A longer word (`collated`, `collation_connection` for `collate`) is not a match.
            let next = line.get(keyword_end).copied().unwrap_or(b' ');
            if is_name_byte(next) {
                output.extend_from_slice(&line[position..keyword_end]);
                position = keyword_end;
                continue;
            }
            let mut start = keyword_end;
            while start < line.len() && matches!(line[start], b' ' | b'\t' | b'=' | b'\'' | b'"') {
                start += 1;
            }
            let mut end = start;
            while end < line.len() && is_name_byte(line[end]) {
                end += 1;
            }
            output.extend_from_slice(&line[position..start]);
            let name = String::from_utf8_lossy(&line[start..end]).into_owned();
            match self.replacement(&name) {
                Some(replacement) => output.extend_from_slice(replacement.as_bytes()),
                None => output.extend_from_slice(&line[start..end]),
            }
            position = end;
        }
        output.extend_from_slice(&line[position..]);
        output
    }

    /// Returns the collation the server knows in place of one it does not, and notes the
    /// change for the import's report.
    ///
    /// * `name` - the collation in the dump.
    ///
    /// Returns `None` when the name is kept as it is.
    fn replacement(&mut self, name: &str) -> Option<String> {
        if !name.contains('_') {
            return None;
        }
        let replacement = map_collation(name, &self.known)?;
        self.changes.insert(format!("{name} → {replacement}"));
        Some(replacement)
    }
}

/// Returns whether a line is a whole `USE …;` or `CREATE DATABASE …;` statement.
fn is_database_switch(line: &[u8]) -> bool {
    let text = String::from_utf8_lossy(line);
    let trimmed = text.trim();
    if !trimmed.ends_with(';') {
        return false;
    }
    let lower = trimmed.to_lowercase();
    lower.starts_with("use ") || lower.starts_with("use`") || lower.starts_with("create database")
}

/// Returns whether a line starts a server setting that mysqldump writes for a server with
/// GTIDs: `SET @@GLOBAL.GTID_PURGED=…` (also over several lines) and
/// `SET @@SESSION.SQL_LOG_BIN=…`. The user an import runs as may not change them, and they
/// do not matter here: PenDevo's servers keep no binary log.
///
/// * `line` - one line of the dump.
fn is_server_setting(line: &[u8]) -> bool {
    let text = String::from_utf8_lossy(line).to_lowercase();
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    ["set@@global.gtid_purged", "set@@session.sql_log_bin"]
        .iter()
        .any(|start| compact.starts_with(start))
}

/// Returns whether a line holds rows (`INSERT` or `REPLACE`): its text is data, where a
/// definer is never rewritten.
///
/// * `line` - one line of the dump.
fn is_data_line(line: &[u8]) -> bool {
    let start = line.trim_ascii_start();
    start.len() >= 7
        && (start[..7].eq_ignore_ascii_case(b"insert ")
            || start[..7].eq_ignore_ascii_case(b"replace"))
}

/// What a definer becomes: the user the import signs in as (roadmap 34.5).
const IMPORT_DEFINER: &[u8] = b"DEFINER=CURRENT_USER";

/// Rewrites every `DEFINER=<account>` of a line (in `CREATE VIEW`, `TRIGGER`, `PROCEDURE`,
/// `FUNCTION` and `EVENT`, also inside versioned comments such as `/*!50013 … */`) to
/// `DEFINER=CURRENT_USER`, so views, triggers and routines import as the user the import runs
/// as. An account the rewrite cannot read is left as it is: the server then refuses it,
/// because that user may not name another definer.
///
/// * `line` - one line of the dump.
///
/// Returns the line to send.
pub fn rewrite_definers(line: &[u8]) -> Vec<u8> {
    let keyword = b"definer";
    let mut output = Vec::with_capacity(line.len());
    let mut position = 0;
    while let Some(found) = find_ignoring_case(&line[position..], keyword) {
        let start = position + found;
        let after_keyword = start + keyword.len();
        let whole_word = (start == 0 || !is_name_byte(line[start - 1]))
            && !line.get(after_keyword).copied().is_some_and(is_name_byte);
        let mut cursor = after_keyword;
        while cursor < line.len() && matches!(line[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        let account_end = if whole_word && line.get(cursor) == Some(&b'=') {
            cursor += 1;
            while cursor < line.len() && matches!(line[cursor], b' ' | b'\t') {
                cursor += 1;
            }
            account_end(line, cursor)
        } else {
            None
        };
        match account_end {
            Some(end) => {
                output.extend_from_slice(&line[position..start]);
                output.extend_from_slice(IMPORT_DEFINER);
                position = end;
            }
            None => {
                output.extend_from_slice(&line[position..after_keyword]);
                position = after_keyword;
            }
        }
    }
    output.extend_from_slice(&line[position..]);
    output
}

/// Reads a MySQL account (`` `user`@`host` ``, `'user'@'host'`, `user@host`, `CURRENT_USER`
/// or `CURRENT_USER()`).
///
/// * `line` - the line.
/// * `start` - where the account starts.
///
/// Returns where it ends, or `None` when there is no account there.
fn account_end(line: &[u8], start: usize) -> Option<usize> {
    let user_end = account_part_end(line, start)?;
    let current_user = line[start..user_end].eq_ignore_ascii_case(b"current_user");
    if current_user {
        let rest = &line[user_end..];
        if rest.starts_with(b"()") {
            return Some(user_end + 2);
        }
        return Some(user_end);
    }
    if line.get(user_end) != Some(&b'@') {
        return Some(user_end);
    }
    account_part_end(line, user_end + 1)
}

/// Reads one part of an account: a name in backticks, single or double quotes, or a bare
/// name.
///
/// * `line` - the line.
/// * `start` - where the part starts.
///
/// Returns where it ends, or `None` when the part is empty or its quote is not closed.
fn account_part_end(line: &[u8], start: usize) -> Option<usize> {
    let first = *line.get(start)?;
    if matches!(first, b'`' | b'\'' | b'"') {
        let mut cursor = start + 1;
        while cursor < line.len() {
            let byte = line[cursor];
            if byte == b'\\' && first != b'`' {
                cursor += 2;
                continue;
            }
            if byte == first {
                // A doubled quote stands for the quote itself.
                if line.get(cursor + 1) == Some(&first) {
                    cursor += 2;
                    continue;
                }
                return Some(cursor + 1);
            }
            cursor += 1;
        }
        return None;
    }
    let mut cursor = start;
    while cursor < line.len()
        && (is_name_byte(line[cursor]) || matches!(line[cursor], b'$' | b'.' | b'%' | b'-'))
    {
        cursor += 1;
    }
    if cursor == start { None } else { Some(cursor) }
}

/// Returns whether a byte can be part of a collation or character set name.
///
/// * `byte` - the byte.
fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Finds text in a line, ignoring ASCII case.
///
/// * `haystack` - the line.
/// * `needle` - the text to find.
///
/// Returns where it starts, or `None`.
fn find_ignoring_case(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len())
        .find(|&start| haystack[start..start + needle.len()].eq_ignore_ascii_case(needle))
}

/// Copies a dump to the server's input line by line, rewriting each line.
///
/// * `reader` - the dump.
/// * `writer` - the client's input.
/// * `rewriter` - the rewriter.
/// * `cancel` - stops the copy when `true`.
/// * `changed` - called with the full list each time a new collation change appears.
/// * `after_line` - called after each line, for progress.
///
/// Returns an error when reading or writing failed (a write fails once the client exited).
pub fn copy_rewritten(
    reader: &mut dyn BufRead,
    writer: &mut dyn Write,
    rewriter: &mut Rewriter,
    cancel: &AtomicBool,
    changed: &mut dyn FnMut(Vec<String>),
    after_line: &mut dyn FnMut(),
) -> std::io::Result<()> {
    let mut line = Vec::new();
    let mut known_changes = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        line.clear();
        let count = reader.read_until(b'\n', &mut line)?;
        if count == 0 {
            break;
        }
        writer.write_all(&rewriter.rewrite(&line))?;
        if rewriter.changes.len() != known_changes {
            known_changes = rewriter.changes.len();
            changed(rewriter.changes());
        }
        after_line();
    }
    writer.flush()
}

/// Skips the lines of a PostgreSQL dump that would create, change or switch databases
/// (`CREATE DATABASE`, `ALTER DATABASE`, `\connect`), so a dump made with `pg_dump --create`
/// still goes into the database the user picked. Owner changes and grants are skipped too:
/// they name roles of the server the dump came from. The data of `COPY … FROM stdin` blocks
/// is passed on untouched.
#[derive(Debug, Default)]
pub struct PostgresFilter {
    in_copy_data: bool,
    skipped: u64,
}

impl PostgresFilter {
    /// Creates a filter at the start of a dump.
    pub fn new() -> PostgresFilter {
        PostgresFilter::default()
    }

    /// Returns how many lines were skipped so far.
    pub fn skipped(&self) -> u64 {
        self.skipped
    }

    /// Returns the line to send to `psql`: the line itself, or a comment in its place.
    ///
    /// * `line` - one line of the dump, with its line break.
    pub fn filter(&mut self, line: &[u8]) -> Vec<u8> {
        if self.in_copy_data {
            let trimmed = line.trim_ascii_end();
            if trimmed == b"\\." {
                self.in_copy_data = false;
            }
            return line.to_vec();
        }
        let text = String::from_utf8_lossy(line);
        let trimmed = text.trim();
        let lower = trimmed.to_lowercase();
        if lower.starts_with("copy ") && lower.ends_with("from stdin;") {
            self.in_copy_data = true;
            return line.to_vec();
        }
        // pg_dump 17.6, 14.19 and later lock psql with keys of their own; PenDevo locks it
        // with its own key before the dump starts, so these lines are left out (and not
        // counted: they change nothing in the database).
        if lower.starts_with("\\restrict") || lower.starts_with("\\unrestrict") {
            return format!("-- Skipped by PenDevo: {trimmed}\n").into_bytes();
        }
        let switches = lower.starts_with("\\connect")
            || lower == "\\c"
            || lower.starts_with("\\c ")
            || lower.starts_with("create database ")
            || lower.starts_with("alter database ");
        // Owners and grants name roles of the server the dump came from; the import runs as
        // the database's user, who then owns what it creates.
        let one_line_statement = lower.ends_with(';');
        let roles = one_line_statement
            && ((lower.starts_with("alter ") && lower.contains(" owner to "))
                || lower.starts_with("grant ")
                || lower.starts_with("revoke ")
                || lower.starts_with("alter default privileges ")
                || lower.starts_with("comment on extension "));
        if !switches && !roles {
            return line.to_vec();
        }
        self.skipped += 1;
        format!("-- Skipped by PenDevo: {trimmed}\n").into_bytes()
    }
}

/// Copies a PostgreSQL dump to `psql` line by line through the filter.
///
/// * `reader` - the dump.
/// * `writer` - the client's input.
/// * `filter` - the filter.
/// * `cancel` - stops the copy when `true`.
/// * `after_line` - called after each line, for progress.
///
/// Returns an error when reading or writing failed (a write fails once the client exited).
pub fn copy_postgres(
    reader: &mut dyn BufRead,
    writer: &mut dyn Write,
    filter: &mut PostgresFilter,
    cancel: &AtomicBool,
    after_line: &mut dyn FnMut(),
) -> std::io::Result<()> {
    let mut line = Vec::new();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        line.clear();
        let count = reader.read_until(b'\n', &mut line)?;
        if count == 0 {
            break;
        }
        writer.write_all(&filter.filter(&line))?;
        after_line();
    }
    writer.flush()
}

/// Unpacks the one `.sql` file of a `.zip`.
///
/// * `zip_path` - the archive.
/// * `target` - where the `.sql` goes.
/// * `cancel` - stops the copy when `true`.
/// * `progress` - called with the bytes written and the `.sql`'s size.
///
/// Returns why it could not, in words for the user.
pub fn unzip_single_sql(
    zip_path: &Path,
    target: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let file = std::fs::File::open(zip_path)
        .map_err(|error| format!("Cannot open {}: {error}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("{} is not a readable zip: {error}", zip_path.display()))?;
    let mut sql_files = Vec::new();
    for index in 0..archive.len() {
        if let Ok(entry) = archive.by_index(index)
            && entry.is_file()
            && let Ok(name) = entry.name()
            && name.to_lowercase().ends_with(".sql")
        {
            sql_files.push(index);
        }
    }
    if sql_files.len() != 1 {
        return Err(format!(
            "The zip holds {} .sql files; it must hold exactly one.",
            sql_files.len()
        ));
    }
    let mut entry = archive
        .by_index(sql_files[0])
        .map_err(|error| format!("Cannot read the zip: {error}"))?;
    let total = entry.size();
    let mut output = std::fs::File::create(target)
        .map_err(|error| format!("Cannot write {}: {error}", target.display()))?;
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut done = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("Cancelled.".to_owned());
        }
        let count = entry
            .read(&mut buffer)
            .map_err(|error| format!("Cannot read the zip: {error}"))?;
        if count == 0 {
            break;
        }
        output
            .write_all(&buffer[..count])
            .map_err(|error| format!("Cannot write {}: {error}", target.display()))?;
        done += count as u64;
        progress(done, total);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mysql_collations() -> HashSet<String> {
        [
            "utf8mb4_0900_ai_ci",
            "utf8mb4_0900_as_cs",
            "utf8mb4_unicode_ci",
            "utf8mb4_general_ci",
            "utf8mb4_bin",
            "latin1_swedish_ci",
        ]
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
    }

    fn rewrite(text: &str) -> (String, Vec<String>) {
        let mut rewriter = Rewriter::new(mysql_collations());
        let output = String::from_utf8(rewriter.rewrite(text.as_bytes())).unwrap();
        (output, rewriter.changes())
    }

    #[test]
    fn the_kind_of_source_comes_from_the_file_name() {
        assert_eq!(
            SourceKind::of(Path::new("C:\\a\\Shop.SQL")),
            Some(SourceKind::Sql)
        );
        assert_eq!(
            SourceKind::of(Path::new("shop-2026-12-01-0905.sql.gz")),
            Some(SourceKind::Gzip)
        );
        assert_eq!(SourceKind::of(Path::new("dump.zip")), Some(SourceKind::Zip));
        assert_eq!(SourceKind::of(Path::new("notes.txt")), None);
    }

    #[test]
    fn unknown_collations_map_to_the_nearest_known_one() {
        let known = mysql_collations();
        assert_eq!(map_collation("utf8mb4_0900_ai_ci", &known), None);
        assert_eq!(
            map_collation("utf8mb4_uca1400_ai_ci", &known).as_deref(),
            Some("utf8mb4_0900_ai_ci")
        );
        assert_eq!(
            map_collation("utf8mb4_uca1400_as_cs", &known).as_deref(),
            Some("utf8mb4_0900_as_cs")
        );
        assert_eq!(
            map_collation("utf8mb4_nopad_bin", &known).as_deref(),
            Some("utf8mb4_bin")
        );
        assert_eq!(map_collation("koi8r_general_ci", &known), None);
    }

    #[test]
    fn collations_after_collate_are_rewritten_and_listed() {
        let (line, changes) =
            rewrite(") ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_uca1400_ai_ci;\n");
        assert_eq!(
            line,
            ") ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;\n"
        );
        assert_eq!(changes, ["utf8mb4_uca1400_ai_ci → utf8mb4_0900_ai_ci"]);
        let (line, _) = rewrite("  `name` varchar(50) COLLATE utf8mb4_uca1400_ai_ci NOT NULL,\n");
        assert_eq!(
            line,
            "  `name` varchar(50) COLLATE utf8mb4_0900_ai_ci NOT NULL,\n"
        );
        let (line, _) =
            rewrite("/*!50003 SET collation_connection  = utf8mb4_uca1400_ai_ci */ ;\n");
        assert_eq!(
            line,
            "/*!50003 SET collation_connection  = utf8mb4_0900_ai_ci */ ;\n"
        );
    }

    #[test]
    fn known_collations_and_other_words_are_left_alone() {
        let text = "INSERT INTO t VALUES ('collated utf8mb4_uca1400_ai_ci'),('COLLATE x');\n";
        let (line, changes) = rewrite(text);
        assert_eq!(line, text);
        assert!(changes.is_empty());
        let text = "CREATE TABLE t (a TEXT COLLATE utf8mb4_unicode_ci);\n";
        assert_eq!(rewrite(text).0, text);
    }

    #[test]
    fn database_switches_become_comments() {
        let (line, _) = rewrite("USE `shop`;\n");
        assert_eq!(line, "-- Skipped by PenDevo: USE `shop`;\n");
        let (line, _) = rewrite(
            "CREATE DATABASE /*!32312 IF NOT EXISTS*/ `shop` /*!40100 DEFAULT CHARACTER SET utf8mb4 */;\n",
        );
        assert!(line.starts_with("-- Skipped by PenDevo: CREATE DATABASE"));
        let text = "CREATE TABLE users (id INT);\n";
        assert_eq!(rewrite(text).0, text);
    }

    #[test]
    fn gtid_settings_become_comments() {
        let dump = [
            "SET @MYSQLDUMP_TEMP_LOG_BIN = @@SESSION.SQL_LOG_BIN;\n",
            "SET @@SESSION.SQL_LOG_BIN= 0;\n",
            "SET @@GLOBAL.GTID_PURGED=/*!80000 '+'*/ '3e11fa47-71ca-11e1-9e33-c80aa9429562:1-5,\n",
            "4f22ab58-71ca-11e1-9e33-c80aa9429562:1-9';\n",
            "CREATE TABLE a (b INT);\n",
            "SET @@SESSION.SQL_LOG_BIN = @MYSQLDUMP_TEMP_LOG_BIN;\n",
        ];
        let mut rewriter = Rewriter::new(mysql_collations());
        let output: Vec<String> = dump
            .iter()
            .map(|line| String::from_utf8(rewriter.rewrite(line.as_bytes())).unwrap())
            .collect();
        assert_eq!(output[0], dump[0], "reading the setting is allowed");
        for index in [1, 2, 3, 5] {
            assert!(
                output[index].starts_with("-- Skipped by PenDevo: "),
                "{}",
                output[index]
            );
        }
        assert_eq!(output[4], dump[4]);
        assert_eq!(rewriter.skipped(), 4);
    }

    #[test]
    fn a_dump_is_copied_line_by_line() {
        let dump = "SET NAMES utf8mb4;\nUSE shop;\nCREATE TABLE a (b TEXT) COLLATE utf8mb4_uca1400_ai_ci;\nINSERT INTO a VALUES ('x');";
        let mut reader =
            std::io::BufReader::new(Counting::new(dump.as_bytes(), Arc::new(AtomicU64::new(0))));
        let mut output = Vec::new();
        let mut rewriter = Rewriter::new(mysql_collations());
        let mut reported = Vec::new();
        copy_rewritten(
            &mut reader,
            &mut output,
            &mut rewriter,
            &AtomicBool::new(false),
            &mut |list| reported = list,
            &mut || {},
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        assert_eq!(
            output,
            "SET NAMES utf8mb4;\n-- Skipped by PenDevo: USE shop;\nCREATE TABLE a (b TEXT) COLLATE utf8mb4_0900_ai_ci;\nINSERT INTO a VALUES ('x');"
        );
        assert_eq!(reported, ["utf8mb4_uca1400_ai_ci → utf8mb4_0900_ai_ci"]);
    }

    #[test]
    fn postgres_dumps_keep_their_data_and_lose_database_switches() {
        let dump = "\\restrict AbC123\n\
                    CREATE DATABASE shop WITH TEMPLATE = template0 ENCODING = 'UTF8';\n\
                    ALTER DATABASE shop OWNER TO dev;\n\
                    \\connect shop\n\
                    CREATE TABLE a (b text);\n\
                    ALTER TABLE public.a OWNER TO prod_owner;\n\
                    GRANT SELECT ON TABLE public.a TO reader;\n\
                    COPY public.a (b) FROM stdin;\n\
                    \\connect inside data\n\
                    \\.\n\
                    SELECT 1;\n\
                    \\unrestrict AbC123\n";
        let mut reader = std::io::BufReader::new(dump.as_bytes());
        let mut output = Vec::new();
        let mut filter = PostgresFilter::new();
        copy_postgres(
            &mut reader,
            &mut output,
            &mut filter,
            &AtomicBool::new(false),
            &mut || {},
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        assert_eq!(
            output,
            "-- Skipped by PenDevo: \\restrict AbC123\n\
             -- Skipped by PenDevo: CREATE DATABASE shop WITH TEMPLATE = template0 ENCODING = 'UTF8';\n\
             -- Skipped by PenDevo: ALTER DATABASE shop OWNER TO dev;\n\
             -- Skipped by PenDevo: \\connect shop\n\
             CREATE TABLE a (b text);\n\
             -- Skipped by PenDevo: ALTER TABLE public.a OWNER TO prod_owner;\n\
             -- Skipped by PenDevo: GRANT SELECT ON TABLE public.a TO reader;\n\
             COPY public.a (b) FROM stdin;\n\
             \\connect inside data\n\
             \\.\n\
             SELECT 1;\n\
             -- Skipped by PenDevo: \\unrestrict AbC123\n"
        );
        assert_eq!(filter.skipped(), 5);
    }

    #[test]
    fn the_one_sql_file_of_a_zip_is_unpacked() {
        let folder =
            std::env::temp_dir().join(format!("pendevo-import-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let zip_path = folder.join("dump.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        writer
            .start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"hello").unwrap();
        writer
            .start_file("db/shop.sql", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"SELECT 1;\n").unwrap();
        writer.finish().unwrap();
        let target = folder.join("shop.sql");
        let mut last = (0, 0);
        unzip_single_sql(
            &zip_path,
            &target,
            &AtomicBool::new(false),
            &mut |done, total| last = (done, total),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "SELECT 1;\n");
        assert_eq!(last, (10, 10));
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn definers(line: &str) -> String {
        String::from_utf8(rewrite_definers(line.as_bytes())).unwrap()
    }

    /// Every definer of mysqldump, MariaDB, phpMyAdmin and Adminer dumps becomes the user
    /// the import runs as; `SQL SECURITY DEFINER` and rows are left alone.
    #[test]
    fn definers_become_the_import_user() {
        assert_eq!(
            definers("/*!50013 DEFINER=`root`@`localhost` SQL SECURITY DEFINER */\n"),
            "/*!50013 DEFINER=CURRENT_USER SQL SECURITY DEFINER */\n"
        );
        assert_eq!(
            definers(
                "/*!50003 CREATE*/ /*!50017 DEFINER=`root`@`%`*/ /*!50003 TRIGGER t BEFORE INSERT ON a FOR EACH ROW SET NEW.b = 1 */;;\n"
            ),
            "/*!50003 CREATE*/ /*!50017 DEFINER=CURRENT_USER*/ /*!50003 TRIGGER t BEFORE INSERT ON a FOR EACH ROW SET NEW.b = 1 */;;\n"
        );
        assert_eq!(
            definers("CREATE DEFINER=`root`@`localhost` PROCEDURE `p`()\n"),
            "CREATE DEFINER=CURRENT_USER PROCEDURE `p`()\n"
        );
        assert_eq!(
            definers(
                "CREATE ALGORITHM=UNDEFINED DEFINER = 'ad''min'@'127.0.0.1' SQL SECURITY DEFINER VIEW v AS SELECT 1;\n"
            ),
            "CREATE ALGORITHM=UNDEFINED DEFINER=CURRENT_USER SQL SECURITY DEFINER VIEW v AS SELECT 1;\n"
        );
        assert_eq!(
            definers("/*!50106 CREATE*/ /*!50117 DEFINER=root@localhost*/ /*!50106 EVENT e */\n"),
            "/*!50106 CREATE*/ /*!50117 DEFINER=CURRENT_USER*/ /*!50106 EVENT e */\n"
        );
        assert_eq!(
            definers("CREATE DEFINER=CURRENT_USER() FUNCTION f() RETURNS INT RETURN 1;\n"),
            "CREATE DEFINER=CURRENT_USER FUNCTION f() RETURNS INT RETURN 1;\n"
        );
        assert_eq!(
            definers(
                "CREATE DEFINER=\"x\"@\"y\" VIEW v AS SELECT 1; CREATE DEFINER=`a`@`b` VIEW w AS SELECT 1;\n"
            ),
            "CREATE DEFINER=CURRENT_USER VIEW v AS SELECT 1; CREATE DEFINER=CURRENT_USER VIEW w AS SELECT 1;\n"
        );
        // Not a definer clause, or one that cannot be read: left as it is, so the server
        // refuses it.
        for kept in [
            "SQL SECURITY DEFINER VIEW v\n",
            "SELECT definers FROM t;\n",
            "CREATE DEFINER=`root VIEW v\n",
        ] {
            assert_eq!(definers(kept), kept);
        }
        let mut rewriter = Rewriter::new(HashSet::new());
        let row = b"INSERT INTO notes VALUES ('DEFINER=`root`@`localhost`');\n";
        assert_eq!(rewriter.rewrite(row), row.to_vec());
        assert_eq!(
            rewriter.rewrite(b"/*!50013 DEFINER=`root`@`localhost` SQL SECURITY DEFINER */\n"),
            b"/*!50013 DEFINER=CURRENT_USER SQL SECURITY DEFINER */\n".to_vec()
        );
    }
}
