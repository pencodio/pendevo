//! Follows a log file for the log view (spec: "Tail", "Buffer", "Rate hint").
//!
//! One background thread per open source reads new bytes every 100 ms, cleans them up and
//! keeps the last [`MAX_LINES`] lines in a ring buffer. The UI copies what it draws from the
//! buffer; it never waits on the file.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::clock::now_ms;
use crate::logs::clean::{LineCleaner, Style, StyledLine};
use crate::sync::lock;

/// Lines kept per source.
pub const MAX_LINES: usize = 5000;

/// How often the file is checked for new bytes.
pub const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Lines per second above which the source shows "high log rate".
pub const HIGH_RATE: u32 = 2000;

/// How much of an existing file is shown when a source is opened.
const INITIAL_BYTES: u64 = 256 * 1024;

/// How much is read in one round; a source that writes faster jumps to its newest lines.
const MAX_READ: u64 = 4 * 1024 * 1024;

/// One line in the buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    /// Milliseconds since 1970, when PenDevo read the line; used to merge sources in All.
    pub time_ms: u64,
    /// The source name ("php-cgi", "app", "apache-error.log").
    pub source: Arc<str>,
    pub line: StyledLine,
}

/// The lines of one source.
#[derive(Debug, Clone, Default)]
pub struct LogBuffer {
    lines: VecDeque<LogLine>,
    /// How many lines were ever added; lets the UI see that something changed.
    added: u64,
    /// The line still being written (a progress bar).
    partial: Option<StyledLine>,
    high_rate: bool,
    /// Lines counted in the current second, for the rate hint.
    rate_count: u32,
    rate_started: Option<Instant>,
}

impl LogBuffer {
    /// Returns the kept lines, oldest first.
    pub fn lines(&self) -> &VecDeque<LogLine> {
        &self.lines
    }

    /// Returns how many lines were ever added.
    pub fn added(&self) -> u64 {
        self.added
    }

    /// Returns the line without a line break yet, if any.
    pub fn partial(&self) -> Option<&StyledLine> {
        self.partial.as_ref()
    }

    /// Returns whether the source writes more than [`HIGH_RATE`] lines a second.
    pub fn high_rate(&self) -> bool {
        self.high_rate
    }

    /// Empties the view (Clear view). The file is not touched.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.partial = None;
    }

    /// Adds one line, dropping the oldest when the buffer is full. The tail thread calls it;
    /// so do the design fixtures.
    ///
    /// * `line` - the line.
    pub fn push(&mut self, line: LogLine) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        self.added += 1;
    }

    /// Sets the "high log rate" mark by hand; the design fixtures use it.
    ///
    /// * `high` - whether the source writes too fast to follow.
    pub fn set_high_rate(&mut self, high: bool) {
        self.high_rate = high;
    }

    /// Counts the lines of the last second, to tell a log that writes too fast to follow.
    /// A round with no new lines counts too, so the mark goes once the source is quiet.
    ///
    /// * `new_lines` - the lines just read.
    fn count_rate(&mut self, new_lines: u32) {
        self.count_rate_at(new_lines, Instant::now());
    }

    /// Does [`LogBuffer::count_rate`] at a given moment.
    ///
    /// * `new_lines` - the lines just read.
    /// * `now` - the moment they were read.
    fn count_rate_at(&mut self, new_lines: u32, now: Instant) {
        match self.rate_started {
            Some(started) if now.duration_since(started) < Duration::from_secs(1) => {
                self.rate_count += new_lines;
            }
            _ => {
                self.high_rate = self.rate_count > HIGH_RATE;
                self.rate_started = Some(now);
                self.rate_count = new_lines;
            }
        }
        if self.rate_count > HIGH_RATE {
            self.high_rate = true;
        }
    }
}

/// Where reading starts when a source is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartAt {
    /// The whole file (tests, small files).
    Beginning,
    /// The last part of the file, so the view opens with recent lines.
    RecentLines,
}

/// Follows one file. Stops when dropped.
#[derive(Debug)]
pub struct LogTail {
    buffer: Arc<Mutex<LogBuffer>>,
    stop: Arc<AtomicBool>,
    path: PathBuf,
}

impl LogTail {
    /// Starts following a file. The file may not exist yet.
    ///
    /// * `path` - the log file.
    /// * `source` - the name shown next to its lines.
    /// * `start_at` - where to begin.
    ///
    /// Returns the tail; read its lines with [`LogTail::buffer`].
    pub fn start(path: &Path, source: &str, start_at: StartAt) -> LogTail {
        let tail = LogTail {
            buffer: Arc::new(Mutex::new(LogBuffer::default())),
            stop: Arc::new(AtomicBool::new(false)),
            path: path.to_path_buf(),
        };
        let mut reader = Reader {
            path: path.to_path_buf(),
            source: Arc::from(source),
            offset: None,
            start_at,
            cleaner: LineCleaner::new(),
        };
        let buffer = Arc::clone(&tail.buffer);
        let stop = Arc::clone(&tail.stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                reader.read_new(&buffer);
                std::thread::sleep(POLL_INTERVAL);
            }
        });
        tail
    }

    /// Returns the shared buffer.
    pub fn buffer(&self) -> Arc<Mutex<LogBuffer>> {
        Arc::clone(&self.buffer)
    }

    /// Returns the file being followed.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for LogTail {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// The state of the reading thread.
struct Reader {
    path: PathBuf,
    source: Arc<str>,
    /// Where the next read starts; `None` until the file was first seen.
    offset: Option<u64>,
    start_at: StartAt,
    cleaner: LineCleaner,
}

impl Reader {
    /// Reads what was added since the last round. The file is opened each round (with
    /// read, write and delete sharing, as Rust does by default on Windows), so a rotated or
    /// recreated file is picked up.
    fn read_new(&mut self, buffer: &Mutex<LogBuffer>) {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return;
        };
        let Ok(metadata) = file.metadata() else {
            return;
        };
        let length = metadata.len();
        let mut skip_first_line = false;
        // The lines already in the file when the source opens are no sign of a fast writer.
        let mut counts_for_rate = self.offset.is_some();
        let mut offset = match self.offset {
            Some(offset) => offset,
            None => match self.start_at {
                StartAt::Beginning => 0,
                StartAt::RecentLines => {
                    let start = length.saturating_sub(INITIAL_BYTES);
                    skip_first_line = start > 0;
                    start
                }
            },
        };
        if length < offset {
            // The file was truncated or replaced: start again at its beginning.
            offset = 0;
            self.cleaner = LineCleaner::new();
            let note = StyledLine::plain(
                "── log file was rotated ──",
                Style {
                    dim: true,
                    ..Style::default()
                },
            );
            self.store(buffer, vec![note], false);
            counts_for_rate = true;
        }
        if length.saturating_sub(offset) > MAX_READ {
            // Too far behind: jump to the newest part; the file keeps everything.
            offset = length - MAX_READ;
            skip_first_line = true;
            self.cleaner = LineCleaner::new();
        }
        if length == offset {
            self.offset = Some(offset);
            lock(buffer).count_rate(0);
            return;
        }
        if file.seek(SeekFrom::Start(offset)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        let wanted = length - offset;
        if file.take(wanted).read_to_end(&mut bytes).is_err() {
            return;
        }
        self.offset = Some(offset + bytes.len() as u64);
        let lines = self.cleaner.feed(&bytes);
        let count = self.store(buffer, lines, skip_first_line);
        if counts_for_rate {
            lock(buffer).count_rate(count);
        }
    }

    /// Adds read lines to the shared buffer with the time now and this source.
    ///
    /// * `buffer` - the shared buffer.
    /// * `lines` - the lines.
    /// * `skip_first_line` - leaves out the first line, cut in the middle when reading started
    ///   partway through the file.
    ///
    /// Returns how many lines were added.
    fn store(
        &self,
        buffer: &Mutex<LogBuffer>,
        lines: Vec<StyledLine>,
        skip_first_line: bool,
    ) -> u32 {
        let time_ms = now_ms();
        let mut buffer = lock(buffer);
        let mut count = 0;
        for (index, line) in lines.into_iter().enumerate() {
            if skip_first_line && index == 0 {
                continue;
            }
            buffer.push(LogLine {
                time_ms,
                source: Arc::clone(&self.source),
                line,
            });
            count += 1;
        }
        buffer.partial = self.cleaner.partial();
        count
    }
}

/// Merges several sources by time for the All view, oldest first.
///
/// * `buffers` - the sources.
/// * `limit` - how many of the newest lines to return.
///
/// Returns copies of the lines.
pub fn merge_by_time(buffers: &[Arc<Mutex<LogBuffer>>], limit: usize) -> Vec<LogLine> {
    let mut all = Vec::new();
    for buffer in buffers {
        let buffer = lock(buffer);
        let skip = buffer.lines.len().saturating_sub(limit);
        all.extend(buffer.lines.iter().skip(skip).cloned());
    }
    // A stable sort keeps each source's own order for lines read in the same round.
    all.sort_by_key(|line| line.time_ms);
    let skip = all.len().saturating_sub(limit);
    all.split_off(skip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn wait_for_lines(buffer: &Mutex<LogBuffer>, count: usize) -> Vec<String> {
        let started = Instant::now();
        loop {
            let texts: Vec<String> = lock(buffer)
                .lines()
                .iter()
                .map(|line| line.line.text())
                .collect();
            if texts.len() >= count || started.elapsed() > Duration::from_secs(5) {
                return texts;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn new_lines_and_a_truncation_are_followed() {
        let folder = std::env::temp_dir().join(format!("pendevo-tail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("app.log");
        let tail = LogTail::start(&path, "app", StartAt::Beginning);
        let buffer = tail.buffer();

        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(b"one\r\ntwo\n").unwrap();
        assert_eq!(wait_for_lines(&buffer, 2), vec!["one", "two"]);

        file.write_all(b"\x1b[32mthree\x1b[0m\n").unwrap();
        assert_eq!(wait_for_lines(&buffer, 3)[2], "three");

        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(0)
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        file.write_all(b"four\n").unwrap();
        let texts = wait_for_lines(&buffer, 5);
        assert_eq!(texts[3], "── log file was rotated ──");
        assert_eq!(texts[4], "four");
        assert_eq!(lock(&buffer).lines()[4].source.as_ref(), "app");
        drop(tail);
        drop(file);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_buffer_keeps_the_newest_lines() {
        let mut buffer = LogBuffer::default();
        for number in 0..(MAX_LINES + 10) {
            buffer.push(LogLine {
                time_ms: number as u64,
                source: Arc::from("a"),
                line: StyledLine::plain(&number.to_string(), Style::default()),
            });
        }
        assert_eq!(buffer.lines().len(), MAX_LINES);
        assert_eq!(buffer.lines()[0].line.text(), "10");
        assert_eq!(buffer.added(), (MAX_LINES + 10) as u64);
        buffer.count_rate(HIGH_RATE + 1);
        assert!(buffer.high_rate());
    }

    /// The mark comes with more than HIGH_RATE lines in a second and goes once a whole
    /// second passes below it.
    #[test]
    fn the_high_rate_mark_goes_when_the_source_is_quiet() {
        let mut buffer = LogBuffer::default();
        let start = Instant::now();
        buffer.count_rate_at(HIGH_RATE / 2, start);
        assert!(!buffer.high_rate());
        buffer.count_rate_at(HIGH_RATE / 2 + 1, start + Duration::from_millis(500));
        assert!(buffer.high_rate());
        buffer.count_rate_at(0, start + Duration::from_millis(1100));
        assert!(buffer.high_rate(), "the last full second was fast");
        buffer.count_rate_at(0, start + Duration::from_millis(2200));
        assert!(!buffer.high_rate(), "a quiet second clears it");
    }

    /// The lines already in a file when the source opens do not count as a fast writer.
    #[test]
    fn the_first_read_of_a_long_file_is_no_high_rate() {
        let folder = std::env::temp_dir().join(format!("pendevo-rate-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("app.log");
        let mut text = String::new();
        for number in 0..(HIGH_RATE + 500) {
            text.push_str(&format!("{number}\n"));
        }
        std::fs::write(&path, text).unwrap();
        let tail = LogTail::start(&path, "app", StartAt::Beginning);
        let buffer = tail.buffer();
        wait_for_lines(&buffer, (HIGH_RATE + 500) as usize);
        assert!(!lock(&buffer).high_rate());
        drop(tail);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn sources_merge_by_time() {
        let first = Arc::new(Mutex::new(LogBuffer::default()));
        let second = Arc::new(Mutex::new(LogBuffer::default()));
        for (buffer, name, times) in [(&first, "a", [1, 4]), (&second, "b", [2, 3])] {
            for time_ms in times {
                lock(buffer).push(LogLine {
                    time_ms,
                    source: Arc::from(name),
                    line: StyledLine::plain(&format!("{name}{time_ms}"), Style::default()),
                });
            }
        }
        let merged: Vec<String> = merge_by_time(&[first, second], 3)
            .iter()
            .map(|line| line.line.text())
            .collect();
        assert_eq!(merged, vec!["b2", "b3", "a4"]);
    }
}
